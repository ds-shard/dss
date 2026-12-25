//! Bandages (basic parity front 8): applying them takes time, and the healer's skills decide
//! how much they heal.
//!
//! Like the other planners, nothing here touches the world. [`Bandaging`] keeps, per healer,
//! who it is bandaging, the tick the work is done and how often its fingers slipped; the shard
//! asks it each tick which bandages are done and rolls their outcome with [`finish`], then
//! applies the result as `Restore` and `GainSkill` commands, so a replay never rolls (RFC-0008
//! invariant 2). The bandage itself was used up (`ConsumeItem`) when the work began. The
//! planner is never saved: a restart drops the bandages being applied.
//!
//! The rules are ModernUO's before Age of Shadows (`Bandage.cs`, `BandageContext`): a healer
//! takes 9.4 s plus 0.6 s for every 10 Dexterity below 120 to bandage itself, and 3, 4 or 5 s
//! to bandage someone else (Dexterity 100 and up, 40 and up, below 40). The patient must stay
//! within one tile. A blow that lands on the healer makes its fingers slip, each slip taking
//! 2 % off the chance and 4 hits off the heal.
//!
//! A bandage on someone knocked out gets them up instead (RFC-0043 §3), in the same time and
//! reach and with no roll; `ReviveDowned` is what it ends in.

use std::collections::BTreeMap;

use uo_types::Serial;

use crate::creatures::mix;
use crate::gains::ODDS;

/// Catalog id of `primeiros_socorros`, the skill that bandages people (RFC-0046).
pub(crate) const HEALING: u16 = uo_types::skill_ids::PRIMEIROS_SOCORROS;
/// Catalog id of `diagnostico_medico`, Anatomy's stand-in, which adds to a bandage's heal on
/// people.
pub(crate) const ANATOMY: u16 = uo_types::skill_ids::DIAGNOSTICO_MEDICO;
/// Catalog id of `veterinaria`, the skill that bandages animals and monsters.
pub(crate) const VETERINARY: u16 = uo_types::skill_ids::VETERINARIA;
/// Catalog id of `bestiario_feras`, Animal Lore's stand-in, which adds to a bandage's heal on
/// animals and monsters.
pub(crate) const ANIMAL_LORE: u16 = uo_types::skill_ids::BESTIARIO_FERAS;
/// How far, in tiles, the patient may be from the healer, when it starts and when it ends.
pub(crate) const BANDAGE_RANGE: u16 = 1;
/// Simulation ticks in a tenth of a second (20 ticks a second).
const TICKS_PER_TENTH: i64 = 2;
/// Salt that keeps bandage rolls apart from the other rolls of the same tick.
const BANDAGE_SALT: u64 = 0xBA4D_A6E0_0000_0001;
/// Salt for the roll of a bandage that cures poison.
const CURE_SALT: u64 = 0xBA4D_A6E0_C0BE_0031;

/// One bandage being applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Work {
    /// Who is bandaged (the healer itself for a self-bandage).
    pub patient: Serial,
    /// The tick the bandage is done.
    pub done_at: u64,
    /// How often the healer's fingers slipped so far.
    pub slips: u16,
    /// The fall it is to get the patient up from, by the tick of that fall; `None` when the
    /// patient was on its feet as the work began.
    pub fall: Option<u64>,
}

/// Every bandage being applied, by healer. A healer applies one at a time.
#[derive(Debug, Default)]
pub(crate) struct Bandaging {
    work: BTreeMap<Serial, Work>,
}

impl Bandaging {
    /// `healer` starts bandaging `patient`, who lies knocked out since `fall` or stands, at
    /// `tick`, dropping a bandage it was still applying. Returns the tick it is done.
    pub(crate) fn begin(
        &mut self,
        healer: Serial,
        patient: Serial,
        fall: Option<u64>,
        dex: u16,
        tick: u64,
    ) -> u64 {
        let done_at = tick.saturating_add(delay_ticks(healer == patient, dex));
        self.work.insert(
            healer,
            Work {
                patient,
                done_at,
                slips: 0,
                fall,
            },
        );
        done_at
    }

    /// `healer` drops the bandage it was applying, if any. Returns whether it was.
    pub(crate) fn stop(&mut self, healer: Serial) -> bool {
        self.work.remove(&healer).is_some()
    }

    /// `healer`'s fingers slip, if it is bandaging. Returns whether it was.
    pub(crate) fn slip(&mut self, healer: Serial) -> bool {
        match self.work.get_mut(&healer) {
            Some(work) => {
                work.slips = work.slips.saturating_add(1);
                true
            }
            None => false,
        }
    }

    /// The bandage `healer` is applying, if any.
    #[cfg(test)]
    pub(crate) fn work_of(&self, healer: Serial) -> Option<Work> {
        self.work.get(&healer).copied()
    }

