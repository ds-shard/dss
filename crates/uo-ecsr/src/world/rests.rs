//! Rests at an inn (RFC-0033 §6.2). An explorer's [`InnRest`] is world state, as the hours it
//! has rested are hours its player spent: a restart keeps them, and so does logging out, which
//! only pauses the rest. How long a rest takes, where one rests and what it gives back are the
//! shard's rules.

use super::*;
use crate::components::InnRest;

impl EcsrWorld {
    /// The rest `mobile` is taking, or `None` when it takes none.
    #[must_use]
    pub fn inn_rest(&self, mobile: Serial) -> Option<InnRest> {
        let view = self.world.entity_from_id(self.require_mobile(mobile).ok()?);
        if !view.owns(InnRest::id()) {
            return None;
        }
        view.try_get::<&InnRest>(|rest| *rest)
    }

    /// Every rest being taken, those paused too, by the serial of who takes it.
    #[must_use]
    pub fn resting(&self) -> Vec<(Serial, InnRest)> {
        let mut out = Vec::new();
        self.queries
            .resting
            .each(|(serial, rest)| out.push((serial.0, *rest)));
        out.sort_unstable_by_key(|&(serial, _)| serial);
        out
    }

    /// `explorer` begins to rest at tick `now`.
    ///
    /// # Errors
    /// An error if `explorer` cannot act, is no explorer, holds every knockout charge or is
    /// resting already.
    pub fn begin_rest(&mut self, explorer: Serial, now: u64) -> Result<(), EcsrError> {
        let id = self.require_standing(explorer)?;
        if !self.is_explorer(explorer) {
            return Err(DungeonRefusal::NotAnExplorer(explorer).into());
        }
        let progress = self.explorer_progress(explorer)?;
        if progress.knockout_charges >= progress.knockout_max {
            return Err(DungeonRefusal::ChargesFull(explorer).into());
        }
        if self.inn_rest(explorer).is_some() {
            return Err(DungeonRefusal::AlreadyResting(explorer).into());
        }
        let rest = InnRest {
            rested_ticks: 0,
            since_tick: Some(now),
        };
        self.set_component(explorer, id, SnapshotComponent::InnRest(rest));
        Ok(())
    }

    /// The rest of `explorer` is over, or broken off.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile or is not resting.
    pub fn end_rest(&mut self, explorer: Serial) -> Result<(), EcsrError> {
        let id = self.require_mobile(explorer)?;
        if self.inn_rest(explorer).is_none() {
            return Err(DungeonRefusal::NotResting(explorer).into());
        }
        self.remove_component(explorer, id, ComponentKind::InnRest);
        Ok(())
    }

    /// `mobile` logs out at tick `now`: a rest it was taking keeps what it has and waits.
    /// Returns whether there was one to pause.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn pause_rest(&mut self, mobile: Serial, now: u64) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let Some(rest) = self.inn_rest(mobile).filter(|r| r.since_tick.is_some()) else {
            return Ok(false);
        };
        let paused = InnRest {
            rested_ticks: rest.rested_by(now),
            since_tick: None,
        };
        self.set_component(mobile, id, SnapshotComponent::InnRest(paused));
        Ok(true)
    }

    /// `mobile` logs in at tick `now`: a rest that waited for it goes on. Returns whether one
    /// did.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn resume_rest(&mut self, mobile: Serial, now: u64) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let Some(rest) = self.inn_rest(mobile).filter(|r| r.since_tick.is_none()) else {
            return Ok(false);
        };
        let resumed = InnRest {
            since_tick: Some(now),
            ..rest
        };
        self.set_component(mobile, id, SnapshotComponent::InnRest(resumed));
        Ok(true)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn refusal(error: EcsrError) -> DungeonRefusal {
        match error {
            EcsrError::Dungeon(refusal) => refusal,
            other => panic!("{other} is no refusal of the Labyrinth's"),
        }
    }

    #[test]
    fn a_rest_counts_only_the_time_in_the_world() {
        let mut world = EcsrWorld::new();
        let ann = world
            .spawn_mobile(
                "Ann",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1495, 1629, 10),
                None,
            )
            .expect("spawn");
        assert_eq!(
            refusal(world.begin_rest(ann, 5).expect_err("no explorer")),
            DungeonRefusal::NotAnExplorer(ann)
        );
        world.enlist_explorer(ann).expect("enlist");
        assert_eq!(
            refusal(world.begin_rest(ann, 5).expect_err("nothing to rest off")),
            DungeonRefusal::ChargesFull(ann)
        );
        world.knock_out(ann, None, 10, 10).expect("fall");
        assert_eq!(
            refusal(world.begin_rest(ann, 10).expect_err("down")),
            DungeonRefusal::Downed(ann)
        );
        world.revive_downed(ann, ann, 10).expect("wake");
        assert_eq!(world.pause_rest(ann, 90), Ok(false), "no rest to pause");
        assert_eq!(world.resume_rest(ann, 90), Ok(false), "nor to go on with");
        assert_eq!(
            refusal(world.end_rest(ann).expect_err("not resting")),
            DungeonRefusal::NotResting(ann)
        );

        world.begin_rest(ann, 100).expect("rest");
        assert_eq!(
            refusal(world.begin_rest(ann, 150).expect_err("a second rest")),
            DungeonRefusal::AlreadyResting(ann)
        );
        let rested = |world: &EcsrWorld, now| world.inn_rest(ann).map(|rest| rest.rested_by(now));
        assert_eq!(rested(&world, 160), Some(60));
        assert_eq!(world.pause_rest(ann, 160), Ok(true));
        assert_eq!(world.pause_rest(ann, 500), Ok(false), "paused already");
        assert_eq!(rested(&world, 9_000), Some(60), "it waits");

        let mut world = EcsrWorld::from_snapshot(&world.snapshot()).expect("restore");
        assert_eq!(world.resume_rest(ann, 9_000), Ok(true));
        assert_eq!(
            world.resume_rest(ann, 9_500),
            Ok(false),
            "it goes on already"
        );
        assert_eq!(rested(&world, 9_040), Some(100));
        assert_eq!(world.resting().len(), 1);
        world.end_rest(ann).expect("over");
        assert_eq!((world.inn_rest(ann), world.resting().len()), (None, 0));
    }
}
