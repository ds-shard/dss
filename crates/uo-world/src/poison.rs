//! Poison (RFC-0031): a poisoned mobile loses hits in pulses until the poison wears off.
//!
//! Like the other planners, nothing here touches the world. The planner keeps, per poisoned
//! mobile, the tick of its next pulse, how many pulses it has taken and the last damage, and
//! hands back [`Pulse`]s that the shard applies as `PoisonDamage` and `CurePoison` commands
//! through `ShardState::apply_command`, so a replay re-runs every pulse without timers of its
//! own (RFC-0008 invariant 2).
//!
//! The clocks are not world state: never saved or logged. After a restart the first call takes
//! every poisoned mobile (`EcsrWorld::poisoned`) and starts its poison afresh; who poisoned it
//! is forgotten. From then on a mobile joins when a `Poison` command succeeds or a poisoned
//! character logs in ([`Poisons::note`]), and leaves once it is cured, dead, offline or gone.
//!
//! The strengths are ModernUO's before Age of Shadows (`Poison.cs`): the first pulse 3.5 s after
//! the poison takes, then one every 3 to 5 s, ten pulses in all, each taking 1 hit plus a share
//! of the hits left, held between a floor and 26. Half the time a pulse repeats the last one's
//! damage instead. Every second pulse the victim feels it again, and those around see it.

use std::collections::BTreeMap;

use uo_ecsr::{EcsrWorld, GameCommand, POISON_LEVEL_MAX};
use uo_types::Serial;

use crate::creatures::mix;

/// Ticks from a poison taking to its first pulse: 3.5 s at 20 ticks a second.
pub(crate) const DELAY: u64 = 70;
/// Pulses between two times the victim feels the poison again.
const MESSAGE_INTERVAL: u8 = 2;
/// Salt for the hashed roll, so poison rolls differ from combat's on the same tick.
const POISON_SALT: u64 = 0x5045_4953_4f4e_0012;
/// Salt for the roll of a venomous blow, apart from the pulses' rolls.
const VENOM_SALT: u64 = 0x5645_4e4f_4d00_0012;

/// How hard one level of poison bites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Strength {
    /// The least damage a pulse does.
    pub min: u16,
    /// The most damage a pulse does.
    pub max: u16,
    /// Share of the hits left that a pulse takes, in hundred-thousandths.
    pub scalar: u32,
    /// Ticks between two pulses.
    pub interval: u64,
    /// Pulses before the poison wears off.
    pub count: u8,
}

/// Lesser, Regular, Greater, Deadly and Lethal, by level.
pub(crate) const STRENGTHS: [Strength; POISON_LEVEL_MAX as usize + 1] = [
    Strength {
        min: 4,
        max: 26,
        scalar: 2_500,
        interval: 60,
        count: 10,
    },
    Strength {
        min: 5,
        max: 26,
        scalar: 3_125,
        interval: 60,
        count: 10,
    },
    Strength {
        min: 6,
        max: 26,
        scalar: 6_250,
        interval: 60,
        count: 10,
    },
    Strength {
        min: 7,
        max: 26,
        scalar: 12_500,
        interval: 80,
        count: 10,
    },
    Strength {
        min: 9,
        max: 26,
        scalar: 25_000,
        interval: 100,
        count: 10,
    },
];

/// The strength of poison `level`, the strongest past the table.
pub(crate) fn strength(level: u8) -> Strength {
    STRENGTHS[usize::from(level.min(POISON_LEVEL_MAX))]
}

/// What the poison in a mobile does this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pulse {
    /// The mobile loses `damage` hits.
    Damage {
        /// Who loses them.
        mobile: Serial,
        /// How many.
        damage: u16,
        /// Who poisoned it, if someone else and known since the last restart.
        source: Option<Serial>,
        /// Whether the victim feels it again this pulse.
        felt: bool,
    },
    /// The poison has run its course.
    WearOff {
        /// Who is free of it.
        mobile: Serial,
    },
}

/// One poisoned mobile's clock.
#[derive(Debug, Clone, Copy)]
struct Clock {
    level: u8,
    next: u64,
    pulses: u8,
    last_damage: u16,
    source: Option<Serial>,
}

impl Clock {
    const fn new(level: u8, tick: u64, source: Option<Serial>) -> Self {
        Self {
            level,
            next: tick + DELAY,
            pulses: 0,
            last_damage: 0,
            source,
        }
    }
}

