//! Where things stand on the Labyrinth's first floor (RFC-0045 §3), read from the plan of the
//! Crystal Cavern: the nests of each species, the great nests its guardian picks one of, where
//! explorers arrive, and the chambers veins lie in.
//!
//! Chambers stay where they are whatever the seed and the cycle, though not what they are like
//! inside (RFC-0040 §2), so a shard on a flat world has the same places. Only an arrival, which
//! may fall in a tunnel, asks for the dug floor ([`Cavern::landing`]).

use blake2::{Blake2s256, Digest};
use uo_data::dungeon::{DungeonManifest, SpaceSpec};
use uo_types::{Point3D, Serial};

use crate::creatures::mix;
use crate::floor1::FLOOR1_HOME;
use crate::plans;
use crate::portals::ARRIVAL_SPREAD;

/// How far from a chamber's walls whatever is put in it stays, in tiles.
const MARGIN: u16 = 4;
/// How far explorers arrive from any nest, more than, in tiles (RFC-0045, invariant 2).
pub(crate) const CLEAR_OF_NESTS: u16 = 24;
/// How many tiles are drawn for one an explorer can arrive on. About one in twenty-five will do.
const LANDING_DRAWS: u64 = 1_024;
/// Salts that keep the draws of a cycle apart from each other.
const LAIR_SALT: u64 = 0x1A12_0000_0000_0001;
const LANDING_SALT: u64 = 0x1A4D_0000_0000_0001;
const LODE_CHAMBER_SALT: u64 = 0x10DE_0000_0000_0001;

/// The middle of a chamber, and how far from it, in each direction, its walls surely are. What is
/// rock or water in between only the floor itself tells; the middle itself is always clear.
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

/// The floor's plan and its places, as the shard's content carries them
/// ([`crate::Content`]).
#[derive(Debug)]
pub(crate) struct Cavern {
    plan: DungeonManifest,
    /// The document the plan was read from.
    source: String,
    /// Each nest with the tag of the species that owns it.
    nests: Vec<(String, Chamber)>,
    /// The greatest nest of each species.
    lairs: Vec<Chamber>,
    /// The tiles of each nest: its west and north edges, then the first past its east and south.
    grounds: Vec<[u16; 4]>,
    /// The chambers that are neither one of the four empty corners nor the Monument Hall.
    lodes: Vec<Chamber>,
}

/// The rock plan written in `source`, a `crystal_cavern` floor document.
///
/// # Errors
/// The document does not read or is not a rock floor: the file, where in it and why.
pub(crate) fn plan_from_place_source(source: &str) -> Result<DungeonManifest, String> {
    plans::rock(plans::CAVERN, &plans::document(plans::CAVERN, source)?)
}

/// The cavern of the embedded content.
#[cfg(test)]
pub(crate) fn embedded() -> &'static Cavern {
    &crate::Content::test_embedded().plans.cavern
}

impl Cavern {
    /// The cavern as `source`, its floor document, plans it.
    ///
    /// # Errors
    /// As [`plan_from_place_source`].
    pub(crate) fn read(source: &str) -> Result<Self, String> {
        let place = plans::document(plans::CAVERN, source)?;
        let plan = plans::rock(plans::CAVERN, &place)?;
        let (mut nests, mut grounds, mut lodes) = (Vec::new(), Vec::new(), Vec::new());
        let mut greatest: Vec<(&str, u32, Chamber)> = Vec::new();
        for (name, space) in &plan.spaces {
            let chamber = Chamber::of(space);
            let corner = space.owner_tag.is_none()
                && plan.portal_slots.iter().any(|slot| slot.zone == *name);
            if corner || chamber.middle == FLOOR1_HOME {
                continue;
            }
            lodes.push(chamber);
            let Some(owner) = &space.owner_tag else {
                continue;
            };
            nests.push((owner.clone(), chamber));
            let (east, south) = (space.x + space.width, space.y + space.height);
            grounds.push([space.x, space.y, east, south]);
            let area = u32::from(space.width) * u32::from(space.height);
            match greatest.iter_mut().find(|(tag, ..)| tag == owner) {
                Some(best) if best.1 < area => *best = (owner, area, chamber),
                Some(_) => {}
                None => greatest.push((owner, area, chamber)),
            }
        }
        let lairs = greatest.into_iter().map(|(.., nest)| nest).collect();
        Ok(Self {
            source: source.to_owned(),
            nests,
            lairs,
            grounds,
            lodes,
            plan,
        })
    }

