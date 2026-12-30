//! What the commands of fighting do to the world: blows, poison, knockouts and executions.

use super::*;
use uo_ecsr::CombatCmd;

/// Applies `change`, which `command` holds, to `world`: see [`super::execute`].
pub(super) fn execute(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    command: &GameCommand,
    change: &CombatCmd,
) -> Result<Option<Serial>, CommandRejection> {
    match change {
        CombatCmd::SetWarMode { mobile, war_mode } => world
            .set_war_mode(*mobile, *war_mode)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CombatCmd::Attack { mobile, target } => world
            .set_combatant(*mobile, *target)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CombatCmd::Strike {
            attacker,
            defender,
            damage,
        } => strike(world, *attacker, *defender, *damage, rules.tick)
            .map_err(|err| failed(command, &err)),
        CombatCmd::Resurrect { mobile } => resurrect(world, *mobile)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CombatCmd::CountMurder { murderer, .. } => world
            .count_murder(*murderer)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        CombatCmd::Poison { mobile, level, .. } => {
            poison(world, *mobile, *level).map_err(|err| failed(command, &err))?;
            Ok(None)
        }
        CombatCmd::PoisonDamage {
            mobile,
            damage,
            source,
        } => poison_damage(world, *mobile, *damage, *source, rules.tick)
            .map_err(|err| failed(command, &err)),
        CombatCmd::CurePoison { actor, mobile } => {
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
        CombatCmd::KnockoutMobile {
            mobile,
            attacker,
            wake_tick,
        } => world
            .knock_out(*mobile, *attacker, rules.tick, *wake_tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        CombatCmd::ReviveDowned { mobile, rescuer } => world
            .revive_downed(*mobile, *rescuer, rules.tick)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        CombatCmd::ExecuteDowned { attacker, victim } => {
            execute_downed(world, *attacker, *victim, rules.tick)
                .map_err(|err| failed(command, &err))
        }
        CombatCmd::RecoverKnockoutCharge {
            mobile,
            cost_stones,
            paid,
        } => world
            .recover_knockout_charge(*mobile, *cost_stones, paid)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
    }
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

/// Brings a ghost back with a tenth of its maximum hits (RFC-0023 §6).
fn resurrect(world: &mut EcsrWorld, mobile: Serial) -> Result<(), uo_ecsr::EcsrError> {
    let hits_max = world.vitals_of(mobile)?.hits_max;
    world.resurrect(mobile, hits_max / 10)
}
