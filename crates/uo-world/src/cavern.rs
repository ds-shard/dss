//! Where things stand on the Labyrinth's first floor (RFC-0045 §3), read from the plan of the
//! Crystal Cavern: the nests of each species, the great nests its guardian picks one of, the
//! tiles explorers arrive at, and the chambers veins lie in.
//!
//! Chambers stay where they are whatever the seed and the cycle (RFC-0040 §2), so none of this
//! asks for the dug floor: a shard on a flat world has the same places.

use std::sync::LazyLock;

use uo_data::dungeon::{DungeonManifest, ManifestError, SpaceSpec};
use uo_types::{Point3D, Serial};

use crate::creatures::mix;
use crate::floor1::FLOOR1_HOME;

/// The floor's plan (RFC-0045 §1).
const PLAN: &str = include_str!("../../../data/floors/floor1_crystal_cavern.toml");
/// How far from a chamber's walls whatever is put in it stays, in tiles.
const MARGIN: u16 = 4;
/// Salts that keep the draws of a cycle apart from each other.
const LAIR_SALT: u64 = 0x1A12_0000_0000_0001;
const LANDING_SALT: u64 = 0x1A4D_0000_0000_0001;
const LODE_CHAMBER_SALT: u64 = 0x10DE_0000_0000_0001;

/// The middle of a chamber, and how far from it, in each direction, its floor surely goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chamber {
    pub(crate) middle: Point3D,
    pub(crate) reach: u8,
}

impl Chamber {
    pub(crate) fn of(space: &SpaceSpec) -> Self {
        let half = space.width.min(space.height) / 2;
        Self {
            middle: Point3D::new(
                space.x + space.width / 2,
                space.y + space.height / 2,
                space.z,
            ),
            reach: u8::try_from(half.saturating_sub(MARGIN)).unwrap_or(u8::MAX),
        }
    }
}

/// The places of the floor. All empty if the plan does not parse, which a boot reports
/// (`floor1::map`) and a test refuses.
#[derive(Debug, Default)]
struct Places {
    /// Each nest with the tag of the species that owns it.
    nests: Vec<(String, Chamber)>,
    /// The greatest nest of each species.
    lairs: Vec<Chamber>,
    /// The tiles explorers arrive around, in the chambers nobody owns.
    landings: Vec<Point3D>,
    /// The chambers that are neither a landing nor the Monument Hall.
    lodes: Vec<Chamber>,
}

static PLACES: LazyLock<Places> = LazyLock::new(|| {
    let plan = plan();
    plan.map(|plan| Places::of(&plan)).unwrap_or_default()
});

impl Places {
    fn of(plan: &DungeonManifest) -> Self {
        let mut places = Self::default();
        let mut greatest: Vec<(&str, u32, Chamber)> = Vec::new();
        for (name, space) in &plan.spaces {
            let chamber = Chamber::of(space);
            let slot = plan.portal_slots.iter().find(|slot| slot.zone == *name);
            if let (None, Some(slot)) = (&space.owner_tag, slot) {
                places
                    .landings
                    .extend(slot.candidate_points().unwrap_or_default());
                continue;
            }
            if chamber.middle == FLOOR1_HOME {
                continue;
            }
            places.lodes.push(chamber);
            let Some(owner) = &space.owner_tag else {
                continue;
            };
            places.nests.push((owner.clone(), chamber));
            let area = u32::from(space.width) * u32::from(space.height);
            match greatest.iter_mut().find(|(tag, ..)| tag == owner) {
                Some(best) if best.1 < area => *best = (owner, area, chamber),
                Some(_) => {}
                None => greatest.push((owner, area, chamber)),
            }
        }
        places.lairs = greatest.into_iter().map(|(.., nest)| nest).collect();
        places
    }
}

/// The floor's plan.
///
/// # Errors
/// The file does not parse or breaks a rule of the format.
pub(crate) fn plan() -> Result<DungeonManifest, ManifestError> {
    DungeonManifest::from_toml(PLAN)
}

/// The nests of the species the plan calls `owner`.
pub(crate) fn nests(owner: &str) -> impl ExactSizeIterator<Item = Chamber> {
    let nests = PLACES.nests.iter();
    let own: Vec<Chamber> = nests
        .filter(|(tag, _)| tag == owner)
        .map(|&(_, nest)| nest)
        .collect();
    own.into_iter()
}

/// The nests the floor's guardian may rise in: the greatest of each species.
pub(crate) fn lairs() -> &'static [Chamber] {
    &PLACES.lairs
}

