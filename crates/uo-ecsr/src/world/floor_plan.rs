//! The plan of a floor, alive in the world (RFC-0040 §1): its chambers, its openings and
//! `(Space, ConnectedVia, Opening)`, and how a sound finds its way through them (RFC-0041 §2).

use super::*;
use crate::components::{ConnectedVia, FloorPlan, Opening};

/// What the plan has at a tile.
struct Place {
    id: Entity,
    /// What is left of a sound there, per mille.
    sound: u32,
    is_space: bool,
    flooded: bool,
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
    /// chamber they share leaves of it, or the openings between them. Nothing, when there is rock
    /// between, or more than that. `None` when either lies on no part of the facet's plan.
    #[must_use]
    pub fn sound_round(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<u16> {
        let (here, there) = (self.places(facet, from), self.places(facet, to));
        let pairs = here
            .iter()
            .flat_map(|a| there.iter().map(move |b| self.sound_between(a, b)));
        pairs
            .max()
            .map(|sound| u16::try_from(sound).unwrap_or(1_000))
    }

    /// Whether `at` lies in a flooded opening of the facet's plan. The miasma stays out of the
    /// chambers, and of the other openings where they cross it.
    #[must_use]
    pub fn is_flooded(&self, facet: Facet, at: Point3D) -> bool {
        let places = self.places(facet, at);
        !places.is_empty() && places.iter().all(|place| place.flooded)
    }

    /// The chamber `at` lies in, or else every opening it lies in.
    fn places(&self, facet: Facet, at: Point3D) -> Vec<Place> {
        let mut places = Vec::new();
        self.queries.spaces.each_entity(|entity, (_, space)| {
            if space.area.contains(at.x, at.y) && self.facet_of_entity(entity.id()) == Some(facet) {
                places.push(Place {
                    id: entity.id(),
                    sound: space.sound_permille.into(),
                    is_space: true,
                    flooded: false,
                });
            }
        });
        if !places.is_empty() {
            return places;
        }
        self.queries.openings.each_entity(|entity, (_, opening)| {
            let mut corridor = opening.corridor.iter();
            if corridor.any(|piece| piece.contains(at.x, at.y))
                && self.facet_of_entity(entity.id()) == Some(facet)
            {
                places.push(Place {
                    id: entity.id(),
                    sound: opening.sound_permille.into(),
                    is_space: false,
                    flooded: opening.flooded,
                });
            }
        });
        places
    }

    /// What is left in one of two places of a sound made in the other, per mille.
    fn sound_between(&self, a: &Place, b: &Place) -> u32 {
        if a.id == b.id {
            return a.sound;
        }
        let joined = |space: Entity, opening: Entity| {
            let space = self.world.entity_from_id(space);
            space.has((ConnectedVia::id(), opening))
        };
        match (a.is_space, b.is_space) {
            (true, true) => {
                let mut best = 0;
                self.queries.openings.each_entity(|it, (_, opening)| {
                    if joined(a.id, it.id()) && joined(b.id, it.id()) {
                        best = best.max(opening.sound_permille.into());
                    }
                });
                best
            }
            (true, false) if joined(a.id, b.id) => b.sound,
            (false, true) if joined(b.id, a.id) => a.sound,
            (false, false) if self.cross(a.id, b.id) => a.sound * b.sound / 1_000,
            _ => 0,
        }
    }

    /// Whether one steps from one opening into the other, or into a chamber both lead to.
    fn cross(&self, a: Entity, b: Entity) -> bool {
        let mut meet = false;
        self.queries.spaces.each_entity(|space, _| {
            meet |= space.has((ConnectedVia::id(), a)) && space.has((ConnectedVia::id(), b));
        });
        let corridor = |id: Entity| {
            let opening = self.world.entity_from_id(id);
            let corridor = opening.try_get::<&Opening>(|it| it.corridor.clone());
            corridor.unwrap_or_default()
        };
        meet || {
            let (a, b) = (corridor(a), corridor(b));
            a.iter().any(|a| b.iter().any(|b| a.touches(*b)))
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::TileRect;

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
            let left = world.sound_round(FLOOR, from, to);
            assert_eq!(left, world.sound_round(FLOOR, to, from), "both ways");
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
        assert_eq!(world.sound_round(Facet::Malas, hall, gallery), None);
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
        assert_eq!(world.sound_round(FLOOR, at(12, 12), at(30, 12)), Some(0));

        let restored = EcsrWorld::from_snapshot(&world.snapshot()).expect("restored");
        assert_eq!(restored.floor_plan(Facet::Malas), plan());
        let heard = restored.sound_round(Facet::Malas, at(12, 12), at(30, 12));
        assert_eq!(heard, Some(900), "the graph comes back with it");
    }
}
