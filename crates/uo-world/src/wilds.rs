//! Where things stand on the Labyrinth's second floor (RFC-0045 §2), read from its plan, the
//! open lands: which region each way down from the first floor leads to, the tiles explorers
//! arrive at there, and the nests of each species. Where they arrive, that way's lower end
//! stands too, and leads back up to it (RFC-0045 §4).
//!
//! Whichever nest of a species the way down stands in, it leads to that species' side of the
//! floor below, which the catalog names (`leads_to`, [`crate::catalog`]). Places stay where they
//! are whatever the seed, so none of this asks for the grown land.

use std::io;

use uo_data::dungeon::{DungeonFacet, OpenFloor, OpenManifest};
use uo_data::{BlockPos, DataError};
use uo_types::{Facet, Point3D, Serial};

use crate::catalog;
use crate::cavern::{self, Cavern, Chamber};
use crate::creatures::mix;
use crate::plans::{self, WayDown};

/// The facet the floor lies on ([`uo_ecsr::floor_facet`] of 2).
const FLOOR2: Facet = Facet::Ilshenar;
/// Salts that keep the draws of a cycle apart from each other.
const WAY_SALT: u64 = 0xD035_0000_0000_0001;
const LANDING_SALT: u64 = 0x2A4D_0000_0000_0001;

/// A [`WayDown`] as the plans of both floors have it.
#[derive(Debug)]
struct Way {
    /// The nests of its people, in one of which it stands. Never empty.
    nests: Vec<Chamber>,
    /// The arrival tiles of its region. Never empty.
    landings: Vec<Point3D>,
}

/// The floor's plan and its places, as the shard's content carries them
/// ([`crate::Content`]).
#[derive(Debug)]
pub(crate) struct Wilds {
    plan: OpenManifest,
    /// The ways down, in the order the plan gives the regions they lead to: each draws by its place
    /// here ([`Self::ways_down`]).
    ways: Vec<Way>,
    /// Each nest of the floor with the tag of the species that owns it.
    nests: Vec<(String, Chamber)>,
}

/// The second floor of the embedded content.
#[cfg(test)]
pub(crate) fn embedded() -> &'static Wilds {
    &crate::Content::test_embedded().plans.wilds
}

impl Wilds {
    /// The floor `plan` lays out, below `cavern`, with `ways` down to it.
    ///
    /// # Errors
    /// A way down has no nest of its people to stand in, or no tile to lead to, or a region
    /// explorers may arrive at has no way down to it: the document that lacks it, where in it, and
    /// the creature of the catalog that asks for it, since the slip may be in either file.
    pub(crate) fn of(
        plan: OpenManifest,
        cavern: &Cavern,
        ways: &[WayDown<'_>],
    ) -> Result<Self, (&'static str, String)> {
        let way = |way: &WayDown<'_>| {
            let &WayDown { people, region, .. } = way;
            let who = format!("creature {:?} of data/{}", way.key, catalog::FILE);
            let nests: Vec<Chamber> = cavern.nests(people).collect();
            if nests.is_empty() {
                let why = format!("spaces: no nest of `{people}`, where {who} lives");
                return Err((plans::CAVERN, why));
            }
            let Some(nth) = plan.regions.iter().position(|it| it.name == region) else {
                let why = format!("regions: no `{region}`, where {who} leads_to");
                return Err((plans::WILDS, why));
            };
            let landings = landings_of(&plan, region);
            if landings.is_empty() {
                let why = format!("portals: none in region `{region}`, where {who} leads_to");
                return Err((plans::WILDS, why));
            }
            Ok((nth, Way { nests, landings }))
        };
        let led_to = ways;
        let mut ways = ways.iter().map(way).collect::<Result<Vec<_>, _>>()?;
        ways.sort_by_key(|&(nth, _)| nth);
        let ways = ways.into_iter().map(|(_, way)| way).collect();
        let cut_off = plan.regions.iter().find(|region| {
            !led_to.iter().any(|way| way.region == region.name)
                && !landings_of(&plan, &region.name).is_empty()
        });
        if let Some(region) = cut_off {
            let why = format!(
                "regions: `{}` has portals, and no creature of {} leads_to it",
                region.name,
                catalog::FILE
            );
            return Err((plans::WILDS, why));
        }
        let spaces = plan.spaces.values();
        let nests = spaces
            .filter_map(|space| Some((space.owner_tag.clone()?, Chamber::of(space))))
            .collect();
        Ok(Self { plan, ways, nests })
    }

    /// Every place of the floor's plan: its name, the species that owns it and its middle.
    pub(crate) fn places(&self) -> impl Iterator<Item = (&str, Option<&str>, (u16, u16))> {
        self.plan.spaces.iter().map(|(name, space)| {
            let middle = Chamber::of(space).middle;
            (
                name.as_str(),
                space.owner_tag.as_deref(),
                (middle.x, middle.y),
            )
        })
    }

    /// The nests of the species the plan calls `owner`.
    pub(crate) fn nests(&self, owner: &str) -> impl ExactSizeIterator<Item = Chamber> {
        let nests = self.nests.iter().filter(|(tag, _)| tag == owner);
        let own: Vec<Chamber> = nests.map(|&(_, nest)| nest).collect();
        own.into_iter()
    }

