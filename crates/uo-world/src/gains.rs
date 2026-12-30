//! Skills and stats that rise with use, plus mastery decay above the floor (RFC-0015, RFC-0046).
//!
//! Like the combat planner, nothing here touches the world: [`check`] rolls one use of a
//! skill and hands back the [`GameCommand::GainSkill`] the shard applies through
//! `ShardState::apply_command`, so every gain is in the op-log and a replay never rolls. Rolls
//! hash the mobile's serial, the tick and the skill, never a clock.
//!
//! A skill below `10.0` gains on every use; above that, there is no global `SKILL_TOTAL_CAP`:
//! chance scales with the room left under [`SKILL_CAP`], how hard the use was, the skill's
//! GURPS difficulty from [`SkillCatalog`], and a `2x` re-learning boost when below
//! `peak_base`. Unused mastery above the decay floor gently softens via logged
//! [`GameCommand::DecaySkill`] commands ([`plan_skill_decay`]).

use std::collections::BTreeMap;

use uo_ecsr::{EcsrWorld, GameCommand, SkillValue};
use uo_types::{SKILL_CAP, SKILL_COUNT, STAT_CAP, Serial, SkillLock, Stat, skill_ids};

use crate::creatures::mix;
use crate::skills_catalog::{BPS_SCALE, SkillCatalog};

/// Catalog id of `tatica_combate`, which scales damage and is checked by every blow that lands.
pub(crate) const TACTICS: u16 = skill_ids::TATICA_COMBATE;
/// Catalog id of `briga`, the skill of bare hands.
pub(crate) const WRESTLING: u16 = skill_ids::BRIGA;
/// Ticks a mastered skill stays idle before softening by 0.1 (7 days at 20 TPS, provisional).
pub(crate) const SKILL_DECAY_IDLE_TICKS: u64 = 7 * 24 * 60 * 60 * 20;
/// How often the shard checks online players for unused mastery decay (1 minute at 20 TPS).
pub(crate) const SKILL_DECAY_CHECK_INTERVAL: u64 = 60 * 20;
/// `skills`' effective value in `skill`, in tenths (RFC-0046): its own base, or the best of
/// what the catalog's defaults give it from the skills it defaults to, whichever is higher.
/// An id outside the catalog is `0`.
pub(crate) fn effective_in(catalog: &SkillCatalog, skills: &uo_ecsr::Skills, skill: u16) -> u16 {
    catalog.effective_skill(skill, |id| skills.base(id))
}

