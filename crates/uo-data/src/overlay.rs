//! Copy-on-write terrain edits that shadow a base [`TerrainSource`] without mutating it.
//!
//! The first edit of a block copies the base block into the overlay; later reads of that block
//! see the patched copy. Land and statics are patched independently. Every edit marks its
//! block dirty so callers can resend it to clients or export only what changed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::error::DataError;
use crate::map::{LandBlock, LandCell};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range};

/// One patched block: either half may still come from the base.
#[derive(Debug, Clone, Default)]
struct Patch {
    land: Option<Arc<LandBlock>>,
    statics: Option<Arc<[StaticTile]>>,
}

/// Runtime edits to land and statics, keyed by block.
///
/// Iteration and [`TerrainOverlay::dirty_blocks`] are in column-major block order, so the
/// overlay itself is deterministic.
#[derive(Debug, Clone, Default)]
pub struct TerrainOverlay {
    patches: BTreeMap<BlockPos, Patch>,
    dirty: BTreeSet<BlockPos>,
}

/// Checks that tile `(x, y)` lies on `base`'s facet and returns its block.
fn tile_block(base: &dyn TerrainSource, x: u16, y: u16) -> Result<BlockPos, DataError> {
    let pos = BlockPos::of_tile(x, y);
    let (width, height) = base.dimensions();
    if x >= width || y >= height {
        return Err(block_out_of_range(base, pos));
    }
    Ok(pos)
}

fn check_statics(tiles: &[StaticTile]) -> Result<(), DataError> {
    match tiles.iter().find(|tile| tile.x >= 8 || tile.y >= 8) {
        Some(tile) => Err(DataError::Malformed {
            what: format!(
                "static {:#06x} has block-local coordinates ({}, {}) outside 0..8",
                tile.id, tile.x, tile.y
            ),
        }),
        None => Ok(()),
    }
}

