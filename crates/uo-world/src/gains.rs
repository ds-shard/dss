//! Skills and stats that rise with use (RFC-0015 phase 2).
//!
//! Like the combat planner, nothing here touches the world: [`check`] rolls one use of a
//! skill and hands back the [`GameCommand::GainSkill`] the shard applies through
//! `ShardState::apply_command`, so every gain is in the op-log and a replay never rolls. Rolls
//! hash the mobile's serial, the tick and the skill, never a clock.
//!
//! The odds are ModernUO's pre-AOS `SkillCheck`: a skill below `10.0` gains on every use; above
//! that, the chance grows with the room left under the skill's cap and under the total cap,
//! and with how hard the use was. A successful use may also raise Str, Dex or Int, by
//! [`StatGains`]. Only players and guests gain: a creature keeps the skills and stats its spawn
//! rule gave it.

use std::collections::BTreeMap;

use uo_ecsr::{EcsrWorld, GameCommand};
use uo_types::{
    SKILL_CAP, SKILL_COUNT, SKILL_TOTAL_CAP, STAT_CAP, Serial, SkillLock, Stat, skill_ids,
};

use crate::creatures::mix;

/// Catalog id of `tatica_combate`, which scales damage and is checked by every blow that lands.
pub(crate) const TACTICS: u16 = skill_ids::TATICA_COMBATE;
/// Catalog id of `briga`, the skill of bare hands.
pub(crate) const WRESTLING: u16 = skill_ids::BRIGA;
/// Odds are counted out of this many.
pub(crate) const ODDS: u64 = 10_000;
/// The least chance to gain from a use, out of [`ODDS`] (1 %).
const MIN_GAIN_CHANCE: u64 = 100;
/// Below this base (`10.0`), every use gains, 1 to 4 tenths at a time.
const EASY_GAINS_BELOW: u16 = 100;
/// Salt that keeps gain rolls apart from the combat and wander rolls of the same tick.
const GAIN_SALT: u64 = 0x5C11_6A1E_0000_0001;

/// How hard one use of a skill was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Difficulty {
    /// The use already rolled its own outcome with `chance` out of [`ODDS`], like a blow's
    /// chance to hit. At [`ODDS`] or more it was no challenge and never gains.
    Direct {
        /// The chance it had, out of [`ODDS`].
        chance: u64,
        /// Whether it succeeded.
        success: bool,
    },
    /// The chance grows from nothing at `min` to a sure success at `max`, in tenths, and the
    /// outcome is rolled here. Below `min` the use fails and at `max` or above it succeeds,
    /// neither with a gain.
    Range {
        /// Base value below which the use always fails.
        min: u16,
        /// Base value from which the use always succeeds.
        max: u16,
    },
}

/// One use of a skill: whether it succeeded, and the gain to apply, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Use {
    /// Whether the use succeeded.
    pub(crate) success: bool,
    /// The [`GameCommand::GainSkill`] to apply, when the skill rises (or another falls).
    pub(crate) gain: Option<GameCommand>,
}

