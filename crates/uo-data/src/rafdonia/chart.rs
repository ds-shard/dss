//! `data/rafdonia/chart.toml`: the ground plan of the city, traced over the plan of Recife of 1906
//! (RFC-0040 §4), and the grid it is worked out into.
//!
//! The chart gives outlines and lines in tiles; [`Chart::draw`] fills them in once, in integers,
//! so the same tiles come out everywhere. No seed has a say in it: every island has this city.

use serde::Deserialize;

use super::core::{INNER, SIDE};
use super::{DISTRICT_COUNT, Zone};
use crate::error::DataError;

/// A tile of the walled core, from its north-west corner.
pub(crate) type Tile = (i32, i32);

/// What a tile of a district is set aside for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ward {
    /// Blocks of buildings and gardens.
    Built,
    /// One of the streets of the chart.
    Street,
    /// Wet ground nobody builds on.
    Marsh,
    /// The city's graveyard.
    Graves,
    /// A fort with its ramparts.
    Fort,
}

impl Ward {
    const ALL: [Self; 5] = [
        Self::Built,
        Self::Street,
        Self::Marsh,
        Self::Graves,
        Self::Fort,
    ];
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DistrictOutline {
    center: Tile,
    outline: Vec<Tile>,
}

/// A canal or a street: a line some tiles wide.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Course {
    pub(crate) width: i32,
    pub(crate) line: Vec<Tile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GroundKind {
    Pond,
    Marsh,
    Graves,
    Fort,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroundOutline {
    kind: GroundKind,
    outline: Vec<Tile>,
}

/// Which way a deck runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Along {
    X,
    Y,
}

/// A bridge between two districts, `from` to the west or the north of `to`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Crossing {
    pub(super) from: u8,
    pub(super) to: u8,
    /// A tile over the water it crosses, or close by.
    pub(super) at: Tile,
    pub(super) along: Along,
    pub(super) lanes: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Side {
    North,
    East,
    South,
    West,
}

/// A gate in one side of the wall.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Gate {
    pub(super) side: Side,
    /// The district it opens on.
    pub(super) to: u8,
    /// How far along the side it is.
    pub(super) at: i32,
}

/// The whole file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Chart {
    districts: Vec<DistrictOutline>,
    canals: Vec<Course>,
    pub(super) streets: Vec<Course>,
    grounds: Vec<GroundOutline>,
    pub(super) bridges: Vec<Crossing>,
    pub(super) gates: Vec<Gate>,
}

/// The chart the city is built on.
pub(super) const CHART: &str = include_str!("../../../../data/rafdonia/chart.toml");

impl Chart {
    /// The chart compiled in.
    pub(super) fn embedded() -> Result<Self, DataError> {
        Self::from_toml(CHART)
    }

    /// Parses and checks a chart.
    ///
    /// # Errors
    /// The TOML does not parse, or it names a district there is none of, or something lies off
    /// the core.
    pub(super) fn from_toml(source: &str) -> Result<Self, DataError> {
        let malformed = |what: String| DataError::Malformed {
            what: format!("city chart: {what}"),
        };
        let chart: Self = toml::from_str(source).map_err(|err| malformed(err.to_string()))?;
        chart.validate().map_err(malformed)?;
        Ok(chart)
    }