/// The poison planner: the clocks of every poisoned mobile.
#[derive(Debug, Default)]
pub(crate) struct Poisons {
    clocks: BTreeMap<Serial, Clock>,
    /// Whether the mobiles already poisoned (from a save) have been found.
    found: bool,
}

impl Poisons {
    /// Follows a command that succeeded at `tick`: a new poison starts its clock afresh, and a
    /// character logging in picks up the poison it carries.
    pub(crate) fn note(&mut self, world: &EcsrWorld, command: &GameCommand, tick: u64) {
        match command {
            GameCommand::Poison {
                actor,
                mobile,
                level,
            } => {
                let source = (actor != mobile).then_some(*actor);
                self.clocks
                    .insert(*mobile, Clock::new(*level, tick, source));
            }
            GameCommand::LogIn { mobile } => {
                if let Some(level) = world.poison_of(*mobile) {
                    self.clocks
                        .entry(*mobile)
                        .or_insert_with(|| Clock::new(level, tick, None));
                }
            }
            _ => {}
        }
    }

    /// How many mobiles the planner is watching.
    #[cfg(test)]
    pub(crate) fn watching(&self) -> usize {
        self.clocks.len()
    }

    /// What the poison does at `tick` in every watched mobile, by ascending serial.
    ///
    /// A mobile that is cured, a ghost, an offline character or gone stops being watched; a
    /// poison whose level changed without a command the planner saw starts afresh.
    pub(crate) fn due(&mut self, world: &EcsrWorld, tick: u64) -> Vec<Pulse> {
        if !self.found {
            self.found = true;
            for mobile in world.poisoned() {
                if let Some(level) = world.poison_of(mobile) {
                    self.clocks
                        .entry(mobile)
                        .or_insert_with(|| Clock::new(level, tick, None));
                }
            }
        }
        let mut pulses = Vec::new();
        self.clocks.retain(|&mobile, clock| {
            let Some(level) = world.poison_of(mobile) else {
                return false;
            };
            let offline = world
                .player_character(mobile)
                .is_some_and(|character| !character.online);
            if offline || world.dead(mobile).is_some() {
                return false;
            }
            if clock.level != level {
                *clock = Clock::new(level, tick, clock.source);
            }
            if tick < clock.next {
                return true;
            }
            let strength = strength(level);
            if clock.pulses >= strength.count {
                pulses.push(Pulse::WearOff { mobile });
                return false;
            }
            clock.pulses += 1;
            clock.next = tick + strength.interval;
            let hits = world.vitals_of(mobile).map_or(0, |vitals| vitals.hits);
            let roll = mix(u64::from(mobile.raw()) ^ mix(tick ^ POISON_SALT));
            let damage = if clock.last_damage != 0 && roll & 1 == 1 {
                clock.last_damage
            } else {
                bite(strength, hits)
            };
            clock.last_damage = damage;
            pulses.push(Pulse::Damage {
                mobile,
                damage,
                source: clock.source,
                felt: clock.pulses % MESSAGE_INTERVAL == 0,
            });
            true
        });
        pulses
    }
}

/// Whether a blow that `attacker` landed at `tick` carries its venom: half of them do
/// (ModernUO's `HitPoisonChance` of 0.5 before Age of Shadows). Hashed, like every roll.
pub(crate) fn venom_lands(attacker: Serial, tick: u64) -> bool {
    mix(u64::from(attacker.raw()) ^ mix(tick ^ VENOM_SALT)).is_multiple_of(2)
}

/// The damage of one pulse of `strength` on a mobile with `hits` left: 1 plus the poison's
/// share of them, held between its floor and ceiling.
pub(crate) fn bite(strength: Strength, hits: u16) -> u16 {
    let share = u64::from(hits) * u64::from(strength.scalar) / 100_000;
    let damage = u16::try_from(share + 1).unwrap_or(u16::MAX);
    damage.clamp(strength.min, strength.max)
}

/// What the victim of poison `level` feels (ModernUO's cliloc 1042857 and on).
pub(crate) const fn felt_by_victim(level: u8) -> &'static str {
    match level {
        0 => "* You feel a bit nauseous *",
        1 => "* You feel disoriented and nauseous! *",
        2 => "* You begin to feel pain throughout your body! *",
        3 => "* You feel extremely weak and are in severe pain! *",
        _ => "* You are in extreme pain, and require immediate aid! *",
    }
}

