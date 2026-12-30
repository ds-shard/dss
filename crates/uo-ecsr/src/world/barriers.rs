//! What stands in the way (RFC-0040 §1): fallen rock, a barricade. Each piece is an item on a tile
//! of its own, made of something, so whatever breaks matter clears the way
//! ([`EcsrWorld::apply_stimulus`]).

use std::collections::BTreeSet;

use super::*;
use crate::spatial_query::SpatialQuery;

impl EcsrWorld {
    /// Lays pieces of the item type `item_type` on `tiles`, each with the graphic it shows, and
    /// nobody passes over them or sees past them. Returns their serials.
    ///
    /// # Errors
    /// No tile, a tile off the facet, named twice or barred already, an unknown item type, or one
    /// that is made of nothing and so could never be cleared: all before anything changes.
    pub fn raise_barrier(
        &mut self,
        item_type: &str,
        facet: Facet,
        tiles: &[(Point3D, u16)],
    ) -> Result<Vec<Serial>, EcsrError> {
        let &prefab = self
            .prefabs
            .get(item_type)
            .ok_or_else(|| EcsrError::UnknownPrefab(item_type.to_string()))?;
        let solid = self.world.entity_from_id(prefab).has(MaterialProps::id());
        if !solid || tiles.is_empty() {
            return Err(EcsrError::InvalidFact(format!(
                "no barrier of {} pieces of {item_type}",
                tiles.len()
            )));
        }
        let mut barred = self.barriers(facet);
        for &(at, _) in tiles {
            self.facet_entity(facet, at)?;
            if !barred.insert((at.x, at.y)) {
                let why = format!("{at:?} has a barrier already");
                return Err(EcsrError::InvalidFact(why));
            }
        }
        let mut raised = Vec::with_capacity(tiles.len());
        for &(at, graphic) in tiles {
            let piece = self.spawn_ground_item(item_type, facet, at, 1, None)?;
            let id = self.lookup_id(piece)?;
            self.set_component(piece, id, SnapshotComponent::Body(Body(graphic)));
            self.set_component(piece, id, SnapshotComponent::Barrier(Barrier));
            raised.push(piece);
        }
        Ok(raised)
    }

    /// Takes away `item`, which lies in the open.
    ///
    /// # Errors
    /// `item` is no item, or somebody has it, or it lies in something: nothing changes.
    pub fn clear_away(&mut self, item: Serial) -> Result<(), EcsrError> {
        self.ground_item(item)?;
        self.despawn(item)
    }

    /// Whether `item` is a piece of a barrier.
    #[must_use]
    pub fn is_barrier(&self, item: Serial) -> bool {
        let id = self.by_serial.get(&item);
        id.is_some_and(|&id| self.world.entity_from_id(id).owns(Barrier::id()))
    }

    /// Where the piece of a barrier lies that keeps a body from standing at `at`, if one does.
    #[must_use]
    pub fn barrier_at(&self, facet: Facet, at: Point3D) -> Option<Point3D> {
        let piece = self.grid.bar_at(facet, at)?;
        self.entity_tile(piece).ok().map(|(_, at)| at)
    }

    /// The tiles of `facet` with a barrier on them.
    #[must_use]
    pub fn barriers(&self, facet: Facet) -> BTreeSet<(u16, u16)> {
        self.grid.bars(facet)
    }

    /// Whether a barrier or building wall that does not let all sight through stands between
    /// `from` and `to`, neither of them included.
    #[must_use]
    pub fn barred_between(&self, facet: Facet, from: Point3D, to: Point3D) -> bool {
        self.barred_between_among(self, facet, from, to)
    }

    /// [`Self::barred_between`], with the buildings of rooms that `rooms` tells of in place of
    /// those standing in this world.
    #[must_use]
    pub fn barred_between_among(
        &self,
        rooms: &impl SpatialQuery,
        facet: Facet,
        from: Point3D,
        to: Point3D,
    ) -> bool {
        if rooms.sight_between(facet, from, to) < 1_000 {
            return true;
        }
        self.barrier_between(facet, from, to)
    }

