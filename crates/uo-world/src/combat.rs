//! Combat, phase 1 (RFC-0023): mobiles that swing at their combatant, creatures that fight
//! back and chase.
//!
//! Like the wander planner, nothing here touches the world. The planner only *decides*: it
//! hands back [`Action`]s that the shard turns into `Attack`, `Strike` and `Move` commands and
//! applies through `ShardState::apply_command`, so every blow is in the op-log and the command
//! replay re-runs it (RFC-0008 invariant 2). A blow carries its rolled damage, so a replay
//! never rolls.
//!
//! The planner's own state (when each fighter swings next, when a chasing creature steps next)
//! is not world state: never saved or logged, and a restart starts every fighter ready. Each
//! tick it walks only the mobiles that have a combatant, so its cost follows the fighters, not
//! the mobiles in the world.

use std::collections::{BTreeMap, BTreeSet};

use uo_ecsr::{EcsrWorld, GameCommand, MobileSnapshot, Temper};
use uo_types::{Facet, Point3D, Serial};

use crate::creatures::{AGGRO_RANGE, RUN_PERIOD, Step, direction_of, mix};
use crate::creatures::{RUN_PERIOD, Step, direction_of, mix};
use crate::gains::{ODDS, TACTICS, WRESTLING};

/// How far a melee blow reaches, in tiles (Chebyshev).
pub(crate) const MELEE_REACH: u16 = 1;
/// A creature gives up on a combatant further than this, in tiles (Chebyshev).
pub(crate) const CHASE_RANGE: u16 = 12;
/// A ghost within this many tiles of an ankh comes back to life (RFC-0023 §6).
pub(crate) const ANKH_RANGE: u16 = 2;
/// The item type of an ankh.
pub(crate) const ANKH: &str = "ankh";
/// Ticks a corpse lies before it decays: 5 minutes at 20 ticks a second.
pub(crate) const CORPSE_DECAY: u64 = 6_000;
/// The least chance to hit, out of [`ODDS`] (2 %).
const MIN_HIT_CHANCE: u64 = 200;
/// Fists hit for 1 to this many hits before Tactics and Strength.
const FIST_MAX_DAMAGE: u64 = 8;
/// Salt that keeps combat rolls apart from the wander planner's, which hash the same serial
/// and tick.
const COMBAT_SALT: u64 = 0xC0BA_7000_0000_0001;

/// What the planner wants done this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// `attacker` swings at `defender`: `Some(damage)` lands, `None` misses.
    Swing {
        /// Who swings.
        attacker: Serial,
        /// At whom.
        defender: Serial,
        /// The rolled damage of a hit, or `None` for a miss.
        damage: Option<u16>,
    },
    /// A creature steps towards its combatant.
    Chase(Step),
    /// A creature gives up on its combatant (gone, offline, elsewhere or too far).
    GiveUp(Serial),
    /// A creature in reach turns to face its combatant before it swings: a [`Step`] whose
    /// direction differs from its facing only turns it.
    Face(Step),
}

/// The combat planner: when each fighter swings next and when each chasing creature steps
/// next, by serial, when each corpse decays, and the aggressive creatures provoked since it
/// last ran.
#[derive(Debug, Default)]
pub(crate) struct Combat {
    next_swing: BTreeMap<Serial, u64>,
    next_chase: BTreeMap<Serial, u64>,
    /// Aggressive creatures a player came near, each with the newest such player (RFC-0020
    /// §5): one entry per creature, so it never grows past the number of creatures.
    provoked: BTreeMap<Serial, Serial>,
    /// Corpses by the tick they decay at.
    decay: BTreeSet<(u64, Serial)>,
    /// Whether the corpses already in the world (from a save) have a decay tick.
    corpses_found: bool,
}

/// What the planner reads about one mobile.
struct Fighter {
    facet: Facet,
    pos: Point3D,
    direction: uo_types::Direction,
    hits: u16,
    stamina: u16,
    war_mode: bool,
    creature: bool,
    online: bool,
}

impl Fighter {
    fn read(world: &EcsrWorld, serial: Serial) -> Option<Self> {
        let snapshot = world.mobile_snapshot(serial).ok()?;
        let vitals = world.vitals_of(serial).ok()?;
        Some(Self {
            facet: snapshot.facet,
            pos: snapshot.pos,
            direction: snapshot.direction,
            hits: vitals.hits,
            stamina: vitals.stam,
            war_mode: snapshot.war_mode,
            creature: world.creature(serial).is_some(),
            // An offline character keeps its place but leaves the spatial grid.
            online: world
                .player_character(serial)
                .is_none_or(|character| character.online),
        })
    }
}