impl TerrainOverlay {
    /// An overlay with no edit.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether no block is patched.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    /// Number of patched blocks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.patches.len()
    }

    /// Patched blocks, in column-major order.
    pub fn patched_blocks(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.patches.keys().copied()
    }

    /// The patched land of `pos`, or `None` when it comes from the base.
    #[must_use]
    pub fn land_block(&self, pos: BlockPos) -> Option<&LandBlock> {
        self.patches.get(&pos)?.land.as_deref()
    }

    /// The patched statics of `pos`, or `None` when they come from the base.
    #[must_use]
    pub fn static_block(&self, pos: BlockPos) -> Option<&[StaticTile]> {
        self.patches.get(&pos)?.statics.as_deref()
    }

    pub(crate) fn land_arc(&self, pos: BlockPos) -> Option<Arc<LandBlock>> {
        self.patches.get(&pos)?.land.clone()
    }

    pub(crate) fn statics_arc(&self, pos: BlockPos) -> Option<Arc<[StaticTile]>> {
        self.patches.get(&pos)?.statics.clone()
    }

    /// Replaces the whole land block at `pos` (e.g. with a generator's output).
    pub fn set_land_block(&mut self, pos: BlockPos, block: LandBlock) {
        self.patches.entry(pos).or_default().land = Some(Arc::new(block));
        self.dirty.insert(pos);
    }

    /// Replaces every static of the block at `pos`.
    ///
    /// # Errors
    /// A tile's block-local `x` or `y` is outside `0..8`.
    pub fn set_static_block(
        &mut self,
        pos: BlockPos,
        tiles: Vec<StaticTile>,
    ) -> Result<(), DataError> {
        check_statics(&tiles)?;
        self.patches.entry(pos).or_default().statics = Some(tiles.into());
        self.dirty.insert(pos);
        Ok(())
    }

    /// Mutable land of `pos`, copied from `base` on first use. Marks the block dirty.
    pub(crate) fn land_mut(
        &mut self,
        pos: BlockPos,
        base: impl FnOnce() -> Result<LandBlock, DataError>,
    ) -> Result<&mut LandBlock, DataError> {
        let patch = self.patches.entry(pos).or_default();
        if patch.land.is_none() {
            patch.land = Some(Arc::new(base()?));
        }
        self.dirty.insert(pos);
        match &mut patch.land {
            Some(block) => Ok(Arc::make_mut(block)),
            None => Err(DataError::Malformed {
                what: "overlay land patch vanished".to_owned(),
            }),
        }
    }

    /// Mutable statics of `pos`, copied from `base` on first use. Marks the block dirty.
    pub(crate) fn statics_mut(
        &mut self,
        pos: BlockPos,
        base: impl FnOnce() -> Result<Vec<StaticTile>, DataError>,
    ) -> Result<Vec<StaticTile>, DataError> {
        let current = match self.static_block(pos) {
            Some(tiles) => tiles.to_vec(),
            None => base()?,
        };
        self.dirty.insert(pos);
        Ok(current)
    }

    /// Sets the land cell of tile `(x, y)`.
    ///
    /// # Errors
    /// The tile is outside `base`'s facet, or the base block cannot be read.
    pub fn set_land(
        &mut self,
        base: &dyn TerrainSource,
        x: u16,
        y: u16,
        cell: LandCell,
    ) -> Result<(), DataError> {
        let pos = tile_block(base, x, y)?;
        let block = self.land_mut(pos, || base.land_block(pos))?;
        block.cells[LandBlock::cell_index(x, y)] = cell;
        Ok(())
    }

    /// Appends a static on tile `(x, y)`.
    ///
    /// # Errors
    /// The tile is outside `base`'s facet, or the base block cannot be read.
    pub fn add_static(
        &mut self,
        base: &dyn TerrainSource,
        x: u16,
        y: u16,
        id: u16,
        z: i8,
        hue: u16,
    ) -> Result<(), DataError> {
        let pos = tile_block(base, x, y)?;
        let mut tiles = self.statics_mut(pos, || base.static_block(pos))?;
        tiles.push(StaticTile {
            id,
            x: (x % 8) as u8,
            y: (y % 8) as u8,
            z,
            hue,
        });
        self.set_static_block(pos, tiles)
    }

    /// Removes the statics on tile `(x, y)` for which `remove` returns `true`; returns how
    /// many were removed.
    ///
    /// # Errors
    /// The tile is outside `base`'s facet, or the base block cannot be read.
    pub fn remove_statics(
        &mut self,
        base: &dyn TerrainSource,
        x: u16,
        y: u16,
        remove: impl FnMut(&StaticTile) -> bool,
    ) -> Result<usize, DataError> {
        let pos = tile_block(base, x, y)?;
        let tiles = self.statics_mut(pos, || base.static_block(pos))?;
        let (kept, removed) = retain_on_tile(tiles, x, y, remove);
        self.set_static_block(pos, kept)?;
        Ok(removed)
    }

    /// Drops every patch of `pos`, so the base shows through again. Marks the block dirty
    /// when something was patched; returns whether it was.
    pub fn revert(&mut self, pos: BlockPos) -> bool {
        let reverted = self.patches.remove(&pos).is_some();
        if reverted {
            self.dirty.insert(pos);
        }
        reverted
    }

    /// Blocks edited since the last [`TerrainOverlay::take_dirty`], in column-major order.
    #[must_use]
    pub fn dirty_blocks(&self) -> Vec<BlockPos> {
        self.dirty.iter().copied().collect()
    }

    /// Returns and clears the dirty set; the patches themselves stay.
    pub fn take_dirty(&mut self) -> Vec<BlockPos> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }

    /// `base` seen through this overlay, as a [`TerrainSource`] (for the offline writers).
    #[must_use]
    pub fn over<'a>(&'a self, base: &'a dyn TerrainSource) -> Layered<'a> {
        Layered {
            base,
            overlay: self,
        }
    }
}