/// The nest the guardian rises in, in the cycle that started at `start_tick`.
pub(crate) fn lair(start_tick: u64) -> Option<Chamber> {
    drawn(&PLACES.lairs, mix(start_tick ^ LAIR_SALT)).copied()
}

/// Where the group `leader` stands for arrives in the cycle that started at `start_tick`: all of
/// it together, in one of the four corners.
pub(crate) fn landing(start_tick: u64, leader: Serial) -> Point3D {
    let seed = mix(mix(start_tick ^ LANDING_SALT) ^ u64::from(leader.raw()));
    drawn(&PLACES.landings, seed)
        .copied()
        .unwrap_or(FLOOR1_HOME)
}

/// The chamber the `nth` vein of the cycle that started at `start_tick` lies in. No two of them
/// share one until every chamber has its own.
pub(crate) fn lode_chamber(start_tick: u64, nth: u64) -> Option<Chamber> {
    let cycle = mix(start_tick ^ LODE_CHAMBER_SALT);
    let mut order: Vec<(u64, Chamber)> = (0..)
        .zip(&PLACES.lodes)
        .map(|(place, &chamber)| (mix(cycle ^ place), chamber))
        .collect();
    order.sort_unstable_by_key(|&(draw, _)| draw);
    let nth = nth.checked_rem(order.len() as u64)?;
    let chamber = order.get(usize::try_from(nth).ok()?);
    chamber.map(|&(_, chamber)| chamber)
}

/// The chambers that are neither a landing nor the Monument Hall.
pub(crate) fn lodes() -> &'static [Chamber] {
    &PLACES.lodes
}

/// The one of [`lodes`] whose middle is nearest to `at`.
pub(crate) fn nearest(at: Point3D) -> Option<Chamber> {
    let chambers = PLACES.lodes.iter().copied();
    chambers.min_by_key(|chamber| {
        let middle = chamber.middle;
        middle.x.abs_diff(at.x).max(middle.y.abs_diff(at.y))
    })
}

/// Every tile explorers arrive around, whatever the cycle.
#[cfg(test)]
pub(crate) fn landings() -> &'static [Point3D] {
    &PLACES.landings
}

/// The one of `places` that `seed` draws.
pub(crate) fn drawn<T>(places: &[T], seed: u64) -> Option<&T> {
    let nth = seed.checked_rem(places.len() as u64)?;
    places.get(usize::try_from(nth).ok()?)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_plan_gives_every_species_four_nests_and_explorers_four_corners() {
        assert!(plan().is_ok());
        for owner in [
            "goblin_pack",
            "gnome_conclave",
            "ghoul_brood",
            "bladewolf_pack",
        ] {
            assert_eq!(nests(owner).len(), 4, "{owner}");
            let great = nests(owner).filter(|nest| lairs().contains(nest));
            assert_eq!(great.count(), 1, "{owner}");
        }
        assert_eq!(lairs().len(), 4);
        assert!(lairs().iter().all(|lair| lair.reach >= 80));
        let corner = |at: &Point3D| (at.x > FLOOR1_HOME.x, at.y > FLOOR1_HOME.y);
        let corners: BTreeSet<_> = PLACES.landings.iter().map(corner).collect();
        assert_eq!((PLACES.landings.len(), corners.len()), (16, 4));
        assert_eq!(PLACES.lodes.len(), 25 - 4 - 1);
    }

    #[test]
    fn a_cycle_draws_its_lair_its_landings_and_its_lodes() {
        let lairs: BTreeSet<_> = (0..50)
            .filter_map(|start| lair(start).map(|lair| (lair.middle.x, lair.middle.y)))
            .collect();
        assert_eq!(lairs.len(), 4, "any of the great nests");
        let landings: BTreeSet<_> = (0..200)
            .map(|leader| landing(7, Serial::new(leader)))
            .map(|at| (at.x, at.y))
            .collect();
        assert_eq!(landings.len(), 16, "all over the four corners");
        assert_ne!(landing(7, Serial::new(3)), landing(8, Serial::new(3)));
        for start in 0..20 {
            let veins: BTreeSet<_> = (0..20)
                .filter_map(|nth| lode_chamber(start, nth))
                .map(|chamber| (chamber.middle.x, chamber.middle.y))
                .collect();
            assert_eq!(veins.len(), 20, "each in a chamber of its own");
        }
        assert_ne!(lode_chamber(1, 0), lode_chamber(2, 0));
    }
}
