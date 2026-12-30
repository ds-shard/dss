//! Regeneration (RFC-0023 §7): hits, stamina and mana come back with time.
//!
//! Like the other planners, nothing here touches the world. The planner keeps, per mobile with
//! a pool below its max, the tick each pool gains its next point, and hands back [`Gain`]s
//! that the shard applies as `Regenerate` commands through `ShardState::apply_command`, so a
//! replay re-runs every gain without timers of its own (RFC-0008 invariant 2).
//!
//! The clocks are not world state: never saved or logged. After a restart the first call
//! takes every mobile with a pool below its max (`EcsrWorld::wearied`) and starts its clocks
//! afresh. From then on a mobile only joins when the shard says a command may have lowered
//! its pools or brought it back ([`watched_by`]), and leaves once its pools are full, it is a
//! ghost, knocked out, offline or gone. So each tick walks the mobiles that are regenerating,
//! never every mobile.
//!
//! The rates are ModernUO's before Age of Shadows (`RegenRates.cs`): a hit every 11 s and a
//! point of stamina every 7 s for everyone, and mana by Intelligence and Meditation, from
//! 7 s down to 0.75 s.

use std::collections::BTreeMap;

use uo_ecsr::{CombatCmd, EcsrWorld, GameCommand};
use uo_types::Serial;

use crate::state::ShardState;

/// Ticks between two hits regained: 11 s at 20 ticks a second.
pub(crate) const HITS_PERIOD: u64 = 220;
/// Ticks between two points of stamina regained: 7 s at 20 ticks a second.
pub(crate) const STAM_PERIOD: u64 = 140;
/// Ticks between two points of mana regained with no Intelligence and no Meditation (7 s).
pub(crate) const MANA_PERIOD_MAX: u64 = 140;
/// Catalog id of `meditacao_fluxo`, Meditation's stand-in (RFC-0046).
pub(crate) const MEDITATION: u16 = uo_types::skill_ids::MEDITACAO_FLUXO;
/// Simulation ticks in one second.
const TICKS_PER_SECOND: f64 = 20.0;

/// What one mobile regains this tick: one point of each pool whose clock came due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gain {
    /// Who regains.
    pub mobile: Serial,
    /// Hits regained.
    pub hits: u16,
    /// Stamina regained.
    pub stam: u16,
    /// Mana regained.
    pub mana: u16,
}

/// The tick each pool of one mobile gains its next point; `None` while the pool is full.
#[derive(Debug, Default, Clone, Copy)]
struct Clocks {
    hits: Option<u64>,
    stam: Option<u64>,
    mana: Option<u64>,
}

/// The regeneration planner: the clocks of every mobile that has a pool below its max.
#[derive(Debug, Default)]
pub(crate) struct Regen {
    clocks: BTreeMap<Serial, Clocks>,
    /// Whether the mobiles already below their max (from a save) have been found.
    found: bool,
}

impl Regen {
    /// Starts watching `mobile`. A mobile with full pools leaves again on the next
    /// [`Self::due`].
    pub(crate) fn watch(&mut self, mobile: Serial) {
        self.clocks.entry(mobile).or_default();
    }

    /// How many mobiles the planner is watching.
    #[cfg(test)]
    pub(crate) fn watching(&self) -> usize {
        self.clocks.len()
    }

