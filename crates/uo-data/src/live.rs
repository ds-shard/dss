//! A block as a running client keeps it, and the hash it compares it by (RFC-0009 §8).
//!
//! `dss-client` (`UltimaLive.cs`) hashes a block's land without its header, then its statics,
//! as the bytes stand in its map files. A server sends a block when the hash the client answered
//! is not that of the block it has itself.
//!
//! The client never reads the last byte of a file, and hashes a zero for it. So its hash of two
//! blocks may differ though it has them right: the south-east corner of the map, when its last
//! cell is not at z 0, and whichever block has the last statics of the file, when the last of
//! them has a hue from `0x100` on. Sending those again changes nothing.

use crate::error::DataError;
use crate::map::LAND_BLOCK_BYTES;
use crate::terrain::{BlockPos, TerrainSource};
use crate::writer::{encode_land_block, encode_static_tile};

/// Bytes of a land block's header, which clients neither hash nor are sent.
const LAND_HEADER_BYTES: usize = 4;
/// Bytes of a block's 64 land cells.
const LAND_CELL_BYTES: usize = LAND_BLOCK_BYTES - LAND_HEADER_BYTES;
/// Statics of a block a client reads; it leaves out any after them.
const STATICS_READ: usize = 1024;

/// The bytes of a block that a client is sent, and their hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveBlock {
    /// Its 64 land cells, as in `map{N}.mul`.
    pub land: Box<[u8; LAND_CELL_BYTES]>,
    /// Its statics, as in `statics{N}.mul`.
    pub statics: Vec<u8>,
    /// What a client that has these bytes answers when asked for the block's hash, but for the
    /// last byte of a file (see the module's documentation).
    pub hash: u16,
}

impl LiveBlock {
    /// The block of `source` at `pos`.
    ///
    /// # Errors
    /// The source fails, or gives the block more statics than a client reads.
    pub fn of(source: &dyn TerrainSource, pos: BlockPos) -> Result<Self, DataError> {
        let file = encode_land_block(&source.land_block(pos)?);
        let mut land = Box::new([0; LAND_CELL_BYTES]);
        land.copy_from_slice(&file[LAND_HEADER_BYTES..]);
        let tiles = source.static_block(pos)?;
        if tiles.len() > STATICS_READ {
            return Err(DataError::Malformed {
                what: format!(
                    "block ({}, {}) has {} statics, over the {STATICS_READ} a client reads",
                    pos.x,
                    pos.y,
                    tiles.len()
                ),
            });
        }
        let statics: Vec<u8> = tiles.iter().flat_map(encode_static_tile).collect();
        let hash = fletcher16(land.iter().chain(&statics));
        Ok(Self {
            land,
            statics,
            hash,
        })
    }
}

