//! `data/rafdonia/wilds.toml`: the hills, rivers, mangroves and roads outside the walls, after the
//! land round Recife (RFC-0040 §4).
//!
//! Like the city's chart it is worked out once, in integers, and is the same on every island. The
//! coast, the woods and what grows and lies about are still the seed's.

use std::sync::{Arc, OnceLock};

use serde::Deserialize;

use super::ISLAND_SIDE;
use super::chart::{Course, Tile, fill, stroke};
use crate::error::DataError;

const SIDE: i32 = ISLAND_SIDE as i32;
/// Tiles between two points the height of the land is worked out at.
const STEP: i32 = 8;
/// Points on a side.
const POINTS: i32 = SIDE / STEP + 1;
/// The land comes down to a river's bank over this many tiles.
const VALLEY: i64 = 48;
/// [`Lie::ease`] where the land may be as high as it likes.
pub(super) const FREE: i32 = 64;

/// What lies outside the walls, before the seed has its say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Land {
    /// Meadow, wood and rocky ground.
    Open,
    River,
    /// Mud and trees by the tide.
    Mangrove,
    /// Sand and palms along the sea.
    Sands,
    /// Rocks off the coast; on land, nothing.
    Reef,
    /// A road, or the ford where it meets a river.
    Road,
}

impl Land {
    const ALL: [Self; 6] = [
        Self::Open,
        Self::River,
        Self::Mangrove,
        Self::Sands,
        Self::Reef,
        Self::Road,
    ];
}

/// How high the land lies at a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lie {
    /// The height of the hills of the map there.
    pub(super) hill: i32,
    /// How much of any height is left there, of [`FREE`]: none at a river's bank.
    pub(super) ease: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hill {
    height: i32,
    width: i32,
    line: Vec<Tile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    outline: Vec<Tile>,
}

/// The whole file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct WildsMap {
    hills: Vec<Hill>,
    rivers: Vec<Course>,
    /// Where the waters inside the walls go on outside; each starts and ends at the wall.
    basins: Vec<Patch>,
    mangroves: Vec<Patch>,
    sands: Vec<Patch>,
    reefs: Vec<Course>,
    roads: Vec<Course>,
}

const WILDS: &str = include_str!("../../../../data/rafdonia/wilds.toml");

impl WildsMap {
    /// # Errors
    /// The TOML does not parse, or something lies off the island or makes no sense.
    fn from_toml(source: &str) -> Result<Self, DataError> {
        let malformed = |what: String| DataError::Malformed {
            what: format!("map of the wilds: {what}"),
        };
        let mut map: Self = toml::from_str(source).map_err(|err| malformed(err.to_string()))?;
        map.validate().map_err(malformed)?;
        let lines = map.rivers.iter_mut().chain(&mut map.roads);
        for it in lines.chain(&mut map.reefs) {
            it.line = wind(&it.line);
        }
        for it in &mut map.basins {
            it.outline = wind(&it.outline);
        }
        Ok(map)
    }

    fn validate(&self) -> Result<(), String> {
        let shape = |points: &[Tile], least: usize| {
            let on = |&(x, y): &Tile| (0..=SIDE).contains(&x) && (0..=SIDE).contains(&y);
            if points.len() < least || !points.iter().all(on) {
                return Err(format!("{points:?} is no shape on the island"));
            }
            Ok(())
        };
        for it in &self.hills {
            shape(&it.line, 2)?;
            // No steeper than one walks up: half the width is slope on each side.
            if !(1..=60).contains(&it.height) || it.width < 3 * it.height {
                return Err(format!("no hill is {} by {}", it.height, it.width));
            }
        }
        for it in self.rivers.iter().chain(&self.reefs).chain(&self.roads) {
            shape(&it.line, 2)?;
            if !(1..=80).contains(&it.width) {
                return Err(format!("a line {} tiles wide", it.width));
            }
        }
        for it in self.mangroves.iter().chain(&self.sands).chain(&self.basins) {
            shape(&it.outline, 3)?;
        }
        Ok(())
    }
}

/// The map of the wilds, worked out.
#[derive(Debug)]
struct Drawn {
    /// The [`Land`] of every tile.
    land: Box<[u8]>,
    /// The lie of the land every [`STEP`] tiles.
    lies: Box<[(u8, u8)]>,
}

/// The land outside the walls. Every island of a process shares the one there is.
#[derive(Debug, Clone)]
pub(super) struct Wilds {
    drawn: Arc<Drawn>,
}

