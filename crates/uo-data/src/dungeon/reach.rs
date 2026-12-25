//! What a carved floor is checked for: every tile that a walk from the hub reaches, and the sight
//! inside each room.

use std::collections::{BTreeMap, VecDeque};

use super::carving::{
    CarvedRect, CellSample, at_levelled_height, sample_from_rects, sample_from_refs,
};
use super::heights::Tile;
use super::manifest::SpaceSpec;
use super::synth::{SynthError, space_center};
use crate::los::{EYE_HEIGHT, MAX_LOS_RANGE, bresenham_3d};
use crate::physics::MAX_STEP_HEIGHT;

/// Compact bitset over a `width × height` grid.
pub(super) struct BitGrid {
    pub(super) width: usize,
    words: Vec<u64>,
}

impl BitGrid {
    pub(super) fn new(width: usize, height: usize) -> Self {
        let bits = width * height;
        Self {
            width,
            words: vec![0; bits.div_ceil(64)],
        }
    }

    pub(super) fn insert(&mut self, x: u16, y: u16) -> bool {
        let idx = y as usize * self.width + x as usize;
        let word = idx / 64;
        let mask = 1u64 << (idx % 64);
        if self.words[word] & mask != 0 {
            return false;
        }
        self.words[word] |= mask;
        true
    }

    pub(super) fn contains(&self, x: u16, y: u16) -> bool {
        let idx = y as usize * self.width + x as usize;
        (self.words[idx / 64] & (1u64 << (idx % 64))) != 0
    }
}

/// Tiles per side of a [`RectIndex`] cell.
const RECT_INDEX_CELL: usize = 64;

/// The carved rects that touch each 64×64-tile cell, in carving order, so sampling a tile reads
/// a handful of rects instead of the whole floor's. Same answers as [`sample_from_rects`].
pub(super) struct RectIndex<'a> {
    pub(super) columns: usize,
    pub(super) cells: Vec<Vec<&'a CarvedRect>>,
}

impl<'a> RectIndex<'a> {
    pub(super) fn new(rects: &'a [CarvedRect], width: u16, height: u16) -> Self {
        let columns = usize::from(width).div_ceil(RECT_INDEX_CELL);
        let rows = usize::from(height).div_ceil(RECT_INDEX_CELL);
        let mut cells = vec![Vec::new(); columns * rows];
        for rect in rects {
            let last_column = (usize::from(rect.x1) / RECT_INDEX_CELL).min(columns - 1);
            let last_row = (usize::from(rect.y1) / RECT_INDEX_CELL).min(rows - 1);
            for row in usize::from(rect.y0) / RECT_INDEX_CELL..=last_row {
                for column in usize::from(rect.x0) / RECT_INDEX_CELL..=last_column {
                    cells[row * columns + column].push(rect);
                }
            }
        }
        Self { columns, cells }
    }

    /// Samples a tile inside the floor.
    pub(super) fn sample(&self, x: u16, y: u16) -> Option<CellSample> {
        let cell =
            usize::from(y) / RECT_INDEX_CELL * self.columns + usize::from(x) / RECT_INDEX_CELL;
        sample_from_refs(&self.cells[cell], x, y)
    }
}

/// The floor a giant, who fits no narrow passage (RFC-0041 §1), walks to from `start`: the rects
/// that reach each other with no such passage between. No tile is walked: [`bfs_walkable`]
/// refuses a floor with a step too high.
pub(super) fn giants_floor(rects: &[CarvedRect], start: (u16, u16)) -> Vec<&CarvedRect> {
    let fits = |rect: &&CarvedRect| rect.kind.is_walkable() && !rect.is_narrow;
    let (mut reached, mut others): (Vec<&CarvedRect>, Vec<&CarvedRect>) = rects
        .iter()
        .filter(fits)
        .partition(|rect| rect.contains(start.0, start.1));
    let mut next = 0;
    while let Some(&from) = reached.get(next) {
        let (joined, apart): (Vec<&CarvedRect>, Vec<&CarvedRect>) =
            others.into_iter().partition(|rect| from.touches(rect));
        reached.extend(joined);
        others = apart;
        next += 1;
    }
    reached
}