/// Splits the statics standing on tile `(x, y)` with `remove`; returns `(kept, removed)`.
pub(crate) fn retain_on_tile(
    tiles: Vec<StaticTile>,
    x: u16,
    y: u16,
    mut remove: impl FnMut(&StaticTile) -> bool,
) -> (Vec<StaticTile>, usize) {
    let (lx, ly) = ((x % 8) as u8, (y % 8) as u8);
    let before = tiles.len();
    let kept: Vec<StaticTile> = tiles
        .into_iter()
        .filter(|tile| !(tile.x == lx && tile.y == ly && remove(tile)))
        .collect();
    let removed = before - kept.len();
    (kept, removed)
}

/// A base source with an overlay on top; see [`TerrainOverlay::over`].
#[derive(Debug, Clone, Copy)]
pub struct Layered<'a> {
    base: &'a dyn TerrainSource,
    overlay: &'a TerrainOverlay,
}

impl TerrainSource for Layered<'_> {
    fn dimensions(&self) -> (u16, u16) {
        self.base.dimensions()
    }

    fn catalogue(&self) -> Result<Option<&'static crate::matter::Catalogue>, DataError> {
        self.base.catalogue()
    }

    fn matter_block(&self, pos: BlockPos) -> Result<Option<crate::matter::MatterBlock>, DataError> {
        // What was edited is art, on land that was matter.
        if self.overlay.land_block(pos).is_some() || self.overlay.static_block(pos).is_some() {
            return Ok(None);
        }
        self.base.matter_block(pos)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        match self.overlay.land_block(pos) {
            Some(block) if self.contains_block(pos) => Ok(*block),
            _ => self.base.land_block(pos),
        }
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        match self.overlay.static_block(pos) {
            Some(tiles) if self.contains_block(pos) => Ok(tiles.to_vec()),
            _ => self.base.static_block(pos),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procgen::FractalTerrain;

    #[test]
    fn edits_shadow_the_base_copy_on_write_and_track_dirty_blocks() -> Result<(), DataError> {
        let base = FractalTerrain::new(9, 64, 64)?;
        let mut overlay = TerrainOverlay::new();
        let original = base.land_block(BlockPos::new(1, 2))?;

        overlay.set_land(&base, 9, 17, LandCell { id: 0x1234, z: 50 })?;
        overlay.add_static(&base, 9, 17, 0x0EED, 50, 7)?;
        overlay.add_static(&base, 9, 17, 0x0EEE, 51, 0)?;
        let layered = overlay.over(&base);
        let land = layered.land_block(BlockPos::new(1, 2))?;
        assert_eq!(land.cells[LandBlock::cell_index(9, 17)].z, 50);
        // Every other cell was copied from the base, and the base is untouched.
        assert_eq!(land.cells[0], original.cells[0]);
        assert_eq!(base.land_block(BlockPos::new(1, 2))?, original);
        let on_tile = |tiles: &[StaticTile]| {
            tiles
                .iter()
                .filter(|t| (t.x, t.y) == (1, 1))
                .map(|t| t.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            on_tile(&layered.static_block(BlockPos::new(1, 2))?),
            vec![0x0EED, 0x0EEE]
        );
        assert_eq!(overlay.dirty_blocks(), vec![BlockPos::new(1, 2)]);

        assert_eq!(overlay.remove_statics(&base, 9, 17, |t| t.id == 0x0EED)?, 1);
        assert_eq!(overlay.take_dirty(), vec![BlockPos::new(1, 2)]);
        assert!(overlay.dirty_blocks().is_empty());
        assert_eq!(overlay.len(), 1);

        assert!(overlay.revert(BlockPos::new(1, 2)));
        assert!(!overlay.revert(BlockPos::new(1, 2)));
        assert_eq!(overlay.dirty_blocks(), vec![BlockPos::new(1, 2)]);
        assert_eq!(
            overlay.over(&base).land_block(BlockPos::new(1, 2))?,
            original
        );

        assert!(overlay.set_land(&base, 64, 0, LandCell::ZERO).is_err());
        let bad = StaticTile {
            id: 1,
            x: 8,
            y: 0,
            z: 0,
            hue: 0,
        };
        assert!(
            overlay
                .set_static_block(BlockPos::new(0, 0), vec![bad])
                .is_err()
        );
        Ok(())
    }
}
