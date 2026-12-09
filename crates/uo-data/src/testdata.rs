//! Builders for synthetic client-data images used by the unit tests.
//!
//! Everything here writes the same byte layouts as the real client files, so tests can drive
//! the production parsers through [`crate::ClientData::from_memory`] without touching disk.

#![cfg(test)]
#![allow(clippy::expect_used)]

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::tiledata::{LAND_TILE_COUNT, TILE_NAME_BYTES, TILES_PER_GROUP};
use crate::uop::UopArchive;

/// Tile flag layout of a synthetic `tiledata.mul`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TileDataLayout {
    /// 32-bit flags (pre-7.0.9.0).
    Legacy,
    /// 64-bit flags (7.0.9.0 and later).
    Modern,
}

/// One static tile kind of a synthetic `tiledata.mul`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticDef {
    pub(crate) id: u16,
    pub(crate) flags: u64,
    pub(crate) weight: u8,
    pub(crate) quality: u8,
    pub(crate) animation_id: u16,
    pub(crate) quantity: u8,
    pub(crate) value: u8,
    pub(crate) height: u8,
    pub(crate) name: &'static str,
}

impl StaticDef {
    /// A tile kind with only flags and height set.
    pub(crate) fn simple(id: u16, flags: u64, height: u8) -> Self {
        Self {
            id,
            flags,
            weight: 0,
            quality: 0,
            animation_id: 0,
            quantity: 0,
            value: 0,
            height,
            name: "",
        }
    }

    /// A tile kind whose record is entirely zero.
    pub(crate) fn empty(id: u16) -> Self {
        Self::simple(id, 0, 0)
    }
}

fn push_flags(out: &mut Vec<u8>, layout: TileDataLayout, flags: u64) {
    match layout {
        TileDataLayout::Legacy => out.extend_from_slice(&(flags as u32).to_le_bytes()),
        TileDataLayout::Modern => out.extend_from_slice(&flags.to_le_bytes()),
    }
}

fn push_name(out: &mut Vec<u8>, name: &str) {
    let kept = name.as_bytes()[..name.len().min(TILE_NAME_BYTES)].to_vec();
    out.extend_from_slice(&kept);
    out.resize(out.len() + TILE_NAME_BYTES - kept.len(), 0);
}

/// A 3-byte land cell as stored in `map*.mul`: tile id (`u16`) followed by Z (`i8`).
pub(crate) fn land_cell(id: u16, z: i8) -> [u8; 3] {
    let id = id.to_le_bytes();
    [id[0], id[1], z as u8]
}

/// A 7-byte static record as stored in `statics*.mul`.
pub(crate) fn static_record(id: u16, x: u8, y: u8, z: i8, hue: u16) -> [u8; 7] {
    let id = id.to_le_bytes();
    let hue = hue.to_le_bytes();
    [id[0], id[1], x, y, z as u8, hue[0], hue[1]]
}

/// Builds a 196-byte land block from its 64 cells, indexed `y * 8 + x`.
pub(crate) fn land_block_bytes(cells: &[[u8; 3]; 64]) -> [u8; 196] {
    let mut out = [0u8; 196];
    for (index, cell) in cells.iter().enumerate() {
        out[4 + index * 3..7 + index * 3].copy_from_slice(cell);
    }
    out
}

/// A synthetic land map: one `(tile id, Z)` per tile.
#[derive(Debug, Clone)]
pub(crate) struct MapGrid {
    /// Map width in tiles (a multiple of 8).
    pub(crate) width: usize,
    /// Map height in tiles (a multiple of 8).
    pub(crate) height: usize,
    cells: Vec<(u16, i8)>,
}

impl MapGrid {
    /// A map whose every tile has the same id and Z.
    pub(crate) fn flat(width: usize, height: usize, id: u16, z: i8) -> Self {
        Self {
            width,
            height,
            cells: vec![(id, z); width * height],
        }
    }

    /// Sets the land tile at `(x, y)`.
    pub(crate) fn set(&mut self, x: usize, y: usize, id: u16, z: i8) {
        self.cells[y * self.width + x] = (id, z);
    }

