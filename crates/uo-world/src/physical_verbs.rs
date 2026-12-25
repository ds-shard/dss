//! Universal physical verbs: `Throw`, `Shove`, `Scrutinize`, `Leap`, `Taunt` and `Grapple`
//! (RFC-0041 §3).
//!
//! `execute_perform_action` runs inside `command::execute` (pure, deterministic, replay-safe),
//! while `ShardState::perform_action` handles wire notifications and cancels active execution
//! casts when a target is shoved or thrown.

use std::collections::BTreeSet;

use tracing::warn;
use uo_data::{ClientData, StepOutcome};
use uo_ecsr::{
    CommandRejection, EcsrError, EcsrWorld, GRAPPLE_STAMINA, GameCommand, ItemRoot, LEAP_RANGE,
    LEAP_STAMINA, MobileSnapshot, PhysicalAction, TAUNT_STAMINA,
};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::{Direction, Point3D, Serial};

use crate::chemistry::Place;
use crate::command::CommandRules;
use crate::packets_out::can_see;
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};
use crate::threat::threat_of;
use crate::{doors, moongates, teleporters, weight};

const ASK_THROW_TARGET: &str = "What do you wish to throw?";
const ASK_THROW_DEST: &str = "Where do you wish to throw it?";
const ASK_SHOVE_TARGET: &str = "Who do you wish to shove?";
const ASK_SCRUTINIZE_TARGET: &str = "What do you wish to scrutinize?";
const ASK_LEAP_DEST: &str = "Where do you wish to leap?";
const ASK_TAUNT_TARGET: &str = "What do you wish to taunt?";
const CANNOT_LEAP: &str = "You cannot leap there.";
const CANNOT_TAUNT: &str = "You cannot taunt that.";
const ASK_GRAPPLE_TARGET: &str = "Whom do you wish to grapple?";
const CANNOT_GRAPPLE: &str = "You cannot take hold of that.";
const HOLDS_NOBODY: &str = "You hold nobody.";
const TOO_TIRED: &str = "You are too tired for that.";
const TOO_HEAVY_TO_LEAP: &str = "You carry too much to leap.";
const CANNOT_SEE_TARGET: &str = "You cannot see that.";
const CANNOT_SHOVE: &str = "You cannot shove that.";
const CANNOT_THROW: &str = "You cannot throw that there.";
const PATH_BLOCKED: &str = "That path is blocked.";

/// Parsed player speech invocation for physical verbs (RFC-0041 §3).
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
    /// `leap`
    Leap,
    /// `taunt`
    Taunt,
    /// `grapple`
    Grapple,
    /// `let go`
    LetGo,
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

/// Parses exact player speech commands for physical verbs: `throw`, `shove [dir]`,
/// `scrutinize`, `leap`, `taunt`, `grapple` and `let go`.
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
        (Some("leap"), None, None) => Some(SpokenVerb::Leap),
        (Some("taunt"), None, None) => Some(SpokenVerb::Taunt),
        (Some("grapple"), None, None) => Some(SpokenVerb::Grapple),
        (Some("let"), Some("go"), None) => Some(SpokenVerb::LetGo),
        _ => None,
    }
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
            in_sight(world, rules.terrain, actor, target)
        }
        PhysicalAction::Leap { dest } => {
            let (facet, _cost) = world
                .validate_leap(actor, dest)
                .map_err(|err| map_err(actor, action, &err))?;
            if overloaded(world, actor) {
                return Err(CommandRejection::Failed);
            }
            let from = world
                .mobile_snapshot(actor)
                .map_err(|err| map_err(actor, action, &err))?
                .pos;
            let landing = match rules.terrain {
                Some(terrain) => terrain
                    .resolve_leap(facet, from, dest.x, dest.y)
                    .map_err(|_| CommandRejection::Failed)?
                    .ok_or(CommandRejection::Blocked)?,
                None => Point3D::new(dest.x, dest.y, from.z),
            };
            world
                .leap(actor, landing)
                .map_err(|err| map_err(actor, action, &err))
        }
        PhysicalAction::Taunt { target } => {
            if !entity_visible_to(world, actor, target) {
                return Err(CommandRejection::Failed);
            }
            in_sight(world, rules.terrain, actor, target)?;
            world
                .taunt(actor, target)
                .map_err(|err| map_err(actor, action, &err))
        }
        PhysicalAction::Grapple { target } => {
            if !entity_visible_to(world, actor, target) {
                return Err(CommandRejection::Failed);
            }
            in_sight(world, rules.terrain, actor, target)?;
            world
                .grapple(actor, target)
                .map_err(|err| map_err(actor, action, &err))
        }
        PhysicalAction::LetGo => world
            .let_go(actor)
            .map_err(|err| map_err(actor, action, &err)),
    }
}

