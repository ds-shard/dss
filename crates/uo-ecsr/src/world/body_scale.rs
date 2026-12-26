//! Body scale and narrow-passage rules (RFC-0041 §1, RFC-0040).
//!
//! A mobile without an own [`BodyScale`] component defaults to [`BODY_SCALE_DEFAULT`] (`100`).
//! [`NarrowPassage`] regions live on non-wire entities (`SpawnSocial`) carrying `(InFacet, _)` so
//! they persist in [`WorldSnapshot`] and never appear in `items_in_range`.

use std::collections::BTreeSet;

use flecs_ecs::prelude::*;
use uo_types::{BODY_SCALE_DEFAULT, Facet, Point3D, Serial};

use crate::components::NarrowPassage;
use crate::snapshot::{RelationKind, SnapshotComponent};
use crate::world::{BodyScale, EcsrError, EcsrWorld};

impl EcsrWorld {
    /// Returns `mobile`'s effective [`BodyScale`], defaulting to `100` when unset.
    #[must_use]
    pub fn body_scale(&self, mobile: Serial) -> BodyScale {
        let Some(&id) = self.by_serial.get(&mobile) else {
            return BodyScale::default();
        };
        self.world
            .entity_from_id(id)
            .try_get::<&BodyScale>(|s| *s)
            .unwrap_or_default()
    }

    /// Sets `mobile`'s [`BodyScale`], clamped to `50..=250`, and emits a fact when it changes.
    ///
    /// # Errors
    ///
    /// Returns [`EcsrError::UnknownSerial`] or [`EcsrError::NotAMobile`] when `mobile` is not a
    /// mobile in this world.
    pub fn set_body_scale(
        &mut self,
        mobile: Serial,
        scale_pct: u16,
    ) -> Result<BodyScale, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let scale = BodyScale::new(scale_pct);
        self.set_component(mobile, id, SnapshotComponent::BodyScale(scale));
        Ok(scale)
    }

    /// All [`NarrowPassage`] regions currently registered, sorted by serial.
    #[must_use]
    pub fn narrow_passages(&self) -> Vec<(Serial, Facet, NarrowPassage)> {
        let mut out = Vec::new();
        self.queries
            .narrow_passages
            .each_entity(|entity, (serial, passage)| {
                let facet = self.facet_of_entity(entity.id()).unwrap_or(Facet::Felucca);
                out.push((serial.0, facet, *passage));
            });
        out.sort_by_key(|(serial, _, _)| *serial);
        out
    }

    /// Whether `(facet, pos)` falls inside any [`NarrowPassage`] region.
    #[must_use]
    pub fn is_narrow_passage(&self, facet: Facet, pos: Point3D) -> bool {
        let mut found = false;
        self.queries
            .narrow_passages
            .each_entity(|entity, (_serial, passage)| {
                if !found
                    && self.facet_of_entity(entity.id()) == Some(facet)
                    && passage.contains(pos.x, pos.y)
                {
                    found = true;
                }
            });
        found
    }

    /// Registers a [`NarrowPassage`] region on `facet` as a non-wire entity.
    ///
    /// # Errors
    ///
    /// Returns an error if the facet bounds reject the region or the social serial space is full.
    pub fn mark_narrow_passage(
        &mut self,
        facet: Facet,
        passage: NarrowPassage,
    ) -> Result<Serial, EcsrError> {
        let facet_entity =
            self.facet_entity(facet, Point3D::new(passage.0.max_x, passage.0.max_y, 0))?;
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(serial, id, SnapshotComponent::NarrowPassage(passage));
        self.relate(serial, id, RelationKind::InFacet, facet_entity);
        Ok(serial)
    }

    /// Makes `passages` all the [`NarrowPassage`] regions of `facet`. Those it has already stay
    /// as they are, the others go.
    ///
    /// # Errors
    ///
    /// Returns an error if one lies off the facet, before anything changes, or if the social
    /// serial space is full.
    pub fn set_narrow_passages(
        &mut self,
        facet: Facet,
        passages: &[NarrowPassage],
    ) -> Result<(), EcsrError> {
        let mut wanted: BTreeSet<NarrowPassage> = passages.iter().copied().collect();
        for passage in &wanted {
            self.facet_entity(facet, Point3D::new(passage.0.max_x, passage.0.max_y, 0))?;
        }
        for (serial, on, passage) in self.narrow_passages() {
            if on == facet && !wanted.remove(&passage) {
                self.remove_narrow_passage(serial)?;
            }
        }
        for passage in wanted {
            self.mark_narrow_passage(facet, passage)?;
        }
        Ok(())
    }

    /// Removes a previously registered [`NarrowPassage`] region.
    ///
    /// # Errors
    ///
    /// Returns [`EcsrError::UnknownSerial`] if `serial` does not exist.
    pub fn remove_narrow_passage(&mut self, serial: Serial) -> Result<(), EcsrError> {
        self.despawn(serial)
    }
}