/// `mobile`'s effective value in `skill`, in tenths ([`effective_in`]).
pub(crate) fn effective(
    catalog: &SkillCatalog,
    world: &EcsrWorld,
    mobile: Serial,
    skill: u16,
) -> u16 {
    world
        .skills_of(mobile)
        .map_or(0, |skills| effective_in(catalog, &skills, skill))
}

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
    catalog: &SkillCatalog,
    world: &EcsrWorld,
    mobile: Serial,
    skill: u16,
    difficulty: Difficulty,
    tick: u64,
) -> Use {
    let seed = mix(u64::from(mobile.raw()) ^ mix(tick ^ GAIN_SALT ^ (u64::from(skill) << 40)));
    let Some(spec) = catalog.get(skill) else {
        return Use {
            success: false,
            gain: None,
        };
    };
    let skills = world.skills_of(mobile).unwrap_or_default();
    let value = skills.get(skill);
    let (chance, success) = match difficulty {
        Difficulty::Direct { chance, success } => (chance, success),
        // A use succeeds by the effective value, so a default helps; the gain is to the base.
        Difficulty::Range { min, max } => {
            let value = SkillValue {
                base: effective_in(catalog, &skills, skill),
                ..value
            };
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
    let gains = value.base < EASY_GAINS_BELOW || {
        let room = ODDS * u64::from(SKILL_CAP.saturating_sub(value.base)) / u64::from(SKILL_CAP);
        let lacking = (ODDS - chance) * if success { 5 } else { 2 } / 10;
        let base_chance = (room / 2 + lacking) / 2;
        let scaled = base_chance * spec.difficulty.gain_multiplier_bps() / u64::from(BPS_SCALE);
        let boosted = if value.base < value.peak_base {
            scaled.saturating_mul(2)
        } else {
            scaled
        };
        let gain_chance = boosted.clamp(MIN_GAIN_CHANCE, ODDS);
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
    let gain = skills
        .gain(skill, amount, false, tick)
        .map(|_| GameCommand::GainSkill {
            mobile,
            skill,
            amount,
            lower: false,
        });
    Use { success, gain }
}

/// Deterministic planner emitting [`GameCommand::DecaySkill`] for every skill of `mobile`
/// above `floor` that has gone unused for at least `idle_ticks` (RFC-0046).
pub(crate) fn plan_skill_decay(
    world: &EcsrWorld,
    mobile: Serial,
    tick: u64,
    idle_ticks: u64,
    floor: u16,
) -> Vec<GameCommand> {
    if !can_gain(world, mobile) {
        return Vec::new();
    }
    let Ok(skills) = world.skills_of(mobile) else {
        return Vec::new();
    };
    skills
        .0
        .iter()
        .filter(|(_, value)| {
            value.base > floor
                && value.last_used_tick > 0
                && tick.saturating_sub(value.last_used_tick) >= idle_ticks
        })
        .map(|(&skill, _)| GameCommand::DecaySkill {
            mobile,
            skill,
            amount: 1,
            floor,
        })
        .collect()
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
        catalog: &SkillCatalog,
        world: &EcsrWorld,
        mobile: Serial,
        skill: u16,
        tick: u64,
    ) -> Vec<GameCommand> {
        if tick >= self.pruned_at + STAT_GAIN_DELAY {
            self.last.retain(|_, last| *last + STAT_GAIN_DELAY >= tick);
            self.pruned_at = tick;
        }
        // A catalog skill feeds what the classic skill it stands for fed, else what its
        // governing attribute feeds (RFC-0046).
        let feeds = if let Some(classic) =
            skill_ids::to_legacy(skill).and_then(|old| STAT_GAINS.get(usize::from(old)))
        {
            *classic
        } else if let Some(spec) = catalog.get(skill) {
            spec.base_attr.stat_feeds()
        } else {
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
        for (stat, feed) in Stat::ALL.into_iter().zip(&feeds) {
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
        skills.set(skill, SkillValue::new(base, lock));
        world.set_skills(mobile, skills).expect("set");
    }

    /// Runs `uses` uses and applies their gains; returns the gains applied.
    fn train_skill(
        world: &mut EcsrWorld,
        mobile: Serial,
        skill: u16,
        difficulty: Difficulty,
        uses: u64,
    ) -> usize {
        let mut gained = 0;
        for tick in 1..=uses {
            if let Some(GameCommand::GainSkill {
                skill,
                amount,
                lower,
                ..
            }) = check(
                &crate::Content::test_embedded().skills,
                world,
                mobile,
                skill,
                difficulty,
                tick,
            )
            .gain
            {
                assert!(
                    world
                        .gain_skill(mobile, skill, amount, lower, tick)
                        .expect("gain"),
                    "a command is only made when it changes something"
                );
                gained += 1;
            }
        }
        gained
    }

    fn train(world: &mut EcsrWorld, mobile: Serial, difficulty: Difficulty, uses: u64) -> usize {
        train_skill(world, mobile, WRESTLING, difficulty, uses)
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
        let base = world.skills_of(ann).expect("skills").get(WRESTLING).base;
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
                check(
                    &crate::Content::test_embedded().skills,
                    &world,
                    ann,
                    WRESTLING,
                    EVEN,
                    tick
                ),
                check(
                    &crate::Content::test_embedded().skills,
                    &world,
                    ann,
                    WRESTLING,
                    EVEN,
                    tick
                )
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
                check(
                    &crate::Content::test_embedded().skills,
                    &world,
                    ann,
                    TACTICS,
                    below,
                    tick
                ),
                Use {
                    success: false,
                    gain: None
                }
            );
            assert_eq!(
                check(
                    &crate::Content::test_embedded().skills,
                    &world,
                    ann,
                    TACTICS,
                    above,
                    tick
                ),
                Use {
                    success: true,
                    gain: None
                }
            );
        }
        let between = Difficulty::Range { min: 0, max: 400 };
        let wins = (0..1_000)
            .filter(|&tick| {
                check(
                    &crate::Content::test_embedded().skills,
                    &world,
                    ann,
                    TACTICS,
                    between,
                    tick,
                )
                .success
            })
            .count();
        assert!((400..600).contains(&wins), "about half: {wins}");
    }

    #[test]
    fn no_global_cap_allows_gains_past_seven_hundred() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        let mut skills = Skills::default();
        for id in 0..8_u16 {
            skills.set_base(id, 1_000);
        }
        skills.set_base(WRESTLING, 500);
        world.set_skills(ann, skills).expect("set");
        assert!(world.skills_of(ann).expect("skills").total() > 7_000);

        let gained = train(&mut world, ann, EVEN, 200);
        let now = world.skills_of(ann).expect("skills");
        assert!(gained > 0, "gains continue with no global cap");
        assert_eq!(
            now.get(WRESTLING).base,
            500 + u16::try_from(gained).expect("fits")
        );
    }

    #[test]
    fn gurps_difficulty_scales_gain_rate() {
        let catalog = &crate::Content::test_embedded().skills;
        let easy_id = catalog.by_slug("adagas_laminas_curtas").expect("easy").id;
        let hard_id = catalog
            .by_slug("explosivos_detonadores")
            .expect("very_hard")
            .id;
        let mut world = EcsrWorld::new();
        let easy_hero = hero(&mut world);
        let hard_hero = hero(&mut world);
        with_base(&mut world, easy_hero, easy_id, 300, SkillLock::Up);
        with_base(&mut world, hard_hero, hard_id, 300, SkillLock::Up);
        let easy_gains = train_skill(&mut world, easy_hero, easy_id, EVEN, 800);
        let hard_gains = train_skill(&mut world, hard_hero, hard_id, EVEN, 800);
        assert!(
            easy_gains > hard_gains,
            "easy ({easy_gains}) should advance faster than very_hard ({hard_gains})"
        );
    }

    #[test]
    fn mastery_decay_only_softens_above_floor_and_speeds_relearning() {
        let mut world = EcsrWorld::new();
        let ann = hero(&mut world);
        let floor = crate::Content::test_embedded().skills.decay_floor_tenths();
        let mut skills = Skills::default();
        skills.set(
            250,
            SkillValue {
                base: 850,
                lock: SkillLock::Up,
                peak_base: 850,
                last_used_tick: 100,
            },
        );
        skills.set(
            WRESTLING,
            SkillValue {
                base: floor.saturating_sub(50),
                lock: SkillLock::Up,
                peak_base: 0,
                last_used_tick: 100,
            },
        );
        world.set_skills(ann, skills).expect("set");

        let due = plan_skill_decay(
            &world,
            ann,
            100 + SKILL_DECAY_IDLE_TICKS,
            SKILL_DECAY_IDLE_TICKS,
            floor,
        );
        assert_eq!(
            due,
            vec![GameCommand::DecaySkill {
                mobile: ann,
                skill: 250,
                amount: 1,
                floor,
            }]
        );
        assert!(
            world
                .decay_skill(ann, 250, 200, floor, 100 + SKILL_DECAY_IDLE_TICKS)
                .expect("decay")
        );
        let decayed = world.skills_of(ann).expect("skills").get(250);
        assert_eq!(decayed.base, floor, "never drops below mastery floor");
        assert_eq!(decayed.peak_base, 850, "remembers peak mastery");

        // Re-learning below peak_base gains faster than climbing fresh from the same base.
        let fresh = hero(&mut world);
        with_base(&mut world, fresh, 250, floor, SkillLock::Up);
        let relearn_gains = train_skill(&mut world, ann, 250, EVEN, 800);
        let fresh_gains = train_skill(&mut world, fresh, 250, EVEN, 800);
        assert!(
            relearn_gains > fresh_gains,
            "relearn ({relearn_gains}) should beat fresh ({fresh_gains})"
        );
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
            for command in gains.check(
                &crate::Content::test_embedded().skills,
                world,
                mobile,
                skill,
                tick,
            ) {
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
        let past_end =
            u16::try_from(crate::Content::test_embedded().skills.skills().len()).expect("fits u16");
        assert!(
            train_stats(&mut world, &mut gains, ann, past_end, 0..10).is_empty(),
            "no such skill"
        );
        // Extended catalog skills (>= 58) fall back to base_attr.stat_feeds().
        let extended = train_stats(&mut world, &mut gains, ann, 253, 0..STAT_GAIN_DELAY);
        assert!(
            extended.iter().any(|(_, stat)| *stat == Stat::Str),
            "bebida_tolerancia (FOR) feeds Str: {extended:?}"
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