    /// What every watched mobile regains at `tick`, by ascending serial.
    ///
    /// A pool that drops below its max starts its clock then, so its first point comes one
    /// full period later. A ghost, an explorer knocked out, an offline character or a mobile
    /// that is gone stops being watched (resurrection, waking and logging in watch it again),
    /// and so does one whose pools are all full.
    pub(crate) fn due(
        &mut self,
        skills: &crate::skills_catalog::SkillCatalog,
        world: &EcsrWorld,
        tick: u64,
    ) -> Vec<Gain> {
        if !self.found {
            self.found = true;
            for mobile in world.wearied() {
                self.watch(mobile);
            }
        }
        let mut gains = Vec::new();
        self.clocks.retain(|&mobile, clocks| {
            let Ok(vitals) = world.vitals_of(mobile) else {
                return false;
            };
            let offline = world
                .player_character(mobile)
                .is_some_and(|character| !character.online);
            if offline || world.dead(mobile).is_some() || world.downed(mobile).is_some() {
                return false;
            }
            let hits = pool(
                &mut clocks.hits,
                vitals.hits,
                vitals.hits_max,
                HITS_PERIOD,
                tick,
            );
            let stam = pool(
                &mut clocks.stam,
                vitals.stam,
                vitals.stam_max,
                STAM_PERIOD,
                tick,
            );
            let mana_period = if vitals.mana < vitals.mana_max {
                mana_period(skills, world, mobile)
            } else {
                MANA_PERIOD_MAX
            };
            let mana = pool(
                &mut clocks.mana,
                vitals.mana,
                vitals.mana_max,
                mana_period,
                tick,
            );
            if hits + stam + mana > 0 {
                gains.push(Gain {
                    mobile,
                    hits,
                    stam,
                    mana,
                });
            }
            clocks.hits.is_some() || clocks.stam.is_some() || clocks.mana.is_some()
        });
        gains
    }
}

/// The mobile whose pools `command` may have lowered or that it brought back, so regeneration
/// should watch it: the defender of a blow, whoever loses hits to poison or smoke, a resurrected ghost
/// (it comes back with a tenth of its hits), an explorer getting up (with one hit), a character
/// logging in, and whoever spends stamina on a physical verb, a hold or a heavy load.
pub(crate) fn watched_by(command: &GameCommand) -> Option<Serial> {
    match command {
        GameCommand::Combat(CombatCmd::Strike { defender, .. }) => Some(*defender),
        GameCommand::Combat(
            CombatCmd::PoisonDamage { mobile, .. } | CombatCmd::Hurt { mobile, .. },
        )
        | GameCommand::Tire { mobile, .. } => Some(*mobile),
        GameCommand::PerformAction { actor, .. } => Some(*actor),
        GameCommand::Combat(CombatCmd::Resurrect { mobile })
        | GameCommand::Combat(CombatCmd::ReviveDowned { mobile, .. })
        | GameCommand::LogIn { mobile } => Some(*mobile),
        _ => None,
    }
}

/// Advances one pool's clock at `tick` and returns the points it gains (0 or 1). A full pool
/// stops its clock; a pool below its max starts it one `period` ahead.
fn pool(clock: &mut Option<u64>, now: u16, max: u16, period: u64, tick: u64) -> u16 {
    if now >= max {
        *clock = None;
        return 0;
    }
    let at = *clock.get_or_insert(tick + period);
    if tick < at {
        return 0;
    }
    *clock = (now + 1 < max).then_some(tick + period);
    1
}

/// Ticks between two points of mana regained for `mobile`: ModernUO's formula before Age of
/// Shadows, on half of Intelligence plus Meditation. It runs from 7 s with neither down to
/// 1 s at 100 points and 0.75 s at 120 or more. Armor and meditating come with their fronts.
fn mana_period(
    skills: &crate::skills_catalog::SkillCatalog,
    world: &EcsrWorld,
    mobile: Serial,
) -> u64 {
    let int = world
        .stats_of(mobile)
        .ok()
        .flatten()
        .unwrap_or_default()
        .int_val;
    let meditation = crate::gains::effective(skills, world, mobile, MEDITATION);
    // Meditation is in tenths of a point.
    let points = (f64::from(int) + f64::from(meditation) / 10.0) * 0.5;
    let seconds = if points <= 0.0 {
        7.0
    } else if points <= 100.0 {
        7.0 - (239.0 * points / 2400.0) + (19.0 * points * points / 48000.0)
    } else if points < 120.0 {
        1.0
    } else {
        0.75
    };
    let seconds = seconds.clamp(0.5, 7.0);
    // `seconds` is within 0.5..=7.0, so the tick count is a small positive number.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ticks = (seconds * TICKS_PER_SECOND).round() as u64;
    ticks.clamp(1, MANA_PERIOD_MAX)
}