    /// The floor's plan.
    pub(crate) const fn plan(&self) -> &DungeonManifest {
        &self.plan
    }

    /// The floor's document, and the key it is saved under: a hash of the text, not of what it
    /// means ([`Place::meaning`]). A document may be written another way and mean the same, and a
    /// cycle must find the one that the build which opened it can read.
    ///
    /// [`Place::meaning`]: uo_data::places::Place::meaning
    pub(crate) fn place_record(&self) -> (u64, &str) {
        let text = Blake2s256::digest(&self.source);
        let key = text.iter().take(8);
        let key = key.fold(0, |key, &byte| key << 8 | u64::from(byte));
        (key, &self.source)
    }

    /// The nests of the species the plan calls `owner`.
    pub(crate) fn nests(&self, owner: &str) -> impl ExactSizeIterator<Item = Chamber> {
        let nests = self.nests.iter();
        let own: Vec<Chamber> = nests
            .filter(|(tag, _)| tag == owner)
            .map(|&(_, nest)| nest)
            .collect();
        own.into_iter()
    }

    /// The nests the floor's guardian may rise in: the greatest of each species.
    pub(crate) fn lairs(&self) -> &[Chamber] {
        &self.lairs
    }

    /// The nest the guardian rises in, in the cycle that started at `start_tick`.
    pub(crate) fn lair(&self, start_tick: u64) -> Option<Chamber> {
        drawn(&self.lairs, mix(start_tick ^ LAIR_SALT)).copied()
    }

    /// Whether `(x, y)` is in a nest, or no further than `clear` tiles from one.
    pub(crate) fn by_a_nest(&self, x: u16, y: u16, clear: u16) -> bool {
        let near = |at: u16, from: u16, past: u16| at + clear >= from && at < past + clear;
        let mut nests = self.grounds.iter();
        nests.any(|&[west, north, east, south]| near(x, west, east) && near(y, north, south))
    }

    /// Whether `(x, y)` is on the cavern's plan. Its facet holds other places past the edge.
    pub(crate) fn is_on_the_plan(&self, x: u16, y: u16) -> bool {
        let [width, height] = self.plan.dimensions;
        x < width && y < height
    }

    /// Where the party `leader` stands for, or `leader` alone, arrives in the cycle that started at
    /// `start_tick`: anywhere on the floor, chamber or tunnel, whose [`ARRIVAL_SPREAD`] is not by a
    /// nest. `ground` is the height someone stands at on a tile, `None` where nobody can.
    pub(crate) fn landing(
        &self,
        start_tick: u64,
        leader: Serial,
        ground: impl Fn(u16, u16) -> Option<i8>,
    ) -> Point3D {
        let seed = mix(mix(start_tick ^ LANDING_SALT) ^ u64::from(leader.raw()));
        let [width, height] = self.plan.dimensions;
        let along = |roll: u64, tiles: u16| {
            let tile = roll.checked_rem(u64::from(tiles))?;
            u16::try_from(tile).ok()
        };
        (0..LANDING_DRAWS)
            .find_map(|draw| {
                let roll = mix(seed ^ draw);
                let (x, y) = (along(roll, width)?, along(roll >> 32, height)?);
                let near = self.by_a_nest(x, y, CLEAR_OF_NESTS + ARRIVAL_SPREAD);
                let z = (!near).then(|| ground(x, y))??;
                Some(Point3D::new(x, y, z))
            })
            .unwrap_or(FLOOR1_HOME)
    }

    /// Where the party `leader` stands for arrives when everyone is taken to the nests
    /// ([`crate::config::Landing::Nests`]): somewhere in one of them, by its serial, so that a
    /// crowd is spread over all of them. `None` where no draw finds ground.
    pub(crate) fn landing_in_a_nest(
        &self,
        start_tick: u64,
        leader: Serial,
        ground: impl Fn(u16, u16) -> Option<i8>,
    ) -> Option<Point3D> {
        let nests = &self.nests;
        let nth = usize::try_from(leader.raw()).ok()?.checked_rem(nests.len());
        let (_, Chamber { middle, reach }) = nests.get(nth?)?;
        let reach = u64::from(*reach);
        let seed = mix(mix(start_tick ^ LANDING_SALT) ^ u64::from(leader.raw()));
        let along = |middle: u16, roll: u64| {
            let at = (u64::from(middle) + roll % (2 * reach + 1)).checked_sub(reach)?;
            u16::try_from(at).ok()
        };
        (0..LANDING_DRAWS).find_map(|draw| {
            let roll = mix(seed ^ draw);
            let (x, y) = (along(middle.x, roll)?, along(middle.y, roll >> 32)?);
            Some(Point3D::new(x, y, ground(x, y)?))
        })
    }