    fn validate(&self) -> Result<(), String> {
        if self.districts.len() != DISTRICT_COUNT {
            return Err(format!(
                "{} districts, not {DISTRICT_COUNT}",
                self.districts.len()
            ));
        }
        // A little off the core is fine: lines run out under the moat.
        let near =
            |&(x, y): &Tile| (-SIDE..2 * SIDE).contains(&x) && (-SIDE..2 * SIDE).contains(&y);
        let shape = |what: &str, points: &[Tile], least: usize| {
            if points.len() < least || !points.iter().all(near) {
                return Err(format!("{what} {points:?} is no shape on the core"));
            }
            Ok(())
        };
        for it in &self.districts {
            shape("the district", &it.outline, 3)?;
            shape("the centre", &[it.center], 1)?;
        }
        for it in &self.grounds {
            shape("the ground", &it.outline, 3)?;
        }
        for it in self.canals.iter().chain(&self.streets) {
            shape("the line", &it.line, 2)?;
            if !(1..=40).contains(&it.width) {
                return Err(format!("a line {} tiles wide", it.width));
            }
        }
        let known = |id: u8| (1..=DISTRICT_COUNT).contains(&usize::from(id));
        for it in &self.bridges {
            let deck = known(it.from) && known(it.to) && it.from != it.to;
            if !deck || !(1..=9).contains(&it.lanes) || !near(&it.at) {
                return Err(format!("no bridge can be {it:?}"));
            }
        }
        let sides = [Side::North, Side::East, Side::South, Side::West];
        if !self.gates.iter().map(|it| it.side).eq(sides) {
            return Err("the gates are not north, east, south and west".to_string());
        }
        if let Some(it) = self.gates.iter().find(|it| !known(it.to)) {
            return Err(format!("{it:?} opens on no district"));
        }
        Ok(())
    }

    /// The heart of each district.
    pub(super) fn centers(&self) -> [Tile; DISTRICT_COUNT] {
        std::array::from_fn(|index| self.districts[index].center)
    }

    /// Fills the chart in.
    pub(super) fn draw(&self) -> Grid {
        let mut grid = Grid {
            tiles: vec![0; (SIDE * SIDE) as usize].into_boxed_slice(),
        };
        for (id, it) in (1..).zip(&self.districts) {
            fill(&it.outline, |tile| grid.set(tile, id));
        }
        for it in &self.canals {
            stroke(it, |tile| grid.set(tile, 0));
        }
        for it in self.grounds.iter().filter(|it| it.kind == GroundKind::Pond) {
            fill(&it.outline, |tile| grid.set(tile, 0));
        }
        grid.sink_islets(&self.centers());
        for it in &self.streets {
            stroke(it, |tile| grid.set_ward(tile, Ward::Street));
        }
        for it in &self.grounds {
            let ward = match it.kind {
                GroundKind::Pond => continue,
                GroundKind::Marsh => Ward::Marsh,
                GroundKind::Graves => Ward::Graves,
                GroundKind::Fort => Ward::Fort,
            };
            fill(&it.outline, |tile| {
                // A street goes through a marsh, and ends at a fort.
                if ward == Ward::Fort || grid.ward(tile) == Ward::Built {
                    grid.set_ward(tile, ward);
                }
            });
        }
        grid
    }
}

/// The chart, tile by tile: the district in the low four bits, 0 for water, and its [`Ward`] in
/// the three above them.
#[derive(Debug, Clone)]
pub(super) struct Grid {
    tiles: Box<[u8]>,
}

const DISTRICT_BITS: u8 = 0x0F;
const WARD_SHIFT: u8 = 4;

impl Grid {
    fn index((x, y): Tile) -> Option<usize> {
        let inside = (INNER..SIDE - INNER).contains(&x) && (INNER..SIDE - INNER).contains(&y);
        inside.then_some((y * SIDE + x) as usize)
    }

    fn get(&self, tile: Tile) -> u8 {
        Self::index(tile).map_or(0, |index| self.tiles[index])
    }

    fn set(&mut self, tile: Tile, value: u8) {
        if let Some(index) = Self::index(tile) {
            self.tiles[index] = value;
        }
    }

    /// Sets land aside; water stays water.
    fn set_ward(&mut self, tile: Tile, ward: Ward) {
        let id = self.get(tile) & DISTRICT_BITS;
        if id != 0 {
            self.set(tile, id | (ward as u8) << WARD_SHIFT);
        }
    }

    /// The district or the water at a tile inside the moat.
    pub(super) fn zone(&self, tile: Tile) -> Zone {
        match self.get(tile) & DISTRICT_BITS {
            0 => Zone::Canal,
            id => Zone::District(id),
        }
    }

    pub(super) fn ward(&self, tile: Tile) -> Ward {
        Ward::ALL[usize::from(self.get(tile) >> WARD_SHIFT)]
    }