impl Wilds {
    /// The wilds, worked out the first time they are asked for.
    pub(super) fn new() -> Result<Self, DataError> {
        static DRAWN: OnceLock<Arc<Drawn>> = OnceLock::new();
        let drawn = match DRAWN.get() {
            Some(drawn) => drawn,
            None => {
                let drawn = Drawn::of(&WildsMap::from_toml(WILDS)?);
                DRAWN.get_or_init(|| Arc::new(drawn))
            }
        };
        Ok(Self {
            drawn: Arc::clone(drawn),
        })
    }

    /// What the map says of island tile `(x, y)`.
    pub(super) fn land(&self, x: i32, y: i32) -> Land {
        Land::ALL[usize::from(self.drawn.land[(y * SIDE + x) as usize])]
    }

    /// How high the land lies at island tile `(x, y)`, between the four points round it.
    pub(super) fn lie(&self, x: i32, y: i32) -> Lie {
        let (px, py) = (x / STEP, y / STEP);
        let (fx, fy) = (x % STEP, y % STEP);
        let at = |x: i32, y: i32| self.drawn.lies[(y * POINTS + x) as usize];
        let around = [
            (at(px, py), (STEP - fx) * (STEP - fy)),
            (at(px + 1, py), fx * (STEP - fy)),
            (at(px, py + 1), (STEP - fx) * fy),
            (at(px + 1, py + 1), fx * fy),
        ];
        let (hill, ease) = around
            .into_iter()
            .fold((0, 0), |(hill, ease), ((h, e), weight)| {
                (hill + i32::from(h) * weight, ease + i32::from(e) * weight)
            });
        Lie {
            hill: hill / (STEP * STEP),
            ease: ease / (STEP * STEP),
        }
    }
}

impl Drawn {
    fn of(map: &WildsMap) -> Self {
        let mut land = vec![Land::Open as u8; (SIDE * SIDE) as usize].into_boxed_slice();
        let mut set = |(x, y): Tile, it: Land| {
            if (0..SIDE).contains(&x) && (0..SIDE).contains(&y) {
                land[(y * SIDE + x) as usize] = it as u8;
            }
        };
        for it in &map.sands {
            fill(&it.outline, |tile| set(tile, Land::Sands));
        }
        for it in &map.mangroves {
            fill(&it.outline, |tile| set(tile, Land::Mangrove));
        }
        for it in &map.basins {
            fill(&it.outline, |tile| set(tile, Land::River));
        }
        for (courses, it) in [
            (&map.reefs, Land::Reef),
            (&map.rivers, Land::River),
            (&map.roads, Land::Road),
        ] {
            for course in courses {
                stroke(course, |tile| set(tile, it));
            }
        }
        let lies = (0..POINTS * POINTS)
            .map(|index| Self::lie_of(map, (index % POINTS * STEP, index / POINTS * STEP)))
            .collect();
        Self { land, lies }
    }

    fn lie_of(map: &WildsMap, tile: Tile) -> (u8, u8) {
        let hill = map.hills.iter().map(|it| {
            let (reach, height) = (i64::from(it.width) / 2, i64::from(it.height));
            // The inner third is flat.
            let slope = reach * 2 / 3;
            (reach - distance_to(&it.line, tile)).clamp(0, slope) * height / slope
        });
        let bank = map
            .rivers
            .iter()
            .map(|it| distance_to(&it.line, tile) - i64::from(it.width) / 2 - 4);
        let shore = map.basins.iter();
        let bank = bank.chain(shore.map(|it| distance_to(&it.outline, tile) - 4));
        let ease = bank.min().unwrap_or(VALLEY).clamp(0, VALLEY) * i64::from(FREE) / VALLEY;
        (hill.max().unwrap_or(0) as u8, ease as u8)
    }
}

/// The line with its corners cut twice over, so that a river or a road bends and does not turn.
fn wind(line: &[Tile]) -> Vec<Tile> {
    let mut line = line.to_vec();
    for _ in 0..2 {
        let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
            return line;
        };
        let mut cut = vec![first];
        for leg in line.windows(2) {
            let ((ax, ay), (bx, by)) = (leg[0], leg[1]);
            cut.push(((3 * ax + bx) / 4, (3 * ay + by) / 4));
            cut.push(((ax + 3 * bx) / 4, (ay + 3 * by) / 4));
        }
        cut.push(last);
        line = cut;
    }
    line
}

