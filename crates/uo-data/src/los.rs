//! Symmetric 3D line of sight (UOnyx `world_has_line_of_sight`, POL ordering).

use std::collections::BTreeMap;
use std::sync::Arc;

use uo_types::{Facet, Point3D};

use crate::client::ClientData;
use crate::error::DataError;
use crate::matter::MatterBlock;
use crate::terrain::BlockPos;

/// Height of a mobile's eyes above the Z it stands on.
pub const EYE_HEIGHT: i32 = 16;
/// Largest X or Y distance at which line of sight is ever granted (provisory 2x vision range).
pub const MAX_LOS_RANGE: i32 = 40;

/// A sight point: tile X, tile Y and an unclamped Z.
pub type SightPoint = (u16, u16, i32);

/// The blocks of the map that the lines from or to one place went through, for the next of them:
/// they go through the same ones. An edit of the map after a block was read goes unseen, so
/// whoever keeps one lets go of it before anything can change.
#[derive(Debug, Default)]
pub struct SeenBlocks(BTreeMap<(u8, BlockPos), Arc<MatterBlock>>);

impl SeenBlocks {
    /// The block at `pos` of `facet`: by what `read` says, unless it is known.
    pub(crate) fn block(
        &mut self,
        facet: Facet,
        pos: BlockPos,
        read: impl FnOnce() -> Result<Arc<MatterBlock>, DataError>,
    ) -> Result<Arc<MatterBlock>, DataError> {
        if let Some(known) = self.0.get(&(facet.id(), pos)) {
            return Ok(Arc::clone(known));
        }
        let block = read()?;
        self.0.insert((facet.id(), pos), Arc::clone(&block));
        Ok(block)
    }
}

/// The point of a mobile's eyes that stands at `at`.
fn eyes(at: Point3D) -> SightPoint {
    (at.x, at.y, i32::from(at.z) + EYE_HEIGHT)
}

impl ClientData {
    /// Whether two mobiles standing at `a` and `b` see each other (eye to eye).
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds tile, or malformed data.
    pub fn mobiles_see(&self, facet: Facet, a: Point3D, b: Point3D) -> Result<bool, DataError> {
        self.line_of_sight(facet, eyes(a), eyes(b))
    }

    /// [`Self::mobiles_see`] for one of many lines asked while the map stands still: each block
    /// that several go through is read once, and kept in `seen`.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds tile, or malformed data.
    pub fn mobiles_see_among(
        &self,
        seen: &mut SeenBlocks,
        facet: Facet,
        a: Point3D,
        b: Point3D,
    ) -> Result<bool, DataError> {
        self.line(facet, eyes(a), eyes(b), Some(seen))
    }

    /// Whether the straight 3D line between two sight points is clear.
    ///
    /// The line is walked with a 3D Bresenham from the endpoint with the smaller `y` (then
    /// smaller `z`), so `a → b` and `b → a` always agree. Endpoints never block; every other
    /// point is blocked by land above it or by a sight-blocking static spanning its Z.
    ///
    /// The map is asked for a block once, when the line comes into it, and not for every tile: in a
    /// crowd this is most of what sight costs (issue #621).
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds tile, or malformed data.
    pub fn line_of_sight(
        &self,
        facet: Facet,
        a: SightPoint,
        b: SightPoint,
    ) -> Result<bool, DataError> {
        self.line(facet, a, b, None)
    }

    /// [`Self::line_of_sight`], with the blocks other lines went through in `seen`.
    fn line(
        &self,
        facet: Facet,
        a: SightPoint,
        b: SightPoint,
        mut seen: Option<&mut SeenBlocks>,
    ) -> Result<bool, DataError> {
        let (ax, ay, az) = (i32::from(a.0), i32::from(a.1), a.2);
        let (bx, by, bz) = (i32::from(b.0), i32::from(b.1), b.2);
        if (ax - bx).abs() > MAX_LOS_RANGE || (ay - by).abs() > MAX_LOS_RANGE {
            return Ok(false);
        }
        let (start, end) = if ay > by || (ay == by && az > bz) {
            ((bx, by, bz), (ax, ay, az))
        } else {
            ((ax, ay, az), (bx, by, bz))
        };
        let mut block = None;
        for (x, y, z) in bresenham_3d(start, end) {
            if (x, y, z) == (ax, ay, az) || (x, y, z) == (bx, by, bz) {
                continue;
            }
            // Coordinates on the segment between two in-map tiles stay in u16 range.
            let (x, y) = (x as u16, y as u16);
            if self.sight_blocked_at(facet, x, y, z, &mut block, seen.as_deref_mut())? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Every point of the 3D Bresenham line from `start` to `end`, both included.
pub(crate) fn bresenham_3d(start: (i32, i32, i32), end: (i32, i32, i32)) -> Vec<(i32, i32, i32)> {
    let (mut x, mut y, mut z) = start;
    let (dx, dy, dz) = (end.0 - x, end.1 - y, end.2 - z);
    let (ax, ay, az) = (dx.abs() * 2, dy.abs() * 2, dz.abs() * 2);
    let (sx, sy, sz) = (dx.signum(), dy.signum(), dz.signum());
    // One point for each step along the longest way, and the first.
    let steps = dx.abs().max(dy.abs()).max(dz.abs());
    let mut points = Vec::with_capacity(steps as usize + 1);
    if ax >= ay && ax >= az {
        let (mut e1, mut e2) = (ay - ax / 2, az - ax / 2);
        loop {
            points.push((x, y, z));
            if x == end.0 {
                break;
            }
            if e1 >= 0 {
                y += sy;
                e1 -= ax;
            }
            if e2 >= 0 {
                z += sz;
                e2 -= ax;
            }
            x += sx;
            e1 += ay;
            e2 += az;
        }
    } else if ay >= ax && ay >= az {
        let (mut e1, mut e2) = (ax - ay / 2, az - ay / 2);
        loop {
            points.push((x, y, z));
            if y == end.1 {
                break;
            }
            if e1 >= 0 {
                x += sx;
                e1 -= ay;
            }
            if e2 >= 0 {
                z += sz;
                e2 -= ay;
            }
            y += sy;
            e1 += ax;
            e2 += az;
        }
    } else {
        let (mut e1, mut e2) = (ax - az / 2, ay - az / 2);
        loop {
            points.push((x, y, z));
            if z == end.2 {
                break;
            }
            if e1 >= 0 {
                x += sx;
                e1 -= az;
            }
            if e2 >= 0 {
                y += sy;
                e2 -= az;
            }
            z += sz;
            e1 += ax;
            e2 += ay;
        }
    }
    points
}

#[cfg(test)]
mod tests;
