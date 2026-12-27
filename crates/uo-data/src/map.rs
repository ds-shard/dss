//! Land blocks: the `map*.mul` cells that give every tile its texture and height.
//!
//! A map is divided into 8x8-tile blocks of exactly [`LAND_BLOCK_BYTES`] bytes. Blocks are
//! stored **column-major**: the block covering tile `(x, y)` sits at index
//! `(x / 8) * block_height + (y / 8)`, where `block_height` is the map height in tiles divided
//! by 8. Inside a block the 64 three-byte cells (tile id `u16`, Z `i8`) run row-major with X as
//! the minor axis: cell `(y % 8) * 8 + (x % 8)`.

use std::sync::Arc;

use crate::blob::Blob;
use crate::bytes::Reader;
use crate::error::DataError;
use crate::uop::UopFile;

/// Size of one land block: a 4-byte header followed by 64 three-byte cells.
pub const LAND_BLOCK_BYTES: usize = 196;
/// Edge of a land block, in tiles.
pub const LAND_BLOCK_SIDE: u32 = 8;
/// Number of cells in a land block.
pub const LAND_CELLS: usize = 64;

/// One land tile: its texture kind and its height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandCell {
    /// Land tile kind, an index into the land table of `tiledata.mul`.
    pub id: u16,
    /// Height of the tile's north-west corner.
    pub z: i8,
}

impl LandCell {
    /// A cell with no texture at height zero.
    pub const ZERO: Self = Self { id: 0, z: 0 };

    /// Whether there is no land here, only the black the client leaves undrawn: nobody stands on
    /// it and it stops nobody. The ids are the client's own (`Pathfinder.cs`); the flags in
    /// `tiledata.mul` do not tell.
    #[must_use]
    pub const fn is_void(self) -> bool {
        matches!(self.id, 0x0002 | 0x01AE..=0x01B5 | 0x01DB)
    }
}

/// A decoded 8x8 land block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandBlock {
    /// Block header; its meaning is not documented by the client and it is never interpreted.
    pub header: u32,
    /// Cells in storage order: `cells[y * 8 + x]` with `x`, `y` local to the block.
    pub cells: [LandCell; LAND_CELLS],
}

impl LandBlock {
    /// Decodes the first [`LAND_BLOCK_BYTES`] bytes of `bytes`.
    pub fn parse(bytes: &[u8]) -> Result<Self, DataError> {
        let mut reader = Reader::new("land block", bytes);
        let header = reader.u32()?;
        let mut cells = [LandCell::ZERO; LAND_CELLS];
        for cell in &mut cells {
            cell.id = reader.u16()?;
            cell.z = i8::from_le_bytes([reader.u8()?]);
        }
        Ok(Self { header, cells })
    }

    /// Cell at storage index `0..64`, or `None` when the index is out of range.
    #[must_use]
    pub fn get(&self, cell: usize) -> Option<LandCell> {
        self.cells.get(cell).copied()
    }

    /// Cell at block-local tile `(x, y)`, or `None` when either coordinate is not in `0..8`.
    #[must_use]
    pub fn cell(&self, x: u8, y: u8) -> Option<LandCell> {
        if u32::from(x) >= LAND_BLOCK_SIDE || u32::from(y) >= LAND_BLOCK_SIDE {
            return None;
        }
        self.get(y as usize * 8 + x as usize)
    }

    /// Storage index of the cell holding tile `(x, y)` inside its block. X is the minor axis,
    /// so the first eight cells are `x = 0..=7` at `y = 0`.
    #[must_use]
    pub const fn cell_index(x: u16, y: u16) -> usize {
        ((y % 8) * 8 + (x % 8)) as usize
    }

    /// Index of the land block holding tile `(x, y)` on a map `block_height` blocks tall.
    /// Blocks are column-major: the block column `x / 8` is selected first.
    #[must_use]
    pub const fn block_index(x: u16, y: u16, block_height: u32) -> u32 {
        (x as u32 / LAND_BLOCK_SIDE) * block_height + (y as u32 / LAND_BLOCK_SIDE)
    }
}

/// Land blocks of one facet: a classic `map{N}.mul`, or the same data inside the numbered
/// chunks of a `map{N}LegacyMUL.uop` archive.
#[derive(Debug, Clone)]
pub(crate) struct LandStore {
    source: LandSource,
    block_count: u32,
}

#[derive(Debug, Clone)]
enum LandSource {
    Mul(Blob),
    Uop {
        file: Arc<UopFile>,
        blocks_per_chunk: u32,
    },
}