    /// Puts under water whatever a canal or the moat cut off from the heart of its district.
    fn sink_islets(&mut self, centers: &[Tile]) {
        const JOINED: u8 = 0x80;
        for (id, &center) in (1..).zip(centers) {
            let mut queue = vec![center];
            while let Some((x, y)) = queue.pop() {
                if self.get((x, y)) == id {
                    self.set((x, y), id | JOINED);
                    queue.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
                }
            }
        }
        for tile in &mut self.tiles {
            *tile = if *tile & JOINED == 0 {
                0
            } else {
                *tile ^ JOINED
            };
        }
    }
}

/// Every tile whose middle lies in the outline.
pub(crate) fn fill(outline: &[Tile], mut set: impl FnMut(Tile)) {
    let rows = outline.iter().map(|&(_, y)| y);
    let (Some(first), Some(last)) = (rows.clone().min(), rows.max()) else {
        return;
    };
    let mut crossings: Vec<i32> = Vec::new();
    for y in first..=last {
        crossings.clear();
        let next = outline.iter().cycle().skip(1);
        for (&(x0, y0), &(x1, y1)) in outline.iter().zip(next) {
            // Half open, so that a corner between two sides counts once.
            if (y0 <= y) != (y1 <= y) {
                crossings.push(x0 + ((y - y0) * (x1 - x0)).div_euclid(y1 - y0));
            }
        }
        crossings.sort_unstable();
        for &[into, out] in crossings.as_chunks().0 {
            for x in into + 1..=out {
                set((x, y));
            }
        }
    }
}

/// Every tile within half the width of the line.
pub(crate) fn stroke(course: &Course, mut set: impl FnMut(Tile)) {
    let width = i64::from(course.width);
    for leg in course.line.windows(2) {
        let ((ax, ay), (bx, by)) = (leg[0], leg[1]);
        let reach = course.width / 2 + 1;
        let (dx, dy) = (i64::from(bx - ax), i64::from(by - ay));
        let length = dx * dx + dy * dy;
        for y in ay.min(by) - reach..=ay.max(by) + reach {
            for x in ax.min(bx) - reach..=ax.max(bx) + reach {
                let (px, py) = (i64::from(x - ax), i64::from(y - ay));
                let along = px * dx + py * dy;
                // Four times the squared distance, times the squared length on the leg itself.
                let near = if along <= 0 || length == 0 {
                    4 * (px * px + py * py) <= width * width
                } else if along >= length {
                    let (qx, qy) = (px - dx, py - dy);
                    4 * (qx * qx + qy * qy) <= width * width
                } else {
                    let across = px * dy - py * dx;
                    4 * across * across <= width * width * length
                };
                if near {
                    set((x, y));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_fill_in_tile_by_tile() {
        let mut square = Vec::new();
        fill(&[(2, 2), (6, 2), (6, 5), (2, 5)], |tile| square.push(tile));
        assert_eq!(square.len(), 12, "{square:?}");
        let mut line = Vec::new();
        let course = Course {
            width: 3,
            line: vec![(0, 0), (10, 0)],
        };
        stroke(&course, |tile| line.push(tile));
        assert!((0..=10).all(|x| (-1..=1).all(|y| line.contains(&(x, y)))));
        assert!(!line.iter().any(|&(_, y)| y.abs() > 1), "{line:?}");
    }

    #[test]
    fn a_chart_that_makes_no_sense_is_refused() {
        assert!(Chart::from_toml(CHART).is_ok());
        for (from, to, why) in [
            ("center = [", "centre = [", "unknown field"),
            ("side = \"east\"", "side = \"north\"", "the gates"),
            ("from = 4\n", "from = 14\n", "no bridge"),
            ("width = 4\n", "width = 0\n", "0 tiles wide"),
            ("center = [", "center = [9", "no shape"),
        ] {
            let bad = CHART.replacen(from, to, 1);
            assert_ne!(bad, CHART, "{from}");
            let Err(err) = Chart::from_toml(&bad) else {
                panic!("{to} is let through");
            };
            let err = err.to_string();
            assert!(err.contains(why), "{to}: {err}");
        }
    }
}
