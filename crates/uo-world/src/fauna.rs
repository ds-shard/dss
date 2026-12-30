//! The tamable fauna of Rafdonia's wild ring (RFC-0033 §1, Phase 2): herds of horses, llamas
//! and forest ostards to tame and ride (RFC-0032), and pack horses and pack llamas, beasts of
//! burden for the stones and the loot an explorer brings back.
//!
//! Each herd grazes in the wild ring past one of the city's sides: east, north, west and south
//! of the plaza, a little way out from the first wild tile, so a new explorer meets them by
//! walking out of a gate. The herds themselves are in `data/rafdonia/plaza.toml`
//! ([`crate::plaza_file`]).

use uo_data::rafdonia::Zone;
use uo_data::{BlockPos, RafdoniaTerrain, TerrainSource};
use uo_ecsr::{CreatureCmd, GameCommand};
use uo_types::{Facet, Point3D};

use crate::creatures::CreatureSpawn;
use crate::plaza_file::{Plaza, Side};

/// The species of a new character's first horse.
pub(crate) const STARTER: &str = "horse";
/// How far past the first wild tile a herd grazes, when the ring is that wide.
const INTO_THE_WILD: u16 = 12;
/// How far from the plaza a search for the wild ring gives up.
const SEARCH: u16 = 1_200;

/// The [`CreatureCmd::SpawnCreature`] for a new character's starter horse: one of the herd of
/// [`STARTER`]s of `plaza`, which has one.
#[must_use]
pub(crate) fn starter_horse(plaza: &Plaza, facet: Facet, pos: Point3D) -> Option<GameCommand> {
    let horse = &plaza.herd(STARTER)?.rule;
    Some(GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: horse.name.clone(),
        key: Some(horse.key.clone()),
        body: horse.body,
        hue: horse.hue,
        facet,
        at: pos,
        home: pos,
        range: horse.range,
        temper: horse.temper,
        stats: horse.stats.clone(),
    }))
}

/// The spawn rules of the tamable herds of `plaza`, on facet 0. A side of the city whose ring the
/// search does not reach gets no herd.
#[must_use]
pub(crate) fn rafdonia_fauna(plaza: &Plaza, island: &RafdoniaTerrain) -> Vec<CreatureSpawn> {
    let herds = plaza.herds.iter();
    herds
        .filter_map(|herd| {
            Some(CreatureSpawn {
                facet: Facet::Felucca,
                home: grazing(island, island.plaza(), herd.side)?,
                ..herd.rule.clone()
            })
        })
        .collect()
}

/// Where a herd on `side` of the plaza grazes: a clear [`Zone::Wild`] tile (no tree, boulder
/// or ruin static on it) around [`INTO_THE_WILD`] tiles past the first wild tile on that line,
/// falling back to the nearest clear wild tile between there and the wall.
fn grazing(island: &RafdoniaTerrain, plaza: Point3D, side: Side) -> Option<Point3D> {
    let (east, south) = match side {
        Side::North => (0, -1),
        Side::East => (1, 0),
        Side::South => (0, 1),
        Side::West => (-1, 0),
    };
    let at = |step: u16| {
        let x = i32::from(plaza.x) + east * i32::from(step);
        let y = i32::from(plaza.y) + south * i32::from(step);
        Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
    };
    let clear = |(x, y): (u16, u16)| {
        if island.zone(x, y) != Zone::Wild {
            return false;
        }
        let Ok(statics) = island.static_block(BlockPos::new(x / 8, y / 8)) else {
            return false;
        };
        let (lx, ly) = ((x % 8) as u8, (y % 8) as u8);
        !statics.iter().any(|s| s.x == lx && s.y == ly)
    };
    let first =
        (1..SEARCH).find(|&step| at(step).is_some_and(|(x, y)| island.zone(x, y) == Zone::Wild))?;
    let deep = first + INTO_THE_WILD;
    let pick = (first..=deep)
        .rev()
        .find_map(|step| at(step).filter(|&tile| clear(tile)))
        .or_else(|| {
            (deep + 1..=deep + INTO_THE_WILD).find_map(|step| at(step).filter(|&tile| clear(tile)))
        });
    let (x, y) = pick?;
    Some(Point3D::new(x, y, 0))
}

#[cfg(test)]
mod tests {
    use uo_ecsr::Temper;

    use super::*;

    #[test]
    fn every_herd_grazes_in_the_wild_ring_on_its_side_of_the_city() -> Result<(), String> {
        let (width, height) = Facet::Felucca.dimensions();
        let island = RafdoniaTerrain::new(0x5EED, width, height).map_err(|e| e.to_string())?;
        let plaza = &crate::Content::test_embedded().plaza;
        let herds = rafdonia_fauna(plaza, &island);
        assert_eq!(
            herds.len(),
            plaza.herds.len(),
            "every side reaches the ring"
        );
        let plaza = island.plaza();
        for herd in &herds {
            assert_eq!(
                island.zone(herd.home.x, herd.home.y),
                Zone::Wild,
                "{}",
                herd.name
            );
            assert_eq!(herd.facet, Facet::Felucca);
            assert_eq!(herd.temper, Temper::Calm);
            assert!(
                herd.home.chebyshev_distance(plaza) > 10,
                "{} is out of the city",
                herd.name
            );
            assert!(
                crate::taming::min_skill(herd.body).is_some(),
                "{} can be tamed",
                herd.name
            );
            let statics = island
                .static_block(BlockPos::new(herd.home.x / 8, herd.home.y / 8))
                .map_err(|e| e.to_string())?;
            assert!(
                !statics
                    .iter()
                    .any(|s| s.x == (herd.home.x % 8) as u8 && s.y == (herd.home.y % 8) as u8),
                "{} stands on a clear tile",
                herd.name
            );
        }
        let east = herds
            .iter()
            .find(|h| h.key.as_str() == "horse")
            .ok_or("horses")?;
        assert!(east.home.x > plaza.x && east.home.y == plaza.y);
        Ok(())
    }
}
