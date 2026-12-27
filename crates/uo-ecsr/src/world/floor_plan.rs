//! The plan of a floor, alive in the world (RFC-0040 §1): its chambers, its openings and
//! `(Space, ConnectedVia, Opening)`, and how a sound finds its way through them (RFC-0041 §2).

use std::collections::BTreeSet;

use uo_types::TileRect;

use super::*;
use crate::components::{ConnectedVia, FloorPlan, Opening};

/// What the plan has at a tile.
struct Place {
    id: Entity,
    /// What is left of a sound there, per mille.
    sound: u32,
    is_space: bool,
    flooded: bool,
    /// Its floor, as far as one walks from that tile past no heap.
    floor: Vec<TileRect>,
}

impl EcsrWorld {
    /// The plan of `facet`, in the order it was laid; empty where nobody laid one.
    #[must_use]
    pub fn floor_plan(&self, facet: Facet) -> FloorPlan {
        let name = |serial| self.entity_name(serial).unwrap_or_default();
        let mut spaces = Vec::new();
        self.queries.spaces.each_entity(|entity, (serial, space)| {
            if self.facet_of_entity(entity.id()) == Some(facet) {
                spaces.push((serial.0, *space));
            }
        });
        let mut openings = Vec::new();
        self.queries
            .openings
            .each_entity(|entity, (serial, opening)| {
                if self.facet_of_entity(entity.id()) == Some(facet) {
                    openings.push((serial.0, opening.clone()));
                }
            });
        spaces.sort_by_key(|&(serial, _)| serial);
        openings.sort_by_key(|&(serial, _)| serial);
        FloorPlan {
            spaces: spaces.into_iter().map(|(s, it)| (name(s), it)).collect(),
            openings: openings.into_iter().map(|(s, it)| (name(s), it)).collect(),
        }
    }

    /// Makes `plan` the plan of `facet`, in place of the one it had. An opening is connected to
    /// every chamber its corridor touches.
    ///
    /// # Errors
    /// Something of it lies off the facet, or lets more of a sound through than there is: both
    /// before anything changes. Or the social serial space is full.
    pub fn set_floor_plan(&mut self, facet: Facet, plan: &FloorPlan) -> Result<(), EcsrError> {
        let areas = plan.spaces.iter().map(|(_, space)| space.area);
        let corridors = plan.openings.iter().flat_map(|(_, it)| &it.corridor);
        for area in areas.chain(corridors.copied()) {
            self.facet_entity(facet, Point3D::new(area.max_x, area.max_y, 0))?;
        }
        let spaces = plan
            .spaces
            .iter()
            .map(|(name, it)| (name, it.sound_permille));
        let openings = plan.openings.iter();
        let openings = openings.map(|(name, it)| (name, it.sound_permille));
        if let Some((name, sound)) = spaces.chain(openings).find(|&(_, sound)| sound > 1_000) {
            let why = format!("{name} lets {sound} per mille of a sound through");
            return Err(EcsrError::InvalidFact(why));
        }

        let mut old = Vec::new();
        let mut stands_on = |entity: EntityView<'_>, serial: &SerialComponent| {
            if self.facet_of_entity(entity.id()) == Some(facet) {
                old.push(serial.0);
            }
        };
        let queries = &self.queries;
        queries
            .spaces
            .each_entity(|it, (serial, _)| stands_on(it, serial));
        queries
            .openings
            .each_entity(|it, (serial, _)| stands_on(it, serial));
        old.sort_unstable();
        for serial in old {
            self.despawn(serial)?;
        }