/// Refuses a `target` on another facet than `actor`'s, or behind something: a barrier, or what the
/// terrain has there, when there is any to tell.
///
/// # Errors
/// [`CommandRejection::Blocked`] with something in the way, `Failed` for the rest.
pub(crate) fn in_sight(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    actor: Serial,
    target: Serial,
) -> Result<(), CommandRejection> {
    let me = world
        .mobile_snapshot(actor)
        .map_err(|_| CommandRejection::Failed)?;
    let (facet, pos) = world
        .entity_tile(target)
        .map_err(|_| CommandRejection::Failed)?;
    if facet != me.facet {
        return Err(CommandRejection::Failed);
    }
    if world.barred_between(facet, me.pos, pos) {
        return Err(CommandRejection::Blocked);
    }
    let Some(terrain) = terrain else {
        return Ok(());
    };
    match terrain.mobiles_see(facet, me.pos, pos) {
        Ok(true) => Ok(()),
        Ok(false) => Err(CommandRejection::Blocked),
        Err(_) => Err(CommandRejection::Failed),
    }
}

/// Whether `mobile` carries so much that each step tires it (RFC-0025 §2).
fn overloaded(world: &EcsrWorld, mobile: Serial) -> bool {
    let Ok(Some(stats)) = world.stats_of(mobile) else {
        return false;
    };
    let carried = weight::carried(world, mobile).weight;
    weight::overload_loss(carried, weight::weight_max(stats.str_val), false).is_some()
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

/// Clamps a requested throw landing tile against barriers and loaded terrain/LOS along the line
/// from `actor` to `dest`, stopping at the last clear tile before a wall or blocked edge. An item
/// lands on the barrier that stops it, and strikes it; a body, before it.
fn clamp_throw_dest(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    actor: Serial,
    target: Serial,
    dest: Point3D,
) -> Result<Point3D, CommandRejection> {
    let Ok(actor_snap) = world.mobile_snapshot(actor) else {
        return Ok(dest);
    };
    let facet = actor_snap.facet;
    let struck = |x, y| world.barrier_at(facet, x, y);
    let Some(terrain) = terrain else {
        let mut before = actor_snap.pos;
        for (x, y) in actor_snap.pos.line_to(dest) {
            match struck(x, y) {
                Some(at) if !target.is_mobile() => return Ok(at),
                Some(_) => return Ok(before),
                None => before = Point3D::new(x, y, dest.z),
            }
        }
        return Ok(dest);
    };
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
    let mut last_clear = actor_snap.pos;
    for (x, y) in actor_snap.pos.line_to(dest) {
        if (x, y) == (actor_snap.pos.x, actor_snap.pos.y) {
            continue;
        }
        if let Some(at) = struck(x, y) {
            if !target.is_mobile() {
                last_clear = at;
            }
            break;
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

fn map_err(actor: Serial, action: PhysicalAction, err: &EcsrError) -> CommandRejection {
    match err {
        EcsrError::NarrowPassageBlocked(_) | EcsrError::Barred(_) => CommandRejection::Blocked,
        _ => {
            warn!(%actor, ?action, %err, "physical verb rejected");
            CommandRejection::Failed
        }
    }
}

impl ShardState {
    /// Speech entry point for physical verbs ([`parse_speech`]).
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
            SpokenVerb::Leap => {
                self.ask_target(session, Purpose::Leap, TargetFlags::Neutral, true)
                    .await;
                self.system_message(session, ASK_LEAP_DEST).await;
            }
            SpokenVerb::Taunt => {
                self.ask_target(session, Purpose::Taunt, TargetFlags::Harmful, false)
                    .await;
                self.system_message(session, ASK_TAUNT_TARGET).await;
            }
            SpokenVerb::Grapple => {
                self.ask_target(session, Purpose::Grapple, TargetFlags::Harmful, false)
                    .await;
                self.system_message(session, ASK_GRAPPLE_TARGET).await;
            }
            SpokenVerb::LetGo => {
                let let_go = self.perform_action(actor, PhysicalAction::LetGo);
                if let_go.await.is_err() {
                    self.system_message(session, HOLDS_NOBODY).await;
                }
            }
        }
    }

    /// Handles the `0x6C` pick for `Leap`: a tile, or whatever lies or stands on one.
    pub(crate) async fn leap_target_pick(&mut self, session: SessionId, picked: Picked) {
        let Some(&actor) = self.session_to_serial.get(&session) else {
            return;
        };
        let dest = match picked {
            Picked::Ground { pos, .. } => Some(pos),
            Picked::Object(entity) if entity_visible_to(&self.world, actor, entity) => {
                self.world.entity_tile(entity).ok().map(|(_, pos)| pos)
            }
            Picked::Object(_) => None,
        };
        let Some(dest) = dest else {
            self.system_message(session, CANNOT_LEAP).await;
            return;
        };
        if overloaded(&self.world, actor) {
            self.system_message(session, TOO_HEAVY_TO_LEAP).await;
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(actor) else {
            return;
        };
        let away = me.pos.chebyshev_distance(dest);
        let refusal = if away > LEAP_RANGE[1] {
            CANNOT_LEAP
        } else if self.too_tired(actor, away * LEAP_STAMINA) {
            TOO_TIRED
        } else if self.door_in_the_way(&me, dest) {
            PATH_BLOCKED
        } else {
            match self
                .perform_action(actor, PhysicalAction::Leap { dest })
                .await
            {
                Ok(()) => return,
                Err(CommandRejection::Blocked) => PATH_BLOCKED,
                Err(_) => CANNOT_LEAP,
            }
        };
        self.system_message(session, refusal).await;
    }

    /// Handles the `0x6C` pick for `Taunt`.
    pub(crate) async fn taunt_target_pick(&mut self, session: SessionId, picked: Picked) {
        let Some(&actor) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        if self.too_tired(actor, TAUNT_STAMINA) {
            self.system_message(session, TOO_TIRED).await;
            return;
        }
        if self
            .perform_action(actor, PhysicalAction::Taunt { target })
            .await
            .is_err()
        {
            self.system_message(session, CANNOT_TAUNT).await;
        }
    }

    /// Handles the `0x6C` pick for `Grapple`.
    pub(crate) async fn grapple_target_pick(&mut self, session: SessionId, picked: Picked) {
        let Some(&actor) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        if self.too_tired(actor, GRAPPLE_STAMINA) {
            self.system_message(session, TOO_TIRED).await;
            return;
        }
        if self
            .perform_action(actor, PhysicalAction::Grapple { target })
            .await
            .is_err()
        {
            self.system_message(session, CANNOT_GRAPPLE).await;
        }
    }

    /// Whether a closed door stands where a leap of `me` to `dest` passes. A client stops its
    /// player at one, but not at the end of a leap. Which doors stand open is not in the world
    /// (`doors.rs`), so a replay could not tell: this is asked before the command, not by it.
    pub(crate) fn door_in_the_way(&self, me: &MobileSnapshot, dest: Point3D) -> bool {
        let way = me.pos.way_to(dest);
        doors::in_range(me.facet, me.pos, LEAP_RANGE[1])
            .filter(|&door| self.is_britannia() && !self.doors.is_open(door))
            .map(|door| doors::DOORS[door].at)
            .any(|at| way.contains(&(at.x, at.y)) && at.z.abs_diff(me.pos.z) < doors::HEIGHT)
    }

    /// Whether `mobile` has less stamina than the `cost` of an effort.
    fn too_tired(&self, mobile: Serial, cost: u16) -> bool {
        self.world.vitals_of(mobile).map_or(0, |v| v.stam) < cost
    }

    /// Shows a leap that took `actor` off the tile `from`, and what its landing brings, as for a
    /// step: a portal, a teleporter or a moongate there takes it on, and it is out of hiding.
    async fn show_leap(
        &mut self,
        actor: Serial,
        from: (uo_types::Facet, Point3D),
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) {
        self.announce_stamina(actor).await;
        let (Some(&session), Ok(landed)) = (
            self.serial_to_session.get(&actor),
            self.world.mobile_snapshot(actor),
        ) else {
            self.announce_move(actor, in_view_before).await;
            return;
        };
        if self
            .take_portal(session, actor, &landed, in_view_before, items_before)
            .await
        {
            self.reveal(actor).await;
            return;
        }
        if self.is_britannia()
            && let Some(teleporter) = teleporters::at(landed.facet, landed.pos)
        {
            self.take_teleporter(session, actor, teleporter, in_view_before, items_before)
                .await;
            self.reveal(actor).await;
            return;
        }
        self.show_arrival(session, actor, Some(from), in_view_before, items_before)
            .await;
        self.reveal(actor).await;
        self.step_is_heard(actor, true);
        if let Some(gate) = moongates::at(landed.facet, landed.pos) {
            self.open_moongate(session, gate).await;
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

    /// Shows `item`, thrown from where it was seen, on the ground where it landed. A client closes
    /// a container that it loses.
    async fn show_thrown_item(&mut self, item: Serial, from: Option<Place>) {
        // The holder's cursor lets go of it once it lies there.
        let held = matches!(from, Some(Place::Held(_)));
        if let Some(place) = from.filter(|_| !held) {
            self.take_off_screens(item, place).await;
        }
        for state in self.sessions.values_mut() {
            state.open_containers.remove(&item);
        }
        self.announce_item(item).await;
        if let Some(place) = from.filter(|_| held) {
            self.take_off_screens(item, place).await;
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
        // What a mobile that is moved had in view, and where a thrown item was seen.
        let moved = match action {
            PhysicalAction::Throw { target, .. } | PhysicalAction::Shove { target, .. }
                if target.is_mobile() =>
            {
                let snapshot = self.world.mobile_snapshot(target).ok();
                snapshot.map(|snap| (self.others_in_view(&snap), self.items_in_view(&snap)))
            }
            PhysicalAction::Leap { .. } => {
                let snapshot = self.world.mobile_snapshot(actor).ok();
                snapshot.map(|snap| (self.others_in_view(&snap), self.items_in_view(&snap)))
            }
            _ => None,
        };
        let stood = self.world.mobile_snapshot(actor).ok();
        let thrown_from = match action {
            PhysicalAction::Throw { target, .. } if !target.is_mobile() => {
                let root = self.world.item_root(target).ok();
                root.and_then(|root| self.place_of(target, root))
            }
            _ => None,
        };
        // The blow may break it, and whatever is where it lands, which may be short of a wall.
        let mut breakable = match action {
            PhysicalAction::Throw { target, dest } => self.noted(|world| {
                let mut struck = vec![target];
                let terrain = self.config.terrain.as_deref();
                if let Some(thrower) = &stood
                    && let Ok(lands) = clamp_throw_dest(world, terrain, actor, target, dest)
                {
                    let there = world.grid();
                    struck.extend(there.entities_in_range(thrower.facet, lands, 0));
                }
                world.matter_in(struck)
            }),
            _ => Vec::new(),
        };
        let actor_session = self.serial_to_session.get(&actor).copied();
        let carried_before = matches!(action, PhysicalAction::Throw { .. })
            .then(|| actor_session.map(|_| crate::weight::carried(&self.world, actor)))
            .flatten();

        // Whoever was held and got free this tick is shown so before anyone takes hold of it again.
        if matches!(action, PhysicalAction::Grapple { .. }) {
            self.run_grapples().await;
        }
        self.apply_command(GameCommand::PerformAction { actor, action })?;

        match action {
            PhysicalAction::Throw { target, .. } => {
                if let Some((in_view_before, mut items_before)) = moved {
                    // `show_losses` takes these off its screen, and shows what they held.
                    let broken = breakable
                        .iter()
                        .filter(|was| !self.world.contains(was.item));
                    for was in broken {
                        items_before.remove(&was.item);
                        items_before.extend(&was.held);
                    }
                    let _ = self.interrupt_execution(target).await;
                    self.sync_forced_mobile_move(target, &in_view_before, &items_before)
                        .await;
                } else if self.world.contains(target) {
                    self.show_thrown_item(target, thrown_from).await;
                    // It may break the very container that it was thrown out of.
                    for was in &mut breakable {
                        was.held.retain(|&item| item != target);
                    }
                    if let (Some(session), Some(before)) = (actor_session, carried_before) {
                        let was_worn = matches!(thrown_from, Some(Place::Worn(_)));
                        if was_worn || crate::weight::carried(&self.world, actor) != before {
                            self.send_status(session, actor, actor).await;
                        }
                    }
                }
                self.show_losses(breakable).await;
            }
            PhysicalAction::Shove { target, .. } => {
                let _ = self.interrupt_execution(target).await;
                if let Some((in_view_before, items_before)) = moved {
                    self.sync_forced_mobile_move(target, &in_view_before, &items_before)
                        .await;
                }
            }
            PhysicalAction::Scrutinize { target } => {
                if entity_visible_to(&self.world, actor, target)
                    && let Ok(report) = self.world.scrutinize_target(actor, target)
                {
                    self.tell_mobile(actor, &report.format_message()).await;
                    if target.is_mobile() {
                        let threat = threat_of(&self.world, target);
                        self.tell_mobile(actor, &format!("Threat: {threat}.")).await;
                    }
                }
            }
            PhysicalAction::Leap { .. } => {
                if let (Some((in_view, items)), Some(stood)) = (moved, stood) {
                    self.show_leap(actor, (stood.facet, stood.pos), &in_view, &items)
                        .await;
                }
            }
            PhysicalAction::Taunt { target } => {
                self.threats.taunted(target, actor, self.tick);
                self.announce_stamina(actor).await;
                self.reveal(actor).await;
            }
            PhysicalAction::Grapple { target } => self.took_hold(actor, target).await,
            PhysicalAction::LetGo => self.run_grapples().await,
        }
        Ok(())
    }
}
