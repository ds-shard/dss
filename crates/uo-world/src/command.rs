//! Applying [`GameCommand`]s to the world (RFC-0008 §2–3).
//!
//! The shard loop turns world-changing client packets into commands and applies each one here,
//! with no network and no session state, so a logged command can later be re-run on the same
//! build (RFC-0008 phase 3). Every world mutation the shard makes outside `progress` goes
//! through [`execute`].

use tracing::warn;
use uo_data::{ClientData, StepOutcome};
use uo_ecsr::{
    Body, CharacterLook, ClaimRecord, CommandRejection, Creature, DropTarget, EcsrWorld,
    GameCommand, Hue, Name, Skills, SnapshotComponent, Weight,
};
use uo_types::{Direction, Facet, Point3D, SKILL_COUNT, Serial};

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
/// ([`GameCommand::EnterWorld`], [`GameCommand::CreateCharacter`] or
/// [`GameCommand::SpawnCreature`]) or the item it placed ([`GameCommand::SpawnItem`]), if any.
/// A rejected command leaves the world unchanged, except that a terrain step the world refuses
/// halfway may already have turned the mobile.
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
            look,
        } => {
            if let Some(look) = look
                && !layers_are_distinct(look)
            {
                return Err(failed(command, &"two worn items share a layer"));
            }
            let skills = match look.as_ref().map(starting_skills).transpose() {
                Ok(skills) => skills.flatten(),
                Err(err) => return Err(failed(command, &err)),
            };
            let (facet, pos) = rules.spawn_point();
            let mobile = world
                .spawn_character(*account, *slot, name.clone(), facet, pos)
                .map_err(|err| failed(command, &err))?;
            if let Some(look) = look
                && let Err(err) = dress(world, mobile, look, skills)
            {
                // Undo the half-made character, so a rejection still leaves nothing behind.
                let _ = world.delete_character(mobile);
                return Err(failed(command, &err));
            }
            Ok(Some(mobile))
        }
        GameCommand::DeleteCharacter { mobile } => world
            .delete_character(*mobile)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::LogIn { mobile } => world
            .set_character_online(*mobile, true)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::LogOut { mobile } => world
            .set_character_online(*mobile, false)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetSkillLock {
            mobile,
            skill,
            lock,
        } => world
            .set_skill_lock(*mobile, *skill, *lock)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SpawnCreature {
            name,
            body,
            hue,
            facet,
            at,
            home,
            range,
            temper,
        } => {
            let mobile = world
                .spawn_mobile(name.clone(), None, *facet, *at, Some(*body))
                .map_err(|err| failed(command, &err))?;
            let creature = Creature {
                home: *home,
                range: *range,
                temper: *temper,
            };
            if let Err(err) = world
                .set_body(mobile, *body, *hue)
                .and_then(|()| world.set_creature(mobile, creature))
            {
                let _ = world.despawn(mobile);
                return Err(failed(command, &err));
            }
            Ok(Some(mobile))
        }
        GameCommand::DefineItemType {
            item_type,
            name,
            graphic,
            hue,
            weight,
        } => world
            .define_item_type(
                item_type,
                &[
                    SnapshotComponent::Name(Name(name.clone())),
                    SnapshotComponent::Body(Body(*graphic)),
                    SnapshotComponent::Hue(Hue(*hue)),
                    SnapshotComponent::Weight(Weight(*weight)),
                ],
            )
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SpawnItem {
            item_type,
            facet,
            at,
            amount,
            hue,
        } => world
            .spawn_ground_item(item_type, *facet, *at, *amount, *hue)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetWarMode { mobile, war_mode } => world
            .set_war_mode(*mobile, *war_mode)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::LiftItem { mobile, item } => world
            .lift_item(*mobile, *item)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::DropItem {
            mobile,
            item,
            target,
        } => match *target {
            DropTarget::Ground { facet, pos } => world
                .drop_item_on_ground(*mobile, *item, facet, pos)
                .map(|()| None)
                .map_err(|err| failed(command, &err)),
            DropTarget::Container { container } => world
                .drop_item_in_container(*mobile, *item, container)
                .map(|()| None)
                .map_err(|err| failed(command, &err)),
        },
        GameCommand::EquipItem {
            mobile,
            item,
            wearer,
            layer,
        } => world
            .equip_item_as(*mobile, *item, *wearer, *layer)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::IssueDocument {
            issuer,
            prefab,
            name,
            subject,
            beneficiary,
            obligation_amount,
            claim_label,
            placement,
        } => world
            .issue_document(
                *issuer,
                prefab.as_deref(),
                name.clone(),
                ClaimRecord {
                    subject: *subject,
                    beneficiary: *beneficiary,
                    obligation_amount: *obligation_amount,
                    claim_label: claim_label.clone(),
                    revoked: false,
                },
                *placement,
            )
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::SealDocument { issuer, document } => world
            .seal_document(*issuer, *document)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ForgeDocument {
            forger,
            purported_issuer,
            prefab,
            name,
            subject,
            beneficiary,
            obligation_amount,
            claim_label,
            forged_quality,
            placement,
        } => world
            .forge_document(
                *forger,
                *purported_issuer,
                prefab.as_deref(),
                name.clone(),
                ClaimRecord {
                    subject: *subject,
                    beneficiary: *beneficiary,
                    obligation_amount: *obligation_amount,
                    claim_label: claim_label.clone(),
                    revoked: false,
                },
                *forged_quality,
                *placement,
            )
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::BreakSeal { actor, document } => world
            .break_seal(*actor, *document)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::DestroyDocument { actor, document } => world
            .destroy_document(*actor, *document)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::VerifyClaim {
            verifier,
            document,
            scrutiny_skill,
        } => {
            if !world.contains(*verifier) {
                return Err(failed(command, &"unknown verifier"));
            }
            match world.inspect_claim(*document, *scrutiny_skill) {
                Ok(inspection) if inspection.appears_enforceable => Ok(None),
                Ok(_) => Err(CommandRejection::Failed),
                Err(err) => Err(failed(command, &err)),
            }
        }
    }
}

