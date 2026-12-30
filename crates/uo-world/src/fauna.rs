//! The tamable fauna of Rafdonia's wild ring (RFC-0033 §1, Phase 2): herds of horses, llamas
//! and forest ostards to tame and ride (RFC-0032), and pack horses and pack llamas, beasts of
//! burden for the stones and the loot an explorer brings back.
//!
//! Each herd grazes in the wild ring past one of the city's sides: east, north, west and south
//! of the plaza, a little way out from the first wild tile, so a new explorer meets them by
//! walking out of a gate. The creatures are ModernUO's (hits, attributes and damage at the
//! middle of their ranges); the herds, their sizes and their places are provisional.

use uo_data::rafdonia::Zone;
use uo_data::{BlockPos, RafdoniaTerrain, TerrainSource};
use uo_ecsr::{CreatureCmd, CreatureStats, DamageRange, GameCommand, RuleKey, Stats, Temper};
use uo_types::{Facet, Point3D};

use crate::creatures::CreatureSpawn;

/// The species of a new character's first horse.
pub(crate) const STARTER: &str = "horse";
/// How far past the first wild tile a herd grazes, when the ring is that wide.
const INTO_THE_WILD: u16 = 12;
/// How far a herd roams from its home.
const HERD_RANGE: u8 = 8;
/// How far from the plaza a search for the wild ring gives up.
const SEARCH: u16 = 1_200;

/// One herd: its creature, how many, and which side of the city it grazes on.
pub(crate) struct Herd {
    pub(crate) key: &'static str,
    pub(crate) name: &'static str,
    pub(crate) body: u16,
    pub(crate) count: u16,
    side: (i32, i32),
    pub(crate) hits: u16,
    stats: [u16; 3],
    pub(crate) damage: [u16; 2],
}

/// The herds of the wild ring (provisional counts and places).
pub(crate) const HERDS: [Herd; 5] = [
    Herd {
        key: "horse",
        name: "a horse",
        body: 0x00C8,
        count: 4,
        side: (1, 0),
        hits: 36,
        stats: [60, 65, 8],
        damage: [3, 4],
    },
    Herd {
        key: "llama",
        name: "a llama",
        body: 0x00DC,
        count: 3,
        side: (0, -1),
        hits: 21,
        stats: [35, 45, 23],
        damage: [3, 5],
    },
    Herd {
        key: "forest_ostard",
        name: "a forest ostard",
        body: 0x00DA,
        count: 2,
        side: (-1, 0),
        hits: 80,
        stats: [132, 65, 8],
        damage: [8, 14],
    },
    Herd {
        key: "pack_horse",
        name: "a pack horse",
        body: 0x0123,
        count: 2,
        side: (0, 1),
        hits: 70,
        stats: [82, 45, 8],
        damage: [5, 11],
    },
    Herd {
        key: "pack_llama",
        name: "a pack llama",
        body: 0x0124,
        count: 2,
        side: (0, 1),
        hits: 50,
        stats: [66, 45, 23],
        damage: [2, 6],
    },
];

/// The [`CreatureCmd::SpawnCreature`] for a new character's starter horse, reusing the
/// canonical `"horse"` herd stats ([`HERDS`]).
#[must_use]
pub(crate) fn starter_horse(facet: Facet, pos: Point3D) -> GameCommand {
    let horse = &HERDS[0];
    GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: horse.name.to_string(),
        key: Some(RuleKey::of(horse.key)),
        body: horse.body,
        hue: 0,
        facet,
        at: pos,
        home: pos,
        range: HERD_RANGE,
        temper: Temper::Calm,
        stats: Some(CreatureStats {
            hits: horse.hits,
            stats: Stats {
                str_val: horse.stats[0],
                dex_val: horse.stats[1],
                int_val: horse.stats[2],
            },
            damage: DamageRange {
                min: horse.damage[0],
                max: horse.damage[1],
            },
            skills: Vec::new(),
        }),
    })
}

/// The spawn rules of Rafdonia's tamable herds, on facet 0. A side of the city whose ring the
/// search does not reach gets no herd.
#[must_use]
pub(crate) fn rafdonia_fauna(island: &RafdoniaTerrain) -> Vec<CreatureSpawn> {
    let plaza = island.plaza();
    HERDS
        .iter()
        .filter_map(|herd| {
            let home = grazing(island, plaza, herd.side)?;
            Some(CreatureSpawn {
                name: herd.name.to_string(),
                key: RuleKey::of(herd.key),
                body: herd.body,
                hue: 0,
                temper: Temper::Calm,
                facet: Facet::Felucca,
                home,
                range: HERD_RANGE,
                count: herd.count,
                loot: Vec::new(),
                stats: Some(CreatureStats {
                    hits: herd.hits,
                    stats: Stats {
                        str_val: herd.stats[0],
                        dex_val: herd.stats[1],
                        int_val: herd.stats[2],
                    },
                    damage: DamageRange {
                        min: herd.damage[0],
                        max: herd.damage[1],
                    },
                    skills: Vec::new(),
                }),
                poison: None,
            })
        })
        .collect()
}

/// Where a herd on `side` of the plaza grazes: a clear [`Zone::Wild`] tile (no tree, boulder
/// or ruin static on it) around [`INTO_THE_WILD`] tiles past the first wild tile on that line,
/// falling back to the nearest clear wild tile between there and the wall.
fn grazing(island: &RafdoniaTerrain, plaza: Point3D, side: (i32, i32)) -> Option<Point3D> {
    let at = |step: u16| {
        let x = i32::from(plaza.x) + side.0 * i32::from(step);
        let y = i32::from(plaza.y) + side.1 * i32::from(step);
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
    use super::*;

    #[test]
    fn every_herd_grazes_in_the_wild_ring_on_its_side_of_the_city() -> Result<(), String> {
        let (width, height) = Facet::Felucca.dimensions();
        let island = RafdoniaTerrain::new(0x5EED, width, height).map_err(|e| e.to_string())?;
        let herds = rafdonia_fauna(&island);
        assert_eq!(herds.len(), HERDS.len(), "every side reaches the ring");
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

    /// `data/rafdonia/plaza.toml` says what [`HERDS`] says, entry by entry (RFC-0055 step 5a). It
    /// goes with the table.
    #[test]
    fn the_file_says_what_the_table_says() {
        use crate::plaza_file::Side;
        let herds = &crate::Content::test_embedded().plaza.herds;
        assert_eq!(herds.len(), HERDS.len());
        for (herd, old) in herds.iter().zip(&HERDS) {
            let [str_val, dex_val, int_val] = old.stats;
            let [min, max] = old.damage;
            let expected = CreatureSpawn {
                name: old.name.to_string(),
                key: RuleKey::of(old.key),
                body: old.body,
                hue: 0,
                temper: Temper::Calm,
                facet: Facet::Felucca,
                home: Point3D::new(0, 0, 0),
                range: HERD_RANGE,
                count: old.count,
                loot: Vec::new(),
                stats: Some(CreatureStats {
                    hits: old.hits,
                    stats: Stats {
                        str_val,
                        dex_val,
                        int_val,
                    },
                    damage: DamageRange { min, max },
                    skills: Vec::new(),
                }),
                poison: None,
            };
            assert_eq!(herd.rule, expected);
            let side = match old.side {
                (0, -1) => Side::North,
                (1, 0) => Side::East,
                (0, 1) => Side::South,
                _ => Side::West,
            };
            assert_eq!(herd.side, side, "{}", old.key);
        }
        assert_eq!(HERDS[0].key, STARTER);
    }
}