    /// Serialises the map as 196-byte blocks laid out column-major, exactly like `map*.mul`:
    /// the block covering tiles `(bx * 8.., by * 8..)` sits at index `bx * (height / 8) + by`.
    pub(crate) fn to_image(&self) -> Vec<u8> {
        let block_height = self.height / 8;
        let mut out = Vec::with_capacity((self.width / 8) * block_height * 196);
        for bx in 0..self.width / 8 {
            for by in 0..block_height {
                let mut cells = [[0u8; 3]; 64];
                for y in 0..8 {
                    for x in 0..8 {
                        let (id, z) = self.cells[(by * 8 + y) * self.width + bx * 8 + x];
                        cells[y * 8 + x] = land_cell(id, z);
                    }
                }
                out.extend_from_slice(&land_block_bytes(&cells));
            }
        }
        out
    }
}

/// A synthetic `staidx*.mul` / `statics*.mul` pair.
#[derive(Debug, Clone)]
pub(crate) struct StaticsGrid {
    block_height: usize,
    /// Static records per land block, indexed `bx * block_height + by`.
    blocks: Vec<Vec<[u8; 7]>>,
}

impl StaticsGrid {
    /// An empty static set for a map with `width * height` tiles.
    pub(crate) fn new(width: usize, height: usize) -> Self {
        let block_height = height / 8;
        Self {
            block_height,
            blocks: vec![Vec::new(); (width / 8) * block_height],
        }
    }

    /// Places a static on tile `(x, y)`.
    pub(crate) fn add(&mut self, x: usize, y: usize, id: u16, z: i8) {
        self.add_hued(x, y, id, z, 0);
    }

    /// Places a hued static on tile `(x, y)`.
    pub(crate) fn add_hued(&mut self, x: usize, y: usize, id: u16, z: i8, hue: u16) {
        let block = (x / 8) * self.block_height + y / 8;
        self.blocks[block].push(static_record(id, (x % 8) as u8, (y % 8) as u8, z, hue));
    }

    /// Produces the raw `staidx` and `statics` file images.
    pub(crate) fn to_images(&self) -> (Vec<u8>, Vec<u8>) {
        let mut index = Vec::new();
        let mut data = Vec::new();
        for records in &self.blocks {
            if records.is_empty() {
                index.extend_from_slice(&u32::MAX.to_le_bytes());
                index.extend_from_slice(&0u32.to_le_bytes());
            } else {
                index.extend_from_slice(&(data.len() as u32).to_le_bytes());
                index.extend_from_slice(&((records.len() * 7) as u32).to_le_bytes());
            }
            index.extend_from_slice(&0u32.to_le_bytes());
            for record in records {
                data.extend_from_slice(record);
            }
        }
        (index, data)
    }
}

