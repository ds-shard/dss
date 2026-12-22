//! Universal physical verbs Phase A: `Throw`, `Shove`, and `Scrutinize` (RFC-0041 §3).
//!
//! `execute_perform_action` runs inside `command::execute` (pure, deterministic, replay-safe),
//! while `ShardState::perform_action` handles wire notifications and cancels active execution
//! casts when a target is shoved or thrown.

use std::collections::BTreeSet;

use tracing::warn;
use uo_data::{ClientData, StepOutcome};
use uo_ecsr::{
    CommandRejection, EcsrError, EcsrWorld, GameCommand, ItemRoot, MobileSnapshot, PhysicalAction,
};
use uo_net::SessionId;
use uo_protocol::{ServerPacket, TargetFlags};
use uo_types::{Direction, Facet, Point3D, Serial};

use crate::command::CommandRules;
use crate::packets_out::can_see;
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

const ASK_THROW_TARGET: &str = "What do you wish to throw?";
const ASK_THROW_DEST: &str = "Where do you wish to throw it?";
const ASK_SHOVE_TARGET: &str = "Who do you wish to shove?";
const ASK_SCRUTINIZE_TARGET: &str = "What do you wish to scrutinize?";
const CANNOT_SEE_TARGET: &str = "You cannot see that.";
const CANNOT_SHOVE: &str = "You cannot shove that.";
const CANNOT_THROW: &str = "You cannot throw that there.";
const PATH_BLOCKED: &str = "That path is blocked.";

/// Parsed player speech invocation for Phase A physical verbs (RFC-0041 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpokenVerb {
    /// `throw`
    Throw,
    /// `shove` or `shove <direction>`
    Shove {
        /// Optional explicit push direction.
        direction: Option<Direction>,
    },
    /// `scrutinize`
    Scrutinize,
}

/// Parses a direction word or compass abbreviation (`n`/`north`, `ne`/`northeast`, etc.).
pub(crate) fn parse_direction(raw: &str) -> Option<Direction> {
    match raw {
        "n" | "north" => Some(Direction::North),
        "ne" | "northeast" | "right" => Some(Direction::Right),
        "e" | "east" => Some(Direction::East),
        "se" | "southeast" | "down" => Some(Direction::Down),
        "s" | "south" => Some(Direction::South),
        "sw" | "southwest" | "left" => Some(Direction::Left),
        "w" | "west" => Some(Direction::West),
        "nw" | "northwest" | "up" => Some(Direction::Up),
        _ => None,
    }
}

/// Parses exact player speech commands for Phase A physical verbs: `throw`, `shove [dir]`,
/// and `scrutinize`.
pub(crate) fn parse_speech(text: &str) -> Option<SpokenVerb> {
    let lower = text.trim().to_ascii_lowercase();
    let mut parts = lower.split_whitespace();
    match (parts.next(), parts.next(), parts.next()) {
        (Some("throw"), None, None) => Some(SpokenVerb::Throw),
        (Some("shove"), None, None) => Some(SpokenVerb::Shove { direction: None }),
        (Some("shove"), Some(dir), None) => Some(SpokenVerb::Shove {
            direction: Some(parse_direction(dir)?),
        }),
        (Some("scrutinize"), None, None) => Some(SpokenVerb::Scrutinize),
        _ => None,
    }
}

/// Where a thrown target lived immediately before [`GameCommand::PerformAction`] ran.
enum PriorThrowState {
    Mobile {
        in_view_before: BTreeSet<Serial>,
        items_before: BTreeSet<Serial>,
    },
    GroundItem {
        facet: Facet,
        pos: Point3D,
    },
    ContainedItem {
        container: Serial,
        corpse_clothing: bool,
        corpse_loc: Option<(Facet, Point3D)>,
    },
    WornItem {
        wearer: MobileSnapshot,
    },
    HeldItem {
        holder: SessionId,
    },
}

