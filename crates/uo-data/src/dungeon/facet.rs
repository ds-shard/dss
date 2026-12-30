//! A facet made of dungeons, carved or open: each lies where it was placed, and solid void fills the rest.
//!
//! A client reads a facet at the size it knows for it, so a floor smaller than that is written
//! out with void around it, and what is no part of the floor but shares its facet (a rift's
//! citadel) lies apart in that void.

use std::sync::Arc;

use super::synth::palette;
use crate::error::DataError;
use crate::map::{LAND_CELLS, LandBlock, LandCell};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range, validate_dimensions};

/// A dungeon and the block of the facet its north-west corner lies on.
#[derive(Debug, Clone)]
struct Placed {
    at: BlockPos,
    dungeon: Arc<dyn TerrainSource>,
}

impl Placed {
    /// The dungeon's own block at the facet's `pos`, if it reaches there.
    fn inner(&self, pos: BlockPos) -> Option<BlockPos> {
        let inner = BlockPos::new(pos.x.checked_sub(self.at.x)?, pos.y.checked_sub(self.at.y)?);
        self.dungeon.contains_block(inner).then_some(inner)
    }

    /// Whether the two have a block in common.
    fn overlaps(&self, other: &Self) -> bool {
        let sides = |placed: &Self| {
            let (columns, rows) = placed.dungeon.block_dimensions();
            let (x, y) = (u32::from(placed.at.x), u32::from(placed.at.y));
            (x, y, x + u32::from(columns), y + u32::from(rows))
        };
        let ((ax0, ay0, ax1, ay1), (bx0, by0, bx1, by1)) = (sides(self), sides(other));
        ax0 < bx1 && bx0 < ax1 && ay0 < by1 && by0 < ay1
    }
}

/// See the module docs.
#[derive(Debug, Clone)]
pub struct DungeonFacet {
    width: u16,
    height: u16,
    placed: Vec<Placed>,
}

impl DungeonFacet {
    /// A facet of `width` × `height` tiles, all of it void.
    #[must_use]
    pub const fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            placed: Vec::new(),
        }
    }

    /// Lays `dungeon` with its north-west corner on the block `at`.
    ///
    /// # Errors
    /// The facet's own size is no whole number of blocks, or the dungeon would reach past its
    /// edge or over another one.
    pub fn place(
        mut self,
        at: BlockPos,
        dungeon: impl TerrainSource + 'static,
    ) -> Result<Self, DataError> {
        validate_dimensions(&self)?;
        let (columns, rows) = self.block_dimensions();
        let new = Placed {
            at,
            dungeon: Arc::new(dungeon),
        };
        let (across, down) = new.dungeon.block_dimensions();
        let fits = |start: u16, size: u16, limit: u16| {
            u32::from(start) + u32::from(size) <= u32::from(limit)
        };
        if !fits(at.x, across, columns) || !fits(at.y, down, rows) {
            return Err(DataError::Malformed {
                what: format!("a dungeon at {at:?} reaches past the edge of its facet"),
            });
        }
        if self.placed.iter().any(|old| old.overlaps(&new)) {
            return Err(DataError::Malformed {
                what: format!("a dungeon at {at:?} lies over another"),
            });
        }
        self.placed.push(new);
        Ok(self)
    }

    /// The dungeon that holds `pos` and its own block there; `None` in the void.
    fn dungeon_at(
        &self,
        pos: BlockPos,
    ) -> Result<Option<(&dyn TerrainSource, BlockPos)>, DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        Ok(self
            .placed
            .iter()
            .find_map(|placed| Some((placed.dungeon.as_ref(), placed.inner(pos)?))))
    }
}

impl TerrainSource for DungeonFacet {
    fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn catalogue(&self) -> Result<Option<&'static crate::matter::Catalogue>, DataError> {
        crate::matter::Catalogue::embedded().map(Some)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        match self.dungeon_at(pos)? {
            Some((dungeon, inner)) => dungeon.land_block(inner),
            None => Ok(LandBlock {
                header: 0,
                cells: [LandCell {
                    id: palette::VOID_LAND,
                    z: 0,
                }; LAND_CELLS],
            }),
        }
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        match self.dungeon_at(pos)? {
            Some((dungeon, inner)) => dungeon.static_block(inner),
            None => Ok(Vec::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CycleEchoSummary, DungeonManifest, SynthesizedDungeon, synthesize};
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A dungeon of one room on 32×32 tiles.
    fn cell() -> Result<SynthesizedDungeon, Box<dyn std::error::Error>> {
        let plan = r#"
            floor_id = "cell"
            reset_mode = "cyclic_regeneration"
            dimensions = [32, 32]
            [spaces.cell]
            x = 8
            y = 8
            z = 0
            width = 16
            height = 16
            [corridors]
            branching_density_permille = 0
            min_width = 3
            max_width = 3
            narrow_width = 2
            narrow_passage_ratio_permille = 0
            shortcut_count = 0
            trap_density_permille = 0
        "#;
        let plan = DungeonManifest::from_toml(plan)?;
        Ok(synthesize(&plan, 7, &CycleEchoSummary::default())?)
    }

    #[test]
    fn a_dungeon_lies_where_it_is_placed_and_void_fills_the_rest() -> TestResult {
        let alone = cell()?;
        let facet = DungeonFacet::new(128, 64)
            .place(BlockPos::new(1, 2), cell()?)?
            .place(BlockPos::new(12, 4), cell()?)?;
        let mut floor = 0;
        for pos in (0..16).flat_map(|x| (0..8).map(move |y| BlockPos::new(x, y))) {
            let inner = [(1, 2), (12, 4)].into_iter().find_map(|(x, y)| {
                let inner = BlockPos::new(pos.x.checked_sub(x)?, pos.y.checked_sub(y)?);
                alone.contains_block(inner).then_some(inner)
            });
            let (land, statics) = (facet.land_block(pos)?, facet.static_block(pos)?);
            if let Some(inner) = inner {
                assert_eq!(land, alone.land_block(inner)?, "{pos:?}");
                assert_eq!(statics, alone.static_block(inner)?, "{pos:?}");
                floor += 1;
            } else {
                assert!(land.cells.iter().all(|cell| cell.id == palette::VOID_LAND));
                assert_eq!(statics, [], "{pos:?}");
            }
        }
        assert_eq!(floor, 32, "both dungeons, whole");
        Ok(())
    }

    #[test]
    fn a_dungeon_stays_on_its_facet_and_off_the_others() -> TestResult {
        let facet = || -> Result<DungeonFacet, Box<dyn std::error::Error>> {
            Ok(DungeonFacet::new(64, 64).place(BlockPos::new(2, 2), cell()?)?)
        };
        for (at, why) in [
            ((5, 0), "edge"),
            ((0, 5), "edge"),
            ((5, 5), "edge"),
            ((4, 4), "over"),
        ] {
            let placed = facet()?.place(BlockPos::new(at.0, at.1), cell()?);
            let refused = placed.is_err_and(|err| err.to_string().contains(why));
            assert!(refused, "{at:?}: {why}");
        }
        assert!(facet()?.land_block(BlockPos::new(8, 0)).is_err());
        let odd = DungeonFacet::new(60, 64).place(BlockPos::new(0, 0), cell()?);
        assert!(odd.is_err(), "half a block");
        Ok(())
    }
}
