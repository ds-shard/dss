//! A block as a running client keeps it, and the hash it compares it by (RFC-0009 §8).
//!
//! `dss-client` (`UltimaLive.cs`) hashes a block's land without its header, then its statics,
//! as the bytes stand in its map files. A server sends a block again when the hash the client
//! answered is not that of the block it has itself.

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
    /// What a client that has these bytes answers when asked for the block's hash.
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
    use crate::{FractalTerrain, write_map_mul, write_statics_mul};

    /// The published check values of Fletcher-16.
    #[test]
    fn the_hash_is_fletcher_16() {
        for (text, hash) in [("abcde", 0xC8F0), ("abcdef", 0x2057), ("abcdefgh", 0x0627)] {
            assert_eq!(fletcher16(text.as_bytes().iter()), hash, "{text}");
        }
        assert_eq!(fletcher16([].iter()), 0);
        assert_eq!(fletcher16([255; 64].iter()), 0, "255 counts as nothing");
    }

    /// The client hashes what is in its files, read at the offsets `UltimaLive.cs` uses.
    #[test]
    fn the_hash_is_that_of_the_files_the_client_has() {
        let terrain = FractalTerrain::new(7, 256, 128).expect("a small land");
        let (mut map, mut index, mut data) = (Vec::new(), Vec::new(), Vec::new());
        write_map_mul(&terrain, &mut map).expect("land");
        write_statics_mul(&terrain, &mut index, &mut data).expect("statics");
        let word = |at: usize| {
            let bytes = index[at..at + 4].try_into().expect("four bytes");
            u32::from_le_bytes(bytes)
        };
        let (_, rows) = terrain.block_dimensions();
        let mut with_statics = 0;
        for block in 0..index.len() / 12 {
            let land = &map[block * 196 + 4..][..192];
            let (lookup, length) = (word(block * 12), word(block * 12 + 4) as usize);
            let statics = match lookup {
                u32::MAX => &[][..],
                at => &data[at as usize..][..length],
            };
            let at = BlockPos::from_index(u32::try_from(block).expect("few"), u32::from(rows));
            let live = LiveBlock::of(&terrain, at).expect("a block");
            assert_eq!((&live.land[..], &live.statics[..]), (land, statics));
            assert_eq!(live.hash, fletcher16(land.iter().chain(statics)));
            with_statics += usize::from(!statics.is_empty());
        }
        assert!(with_statics > 0, "the land has trees");
    }
}