impl Combat {
    /// What every fighter does at `tick`, by ascending serial of the fighter.
    ///
    /// A fighter swings when it has hits left (a player also needs to be online and in war
    /// mode), its combatant is online on its facet within [`MELEE_REACH`] with hits left, and
    /// its swing is due. A swing due while the target is out of reach waits for it. A creature
    /// whose combatant is out of reach chases it, one step every [`RUN_PERIOD`] ticks, and
    /// gives up when its combatant is gone, offline, elsewhere or past [`CHASE_RANGE`]. A
    /// creature that swings first turns to face its combatant when it does not.
    pub(crate) fn due(&mut self, world: &EcsrWorld, tick: u64) -> Vec<Action> {
        let fighters = world.combatants();
        let fighting = |serial: &Serial| {
            fighters
                .binary_search_by_key(serial, |(fighter, _)| *fighter)
                .is_ok()
        };
        self.next_swing.retain(|serial, _| fighting(serial));
        self.next_chase.retain(|serial, _| fighting(serial));
        let mut actions = Vec::new();
        for (attacker, defender) in fighters {
            let Some(me) = Fighter::read(world, attacker) else {
                continue;
            };
            if me.hits == 0 || !me.online || (!me.creature && !me.war_mode) {
                continue;
            }
            let target = Fighter::read(world, defender)
                .filter(|target| target.online && target.hits > 0 && target.facet == me.facet);
            let distance = target
                .as_ref()
                .map(|target| target.pos.chebyshev_distance(me.pos));
            let (Some(target), Some(distance)) = (target, distance) else {
                if me.creature {
                    actions.push(Action::GiveUp(attacker));
                }
                continue;
            };
            if distance > MELEE_REACH {
                if !me.creature {
                    continue;
                }
                if distance > CHASE_RANGE {
                    actions.push(Action::GiveUp(attacker));
                    continue;
                }
                let next = self.next_chase.entry(attacker).or_insert(tick);
                if tick >= *next {
                    *next = tick + RUN_PERIOD;
                    if let Some(direction) = toward(me.pos, target.pos) {
                        actions.push(Action::Chase(Step {
                            mobile: attacker,
                            direction,
                            running: true,
                        }));
                    }
                }
                continue;
            }
            let next = self.next_swing.entry(attacker).or_insert(tick);
            if tick < *next {
                continue;
            }
            *next = tick + swing_ticks(me.stamina);
            if me.creature
                && let Some(direction) = toward(me.pos, target.pos)
                && direction != me.direction
            {
                actions.push(Action::Face(Step {
                    mobile: attacker,
                    direction,
                    running: false,
                }));
            }
            actions.push(Action::Swing {
                attacker,
                defender,
                damage: roll(world, attacker, defender, tick),
            });
        }
        actions
    }

    /// An aggressive `creature` and a living player `target` came within
    /// [`AGGRO_RANGE`] of each other: queue the attack for the planner's next run. A newer
    /// player replaces one not served yet.
    pub(crate) fn provoke(&mut self, creature: Serial, target: Serial) {
        self.provoked.insert(creature, target);
    }

    /// The queued provocations still worth an attack, by ascending serial of the creature,
    /// emptying the queue. One is stale, and dropped, when the creature is gone, dead or
    /// already fighting, or the player is gone, offline, dead, on another facet or past
    /// [`AGGRO_RANGE`] (RFC-0018 §5's re-check).
    pub(crate) fn provocations(&mut self, world: &EcsrWorld) -> Vec<(Serial, Serial)> {
        std::mem::take(&mut self.provoked)
            .into_iter()
            .filter(|&(creature, target)| {
                let aggressive = world
                    .creature(creature)
                    .is_some_and(|c| c.temper == Temper::Aggressive);
                let (Some(me), Some(prey)) =
                    (Fighter::read(world, creature), Fighter::read(world, target))
                else {
                    return false;
                };
                aggressive
                    && me.hits > 0
                    && world.combatant(creature).is_none()
                    && prey.online
                    && prey.hits > 0
                    && world.dead(target).is_none()
                    && prey.facet == me.facet
                    && prey.pos.chebyshev_distance(me.pos) <= AGGRO_RANGE
            })
            .collect()
    }