/// Pure command execution entry point for [`GameCommand::PerformAction`].
pub(crate) fn execute_perform_action(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    actor: Serial,
    action: PhysicalAction,
) -> Result<(), CommandRejection> {
    match action {
        PhysicalAction::Throw { target, dest } => {
            if !entity_visible_to(world, actor, target) {
                return Err(CommandRejection::Failed);
            }
            let land_pos = clamp_throw_dest(world, rules.terrain, actor, target, dest)?;
            world
                .throw_target(actor, target, land_pos, rules.tick)
                .map(|_| ())
                .map_err(|err| map_err(actor, action, &err))
        }
        PhysicalAction::Shove { target, direction } => {
            // Validate shove eligibility BEFORE consulting destination terrain so weak,
            // out-of-range, or dead actors fail with `Failed` instead of leaking wall blocks.
            let (facet, from, _default_dest) = world
                .validate_shove(actor, target, direction)
                .map_err(|err| map_err(actor, action, &err))?;
            let resolved_pos = resolve_shove_terrain(rules.terrain, facet, from, direction)?;
            world
                .shove_target_to(actor, target, direction, resolved_pos)
                .map(|_| ())
                .map_err(|err| map_err(actor, action, &err))
        }
        PhysicalAction::Scrutinize { target } => {
            if !entity_visible_to(world, actor, target) {
                return Err(CommandRejection::Failed);
            }
            let _report = world
                .scrutinize_target(actor, target)
                .map_err(|err| map_err(actor, action, &err))?;
            if let Some(terrain) = rules.terrain {
                let actor_snap = world
                    .mobile_snapshot(actor)
                    .map_err(|err| map_err(actor, action, &err))?;
                let (target_facet, target_pos) = world
                    .entity_tile(target)
                    .map_err(|err| map_err(actor, action, &err))?;
                if target_facet != actor_snap.facet {
                    return Err(CommandRejection::Failed);
                }
                let sees = terrain
                    .mobiles_see(actor_snap.facet, actor_snap.pos, target_pos)
                    .map_err(|_| CommandRejection::Failed)?;
                if !sees {
                    return Err(CommandRejection::Blocked);
                }
            }
            Ok(())
        }
    }
}

/// Enforces visibility parity with [`can_see`] so physical verbs never leak hidden mobiles,
/// unmanifested ghosts, or items worn/held/contained by them.
fn entity_visible_to(world: &EcsrWorld, actor: Serial, target: Serial) -> bool {
    if target == actor {
        return true;
    }
    if target.is_mobile() {
        return world
            .mobile_snapshot(target)
            .is_ok_and(|snap| can_see(world, actor, &snap));
    }
    if let Ok(ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile }) = world.item_root(target)
        && mobile != actor
    {
        return world
            .mobile_snapshot(mobile)
            .is_ok_and(|snap| can_see(world, actor, &snap));
    }
    true
}

/// Clamps a requested throw landing tile against loaded terrain/LOS along the line from `actor`
/// to `dest`, stopping at the last clear tile before a wall or blocked edge.
fn clamp_throw_dest(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    actor: Serial,
    target: Serial,
    dest: Point3D,
) -> Result<Point3D, CommandRejection> {
    let Some(terrain) = terrain else {
        return Ok(dest);
    };
    let Ok(actor_snap) = world.mobile_snapshot(actor) else {
        return Ok(dest);
    };
    let facet = actor_snap.facet;
    let (width, height) = terrain
        .dimensions(facet)
        .unwrap_or_else(|| facet.dimensions());
    if dest.x >= width || dest.y >= height {
        return Err(CommandRejection::Failed);
    }
    let max_range = world.max_throw_range(actor);
    if actor_snap.pos.chebyshev_distance(dest) > max_range {
        return Err(CommandRejection::Failed);
    }
    let _ = target;
    let mut last_clear = actor_snap.pos;
    for (x, y) in bresenham_2d(actor_snap.pos.x, actor_snap.pos.y, dest.x, dest.y) {
        if (x, y) == (actor_snap.pos.x, actor_snap.pos.y) {
            continue;
        }
        // Impassable land or solid unroofed wall has no standable surface.
        let Some(z) = terrain
            .top_z(facet, x, y)
            .map_err(|_| CommandRejection::Failed)?
        else {
            break;
        };
        // Reject roofed walls/cliffs that jump above stepping height.
        if i32::from(z) > i32::from(last_clear.z) + 2 {
            break;
        }
        let candidate = Point3D::new(x, y, z);
        // `mobiles_see` skips endpoints, so also check sight-blocking statics directly at `(x, y)`.
        let eye_z = i32::from(z) + uo_data::EYE_HEIGHT;
        let static_blocks = terrain
            .statics(facet, x, y)
            .map_err(|_| CommandRejection::Failed)?
            .into_iter()
            .any(|tile| {
                let Some(info) = terrain.tiledata().static_tile(tile.id) else {
                    return false;
                };
                if !info.flags.blocks_sight() {
                    return false;
                }
                let (mut base, mut height) = (i32::from(tile.z), i32::from(info.height));
                if height == 0 {
                    base -= 1;
                    height = 1;
                }
                (base..base + height).contains(&eye_z)
            });
        if static_blocks {
            break;
        }
        let sees = terrain
            .mobiles_see(facet, actor_snap.pos, candidate)
            .map_err(|_| CommandRejection::Failed)?;
        if !sees {
            break;
        }
        last_clear = candidate;
    }
    Ok(last_clear)
}