/// `mobile` uses `skill` at `tick`.
///
/// A gain needs a living mobile that is not a creature, a use that was a challenge, and either
/// a base below `10.0` or a roll under the gain chance: half the room left (under the total
/// cap and under the skill's cap, each as a share), plus half of what the use lacked to be
/// sure (`× 0.5` on success, `× 0.2` on failure), all halved, at least 1 %. It gains 1 to 4
/// tenths below `10.0`, else 1. With a share of the total cap already used, a skill set to fall
/// gives way first. The command is left out when [`uo_ecsr::Skills::gain`] would change
/// nothing, so a capped or locked skill never fills the op-log.
pub(crate) fn check(
    world: &EcsrWorld,
    mobile: Serial,
    skill: u16,
    difficulty: Difficulty,
    tick: u64,
) -> Use {
    let seed = mix(u64::from(mobile.raw()) ^ mix(tick ^ GAIN_SALT ^ (u64::from(skill) << 40)));
    let skills = world.skills_of(mobile).unwrap_or_default();
    let Some(value) = skills.get(skill) else {
        return Use {
            success: false,
            gain: None,
        };
    };
    let (chance, success) = match difficulty {
        Difficulty::Direct { chance, success } => (chance, success),
        Difficulty::Range { min, max } => {
            if value.base < min {
                return Use {
                    success: false,
                    gain: None,
                };
            }
            if value.base >= max {
                return Use {
                    success: true,
                    gain: None,
                };
            }
            let chance = ODDS * u64::from(value.base - min) / u64::from(max - min);
            (chance, mix(seed ^ 1) % ODDS < chance)
        }
    };
    if chance >= ODDS || !can_gain(world, mobile) {
        return Use {
            success,
            gain: None,
        };
    }
    let cap = u64::from(SKILL_TOTAL_CAP);
    let total = u64::from(skills.total()).min(cap);
    let gains = value.base < EASY_GAINS_BELOW || {
        let room = ODDS * (cap - total) / cap
            + ODDS * u64::from(SKILL_CAP.saturating_sub(value.base)) / u64::from(SKILL_CAP);
        let lacking = (ODDS - chance) * if success { 5 } else { 2 } / 10;
        let gain_chance = ((room / 2 + lacking) / 2).max(MIN_GAIN_CHANCE);
        mix(seed ^ 2) % ODDS < gain_chance
    };
    if !gains {
        return Use {
            success,
            gain: None,
        };
    }
    let roll = mix(seed ^ 3);
    let amount = if value.base <= EASY_GAINS_BELOW {
        1 + u16::try_from(roll % 4).unwrap_or(0)
    } else {
        1
    };
    let lower = (roll >> 8) % cap < total;
    let gain = skills
        .gain(skill, amount, lower)
        .map(|_| GameCommand::GainSkill {
            mobile,
            skill,
            amount,
            lower,
        });
    Use { success, gain }
}

/// Ticks a stat waits after a roll to gain before it may roll again: 10 minutes at 20 ticks a
/// second, the pre-ML delay.
pub(crate) const STAT_GAIN_DELAY: u64 = 10 * 60 * 20;
/// Thousandths of a gain point that make a stat gain a sure thing (`33.3`).
const SURE_STAT_GAIN: u64 = 33_300;
/// Salt that keeps stat rolls apart from the skill rolls of the same use.
const STAT_SALT: u64 = 0x57A7_6A1E_0000_0002;