    /// Starts `corpse`'s decay clock at `tick`.
    pub(crate) fn corpse_fell(&mut self, corpse: Serial, tick: u64) {
        self.decay.insert((tick + CORPSE_DECAY, corpse));
    }

    /// The corpses that decay at `tick`, by serial. The first call gives every corpse already in
    /// the world a full [`CORPSE_DECAY`] from `tick`, since the decay clock is never saved.
    pub(crate) fn decayed(&mut self, world: &EcsrWorld, tick: u64) -> Vec<Serial> {
        if !self.corpses_found {
            self.corpses_found = true;
            for corpse in world.corpses() {
                self.corpse_fell(corpse, tick);
            }
        }
        let mut due = Vec::new();
        while let Some(&(at, corpse)) = self.decay.first() {
            if at > tick {
                break;
            }
            self.decay.pop_first();
            due.push(corpse);
        }
        due.sort_unstable();
        due
    }

    /// When `mobile` swings next, if it is fighting.
    #[cfg(test)]
    pub(crate) fn next_swing(&self, mobile: Serial) -> Option<u64> {
        self.next_swing.get(&mobile).copied()
    }
}

/// The command that makes `defender` fight back after `attacker` landed a blow on it: only a
/// calm or aggressive creature with no combatant fights back; a timid one keeps running
/// (RFC-0020) and a player picks its own fights.
pub(crate) fn retaliation(
    world: &EcsrWorld,
    attacker: Serial,
    defender: Serial,
) -> Option<GameCommand> {
    let creature = world.creature(defender)?;
    (creature.temper != Temper::Timid && world.combatant(defender).is_none()).then_some(
        GameCommand::Attack {
            mobile: defender,
            target: Some(attacker),
        },
    )
}

/// Whether an ankh (a ground item of the item type [`ANKH`]) lies within [`ANKH_RANGE`] of
/// `mobile`.
pub(crate) fn near_ankh(world: &EcsrWorld, mobile: &MobileSnapshot) -> bool {
    world
        .items_in_range(mobile.facet, mobile.pos, ANKH_RANGE)
        .into_iter()
        .filter_map(|item| world.ground_item(item).ok())
        .any(|ground| ground.item_type.as_deref() == Some(ANKH))
}

/// Ticks between two swings at `stamina`: ModernUO's pre-AOS delay for bare hands (speed 50),
/// `15000 / ((stamina + 100) * 50)` seconds, at 20 ticks a second. 30 ticks (1.5 s) at 100
/// stamina, 60 ticks (3 s) at none.
pub(crate) fn swing_ticks(stamina: u16) -> u64 {
    6_000 / (u64::from(stamina) + 100)
}

/// `attacker`'s chance to hit `defender`, out of [`ODDS`]: `(attack + 50) / (2 × (defend + 50))`
/// in skill points with both sides' Wrestling (ModernUO's pre-AOS formula), at least 2 %. It
/// passes [`ODDS`] when the attacker far outclasses the defender: a sure hit, which teaches
/// nothing (RFC-0015 phase 2).
pub(crate) fn hit_chance(world: &EcsrWorld, attacker: Serial, defender: Serial) -> u64 {
    let attack = skill(world, attacker, WRESTLING);
    let defend = skill(world, defender, WRESTLING);
    // Skills are in tenths, so `+ 50` points is `+ 500` tenths.
    (ODDS * (attack + 500) / (2 * (defend + 500))).max(MIN_HIT_CHANCE)
}

/// The damage of `attacker`'s swing at `defender` at `tick`, or `None` for a miss.
///
/// To hit: [`hit_chance`]. Damage: 1 to 8, times `(tactics + 50) / 100`, plus
/// `strength / 25`, at least 1.
fn roll(world: &EcsrWorld, attacker: Serial, defender: Serial, tick: u64) -> Option<u16> {
    let chance = hit_chance(world, attacker, defender);
    let seed = mix(u64::from(attacker.raw()) ^ mix(tick ^ COMBAT_SALT));
    if seed % ODDS >= chance {
        return None;
    }
    let base = 1 + (seed >> 32) % FIST_MAX_DAMAGE;
    let tactics = skill(world, attacker, TACTICS);
    let strength = world
        .stats_of(attacker)
        .ok()
        .flatten()
        .unwrap_or_default()
        .str_val;
    let damage = base * (tactics + 500) / 1_000 + u64::from(strength) / 25;
    Some(u16::try_from(damage.max(1)).unwrap_or(u16::MAX))
}