/// Distance from `tile` to the nearest point of the line, rounded down.
fn distance_to(line: &[Tile], (x, y): Tile) -> i64 {
    let legs = line.windows(2).map(|leg| {
        let ((ax, ay), (bx, by)) = (leg[0], leg[1]);
        let (dx, dy) = (i64::from(bx - ax), i64::from(by - ay));
        let (px, py) = (i64::from(x - ax), i64::from(y - ay));
        let length = (dx * dx + dy * dy).max(1);
        let along = (px * dx + py * dy).clamp(0, length);
        // Sixteenths of a tile.
        let (ox, oy) = (
            16 * px - 16 * dx * along / length,
            16 * py - 16 * dy * along / length,
        );
        (ox * ox + oy * oy).unsigned_abs().isqrt() as i64 / 16
    });
    legs.min().unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::{self, Body, GroundKind, Place, Places, Shape, WaterKind, WayKind};

    #[test]
    fn the_hills_close_the_plain_and_the_rivers_cut_them() -> Result<(), DataError> {
        let wilds = Wilds::new()?;
        // The top of Casa Amarela, and the plain by the walls.
        assert!(wilds.lie(700, 320).hill >= 40);
        assert_eq!(wilds.lie(1160, 580).hill, 0);
        // On the bank of the Beberibe nothing rises.
        assert_eq!(wilds.land(990, 160), Land::River);
        assert_eq!(wilds.lie(990, 160).ease, 0);
        // The road to Olinda fords it.
        let ford =
            (1200..1260).any(|x| wilds.land(x, 390) == Land::Road && wilds.lie(x, 390).ease == 0);
        assert!(ford);
        Ok(())
    }

    /// `data/places/rafdonia_island.toml` (RFC-0067) is the same land, line by line. When the
    /// island is grown from it, this file and this test go.
    #[test]
    fn the_document_of_the_island_is_the_same_land() -> Result<(), Box<dyn std::error::Error>> {
        let places = Places::embedded()?;
        let island = places.get("rafdonia_island").map(Place::body);
        let Some(Body::Landscape(island)) = island else {
            return Err("no landscape is the island".into());
        };
        assert_eq!(island.size, [SIDE; 2]);
        let band = |shape: &Shape| match shape {
            Shape::Band(it) => Some(it.course()),
            Shape::Patch(_) => None,
        };
        let patch = |shape: &Shape| match shape {
            Shape::Patch(it) => Some(Patch {
                outline: it.clone(),
            }),
            Shape::Band(_) => None,
        };
        let waters = |kind| island.waters.iter().filter(move |it| it.kind == kind);
        let grounds = |kind| island.grounds.iter().filter(move |it| it.kind == kind);
        let hill = |it: &places::Hill| Hill {
            height: it.height,
            width: it.width,
            line: it.line.clone(),
        };
        let mut roads = island.ways.iter().filter(|it| it.kind == WayKind::Road);
        let courses = |all: &mut dyn Iterator<Item = &Shape>| all.filter_map(band).collect();
        let patches = |all: &mut dyn Iterator<Item = &Shape>| all.filter_map(patch).collect();
        let same = WildsMap {
            hills: island.hills.iter().map(hill).collect(),
            rivers: courses(&mut waters(WaterKind::River).map(|it| &it.shape)),
            basins: patches(&mut waters(WaterKind::Basin).map(|it| &it.shape)),
            mangroves: patches(&mut grounds(GroundKind::Mangrove).map(|it| &it.shape)),
            sands: patches(&mut grounds(GroundKind::Sand).map(|it| &it.shape)),
            reefs: courses(&mut grounds(GroundKind::Reef).map(|it| &it.shape)),
            roads: courses(&mut roads.by_ref().map(|it| &it.shape)),
        };
        assert_eq!(same, toml::from_str(WILDS)?);
        // And nothing in the document was left out of the comparison.
        assert_eq!(island.waters.len(), same.rivers.len() + same.basins.len());
        let grounds = same.mangroves.len() + same.sands.len() + same.reefs.len();
        assert_eq!(island.grounds.len(), grounds);
        assert_eq!(island.ways.len(), same.roads.len());
        assert!(island.regions.is_empty() && island.buildings.is_empty());
        Ok(())
    }

    #[test]
    fn a_map_that_makes_no_sense_is_refused() {
        assert!(WildsMap::from_toml(WILDS).is_ok());
        for (from, to, why) in [
            ("height = 34", "height = 340", "no hill"),
            ("width = 170", "width = 60", "no hill"),
            ("[1540, 250]", "[1540, -250]", "no shape"),
            ("[[reefs]]", "[[reef]]", "unknown field"),
        ] {
            let bad = WILDS.replacen(from, to, 1);
            assert_ne!(bad, WILDS, "{from}");
            let Err(err) = WildsMap::from_toml(&bad) else {
                panic!("{to} is let through");
            };
            let err = err.to_string();
            assert!(err.contains(why), "{to}: {err}");
        }
    }
}