        let mut openings = Vec::with_capacity(plan.openings.len());
        for (name, opening) in &plan.openings {
            let laid = SnapshotComponent::Opening(opening.clone());
            let (_, id) = self.lay(facet, name, laid)?;
            openings.push((id, &opening.corridor));
        }
        for (name, space) in &plan.spaces {
            let (serial, id) = self.lay(facet, name, SnapshotComponent::Space(*space))?;
            for &(opening, corridor) in &openings {
                if corridor.iter().any(|&piece| space.area.touches(piece)) {
                    self.relate(serial, id, RelationKind::ConnectedVia, opening);
                }
            }
        }
        Ok(())
    }

    /// Lays one part of the plan of `facet`.
    fn lay(
        &mut self,
        facet: Facet,
        name: &str,
        part: SnapshotComponent,
    ) -> Result<(Serial, Entity), EcsrError> {
        let ground = self.facet_entity(facet, Point3D::new(0, 0, 0))?;
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.to_string())));
        self.set_component(serial, id, part);
        self.relate(serial, id, RelationKind::InFacet, ground);
        Ok((serial, id))
    }

    /// What is left at `to` of a sound made at `from` that has to go round, per mille: what the
    /// chamber they share leaves of it, or the openings between them. Where the `heaps` that lie
    /// on the facet ([`Self::barriers`]) shut an opening, `past_heap` per mille of that. Nothing,
    /// when there is rock between, or more than that. `None` when either lies on no part of the
    /// facet's plan.
    #[must_use]
    pub fn sound_round(
        &self,
        facet: Facet,
        (from, to): (Point3D, Point3D),
        heaps: &BTreeSet<(u16, u16)>,
        past_heap: u32,
    ) -> Option<u32> {
        let here = self.places(facet, from, heaps);
        let there = self.places(facet, to, heaps);
        let pairs = here.iter().flat_map(|a| there.iter().map(move |b| (a, b)));
        pairs
            .map(|(a, b)| self.sound_between(a, b, heaps, past_heap))
            .max()
    }

    /// Whether `at` lies in a flooded opening of the facet's plan. The miasma stays out of the
    /// chambers, and of the other openings where they cross it.
    #[must_use]
    pub fn is_flooded(&self, facet: Facet, at: Point3D) -> bool {
        let places = self.places(facet, at, &BTreeSet::new());
        !places.is_empty() && places.iter().all(|place| place.flooded)
    }

    /// The chamber `at` lies in, or else every opening it lies in.
    fn places(&self, facet: Facet, at: Point3D, heaps: &BTreeSet<(u16, u16)>) -> Vec<Place> {
        let mut places = Vec::new();
        self.queries.spaces.each_entity(|entity, (_, space)| {
            if space.area.contains(at.x, at.y) && self.facet_of_entity(entity.id()) == Some(facet) {
                places.push(Place {
                    id: entity.id(),
                    sound: space.sound_permille.into(),
                    is_space: true,
                    flooded: false,
                    floor: vec![space.area],
                });
            }
        });
        if !places.is_empty() {
            return places;
        }
        let here = |floor: &[TileRect]| floor.iter().any(|piece| piece.contains(at.x, at.y));
        self.queries.openings.each_entity(|entity, (_, opening)| {
            if here(&opening.corridor) && self.facet_of_entity(entity.id()) == Some(facet) {
                let part = parts(&opening.corridor, heaps)
                    .into_iter()
                    .find(|it| here(it));
                places.push(Place {
                    id: entity.id(),
                    sound: opening.sound_permille.into(),
                    is_space: false,
                    flooded: opening.flooded,
                    // On a heap itself one hears both sides.
                    floor: part.unwrap_or_else(|| opening.corridor.clone()),
                });
            }
        });
        places
    }

    /// What is left in one of two places of a sound made in the other, per mille.
    fn sound_between(
        &self,
        a: &Place,
        b: &Place,
        heaps: &BTreeSet<(u16, u16)>,
        past_heap: u32,
    ) -> u32 {
        let left = |sound: u32, clear: bool| {
            if clear {
                sound
            } else {
                sound * past_heap / 1_000
            }
        };
        if a.id == b.id {
            return left(a.sound, meet(&a.floor, &b.floor));
        }
        match (a.is_space, b.is_space) {
            (true, true) => {
                let mut best = 0;
                self.queries.openings.each_entity(|it, (_, opening)| {
                    if self.joined(a.id, it.id()) && self.joined(b.id, it.id()) {
                        let parts = parts(&opening.corridor, heaps);
                        let through = |part: &Vec<_>| meet(part, &a.floor) && meet(part, &b.floor);
                        let clear = parts.iter().any(through);
                        best = best.max(left(opening.sound_permille.into(), clear));
                    }
                });
                best
            }
            (true, false) if self.joined(a.id, b.id) => left(b.sound, meet(&a.floor, &b.floor)),
            (false, true) if self.joined(b.id, a.id) => left(a.sound, meet(&a.floor, &b.floor)),
            (false, false) => self
                .cross(a, b)
                .map_or(0, |clear| left(a.sound * b.sound / 1_000, clear)),
            _ => 0,
        }
    }

    /// Whether one steps from the chamber `space` into `opening`.
    fn joined(&self, space: Entity, opening: Entity) -> bool {
        let space = self.world.entity_from_id(space);
        space.has((ConnectedVia::id(), opening))
    }

    /// Whether one steps from the opening `a` into the opening `b`, or into a chamber both lead to,
    /// with no heap in the way. `None` when one does neither, heap or no heap.
    fn cross(&self, a: &Place, b: &Place) -> Option<bool> {
        let corridor = |place: &Place| {
            let opening = self.world.entity_from_id(place.id);
            let corridor = opening.try_get::<&Opening>(|it| it.corridor.clone());
            corridor.unwrap_or_default()
        };
        let mut crosses = meet(&corridor(a), &corridor(b));
        let mut clear = meet(&a.floor, &b.floor);
        self.queries.spaces.each_entity(|space, (_, chamber)| {
            if self.joined(space.id(), a.id) && self.joined(space.id(), b.id) {
                crosses = true;
                clear |= meet(&[chamber.area], &a.floor) && meet(&[chamber.area], &b.floor);
            }
        });
        crosses.then_some(clear)
    }
}