/// `mobile`'s base in skill `id`, in tenths.
fn skill(world: &EcsrWorld, mobile: Serial, id: u8) -> u64 {
    world
        .skills_of(mobile)
        .ok()
        .and_then(|skills| skills.get(id))
        .map_or(0, |value| u64::from(value.base))
}

/// The one-tile step from `from` straight towards `to`, if they are on different tiles.
fn toward(from: Point3D, to: Point3D) -> Option<uo_types::Direction> {
    let dx = (i32::from(to.x) - i32::from(from.x)).signum();
    let dy = (i32::from(to.y) - i32::from(from.y)).signum();
    direction_of(dx, dy)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_ecsr::{Creature, SkillValue, Skills};

    fn world_with_two(gap: u16) -> (EcsrWorld, Serial, Serial) {
        let mut world = EcsrWorld::new();
        let a = world
            .spawn_mobile(
                "a".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("spawn a");
        let b = world
            .spawn_mobile(
                "b".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100 + gap, 100, 0),
                None,
            )
            .expect("spawn b");
        (world, a, b)
    }

    fn rabbit(world: &mut EcsrWorld, at: Point3D, temper: Temper) -> Serial {
        let serial = world
            .spawn_mobile("a rabbit".to_string(), None, Facet::Felucca, at, None)
            .expect("spawn rabbit");
        world
            .set_creature(
                serial,
                Creature {
                    home: at,
                    range: 5,
                    temper,
                },
            )
            .expect("creature");
        serial
    }

    #[test]
    fn swings_follow_stamina() {
        assert_eq!(swing_ticks(100), 30);
        assert_eq!(swing_ticks(0), 60);
        assert_eq!(swing_ticks(u16::MAX), 0);
    }

    #[test]
    fn a_player_swings_only_in_war_mode_and_within_reach() {
        let (mut world, a, b) = world_with_two(1);
        world.set_combatant(a, Some(b)).expect("attack");
        let mut combat = Combat::default();
        assert!(combat.due(&world, 10).is_empty(), "peace mode never swings");

        world.set_war_mode(a, true).expect("war");
        let actions = combat.due(&world, 10);
        assert!(matches!(
            actions.as_slice(),
            [Action::Swing { attacker, defender, .. }] if *attacker == a && *defender == b
        ));
        assert_eq!(combat.next_swing(a), Some(10 + swing_ticks(100)));
        assert!(combat.due(&world, 11).is_empty(), "the next swing waits");

        let (mut world, a, b) = world_with_two(2);
        world.set_combatant(a, Some(b)).expect("attack");
        world.set_war_mode(a, true).expect("war");
        let mut combat = Combat::default();
        assert!(combat.due(&world, 10).is_empty(), "a player never chases");
    }

    #[test]
    fn rolls_are_the_same_for_the_same_world_and_tick() {
        let (mut world, a, b) = world_with_two(1);
        let mut first = Vec::new();
        let mut second = Vec::new();
        for tick in 0..200 {
            first.push(roll(&world, a, b, tick));
            second.push(roll(&world, a, b, tick));
        }
        assert_eq!(first, second);
        assert!(first.iter().any(Option::is_some), "some blows land");
        assert!(first.iter().any(Option::is_none), "some miss");
        assert!(
            first
                .iter()
                .flatten()
                .all(|damage| (1..=8).contains(damage)),
            "untrained fists hit for 1 to 8 with average strength"
        );

        // A grandmaster wrestler against a novice almost never misses.
        let mut skills = Skills::default();
        skills.0[usize::from(WRESTLING)] = SkillValue {
            base: 1_000,
            ..SkillValue::default()
        };
        world.set_skills(a, skills).expect("skills");
        let hits = (0..1_000)
            .filter(|&tick| roll(&world, a, b, tick).is_some())
            .count();
        assert!(hits == 1_000, "chance is capped at a sure hit: {hits}");
    }

    #[test]
    fn a_creature_chases_then_gives_up_past_its_range() {
        let (mut world, player, _) = world_with_two(1);
        let creature = rabbit(&mut world, Point3D::new(103, 100, 0), Temper::Calm);
        world
            .set_combatant(creature, Some(player))
            .expect("fight back");
        let mut combat = Combat::default();
        let actions = combat.due(&world, 0);
        assert!(matches!(
            actions.as_slice(),
            [Action::Chase(Step { mobile, direction: uo_types::Direction::West, running: true })]
                if *mobile == creature
        ));
        assert!(
            combat.due(&world, 1).is_empty(),
            "one step every RUN_PERIOD"
        );
        assert_eq!(combat.due(&world, RUN_PERIOD).len(), 1);

        world
            .set_mobile_position(creature, Facet::Felucca, Point3D::new(120, 100, 0))
            .expect("far away");
        assert_eq!(
            combat.due(&world, 100),
            vec![Action::GiveUp(creature)],
            "past CHASE_RANGE"
        );
    }

    #[test]
    fn a_creature_in_reach_turns_to_face_its_combatant_before_it_swings() {
        let (mut world, player, _) = world_with_two(1);
        let creature = rabbit(&mut world, Point3D::new(101, 101, 0), Temper::Calm);
        world
            .set_combatant(creature, Some(player))
            .expect("fight back");
        let mut combat = Combat::default();
        let actions = combat.due(&world, 0);
        assert!(
            matches!(
                actions.as_slice(),
                [
                    Action::Face(Step { mobile, direction: uo_types::Direction::Up, running: false }),
                    Action::Swing { attacker, .. },
                ] if *mobile == creature && *attacker == creature
            ),
            "{actions:?}"
        );

        world
            .move_mobile(creature, uo_types::Direction::Up, false)
            .expect("turn in place");
        let next = combat.next_swing(creature).expect("fighting");
        let actions = combat.due(&world, next);
        assert!(
            matches!(actions.as_slice(), [Action::Swing { .. }]),
            "already facing: {actions:?}"
        );
    }

    #[test]
    fn only_a_calm_or_aggressive_creature_without_a_combatant_fights_back() {
        let (mut world, player, other) = world_with_two(1);
        let calm = rabbit(&mut world, Point3D::new(101, 101, 0), Temper::Calm);
        let timid = rabbit(&mut world, Point3D::new(99, 99, 0), Temper::Timid);
        let fierce = rabbit(&mut world, Point3D::new(99, 101, 0), Temper::Aggressive);
        assert_eq!(
            retaliation(&world, player, calm),
            Some(GameCommand::Attack {
                mobile: calm,
                target: Some(player)
            })
        );
        assert_eq!(
            retaliation(&world, player, fierce),
            Some(GameCommand::Attack {
                mobile: fierce,
                target: Some(player)
            })
        );
        assert_eq!(retaliation(&world, player, timid), None);
        assert_eq!(
            retaliation(&world, calm, player),
            None,
            "players pick their fights"
        );
        world.set_combatant(calm, Some(other)).expect("busy");
        assert_eq!(retaliation(&world, player, calm), None);
    }

    #[test]
    fn a_provocation_is_served_once_and_only_while_it_still_holds() {
        let (mut world, player, other) = world_with_two(3);
        let fierce = rabbit(&mut world, Point3D::new(100, 102, 0), Temper::Aggressive);
        let calm = rabbit(&mut world, Point3D::new(100, 98, 0), Temper::Calm);
        let mut combat = Combat::default();
        combat.provoke(fierce, other);
        combat.provoke(fierce, player);
        combat.provoke(calm, player);
        assert_eq!(
            combat.provocations(&world),
            vec![(fierce, player)],
            "the newest player wins; a calm creature is never provoked"
        );
        assert!(combat.provocations(&world).is_empty(), "served once");

        combat.provoke(fierce, player);
        world
            .set_mobile_position(player, Facet::Felucca, Point3D::new(100, 120, 0))
            .expect("walk away");
        assert!(
            combat.provocations(&world).is_empty(),
            "a player past AGGRO_RANGE is stale"
        );

        combat.provoke(fierce, other);
        world.set_combatant(fierce, Some(player)).expect("busy");
        assert!(
            combat.provocations(&world).is_empty(),
            "a creature already fighting keeps its fight"
        );
    }
}