/// How much each classic skill's use feeds Str, Dex and Int, in thousandths, by its old
/// zero-based id: ModernUO's `StrGain`, `DexGain` and `IntGain`. A catalog skill feeds what the
/// classic skill it stands for fed, and one with no classic stand-in feeds none (RFC-0046,
/// until the catalog gives skills their own).
const STAT_GAINS: [[u16; 3]; SKILL_COUNT] = [
    [0, 500, 500],      // Alchemy
    [150, 150, 700],    // Anatomy
    [0, 0, 1000],       // Animal Lore
    [0, 0, 1000],       // Item Identification
    [750, 150, 100],    // Arms Lore
    [750, 250, 0],      // Parrying
    [0, 0, 0],          // Begging
    [1000, 0, 0],       // Blacksmithy
    [600, 1600, 0],     // Bowcraft/Fletching
    [0, 0, 0],          // Peacemaking
    [2000, 1500, 1500], // Camping
    [2000, 500, 0],     // Carpentry
    [0, 750, 750],      // Cartography
    [0, 2000, 3000],    // Cooking
    [0, 400, 600],      // Detecting Hidden
    [0, 250, 250],      // Discordance
    [0, 0, 1000],       // Evaluating Intelligence
    [600, 600, 800],    // Healing
    [500, 500, 0],      // Fishing
    [0, 200, 800],      // Forensic Evaluation
    [1625, 625, 250],   // Herding
    [0, 800, 200],      // Hiding
    [0, 450, 50],       // Provocation
    [0, 200, 800],      // Inscription
    [0, 2000, 0],       // Lockpicking
    [0, 0, 1500],       // Magery
    [250, 250, 500],    // Resisting Spells
    [0, 0, 0],          // Tactics
    [0, 2500, 0],       // Snooping
    [0, 800, 200],      // Musicianship
    [0, 400, 1600],     // Poisoning
    [250, 750, 0],      // Archery
    [0, 0, 1000],       // Spirit Speak
    [0, 1000, 0],       // Stealing
    [380, 1630, 500],   // Tailoring
    [1400, 200, 400],   // Animal Taming
    [200, 0, 800],      // Taste Identification
    [500, 200, 300],    // Tinkering
    [0, 1250, 1250],    // Tracking
    [800, 400, 800],    // Veterinary
    [750, 250, 0],      // Swordsmanship
    [900, 100, 0],      // Mace Fighting
    [450, 550, 0],      // Fencing
    [900, 100, 0],      // Wrestling
    [2000, 0, 0],       // Lumberjacking
    [2000, 0, 0],       // Mining
    [0, 0, 0],          // Meditation
    [0, 0, 0],          // Stealth
    [0, 0, 0],          // Remove Trap
    [0, 0, 0],          // Necromancy
    [0, 0, 0],          // Focus
    [0, 0, 0],          // Chivalry
    [0, 0, 0],          // Bushido
    [0, 0, 0],          // Ninjitsu
    [0, 0, 0],          // Spellweaving
    [0, 0, 0],          // Mysticism
    [0, 0, 0],          // Imbuing
    [250, 750, 0],      // Throwing
];

/// When each mobile's stats last rolled to gain. Not world state: never saved or logged, so
/// the delay starts over when the shard does, as on ModernUO.
#[derive(Debug, Default)]
pub(crate) struct StatGains {
    last: BTreeMap<(Serial, Stat), u64>,
    pruned_at: u64,
}

impl StatGains {
    /// The stat gains of a successful use of `skill` by `mobile` at `tick`, the legacy way:
    /// each stat the skill feeds rolls `gain / 33.3`, then waits [`STAT_GAIN_DELAY`] before it
    /// rolls again. A stat that rolls falls back with `sum / cap` odds of atrophy. Only gains
    /// that change the stats are returned.
    pub(crate) fn check(
        &mut self,
        world: &EcsrWorld,
        mobile: Serial,
        skill: u16,
        tick: u64,
    ) -> Vec<GameCommand> {
        if tick >= self.pruned_at + STAT_GAIN_DELAY {
            self.last.retain(|_, last| *last + STAT_GAIN_DELAY >= tick);
            self.pruned_at = tick;
        }
        let Some(feeds) =
            skill_ids::to_legacy(skill).and_then(|old| STAT_GAINS.get(usize::from(old)))
        else {
            return Vec::new();
        };
        if !can_gain(world, mobile) {
            return Vec::new();
        }
        let Ok(locks) = world.stat_locks_of(mobile) else {
            return Vec::new();
        };
        let seed = mix(u64::from(mobile.raw()) ^ mix(tick ^ STAT_SALT ^ (u64::from(skill) << 40)));
        let mut stats = world.stats_of(mobile).ok().flatten().unwrap_or_default();
        let mut gains = Vec::new();
        for (stat, feed) in Stat::ALL.into_iter().zip(feeds) {
            let wire = u64::from(stat.to_wire());
            let chance = u64::from(*feed) * ODDS / SURE_STAT_GAIN;
            if locks[usize::from(stat.to_wire())] != SkillLock::Up
                || mix(seed ^ (10 + wire)) % ODDS >= chance
            {
                continue;
            }
            if let Some(last) = self.last.get(&(mobile, stat))
                && *last + STAT_GAIN_DELAY >= tick
            {
                continue;
            }
            self.last.insert((mobile, stat), tick);
            let atrophy = mix(seed ^ (20 + wire)) % u64::from(STAT_CAP) < u64::from(stats.total());
            if let Some(next) = stats.gain(stat, atrophy, locks) {
                stats = next;
                gains.push(GameCommand::GainStat {
                    mobile,
                    stat,
                    atrophy,
                });
            }
        }
        gains
    }
}