/// Fletcher-16 as the client computes it: both sums modulo 255, the second in the high byte.
/// So it never is `0xFFFF`, which the client takes for a block it has not hashed yet.
fn fletcher16<'a>(bytes: impl Iterator<Item = &'a u8>) -> u16 {
    let (mut low, mut high) = (0u16, 0u16);
    for &byte in bytes {
        low = (low + u16::from(byte)) % 255;
        high = (high + low) % 255;
    }
    (high << 8) | low
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{
        FractalTerrain, LandBlock, LandCell, StaticTile, TerrainOverlay, write_map_mul,
        write_statics_mul,
    };

    /// `GetBlockCrc` of `UltimaLive.cs`, over the bytes of the client's three files.
    fn client_hash(map: &[u8], index: &[u8], data: &[u8], block: usize) -> u16 {
        let word = |at: usize| {
            let bytes = index[at..at + 4].try_into().expect("four bytes");
            u32::from_le_bytes(bytes)
        };
        let (lookup, length) = (word(block * 12), word(block * 12 + 4) as usize);
        let mut bytes = vec![0; 192 + length];
        let mut read = |file: &[u8], from: usize, to: std::ops::Range<usize>| {
            for (at, slot) in (from..).zip(&mut bytes[to]) {
                if at + 1 >= file.len() {
                    break;
                }
                *slot = file[at];
            }
        };
        read(map, block * 196 + 4, 0..192);
        if lookup != u32::MAX && length > 0 && (lookup as usize) < data.len() {
            read(data, lookup as usize, 192..192 + length);
        }
        fletcher16(bytes.iter())
    }

    /// The client's three files of `source`.
    fn files(source: &dyn TerrainSource) -> [Vec<u8>; 3] {
        let (mut map, mut index, mut data) = (Vec::new(), Vec::new(), Vec::new());
        write_map_mul(source, &mut map).expect("land");
        write_statics_mul(source, &mut index, &mut data).expect("statics");
        [map, index, data]
    }

    /// The published check values of Fletcher-16.
    #[test]
    fn the_hash_is_fletcher_16() {
        for (text, hash) in [("abcde", 0xC8F0), ("abcdef", 0x2057), ("abcdefgh", 0x0627)] {
            assert_eq!(fletcher16(text.as_bytes().iter()), hash, "{text}");
        }
        assert_eq!(fletcher16([].iter()), 0);
        assert_eq!(fletcher16([255; 64].iter()), 0, "255 counts as nothing");
    }

    /// The client answers this hash for every block of the files it was given, save the two
    /// that end a file.
    #[test]
    fn the_hash_is_what_the_client_makes_of_its_files() {
        let land = FractalTerrain::new(7, 256, 128).expect("a small land");
        let (columns, rows) = land.block_dimensions();
        let corner = BlockPos::new(columns - 1, rows - 1);
        let mut edits = TerrainOverlay::new();
        let hill = LandCell { id: 3, z: 9 };
        let cells = [hill; 64];
        edits.set_land_block(corner, LandBlock { header: 0, cells });
        let tree = StaticTile {
            id: 0x0CCD,
            x: 7,
            y: 7,
            z: 9,
            hue: 0x0421,
        };
        edits
            .set_static_block(corner, vec![tree])
            .expect("a tree on the corner");
        let source = edits.over(&land);
        let [map, index, data] = files(&source);

        let (mut wooded, mut differ) = (0, Vec::new());
        for block in 0..u32::from(columns) * u32::from(rows) {
            let at = BlockPos::from_index(block, u32::from(rows));
            let live = LiveBlock::of(&source, at).expect("a block");
            wooded += usize::from(!live.statics.is_empty());
            if live.hash != client_hash(&map, &index, &data, block as usize) {
                differ.push(at);
            }
        }
        assert!(wooded > 1, "the land has trees");
        assert_eq!(differ, [corner], "the last of the land and of the statics");

        let plain = LiveBlock::of(&land, corner).expect("the corner as it was");
        let edited = LiveBlock::of(&source, corner).expect("the corner as it is");
        assert_ne!(plain.hash, edited.hash, "an edit is a new hash");
        assert_eq!(edited.statics, [0xCD, 0x0C, 7, 7, 9, 0x21, 0x04]);
        assert_eq!(edited.land[..3], [3, 0, 9]);
    }

    #[test]
    fn a_block_with_more_statics_than_a_client_reads_errs() {
        let land = FractalTerrain::new(7, 64, 64).expect("a small land");
        let pebble = StaticTile {
            id: 0x1363,
            x: 0,
            y: 0,
            z: 0,
            hue: 0,
        };
        let at = BlockPos::new(1, 1);
        for (count, fits) in [(STATICS_READ, true), (STATICS_READ + 1, false)] {
            let mut edits = TerrainOverlay::new();
            let laid = edits.set_static_block(at, vec![pebble; count]);
            laid.expect("pebbles");
            assert_eq!(LiveBlock::of(&edits.over(&land), at).is_ok(), fits);
        }
    }
}
