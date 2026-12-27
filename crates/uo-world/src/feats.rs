//! Experience (RFC-0033 §3.1): the first kill of each species and feats. A level gives a place for
//! one more essence and more soul power ([`uo_ecsr::xp_for_level`]).
//!
//! A kill counts, whole, for everyone who hurt the creature and is in the party of whoever struck
//! last ([`ShardState::learners`]); who struck last matters no further.
//!
//! No feat is stored: each follows from a count, and is done on the kill or the return that takes
//! the count there. Kills and cycles only grow, so theirs are done once; a fall starts the run of
//! [`Feat::Unfallen`] again. Every number here is provisional.

use std::collections::BTreeSet;

use uo_ecsr::{ExplorerProgress, GameCommand, grade_rank};
use uo_types::{Facet, Serial};

use crate::state::ShardState;

/// Cycles in a row with no fall that make a feat, and as many more the next.
pub(crate) const UNFALLEN_CYCLES: u32 = 3;
/// The kills of one species that make a feat are this, then ten times that, and so on.
pub(crate) const SLAYER_KILLS: u32 = 10;

/// Something an explorer did that is worth experience.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Feat {
    /// Came back from the first cycle it went into.
    FirstReturn,
    /// Went through this many cycles in a row without a fall.
    Unfallen(u32),
    /// Killed this many of one species.
    Slayer(u32),
}

impl Feat {
    /// The feats of a return from the Labyrinth by an explorer that is at `progress`.
    fn of_return(progress: ExplorerProgress) -> Vec<Self> {
        let unfallen = progress.cycles_unfallen();
        let first = (progress.cycles_entered == 1).then_some(Self::FirstReturn);
        let run = (unfallen > 0 && unfallen.is_multiple_of(UNFALLEN_CYCLES))
            .then_some(Self::Unfallen(unfallen));
        first.into_iter().chain(run).collect()
    }

    /// The feat of the kill that makes `kills` of its species.
    fn of_kill(kills: u32) -> Option<Self> {
        let tens = kills.checked_ilog10().filter(|&tens| tens > 0)?;
        (kills == SLAYER_KILLS.pow(tens)).then_some(Self::Slayer(kills))
    }

    /// Its number in the op-log. One is never given to another feat.
    const fn id(self) -> u16 {
        match self {
            Self::FirstReturn => 1,
            Self::Unfallen(_) => 2,
            Self::Slayer(_) => 3,
        }
    }

    pub(crate) const fn xp(self) -> u32 {
        match self {
            Self::FirstReturn | Self::Unfallen(_) => 2,
            Self::Slayer(kills) => match kills.checked_ilog10() {
                Some(tens) => tens,
                None => 0,
            },
        }
    }
}

/// The experience of the first kill of a species whose essence is of `grade`.
pub(crate) const fn first_kill_xp(grade: u8) -> u32 {
    grade_rank(grade) as u32
}

impl ShardState {
    /// Who learns from the death of the creature `fallen`, that `killer` struck last, by ascending
    /// serial: whoever hurt it with their own hands and is `killer` or in its party. A pet learns
    /// nothing, and its blow teaches its master nothing, but the last blow of a pet is as good as
    /// its master's for those who fought beside it.
    pub(crate) fn learners(&mut self, fallen: Serial, killer: Option<Serial>) -> Vec<Serial> {
        let mut hurt_it = self.threats.blows_on(fallen);
        let Some(killer) = killer else {
            return Vec::new();
        };
        hurt_it.insert(killer);
        let person = self.world.controlled_by(killer).unwrap_or(killer);
        let together = |one: &Serial| *one == person || self.parties.together(*one, person);
        hurt_it.into_iter().filter(together).collect()
    }

    /// [`Self::count_kill`] for each of `learners`. Returns the most that one of them had killed
    /// before.
    pub(crate) async fn count_kills(
        &mut self,
        learners: &[Serial],
        name: &str,
        essence: &str,
        grade: u8,
    ) -> Option<u32> {
        let mut most = None;
        for &learner in learners {
            most = most.max(self.count_kill(learner, name, essence, grade).await);
        }
        most
    }

    /// `explorer` killed one of the species `name`, whose essence is `essence` (its prefab) of
    /// `grade`: the kill is counted, and earns what it is worth. Returns how many it had killed
    /// before, or `None` when the kill does not count for it: it is no explorer of a shard with
    /// explorers, or is dead for good by the time its poison kills.
    async fn count_kill(
        &mut self,
        explorer: Serial,
        name: &str,
        essence: &str,
        grade: u8,
    ) -> Option<u32> {
        if !self.config.explorers
            || !self.world.is_explorer(explorer)
            || self.world.permadead(explorer).is_some()
        {
            return None;
        }
        let earlier = self.world.species_kills(explorer, essence).ok()?;
        if self.world.has_first_kill(explorer, essence) == Ok(false) {
            let xp_awarded = first_kill_xp(grade);
            let first = GameCommand::RecordFirstKill {
                explorer,
                species_prefab: essence.to_string(),
                xp_awarded,
            };
            let why = format!("Você aprende como {name} luta e morre.");
            self.earn(explorer, first, xp_awarded, &why).await;
        }
        let count = GameCommand::CountSpeciesKill {
            explorer,
            species_prefab: essence.to_string(),
        };
        self.apply_command(count).ok()?;
        if let Some(feat) = Feat::of_kill(earlier.saturating_add(1)) {
            self.award(explorer, feat, name).await;
        }
        Some(earlier)
    }