impl LandStore {
    /// Wraps a classic `map{N}.mul` image; it must hold at least `block_count` land blocks.
    pub(crate) fn mul(blob: Blob, block_count: u32) -> Result<Self, DataError> {
        let needed = u64::from(block_count) * LAND_BLOCK_BYTES as u64;
        if blob.len() < needed {
            return Err(DataError::Malformed {
                what: format!(
                    "`{}` holds only {} land blocks; the map needs {block_count}",
                    blob.name().display(),
                    blob.len() / LAND_BLOCK_BYTES as u64
                ),
            });
        }
        Ok(Self {
            source: LandSource::Mul(blob),
            block_count,
        })
    }

    /// Uses the chunks of a UOP-wrapped map. Every chunk holds the same number of land blocks
    /// except, possibly, the last one.
    pub(crate) fn uop(file: Arc<UopFile>, block_count: u32) -> Result<Self, DataError> {
        let malformed = |what: String| DataError::Malformed {
            what: format!("`{}`: {what}", file.archive().path().display()),
        };
        let chunk = file
            .chunk_length(0)
            .ok_or_else(|| malformed("map has no chunks".to_owned()))?;
        if chunk == 0 || chunk % LAND_BLOCK_BYTES as u64 != 0 {
            return Err(malformed(format!(
                "first map chunk is {chunk} bytes, not a multiple of {LAND_BLOCK_BYTES}"
            )));
        }
        let blocks_per_chunk = u32::try_from(chunk / LAND_BLOCK_BYTES as u64)
            .map_err(|_| malformed("first map chunk is too large".to_owned()))?;
        let chunks_needed = block_count.div_ceil(blocks_per_chunk);
        if file.chunk_count() < chunks_needed {
            return Err(malformed(format!(
                "map has {} chunks; {chunks_needed} are needed for {block_count} land blocks",
                file.chunk_count()
            )));
        }
        Ok(Self {
            source: LandSource::Uop {
                file,
                blocks_per_chunk,
            },
            block_count,
        })
    }