/// What those around see of `name` with poison `level` in it (ModernUO's cliloc 1042858 and
/// on).
pub(crate) fn seen_by_others(level: u8, name: &str) -> String {
    match level {
        0 => format!("* {name} looks ill. *"),
        1 => format!("* {name} looks extremely ill. *"),
        2 => format!("* {name} stumbles around in confusion and pain. *"),
        3 => format!("* {name} is wracked with extreme pain. *"),
        _ => format!("* {name} begins to spasm uncontrollably. *"),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use uo_types::{Facet, Point3D};

    #[test]
    fn about_half_the_blows_carry_venom_and_the_roll_repeats() {
        let spider = Serial::new(0x24);
        let landed = (0..1000).filter(|&tick| venom_lands(spider, tick)).count();
        assert!((400..=600).contains(&landed), "{landed} of 1000");
        assert_eq!(venom_lands(spider, 7), venom_lands(spider, 7));
    }

    fn victim(world: &mut EcsrWorld, hits: u16) -> Serial {
        let mobile = world
            .spawn_mobile(
                "Ann".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(10, 10, 0),
                None,
            )
            .expect("spawn");
        let mut vitals = world.vitals_of(mobile).expect("vitals");
        vitals.hits_max = hits;
        vitals.hits = hits;
        world.set_vitals(mobile, vitals).expect("vitals");
        mobile
    }

    #[test]
    fn a_pulse_takes_one_plus_a_share_of_the_hits_held_to_the_strength() {
        assert_eq!(bite(strength(0), 0), 4, "the floor");
        assert_eq!(bite(strength(0), 400), 11, "1 + 2.5% of 400");
        assert_eq!(bite(strength(4), 100), 26, "1 + 25% of 100");
        assert_eq!(bite(strength(4), 1_000), 26, "the ceiling");
        assert_eq!(strength(9), strength(4), "past the table is lethal");
    }

    #[test]
    fn a_poison_pulses_ten_times_then_wears_off() {
        let mut world = EcsrWorld::new();
        let mobile = victim(&mut world, 1_000);
        let attacker = victim(&mut world, 50);
        world.poison(mobile, 0).expect("poison");
        let mut poisons = Poisons::default();
        poisons.note(
            &world,
            &GameCommand::Poison {
                actor: attacker,
                mobile,
                level: 0,
            },
            0,
        );
        assert!(
            poisons.due(&world, DELAY - 1).is_empty(),
            "the first pulse waits"
        );
        let mut tick = DELAY;
        let mut felt = Vec::new();
        for pulse in 1..=10 {
            let due = poisons.due(&world, tick);
            let [
                Pulse::Damage {
                    mobile: hurt,
                    damage,
                    source,
                    felt: now,
                },
            ] = due[..]
            else {
                panic!("pulse {pulse}: {due:?}");
            };
            assert_eq!((hurt, source), (mobile, Some(attacker)));
            assert!((4..=26).contains(&damage));
            felt.push(now);
            tick += strength(0).interval;
        }
        assert_eq!(
            felt,
            [
                false, true, false, true, false, true, false, true, false, true
            ]
        );
        assert_eq!(poisons.due(&world, tick), [Pulse::WearOff { mobile }]);
        assert_eq!(poisons.watching(), 0);
    }

    #[test]
    fn a_cured_dead_or_unknown_mobile_leaves_and_a_save_is_found() {
        let mut world = EcsrWorld::new();
        let cured = victim(&mut world, 100);
        let ghost = victim(&mut world, 100);
        let kept = victim(&mut world, 100);
        for mobile in [cured, ghost, kept] {
            world.poison(mobile, 2).expect("poison");
        }
        let mut poisons = Poisons::default();
        assert!(poisons.due(&world, 0).is_empty());
        assert_eq!(poisons.watching(), 3, "the poisoned from a save are found");
        world.cure(cured).expect("cure");
        world.kill(ghost).expect("kill");
        let due = poisons.due(&world, DELAY);
        assert!(
            matches!(due[..], [Pulse::Damage { mobile, source: None, .. }] if mobile == kept),
            "{due:?}"
        );
        assert_eq!(poisons.watching(), 1);
    }

    #[test]
    fn the_messages_name_the_victim() {
        assert_eq!(felt_by_victim(9), felt_by_victim(4));
        assert_eq!(seen_by_others(1, "Ann"), "* Ann looks extremely ill. *");
    }
}