    /// Whether a barrier, such as fallen rock or a shut door, stands between `from` and `to`,
    /// neither of them included.
    #[must_use]
    pub fn barrier_between(&self, facet: Facet, from: Point3D, to: Point3D) -> bool {
        let ends = [(from.x, from.y), (to.x, to.y)];
        self.grid.with_bars(facet, |bars| {
            let line = || from.line_to(to).into_iter();
            !bars.is_empty()
                && line()
                    .filter(|tile| !ends.contains(tile))
                    .any(|(x, y)| bars.between(Point3D::new(x, y, from.z), to.z).is_some())
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::StimulusKind;

    const AT: Point3D = Point3D::new(101, 100, 0);
    const GRAPHIC: u16 = 0x1352;

    fn walker(world: &mut EcsrWorld) -> Serial {
        let from = Point3D::new(100, 100, 0);
        let walker = world.spawn_mobile("Ann", Some("Human"), Facet::Felucca, from, None);
        walker.expect("a mobile")
    }

    #[test]
    fn a_barrier_stops_bodies_and_sight_until_it_breaks() {
        let mut world = EcsrWorld::new();
        let ann = walker(&mut world);
        let raised = world.raise_barrier("stone_pillar", Facet::Felucca, &[(AT, GRAPHIC)]);
        let [rock] = raised.expect("raised")[..] else {
            panic!("one piece");
        };
        assert_eq!(world.ground_item(rock).expect("a rock").graphic, GRAPHIC);
        let past = Point3D::new(103, 100, 0);
        let sees = |world: &EcsrWorld, to| {
            !world.barred_between(Facet::Felucca, Point3D::new(100, 100, 0), to)
        };
        assert_eq!(world.barriers(Facet::Felucca), BTreeSet::from([(101, 100)]));
        assert!(world.barriers(Facet::Trammel).is_empty());
        assert!(sees(&world, AT), "the rock itself is seen");
        assert!(!sees(&world, past));
        assert!(!world.barred_between(Facet::Trammel, Point3D::new(100, 100, 0), past));

        let step = |world: &EcsrWorld| world.step_target(ann, Direction::East);
        assert!(matches!(step(&world), Err(EcsrError::Barred(who)) if who == ann));
        assert!(world.step_target(ann, Direction::Down).is_ok(), "around it");
        let leap = world.validate_leap(ann, past);
        assert!(matches!(leap, Err(EcsrError::Barred(_))), "{leap:?}");
        let lifted = world.lift_item(ann, rock);
        assert!(matches!(lifted, Err(EcsrError::NotLiftable(_))));
        let thrown = world.throw_target(ann, rock, past, 1);
        assert!(matches!(thrown, Err(EcsrError::NotLiftable(_))));

        let restored = EcsrWorld::from_snapshot(&world.snapshot()).expect("restored");
        assert!(restored.is_barrier(rock) && step(&restored).is_err());

        for _ in 0..100 {
            if !world.contains(rock) {
                break;
            }
            let blow = StimulusKind::Kinetic;
            let struck = world.apply_stimulus(Facet::Felucca, AT, 0, Some(rock), blow, 1_000, 1);
            struck.expect("struck");
        }
        assert!(!world.contains(rock), "it breaks in the end");
        assert_eq!(step(&world).expect("the way is clear"), AT);
        assert!(sees(&world, past));
        assert!(world.barriers(Facet::Felucca).is_empty());
    }

    #[test]
    fn a_barrier_is_raised_whole_or_not_at_all() {
        let mut world = EcsrWorld::new();
        let before = world.snapshot();
        let off = Point3D::new(u16::MAX, 0, 0);
        for (item_type, tiles) in [
            ("stone_pillar", vec![]),
            ("stone_pillar", vec![(AT, GRAPHIC), (off, GRAPHIC)]),
            ("stone_pillar", vec![(AT, GRAPHIC), (AT, GRAPHIC)]),
            ("NoSuchThing", vec![(AT, GRAPHIC)]),
            ("Human", vec![(AT, GRAPHIC)]),
        ] {
            let raised = world.raise_barrier(item_type, Facet::Felucca, &tiles);
            assert!(raised.is_err(), "{item_type} {tiles:?}");
        }
        assert_eq!(world.snapshot(), before);
        let pillar = |world: &mut EcsrWorld| {
            world.raise_barrier("stone_pillar", Facet::Felucca, &[(AT, GRAPHIC)])
        };
        assert!(pillar(&mut world).is_ok());
        assert!(pillar(&mut world).is_err(), "one stands there");
    }

    /// Nobody is pushed or thrown onto a piece either.
    #[test]
    fn nobody_is_put_on_a_barrier_by_force() {
        let mut world = EcsrWorld::new();
        let ann = walker(&mut world);
        world.set_body_scale(ann, 250).expect("a giant");
        let strong = Stats {
            str_val: 500,
            ..Stats::default()
        };
        world.set_stats(ann, strong).expect("strong");
        let between = Point3D::new(100, 101, 0);
        let bob = world.spawn_mobile("Bob", Some("Human"), Facet::Felucca, between, None);
        let bob = bob.expect("a mobile");
        world.set_body_scale(bob, 50).expect("a small one");
        let behind = Point3D::new(100, 102, 0);
        let shoved = |world: &EcsrWorld| world.validate_shove(ann, bob, Direction::South);
        assert!(shoved(&world).is_ok(), "{:?}", shoved(&world));
        let raised = world.raise_barrier("stone_pillar", Facet::Felucca, &[(behind, GRAPHIC)]);
        raised.expect("raised");
        assert!(matches!(shoved(&world), Err(EcsrError::Barred(who)) if who == bob));
        let thrown = world.throw_target(ann, bob, behind, 1);
        assert!(matches!(thrown, Err(EcsrError::Barred(who)) if who == bob));
        let aside = Point3D::new(102, 101, 0);
        assert!(world.throw_target(ann, bob, aside, 1).is_ok());
    }
}