/// Whether every item of `look` goes on its own layer.
fn layers_are_distinct(look: &CharacterLook) -> bool {
    let mut layers: Vec<u8> = look.worn.iter().map(|w| w.layer.to_wire()).collect();
    layers.sort_unstable();
    layers.windows(2).all(|pair| pair[0] != pair[1])
}

/// The [`Skills`] a new character starts with, or why `look` cannot give them: a skill id past
/// the last skill or the same skill twice.
fn starting_skills(look: &CharacterLook) -> Result<Option<Skills>, String> {
    if look.skills.is_empty() {
        return Ok(None);
    }
    let mut skills = Skills::default();
    let mut seen = [false; SKILL_COUNT];
    for &(skill, base) in &look.skills {
        let index = usize::from(skill);
        match seen.get_mut(index) {
            None => return Err(format!("no skill has id {skill}")),
            Some(true) => return Err(format!("skill {skill} given twice")),
            Some(seen) => *seen = true,
        }
        skills.0[index].base = base;
    }
    Ok(Some(skills))
}

/// Gives a new character its body, hue, stats, starting clothes and starting skills.
fn dress(
    world: &mut EcsrWorld,
    mobile: Serial,
    look: &CharacterLook,
    skills: Option<Skills>,
) -> Result<(), uo_ecsr::EcsrError> {
    world.set_body(mobile, look.body, look.hue)?;
    world.set_stats(mobile, look.stats)?;
    if let Some(skills) = skills {
        world.set_skills(mobile, skills)?;
    }
    for worn in &look.worn {
        world.spawn_worn(
            mobile,
            format!("{:?}", worn.layer),
            worn.layer,
            worn.graphic,
            worn.hue,
        )?;
    }
    Ok(())
}

fn failed(command: &GameCommand, err: &dyn std::fmt::Display) -> CommandRejection {
    warn!(?command, %err, "world rejected command");
    CommandRejection::Failed
}
