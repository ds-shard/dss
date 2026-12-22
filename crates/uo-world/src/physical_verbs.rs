//! Universal physical verbs Phase A: `Throw`, `Shove`, and `Scrutinize` (RFC-0041 §3).
//!
//! `execute_perform_action` runs inside `command::execute` (pure, deterministic, replay-safe),
//! while `ShardState::perform_action` handles wire notifications and cancels active execution
//! casts when a target is shoved.

use tracing::warn;
use uo_data::{ClientData, StepOutcome};
use uo_ecsr::{CommandRejection, EcsrError, EcsrWorld, GameCommand, ItemRoot, PhysicalAction};
use uo_types::{Direction, Point3D, Serial};

use crate::command::CommandRules;
use crate::state::ShardState;

/// Pure command execution entry point for [`GameCommand::PerformAction`].
pub(crate) fn execute_perform_action(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    actor: Serial,
    action: PhysicalAction,
) -> Result<(), CommandRejection> {
    match action {
        PhysicalAction::Throw { target, dest } => {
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
    /// Applies [`GameCommand::PerformAction`] through the op-log and performs wire notifications
    /// and execution-cast interruption for shoves.
    #[allow(dead_code)]
    pub(crate) async fn perform_action(
        &mut self,
        actor: Serial,
        action: PhysicalAction,
    ) -> Result<(), CommandRejection> {
        let before_mobile_view = match action {
            PhysicalAction::Throw { target, .. } | PhysicalAction::Shove { target, .. } => self
                .world
                .mobile_snapshot(target)
                .ok()
                .map(|snap| self.others_in_view(&snap)),
            PhysicalAction::Scrutinize { .. } => None,
        };
        let before_item_ground = match action {
            PhysicalAction::Throw { target, .. } => match self.world.item_root(target) {
                Ok(ItemRoot::Ground { facet, pos, .. }) => Some((facet, pos)),
                _ => None,
            },
            _ => None,
        };

        self.apply_command(GameCommand::PerformAction { actor, action })?;

        match action {
            PhysicalAction::Throw { target, .. } => {
                if let Some(in_view_before) = before_mobile_view {
                    self.announce_move(target, &in_view_before).await;
                } else {
                    if let Some((facet, pos)) = before_item_ground {
                        self.remove_ground_item_from_view(facet, pos, target).await;
                    }
                    if self.world.contains(target) {
                        self.announce_item(target).await;
                    }
                }
            }
            PhysicalAction::Shove { target, .. } => {
                let _ = self.interrupt_execution(target).await;
                if let Some(in_view_before) = before_mobile_view {
                    self.announce_move(target, &in_view_before).await;
                }
            }
            PhysicalAction::Scrutinize { target } => {
                if let Ok(report) = self.world.scrutinize_target(actor, target) {
                    self.tell_mobile(actor, &report.format_message()).await;
                }
            }
        }
        Ok(())
    }
}
