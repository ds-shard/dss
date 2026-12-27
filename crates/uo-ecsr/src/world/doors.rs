//! Doors (RFC-0040 §1). A leaf that is shut is a barrier in its doorway ([`super::barriers`]), so
//! nobody passes it or sees past it, and whatever breaks matter breaks it. One that is open leans
//! aside and is in nobody's way.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::spatial::BODY_HEIGHT;

impl EcsrWorld {
    /// Makes `doors` the doors of `facet`, and no others, each of the item type `item_type`. A
    /// leaf that hangs already stays as it is; the others that hang there are taken down, and the
    /// new ones are shut.
    ///
    /// # Errors
    /// Two leaves for a tile, one off the facet or where something else bars the way, an unknown
    /// item type, or one that is made of nothing and so could never break: all before anything
    /// changes.
    pub fn hang_doors(
        &mut self,
        item_type: &str,
        facet: Facet,
        doors: &[Door],
    ) -> Result<(), EcsrError> {
        let &prefab = self
            .prefabs
            .get(item_type)
            .ok_or_else(|| EcsrError::UnknownPrefab(item_type.to_string()))?;
        let view = self.world.entity_from_id(prefab);
        if !view.has(MaterialProps::id()) || !self.is_spawnable_item(item_type) {
            let why = format!("no door is made of {item_type}");
            return Err(EcsrError::InvalidFact(why));
        }
        let place = |door: &Door| (door.at.x, door.at.y, door.at.z);
        let hang: BTreeMap<_, _> = self
            .doors(facet)
            .into_iter()
            .map(|(leaf, door)| (place(&door), (leaf, door)))
            .collect();
        let mut tiles = BTreeSet::new();
        for door in doors {
            self.facet_entity(facet, door.at)?;
            self.facet_entity(facet, door.stands(true).0)?;
            let bar = self.grid.bar_at(facet, door.at);
            if !tiles.insert(place(door)) || bar.is_some_and(|bar| self.door(bar).is_none()) {
                let why = format!("{door:?} has no room");
                return Err(EcsrError::InvalidFact(why));
            }
        }
        let same: BTreeSet<Serial> = doors
            .iter()
            .filter_map(|door| hang.get(&place(door)).filter(|it| it.1 == *door))
            .map(|&(leaf, _)| leaf)
            .collect();
        for &(leaf, _) in hang.values().filter(|(leaf, _)| !same.contains(leaf)) {
            self.despawn(leaf)?;
        }
        for &door in doors {
            let there = hang.get(&place(&door));
            if there.is_some_and(|(leaf, _)| same.contains(leaf)) {
                continue;
            }
            let leaf = self.spawn_ground_item(item_type, facet, door.at, 1, None)?;
            let id = self.lookup_id(leaf)?;
            self.set_component(leaf, id, SnapshotComponent::Body(Body(door.graphic)));
            self.set_component(leaf, id, SnapshotComponent::Door(door));
            self.set_component(leaf, id, SnapshotComponent::Barrier(Barrier));
        }
        Ok(())
    }

    /// The leaves of the doors of `facet`, by serial.
    #[must_use]
    pub fn doors(&self, facet: Facet) -> Vec<(Serial, Door)> {
        let mut doors = Vec::new();
        self.queries.doors.each_entity(|leaf, (serial, &door)| {
            if self.facet_of_entity(leaf.id()) == Some(facet) {
                doors.push((serial.0, door));
            }
        });
        doors.sort_unstable_by_key(|&(leaf, _)| leaf);
        doors
    }

    /// The door `item` is the leaf of, if it is one.
    #[must_use]
    pub fn door(&self, item: Serial) -> Option<Door> {
        let &id = self.by_serial.get(&item)?;
        self.world.entity_from_id(id).try_get::<&Door>(|door| *door)
    }

    /// The leaf that keeps a body from standing at `at`, if one does.
    #[must_use]
    pub fn shut_door_at(&self, facet: Facet, at: Point3D) -> Option<Serial> {
        let bar = self.grid.bar_at(facet, at)?;
        self.door(bar).map(|_| bar)
    }