    /// Whether no one is bandaging.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.work.is_empty()
    }

    /// The bandages done at `tick`, by ascending healer, removed from the planner.
    pub(crate) fn due(&mut self, tick: u64) -> Vec<(Serial, Work)> {
        let done: Vec<Serial> = self
            .work
            .iter()
            .filter(|(_, work)| work.done_at <= tick)
            .map(|(&healer, _)| healer)
            .collect();
        done.into_iter()
            .filter_map(|healer| self.work.remove(&healer).map(|work| (healer, work)))
            .collect()
    }
}

/// Ticks a bandage takes: on oneself, 9.4 s plus 0.6 s for every 10 Dexterity below 120 (less
/// above it); on someone else, 3 s from 100 Dexterity, 4 s from 40, else 5 s. Never below one
/// tick.
pub(crate) fn delay_ticks(on_self: bool, dex: u16) -> u64 {
    let tenths: i64 = if on_self {
        94 + 6 * (120 - i64::from(dex)) / 10
    } else if dex >= 100 {
        30
    } else if dex >= 40 {
        40
    } else {
        50
    };
    u64::try_from(tenths * TICKS_PER_TENTH).unwrap_or(0).max(1)
}

/// How a bandage turned out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It healed this many hits (at least 1). `barely` when the roll came below one hit.
    Healed {
        /// Hits healed.
        hits: u16,
        /// Whether it healed so little that the healer is told it barely helped.
        barely: bool,
    },
    /// The healer failed: it barely helped and healed nothing.
    Failed,
}

/// Rolls a finished bandage: the chance is `(primary + 10) / 100` less 2 % a slip; a success
/// heals `secondary / 5 + primary / 5 + 3` to `secondary / 5 + primary / 2 + 10` hits, plus a
/// hundredth of the patient's max hits for an animal or monster, less 4 a slip, at least 1.
/// Skills are in tenths, as stored. The roll hashes the healer, the tick and the slips.
pub(crate) fn finish(
    healer: Serial,
    tick: u64,
    primary: u16,
    secondary: u16,
    slips: u16,
    patient_hits_max: u16,
    creature_body: bool,
) -> Outcome {
    let seed = mix(u64::from(healer.raw()) ^ mix(tick ^ BANDAGE_SALT));
    let chance = (u64::from(primary) + 100) * 10;
    let chance = chance.saturating_sub(u64::from(slips) * 200);
    if mix(seed ^ 1) % ODDS >= chance {
        return Outcome::Failed;
    }
    // Hits in tenths, so the skills' tenths are kept until the end.
    let min = u64::from(secondary) / 5 + u64::from(primary) / 5 + 30;
    let max = u64::from(secondary) / 5 + u64::from(primary) / 2 + 100;
    let mut heal = min + mix(seed ^ 2) % (max - min + 1);
    if creature_body {
        heal += u64::from(patient_hits_max) / 10;
    }
    let heal = heal.saturating_sub(u64::from(slips) * 40);
    if heal < 10 {
        return Outcome::Healed {
            hits: 1,
            barely: true,
        };
    }
    Outcome::Healed {
        hits: u16::try_from(heal / 10).unwrap_or(u16::MAX),
        barely: false,
    }
}

/// Skill, in tenths, that both the healer's primary and secondary skill need to cure poison
/// with a bandage (60.0).
pub(crate) const CURE_SKILL: u16 = 600;

