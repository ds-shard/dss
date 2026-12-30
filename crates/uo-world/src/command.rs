//! Applying [`GameCommand`]s to the world (RFC-0008 §2–3).
//!
//! The shard loop turns world-changing client packets into commands and applies each one here,
//! with no network and no session state, so a logged command can later be re-run on the same
//! build (RFC-0008 phase 3). Every world mutation the shard makes outside `progress` goes
//! through [`execute`].

use std::collections::BTreeSet;

use tracing::warn;
use uo_data::{ClientData, StepOutcome};
use uo_ecsr::{
    Body, CharacterLook, ClaimRecord, CommandRejection, Creature, CreatureStats, DropTarget,
    EcsrWorld, GameCommand, Hue, MindAction, Name, RuleKey, Skills, SnapshotComponent, Temper,
    Vitals, Weight, WornLook,
};
use uo_types::{Direction, Facet, Layer, Notoriety, Point3D, Serial, skill_ids};

use crate::body_scale::melee_reach_of;
use crate::content::Content;
use crate::minds::thinkers;

/// Maximum age (in simulation ticks) of an `ObservationDigest` before a [`GameCommand::MindAct`]
/// is rejected as [`CommandRejection::StaleMindCommand`].
pub const MAX_MIND_STALENESS_TICKS: u64 = 50;

/// What a command needs to know about the shard besides the world: the terrain (if loaded),
/// where new characters appear, and the deterministic simulation tick.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandRules<'a> {
    /// Client terrain; `None` keeps the flat world where every step is accepted at constant Z.
    pub terrain: Option<&'a ClientData>,
    /// Configured spawn facet and tile.
    pub spawn: (Facet, Point3D),
    /// Current simulation tick (from `ShardState::tick` live or `LoggedCommand::tick` on replay).
    pub tick: u64,
    /// Validated world content (RFC-0055 step 1a).
    pub content: &'a Content,
}

impl CommandRules<'_> {
    /// Where a new character appears: the configured spawn, Z-snapped to terrain if loaded.
    pub(crate) fn spawn_point(&self) -> (Facet, Point3D) {
        let (facet, pos) = self.spawn;
        let z = self
            .terrain
            .and_then(|terrain| terrain.rest_z(facet, pos.x, pos.y, pos.z).ok().flatten())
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

    /// Which steps the body of `mobile` could take from where it stands, in the order of
    /// [`Direction::ALL`]: neither the world nor the terrain would refuse them.
    pub(crate) fn open_ways(&self, world: &EcsrWorld, mobile: Serial) -> [bool; 8] {
        let mut open = Direction::ALL.map(|way| world.step_target(mobile, way).is_ok());
        if let (Some(terrain), Ok(stands)) = (self.terrain, world.mobile_snapshot(mobile)) {
            let landed = terrain.steps_from(stands.facet, stands.pos);
            for (open, landed) in open.iter_mut().zip(landed.unwrap_or_default()) {
                *open &= landed.is_some();
            }
        }
        open
    }
}

