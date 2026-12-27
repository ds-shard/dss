//! The walled core: thirteen districts on islands cut by rivers and canals, after the plan of
//! Recife of 1906 (a flat city of rivers, canals and bridges).
//!
//! What each district covers is the chart's to say ([`super::chart`]), so it is the same on every
//! island; the seed only has a say in what stands there. Every border between two districts is
//! water, a moat runs inside the wall all round, and bridges are planned once, when the
//! generator is built (see [`super::RafdoniaTerrain::new`]), so every tile query stays a pure
//! function.

use std::sync::{Arc, OnceLock};

use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS};

use super::Zone;
use super::chart::{Chart, Grid, Ward};

/// Side of the walled core, in tiles.
pub(super) const SIDE: i32 = 1200;
/// Thickness of the city wall on the outer edge of the core.
pub(super) const WALL_THICKNESS: i32 = 2;
/// Width of the moat inside the wall.
const MOAT_WIDTH: i32 = 12;
/// Districts start this far inside the core edge.
pub(super) const INNER: i32 = WALL_THICKNESS + MOAT_WIDTH;

/// The city's ground plan. Every island of a process shares the one there is.
#[derive(Debug, Clone)]
pub(super) struct Core {
    drawn: Arc<(Chart, Grid)>,
}

impl Core {
    /// The ground plan, filled in the first time it is asked for.
    pub(super) fn new() -> Result<Self, DataError> {
        static DRAWN: OnceLock<Arc<(Chart, Grid)>> = OnceLock::new();
        let drawn = match DRAWN.get() {
            Some(drawn) => drawn,
            None => {
                let chart = Chart::embedded()?;
                let grid = chart.draw();
                DRAWN.get_or_init(|| Arc::new((chart, grid)))
            }
        };
        Ok(Self {
            drawn: Arc::clone(drawn),
        })
    }

    /// The chart it was drawn from.
    pub(super) fn chart(&self) -> &Chart {
        &self.drawn.0
    }

    /// The heart of district `id` (1-based), core coordinates.
    pub(super) fn center_of(&self, id: u8) -> (i32, i32) {
        self.chart().centers()[usize::from(id - 1)]
    }

    /// What lies at core tile `(x, y)` (`0..SIDE` on both axes), bridges aside.
    pub(super) fn zone(&self, x: i32, y: i32) -> Zone {
        if on_wall(x, y) {
            Zone::Wall
        } else {
            self.drawn.1.zone((x, y))
        }
    }

    /// What the chart sets core tile `(x, y)` aside for.
    pub(super) fn ward(&self, x: i32, y: i32) -> Ward {
        self.drawn.1.ward((x, y))
    }

    /// [`Self::zone`] of every tile of the 8x8 block whose north-west tile is core `(x, y)`,
    /// in cell order.
    pub(super) fn block_zones(&self, x: i32, y: i32) -> [Zone; LAND_CELLS] {
        let side = LAND_BLOCK_SIDE as i32;
        std::array::from_fn(|cell| self.zone(x + cell as i32 % side, y + cell as i32 / side))
    }
}

/// Whether core tile `(x, y)` is part of the city wall.
pub(super) fn on_wall(x: i32, y: i32) -> bool {
    edge(x, y) < WALL_THICKNESS
}

/// Tiles between core tile `(x, y)` and the outer edge of the core.
fn edge(x: i32, y: i32) -> i32 {
    x.min(y).min(SIDE - 1 - x).min(SIDE - 1 - y)
}

/// Euclidean distance, rounded down.
pub(super) fn distance(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    (dx * dx + dy * dy).unsigned_abs().isqrt() as i64
}