/// Whether `mobile` gains from use: alive, with hits left, and not a creature.
fn can_gain(world: &EcsrWorld, mobile: Serial) -> bool {
    world.creature(mobile).is_none()
        && world.dead(mobile).is_none()
        && world.vitals_of(mobile).is_ok_and(|vitals| vitals.hits > 0)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_ecsr::{Creature, SkillValue, Skills, Stats, Temper};
    use uo_types::{Facet, Point3D, SkillLock};

    fn hero(world: &mut EcsrWorld) -> Serial {
        world
            .spawn_mobile(
                "Ann".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("spawn")
    }

    fn with_base(world: &mut EcsrWorld, mobile: Serial, skill: u16, base: u16, lock: SkillLock) {
        let mut skills = world.skills_of(mobile).expect("skills");
        skills.set(skill, SkillValue { base, lock });
        world.set_skills(mobile, skills).expect("set");
    }

    /// Runs `uses` uses and applies their gains; returns the gains applied.
    fn train(world: &mut EcsrWorld, mobile: Serial, difficulty: Difficulty, uses: u64) -> usize {
        let mut gained = 0;
        for tick in 0..uses {
            if let Some(GameCommand::GainSkill {
                skill,
                amount,
                lower,
                ..
            }) = check(world, mobile, WRESTLING, difficulty, tick).gain
            {
                assert!(
                    world
                        .gain_skill(mobile, skill, amount, lower)
                        .expect("gain"),
                    "a command is only made when it changes something"
                );
                gained += 1;
            }
        }
        gained
    }

    const EVEN: Difficulty = Difficulty::Direct {
        chance: 5_000,
        success: true,
    };

    #[test]
    fn a_novice_gains_on_every_use() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        assert_eq!(train(&mut world, ann, EVEN, 5), 5);
        let base = world.skills_of(ann).expect("skills").base(WRESTLING);
        assert!((5..=20).contains(&base), "1 to 4 tenths a use: {base}");
    }

    #[test]
    fn gains_slow_down_as_the_skill_rises() {
        let mut world = EcsrWorld::new();
        let low = hero(&mut world);
        let high = hero(&mut world);
        with_base(&mut world, low, WRESTLING, 300, SkillLock::Up);
        with_base(&mut world, high, WRESTLING, 900, SkillLock::Up);
        let at_30 = train(&mut world, low, EVEN, 400);
        let at_90 = train(&mut world, high, EVEN, 400);
        assert!(at_30 > at_90, "{at_30} gains at 30.0, {at_90} at 90.0");
        assert!(at_90 >= 4, "never below 1 %: {at_90}");
    }

    #[test]
    fn rolls_are_the_same_for_the_same_world_and_tick() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        with_base(&mut world, ann, WRESTLING, 500, SkillLock::Up);
        for tick in 0..100 {
            assert_eq!(
                check(&world, ann, WRESTLING, EVEN, tick),
                check(&world, ann, WRESTLING, EVEN, tick)
            );
        }
    }

    #[test]
    fn no_challenge_no_lock_no_gain() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        let sure = Difficulty::Direct {
            chance: ODDS,
            success: true,
        };
        assert_eq!(
            train(&mut world, ann, sure, 50),
            0,
            "a sure thing teaches nothing"
        );

        with_base(&mut world, ann, WRESTLING, 0, SkillLock::Locked);
        assert_eq!(train(&mut world, ann, EVEN, 50), 0, "a locked skill stays");
        with_base(&mut world, ann, WRESTLING, 0, SkillLock::Down);
        assert_eq!(
            train(&mut world, ann, EVEN, 50),
            0,
            "a falling skill never rises"
        );
        with_base(&mut world, ann, WRESTLING, SKILL_CAP, SkillLock::Up);
        assert_eq!(train(&mut world, ann, EVEN, 50), 0, "capped");
    }

    #[test]
    fn a_range_use_fails_below_and_succeeds_above() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        with_base(&mut world, ann, TACTICS, 200, SkillLock::Up);
        let below = Difficulty::Range { min: 300, max: 800 };
        let above = Difficulty::Range { min: 0, max: 200 };
        for tick in 0..50 {
            assert_eq!(
                check(&world, ann, TACTICS, below, tick),
                Use {
                    success: false,
                    gain: None
                }
            );
            assert_eq!(
                check(&world, ann, TACTICS, above, tick),
                Use {
                    success: true,
                    gain: None
                }
            );
        }
        let between = Difficulty::Range { min: 0, max: 400 };
        let wins = (0..1_000)
            .filter(|&tick| check(&world, ann, TACTICS, between, tick).success)
            .count();
        assert!((400..600).contains(&wins), "about half: {wins}");
    }

    #[test]
    fn at_the_total_cap_a_falling_skill_makes_room() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        let mut skills = Skills::default();
        for skill in 0..7 {
            skills.set_base(skill, 1_000);
        }
        skills.set_base(WRESTLING, 500);
        skills.set(
            0,
            SkillValue {
                base: 500,
                lock: SkillLock::Down,
            },
        );
        world.set_skills(ann, skills).expect("set");
        assert_eq!(world.skills_of(ann).expect("skills").total(), 7_000);

        let gained = train(&mut world, ann, EVEN, 2_000);
        let now = world.skills_of(ann).expect("skills");
        assert!(gained > 0);
        assert_eq!(now.total(), 7_000, "a rise only as far as Alchemy falls");
        assert_eq!(now.base(WRESTLING), 500 + 500 - now.base(0));

        with_base(&mut world, ann, 0, now.base(0), SkillLock::Locked);
        assert_eq!(train(&mut world, ann, EVEN, 500), 0, "nothing set to fall");
    }

    #[test]
    fn creatures_and_ghosts_never_gain() {
        let mut world = EcsrWorld::new();
        let rabbit = hero(&mut world);
        world
            .set_creature(
                rabbit,
                Creature {
                    home: Point3D::new(100, 100, 0),
                    range: 3,
                    temper: Temper::Calm,
                    damage: None,
                },
            )
            .expect("creature");
        assert_eq!(train(&mut world, rabbit, EVEN, 20), 0);

        let ann = hero(&mut world);
        world.kill(ann).expect("kill");
        assert_eq!(train(&mut world, ann, EVEN, 20), 0);
    }

    /// Rolls stat gains from `uses` successful uses of `skill`, one a tick from `from`, and
    /// applies them; returns the ticks at which each stat rose.
    fn train_stats(
        world: &mut EcsrWorld,
        gains: &mut StatGains,
        mobile: Serial,
        skill: u16,
        ticks: std::ops::Range<u64>,
    ) -> Vec<(u64, Stat)> {
        let mut rose = Vec::new();
        for tick in ticks {
            for command in gains.check(world, mobile, skill, tick) {
                let GameCommand::GainStat { stat, atrophy, .. } = command else {
                    panic!("only stat gains: {command:?}");
                };
                assert!(world.gain_stat(mobile, stat, atrophy).expect("gain"));
                rose.push((tick, stat));
            }
        }
        rose
    }

    #[test]
    fn a_stat_rises_at_most_once_in_ten_minutes() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        world
            .set_stats(
                ann,
                Stats {
                    str_val: 40,
                    dex_val: 40,
                    int_val: 40,
                },
            )
            .expect("stats");
        let mut gains = StatGains::default();
        let rose = train_stats(
            &mut world,
            &mut gains,
            ann,
            WRESTLING,
            0..3 * STAT_GAIN_DELAY,
        );
        let strength: Vec<u64> = rose
            .iter()
            .filter(|(_, stat)| *stat == Stat::Str)
            .map(|(tick, _)| *tick)
            .collect();
        assert!(
            (2..=3).contains(&strength.len()),
            "Wrestling feeds Str: {strength:?}"
        );
        assert!(
            strength
                .windows(2)
                .all(|pair| pair[1] > pair[0] + STAT_GAIN_DELAY),
            "ten minutes apart: {strength:?}"
        );
        assert!(
            rose.iter().all(|(_, stat)| *stat != Stat::Int),
            "Wrestling never feeds Int"
        );
        let stats = world.stats_of(ann).expect("stats").expect("own stats");
        assert_eq!(usize::from(stats.total() - 120), rose.len());
    }

    #[test]
    fn tactics_feeds_no_stat_and_creatures_gain_none() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        let mut gains = StatGains::default();
        assert!(train_stats(&mut world, &mut gains, ann, TACTICS, 0..2_000).is_empty());
        assert!(
            train_stats(&mut world, &mut gains, ann, skill_ids::CATALOG_LEN, 0..10).is_empty(),
            "no such skill"
        );
        assert!(
            train_stats(&mut world, &mut gains, ann, skill_ids::ESPADAS_2M, 0..2_000).is_empty(),
            "a skill with no classic stand-in feeds none yet"
        );

        let rabbit = hero(&mut world);
        world
            .set_creature(
                rabbit,
                Creature {
                    home: Point3D::new(100, 100, 0),
                    range: 3,
                    temper: Temper::Calm,
                    damage: None,
                },
            )
            .expect("creature");
        assert!(train_stats(&mut world, &mut gains, rabbit, WRESTLING, 0..2_000).is_empty());
    }

    #[test]
    fn at_the_stat_cap_nothing_rises() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        let capped = Stats {
            str_val: 100,
            dex_val: 100,
            int_val: 25,
        };
        world.set_stats(ann, capped).expect("stats");
        let mut gains = StatGains::default();
        let alchemy = skill_ids::ALQUIMIA_AGUA_MAGICA;
        assert!(
            train_stats(&mut world, &mut gains, ann, alchemy, 0..2 * STAT_GAIN_DELAY).is_empty()
        );
        assert_eq!(world.stats_of(ann).expect("stats"), Some(capped));
    }

    #[test]
    fn a_locked_stat_holds_and_one_set_to_fall_makes_room() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        world
            .set_stats(
                ann,
                Stats {
                    str_val: 90,
                    dex_val: 80,
                    int_val: 55,
                },
            )
            .expect("stats");
        world
            .set_stat_lock(ann, Stat::Dex, SkillLock::Locked)
            .expect("lock");
        world
            .set_stat_lock(ann, Stat::Int, SkillLock::Down)
            .expect("lock");
        let mut gains = StatGains::default();
        let rose = train_stats(
            &mut world,
            &mut gains,
            ann,
            WRESTLING,
            0..3 * STAT_GAIN_DELAY,
        );
        assert!(!rose.is_empty());
        assert!(rose.iter().all(|(_, stat)| *stat == Stat::Str), "{rose:?}");
        let stats = world.stats_of(ann).expect("stats").expect("own stats");
        assert_eq!(stats.dex_val, 80, "Dex is locked");
        assert_eq!(
            stats.total(),
            225,
            "at the cap, Int gave a point for each of Str's"
        );
        assert_eq!(stats.str_val, 90 + u16::try_from(rose.len()).expect("few"));
    }
}
