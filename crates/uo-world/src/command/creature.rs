//! What the commands on creatures do to the world: who comes and goes, and pets, mounts and
//! stables.

use super::*;

/// Applies `change`, which `command` holds, to `world`: see [`super::execute`].
pub(super) fn execute(
    world: &mut EcsrWorld,
    command: &GameCommand,
    change: &CreatureCmd,
) -> Result<Option<Serial>, CommandRejection> {
    match change {
        CreatureCmd::SpawnCreature {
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
        CreatureCmd::SpawnNpc {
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
        CreatureCmd::DespawnCreature { mobile } => world
            .despawn_creature(*mobile)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::Tame { tamer, creature } => world
            .tame(*creature, *tamer)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::OrderPet { master, pet, order } => world
            .order_pet(*master, *pet, *order)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::ReleasePet { master, pet } => world
            .release_pet_of(*master, *pet)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::Mount { rider, mount } => world
            .mount(*rider, *mount)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::Dismount { rider } => world
            .dismount(*rider)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::StablePet {
            master,
            pet,
            keeper,
            cost_stones,
            paid,
        } => world
            .stable_pet(*master, *pet, *keeper, *cost_stones, paid)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::ClaimPet { master, pet } => world
            .claim_pet(*master, *pet)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CreatureCmd::RenamePet { master, pet, name } => world
            .rename_pet(*master, *pet, name)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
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
