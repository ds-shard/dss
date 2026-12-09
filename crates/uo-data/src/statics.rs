//! Static blocks: the `staidx*.mul` / `statics*.mul` records of the items baked into the map.
//!
//! Statics use the same 8x8-tile blocks as land and the same column-major block index (see
//! [`crate::map::LandBlock::block_index`]). `staidx{N}.mul` holds one 12-byte entry per block
//! (`lookup`, `length`, `extra`); the records of a block are `length` bytes at `lookup` in
//! `statics{N}.mul`, seven bytes each: tile id `u16`, block-local X and Y, Z `i8`, hue `u16`.

use std::sync::Arc;

use crate::blob::Blob;
use crate::bytes::Reader;
use crate::error::DataError;

/// Size of one `staidx{N}.mul` entry.
pub const STATIC_INDEX_ENTRY_BYTES: usize = 12;
/// Size of one `statics{N}.mul` record.
pub const STATIC_TILE_BYTES: usize = 7;
/// Largest static block the reader decodes; the largest block of the 7.0.116.0 data is about
/// 7 KiB, so anything above this is corrupt.
pub const MAX_STATIC_BLOCK_BYTES: u32 = 1024 * 1024;

/// `lookup` value of a block that holds no static.
pub const STATIC_BLOCK_EMPTY: u32 = u32::MAX;

/// One static placed on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticTile {
    /// Static tile kind, an index into the static table of `tiledata.mul`.
    pub id: u16,
    /// X inside the static's 8x8 block.
    pub x: u8,
    /// Y inside the static's 8x8 block.
    pub y: u8,
    /// Height the static rests at.
    pub z: i8,
    /// Colour of the static; zero means "no hue".
    pub hue: u16,
}

impl StaticTile {
    /// Decodes the first [`STATIC_TILE_BYTES`] bytes of `bytes`.
    pub fn parse(bytes: &[u8]) -> Result<Self, DataError> {
        let mut reader = Reader::new("static record", bytes);
        let id = reader.u16()?;
        let x = reader.u8()?;
        let y = reader.u8()?;
        let z = i8::from_le_bytes([reader.u8()?]);
        let hue = reader.u16()?;
        Self::check(x, y)?;
        Ok(Self { id, x, y, z, hue })
    }

    fn check(x: u8, y: u8) -> Result<(), DataError> {
        if x >= 8 || y >= 8 {
            return Err(DataError::Malformed {
                what: format!("static record has block-local coordinates ({x}, {y}) outside 0..8"),
            });
        }
        Ok(())
    }
}

/// One `staidx{N}.mul` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticBlockIndex {
    /// Offset of the block's records in `statics{N}.mul`.
    pub lookup: u32,
    /// Length of the block's records in bytes.
    pub length: u32,
    /// Third index field; the client does not document it and it is never interpreted.
    pub extra: u32,
}

impl StaticBlockIndex {
    /// Decodes the first [`STATIC_INDEX_ENTRY_BYTES`] bytes of `bytes`.
    pub fn parse(bytes: &[u8]) -> Result<Self, DataError> {
        let mut reader = Reader::new("static block index", bytes);
        Ok(Self {
            lookup: reader.u32()?,
            length: reader.u32()?,
            extra: reader.u32()?,
        })
    }

    /// Whether the block holds no static.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lookup == STATIC_BLOCK_EMPTY || self.length == 0
    }
}

/// Decodes a run of static records; `bytes.len()` must be a multiple of
/// [`STATIC_TILE_BYTES`].
pub fn decode_static_tiles(bytes: &[u8]) -> Result<Vec<StaticTile>, DataError> {
    if !bytes.len().is_multiple_of(STATIC_TILE_BYTES) {
        return Err(DataError::Malformed {
            what: format!(
                "static block is {} bytes long, not a multiple of {STATIC_TILE_BYTES}",
                bytes.len()
            ),
        });
    }
    bytes
        .as_chunks::<STATIC_TILE_BYTES>()
        .0
        .iter()
        .map(|record| StaticTile::parse(record))
        .collect()
}

