//! Where things stand on the Labyrinth's second floor (RFC-0045 §2), read from its plan, the
//! open lands: which region each way down from the first floor leads to, the tiles explorers
//! arrive at there, and the nests of each species. Where they arrive, that way's lower end
//! stands too, and leads back up to it (RFC-0045 §4).
//!
//! Whichever nest of a species the way down stands in, it leads to that species' side of the
//! floor below: the goblins' to the forest, the blade wolves' to the canyon of the beasts, the
//! ghouls' to the land of the dead and the gnomes' to the desert. Places stay where they are
//! whatever the seed, so none of this asks for the grown land.

use std::io;
use std::sync::LazyLock;

use uo_data::dungeon::{DungeonFacet, OpenFloor, OpenManifest};
use uo_data::places::{Body, FloorPlan, Place, Places};
use uo_data::{BlockPos, DataError};
use uo_types::{Facet, Point3D, Serial};

use crate::cavern::{self, Chamber};
use crate::creatures::mix;

/// The facet the floor lies on ([`uo_ecsr::floor_facet`] of 2).
const FLOOR2: Facet = Facet::Ilshenar;
/// The people of the first floor in whose nests the ways down stand, and the region of the
/// second each of them leads to.
const WAYS: [(&str, &str); 4] = [
    ("goblin_pack", "forest"),
    ("bladewolf_pack", "beasts"),
    ("ghoul_brood", "dead"),
    ("gnome_conclave", "desert"),
];
/// Salts that keep the draws of a cycle apart from each other.
const WAY_SALT: u64 = 0xD035_0000_0000_0001;
const LANDING_SALT: u64 = 0x2A4D_0000_0000_0001;

/// The arrival tiles of each region of [`WAYS`], in its order. Empty if the plan does not parse,
/// which a boot reports ([`map`]) and a test refuses.
static LANDINGS: LazyLock<[Vec<Point3D>; 4]> = LazyLock::new(|| {
    let plan = plan();
    WAYS.map(|(_, name)| {
        plan.as_ref()
            .map(|plan| landings_of(plan, name))
            .unwrap_or_default()
    })
});

/// Each nest of the floor with the tag of the species that owns it. Empty as [`LANDINGS`] is.
static NESTS: LazyLock<Vec<(String, Chamber)>> = LazyLock::new(|| {
    let spaces = plan().map(|plan| plan.spaces).unwrap_or_default();
    spaces
        .values()
        .filter_map(|space| Some((space.owner_tag.clone()?, Chamber::of(space))))
        .collect()
});

/// Every place of the floor's plan: its name, the species that owns it and its middle.
pub(crate) fn places() -> Vec<(String, Option<String>, (u16, u16))> {
    let spaces = plan().map(|plan| plan.spaces).unwrap_or_default();
    let place = |(name, space): (String, _)| {
        let middle = Chamber::of(&space).middle;
        (name, space.owner_tag, (middle.x, middle.y))
    };
    spaces.into_iter().map(place).collect()
}

/// The nests of the species the plan calls `owner`.
pub(crate) fn nests(owner: &str) -> impl ExactSizeIterator<Item = Chamber> {
    let nests = NESTS.iter().filter(|(tag, _)| tag == owner);
    let own: Vec<Chamber> = nests.map(|&(_, nest)| nest).collect();
    own.into_iter()
}

fn landings_of(plan: &OpenManifest, name: &str) -> Vec<Point3D> {
    let Some(region) = plan.regions.iter().find(|region| region.name == name) else {
        return Vec::new();
    };
    let columns = region.x..region.x + region.width;
    let slots = plan.portal_slots.iter();
    slots
        .flat_map(|slot| slot.candidate_points().unwrap_or_default())
        .filter(|at| columns.contains(&at.x))
        .collect()
}

/// The floor's plan, loaded from `data/places/open_lands.toml` (RFC-0067 §5).
///
/// # Errors
/// The document does not parse or is not an open floor.
fn plan() -> Result<OpenManifest, DataError> {
    let places = Places::embedded().map_err(|err| DataError::Malformed {
        what: format!("floor 2: {err}"),
    })?;
    let Some(Body::Floor(floor)) = places.get("open_lands").map(Place::body) else {
        return Err(DataError::Malformed {
            what: "floor 2: open_lands missing from data/places".to_owned(),
        });
    };
    let FloorPlan::Open(manifest) = &floor.plan else {
        return Err(DataError::Malformed {
            what: "floor 2: open_lands is not an open floor".to_owned(),
        });
    };
    Ok(manifest.clone())
}

/// The land of facet 2: the open lands from its north-west corner on, and void to the east.
///
/// # Errors
/// The plan does not parse, reported as [`io::ErrorKind::InvalidData`].
pub(crate) fn map(seed: u64) -> io::Result<DungeonFacet> {
    let grow = || {
        let (width, height) = FLOOR2.dimensions();
        let lands = OpenFloor::new(&plan()?, seed)?;
        DungeonFacet::new(width, height).place(BlockPos::new(0, 0), lands)
    };
    grow().map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("floor 2: {err}")))
}