    /// The chamber the `nth` vein of the cycle that started at `start_tick` lies in. No two of them
    /// share one until every chamber has its own.
    pub(crate) fn lode_chamber(&self, start_tick: u64, nth: u64) -> Option<Chamber> {
        let cycle = mix(start_tick ^ LODE_CHAMBER_SALT);
        let mut order: Vec<(u64, Chamber)> = (0..)
            .zip(&self.lodes)
            .map(|(place, &chamber)| (mix(cycle ^ place), chamber))
            .collect();
        order.sort_unstable_by_key(|&(draw, _)| draw);
        let nth = nth.checked_rem(order.len() as u64)?;
        let chamber = order.get(usize::try_from(nth).ok()?);
        chamber.map(|&(_, chamber)| chamber)
    }

    /// The chambers that are neither one of the four empty corners nor the Monument Hall.
    pub(crate) fn lodes(&self) -> &[Chamber] {
        &self.lodes
    }

    /// The one of [`Self::lodes`] whose middle is nearest to `at`.
    pub(crate) fn nearest(&self, at: Point3D) -> Option<Chamber> {
        let chambers = self.lodes.iter().copied();
        chambers.min_by_key(|chamber| {
            let middle = chamber.middle;
            middle.x.abs_diff(at.x).max(middle.y.abs_diff(at.y))
        })
    }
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
    fn the_plan_gives_every_species_four_nests() {
        let cavern = embedded();
        for owner in [
            "goblin_pack",
            "gnome_conclave",
            "ghoul_brood",
            "bladewolf_pack",
        ] {
            assert_eq!(cavern.nests(owner).len(), 4, "{owner}");
            let great = cavern
                .nests(owner)
                .filter(|nest| cavern.lairs().contains(nest));
            assert_eq!(great.count(), 1, "{owner}");
        }
        assert_eq!(cavern.lairs().len(), 4);
        assert!(cavern.lairs().iter().all(|lair| lair.reach >= 80));
        assert_eq!(cavern.lodes.len(), 25 - 4 - 1);
    }

    #[test]
    fn a_cycle_draws_its_lair_its_arrivals_and_its_lodes() {
        let cavern = embedded();
        let lairs: BTreeSet<_> = (0..50)
            .filter_map(|start| {
                cavern
                    .lair(start)
                    .map(|lair| (lair.middle.x, lair.middle.y))
            })
            .collect();
        assert_eq!(lairs.len(), 4, "any of the great nests");
        let flat = |start, leader| cavern.landing(start, Serial::new(leader), |_, _| Some(0));
        let mut sixteenths = BTreeSet::new();
        for leader in 0..400 {
            let at = flat(7, leader);
            assert!(!cavern.by_a_nest(at.x, at.y, 32), "{at:?}");
            sixteenths.insert((at.x / 512, at.y / 512));
        }
        assert_eq!(sixteenths.len(), 16, "all over the floor");
        assert_ne!(flat(7, 3), flat(8, 3));
        let mut shared = [0; 16];
        for leader in 0..160 {
            let at = cavern.landing_in_a_nest(7, Serial::new(leader), |_, _| Some(0));
            let at = at.unwrap_or(FLOOR1_HOME);
            let nests = cavern.nests.iter();
            let mut own = nests.zip(&mut shared).filter(|((_, nest), _)| {
                nest.middle.chebyshev_distance(at) <= u16::from(nest.reach)
            });
            if let Some((_, count)) = own.next() {
                *count += 1;
            }
        }
        assert_eq!(shared, [10; 16], "the same crowd in every nest");
        assert!(
            cavern
                .landing_in_a_nest(7, Serial::new(3), |_, _| None)
                .is_none()
        );
        let nowhere = cavern.landing(7, Serial::new(3), |_, _| None);
        assert_eq!(nowhere, FLOOR1_HOME);
        for start in 0..20 {
            let veins: BTreeSet<_> = (0..20)
                .filter_map(|nth| cavern.lode_chamber(start, nth))
                .map(|chamber| (chamber.middle.x, chamber.middle.y))
                .collect();
            assert_eq!(veins.len(), 20, "each in a chamber of its own");
        }
        assert_ne!(cavern.lode_chamber(1, 0), cavern.lode_chamber(2, 0));
    }
}