    /// The explorers the expulsion of the floor on `facet` is about to send home, their players
    /// in play or not.
    pub(crate) fn explorers_inside(&self, facet: Facet) -> Vec<Serial> {
        let characters = self
            .world
            .characters()
            .into_iter()
            .map(|(mobile, _)| mobile);
        let players: BTreeSet<Serial> = characters
            .chain(self.serial_to_session.keys().copied())
            .collect();
        players
            .into_iter()
            .filter(|&player| {
                self.world.is_explorer(player)
                    && self.world.permadead(player).is_none()
                    && self.world.cycle_entry(player).is_some()
                    && self
                        .world
                        .entity_placement(player)
                        .is_some_and(|(there, _)| there == facet)
            })
            .collect()
    }

    /// `returned` are back from a cycle of the Labyrinth.
    pub(crate) async fn welcome_back(&mut self, returned: Vec<Serial>) {
        for explorer in returned {
            let Ok(progress) = self.world.explorer_progress(explorer) else {
                continue;
            };
            for feat in Feat::of_return(progress) {
                self.award(explorer, feat, "").await;
            }
        }
    }

    /// `explorer` did `feat`; `species` is what it killed, for [`Feat::Slayer`].
    async fn award(&mut self, explorer: Serial, feat: Feat, species: &str) {
        let xp_awarded = feat.xp();
        let why = match feat {
            Feat::FirstReturn => "Você voltou do Labirinto.".to_string(),
            Feat::Unfallen(cycles) => format!("{cycles} ciclos seguidos sem cair."),
            Feat::Slayer(kills) => format!("Você já matou {species} {kills} vezes."),
        };
        let award = GameCommand::AwardAchievement {
            explorer,
            achievement_id: feat.id(),
            xp_awarded,
        };
        self.earn(explorer, award, xp_awarded, &why).await;
    }

    /// Applies `earning`, which gives `explorer` `xp`, and tells its player `why` and the level it
    /// reached with it, if one.
    async fn earn(&mut self, explorer: Serial, earning: GameCommand, xp: u32, why: &str) {
        let level = |state: &Self| {
            let progress = state.world.explorer_progress(explorer).ok()?;
            Some((progress.level, progress.soul_power_max))
        };
        let before = level(self);
        if self.apply_command(earning).is_err() {
            return;
        }
        self.tell_mobile(explorer, &format!("{why} (+{xp} de experiência)"))
            .await;
        let after = level(self);
        if after != before
            && let Some((level, soul)) = after
        {
            let text = format!(
                "Você chegou ao nível {level}: pode ter {level} essências e até {soul} de poder da alma."
            );
            self.tell_mobile(explorer, &text).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_return_is_a_feat_the_first_time_and_every_third_cycle_without_a_fall() {
        let feats = |cycles_entered, fell_in_cycle| {
            Feat::of_return(ExplorerProgress {
                cycles_entered,
                fell_in_cycle,
                ..ExplorerProgress::NEW
            })
        };
        assert_eq!(feats(1, 0), [Feat::FirstReturn]);
        assert_eq!(feats(1, 1), [Feat::FirstReturn], "it fell and got up");
        assert_eq!(feats(2, 0), []);
        assert_eq!(feats(3, 0), [Feat::Unfallen(3)]);
        assert_eq!(feats(3, 3), [], "it fell in this one");
        assert_eq!(feats(6, 0), [Feat::Unfallen(6)], "and again");
        assert_eq!(feats(7, 4), [Feat::Unfallen(3)]);
    }

    #[test]
    fn a_kill_is_a_feat_at_every_power_of_ten() {
        let feats: Vec<u32> = (0..=1_000)
            .filter(|&kills| Feat::of_kill(kills).is_some())
            .collect();
        assert_eq!(feats, [10, 100, 1_000]);
        assert_eq!(Feat::of_kill(u32::MAX), None);
        assert_eq!(Feat::Slayer(10).xp(), 1);
        assert_eq!(Feat::Slayer(1_000).xp(), 3);
    }

    #[test]
    fn a_rarer_essence_teaches_more() {
        assert_eq!(first_kill_xp(uo_ecsr::GRADE_LOWEST), 1);
        assert_eq!(first_kill_xp(9), 1);
        assert_eq!(first_kill_xp(8), 2);
        assert_eq!(first_kill_xp(uo_ecsr::GRADE_HIGHEST), 9);
    }
}