impl ShardState {
    /// Gives back the hits, stamina and mana due this tick (RFC-0023 §10) through `Regenerate`
    /// commands, and shows them: `0xA1` to everyone who sees a mobile whose hits rose, `0xA3`
    /// and `0xA2` to its own player and its party for stamina and mana.
    pub(crate) async fn run_regen(&mut self) {
        let gains = self
            .regen
            .due(&self.config.content.skills, &self.world, self.tick);
        for gain in gains {
            let Gain {
                mobile,
                hits,
                stam,
                mana,
            } = gain;
            if self
                .apply_command(GameCommand::Regenerate {
                    mobile,
                    hits,
                    stam,
                    mana,
                })
                .is_err()
            {
                continue;
            }
            if hits > 0
                && let Ok(snapshot) = self.world.mobile_snapshot(mobile)
            {
                self.announce_hits(&snapshot).await;
            }
            if stam > 0 {
                self.announce_stamina(mobile).await;
            }
            if mana > 0 {
                self.announce_mana(mobile).await;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_ecsr::{Skills, Stats, Vitals};
    use uo_types::{Facet, Point3D};

    fn world_with_one() -> (EcsrWorld, Serial) {
        let mut world = EcsrWorld::new();
        let mobile = world
            .spawn_mobile(
                "a".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("spawn");
        (world, mobile)
    }

    fn hurt(world: &mut EcsrWorld, mobile: Serial, hits: u16, stam: u16, mana: u16) {
        let max = world.vitals_of(mobile).expect("vitals");
        world
            .set_vitals(
                mobile,
                Vitals {
                    hits,
                    stam,
                    mana,
                    ..max
                },
            )
            .expect("set vitals");
    }

    fn apply(world: &mut EcsrWorld, gains: &[Gain]) {
        for gain in gains {
            world
                .regenerate(gain.mobile, gain.hits, gain.stam, gain.mana)
                .expect("regenerate");
        }
    }

    #[test]
    fn a_full_mobile_is_never_watched() {
        let (world, mobile) = world_with_one();
        let mut regen = Regen::default();
        assert!(
            regen
                .due(&crate::Content::test_embedded().skills, &world, 0)
                .is_empty()
        );
        assert_eq!(regen.watching(), 0, "nothing below max at boot");
        regen.watch(mobile);
        assert!(
            regen
                .due(&crate::Content::test_embedded().skills, &world, 1)
                .is_empty()
        );
        assert_eq!(regen.watching(), 0, "a full mobile leaves at once");
    }

    #[test]
    fn each_pool_gains_a_point_per_period_until_full() {
        let (mut world, mobile) = world_with_one();
        hurt(&mut world, mobile, 98, 99, 100);
        let mut regen = Regen::default();
        // The first call finds the hurt mobile and starts its clocks.
        assert!(
            regen
                .due(&crate::Content::test_embedded().skills, &world, 0)
                .is_empty()
        );
        let mut hits_at = Vec::new();
        let mut stam_at = Vec::new();
        for tick in 1..=HITS_PERIOD * 3 {
            let gains = regen.due(&crate::Content::test_embedded().skills, &world, tick);
            for gain in &gains {
                if gain.hits > 0 {
                    hits_at.push(tick);
                }
                if gain.stam > 0 {
                    stam_at.push(tick);
                }
                assert_eq!(gain.mana, 0, "mana was full");
            }
            apply(&mut world, &gains);
        }
        assert_eq!(hits_at, [HITS_PERIOD, 2 * HITS_PERIOD]);
        assert_eq!(stam_at, [STAM_PERIOD]);
        let vitals = world.vitals_of(mobile).expect("vitals");
        assert_eq!((vitals.hits, vitals.stam), (100, 100));
        assert_eq!(regen.watching(), 0, "it leaves once full");
    }

    #[test]
    fn a_watched_pool_starts_its_clock_when_it_drops() {
        let (mut world, mobile) = world_with_one();
        let mut regen = Regen::default();
        assert!(
            regen
                .due(&crate::Content::test_embedded().skills, &world, 0)
                .is_empty()
        );
        world.set_hits(mobile, 50).expect("hurt");
        regen.watch(mobile);
        assert!(
            regen
                .due(&crate::Content::test_embedded().skills, &world, 1000)
                .is_empty(),
            "the clock starts now"
        );
        assert!(
            regen
                .due(
                    &crate::Content::test_embedded().skills,
                    &world,
                    1000 + HITS_PERIOD - 1
                )
                .is_empty()
        );
        assert_eq!(
            regen.due(
                &crate::Content::test_embedded().skills,
                &world,
                1000 + HITS_PERIOD
            ),
            [Gain {
                mobile,
                hits: 1,
                stam: 0,
                mana: 0
            }]
        );
    }

    #[test]
    fn ghosts_and_offline_characters_stop_regenerating() {
        let (mut world, mobile) = world_with_one();
        world.set_hits(mobile, 1).expect("hurt");
        let mut regen = Regen::default();
        assert!(
            regen
                .due(&crate::Content::test_embedded().skills, &world, 0)
                .is_empty()
        );
        assert_eq!(regen.watching(), 1);
        world.kill(mobile).expect("kill");
        assert!(
            regen
                .due(&crate::Content::test_embedded().skills, &world, HITS_PERIOD)
                .is_empty()
        );
        assert_eq!(regen.watching(), 0, "a ghost leaves");
        assert!(
            world.regenerate(mobile, 1, 0, 0).is_err(),
            "a ghost is refused"
        );
    }

    #[test]
    fn mana_follows_intelligence_and_meditation() {
        let (mut world, mobile) = world_with_one();
        world
            .set_stats(
                mobile,
                Stats {
                    str_val: 50,
                    dex_val: 50,
                    int_val: 0,
                },
            )
            .expect("stats");
        let skills = &crate::Content::test_embedded().skills;
        assert_eq!(mana_period(skills, &world, mobile), MANA_PERIOD_MAX);
        world
            .set_stats(
                mobile,
                Stats {
                    str_val: 50,
                    dex_val: 50,
                    int_val: 100,
                },
            )
            .expect("stats");
        // Half of 100 Intelligence is 50 points: about 3 s.
        assert_eq!(
            mana_period(&crate::Content::test_embedded().skills, &world, mobile),
            60
        );
        let mut skills = Skills::default();
        skills.set_base(MEDITATION, 1000);
        world.set_skills(mobile, skills).expect("skills");
        // (100 + 100) / 2 is 100 points: 1 s.
        assert_eq!(
            mana_period(&crate::Content::test_embedded().skills, &world, mobile),
            20
        );
        world
            .set_stats(
                mobile,
                Stats {
                    str_val: 50,
                    dex_val: 50,
                    int_val: 140,
                },
            )
            .expect("stats");
        assert_eq!(
            mana_period(&crate::Content::test_embedded().skills, &world, mobile),
            15,
            "0.75 s at 120 points"
        );
    }

    #[test]
    fn regeneration_is_watched_after_blows_efforts_resurrection_and_login() {
        let a = Serial::new(1);
        let b = Serial::new(2);
        assert_eq!(
            watched_by(&GameCommand::Combat(CombatCmd::Strike {
                attacker: a,
                defender: b,
                damage: 3
            })),
            Some(b)
        );
        assert_eq!(
            watched_by(&GameCommand::Combat(CombatCmd::Resurrect { mobile: a })),
            Some(a)
        );
        assert_eq!(watched_by(&GameCommand::LogIn { mobile: a }), Some(a));
        let tire = GameCommand::Tire { mobile: a, stam: 8 };
        assert_eq!(watched_by(&tire), Some(a));
        let taunt = GameCommand::PerformAction {
            actor: a,
            action: uo_ecsr::PhysicalAction::Taunt { target: b },
        };
        assert_eq!(watched_by(&taunt), Some(a));
        assert_eq!(
            watched_by(&GameCommand::Combat(CombatCmd::SetWarMode {
                mobile: a,
                war_mode: true
            })),
            None
        );
    }
}