/// Runs 4-connected BFS over walkable carved tiles starting at `start`, enforcing
/// `|z_next - z_cur| <= MAX_STEP_HEIGHT` on every transition.
///
/// Returns `(visited, first_unwalkable_step)` so callers can detect steep cliff ramps.
pub(super) fn bfs_walkable(
    rects: &[CarvedRect],
    levelled: &BTreeMap<Tile, i8>,
    width: u16,
    height: u16,
    start: (u16, u16),
) -> (BitGrid, Option<SynthError>) {
    let index = RectIndex::new(rects, width, height);
    let mut visited = BitGrid::new(usize::from(width), usize::from(height));
    let sample = |x, y| {
        index
            .sample(x, y)
            .map(|cell| at_levelled_height(cell, levelled, (x, y)))
    };
    let Some(start_cell) = sample(start.0, start.1) else {
        return (visited, None);
    };
    if !start_cell.kind.is_walkable() {
        return (visited, None);
    }

    let mut queue = VecDeque::new();
    visited.insert(start.0, start.1);
    queue.push_back((start.0, start.1, start_cell.z));
    let mut step_err: Option<SynthError> = None;

    const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    while let Some((x, y, z)) = queue.pop_front() {
        for (dx, dy) in DIRS {
            let nx = i32::from(x) + dx;
            let ny = i32::from(y) + dy;
            if nx < 0 || ny < 0 || nx >= i32::from(width) || ny >= i32::from(height) {
                continue;
            }
            let (nx, ny) = (nx as u16, ny as u16);
            if visited.contains(nx, ny) {
                continue;
            }
            let Some(next) = sample(nx, ny) else {
                continue;
            };
            if !next.kind.is_walkable() {
                continue;
            }
            if (i32::from(next.z) - i32::from(z)).abs() > MAX_STEP_HEIGHT {
                if step_err.is_none() {
                    step_err = Some(SynthError::UnwalkableStep {
                        from_x: x,
                        from_y: y,
                        from_z: z,
                        to_x: nx,
                        to_y: ny,
                        to_z: next.z,
                        reason: "elevation delta exceeds MAX_STEP_HEIGHT",
                    });
                }
                continue;
            }
            visited.insert(nx, ny);
            queue.push_back((nx, ny, next.z));
        }
    }
    (visited, step_err)
}

/// Validates interior line-of-sight inside every anchor space using `los::bresenham_3d`.
pub(super) fn validate_anchor_los(
    spaces: &BTreeMap<String, SpaceSpec>,
    rects: &[CarvedRect],
) -> Result<(), SynthError> {
    for (name, space) in spaces {
        let (cx, cy) = space_center(space);
        let eye_z = i32::from(space.z) + EYE_HEIGHT;
        let dx = (space.width / 4).min(MAX_LOS_RANGE as u16);
        let dy = (space.height / 4).min(MAX_LOS_RANGE as u16);

        let targets = [
            (cx.saturating_add(dx), cy),
            (cx.saturating_sub(dx), cy),
            (cx, cy.saturating_add(dy)),
            (cx, cy.saturating_sub(dy)),
        ];

        for (tx, ty) in targets {
            if (tx, ty) == (cx, cy) {
                continue;
            }
            let (start, end) = if cy > ty {
                (
                    (i32::from(tx), i32::from(ty), eye_z),
                    (i32::from(cx), i32::from(cy), eye_z),
                )
            } else {
                (
                    (i32::from(cx), i32::from(cy), eye_z),
                    (i32::from(tx), i32::from(ty), eye_z),
                )
            };
            for (px, py, pz) in bresenham_3d(start, end) {
                if (px == i32::from(cx) && py == i32::from(cy))
                    || (px == i32::from(tx) && py == i32::from(ty))
                {
                    continue;
                }
                let blocked = match sample_from_rects(rects, px as u16, py as u16) {
                    None => true,
                    Some(cell) => !cell.kind.is_walkable() || i32::from(cell.z) > pz,
                };
                if blocked {
                    return Err(SynthError::BlockedAnchorSight {
                        space: name.clone(),
                        ax: cx,
                        ay: cy,
                        az: space.z,
                        bx: tx,
                        by: ty,
                        bz: space.z,
                    });
                }
            }
        }
    }
    Ok(())
}