/// Rolls a finished bandage on a poisoned patient (RFC-0029 §7, ModernUO's `BandageContext`
/// before Age of Shadows): with `primary` and `secondary` both at [`CURE_SKILL`], it cures with
/// a chance of `(primary - 30) / 50`, less 10 % a poison level and 2 % a slip. Below that skill
/// it never cures. Hashed like [`finish`], with its own salt.
pub(crate) fn cures_poison(
    healer: Serial,
    tick: u64,
    primary: u16,
    secondary: u16,
    level: u8,
    slips: u16,
) -> bool {
    if primary < CURE_SKILL || secondary < CURE_SKILL {
        return false;
    }
    let odds = i64::try_from(ODDS).unwrap_or(i64::MAX);
    let chance = (i64::from(primary) - 300) * odds / 500
        - i64::from(level) * odds / 10
        - i64::from(slips) * odds / 50;
    let Ok(chance) = u64::try_from(chance) else {
        return false;
    };
    let seed = mix(u64::from(healer.raw()) ^ mix(tick ^ CURE_SALT));
    seed % ODDS < chance
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bandages_cure_poison_only_from_sixty_and_by_level() {
        let healer = Serial::new(5);
        let cured = |primary, secondary, level, slips| {
            (0..2000)
                .filter(|&tick| cures_poison(healer, tick, primary, secondary, level, slips))
                .count()
        };
        assert_eq!(cured(599, 1000, 0, 0), 0, "Healing below 60 never cures");
        assert_eq!(cured(1000, 599, 0, 0), 0, "Anatomy below 60 never cures");
        // 60.0: 60 % on lesser poison, 30 % on deadly, 20 % on lethal.
        assert!((1100..=1300).contains(&cured(600, 600, 0, 0)));
        assert!((500..=700).contains(&cured(600, 600, 3, 0)));
        assert!((300..=500).contains(&cured(600, 600, 4, 0)));
        // 80.0: always on lesser, 60 % on lethal; 100.0: always, even on lethal.
        assert_eq!(cured(800, 800, 0, 0), 2000);
        assert!((1100..=1300).contains(&cured(800, 800, 4, 0)));
        assert_eq!(cured(1000, 1000, 4, 0), 2000);
        assert!(
            cured(600, 600, 0, 10) < cured(600, 600, 0, 0),
            "slips lower the chance"
        );
    }

    #[test]
    fn bandages_take_modernuo_pre_aos_times() {
        // 9.4 s at 120 Dexterity, 15.4 s at 20, on oneself.
        assert_eq!(delay_ticks(true, 120), 188);
        assert_eq!(delay_ticks(true, 20), 308);
        assert_eq!(delay_ticks(true, 50), 272);
        // On others: 3, 4 or 5 seconds.
        assert_eq!(delay_ticks(false, 100), 60);
        assert_eq!(delay_ticks(false, 40), 80);
        assert_eq!(delay_ticks(false, 39), 100);
    }

    #[test]
    fn a_healer_applies_one_bandage_and_slips_while_it_does() {
        let healer = Serial::new(1);
        let patient = Serial::new(2);
        let mut planner = Bandaging::default();
        assert!(!planner.slip(healer), "nothing to slip on");
        let done = planner.begin(healer, patient, None, 50, 100);
        assert_eq!(done, 180);
        assert!(planner.slip(healer));
        assert_eq!(planner.work_of(healer).map(|w| w.slips), Some(1));
        // A second bandage replaces the first, slips and all.
        planner.begin(healer, healer, None, 50, 110);
        assert_eq!(
            planner.work_of(healer).map(|w| (w.patient, w.slips)),
            Some((healer, 0))
        );
        assert!(planner.due(200).is_empty());
        let due = planner.due(382);
        assert_eq!(due.len(), 1);
        assert!(planner.work_of(healer).is_none(), "done bandages leave");
        assert!(!planner.stop(healer), "nothing to drop");
        planner.begin(healer, patient, None, 50, 400);
        assert!(planner.stop(healer));
        assert!(planner.is_idle());
    }

    #[test]
    fn skill_decides_the_chance_and_the_heal() {
        // A grandmaster always succeeds (chance 110 %) and heals 43 to 80 hits with GM Anatomy.
        for tick in 0..200 {
            match finish(Serial::new(5), tick, 1000, 1000, 0, 50, false) {
                Outcome::Healed { hits, barely } => {
                    assert!((43..=80).contains(&hits), "{hits}");
                    assert!(!barely);
                }
                Outcome::Failed => panic!("a grandmaster never fails"),
            }
        }
        // With no skill the chance is 10 %, and a success heals 3 to 10.
        let healed = (0..1000)
            .filter_map(
                |tick| match finish(Serial::new(5), tick, 0, 0, 0, 50, false) {
                    Outcome::Healed { hits, .. } => Some(hits),
                    Outcome::Failed => None,
                },
            )
            .collect::<Vec<_>>();
        assert!((50..=150).contains(&healed.len()), "{}", healed.len());
        assert!(healed.iter().all(|hits| (3..=10).contains(hits)));
        // Each slip costs 4 hits and 2 %, down to a heal that barely helps.
        for tick in 0..200 {
            match finish(Serial::new(5), tick, 1000, 0, 15, 50, false) {
                Outcome::Healed { hits, barely } => assert!(barely && hits == 1),
                Outcome::Failed => {}
            }
        }
    }

    #[test]
    fn slips_cut_the_heal_and_animals_heal_a_hundredth_more() {
        let plain = finish(Serial::new(9), 3, 1000, 1000, 0, 400, false);
        let animal = finish(Serial::new(9), 3, 1000, 1000, 0, 400, true);
        let slipped = finish(Serial::new(9), 3, 1000, 1000, 2, 400, false);
        let hits = |outcome| match outcome {
            Outcome::Healed { hits, .. } => hits,
            Outcome::Failed => 0,
        };
        assert_eq!(hits(animal), hits(plain) + 4, "400 max hits add 4");
        assert_eq!(hits(slipped) + 8, hits(plain), "two slips take 8");
    }
}