/// Static blocks of one facet.
#[derive(Debug, Clone)]
pub(crate) struct StaticsStore {
    index: Blob,
    data: Blob,
    block_count: u32,
}

impl StaticsStore {
    /// Wraps a `staidx{N}.mul` and a `statics{N}.mul` image. The index must hold at least
    /// `block_count` entries.
    pub(crate) fn open(index: Blob, data: Blob, block_count: u32) -> Result<Self, DataError> {
        let needed = u64::from(block_count) * STATIC_INDEX_ENTRY_BYTES as u64;
        if index.len() < needed {
            return Err(DataError::Malformed {
                what: format!(
                    "`{}` holds only {} static block entries; the map needs {block_count}",
                    index.name().display(),
                    index.len() / STATIC_INDEX_ENTRY_BYTES as u64
                ),
            });
        }
        Ok(Self {
            index,
            data,
            block_count,
        })
    }

    /// Number of static blocks (one per land block).
    #[cfg(test)]
    pub(crate) fn block_count(&self) -> u32 {
        self.block_count
    }

    /// Decodes every static of block `index`, in file order.
    pub(crate) fn read_block(&self, index: u32) -> Result<Arc<[StaticTile]>, DataError> {
        if index >= self.block_count {
            return Err(DataError::Malformed {
                what: format!("static block {index} lies past the end of the map"),
            });
        }
        let mut raw = [0u8; STATIC_INDEX_ENTRY_BYTES];
        self.index
            .read_at(u64::from(index) * STATIC_INDEX_ENTRY_BYTES as u64, &mut raw)?;
        let entry = StaticBlockIndex::parse(&raw)?;
        if entry.is_empty() {
            return Ok(Vec::new().into());
        }
        let malformed = |what: String| DataError::Malformed { what };
        if entry.length % STATIC_TILE_BYTES as u32 != 0 {
            return Err(malformed(format!(
                "`{}`: static block {index} is {} bytes long, not a multiple of {STATIC_TILE_BYTES}",
                self.index.name().display(),
                entry.length
            )));
        }
        if entry.length > MAX_STATIC_BLOCK_BYTES {
            return Err(malformed(format!(
                "`{}`: static block {index} claims {} bytes, above the {} byte limit",
                self.index.name().display(),
                entry.length,
                MAX_STATIC_BLOCK_BYTES
            )));
        }
        let Some(end) = u64::from(entry.lookup).checked_add(u64::from(entry.length)) else {
            return Err(malformed(format!(
                "`{}`: static block {index} points outside the static file",
                self.index.name().display()
            )));
        };
        if end > self.data.len() {
            return Err(malformed(format!(
                "`{}`: static block {index} points outside the {} byte static file",
                self.index.name().display(),
                self.data.len()
            )));
        }
        let mut records = vec![0u8; entry.length as usize];
        self.data.read_at(u64::from(entry.lookup), &mut records)?;
        Ok(decode_static_tiles(&records)?.into())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testdata::{StaticsGrid, static_record};

    #[test]
    fn decodes_a_seven_byte_record() {
        let record = static_record(0x1B7A, 3, 4, -7, 0x22);
        let tile = StaticTile::parse(&record).expect("parses");
        assert_eq!(
            tile,
            StaticTile {
                id: 0x1B7A,
                x: 3,
                y: 4,
                z: -7,
                hue: 0x22
            }
        );
        assert!(StaticTile::parse(&record[..6]).is_err());
        let mut outside = record;
        outside[2] = 8;
        assert!(StaticTile::parse(&outside).is_err());
        let mut padded = record.to_vec();
        padded.push(0);
        assert_eq!(StaticTile::parse(&padded).expect("parses"), tile);
    }

    #[test]
    fn index_entry_marks_empty_blocks() {
        let empty = StaticBlockIndex::parse(&[0xFF; 12]).expect("parses");
        assert!(empty.is_empty());
        assert_eq!(empty.lookup, STATIC_BLOCK_EMPTY);
        let mut zero_length = [0u8; 12];
        zero_length[0..4].copy_from_slice(&0x1234u32.to_le_bytes());
        assert!(
            StaticBlockIndex::parse(&zero_length)
                .expect("parses")
                .is_empty()
        );
        let full = StaticBlockIndex::parse(&[0, 21, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0]).expect("parses");
        assert!(!full.is_empty());
        assert_eq!((full.lookup, full.length, full.extra), (0x1500, 9 << 24, 0));
        assert!(StaticBlockIndex::parse(&[0; 11]).is_err());
    }

    #[test]
    fn decoding_rejects_partial_and_oversized_blocks() {
        assert!(decode_static_tiles(&[0; 8]).is_err());
        assert_eq!(
            decode_static_tiles(&[]).expect("empty"),
            Vec::<StaticTile>::new()
        );
        let mut outside = vec![0u8; 7];
        outside[3] = 9;
        assert!(decode_static_tiles(&outside).is_err());
        let two = [static_record(1, 0, 0, 0, 0), static_record(2, 7, 7, 1, 5)];
        let flat: Vec<u8> = two
            .iter()
            .flat_map(|record| record.iter().copied())
            .collect();
        let decoded = decode_static_tiles(&flat).expect("parses");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[1].hue, 5);
    }