/// Applies `command` to `world` and returns the mobile it created
/// ([`GameCommand::EnterWorld`], [`GameCommand::CreateCharacter`] or
/// [`GameCommand::SpawnCreature`]) or the item it placed ([`GameCommand::SpawnItem`],
/// [`GameCommand::GiveWornItem`]) or the stack it filled ([`GameCommand::Gather`]), the stack it
/// made ([`GameCommand::Craft`]), the mount item it put on ([`GameCommand::Mount`]) or the mount
/// it put down ([`GameCommand::Dismount`]), the Labyrinth cycle it opened
/// ([`GameCommand::StartLabyrinthCycle`]) or the essence it laid
/// ([`GameCommand::SpawnEssenceDrop`]), if any.
/// A rejected command leaves the world unchanged, except that a terrain step the world refuses
/// halfway may already have turned the mobile.
pub(crate) fn execute(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    command: &GameCommand,
) -> Result<Option<Serial>, CommandRejection> {
    for doer in doers(command).into_iter().flatten() {
        awake(world, doer).map_err(|err| failed(command, &err))?;
    }
    match command {
        GameCommand::EnterWorld { name } => {
            let (facet, pos) = rules.spawn_point();
            world
                .spawn_mobile(name.clone(), Some("Human"), facet, pos, None)
                .map(Some)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::LeaveWorld { mobile } => world
            .leave_world(*mobile)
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
                    .map_err(|err| match err {
                        uo_ecsr::EcsrError::NarrowPassageBlocked(_)
                        | uo_ecsr::EcsrError::Barred(_)
                        | uo_ecsr::EcsrError::Grappled(_) => CommandRejection::Blocked,
                        _ => failed(command, &err),
                    })?,
                None => {
                    world
                        .move_mobile(*mobile, *direction, *running)
                        .map_err(|err| match err {
                            uo_ecsr::EcsrError::NarrowPassageBlocked(_)
                            | uo_ecsr::EcsrError::Barred(_)
                            | uo_ecsr::EcsrError::Grappled(_) => CommandRejection::Blocked,
                            _ => failed(command, &err),
                        })?;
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
                && !layers_are_distinct(&look.worn)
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
            .and_then(|()| world.resume_rest(*mobile, rules.tick))
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::LogOut { mobile } => world
            .set_character_online(*mobile, false)
            .and_then(|()| world.pause_rest(*mobile, rules.tick))
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetSkillLock {
            mobile,
            skill,
            lock,
        } => {
            if rules.content.skills.get(*skill).is_none() {
                return Err(CommandRejection::Failed);
            }
            world
                .set_skill_lock(*mobile, *skill, *lock)
                .map(|()| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::GainSkill {
            mobile,
            skill,
            amount,
            lower,
        } => {
            if rules.content.skills.get(*skill).is_none() {
                return Err(CommandRejection::Failed);
            }
            world
                .gain_skill(*mobile, *skill, *amount, *lower, rules.tick)
                .map(|_| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::DecaySkill {
            mobile,
            skill,
            amount,
            floor,
        } => {
            if rules.content.skills.get(*skill).is_none() {
                return Err(CommandRejection::Failed);
            }
            world
                .decay_skill(*mobile, *skill, *amount, *floor, rules.tick)
                .map(|_| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::SetStatLock { mobile, stat, lock } => world
            .set_stat_lock(*mobile, *stat, *lock)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::GainStat {
            mobile,
            stat,
            atrophy,
        } => world
            .gain_stat(*mobile, *stat, *atrophy)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SpawnCreature {
            name,
            key,
            body,
            hue,
            facet,
            at,
            home,
            range,
            temper,
            stats,
        } => {
            if let Some(stats) = stats
                && let Err(reason) = check_creature_stats(stats)
            {
                return Err(failed(command, &reason));
            }
            let mobile = world
                .spawn_mobile(name.clone(), None, *facet, *at, Some(*body))
                .map_err(|err| failed(command, &err))?;
            let creature = Creature {
                home: *home,
                range: *range,
                temper: *temper,
                damage: stats.as_ref().map(|stats| stats.damage),
            };
            if let Err(err) = world
                .set_body(mobile, *body, *hue)
                .and_then(|()| world.set_creature(mobile, creature))
                .and_then(|()| set_rule_key(world, mobile, key.as_ref()))
                .and_then(|()| match stats {
                    Some(stats) => make_creature(world, mobile, stats),
                    None => Ok(()),
                })
            {
                let _ = world.despawn(mobile);
                return Err(failed(command, &err));
            }
            Ok(Some(mobile))
        }
        GameCommand::SpawnNpc {
            name,
            key,
            body,
            hue,
            facet,
            at,
            home,
            range,
            outfit,
        } => {
            if !layers_are_distinct(outfit) {
                return Err(failed(command, &"two worn items share a layer"));
            }
            let mobile = world
                .spawn_mobile(name.clone(), None, *facet, *at, Some(*body))
                .map_err(|err| failed(command, &err))?;
            let creature = Creature {
                home: *home,
                range: *range,
                temper: Temper::Calm,
                // A banker or vendor never fights: it is invulnerable (RFC-0026).
                damage: None,
            };
            let dressed = world
                .set_body(mobile, *body, *hue)
                .and_then(|()| world.set_creature(mobile, creature))
                .and_then(|()| set_rule_key(world, mobile, key.as_ref()))
                .and_then(|()| world.set_notoriety(mobile, Notoriety::Invulnerable))
                .and_then(|()| {
                    outfit.iter().try_for_each(|worn| {
                        give_worn_item(world, mobile, worn.layer, worn.graphic, worn.hue)
                            .map(|_| ())
                    })
                });
            if let Err(err) = dressed {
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
        GameCommand::DefineMagicStone {
            item_type,
            name,
            graphic,
            hue,
            weight,
            grade,
        } => world
            .define_magic_stone(item_type, (name, *graphic, *hue, *weight), *grade)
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
        GameCommand::SpawnItemIn {
            item_type,
            container,
            at,
            amount,
            hue,
        } => world
            .spawn_item_in(item_type, *container, *at, *amount, *hue)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::Buy {
            buyer,
            vendor,
            paid,
            into,
            wares,
        } => world
            .vendor_exchange(*buyer, *vendor, paid, *into, wares)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Gather {
            mobile,
            item_type,
            amount,
            into,
            joins,
            at,
        } => world
            .gather(*mobile, item_type, *amount, *into, *joins, *at)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::Sell {
            seller,
            vendor,
            sold,
            into,
            paid,
        } => world
            .vendor_exchange(*seller, *vendor, sold, *into, paid)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Trade { first, second } => world
            .trade(first, second)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Craft { mobile, used, made } => world
            .craft(*mobile, used, made.as_ref())
            .map_err(|err| failed(command, &err)),
        GameCommand::SetWarMode { mobile, war_mode } => world
            .set_war_mode(*mobile, *war_mode)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetRuleKey { entity, key } => world
            .set_rule_key(*entity, key.clone())
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetBodyScale { mobile, scale_pct } => world
            .set_body_scale(*mobile, *scale_pct)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetNarrowPassages { facet, passages } => world
            .set_narrow_passages(*facet, passages)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::HangDoors {
            item_type,
            facet,
            doors,
        } => world
            .hang_doors(item_type, *facet, doors)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetDoor { door, open } => world
            .set_door(*door, *open)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ClearAway { item } => world
            .clear_away(*item)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetFloorPlan { facet, plan } => world
            .set_floor_plan(*facet, plan)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RaiseStructure {
            facet,
            origin,
            rotation,
            plan,
        } => world
            .raise_structure(*facet, *origin, *rotation, plan)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetWallPortal { portal, state } => world
            .set_wall_portal(*portal, *state)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::StrikeWall { wall, damage } => world
            .strike_wall(*wall, *damage)
            .map_err(|err| failed(command, &err)),
        GameCommand::SettleAir => world
            .settle_air()
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RepairWall { wall, amount } => world
            .repair_wall(*wall, *amount)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::DemolishStructure { structure } => world
            .demolish_structure(*structure)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::InjectCellAtmosphere {
            cell,
            smoke_delta,
            heat_delta_milli_c,
        } => world
            .inject_cell_atmosphere(*cell, *smoke_delta, *heat_delta_milli_c)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::StepStructureAtmosphere => world
            .step_structure_atmosphere()
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ApplyAtmosphereHazard { mobile, damage } => world
            .apply_atmosphere_hazard_damage(*mobile, *damage)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Tell {
            teller,
            hearers,
            said,
            stance,
            tick,
        } => world
            .tell(*teller, hearers, *said, *stance, *tick)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::RaiseBarrier {
            item_type,
            facet,
            tiles,
        } => world
            .raise_barrier(item_type, *facet, tiles)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::PerformAction { actor, action } => {
            crate::physical_verbs::execute_perform_action(world, rules, *actor, *action)
                .map(|()| None)
        }
        GameCommand::Attack { mobile, target } => world
            .set_combatant(*mobile, *target)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Strike {
            attacker,
            defender,
            damage,
        } => strike(world, *attacker, *defender, *damage, rules.tick)
            .map_err(|err| failed(command, &err)),
        GameCommand::Teleport { mobile, facet, to } => {
            world
                .set_mobile_position(*mobile, *facet, *to)
                .map_err(|err| failed(command, &err))?;
            Ok(None)
        }
        GameCommand::Resurrect { mobile } => resurrect(world, *mobile)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Regenerate {
            mobile,
            hits,
            stam,
            mana,
        } => world
            .regenerate(*mobile, *hits, *stam, *mana)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Tire { mobile, stam } => world
            .tire(*mobile, *stam)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Eat {
            mobile,
            item,
            fill,
            stam,
        } => {
            standing(world, *mobile).map_err(|err| failed(command, &err))?;
            let hunger = world
                .hunger_of(*mobile)
                .map_err(|err| failed(command, &err))?;
            if hunger >= uo_ecsr::HUNGER_MAX {
                return Err(failed(command, &"too full to eat"));
            }
            world
                .consume_item(*item)
                .map_err(|err| failed(command, &err))?;
            world
                .set_hunger(*mobile, hunger.saturating_add(*fill))
                .map_err(|err| failed(command, &err))?;
            world
                .regenerate(*mobile, 0, *stam, 0)
                .map(|_| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::Hide {
            mobile,
            stealth_steps,
        } => {
            living(world, *mobile).map_err(|err| failed(command, &err))?;
            let war = world
                .mobile_snapshot(*mobile)
                .map_err(|err| failed(command, &err))?
                .war_mode;
            if war {
                world
                    .set_war_mode(*mobile, false)
                    .map_err(|err| failed(command, &err))?;
            }
            world
                .hide(*mobile, *stealth_steps)
                .map(|_| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::Reveal { mobile } => match world.reveal(*mobile) {
            Ok(true) => Ok(None),
            Ok(false) => Err(failed(command, &"not hidden")),
            Err(err) => Err(failed(command, &err)),
        },
        GameCommand::GrowHungry { mobile } => {
            let hunger = world
                .hunger_of(*mobile)
                .map_err(|err| failed(command, &err))?;
            if hunger == 0 {
                return Err(failed(command, &"already starving"));
            }
            world
                .set_hunger(*mobile, hunger - 1)
                .map(|_| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::ConsumeItem { mobile, item } => {
            standing(world, *mobile).map_err(|err| failed(command, &err))?;
            world
                .consume_item(*item)
                .map(|_| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::DrinkMiasmaAntidote {
            mobile,
            item,
            until_tick,
        } => world
            .drink_miasma_antidote(*mobile, *item, *until_tick)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Restore {
            actor,
            patient,
            hits,
            stam,
            mana,
        } => {
            standing(world, *actor).map_err(|err| failed(command, &err))?;
            world
                .regenerate(*patient, *hits, *stam, *mana)
                .map(|_| None)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::DecayCorpse { item } => world
            .decay_corpse(*item)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::CountMurder { murderer, .. } => world
            .count_murder(*murderer)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::DespawnCreature { mobile } => world
            .despawn_creature(*mobile)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Tame { tamer, creature } => world
            .tame(*creature, *tamer)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::OrderPet { master, pet, order } => world
            .order_pet(*master, *pet, *order)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ReleasePet { master, pet } => world
            .release_pet_of(*master, *pet)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Mount { rider, mount } => world
            .mount(*rider, *mount)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::Dismount { rider } => world
            .dismount(*rider)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::StablePet {
            master,
            pet,
            keeper,
            cost_stones,
            paid,
        } => world
            .stable_pet(*master, *pet, *keeper, *cost_stones, paid)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ClaimPet { master, pet } => world
            .claim_pet(*master, *pet)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RenamePet { master, pet, name } => world
            .rename_pet(*master, *pet, name)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::Poison { mobile, level, .. } => {
            poison(world, *mobile, *level).map_err(|err| failed(command, &err))?;
            Ok(None)
        }
        GameCommand::PoisonDamage {
            mobile,
            damage,
            source,
        } => poison_damage(world, *mobile, *damage, *source, rules.tick)
            .map_err(|err| failed(command, &err)),
        GameCommand::CurePoison { actor, mobile } => {
            // Poison that wears off is logged as `mobile` curing itself, which it does lying
            // down too.
            let able = if actor == mobile { living } else { standing };
            able(world, *actor).map_err(|err| failed(command, &err))?;
            match world.cure(*mobile) {
                Ok(true) => Ok(None),
                Ok(false) => Err(failed(command, &"not poisoned")),
                Err(err) => Err(failed(command, &err)),
            }
        }
        GameCommand::EnlistExplorer { mobile } => world
            .enlist_explorer(*mobile)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RestoreSoulPower { explorer, amount } => world
            .restore_soul_power(*explorer, *amount)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetResting { explorer, resting } => {
            let done = if *resting {
                world.begin_rest(*explorer, rules.tick)
            } else {
                world.end_rest(*explorer)
            };
            done.map(|()| None).map_err(|err| failed(command, &err))
        }
        GameCommand::KnockoutMobile {
            mobile,
            attacker,
            wake_tick,
        } => world
            .knock_out(*mobile, *attacker, rules.tick, *wake_tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ReviveDowned { mobile, rescuer } => world
            .revive_downed(*mobile, *rescuer, rules.tick)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ExecuteDowned { attacker, victim } => {
            execute_downed(world, *attacker, *victim, rules.tick)
                .map_err(|err| failed(command, &err))
        }
        GameCommand::RecoverKnockoutCharge {
            mobile,
            cost_stones,
            paid,
        } => world
            .recover_knockout_charge(*mobile, *cost_stones, paid)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RecordFirstKill {
            explorer,
            species_prefab,
            xp_awarded,
        } => world
            .record_first_kill(*explorer, species_prefab, *xp_awarded)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::CountSpeciesKill {
            explorer,
            species_prefab,
        } => world
            .count_species_kill(*explorer, species_prefab)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::AwardAchievement {
            explorer,
            xp_awarded,
            ..
        } => world
            .award_xp(*explorer, *xp_awarded)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::StartLabyrinthCycle {
            cycle_id,
            plaza,
            blue_at,
            red_at,
            floor1_seed,
        } => world
            .start_labyrinth_cycle(
                uo_ecsr::LabyrinthStart {
                    cycle_id: *cycle_id,
                    plaza: *plaza,
                    blue_at: *blue_at,
                    red_at: *red_at,
                    floor1_seed: *floor1_seed,
                },
                rules.tick,
            )
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetPortalState { portal, open } => world
            .set_portal_open(*portal, *open)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::StandDescent { at } => world
            .stand_descent(*at)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::StandAscent { at } => world
            .stand_ascent(*at)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::ClearFloor { facet } => world
            .clear_floor(*facet)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::EnterPortal {
            mobile,
            portal,
            dest_pos,
        } => world
            .enter_portal(*mobile, *portal, *dest_pos, rules.tick)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ExpelFloor {
            facet,
            to_facet,
            to_pos,
        } => world
            .expel_floor(*facet, *to_facet, *to_pos, rules.tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::DefineEssence {
            name,
            props,
            graphic,
            hue,
        } => world
            .define_essence(name, *props, *graphic, *hue)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SpawnEssenceDrop {
            prefab,
            facet,
            pos,
            expires_tick,
        } => world
            .spawn_essence_drop(prefab, *facet, *pos, *expires_tick)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::FadeEssence { essence } => world
            .fade_essence(*essence, rules.tick)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::AbsorbEssence { explorer, essence } => world
            .absorb_essence(*explorer, *essence, rules.tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::AdvanceEssenceTaming {
            explorer,
            essence,
            delta,
        } => world
            .advance_essence_taming(*explorer, *essence, *delta)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::OpenRift {
            explorer,
            at,
            cost_stones,
            paid,
        } => world
            .open_rift(*explorer, *at, *cost_stones, paid, rules.tick)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::CloseRift { portal } => world
            .close_rift(*portal)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::OpenRiftExit { facet, at, far_end } => world
            .open_rift_exit(*facet, *at, *far_end, rules.tick)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::AssessAnnualTax {
            polity,
            resident,
            amount,
        } => world
            .assess_annual_tax(*polity, *resident, *amount)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::PayTax {
            resident,
            polity,
            amount,
            paid,
        } => world
            .pay_tax(*resident, *polity, *amount, paid)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RepairGear {
            mobile,
            item,
            cost_stones,
            paid,
        } => world
            .repair_gear(*mobile, *item, *cost_stones, paid)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::ChargeFragmentStone {
            item,
            charges,
            lookback_ticks,
        } => world
            .set_fragment_stone(
                *item,
                uo_ecsr::FragmentStone {
                    charges: *charges,
                    lookback_ticks: *lookback_ticks,
                },
            )
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::InspectFragmentStone {
            mobile,
            stone,
            target_tick,
            radius: _,
        } => world
            .inspect_fragment_stone(*mobile, *stone, *target_tick, rules.tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RemoveEssence {
            explorer,
            essence,
            temple_fee,
            paid,
        } => world
            .pay_to_remove_essence(*explorer, *essence, *temple_fee, paid)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::CastEssenceActive {
            explorer,
            essence,
            active_slot,
            target,
            taming_delta,
        } => world
            .cast_essence_active(
                *explorer,
                *essence,
                *active_slot,
                *target,
                *taming_delta,
                rules.tick,
            )
            .map(|outcome| outcome.corpse)
            .map_err(|err| failed(command, &err)),
        GameCommand::CastInnateActive {
            creature,
            color,
            grade,
            target,
        } => world
            .cast_innate_active(*creature, *color, *grade, *target, rules.tick)
            .map_err(|err| failed(command, &err)),
        GameCommand::SpawnMirrorSpirit {
            name,
            body,
            material_facet,
            mirror_facet,
            at,
            phase_hue,
            anchor_strength,
        } => world
            .spawn_mirror_spirit(
                name.clone(),
                *body,
                *material_facet,
                *mirror_facet,
                *at,
                *phase_hue,
                *anchor_strength,
            )
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::EntangleEntities { a, b } => world
            .entangle_entities(*a, *b)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SeverEntanglement { a, b } => world
            .sever_entanglement(*a, *b)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::PerturbMirror {
            anchor,
            intensity,
            reason: _,
        } => world
            .propagate_mirror_perturbation(*anchor, *intensity)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::StepMirrorPhase { decay } => {
            let _ = world.step_mirror_resonance(*decay);
            Ok(None)
        }
        GameCommand::ApplyStimulus {
            facet,
            at,
            radius,
            target,
            kind,
            intensity,
            tick,
        } => world
            .apply_stimulus(*facet, *at, *radius, *target, *kind, *intensity, *tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::StepChemistryTick { tick } => world
            .step_chemistry(*tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::PlaceTerrainMark {
            facet,
            at,
            mark_kind,
            intensity,
            created_tick,
            decay_ticks,
        } => world
            .place_terrain_mark(
                *facet,
                *at,
                *mark_kind,
                *intensity,
                *created_tick,
                *decay_ticks,
            )
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::DefineMaterialPrefab {
            name,
            display_name,
            graphic,
            hue,
            weight,
            props,
        } => world
            .define_material_prefab(name, display_name, *graphic, *hue, *weight, *props)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SpawnCollective { name, kind } => world
            .spawn_collective(name.clone(), kind.clone())
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::SpawnCrisis {
            name,
            facet,
            center,
            radius,
            intensity,
            stage,
        } => world
            .spawn_crisis(name.clone(), *facet, *center, *radius, *intensity, *stage)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetSocialRelation {
            subject,
            target,
            relation,
        } => world
            .set_social_relation(*subject, *target, *relation)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RemoveSocialRelation {
            subject,
            target,
            kind,
        } => world
            .remove_social_relation(*subject, *target, *kind)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetCrisisStage {
            crisis,
            stage,
            intensity,
        } => world
            .set_crisis_stage(*crisis, *stage, *intensity)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::RecomputeCollectiveAggregates { collective } => world
            .recompute_collective_aggregates(*collective)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::AssignMind {
            mobile,
            tier,
            budget,
            plan_due_tick,
        } => world
            .assign_mind(*mobile, *tier, *budget, *plan_due_tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::SetMindTier {
            mobile, new_tier, ..
        } => world
            .set_mind_tier(*mobile, *new_tier)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        GameCommand::MindAct {
            mobile,
            based_on_tick,
            action,
            cause,
        } => execute_mind_act(
            world,
            rules,
            *mobile,
            *based_on_tick,
            action,
            &cause.provider,
        ),
        GameCommand::RecordChronicle {
            chronicler,
            facet,
            at,
            title,
            body,
            source_op_id,
        } => world
            .spawn_chronicle_book(
                *chronicler,
                *facet,
                *at,
                title.clone(),
                body.clone(),
                rules.tick,
                *source_op_id,
            )
            .map(Some)
            .map_err(|err| failed(command, &err)),
        GameCommand::LiftItem {
            mobile,
            item,
            amount,
        } => world
            .lift_part(*mobile, *item, *amount)
            .map(|(_, remainder)| remainder)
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
            DropTarget::Container { container, pos } => world
                .drop_item_in_container(*mobile, *item, container, pos)
                .map(|()| None)
                .map_err(|err| failed(command, &err)),
            DropTarget::Stack { stack } => world
                .drop_item_on_stack(*mobile, *item, stack)
                .map(|()| None)
                .map_err(|err| failed(command, &err)),
        },
        GameCommand::ReturnHeldItem { mobile } => match world.rollback_held_item(*mobile) {
            Ok(Some(_)) => Ok(None),
            Ok(None) => Err(failed(command, &"nothing on the cursor to return")),
            Err(err) => Err(failed(command, &err)),
        },
        GameCommand::GiveWornItem {
            mobile,
            layer,
            graphic,
            hue,
        } => give_worn_item(world, *mobile, *layer, *graphic, *hue)
            .map(Some)
            .map_err(|err| failed(command, &err)),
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

fn execute_mind_act(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    mobile: Serial,
    based_on_tick: u64,
    action: &MindAction,
    provider: &str,
) -> Result<Option<Serial>, CommandRejection> {
    if !world.contains(mobile) {
        return Err(CommandRejection::StaleMindCommand);
    }
    let Ok(Some(_mind)) = world.mind(mobile) else {
        return Err(CommandRejection::StaleMindCommand);
    };
    if based_on_tick > rules.tick
        || rules.tick.saturating_sub(based_on_tick) > MAX_MIND_STALENESS_TICKS
    {
        return Err(CommandRejection::StaleMindCommand);
    }

    match action {
        MindAction::AdjustOpinion { target, delta } => {
            if *target == mobile || !world.contains(*target) {
                return Err(CommandRejection::StaleMindCommand);
            }
            world
                .adjust_opinion(mobile, *target, *delta)
                .map_err(|err| {
                    warn!(%mobile, %target, %err, "mind AdjustOpinion rejected");
                    CommandRejection::StaleMindCommand
                })?;
        }
        MindAction::SetTrade { target } => {
            if *target == mobile || !world.contains(*target) {
                return Err(CommandRejection::StaleMindCommand);
            }
            world.set_trades_with(mobile, *target).map_err(|err| {
                warn!(%mobile, %target, %err, "mind SetTrade rejected");
                CommandRejection::StaleMindCommand
            })?;
        }
        MindAction::AdvanceCrisis { crisis, stage } => {
            let Ok(Some(current)) = world.crisis(*crisis) else {
                return Err(CommandRejection::StaleMindCommand);
            };
            if *stage <= current.stage {
                return Err(CommandRejection::StaleMindCommand);
            }
            world
                .set_crisis_stage(*crisis, *stage, None)
                .map_err(|_| CommandRejection::StaleMindCommand)?;
        }
        MindAction::Proclaim { text } => {
            if text.trim().is_empty() {
                return Err(CommandRejection::Failed);
            }
        }
        MindAction::AdjustRenown { target, delta } => {
            if !world.contains(*target) || world.mind(*target).ok().flatten().is_none() {
                return Err(CommandRejection::StaleMindCommand);
            }
            world
                .adjust_renown(*target, *delta)
                .map_err(|_| CommandRejection::StaleMindCommand)?;
        }
        MindAction::Address { to, line } => {
            if line.as_ref().is_some_and(|line| line.trim().is_empty()) {
                return Err(CommandRejection::Failed);
            }
            if !thinkers::may_address(world, mobile, *to) {
                return Err(CommandRejection::StaleMindCommand);
            }
        }
        MindAction::StepToward { direction, running } => {
            match rules.resolve_terrain_step(world, mobile, *direction) {
                Some(None) => return Err(CommandRejection::Blocked),
                Some(Some(position)) => world
                    .move_mobile(mobile, *direction, *running)
                    .and_then(|snap| world.set_mobile_position(mobile, snap.facet, position))
                    .map_err(|_| CommandRejection::StaleMindCommand)?,
                None => {
                    world
                        .move_mobile(mobile, *direction, *running)
                        .map_err(|_| CommandRejection::StaleMindCommand)?;
                }
            }
        }
    }

    if let Ok(Some(mut updated)) = world.mind(mobile) {
        updated.last_wake_tick = rules.tick;
        updated.plan_due_tick = rules
            .tick
            .saturating_add(crate::minds::default_plan_cadence(updated.tier));
        // The shard's own layers are free (RFC-0018 §1); a model's choice costs a call.
        if !matches!(provider, "rules" | "utility") && updated.budget_remaining > 0 {
            updated.budget_remaining -= 1;
        }
        let _ = world.set_mind(mobile, updated);
    }
    Ok(None)
}

/// Whether every item of `look` goes on its own layer.
fn layers_are_distinct(worn: &[WornLook]) -> bool {
    let mut layers: Vec<u8> = worn.iter().map(|w| w.layer.to_wire()).collect();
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
    let mut seen = BTreeSet::new();
    for &(skill, base) in &look.skills {
        if !seen.insert(skill) {
            return Err(format!("skill {skill} given twice"));
        }
        // A character made in the 58-skill era starts with none of its old skills (RFC-0046).
        if skill_ids::is_legacy(skill) {
            continue;
        }
        if skill >= skill_ids::CATALOG_LEN {
            return Err(format!("no skill has id {skill}"));
        }
        skills.set_base(skill, base);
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

/// Tells the rules by what to know `mobile`, just made, if by anything.
fn set_rule_key(
    world: &mut EcsrWorld,
    mobile: Serial,
    key: Option<&RuleKey>,
) -> Result<(), uo_ecsr::EcsrError> {
    key.map_or(Ok(()), |key| world.set_rule_key(mobile, key.clone()))
}

/// Gives an existing character an item worn on `layer`, unless something is
/// already worn there: a backfill for characters created before the item was
/// part of the starting outfit (the shard issues it with a backpack at login).
fn give_worn_item(
    world: &mut EcsrWorld,
    mobile: Serial,
    layer: Layer,
    graphic: u16,
    hue: u16,
) -> Result<Serial, uo_ecsr::EcsrError> {
    if world.worn_items(mobile)?.iter().any(|w| w.layer == layer) {
        return Err(uo_ecsr::EcsrError::LayerOccupied { mobile, layer });
    }
    world.spawn_worn(mobile, format!("{layer:?}"), layer, graphic, hue)
}

/// One melee blow (RFC-0023 §2): `defender` loses `damage` hits. Refused when either is gone, a
/// ghost or knocked out (only an execution reaches the fallen, RFC-0033 §6.1), `attacker` has no
/// hits left, they are on different facets or further apart than [`MELEE_REACH`], or `defender`
/// has none left. A blow that leaves no hits kills the defender (§6) and returns its corpse.
fn strike(
    world: &mut EcsrWorld,
    attacker: Serial,
    defender: Serial,
    damage: u16,
    tick: u64,
) -> Result<Option<Serial>, uo_ecsr::EcsrError> {
    let from = world.mobile_snapshot(attacker)?;
    let to = world.mobile_snapshot(defender)?;
    standing(world, attacker)?;
    standing(world, defender)?;
    if world.vitals_of(attacker)?.hits == 0 {
        return Err(uo_ecsr::EcsrError::NoHitsLeft(attacker));
    }
    if from.facet != to.facet
        || from.pos.chebyshev_distance(to.pos) > melee_reach_of(world, attacker)
    {
        return Err(uo_ecsr::EcsrError::OutOfReach { attacker, defender });
    }
    if to.notoriety == Notoriety::Invulnerable {
        return Err(uo_ecsr::EcsrError::Invulnerable(defender));
    }
    let hits = world.vitals_of(defender)?.hits;
    if hits == 0 {
        return Err(uo_ecsr::EcsrError::NoHitsLeft(defender));
    }
    let left = hits.saturating_sub(damage);
    world.set_hits(defender, left)?;
    if left > 0 {
        return Ok(None);
    }
    if world.is_explorer(defender) {
        return fall(world, defender, Some(attacker), tick);
    }
    world.kill(defender).map(Some)
}

/// `attacker` executes the downed `victim` (RFC-0033 §6.1): one charge drained and the
/// cooldown set; a victim with none left dies for good and leaves its corpse, as a fourth fall.
fn execute_downed(
    world: &mut EcsrWorld,
    attacker: Serial,
    victim: Serial,
    tick: u64,
) -> Result<Option<Serial>, uo_ecsr::EcsrError> {
    let cooldown_until = tick.saturating_add(uo_ecsr::EXECUTE_COOLDOWN_TICKS);
    match world.execute_downed(attacker, victim, tick, cooldown_until)? {
        uo_ecsr::KnockoutOutcome::Downed { .. } => Ok(None),
        uo_ecsr::KnockoutOutcome::Permadead => world.kill(victim).map(Some),
    }
}

/// An explorer left with no hits, by a blow or by poison (RFC-0033 §6.1, §6.3, RFC-0043 §3):
/// with a knockout charge left it lies `Downed` for [`uo_ecsr::DOWNED_TICKS`] and no corpse
/// falls; with none it dies for good, `cause` being who did it, if known, and its corpse and
/// gear stay where it fell (`kill` makes them; the ghost never rises again).
fn fall(
    world: &mut EcsrWorld,
    explorer: Serial,
    cause: Option<Serial>,
    tick: u64,
) -> Result<Option<Serial>, uo_ecsr::EcsrError> {
    let wake_tick = tick.saturating_add(uo_ecsr::DOWNED_TICKS);
    match world.knock_out(explorer, cause, tick, wake_tick)? {
        uo_ecsr::KnockoutOutcome::Downed { .. } => Ok(None),
        uo_ecsr::KnockoutOutcome::Permadead => world.kill(explorer).map(Some),
    }
}

/// Poisons a living `mobile` at `level` (RFC-0029 §1). Refused past
/// [`uo_ecsr::POISON_LEVEL_MAX`], when a poison as strong or stronger is already in it, or when
/// it lies knocked out (RFC-0043 §3).
fn poison(world: &mut EcsrWorld, mobile: Serial, level: u8) -> Result<(), String> {
    standing(world, mobile).map_err(|err| err.to_string())?;
    if level > uo_ecsr::POISON_LEVEL_MAX {
        return Err(format!("poison level {level} is out of range"));
    }
    if world
        .poison_of(mobile)
        .is_some_and(|current| current >= level)
    {
        return Err("a poison as strong is already active".to_string());
    }
    world.poison(mobile, level).map_err(|err| err.to_string())?;
    Ok(())
}

/// One pulse of poison (RFC-0029 §2): a poisoned `mobile` on its feet loses `damage` hits. A pulse
/// that leaves no hits kills it and returns its corpse; an explorer falls as it would to a blow
/// of `source`, who poisoned it (RFC-0043 §3).
fn poison_damage(
    world: &mut EcsrWorld,
    mobile: Serial,
    damage: u16,
    source: Option<Serial>,
    tick: u64,
) -> Result<Option<Serial>, String> {
    standing(world, mobile).map_err(|err| err.to_string())?;
    if world.poison_of(mobile).is_none() {
        return Err("not poisoned".to_string());
    }
    let hits = world.vitals_of(mobile).map_err(|err| err.to_string())?.hits;
    if hits == 0 {
        return Err("no hits left".to_string());
    }
    let left = hits.saturating_sub(damage);
    world
        .set_hits(mobile, left)
        .map_err(|err| err.to_string())?;
    if left > 0 {
        return Ok(None);
    }
    if world.is_explorer(mobile) {
        return fall(world, mobile, source, tick).map_err(|err| err.to_string());
    }
    world.kill(mobile).map(Some).map_err(|err| err.to_string())
}

/// Brings a ghost back with a tenth of its maximum hits (RFC-0023 §6).
fn resurrect(world: &mut EcsrWorld, mobile: Serial) -> Result<(), uo_ecsr::EcsrError> {
    let hits_max = world.vitals_of(mobile)?.hits_max;
    world.resurrect(mobile, hits_max / 10)
}

/// Refuses a mobile that is unknown or a ghost: only the living use items and heal.
fn living(world: &EcsrWorld, mobile: Serial) -> Result<(), uo_ecsr::EcsrError> {
    world.vitals_of(mobile)?;
    if world.dead(mobile).is_some() {
        return Err(uo_ecsr::EcsrError::Dead(mobile));
    }
    Ok(())
}

/// Refuses whoever [`living`] does and an explorer that lies knocked out: until it wakes it
/// neither heals, eats, drinks nor strikes, and nothing but an execution hurts it (RFC-0043 §3).
fn standing(world: &EcsrWorld, mobile: Serial) -> Result<(), uo_ecsr::EcsrError> {
    living(world, mobile)?;
    awake(world, mobile)
}

/// Refuses an explorer that lies knocked out.
fn awake(world: &EcsrWorld, mobile: Serial) -> Result<(), uo_ecsr::EcsrError> {
    if world.downed(mobile).is_some() {
        return Err(uo_ecsr::DungeonRefusal::Downed(mobile).into());
    }
    Ok(())
}

/// Who does `command` of its own will: whoever lies knocked out does none of these (RFC-0043
/// §3). Left out are the commands that ask it themselves, here or in the world (a step, a blow,
/// a meal, a portal, an essence, the temple), and those the shard gives for somebody: putting
/// back what it held, or taking a guest who leaves off its mount. A player who asks for one of
/// those is refused by the shard (`ShardState::refuse_the_fallen`).
fn doers(command: &GameCommand) -> [Option<Serial>; 2] {
    match command {
        GameCommand::Trade { first, second } => [Some(first.mobile), Some(second.mobile)],
        GameCommand::Buy { buyer: doer, .. }
        | GameCommand::Craft { mobile: doer, .. }
        | GameCommand::DropItem { mobile: doer, .. }
        | GameCommand::EquipItem { mobile: doer, .. }
        | GameCommand::Gather { mobile: doer, .. }
        | GameCommand::Hide { mobile: doer, .. }
        | GameCommand::LiftItem { mobile: doer, .. }
        | GameCommand::Mount { rider: doer, .. }
        | GameCommand::OrderPet { master: doer, .. }
        | GameCommand::ReleasePet { master: doer, .. }
        | GameCommand::StablePet { master: doer, .. }
        | GameCommand::ClaimPet { master: doer, .. }
        | GameCommand::RenamePet { master: doer, .. }
        | GameCommand::Sell { seller: doer, .. }
        | GameCommand::Tame { tamer: doer, .. } => [Some(*doer), None],
        _ => [None, None],
    }
}

/// Why a creature's stats cannot be: no hits, a damage range upside down, or a skill past the
/// list or the cap.
fn check_creature_stats(stats: &CreatureStats) -> Result<(), String> {
    if stats.hits == 0 {
        return Err("a creature needs at least 1 hit".to_string());
    }
    if stats.damage.min > stats.damage.max {
        return Err(format!(
            "damage {} to {} is upside down",
            stats.damage.min, stats.damage.max
        ));
    }
    for &(skill, base) in &stats.skills {
        if !skill_ids::is_known(skill) || base > uo_types::SKILL_CAP {
            return Err(format!("skill {skill} at {base} is out of range"));
        }
    }
    Ok(())
}

/// Gives a new creature what its rule says it is made of (RFC-0023 §11): its attributes, full
/// hits, as much stamina as Dexterity and as much mana as Intelligence, and its skills.
fn make_creature(
    world: &mut EcsrWorld,
    mobile: Serial,
    stats: &CreatureStats,
) -> Result<(), uo_ecsr::EcsrError> {
    world.set_stats(mobile, stats.stats)?;
    world.set_vitals(
        mobile,
        Vitals {
            hits: stats.hits,
            hits_max: stats.hits,
            stam: stats.stats.dex_val,
            stam_max: stats.stats.dex_val,
            mana: stats.stats.int_val,
            mana_max: stats.stats.int_val,
        },
    )?;
    if !stats.skills.is_empty() {
        // A creature spawned in the 58-skill era keeps none of its old skills (RFC-0046).
        let mut skills = Skills::default();
        for &(skill, base) in &stats.skills {
            if !skill_ids::is_legacy(skill) {
                skills.set_base(skill, base);
            }
        }
        world.set_skills(mobile, skills)?;
    }
    Ok(())
}

fn failed(command: &GameCommand, err: &dyn std::fmt::Display) -> CommandRejection {
    warn!(?command, %err, "world rejected command");
    CommandRejection::Failed
}
