//! Building documents (RFC-0067 §3): a drawing a storey, a letter a tile.
//!
//! The letters and what makes a drawing sound are `rafdonia/city/drawn.rs`'s. Here are the two
//! signs it does not know, `=` for a window and `/` for an arch. A drawing has no blank in it and
//! every storey is as big as the ground floor, so each stands on the one below; how far a floor
//! may go with nothing under it will be the table of materials' to say (RFC-0067 §4).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Fault, Head};
use crate::rafdonia::{BuildingKind, RoomUse, check_drawing};

const WINDOW: char = '=';
const ARCH: char = '/';
const LOCKED_DOOR: char = 'L';
const BARRICADE: char = 'B';
const SIGN: char = 'S';
/// What stands on the line between two spaces: wall, door, window, arch, locked/barricaded door, sign.
const ON_THE_LINE: [char; 7] = ['#', '+', WINDOW, ARCH, LOCKED_DOOR, BARRICADE, SIGN];
/// What is past the edge of a plan.
const OUTDOORS: char = ' ';

/// The whole document.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    document: Head,
    building: Make,
    storeys: Vec<Storey>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Make {
    #[serde(rename = "use")]
    usage: BuildingKind,
    walls: String,
    inner_walls: Option<String>,
    roof: String,
}

/// One storey: always 20 of Z.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storey {
    /// What each space is for, by the number it has in the plan.
    pub spaces: BTreeMap<String, RoomUse>,
    /// A line a row, with no spaces round it.
    #[serde(deserialize_with = "rows")]
    pub plan: String,
    /// The spaces with no roof, or that are a porch.
    #[serde(default)]
    pub open_air: Vec<u32>,
}

/// A building, whichever place it is put in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Building {
    /// What it is.
    pub usage: BuildingKind,
    /// What its walls are of.
    pub walls: String,
    /// What the walls between its spaces are of, when not of the same.
    pub inner_walls: Option<String>,
    /// What it is roofed with.
    pub roof: String,
    /// From the ground up.
    pub storeys: Vec<Storey>,
}

/// A plan without the blank lines and the indentation it was written with.
fn rows<'de, D: serde::Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let plan = String::deserialize(from)?;
    let rows: Vec<&str> = plan.trim().lines().map(str::trim).collect();
    Ok(rows.join("\n"))
}

impl File {
    pub(super) fn checked(self) -> Result<Building, Fault> {
        let make = self.building;
        let building = Building {
            usage: make.usage,
            walls: make.walls,
            inner_walls: make.inner_walls,
            roof: make.roof,
            storeys: self.storeys,
        };
        building.check()?;
        Ok(building)
    }
}

impl Storey {
    /// The plan with only the letters of `city.toml`: windows and signs are wall; arches, locked
    /// doors and barricades are doorways.
    pub(crate) fn plain(&self) -> String {
        self.plan
            .replace([WINDOW, SIGN], "#")
            .replace([ARCH, LOCKED_DOOR, BARRICADE], "+")
    }

    fn grid(&self) -> Vec<Vec<char>> {
        self.plan.lines().map(|it| it.chars().collect()).collect()
    }
}

impl Building {
    /// Tiles along its front and from its front to its back, walls included.
    #[must_use]
    pub fn size(&self) -> [i32; 2] {
        let rows = self.storeys.first().map(Storey::grid).unwrap_or_default();
        [rows.first().map_or(0, Vec::len) as i32, rows.len() as i32]
    }

    fn check(&self) -> Result<(), Fault> {
        for (nth, storey) in self.storeys.iter().enumerate() {
            let mut rows = (0..).zip(storey.plan.lines());
            let blank = rows.find_map(|(y, row): (usize, _)| Some((row.find(OUTDOORS)?, y)));
            if let Some(tile) = blank {
                let why = format!("nothing is drawn at {tile:?}");
                return Err(Fault::new(format!("storey {nth}"), why));
            }
        }
        check_drawing(self).map_err(|why| Fault::new("the drawing", why))?;
        for (nth, storey) in self.storeys.iter().enumerate() {
            let wrong = |why: String| Err(Fault::new(format!("storey {nth}"), why));
            for space in &storey.open_air {
                if !storey.spaces.contains_key(&space.to_string()) {
                    return wrong(format!(
                        "space {space} is open to the air, and there is none"
                    ));
                }
            }
            let grid = storey.grid();
            for (y, row) in grid.iter().enumerate() {
                let windows = row.iter().enumerate().filter(|it| *it.1 == WINDOW);
                for (x, _) in windows {
                    if !looks_through(&grid, x, y) {
                        return wrong(format!("the window at {:?} has a wall before it", (x, y)));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Whether the wall at `(x, y)` runs on to both sides and has a space, or a space and outdoors,
/// before and behind it.
fn looks_through(grid: &[Vec<char>], x: usize, y: usize) -> bool {
    let at = |x: Option<usize>, y: Option<usize>| {
        let row = y.and_then(|y| grid.get(y));
        let letter = row.zip(x).and_then(|(row, x)| row.get(x));
        letter.copied().unwrap_or(OUTDOORS)
    };
    let across = [at(x.checked_sub(1), Some(y)), at(Some(x + 1), Some(y))];
    let along = [at(Some(x), y.checked_sub(1)), at(Some(x), Some(y + 1))];
    let wall = |ends: [char; 2]| ends.iter().all(|it| ON_THE_LINE.contains(it));
    let clear = |ends: [char; 2]| {
        ends.iter().all(|it| !ON_THE_LINE.contains(it)) && ends.iter().any(|&it| it != OUTDOORS)
    };
    (wall(across) && clear(along)) || (wall(along) && clear(across))
}
