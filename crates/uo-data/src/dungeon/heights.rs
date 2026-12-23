//! Floor heights where tunnels meet: no two tiles side by side differ by more than a step.
//!
//! Each tunnel ramps evenly between its own two rooms and knows nothing of the others, so two
//! of them can cross at heights a step cannot climb (#252). [`level_tunnels`] raises the lower
//! floor into a ramp up to the higher one. Rooms never move, and a floor without such a
//! crossing is left exactly as it was drawn.

use std::collections::{BTreeMap, BinaryHeap};

use super::manifest::SpaceSpec;
use super::synth::{CarvedRect, CellSample, RectKind, doorway_range, sample_from_rects};
use crate::physics::MAX_STEP_HEIGHT;

/// A tile of the floor: `(x, y)`.
pub(super) type Tile = (u16, u16);

/// Lower than any floor, with room to spare for sums.
const BOTTOMLESS: i32 = i32::MIN / 2;

/// The fewest steps any cycle's corridor of `width` may take from `a` to `b`: across the gap,
/// and sideways between the two doorways when they are at their nearest.
pub(super) fn fewest_steps(a: &SpaceSpec, b: &SpaceSpec, width: u8) -> u16 {
    let apart = |(a_lo, a_hi): (u16, u16), (b_lo, b_hi): (u16, u16)| {
        b_lo.saturating_sub(a_hi).max(a_lo.saturating_sub(b_hi))
    };
    let side_x = |s: &SpaceSpec| (s.x, s.x + s.width - 1);
    let side_y = |s: &SpaceSpec| (s.y, s.y + s.height - 1);
    let doorways = |(lo, hi): (u16, u16)| doorway_range(lo, hi, width);
    let (gap_x, gap_y) = (apart(side_x(a), side_x(b)), apart(side_y(a), side_y(b)));
    // `pick_endpoints` leaves a room sideways whenever it can.
    let (across, sideways) = if gap_x > 0 {
        (gap_x, apart(doorways(side_y(a)), doorways(side_y(b))))
    } else {
        (gap_y, apart(doorways(side_x(a)), doorways(side_x(b))))
    };
    // A wide corridor cuts its own corner. Rooms that overlap still have a step between them.
    let sideways = sideways.saturating_sub(u16::from(width) - 1);
    if across == 0 { 1 } else { across + sideways }
}

/// Two rooms that tunnels bring too close together for the height between them.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct TooSteep {
    /// A carved walk from the higher room to the lower one, both ends included, and none between
    /// those two tiles is shorter.
    pub(super) walk: Vec<Tile>,
}

/// The tunnel tiles that must lie at another height than the one they were drawn at.
///
/// Rubble counts as floor: a collapsed tunnel is walked once somebody clears it.
pub(super) fn level_tunnels(rects: &[CarvedRect]) -> Result<BTreeMap<Tile, i8>, TooSteep> {
    let ends = || {
        rects
            .iter()
            .flat_map(|r| [i32::from(r.z0), i32::from(r.z1)])
    };
    let span = ends().max().unwrap_or(0) - ends().min().unwrap_or(0);
    if span <= MAX_STEP_HEIGHT {
        return Ok(BTreeMap::new());
    }

    let mut floor = Floor::default();
    for rect in rects {
        for y in rect.y0..=rect.y1 {
            for x in rect.x0..=rect.x1 {
                if let Some(cell) = sample_from_rects(rects, x, y) {
                    floor.cells.insert((x, y), cell);
                }
            }
        }
    }
    let drawn = floor.heights(|cell| i32::from(cell.z));
    if floor.steps_too_high(&drawn).is_empty() {
        return Ok(BTreeMap::new());
    }

    // How high a tunnel may lie and still come down to every room in time. Upside down, that
    // is the same question as raising floors, asked of the rooms alone.
    let mut ceiling = floor.heights(|cell| match cell.kind {
        RectKind::AnchorFloor => -i32::from(cell.z),
        _ => BOTTOMLESS,
    });
    floor.raise(&mut ceiling);
    if let Some(walk) = floor.walk_too_short(&ceiling) {
        return Err(TooSteep { walk });
    }

    let mut levelled = drawn.clone();
    for (tile, z) in &mut levelled {
        *z = (*z).min(-ceiling[tile]);
    }
    floor.raise(&mut levelled);
    levelled.retain(|tile, z| drawn[tile] != *z);
    Ok(levelled.into_iter().map(|(t, z)| (t, z as i8)).collect())
}

/// Every carved tile of a floor.
#[derive(Default)]
struct Floor {
    cells: BTreeMap<Tile, CellSample>,
}

impl Floor {
    fn heights(&self, of: impl Fn(&CellSample) -> i32) -> BTreeMap<Tile, i32> {
        self.cells.iter().map(|(&t, cell)| (t, of(cell))).collect()
    }

    fn is_room(&self, tile: Tile) -> bool {
        self.cells[&tile].kind == RectKind::AnchorFloor
    }

    /// The tiles a step away. Between two rooms there is no tunnel to ramp, so a room is never
    /// the neighbour of another.
    fn beside(&self, (x, y): Tile) -> impl Iterator<Item = Tile> {
        [
            (x, y.wrapping_sub(1)),
            (x.wrapping_add(1), y),
            (x, y.wrapping_add(1)),
            (x.wrapping_sub(1), y),
        ]
        .into_iter()
        .filter(move |next| {
            self.cells.contains_key(next) && !(self.is_room((x, y)) && self.is_room(*next))
        })
    }

    /// The tiles that lie more than a step above one beside them.
    fn steps_too_high(&self, heights: &BTreeMap<Tile, i32>) -> Vec<(i32, Tile)> {
        heights
            .iter()
            .filter(|&(&tile, &z)| {
                self.beside(tile)
                    .any(|next| heights[&next] < z - MAX_STEP_HEIGHT)
            })
            .map(|(&tile, &z)| (z, tile))
            .collect()
    }

    /// Raises every tile that lies more than a step below one beside it, just enough. The
    /// answer is the same whatever the order: the lowest floor that is walkable and nowhere
    /// below `heights`.
    fn raise(&self, heights: &mut BTreeMap<Tile, i32>) {
        let mut highest_first = BinaryHeap::from(self.steps_too_high(heights));
        while let Some((z, tile)) = highest_first.pop() {
            let least = z - MAX_STEP_HEIGHT;
            for next in self.beside(tile) {
                if heights[&next] < least {
                    heights.insert(next, least);
                    highest_first.push((least, next));
                }
            }
        }
    }

    /// Whether some room lies above `ceiling` (upside down, and raised): the walk from it back
    /// along the tiles that held the ceiling down, to the room that lies too low.
    fn walk_too_short(&self, ceiling: &BTreeMap<Tile, i32>) -> Option<Vec<Tile>> {
        let own = |tile: Tile| -i32::from(self.cells[&tile].z);
        let mut at = *ceiling
            .iter()
            .find(|&(&tile, &z)| self.is_room(tile) && z != own(tile))?
            .0;
        let mut walk = vec![at];
        while !self.is_room(at) || ceiling[&at] != own(at) {
            let before = ceiling[&at] + MAX_STEP_HEIGHT;
            at = self.beside(at).find(|next| ceiling[next] == before)?;
            walk.push(at);
        }
        Some(walk)
    }
}