/// Builds a `tiledata.mul` image. `land` supplies `(flags, texture id, name)` per land kind and
/// `statics` the non-zero static kinds; every other static kind is zero-filled up to
/// `static_count` records (a multiple of 32).
pub(crate) fn tiledata_image(
    layout: TileDataLayout,
    land: impl Fn(u16) -> (u64, u16, &'static str),
    statics: &[StaticDef],
    static_count: usize,
) -> Vec<u8> {
    let mut out = Vec::new();
    for group in 0..LAND_TILE_COUNT / TILES_PER_GROUP {
        out.extend_from_slice(&0u32.to_le_bytes());
        for tile in 0..TILES_PER_GROUP {
            let (flags, texture_id, name) = land((group * TILES_PER_GROUP + tile) as u16);
            push_flags(&mut out, layout, flags);
            out.extend_from_slice(&texture_id.to_le_bytes());
            push_name(&mut out, name);
        }
    }
    for group in 0..static_count / TILES_PER_GROUP {
        out.extend_from_slice(&0u32.to_le_bytes());
        for tile in 0..TILES_PER_GROUP {
            let id = (group * TILES_PER_GROUP + tile) as u16;
            let def = statics
                .iter()
                .find(|def| def.id == id)
                .copied()
                .unwrap_or_else(|| StaticDef::empty(id));
            push_flags(&mut out, layout, def.flags);
            out.push(def.weight);
            out.push(def.quality);
            out.extend_from_slice(&def.animation_id.to_le_bytes());
            out.push(0);
            out.push(def.quantity);
            out.extend_from_slice(&0u32.to_le_bytes());
            out.push(0);
            out.push(def.value);
            out.push(def.height);
            push_name(&mut out, def.name);
        }
    }
    out
}

/// One entry of a synthetic UOP archive.
#[derive(Debug, Clone)]
pub(crate) struct UopEntryDef {
    /// Hash stored in the table; `None` derives it from `name` with the real name hash.
    pub(crate) hash: Option<u64>,
    /// Virtual entry name (used to derive the hash).
    pub(crate) name: String,
    /// Uncompressed payload.
    pub(crate) data: Vec<u8>,
    /// Whether the payload is zlib-deflated.
    pub(crate) compress: bool,
    /// Bytes of per-entry header that precede the payload.
    pub(crate) header_length: usize,
}

impl UopEntryDef {
    /// A plain stored entry.
    pub(crate) fn stored(name: &str, data: Vec<u8>) -> Self {
        Self {
            hash: None,
            name: name.to_owned(),
            data,
            compress: false,
            header_length: 0,
        }
    }

    /// A zlib-compressed entry preceded by a 12-byte entry header.
    pub(crate) fn compressed(name: &str, data: Vec<u8>) -> Self {
        Self {
            hash: None,
            name: name.to_owned(),
            data,
            compress: true,
            header_length: 12,
        }
    }
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in bytes {
        a = (a + u32::from(byte)) % 0xFFF1;
        b = (b + a) % 0xFFF1;
    }
    (b << 16) | a
}

/// Serialises a UOP archive. With `data_first` the block table follows the payloads (the
/// layout of the 7.0.116.0 `*LegacyMUL.uop` files), otherwise it directly follows the header.
pub(crate) fn uop_image(
    entries: &[UopEntryDef],
    data_first: bool,
    entries_per_block: usize,
) -> Vec<u8> {
    // (offset, header length, stored length, plain length, hash, adler32, flag)
    let mut records = Vec::with_capacity(entries.len());
    let mut payloads = Vec::new();
    for entry in entries {
        let hash = entry
            .hash
            .unwrap_or_else(|| UopArchive::hash_name(&entry.name));
        let stored = if entry.compress {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(&entry.data).expect("deflate into memory");
            encoder.finish().expect("finish deflate")
        } else {
            entry.data.clone()
        };
        let offset = if data_first {
            512 + payloads.len()
        } else {
            32 + entries.len().div_ceil(entries_per_block) * 12
                + entries.len() * 34
                + payloads.len()
        };
        payloads.extend(std::iter::repeat_n(0xAB, entry.header_length));
        payloads.extend_from_slice(&stored);
        records.push((
            offset as u64,
            entry.header_length as u32,
            stored.len() as u32,
            entry.data.len() as u32,
            hash,
            adler32(&entry.data),
            i16::from(entry.compress),
        ));
    }

    let mut table = Vec::new();
    let table_offset = if data_first { 512 + payloads.len() } else { 32 };
    let block_count = records.len().div_ceil(entries_per_block);
    for (block, chunk) in records.chunks(entries_per_block).enumerate() {
        let block_start = table_offset + table.len();
        table.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        let next = if block + 1 < block_count {
            block_start + 12 + chunk.len() * 34
        } else {
            0
        };
        table.extend_from_slice(&(next as u64).to_le_bytes());
        for (offset, header_length, stored, plain, hash, adler, flag) in chunk {
            table.extend_from_slice(&offset.to_le_bytes());
            table.extend_from_slice(&header_length.to_le_bytes());
            table.extend_from_slice(&stored.to_le_bytes());
            table.extend_from_slice(&plain.to_le_bytes());
            table.extend_from_slice(&hash.to_le_bytes());
            table.extend_from_slice(&adler.to_le_bytes());
            table.extend_from_slice(&flag.to_le_bytes());
        }
    }

    let mut out = vec![0u8; 32];
    out[0..4].copy_from_slice(b"MYP\0");
    out[4..8].copy_from_slice(&5u32.to_le_bytes());
    out[8..12].copy_from_slice(&0xFD23_EC43u32.to_le_bytes());
    let first_block = if records.is_empty() {
        0
    } else {
        table_offset as u64
    };
    out[12..20].copy_from_slice(&first_block.to_le_bytes());
    out[20..24].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    if data_first {
        out.resize(512, 0);
        out.extend_from_slice(&payloads);
        out.extend_from_slice(&table);
    } else {
        out.extend_from_slice(&table);
        out.extend_from_slice(&payloads);
    }
    out
}