/// Whether one steps from one floor onto the other.
fn meet(a: &[TileRect], b: &[TileRect]) -> bool {
    a.iter().any(|a| b.iter().any(|b| a.touches(*b)))
}

/// What the `heaps` in `corridor` leave of its floor, in parts one cannot step between: all of it
/// in one while there is none.
fn parts(corridor: &[TileRect], heaps: &BTreeSet<(u16, u16)>) -> Vec<Vec<TileRect>> {
    let mut floor = corridor.to_vec();
    let inside = |&&(x, y): &&(u16, u16)| corridor.iter().any(|piece| piece.contains(x, y));
    let mut heaps = heaps.iter().filter(inside).peekable();
    if heaps.peek().is_none() {
        return vec![floor];
    }
    for &(x, y) in heaps {
        let heap = TileRect::new(x, y, x, y);
        floor = floor.iter().flat_map(|it| it.without(heap)).collect();
    }
    let mut parts = Vec::new();
    while let Some(first) = floor.pop() {
        let mut part = vec![first];
        let mut nth = 0;
        while let Some(&here) = part.get(nth) {
            let (beside, rest): (Vec<_>, _) = floor.iter().partition(|it| here.touches(**it));
            part.extend(beside);
            floor = rest;
            nth += 1;
        }
        parts.push(part);
    }
    parts
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::Space;

    const FLOOR: Facet = Facet::Trammel;

    fn space(name: &str, area: TileRect, sound_permille: u16) -> (String, Space) {
        let space = Space {
            area,
            sound_permille,
        };
        (name.to_string(), space)
    }

    fn opening(name: &str, corridor: &[TileRect], sound_permille: u16) -> (String, Opening) {
        let opening = Opening {
            corridor: corridor.to_vec(),
            sound_permille,
            flooded: name == "shaft",
        };
        (name.to_string(), opening)
    }

    /// Two halls in a row, a grate from the first to the second, and a tunnel from the second down
    /// to a crypt. A second tunnel crosses that one and leads nowhere.
    fn plan() -> FloorPlan {
        FloorPlan {
            spaces: vec![
                space("hall", TileRect::new(10, 10, 19, 19), 700),
                space("gallery", TileRect::new(24, 10, 33, 19), 400),
                space("crypt", TileRect::new(24, 40, 33, 49), 500),
            ],
            openings: vec![
                opening("grate", &[TileRect::new(20, 14, 23, 15)], 900),
                opening(
                    "shaft",
                    &[TileRect::new(28, 20, 29, 30), TileRect::new(28, 31, 29, 39)],
                    300,
                ),
                opening("burrow", &[TileRect::new(20, 25, 40, 26)], 500),
            ],
        }
    }

    fn at(x: u16, y: u16) -> Point3D {
        Point3D::new(x, y, 0)
    }

    #[test]
    fn a_sound_finds_its_way_through_the_openings_and_not_through_rock() {
        let mut world = EcsrWorld::new();
        world.set_floor_plan(FLOOR, &plan()).expect("a plan");
        let left = |from, to| {
            let left = world.sound_round(FLOOR, (from, to), &BTreeSet::new(), 0);
            let back = world.sound_round(FLOOR, (to, from), &BTreeSet::new(), 0);
            assert_eq!(left, back, "both ways");
            left
        };
        let (hall, gallery, crypt) = (at(12, 12), at(30, 12), at(30, 45));
        assert_eq!(left(hall, at(18, 18)), Some(700), "about the same chamber");
        assert_eq!(left(hall, gallery), Some(900), "a grate lets it through");
        assert_eq!(left(gallery, at(28, 25)), Some(300), "down the shaft");
        assert_eq!(left(gallery, crypt), Some(300), "to the end of it");
        assert_eq!(left(hall, crypt), Some(0), "two openings away");
        assert_eq!(left(at(28, 21), at(29, 38)), Some(300), "along the shaft");
        assert_eq!(left(at(21, 14), at(28, 21)), Some(270), "by the gallery");
        assert_eq!(left(at(28, 38), at(38, 25)), Some(150), "where two cross");
        assert_eq!(left(at(28, 25), at(38, 25)), Some(500), "at the crossing");
        assert_eq!(left(at(21, 14), at(38, 25)), Some(0), "rock between them");
        assert_eq!(left(hall, at(50, 50)), None, "off the plan");
        let elsewhere = world.sound_round(Facet::Malas, (hall, gallery), &BTreeSet::new(), 0);
        assert_eq!(elsewhere, None);
    }

    /// A heap across an opening counts wherever the sound goes round by it, and no longer once a
    /// lane through it is clear. What lies on one side of it is heard there as before.
    #[test]
    fn a_heap_across_an_opening_leaves_less_of_a_sound_until_a_lane_is_clear() {
        let mut world = EcsrWorld::new();
        world.set_floor_plan(FLOOR, &plan()).expect("a plan");
        let row = |y| [(28, y), (29, y)];
        let left = |from, to, heaps: &[(u16, u16)]| {
            let heaps = heaps.iter().copied().collect();
            let left = world.sound_round(FLOOR, (from, to), &heaps, 500);
            let back = world.sound_round(FLOOR, (to, from), &heaps, 500);
            assert_eq!(left, back, "both ways");
            left
        };
        let (gallery, crypt) = (at(30, 12), at(30, 45));
        let (above, below, burrow) = (at(28, 21), at(28, 38), at(38, 25));
        let shut = [row(33), row(34)].concat();
        assert_eq!(left(gallery, crypt, &shut), Some(150), "chamber to chamber");
        assert_eq!(left(gallery, below, &shut), Some(150));
        assert_eq!(left(gallery, above, &shut), Some(300), "this side of it");
        assert_eq!(left(crypt, below, &shut), Some(300), "and that one");
        assert_eq!(left(above, below, &shut), Some(150), "along the shaft");
        assert_eq!(left(above, at(29, 30), &shut), Some(300));
        assert_eq!(left(above, burrow, &shut), Some(150), "before the heap");
        assert_eq!(left(below, burrow, &shut), Some(75), "where two cross");
        assert_eq!(left(at(28, 33), crypt, &shut), Some(300), "on the heap");
        assert_eq!(left(at(28, 33), above, &shut), Some(300), "either side");
        assert_eq!(left(at(28, 33), below, &shut), Some(300));

        assert_eq!(left(gallery, crypt, &row(33)), Some(150), "one row left");
        let lane = [(28, 33), (28, 34)];
        assert_eq!(left(gallery, crypt, &lane), Some(300), "a lane");
        let askew = [(28, 33), (29, 34)];
        assert_eq!(left(gallery, crypt, &askew), Some(150), "no lane");
        let grate = [(21, 14), (21, 15)];
        assert_eq!(left(gallery, crypt, &grate), Some(300), "another way's");
    }

    #[test]
    fn miasma_fills_an_opening_but_not_what_it_leads_to_or_crosses() {
        let mut world = EcsrWorld::new();
        world.set_floor_plan(FLOOR, &plan()).expect("a plan");
        let flooded = |x, y| world.is_flooded(FLOOR, at(x, y));
        assert!(flooded(28, 20) && flooded(29, 39), "the shaft, end to end");
        assert!(!flooded(28, 19) && !flooded(29, 40), "not the chambers");
        assert!(!flooded(28, 25), "nor where the burrow crosses it");
        assert!(!flooded(38, 25) && !flooded(27, 22), "nor what is no shaft");
        assert!(!world.is_flooded(Facet::Malas, at(28, 20)));
    }

    #[test]
    fn a_plan_takes_the_place_of_the_one_before_it() {
        let mut world = EcsrWorld::new();
        assert_eq!(world.floor_plan(FLOOR), FloorPlan::default());
        world.set_floor_plan(FLOOR, &plan()).expect("a plan");
        assert_eq!(world.floor_plan(FLOOR), plan());
        assert_eq!(world.floor_plan(Facet::Malas), FloorPlan::default());

        // Refused whole.
        let mut off = plan();
        off.openings[0].1.corridor[0].max_x = u16::MAX;
        let mut loud = plan();
        loud.spaces[2].1.sound_permille = 1_001;
        for wrong in [off, loud] {
            assert!(world.set_floor_plan(FLOOR, &wrong).is_err());
            assert_eq!(world.floor_plan(FLOOR), plan());
        }

        // Another floor's stays.
        world.set_floor_plan(Facet::Malas, &plan()).expect("a plan");
        let walled_up = FloorPlan {
            openings: Vec::new(),
            ..plan()
        };
        world.set_floor_plan(FLOOR, &walled_up).expect("a plan");
        assert_eq!(world.floor_plan(FLOOR), walled_up);
        assert_eq!(world.floor_plan(Facet::Malas), plan());
        let ends = (at(12, 12), at(30, 12));
        let left = |world: &EcsrWorld, on| world.sound_round(on, ends, &BTreeSet::new(), 0);
        assert_eq!(left(&world, FLOOR), Some(0));

        let restored = EcsrWorld::from_snapshot(&world.snapshot()).expect("restored");
        assert_eq!(restored.floor_plan(Facet::Malas), plan());
        let heard = left(&restored, Facet::Malas);
        assert_eq!(heard, Some(900), "the graph comes back with it");
    }
}