/// With terrain loaded, validates a 1-tile shove step and returns the Z-resolved landing tile.
fn resolve_shove_terrain(
    terrain: Option<&ClientData>,
    facet: uo_types::Facet,
    from: Point3D,
    direction: Direction,
) -> Result<Option<Point3D>, CommandRejection> {
    let Some(terrain) = terrain else {
        return Ok(None);
    };
    let outcome = terrain
        .resolve_step(facet, from, direction)
        .map_err(|_| CommandRejection::Failed)?;
    match outcome {
        StepOutcome::Stepped {
            position,
            direction: walked,
        } if walked == direction => Ok(Some(position)),
        _ => Err(CommandRejection::Blocked),
    }
}

/// Deterministic integer 2D Bresenham line from `(x0, y0)` to `(x1, y1)`, inclusive.
fn bresenham_2d(x0: u16, y0: u16, x1: u16, y1: u16) -> Vec<(u16, u16)> {
    let (mut x, mut y) = (i32::from(x0), i32::from(y0));
    let (tx, ty) = (i32::from(x1), i32::from(y1));
    let dx = (tx - x).abs();
    let dy = -(ty - y).abs();
    let sx = if x < tx { 1 } else { -1 };
    let sy = if y < ty { 1 } else { -1 };
    let mut err = dx + dy;
    let mut out = Vec::new();
    loop {
        out.push((x as u16, y as u16));
        if x == tx && y == ty {
            break;
        }
        let e2 = err * 2;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
    out
}

fn map_err(actor: Serial, action: PhysicalAction, err: &EcsrError) -> CommandRejection {
    match err {
        EcsrError::NarrowPassageBlocked(_) => CommandRejection::Blocked,
        _ => {
            warn!(%actor, ?action, %err, "physical verb rejected");
            CommandRejection::Failed
        }
    }
}

impl ShardState {
    /// Speech entry point for physical verbs (`throw`, `shove [dir]`, `scrutinize`).
    pub(crate) async fn hear_physical_verbs(
        &mut self,
        session: SessionId,
        actor: Serial,
        text: &str,
    ) {
        if self.world.dead(actor).is_some()
            || self.world.downed(actor).is_some()
            || self.world.permadead(actor).is_some()
        {
            return;
        }
        let Some(verb) = parse_speech(text) else {
            return;
        };
        match verb {
            SpokenVerb::Throw => {
                self.ask_target(session, Purpose::ThrowSelect, TargetFlags::Neutral, false)
                    .await;
                self.system_message(session, ASK_THROW_TARGET).await;
            }
            SpokenVerb::Shove { direction } => {
                self.ask_target(
                    session,
                    Purpose::Shove { direction },
                    TargetFlags::Harmful,
                    false,
                )
                .await;
                self.system_message(session, ASK_SHOVE_TARGET).await;
            }
            SpokenVerb::Scrutinize => {
                self.ask_target(session, Purpose::Scrutinize, TargetFlags::Neutral, false)
                    .await;
                self.system_message(session, ASK_SCRUTINIZE_TARGET).await;
            }
        }
    }

    /// Handles the `0x6C` pick for `Scrutinize`.
    pub(crate) async fn scrutinize_target_pick(&mut self, session: SessionId, picked: Picked) {
        let Some(&actor) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        if self
            .perform_action(actor, PhysicalAction::Scrutinize { target })
            .await
            .is_err()
        {
            // Keep the refusal identical for hidden, out-of-range, missing, and LOS-blocked targets.
            self.system_message(session, CANNOT_SEE_TARGET).await;
        }
    }

    /// Handles the `0x6C` pick for `Shove`.
    pub(crate) async fn shove_target_pick(
        &mut self,
        session: SessionId,
        explicit_dir: Option<Direction>,
        picked: Picked,
    ) {
        let Some(&actor) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        if !target.is_mobile() {
            self.system_message(session, CANNOT_SHOVE).await;
            return;
        }
        let (Ok(actor_snap), Ok(target_snap)) = (
            self.world.mobile_snapshot(actor),
            self.world.mobile_snapshot(target),
        ) else {
            self.system_message(session, CANNOT_SHOVE).await;
            return;
        };
        if !self.sees(actor, &target_snap) {
            self.system_message(session, CANNOT_SHOVE).await;
            return;
        }
        let direction = match explicit_dir {
            Some(dir) => dir,
            None if actor_snap.pos == target_snap.pos => actor_snap.direction,
            None => crate::combat::toward(actor_snap.pos, target_snap.pos)
                .unwrap_or(actor_snap.direction),
        };
        match self
            .perform_action(actor, PhysicalAction::Shove { target, direction })
            .await
        {
            Ok(()) => {}
            Err(CommandRejection::Blocked) => {
                self.system_message(session, PATH_BLOCKED).await;
            }
            Err(_) => {
                self.system_message(session, CANNOT_SHOVE).await;
            }
        }
    }

    /// Handles step 1 of `Throw`: selecting the item or light mobile to throw.
    pub(crate) async fn throw_select_pick(&mut self, session: SessionId, picked: Picked) {
        let Some(&actor) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        // Treat missing, hidden, unmanifested-ghost, and hidden-carried targets identically so
        // step 1 never acts as an existence oracle or advances for unseen targets.
        if !self.world.contains(target) || !entity_visible_to(&self.world, actor, target) {
            self.system_message(session, CANNOT_THROW).await;
            return;
        }
        self.ask_target(
            session,
            Purpose::ThrowDest { target },
            TargetFlags::Harmful,
            true,
        )
        .await;
        self.system_message(session, ASK_THROW_DEST).await;
    }

    /// Handles step 2 of `Throw`: picking the landing tile or target entity.
    pub(crate) async fn throw_dest_pick(
        &mut self,
        session: SessionId,
        target: Serial,
        picked: Picked,
    ) {
        let Some(&actor) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(actor_snap) = self.world.mobile_snapshot(actor) else {
            return;
        };
        let dest = match picked {
            Picked::Ground { pos, .. } => pos,
            Picked::Object(entity) => {
                if !self.world.contains(entity) || !entity_visible_to(&self.world, actor, entity) {
                    self.system_message(session, CANNOT_THROW).await;
                    return;
                }
                match self.world.entity_tile(entity) {
                    Ok((facet, pos)) if facet == actor_snap.facet => pos,
                    _ => {
                        self.system_message(session, CANNOT_THROW).await;
                        return;
                    }
                }
            }
        };
        if self
            .perform_action(actor, PhysicalAction::Throw { target, dest })
            .await
            .is_err()
        {
            self.system_message(session, CANNOT_THROW).await;
        }
    }

    fn capture_prior_throw(&self, target: Serial) -> Option<PriorThrowState> {
        if target.is_mobile() {
            return self
                .world
                .mobile_snapshot(target)
                .ok()
                .map(|snap| PriorThrowState::Mobile {
                    in_view_before: self.others_in_view(&snap),
                    items_before: self.items_in_view(&snap),
                });
        }
        if let Ok(contained) = self.world.contained_item(target) {
            let corpse_clothing = self
                .world
                .corpse_clothing(contained.container)
                .is_ok_and(|clothing| clothing.iter().any(|&(worn, _)| worn == target));
            let corpse_loc = corpse_clothing
                .then(|| self.world.ground_item(contained.container).ok())
                .flatten()
                .map(|g| (g.facet, g.pos));
            return Some(PriorThrowState::ContainedItem {
                container: contained.container,
                corpse_clothing,
                corpse_loc,
            });
        }
        match self.world.item_root(target) {
            Ok(ItemRoot::Ground { item, facet, pos }) if item == target => {
                Some(PriorThrowState::GroundItem { facet, pos })
            }
            Ok(ItemRoot::Worn { item, mobile }) if item == target => self
                .world
                .mobile_snapshot(mobile)
                .ok()
                .map(|wearer| PriorThrowState::WornItem { wearer }),
            Ok(ItemRoot::Held { mobile }) => self
                .serial_to_session
                .get(&mobile)
                .copied()
                .map(|holder| PriorThrowState::HeldItem { holder }),
            _ => None,
        }
    }

    async fn remove_prior_item_from_view(&self, target: Serial, prior: &PriorThrowState) {
        match prior {
            PriorThrowState::GroundItem { facet, pos } => {
                self.remove_ground_item_from_view(*facet, *pos, target)
                    .await;
            }
            PriorThrowState::ContainedItem {
                container,
                corpse_clothing,
                corpse_loc,
            } => {
                for (&session, state) in &self.sessions {
                    if state.open_containers.contains(container) {
                        self.send_packet(session, ServerPacket::RemoveEntity { serial: target })
                            .await;
                    }
                }
                if *corpse_clothing && let Some((facet, pos)) = *corpse_loc {
                    for seer in self
                        .world
                        .mobiles_in_range(facet, pos, crate::DEFAULT_AOI_RANGE)
                    {
                        let Some(&session) = self.serial_to_session.get(&seer) else {
                            continue;
                        };
                        let has_it_open = self
                            .sessions
                            .get(&session)
                            .is_some_and(|state| state.open_containers.contains(container));
                        if !has_it_open {
                            self.send_packet(
                                session,
                                ServerPacket::RemoveEntity { serial: target },
                            )
                            .await;
                        }
                    }
                }
            }
            PriorThrowState::WornItem { wearer } => {
                self.remove_from_viewers_of(wearer, target).await;
            }
            PriorThrowState::HeldItem { .. } | PriorThrowState::Mobile { .. } => {}
        }
    }

    async fn sync_forced_mobile_move(
        &mut self,
        target: Serial,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) {
        if let (Some(&target_session), Ok(snapshot)) = (
            self.serial_to_session.get(&target),
            self.world.mobile_snapshot(target),
        ) {
            // `send_draw_game_player` sends `0x20` and resets `expected_move_seq` to `0`.
            self.send_draw_game_player(target_session, &snapshot).await;
            self.send_light(target_session, &snapshot).await;
            self.announce_move(target, in_view_before).await;
            self.close_bank_if_far(target_session, target).await;
            self.refresh_items_in_view(target_session, items_before, &snapshot)
                .await;
        } else {
            self.announce_move(target, in_view_before).await;
        }
    }

    /// Applies [`GameCommand::PerformAction`] through the op-log and performs wire notifications
    /// (including `0x20` resync for forcibly moved players, `0x1D` removal for worn/contained/ground
    /// items, `0xF3` for landed projectile items, and `0xAE` scrutiny reports) plus execution-cast
    /// interruption.
    pub(crate) async fn perform_action(
        &mut self,
        actor: Serial,
        action: PhysicalAction,
    ) -> Result<(), CommandRejection> {
        let prior_throw = match action {
            PhysicalAction::Throw { target, .. } => self.capture_prior_throw(target),
            _ => None,
        };
        let prior_shove = match action {
            PhysicalAction::Shove { target, .. } if target.is_mobile() => self
                .world
                .mobile_snapshot(target)
                .ok()
                .map(|snap| (self.others_in_view(&snap), self.items_in_view(&snap))),
            _ => None,
        };
        let actor_session = self.serial_to_session.get(&actor).copied();
        let carried_before = matches!(action, PhysicalAction::Throw { .. })
            .then(|| actor_session.map(|_| crate::weight::carried(&self.world, actor)))
            .flatten();

        self.apply_command(GameCommand::PerformAction { actor, action })?;

        match action {
            PhysicalAction::Throw { target, .. } => {
                if let Some(PriorThrowState::Mobile {
                    in_view_before,
                    items_before,
                }) = prior_throw
                {
                    let _ = self.interrupt_execution(target).await;
                    self.sync_forced_mobile_move(target, &in_view_before, &items_before)
                        .await;
                } else {
                    if let Some(prior) = &prior_throw {
                        self.remove_prior_item_from_view(target, prior).await;
                    }
                    if matches!(prior_throw, Some(PriorThrowState::WornItem { .. })) {
                        for state in self.sessions.values_mut() {
                            state.open_containers.remove(&target);
                        }
                    }
                    if self.world.contains(target) {
                        self.announce_item(target).await;
                    }
                    if let Some(PriorThrowState::HeldItem { holder }) = prior_throw
                        && self
                            .sessions
                            .get(&holder)
                            .is_none_or(|s| s.client_version.container_grid_lines())
                    {
                        self.send_packet(holder, ServerPacket::DropAck).await;
                    }
                    if let (Some(session), Some(before)) = (actor_session, carried_before) {
                        let was_worn =
                            matches!(prior_throw, Some(PriorThrowState::WornItem { .. }));
                        if was_worn || crate::weight::carried(&self.world, actor) != before {
                            self.send_status(session, actor, actor).await;
                        }
                    }
                }
            }
            PhysicalAction::Shove { target, .. } => {
                let _ = self.interrupt_execution(target).await;
                if let Some((in_view_before, items_before)) = prior_shove {
                    self.sync_forced_mobile_move(target, &in_view_before, &items_before)
                        .await;
                }
            }
            PhysicalAction::Scrutinize { target } => {
                if entity_visible_to(&self.world, actor, target)
                    && let Ok(report) = self.world.scrutinize_target(actor, target)
                {
                    self.tell_mobile(actor, &report.format_message()).await;
                }
            }
        }
        Ok(())
    }
}