    /// The land of facet 2: the open lands from its north-west corner on, and void to the east.
    ///
    /// # Errors
    /// The plan does not grow from `seed`, reported as [`io::ErrorKind::InvalidData`].
    pub(crate) fn map(&self, seed: u64) -> io::Result<DungeonFacet> {
        let grow = || {
            let (width, height) = FLOOR2.dimensions();
            let lands = OpenFloor::new(&self.plan, seed)?;
            DungeonFacet::new(width, height).place(BlockPos::new(0, 0), lands)
        };
        grow().map_err(|err: DataError| {
            io::Error::new(io::ErrorKind::InvalidData, format!("floor 2: {err}"))
        })
    }

    /// Where the ways down stand on the first floor in the cycle that started at `start_tick`:
    /// one for each region, in the middle of a nest of its people, drawn each cycle.
    pub(crate) fn ways_down(&self, start_tick: u64) -> impl Iterator<Item = Point3D> {
        (0..).zip(&self.ways).filter_map(move |(nth, way)| {
            let draw = mix(mix(start_tick ^ WAY_SALT) ^ nth);
            Some(cavern::drawn(&way.nests, draw)?.middle)
        })
    }

    /// Where the group `leader` stands for arrives by the way down at `way`, in the cycle that
    /// started at `start_tick`: all of it together, somewhere in the region `way` leads to. That
    /// is the one of the people whose nest is nearest, for a world saved when the ways down stood
    /// elsewhere.
    pub(crate) fn landing(&self, way: Point3D, start_tick: u64, leader: Serial) -> Option<Point3D> {
        let seed = mix(mix(start_tick ^ LANDING_SALT) ^ u64::from(leader.raw()));
        cavern::drawn(self.region_of(way)?, seed).copied()
    }

    /// The arrival tiles of the region the way down at `at` leads to.
    fn region_of(&self, at: Point3D) -> Option<&[Point3D]> {
        let distance = |way: &&Way| {
            let nests = way.nests.iter();
            nests.map(|nest| nest.middle.chebyshev_distance(at)).min()
        };
        let way = self.ways.iter().min_by_key(distance)?;
        Some(&way.landings)
    }

    /// Which of `ways`, the ways down standing on the first floor, the lower end at `end` belongs
    /// to: the one that leads to its region.
    pub(crate) fn way_above(
        &self,
        end: Point3D,
        ways: impl IntoIterator<Item = Point3D>,
    ) -> Option<Point3D> {
        let leads_here = |way: &Point3D| {
            let mut region = self.region_of(*way).into_iter().flatten();
            region.any(|landing| (landing.x, landing.y) == (end.x, end.y))
        };
        ways.into_iter().find(leads_here)
    }

    /// Every tile explorers arrive around, whatever the cycle, and so where the lower ends of the
    /// ways down stand.
    pub(crate) fn landings(&self) -> impl Iterator<Item = Point3D> {
        self.ways.iter().flat_map(|way| &way.landings).copied()
    }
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// The people of the shipped content in whose nests the ways down stand, and the region each
    /// leads to, in the order they draw.
    const WAYS: [(&str, &str); 4] = [
        ("goblin_pack", "forest"),
        ("bladewolf_pack", "beasts"),
        ("ghoul_brood", "dead"),
        ("gnome_conclave", "desert"),
    ];

    #[test]
    fn a_cycle_draws_a_nest_of_each_people_for_its_ways_down() {
        let mut stood: [BTreeSet<(u16, u16)>; 4] = Default::default();
        let wilds = embedded();
        for start in 0..200 {
            let ways: Vec<Point3D> = wilds.ways_down(start).collect();
            assert_eq!(ways.len(), 4);
            for ((way, (people, _)), stood) in ways.iter().zip(WAYS).zip(&mut stood) {
                assert!(
                    cavern::embedded()
                        .nests(people)
                        .any(|nest| nest.middle == *way)
                );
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
        let wilds = embedded();
        for (people, name) in WAYS {
            let region = wilds.plan.regions.iter().find(|region| region.name == name);
            let region = region.ok_or(name)?;
            let mut arrived = BTreeSet::new();
            for nest in cavern::embedded().nests(people) {
                for leader in 0..200 {
                    let at = wilds
                        .landing(nest.middle, 7, Serial::new(leader))
                        .ok_or("a landing")?;
                    assert!(
                        (region.x..region.x + region.width).contains(&at.x),
                        "{name}"
                    );
                    arrived.insert((at.x, at.y));
                }
            }
            assert_eq!(arrived.len(), 8, "all over the two landings of {name}");
        }
        assert_eq!(wilds.landings().count(), 32);
        let way = wilds.ways_down(3).next().ok_or("a way")?;
        let group = Serial::new(5);
        assert_eq!(wilds.landing(way, 3, group), wilds.landing(way, 3, group));
        Ok(())
    }

    #[test]
    fn wherever_a_way_down_leads_its_lower_end_leads_back_to_it() -> Result<(), String> {
        let wilds = embedded();
        for start in 0..20 {
            for way in wilds.ways_down(start) {
                for leader in 0..50 {
                    let end = wilds
                        .landing(way, start, Serial::new(leader))
                        .ok_or("a landing")?;
                    assert_eq!(
                        wilds.way_above(end, wilds.ways_down(start)),
                        Some(way),
                        "{end:?}"
                    );
                }
            }
            for end in wilds.landings() {
                assert!(
                    wilds.way_above(end, wilds.ways_down(start)).is_some(),
                    "{end:?}"
                );
            }
        }
        let end = wilds.landings().next().ok_or("a landing")?;
        assert_eq!(wilds.way_above(end, []), None, "no way down stands");
        let off = Point3D::new(end.x + 1, end.y, end.z);
        assert_eq!(
            wilds.way_above(off, wilds.ways_down(0)),
            None,
            "no end stands there"
        );
        Ok(())
    }
}