/// Ensures [`BodyScale::default`] matches [`BODY_SCALE_DEFAULT`].
#[allow(dead_code)]
const _: () = assert!(BodyScale::DEFAULT.0 == BODY_SCALE_DEFAULT);

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::{
        BODY_SCALE_DEFAULT, BODY_SCALE_GIANT_THRESHOLD, BODY_SCALE_MAX, BODY_SCALE_MIN,
        BODY_SCALE_TINY_THRESHOLD, Direction, Facet, Point3D, SizeCategory,
    };

    use super::*;

    #[test]
    fn body_scale_clamps_and_reports_thresholds() {
        assert_eq!(BodyScale::default().pct(), BODY_SCALE_DEFAULT);
        assert_eq!(BodyScale::new(0).pct(), BODY_SCALE_MIN);
        assert_eq!(BodyScale::new(49).pct(), BODY_SCALE_MIN);
        assert_eq!(BodyScale::new(251).pct(), BODY_SCALE_MAX);
        assert_eq!(BodyScale::new(999).pct(), BODY_SCALE_MAX);

        let tiny = BodyScale::new(BODY_SCALE_TINY_THRESHOLD - 1);
        assert_eq!(tiny.category(), SizeCategory::Tiny);
        assert!(!tiny.is_giant());
        assert_eq!(tiny.melee_reach(), 1);
        assert_eq!(tiny.noise_multiplier_bps(), 7_400);

        let normal = BodyScale::new(BODY_SCALE_DEFAULT);
        assert_eq!(normal.category(), SizeCategory::Medium);
        assert!(!normal.is_giant());
        assert_eq!(normal.melee_reach(), 1);
        assert_eq!(normal.noise_multiplier_bps(), 10_000);

        let edge = BodyScale::new(BODY_SCALE_GIANT_THRESHOLD);
        assert!(!edge.is_giant());
        assert_eq!(edge.melee_reach(), 1);

        let giant = BodyScale::new(BODY_SCALE_GIANT_THRESHOLD + 1);
        assert!(giant.is_giant());
        assert_eq!(giant.category(), SizeCategory::Giant);
        assert_eq!(giant.melee_reach(), 2);
        assert_eq!(giant.noise_multiplier_bps(), 13_600);
    }

    #[test]
    fn narrow_passage_blocks_only_giants() {
        let mut world = EcsrWorld::new();
        let start = Point3D::new(100, 100, 0);
        world
            .mark_narrow_passage(Facet::Felucca, NarrowPassage::rect(101, 100, 102, 100))
            .expect("mark narrow passage");
        assert!(world.is_narrow_passage(Facet::Felucca, Point3D::new(101, 100, 0)));
        assert!(world.is_narrow_passage(Facet::Felucca, Point3D::new(102, 100, 0)));
        assert!(!world.is_narrow_passage(Facet::Felucca, Point3D::new(103, 100, 0)));
        assert!(!world.is_narrow_passage(Facet::Trammel, Point3D::new(101, 100, 0)));

        // Non-wire entity: never pollutes `items_in_range`.
        assert!(world.items_in_range(Facet::Felucca, start, 5).is_empty());

        let m = world
            .spawn_mobile("Test", Some("Human"), Facet::Felucca, start, None)
            .expect("spawn");
        // Face east first.
        world.move_mobile(m, Direction::East, false).expect("turn");

        // Giant (>135) is blocked from stepping into the narrow passage.
        world.set_body_scale(m, 140).expect("set giant");
        assert!(matches!(
            world.move_mobile(m, Direction::East, false),
            Err(EcsrError::NarrowPassageBlocked(s)) if s == m
        ));
        assert_eq!(world.mobile_snapshot(m).expect("snap").pos, start);

        // Exactly 135 passes.
        world.set_body_scale(m, 135).expect("set 135");
        let after = world
            .move_mobile(m, Direction::East, false)
            .expect("135 passes");
        assert_eq!(after.pos, Point3D::new(101, 100, 0));

        // Whoever grows inside one can still walk on, and out.
        world.set_body_scale(m, 200).expect("grown inside");
        let out = world.move_mobile(m, Direction::East, false);
        assert_eq!(out.expect("walks on").pos, Point3D::new(102, 100, 0));
        world
            .set_mobile_position(m, Facet::Felucca, Point3D::new(101, 100, 0))
            .expect("back");

        // Tiny (<75) passes deeper into the narrow passage.
        world.set_body_scale(m, 70).expect("set tiny");
        let after_tiny = world
            .move_mobile(m, Direction::East, false)
            .expect("tiny passes");
        assert_eq!(after_tiny.pos, Point3D::new(102, 100, 0));
    }

    #[test]
    fn the_narrow_passages_of_a_facet_are_set_at_once() {
        let mut world = EcsrWorld::new();
        let (old, kept, new) = (
            NarrowPassage::tile(10, 10),
            NarrowPassage::rect(20, 20, 21, 30),
            NarrowPassage::rect(40, 40, 60, 40),
        );
        let elsewhere = world.mark_narrow_passage(Facet::Felucca, old);
        let elsewhere = elsewhere.expect("on another facet");
        world
            .set_narrow_passages(Facet::Trammel, &[old, kept])
            .expect("the first floor's");
        let of = |world: &EcsrWorld, passage| {
            let all = world.narrow_passages().into_iter();
            let mut on = all.filter(|&(_, facet, at)| (facet, at) == (Facet::Trammel, passage));
            on.next().map(|(serial, ..)| serial)
        };
        let before = of(&world, kept);
        assert!(before.is_some() && of(&world, old).is_some());

        world
            .set_narrow_passages(Facet::Trammel, &[new, kept, kept])
            .expect("the next floor's");
        assert_eq!(of(&world, kept), before, "one there already stays");
        assert!(of(&world, new).is_some());
        assert_eq!(of(&world, old), None);
        assert_eq!(world.narrow_passages().len(), 3);
        assert!(world.contains(elsewhere), "the other facet keeps its own");

        let off = NarrowPassage::tile(u16::MAX, 0);
        assert!(
            world
                .set_narrow_passages(Facet::Trammel, &[off, old])
                .is_err()
        );
        assert_eq!(of(&world, kept), before, "nothing changed");
        assert_eq!(of(&world, old), None);
    }

    #[test]
    fn set_body_scale_emits_fact_and_round_trips_snapshot() {
        let mut world = EcsrWorld::new();
        world.set_fact_recording(true);
        let m = world
            .spawn_mobile(
                "Og",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(50, 50, 0),
                None,
            )
            .expect("spawn");
        let passage = world
            .mark_narrow_passage(Facet::Felucca, NarrowPassage::tile(51, 50))
            .expect("passage");
        let clamped = world.set_body_scale(m, 300).expect("set clamped");
        assert_eq!(clamped.pct(), BODY_SCALE_MAX);
        assert_eq!(world.body_scale(m).pct(), BODY_SCALE_MAX);
        let facts = world.drain_facts();
        assert!(!facts.is_empty());

        let snap = world.snapshot();
        let restored = EcsrWorld::from_snapshot(&snap).expect("restore");
        assert_eq!(restored.body_scale(m).pct(), BODY_SCALE_MAX);
        assert!(restored.is_narrow_passage(Facet::Felucca, Point3D::new(51, 50, 0)));
        assert_eq!(restored.narrow_passages().len(), 1);
        assert_eq!(restored.narrow_passages()[0].0, passage);
    }
}