    /// Opens or shuts the door `leaf` is of.
    ///
    /// # Errors
    /// `leaf` is no door, is open or shut already, or somebody or something stands where it would
    /// shut: nothing changes then.
    pub fn set_door(&mut self, leaf: Serial, open: bool) -> Result<(), EcsrError> {
        let id = self.require_item(leaf)?;
        let refused = |why: &str| Err(EcsrError::InvalidFact(format!("{leaf}: {why}")));
        let Some(door) = self.door(leaf) else {
            return refused("no door");
        };
        if self.is_barrier(leaf) != open {
            return refused("it stands like that already");
        }
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);
        if !open {
            // Whoever stands on the storey above is in nobody's way.
            let stands = |&who: &Serial| {
                let me = self.mobile_snapshot(who).map(|me| me.pos.z);
                me.is_ok_and(|z| z.abs_diff(door.at.z) < BODY_HEIGHT)
            };
            let there = self.mobiles_in_range(facet, door.at, 0);
            if let Some(who) = there.into_iter().find(stands) {
                return Err(EcsrError::Barred(who));
            }
            if self.grid.bar_at(facet, door.at).is_some() {
                return refused("something lies there");
            }
        }
        let (at, graphic) = door.stands(open);
        if open {
            self.remove_component(leaf, id, ComponentKind::Barrier);
        }
        self.set_component(leaf, id, SnapshotComponent::Position(Position(at)));
        self.set_component(leaf, id, SnapshotComponent::Body(Body(graphic)));
        if !open {
            self.set_component(leaf, id, SnapshotComponent::Barrier(Barrier));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::StimulusKind;

    const LAND: Facet = Facet::Felucca;
    const AT: Point3D = Point3D::new(101, 100, 0);
    const DOOR: Door = Door {
        at: AT,
        graphic: 0x06B9,
        aside: (0, -1),
    };

    fn hung() -> (EcsrWorld, Serial, Serial) {
        let mut world = EcsrWorld::new();
        let from = Point3D::new(100, 100, 0);
        let ann = world.spawn_mobile("Ann", Some("Human"), LAND, from, None);
        let hung = world.hang_doors("stone_pillar", LAND, &[DOOR]);
        hung.expect("a door");
        let [(leaf, door)] = world.doors(LAND)[..] else {
            panic!("one leaf");
        };
        assert_eq!(door, DOOR);
        (world, ann.expect("a mobile"), leaf)
    }

    #[test]
    fn one_passes_a_door_while_it_is_open() {
        let (mut world, ann, leaf) = hung();
        let step = |world: &EcsrWorld| world.step_target(ann, Direction::East);
        let past = |world: &EcsrWorld| {
            !world.barred_between(LAND, Point3D::new(100, 100, 0), Point3D::new(103, 100, 0))
        };
        assert!(matches!(step(&world), Err(EcsrError::Barred(who)) if who == ann));
        assert!(!past(&world));
        assert_eq!(world.shut_door_at(LAND, AT), Some(leaf));
        assert!(world.set_door(leaf, false).is_err(), "it is shut");

        world.set_door(leaf, true).expect("opened");
        assert_eq!(step(&world).expect("open"), AT);
        assert!(past(&world));
        assert_eq!(world.shut_door_at(LAND, AT), None);
        let shown = world.ground_item(leaf).expect("on the ground");
        assert_eq!(
            (shown.pos, shown.graphic),
            (Point3D::new(101, 99, 0), 0x06BA)
        );
        assert!(matches!(
            world.lift_item(ann, leaf),
            Err(EcsrError::NotLiftable(_))
        ));
        let restored = EcsrWorld::from_snapshot(&world.snapshot()).expect("restored");
        assert_eq!(restored.grid(), world.grid());
        assert!(step(&restored).is_ok() && restored.door(leaf) == Some(DOOR));

        world.set_mobile_position(ann, LAND, AT).expect("in it");
        let shut = world.set_door(leaf, false);
        assert!(matches!(shut, Err(EcsrError::Barred(who)) if who == ann));
        let out = Point3D::new(100, 100, 0);
        world.set_mobile_position(ann, LAND, out).expect("out");
        world.set_door(leaf, false).expect("shut");
        assert!(step(&world).is_err() && !past(&world));
        let shown = world.ground_item(leaf).expect("on the ground");
        assert_eq!((shown.pos, shown.graphic), (AT, 0x06B9));
    }

    /// Hung again, a door keeps how it stands; one that is not named comes down.
    #[test]
    fn the_doors_of_a_facet_are_those_it_was_given_last() {
        let (mut world, _, leaf) = hung();
        world.set_door(leaf, true).expect("opened");
        let other = Door {
            at: Point3D::new(110, 100, 0),
            ..DOOR
        };
        let hang =
            |world: &mut EcsrWorld, doors: &[Door]| world.hang_doors("stone_pillar", LAND, doors);
        hang(&mut world, &[DOOR, other]).expect("two");
        assert!(
            world.contains(leaf) && !world.is_barrier(leaf),
            "still open"
        );
        assert_eq!(world.doors(LAND).len(), 2);
        assert!(world.doors(Facet::Trammel).is_empty());
        let before = world.snapshot();
        let off = Door {
            at: Point3D::new(u16::MAX, 0, 0),
            ..DOOR
        };
        for doors in [vec![other, other], vec![off]] {
            assert!(hang(&mut world, &doors).is_err(), "{doors:?}");
        }
        for item_type in ["NoSuchThing", "Human"] {
            assert!(world.hang_doors(item_type, LAND, &[DOOR]).is_err());
        }
        assert_eq!(world.snapshot(), before);
        hang(&mut world, &[other]).expect("one");
        assert!(!world.contains(leaf));
        assert_eq!(world.barriers(LAND), BTreeSet::from([(110, 100)]));
    }

    /// A door bars its own storey and no other, and shuts under whoever stands on the one above.
    #[test]
    fn a_door_is_in_nobodys_way_on_another_storey() {
        let (mut world, ann, leaf) = hung();
        let above = Door {
            at: Point3D::new(101, 100, 20),
            ..DOOR
        };
        world
            .hang_doors("stone_pillar", LAND, &[DOOR, above])
            .expect("two on a tile");
        let upstairs = world.shut_door_at(LAND, above.at).expect("a door above");
        assert_ne!(upstairs, leaf);
        assert_eq!(
            world.shut_door_at(LAND, Point3D::new(101, 100, 2)),
            Some(leaf)
        );

        let step = |world: &EcsrWorld| world.step_target(ann, Direction::East);
        let sees = |world: &EcsrWorld, from: i8, to: i8| {
            let (from, to) = (Point3D::new(100, 100, from), Point3D::new(103, 100, to));
            !world.barred_between(LAND, from, to)
        };
        world.set_door(leaf, true).expect("opened");
        assert!(step(&world).is_ok() && sees(&world, 0, 0));
        assert!(!sees(&world, 20, 20) && !sees(&world, 0, 20));
        let up = Point3D::new(100, 100, 20);
        world.set_mobile_position(ann, LAND, up).expect("upstairs");
        assert!(step(&world).is_err(), "the one above is shut");
        world.set_door(upstairs, true).expect("opened");
        world
            .set_mobile_position(ann, LAND, above.at)
            .expect("in the doorway above");
        world.set_door(leaf, false).expect("shut under her");
        assert!(world.set_door(upstairs, false).is_err());
        assert!(sees(&world, 20, 20) && !sees(&world, 0, 0));
    }

    #[test]
    fn a_door_breaks() {
        let (mut world, ann, leaf) = hung();
        for _ in 0..100 {
            if world.contains(leaf) {
                let blow = StimulusKind::Kinetic;
                let struck = world.apply_stimulus(LAND, AT, 0, Some(leaf), blow, 1_000, 1);
                struck.expect("struck");
            }
        }
        assert!(world.doors(LAND).is_empty() && world.barriers(LAND).is_empty());
        assert!(world.step_target(ann, Direction::East).is_ok());
    }
}