/// Where the ways down stand on the first floor in the cycle that started at `start_tick`: one
/// for each region, in the middle of a nest of its people, drawn each cycle.
pub(crate) fn ways_down(start_tick: u64) -> impl Iterator<Item = Point3D> {
    (0..).zip(WAYS).filter_map(move |(nth, (people, _))| {
        let nests: Vec<Chamber> = cavern::nests(people).collect();
        let draw = mix(mix(start_tick ^ WAY_SALT) ^ nth);
        Some(cavern::drawn(&nests, draw)?.middle)
    })
}

/// Where the group `leader` stands for arrives by the way down at `way`, in the cycle that
/// started at `start_tick`: all of it together, somewhere in the region `way` leads to. That is
/// the one of the people whose nest is nearest, for a world saved when the ways down stood
/// elsewhere.
pub(crate) fn landing(way: Point3D, start_tick: u64, leader: Serial) -> Option<Point3D> {
    let seed = mix(mix(start_tick ^ LANDING_SALT) ^ u64::from(leader.raw()));
    cavern::drawn(region_of(way)?, seed).copied()
}

/// The arrival tiles of the region the way down at `way` leads to.
fn region_of(way: Point3D) -> Option<&'static [Point3D]> {
    let distance = |(people, _): (&str, &str)| {
        let nests = cavern::nests(people);
        nests.map(|nest| nest.middle.chebyshev_distance(way)).min()
    };
    let (region, _) = LANDINGS
        .iter()
        .zip(WAYS)
        .min_by_key(|&(_, way)| distance(way).unwrap_or(u16::MAX))?;
    Some(region)
}

/// Which of `ways`, the ways down standing on the first floor, the lower end at `end` belongs
/// to: the one that leads to its region.
pub(crate) fn way_above(end: Point3D, ways: impl IntoIterator<Item = Point3D>) -> Option<Point3D> {
    let leads_here = |way: &Point3D| {
        let mut region = region_of(*way).into_iter().flatten();
        region.any(|landing| (landing.x, landing.y) == (end.x, end.y))
    };
    ways.into_iter().find(leads_here)
}

/// Every tile explorers arrive around, whatever the cycle, and so where the lower ends of the
/// ways down stand.
pub(crate) fn landings() -> impl Iterator<Item = Point3D> {
    LANDINGS.iter().flatten().copied()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn a_cycle_draws_a_nest_of_each_people_for_its_ways_down() {
        let mut stood: [BTreeSet<(u16, u16)>; 4] = Default::default();
        for start in 0..200 {
            let ways: Vec<Point3D> = ways_down(start).collect();
            assert_eq!(ways.len(), 4);
            for ((way, (people, _)), stood) in ways.iter().zip(WAYS).zip(&mut stood) {
                assert!(cavern::nests(people).any(|nest| nest.middle == *way));
                stood.insert((way.x, way.y));
            }
        }
        assert!(
            stood.iter().all(|nests| nests.len() == 4),
            "any of its four"
        );
    }

    #[test]
    fn a_way_down_leads_to_the_region_of_its_people() -> Result<(), String> {
        let plan = plan().map_err(|err| err.to_string())?;
        for (people, name) in WAYS {
            let region = plan.regions.iter().find(|region| region.name == name);
            let region = region.ok_or(name)?;
            let mut arrived = BTreeSet::new();
            for nest in cavern::nests(people) {
                for leader in 0..200 {
                    let at = landing(nest.middle, 7, Serial::new(leader)).ok_or("a landing")?;
                    assert!(
                        (region.x..region.x + region.width).contains(&at.x),
                        "{name}"
                    );
                    arrived.insert((at.x, at.y));
                }
            }
            assert_eq!(arrived.len(), 8, "all over the two landings of {name}");
        }
        assert_eq!(landings().count(), 32);
        let way = ways_down(3).next().ok_or("a way")?;
        let group = Serial::new(5);
        assert_eq!(landing(way, 3, group), landing(way, 3, group));
        Ok(())
    }

    #[test]
    fn wherever_a_way_down_leads_its_lower_end_leads_back_to_it() -> Result<(), String> {
        for start in 0..20 {
            for way in ways_down(start) {
                for leader in 0..50 {
                    let end = landing(way, start, Serial::new(leader)).ok_or("a landing")?;
                    assert_eq!(way_above(end, ways_down(start)), Some(way), "{end:?}");
                }
            }
            for end in landings() {
                assert!(way_above(end, ways_down(start)).is_some(), "{end:?}");
            }
        }
        let end = landings().next().ok_or("a landing")?;
        assert_eq!(way_above(end, []), None, "no way down stands");
        let off = Point3D::new(end.x + 1, end.y, end.z);
        assert_eq!(way_above(off, ways_down(0)), None, "no end stands there");
        Ok(())
    }
}