    /// Reads the raw [`LAND_BLOCK_BYTES`] of land block `index`.
    pub(crate) fn read_block(
        &self,
        index: u32,
        out: &mut [u8; LAND_BLOCK_BYTES],
    ) -> Result<(), DataError> {
        if index >= self.block_count {
            return Err(DataError::Malformed {
                what: format!("land block {index} lies past the end of the map"),
            });
        }
        match &self.source {
            LandSource::Mul(blob) => blob.read_at(u64::from(index) * LAND_BLOCK_BYTES as u64, out),
            LandSource::Uop {
                file,
                blocks_per_chunk,
            } => {
                let chunk = index / blocks_per_chunk;
                let within = u64::from(index % blocks_per_chunk) * LAND_BLOCK_BYTES as u64;
                let hash = *file.chunk_hashes().get(chunk as usize).ok_or_else(|| {
                    DataError::Malformed {
                        what: format!("land block {index} lies past the end of the map chunks"),
                    }
                })?;
                file.archive()
                    .read_range(hash, file.logical_name(), within, out)
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testdata::{land_block_bytes, land_cell};
    use crate::uop::UopArchive;

    fn sample_cells() -> [[u8; 3]; 64] {
        let mut cells = [[0u8; 3]; 64];
        for (index, cell) in cells.iter_mut().enumerate() {
            *cell = land_cell(index as u16, (index as i8) - 40);
        }
        cells
    }

    #[test]
    fn a_land_block_is_exactly_196_bytes() {
        let mut raw = land_block_bytes(&sample_cells());
        raw[0..4].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        assert_eq!(raw.len(), 196);

        let block = LandBlock::parse(&raw).expect("parses");
        assert_eq!(block.header, 0xDEAD_BEEF);
        assert_eq!(block.cell(0, 0), Some(LandCell { id: 0, z: -40 }));
        assert_eq!(block.cell(7, 0), Some(LandCell { id: 7, z: -33 }));
        assert_eq!(block.cell(0, 1), Some(LandCell { id: 8, z: -32 }));
        assert_eq!(block.cell(7, 7), Some(LandCell { id: 63, z: 23 }));
        assert_eq!(block.cell(8, 0), None);
        assert_eq!(block.get(64), None);
        assert_eq!(block.cells.len(), 64);

        // One byte short is an error; trailing bytes are ignored.
        assert!(LandBlock::parse(&raw[..195]).is_err());
        let mut padded = raw.to_vec();
        padded.extend_from_slice(&[1, 2, 3]);
        assert_eq!(LandBlock::parse(&padded).expect("parses"), block);
    }

    #[test]
    fn cells_are_row_major_with_x_as_the_minor_axis() {
        let mut cells = [[0u8; 3]; 64];
        // The first eight cells are x = 0..=7 at y = 0.
        for x in 0..8u16 {
            cells[x as usize] = land_cell(100 + x, 0);
        }
        cells[8] = land_cell(200, 5); // x = 0, y = 1
        let block = LandBlock::parse(&land_block_bytes(&cells)).expect("parses");
        for x in 0..8u8 {
            assert_eq!(block.cell(x, 0).expect("cell").id, 100 + u16::from(x));
        }
        assert_eq!(block.cell(0, 1), Some(LandCell { id: 200, z: 5 }));

        assert_eq!(LandBlock::cell_index(0, 0), 0);
        assert_eq!(LandBlock::cell_index(7, 0), 7);
        assert_eq!(LandBlock::cell_index(0, 1), 8);
        assert_eq!(LandBlock::cell_index(11, 13), (13 % 8) * 8 + (11 % 8));
    }

    #[test]
    fn blocks_are_indexed_column_major() {
        // Map 24 x 16 tiles: three block columns, two block rows.
        let block_height = 2;
        assert_eq!(LandBlock::block_index(0, 0, block_height), 0);
        assert_eq!(LandBlock::block_index(0, 8, block_height), 1);
        assert_eq!(
            LandBlock::block_index(8, 0, block_height),
            2,
            "second block column"
        );
        assert_eq!(LandBlock::block_index(8, 8, block_height), 3);
        assert_eq!(LandBlock::block_index(23, 15, block_height), 5);
        // Britain's spawn tile on facet 0 (7168 x 4096 tiles).
        assert_eq!(LandBlock::block_index(1495, 1629, 512), 186 * 512 + 203);
    }

    #[test]
    fn land_store_reads_blocks_from_a_classic_map() {
        let mut image = Vec::new();
        for block in 0..4u32 {
            image.extend_from_slice(&land_block_bytes(&sample_cells()));
            let last = image.len();
            image[last - 196..last - 192].copy_from_slice(&block.to_le_bytes());
        }
        let store = LandStore::mul(Blob::memory(image.clone()), 4).expect("opens");
        assert_eq!(store.block_count, 4);
        let mut out = [0u8; LAND_BLOCK_BYTES];
        store.read_block(3, &mut out).expect("block 3");
        assert_eq!(&out[..4], &3u32.to_le_bytes());
        assert_eq!(
            LandBlock::parse(&out).expect("parses"),
            LandBlock::parse(&image[588..]).expect("parses")
        );
        assert!(store.read_block(4, &mut out).is_err());

        assert!(matches!(
            LandStore::mul(Blob::memory(image[..588].to_vec()), 4),
            Err(DataError::Malformed { .. })
        ));
        assert!(LandStore::mul(Blob::memory(image[..588].to_vec()), 3).is_ok());
    }

    #[test]
    fn land_store_reads_blocks_from_uop_chunks() {
        // Two chunks of two land blocks each, the second chunk deflated.
        let mut blocks = Vec::new();
        for block in 0..2u32 {
            let mut raw = land_block_bytes(&sample_cells());
            raw[0..4].copy_from_slice(&block.to_le_bytes());
            blocks.push(raw);
        }
        let first: Vec<u8> = blocks
            .iter()
            .flat_map(|block| block.iter().copied())
            .collect();
        let second: Vec<u8> = blocks[1].iter().chain(blocks[0].iter()).copied().collect();
        let image = crate::testdata::uop_image(
            &[
                crate::testdata::UopEntryDef::stored("build/map0legacymul/00000000.dat", first),
                crate::testdata::UopEntryDef::compressed(
                    "build/map0legacymul/00000001.dat",
                    second,
                ),
            ],
            true,
            1,
        );
        let archive = Arc::new(UopArchive::from_memory(image).expect("archive opens"));
        let file = Arc::new(UopFile::legacy_mul(archive, "map0.mul", 2).expect("file opens"));
        let store = LandStore::uop(Arc::clone(&file), 4).expect("opens");
        let mut out = [0u8; LAND_BLOCK_BYTES];
        for (index, header) in [(0, 0u32), (1, 1), (2, 1), (3, 0)] {
            store.read_block(index, &mut out).expect("block");
            assert_eq!(&out[..4], &header.to_le_bytes());
        }
        assert!(store.read_block(4, &mut out).is_err());

        // Four blocks do not fit in two chunks of two blocks, and a 100-byte chunk is no map.
        assert!(LandStore::uop(Arc::clone(&file), 5).is_err());
        let tiny = Arc::new(
            UopFile::legacy_mul(
                Arc::new(
                    UopArchive::from_memory(crate::testdata::uop_image(
                        &[crate::testdata::UopEntryDef::stored(
                            "build/map0legacymul/00000000.dat",
                            vec![0; 100],
                        )],
                        false,
                        10,
                    ))
                    .expect("archive opens"),
                ),
                "map0.mul",
                1,
            )
            .expect("file opens"),
        );
        assert!(LandStore::uop(tiny, 1).is_err());
    }
}