    #[test]
    fn store_reads_blocks_through_the_index() {
        let mut grid = StaticsGrid::new(16, 8);
        grid.add(3, 4, 5, 12);
        grid.add_hued(15, 7, 6, -2, 0x1234);
        let (index, data) = grid.to_images();
        let store = StaticsStore::open(Blob::memory(index), Blob::memory(data), 2).expect("opens");
        assert_eq!(store.block_count(), 2);

        let first = store.read_block(0).expect("block 0");
        assert_eq!(
            &*first,
            &[StaticTile {
                id: 5,
                x: 3,
                y: 4,
                z: 12,
                hue: 0
            }]
        );
        let second = store.read_block(1).expect("block 1");
        assert_eq!(second.len(), 1);
        assert_eq!((second[0].id, second[0].hue), (6, 0x1234));
        assert!(store.read_block(2).is_err());
    }

    #[test]
    fn store_rejects_short_indexes_and_records_beyond_the_static_file() {
        let (index, data) = StaticsGrid::new(16, 8).to_images();
        assert!(matches!(
            StaticsStore::open(
                Blob::memory(index[..11].to_vec()),
                Blob::memory(data.clone()),
                1
            ),
            Err(DataError::Malformed { .. })
        ));

        // Index says the block has one record, but the static file is empty.
        let mut lying = index.clone();
        lying[0..8].copy_from_slice(&[0, 0, 0, 0, 7, 0, 0, 0]);
        let store = StaticsStore::open(Blob::memory(lying), Blob::memory(Vec::new()), 1)
            .expect("opens lazily");
        assert!(matches!(
            store.read_block(0),
            Err(DataError::Malformed { .. })
        ));

        // Length not a multiple of seven.
        let (index, data) = StaticsGrid::new(16, 8).to_images();
        let mut odd = index.clone();
        odd[0..8].copy_from_slice(&[0, 0, 0, 0, 8, 0, 0, 0]);
        let mut odd_data = data.clone();
        odd_data.extend_from_slice(&[0; 8]);
        let store =
            StaticsStore::open(Blob::memory(odd), Blob::memory(odd_data), 1).expect("opens");
        assert!(store.read_block(0).is_err());

        // A length above the block limit is refused before being read.
        let mut huge = index;
        huge[0..8].copy_from_slice(&[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0x00]);
        let store =
            StaticsStore::open(Blob::memory(huge), Blob::memory(vec![0; 1024]), 1).expect("opens");
        assert!(store.read_block(0).is_err());
    }
}
