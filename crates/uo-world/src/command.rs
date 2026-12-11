//! Applying [`GameCommand`]s to the world (RFC-0008 §2–3).
//!
//! The shard loop turns world-changing client packets into commands and applies each one here,
//! with no network and no session state, so a logged command can later be re-run on the same
//! build (RFC-0008 phase 3). Every world mutation the shard makes outside `progress` goes
//! through [`execute`].

use tracing::warn;
use uo_data::{ClientData, StepOutcome};
use uo_ecsr::{CommandRejection, EcsrWorld, GameCommand};
use uo_types::{Direction, Facet, Point3D, Serial};

/// What a command needs to know about the shard besides the world: the terrain (if loaded) and
/// where new characters appear.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandRules<'a> {
    /// Client terrain; `None` keeps the flat world where every step is accepted at constant Z.
    pub terrain: Option<&'a ClientData>,
    /// Configured spawn facet and tile.
    pub spawn: (Facet, Point3D),
}

impl CommandRules<'_> {
    /// Where a new character appears: the configured spawn, Z-snapped to terrain if loaded.
    pub(crate) fn spawn_point(&self) -> (Facet, Point3D) {
        let (facet, pos) = self.spawn;
        let z = self
            .terrain
            .and_then(|terrain| terrain.top_z(facet, pos.x, pos.y).ok().flatten())
            .unwrap_or(pos.z);
        (facet, Point3D::new(pos.x, pos.y, z))
    }

    /// With terrain loaded, resolves a *step* (facing already matches `direction`).
    ///
    /// Returns `None` for turns or without terrain (the ECS handles those), `Some(None)` when
    /// terrain blocks the step, and `Some(Some(pos))` with the terrain Z otherwise. A diagonal
    /// that would slide along a wall is rejected: the client predicted the diagonal tile, so
    /// silently moving elsewhere would desync its walker.
    fn resolve_terrain_step(
        &self,
        world: &EcsrWorld,
        mobile: Serial,
        direction: Direction,
    ) -> Option<Option<Point3D>> {
        let terrain = self.terrain?;
        let snapshot = world.mobile_snapshot(mobile).ok()?;
        if snapshot.direction != direction {
            return None;
        }
        let outcome = terrain
            .resolve_step(snapshot.facet, snapshot.pos, direction)
            .unwrap_or(StepOutcome::Blocked);
        Some(match outcome {
            StepOutcome::Stepped {
                position,
                direction: walked,
            } if walked == direction => Some(position),
            _ => None,
        })
    }
}

/// Applies `command` to `world` and returns the mobile it created
/// ([`GameCommand::EnterWorld`] or [`GameCommand::CreateCharacter`]), if any. A rejected command leaves the world unchanged, except
/// that a terrain step the world refuses halfway may already have turned the mobile.
pub(crate) fn execute(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    command: &GameCommand,
) -> Result<Option<Serial>, CommandRejection> {
    match command {
        GameCommand::EnterWorld { name } => {
            let (facet, pos) = rules.spawn_point();
            world
                .spawn_mobile(name.clone(), Some("Human"), facet, pos, None)
                .map(Some)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::LeaveWorld { mobile } => world
            .despawn(*mobile)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Move {
            mobile,
            direction,
            running,
        } => {
            match rules.resolve_terrain_step(world, *mobile, *direction) {
                Some(None) => return Err(CommandRejection::Blocked),
                Some(Some(position)) => world
                    .move_mobile(*mobile, *direction, *running)
                    .and_then(|snap| world.set_mobile_position(*mobile, snap.facet, position))
                    .map_err(|err| failed(command, &err))?,
                None => {
                    world
                        .move_mobile(*mobile, *direction, *running)
                        .map_err(|err| failed(command, &err))?;
                }
            }
            Ok(None)
        }
        GameCommand::CreateCharacter {
            account,
            slot,
            name,
        } => {
            let (facet, pos) = rules.spawn_point();
            world
                .spawn_character(*account, *slot, name.clone(), facet, pos)
                .map(Some)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::LogIn { mobile } => world
            .set_character_online(*mobile, true)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::LogOut { mobile } => world
            .set_character_online(*mobile, false)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetWarMode { mobile, war_mode } => world
            .set_war_mode(*mobile, *war_mode)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
    }
}

fn failed(command: &GameCommand, err: &dyn std::fmt::Display) -> CommandRejection {
    warn!(?command, %err, "world rejected command");
    CommandRejection::Failed
}
