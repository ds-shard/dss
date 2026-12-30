//! The block-granular terrain seam: anything that can produce land and static blocks.
//!
//! Classic `map{N}.mul` / UOP files, procedural generators ([`crate::FractalTerrain`]) and
//! overlays ([`crate::TerrainOverlay`]) all implement [`TerrainSource`]. [`crate::ClientData`]
//! mounts one source per facet and puts its own block caches in front of it, and the offline
//! writers ([`crate::write_map_mul`] and friends) serialise any source back to client files.

use std::fmt;

use crate::error::DataError;
use crate::map::{LAND_BLOCK_BYTES, LAND_BLOCK_SIDE, LandBlock, LandStore};
use crate::matter::{Catalogue, MatterBlock};
use crate::statics::{StaticTile, StaticsStore};

/// Position of an 8x8 block, in blocks (tile `(x, y)` lies in block `(x / 8, y / 8)`).
///
/// The derived ordering compares `x` first, so sorting block positions yields the
/// column-major order blocks are stored in on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockPos {
    /// Block column (`tile x / 8`).
    pub x: u16,
    /// Block row (`tile y / 8`).
    pub y: u16,
}

impl BlockPos {
    /// Block at column `x`, row `y`.
    #[must_use]
    pub const fn new(x: u16, y: u16) -> Self {
        Self { x, y }
    }

    /// Block holding tile `(x, y)`.
    #[must_use]
    pub const fn of_tile(x: u16, y: u16) -> Self {
        Self {
            x: x / LAND_BLOCK_SIDE as u16,
            y: y / LAND_BLOCK_SIDE as u16,
        }
    }

    /// Column-major file index of this block on a map `block_height` blocks tall.
    #[must_use]
    pub const fn index(self, block_height: u32) -> u32 {
        self.x as u32 * block_height + self.y as u32
    }

    /// Inverse of [`BlockPos::index`]; `block_height` must be non-zero.
    #[must_use]
    pub const fn from_index(index: u32, block_height: u32) -> Self {
        Self {
            x: (index / block_height) as u16,
            y: (index % block_height) as u16,
        }
    }

    /// Tile coordinates of the block's north-west corner.
    #[must_use]
    pub const fn origin(self) -> (u16, u16) {
        (
            self.x.wrapping_mul(LAND_BLOCK_SIDE as u16),
            self.y.wrapping_mul(LAND_BLOCK_SIDE as u16),
        )
    }
}

/// A producer of land and static blocks for one facet.
///
/// Implementations MUST be deterministic: asking twice for the same block returns the same
/// data, so caches in front of a source never change what callers observe. Blocks are
/// requested on demand and in any order (streaming); [`crate::write_map_mul`] walks every
/// block in column-major order (offline export).
pub trait TerrainSource: fmt::Debug + Send + Sync {
    /// `(width, height)` of the facet in tiles; both are non-zero multiples of 8.
    fn dimensions(&self) -> (u16, u16);

    /// Land block at `pos`.
    ///
    /// # Errors
    /// `pos` lies outside the facet, or the backing data is unreadable or malformed.
    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError>;

    /// Statics of the block at `pos`, in storage order. Every tile's `x` and `y` are local to
    /// the block (`0..8`).
    ///
    /// # Errors
    /// `pos` lies outside the facet, or the backing data is unreadable or malformed.
    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError>;

    /// What says how this source's art is there. `None` for land drawn with the art of a client's
    /// install, of which its own `tiledata.mul` tells.
    ///
    /// # Errors
    /// The catalogue makes no sense.
    fn catalogue(&self) -> Result<Option<&'static Catalogue>, DataError> {
        Ok(None)
    }

    /// The matter of the block at `pos`, from a source that holds it. `None` from one that holds
    /// only art, whose matter is then what the art is there as.
    ///
    /// # Errors
    /// `pos` lies outside the facet, or the backing data is malformed.
    fn matter_block(&self, pos: BlockPos) -> Result<Option<MatterBlock>, DataError> {
        let _ = pos;
        Ok(None)
    }

    /// `(columns, rows)` of 8x8 blocks.
    fn block_dimensions(&self) -> (u16, u16) {
        let (width, height) = self.dimensions();
        (
            width / LAND_BLOCK_SIDE as u16,
            height / LAND_BLOCK_SIDE as u16,
        )
    }

    /// Whether `pos` is a block of this facet.
    fn contains_block(&self, pos: BlockPos) -> bool {
        let (columns, rows) = self.block_dimensions();
        pos.x < columns && pos.y < rows
    }
}

/// Checks that a source reports a usable facet size.
pub(crate) fn validate_dimensions(source: &dyn TerrainSource) -> Result<(), DataError> {
    let (width, height) = source.dimensions();
    let side = LAND_BLOCK_SIDE as u16;
    if width == 0 || height == 0 || width % side != 0 || height % side != 0 {
        return Err(DataError::Malformed {
            what: format!(
                "terrain source is {width}x{height} tiles; both sides must be non-zero multiples of 8"
            ),
        });
    }
    Ok(())
}

/// The error for a block request outside the facet.
pub(crate) fn block_out_of_range(source: &dyn TerrainSource, pos: BlockPos) -> DataError {
    let (columns, rows) = source.block_dimensions();
    DataError::Malformed {
        what: format!(
            "block ({}, {}) lies outside the {columns}x{rows} block facet",
            pos.x, pos.y
        ),
    }
}

/// The classic file-backed source: a `map{N}.mul` (or `map{N}LegacyMUL.uop`) plus
/// `staidx{N}.mul` / `statics{N}.mul`.
#[derive(Debug)]
pub(crate) struct FileTerrain {
    width: u16,
    height: u16,
    land: LandStore,
    statics: StaticsStore,
}

impl FileTerrain {
    pub(crate) fn new(width: u16, height: u16, land: LandStore, statics: StaticsStore) -> Self {
        Self {
            width,
            height,
            land,
            statics,
        }
    }

    fn index(&self, pos: BlockPos) -> Result<u32, DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        Ok(pos.index(u32::from(self.height) / LAND_BLOCK_SIDE))
    }
}

impl TerrainSource for FileTerrain {
    fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        let mut raw = [0u8; LAND_BLOCK_BYTES];
        self.land.read_block(self.index(pos)?, &mut raw)?;
        LandBlock::parse(&raw)
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        Ok(self.statics.read_block(self.index(pos)?)?.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_positions_round_trip_column_major_indices() {
        let block_height = 512;
        let pos = BlockPos::of_tile(1495, 1629);
        assert_eq!(pos, BlockPos::new(186, 203));
        assert_eq!(pos.index(block_height), 186 * 512 + 203);
        assert_eq!(
            BlockPos::from_index(pos.index(block_height), block_height),
            pos
        );
        assert_eq!(pos.origin(), (1488, 1624));
        assert!(
            BlockPos::new(0, 5) < BlockPos::new(1, 0),
            "column-major order"
        );
    }
}
