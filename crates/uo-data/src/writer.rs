//! Offline writers: serialise any [`TerrainSource`] (files, a generator, an overlay on top of
//! either) back into client files ClassicUO and [`crate::ClientData::open`] read.
//!
//! Output is deterministic: the same source always yields byte-identical files. Blocks are
//! written in column-major order; statics keep their source order.

use std::fs::File;
use std::io::{BufWriter, ErrorKind, Write};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::thread;

use crate::error::DataError;
use crate::map::{LAND_BLOCK_BYTES, LandBlock};
use crate::statics::{STATIC_BLOCK_EMPTY, STATIC_TILE_BYTES};
use crate::terrain::{BlockPos, FileTerrain, TerrainSource, validate_dimensions};
use crate::uop::UopArchive;

/// Land blocks per `map{N}LegacyMUL.uop` chunk (`0xC4000` bytes), as in the client's files.
pub const UOP_BLOCKS_PER_CHUNK: u32 = 4096;
/// Entries per UOP block table written by [`write_map_uop`].
pub const UOP_TABLE_CAPACITY: usize = 1000;

const UOP_VERSION: u32 = 5;
const UOP_SIGNATURE: u32 = 0xFD23_EC43;
/// Offset of the first block table: the header is padded to 512 bytes like the client's files.
const UOP_FIRST_TABLE: u64 = 0x200;
const UOP_TABLE_HEADER_BYTES: u64 = 12;
const UOP_TABLE_ENTRY_BYTES: u64 = 34;

/// Label used in I/O errors of writers that were handed a bare `Write`.
const STREAM_LABEL: &str = "<output stream>";

/// Which land container [`export_facet`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MapFormat {
    /// Classic `map{N}.mul`.
    Mul,
    /// `map{N}LegacyMUL.uop` (what 7.0.x clients ship).
    Uop,
    /// Both files, so a client finds the facet whichever it looks for. The source makes its
    /// land once: the UOP is written from the finished `map{N}.mul`.
    Both,
}

/// Paths written by [`export_facet`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedFacet {
    /// `map{N}.mul`, `map{N}LegacyMUL.uop`, or the two in that order.
    pub maps: Vec<PathBuf>,
    /// `staidx{N}.mul`.
    pub staidx: PathBuf,
    /// `statics{N}.mul`.
    pub statics: PathBuf,
    /// Number of land (and static) blocks written.
    pub blocks: u32,
    /// Number of static records written.
    pub static_tiles: u64,
}

fn write_error(path: &Path) -> impl Fn(std::io::Error) -> DataError + '_ {
    move |source| DataError::Write {
        path: path.to_path_buf(),
        source,
    }
}

fn stream_error(source: std::io::Error) -> DataError {
    DataError::Write {
        path: PathBuf::from(STREAM_LABEL),
        source,
    }
}

/// Every block of `source`, in column-major (file) order.
fn blocks(source: &dyn TerrainSource) -> impl Iterator<Item = BlockPos> {
    let (columns, rows) = source.block_dimensions();
    (0..columns).flat_map(move |x| (0..rows).map(move |y| BlockPos::new(x, y)))
}

fn block_count(source: &dyn TerrainSource) -> u32 {
    let (columns, rows) = source.block_dimensions();
    u32::from(columns) * u32::from(rows)
}

/// Makes every block of `source` with `make`, one column per core at a time, and hands them to
/// `write` in file order. Sources are pure, so the number of cores never changes the output.
fn each_block<T: Send>(
    source: &dyn TerrainSource,
    make: impl Fn(BlockPos) -> Result<T, DataError> + Sync,
    mut write: impl FnMut(T) -> Result<(), DataError>,
) -> Result<(), DataError> {
    let (columns, rows) = source.block_dimensions();
    let columns: Vec<u16> = (0..columns).collect();
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let column = |x: u16| -> Result<Vec<T>, DataError> {
        (0..rows).map(|y| make(BlockPos::new(x, y))).collect()
    };
    for batch in columns.chunks(cores) {
        let made: Vec<_> = thread::scope(|scope| {
            let workers: Vec<_> = batch
                .iter()
                .map(|&x| scope.spawn(move || column(x)))
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap_or_else(|panic| resume_unwind(panic)))
                .collect()
        });
        for blocks in made {
            blocks?.into_iter().try_for_each(&mut write)?;
        }
    }
    Ok(())
}

/// The 196 file bytes of a land block (header included, so file blocks round-trip exactly).
#[must_use]
pub fn encode_land_block(block: &LandBlock) -> [u8; LAND_BLOCK_BYTES] {
    let mut out = [0u8; LAND_BLOCK_BYTES];
    out[0..4].copy_from_slice(&block.header.to_le_bytes());
    for (cell, chunk) in block.cells.iter().zip(out[4..].as_chunks_mut::<3>().0) {
        chunk[0..2].copy_from_slice(&cell.id.to_le_bytes());
        chunk[2] = cell.z.to_le_bytes()[0];
    }
    out
}

/// Writes `map{N}.mul`: every land block of `source`, column-major.
///
/// # Errors
/// The source fails or reports a bad size, or the output cannot be written.
pub fn write_map_mul(source: &dyn TerrainSource, out: &mut dyn Write) -> Result<(), DataError> {
    validate_dimensions(source)?;
    each_block(
        source,
        |pos| Ok(encode_land_block(&source.land_block(pos)?)),
        |block| out.write_all(&block).map_err(stream_error),
    )
}

/// Writes `staidx{N}.mul` to `index` and `statics{N}.mul` to `data`; returns the number of
/// static records. Empty blocks get `lookup = 0xFFFFFFFF, length = 0`.
///
/// # Errors
/// The source fails, reports a bad size or a static with block-local coordinates outside
/// `0..8`, the static file would exceed 4 GiB, or an output cannot be written.
pub fn write_statics_mul(
    source: &dyn TerrainSource,
    index: &mut dyn Write,
    data: &mut dyn Write,
) -> Result<u64, DataError> {
    validate_dimensions(source)?;
    let mut offset: u64 = 0;
    let mut records: u64 = 0;
    let make = |pos| Ok((pos, source.static_block(pos)?));
    each_block(source, make, |(pos, tiles)| {
        let (lookup, length) = if tiles.is_empty() {
            (STATIC_BLOCK_EMPTY, 0)
        } else {
            let length = (tiles.len() * STATIC_TILE_BYTES) as u64;
            let lookup = u32::try_from(offset)
                .ok()
                .filter(|&l| l != STATIC_BLOCK_EMPTY);
            let (Some(lookup), Ok(length32)) = (lookup, u32::try_from(length)) else {
                return Err(DataError::Malformed {
                    what: "static file would exceed the 4 GiB a staidx entry can address"
                        .to_owned(),
                });
            };
            (lookup, length32)
        };
        for tile in &tiles {
            if tile.x >= 8 || tile.y >= 8 {
                return Err(DataError::Malformed {
                    what: format!(
                        "static {:#06x} in block ({}, {}) has local coordinates ({}, {})",
                        tile.id, pos.x, pos.y, tile.x, tile.y
                    ),
                });
            }
            let mut record = [0u8; STATIC_TILE_BYTES];
            record[0..2].copy_from_slice(&tile.id.to_le_bytes());
            record[2] = tile.x;
            record[3] = tile.y;
            record[4] = tile.z.to_le_bytes()[0];
            record[5..7].copy_from_slice(&tile.hue.to_le_bytes());
            data.write_all(&record).map_err(stream_error)?;
        }
        let mut entry = [0u8; 12];
        entry[0..4].copy_from_slice(&lookup.to_le_bytes());
        entry[4..8].copy_from_slice(&length.to_le_bytes());
        index.write_all(&entry).map_err(stream_error)?;
        offset += u64::from(length);
        records += tiles.len() as u64;
        Ok(())
    })?;
    Ok(records)
}

/// Adler-32 of `bytes` (recorded per entry in UOP block tables).
pub(crate) fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in bytes.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 0xFFF1;
        b %= 0xFFF1;
    }
    (b << 16) | a
}

/// Writes `map{map_id}LegacyMUL.uop`: the land blocks in stored (uncompressed) chunks of
/// [`UOP_BLOCKS_PER_CHUNK`] blocks named `build/map{map_id}legacymul/{i:08}.dat`, block tables
/// of up to [`UOP_TABLE_CAPACITY`] entries, each table followed by its chunks.
///
/// # Errors
/// The source fails or reports a bad size, or the output cannot be written.
pub fn write_map_uop(
    source: &dyn TerrainSource,
    map_id: u8,
    out: &mut dyn Write,
) -> Result<(), DataError> {
    write_uop_with(
        source,
        map_id,
        out,
        UOP_BLOCKS_PER_CHUNK,
        UOP_TABLE_CAPACITY,
    )
}

/// [`write_map_uop`] with explicit chunk and table sizes (tests exercise chained tables).
/// Holds one table's worth of chunks in memory (the whole of Felucca, ~90 MiB, fits one table).
pub(crate) fn write_uop_with(
    source: &dyn TerrainSource,
    map_id: u8,
    out: &mut dyn Write,
    blocks_per_chunk: u32,
    table_capacity: usize,
) -> Result<(), DataError> {
    validate_dimensions(source)?;
    if blocks_per_chunk == 0 || table_capacity == 0 {
        return Err(DataError::Malformed {
            what: "UOP chunks and tables must hold at least one entry".to_owned(),
        });
    }
    let total = block_count(source);
    let chunk_count = total.div_ceil(blocks_per_chunk) as usize;
    let chunk_blocks =
        |chunk: usize| (total - chunk as u32 * blocks_per_chunk).min(blocks_per_chunk);
    let chunk_bytes = |chunk: usize| u64::from(chunk_blocks(chunk)) * LAND_BLOCK_BYTES as u64;

    let mut header = [0u8; UOP_FIRST_TABLE as usize];
    header[0..4].copy_from_slice(b"MYP\0");
    header[4..8].copy_from_slice(&UOP_VERSION.to_le_bytes());
    header[8..12].copy_from_slice(&UOP_SIGNATURE.to_le_bytes());
    header[12..20].copy_from_slice(&UOP_FIRST_TABLE.to_le_bytes());
    header[20..24].copy_from_slice(&(table_capacity as u32).to_le_bytes());
    header[24..28].copy_from_slice(&(chunk_count as u32).to_le_bytes());
    out.write_all(&header).map_err(stream_error)?;

    let mut positions = blocks(source);
    let mut table_start = UOP_FIRST_TABLE;
    for first in (0..chunk_count).step_by(table_capacity) {
        let chunks: Vec<usize> = (first..chunk_count.min(first + table_capacity)).collect();
        // Assemble this table's payloads first: the table records their checksums.
        let mut payloads = Vec::with_capacity(chunks.len());
        for &chunk in &chunks {
            let mut payload = Vec::with_capacity(chunk_bytes(chunk) as usize);
            for _ in 0..chunk_blocks(chunk) {
                let Some(pos) = positions.next() else {
                    return Err(DataError::Malformed {
                        what: "terrain source ran out of blocks while writing UOP".to_owned(),
                    });
                };
                payload.extend_from_slice(&encode_land_block(&source.land_block(pos)?));
            }
            payloads.push(payload);
        }
        let table_bytes = UOP_TABLE_HEADER_BYTES + chunks.len() as u64 * UOP_TABLE_ENTRY_BYTES;
        let data_bytes: u64 = payloads.iter().map(|p| p.len() as u64).sum();
        let next = if first + table_capacity < chunk_count {
            table_start + table_bytes + data_bytes
        } else {
            0
        };
        let mut table = Vec::with_capacity(table_bytes as usize);
        table.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
        table.extend_from_slice(&next.to_le_bytes());
        let mut offset = table_start + table_bytes;
        for (&chunk, payload) in chunks.iter().zip(&payloads) {
            let name = format!("build/map{map_id}legacymul/{chunk:08}.dat");
            let length = payload.len() as u32;
            table.extend_from_slice(&offset.to_le_bytes());
            table.extend_from_slice(&0u32.to_le_bytes()); // header length
            table.extend_from_slice(&length.to_le_bytes()); // stored length
            table.extend_from_slice(&length.to_le_bytes()); // plain length
            table.extend_from_slice(&UopArchive::hash_name(&name).to_le_bytes());
            table.extend_from_slice(&adler32(payload).to_le_bytes());
            table.extend_from_slice(&0u16.to_le_bytes()); // stored, not deflated
            offset += payload.len() as u64;
        }
        out.write_all(&table).map_err(stream_error)?;
        for payload in &payloads {
            out.write_all(payload).map_err(stream_error)?;
        }
        table_start = offset;
    }
    Ok(())
}

/// Starts `path` afresh. An old file there is unlinked, never written into: it may be a link
/// to a client's own file, or open in a running client.
fn create(path: &Path) -> Result<BufWriter<File>, DataError> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(write_error(path)(err)),
        _ => {}
    }
    let file = File::create_new(path).map_err(write_error(path))?;
    Ok(BufWriter::new(file))
}

fn finish(mut writer: BufWriter<File>, path: &Path) -> Result<(), DataError> {
    writer.flush().map_err(write_error(path))
}

/// Relabels stream errors with the file they were writing; what the source could not read
/// keeps its own name.
fn at(path: &Path) -> impl Fn(DataError) -> DataError + '_ {
    move |err| match err {
        DataError::Write { source, .. } => DataError::Write {
            path: path.to_path_buf(),
            source,
        },
        other => other,
    }
}

/// Writes facet `map_id` of `source` into `dir` as `map{N}.mul`, `map{N}LegacyMUL.uop` or
/// both, with `staidx{N}.mul` and `statics{N}.mul`. Files of those names are replaced, and one
/// that is a link is unlinked, its target left alone; `dir` must exist.
///
/// [`crate::ClientData::open`] (and ClassicUO) size a facet from its id, so `source` must have
/// the dimensions of [`uo_types::Facet::dimensions`] for it to be read back.
///
/// # Errors
/// The source fails, or a file cannot be created or written.
pub fn export_facet(
    source: &dyn TerrainSource,
    dir: &Path,
    map_id: u8,
    format: MapFormat,
) -> Result<ExportedFacet, DataError> {
    validate_dimensions(source)?;
    let mul = dir.join(format!("map{map_id}.mul"));
    let uop = dir.join(format!("map{map_id}LegacyMUL.uop"));
    let staidx = dir.join(format!("staidx{map_id}.mul"));
    let statics = dir.join(format!("statics{map_id}.mul"));

    let write_uop = |source: &dyn TerrainSource| {
        let mut out = create(&uop)?;
        write_map_uop(source, map_id, &mut out).map_err(at(&uop))?;
        finish(out, &uop)
    };
    if format == MapFormat::Uop {
        write_uop(source)?;
    } else {
        let mut out = create(&mul)?;
        write_map_mul(source, &mut out).map_err(at(&mul))?;
        finish(out, &mul)?;
    }

    let (mut index, mut data) = (create(&staidx)?, create(&statics)?);
    let static_tiles = write_statics_mul(source, &mut index, &mut data).map_err(at(&statics))?;
    finish(index, &staidx)?;
    finish(data, &statics)?;

    let maps = match format {
        MapFormat::Mul => vec![mul],
        MapFormat::Uop => vec![uop],
        MapFormat::Both => {
            let written = FileTerrain::open_mul(source.dimensions(), &mul, &staidx, &statics)?;
            write_uop(&written)?;
            vec![mul, uop]
        }
    };
    Ok(ExportedFacet {
        maps,
        staidx,
        statics,
        blocks: block_count(source),
        static_tiles,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::Arc;

    use uo_types::Facet;

    use super::*;
    use crate::blob::Blob;
    use crate::client::{ClientData, FacetImages};
    use crate::map::LandCell;
    use crate::overlay::TerrainOverlay;
    use crate::procgen::FractalTerrain;
    use crate::testdata::{TileDataLayout, tiledata_image};
    use crate::uop::UopFile;

    fn tiledata() -> Vec<u8> {
        tiledata_image(TileDataLayout::Modern, |_| (0, 0, "land"), &[], 32)
    }

    fn assert_same(a: &dyn TerrainSource, b: &dyn TerrainSource, step: usize) {
        assert_eq!(a.dimensions(), b.dimensions());
        for pos in blocks(a).step_by(step) {
            assert_eq!(
                a.land_block(pos).expect("land a"),
                b.land_block(pos).expect("land b"),
                "land block {pos:?}"
            );
            assert_eq!(
                a.static_block(pos).expect("statics a"),
                b.static_block(pos).expect("statics b"),
                "static block {pos:?}"
            );
        }
    }

    /// A scratch directory under `std::env::temp_dir()`, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("uo-data-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("create scratch dir");
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn mul_writers_round_trip_generated_and_patched_terrain() -> Result<(), DataError> {
        let generated = FractalTerrain::new(11, 64, 48)?;
        let mut overlay = TerrainOverlay::new();
        overlay.set_land(&generated, 20, 30, LandCell { id: 0x99, z: 77 })?;
        overlay.add_static(&generated, 20, 30, 0x0EED, 77, 0x21)?;
        let patched = overlay.over(&generated);

        let (mut map, mut staidx, mut statics) = (Vec::new(), Vec::new(), Vec::new());
        write_map_mul(&patched, &mut map)?;
        let records = write_statics_mul(&patched, &mut staidx, &mut statics)?;
        assert_eq!(map.len(), 8 * 6 * LAND_BLOCK_BYTES);
        assert_eq!(staidx.len(), 8 * 6 * 12);
        assert_eq!(statics.len() as u64, records * STATIC_TILE_BYTES as u64);
        assert!(records > 1);

        let data = ClientData::from_memory(
            &tiledata(),
            vec![FacetImages {
                facet: Facet::Malas,
                width: 64,
                height: 48,
                map: map.clone(),
                staidx,
                statics,
            }],
        )?;
        assert_same(&patched, &data.terrain(Facet::Malas)?, 1);
        assert_eq!(
            data.land(Facet::Malas, 20, 30)?,
            LandCell { id: 0x99, z: 77 }
        );
        assert!(
            data.statics(Facet::Malas, 20, 30)?
                .iter()
                .any(|t| t.id == 0x0EED && t.hue == 0x21)
        );

        // Writing is deterministic: the same terrain yields the same bytes.
        let mut again = Vec::new();
        write_map_mul(&data.terrain(Facet::Malas)?, &mut again)?;
        assert_eq!(again, map);
        Ok(())
    }

    #[test]
    fn uop_writer_output_is_read_by_the_uop_reader_with_chained_tables() -> Result<(), DataError> {
        let generated = FractalTerrain::new(5, 40, 32)?; // 5 x 4 = 20 blocks
        let mut mul = Vec::new();
        write_map_mul(&generated, &mut mul)?;
        // Chunks of 3 blocks (7 chunks, the last short) in tables of 2 entries (4 tables).
        let mut uop = Vec::new();
        write_uop_with(&generated, 3, &mut uop, 3, 2)?;
        let archive = Arc::new(UopArchive::from_memory(uop)?);
        assert_eq!(archive.len(), 7);
        let file = UopFile::legacy_mul(archive, "map3.mul", 7)?;
        assert_eq!(file.chunk_length(6), Some(2 * LAND_BLOCK_BYTES as u64));
        let mut read = vec![0u8; mul.len()];
        for (index, block) in read.chunks_mut(LAND_BLOCK_BYTES).enumerate() {
            file.read_at((index * LAND_BLOCK_BYTES) as u64, block)?;
        }
        assert_eq!(read, mul);

        // The production layout: one stored 0xC4000-byte chunk per 4096 blocks.
        let wide = FractalTerrain::new(5, 1024, 264)?; // 128 x 33 = 4224 blocks
        let mut uop = Vec::new();
        write_map_uop(&wide, 0, &mut uop)?;
        let archive = Arc::new(UopArchive::from_memory(uop)?);
        let entry = archive
            .entry("build/map0legacymul/00000000.dat")
            .expect("first chunk");
        assert_eq!(entry.plain_length, 0xC4000);
        assert!(!entry.compressed);
        let file = UopFile::legacy_mul(archive, "map0.mul", 2)?;
        assert_eq!(file.chunk_length(1), Some(128 * LAND_BLOCK_BYTES as u64));
        Ok(())
    }

    #[test]
    fn exported_facets_reopen_through_client_data_open() -> Result<(), DataError> {
        // Tokuno is the smallest facet ClassicUO knows (1448 x 1448 tiles).
        let (width, height) = Facet::Tokuno.dimensions();
        let generated = FractalTerrain::new(0x70C0, width, height)?;
        let mul_dir = Scratch::new("export-mul");
        let uop_dir = Scratch::new("export-uop");
        for dir in [&mul_dir.0, &uop_dir.0] {
            std::fs::write(dir.join("tiledata.mul"), tiledata()).map_err(write_error(dir))?;
        }

        let map_id = Facet::Tokuno.id();
        let exported = export_facet(&generated, &mul_dir.0, map_id, MapFormat::Mul)?;
        assert_eq!(exported.blocks, 181 * 181);
        assert_eq!(exported.maps, [mul_dir.0.join("map4.mul")]);
        let from_mul = ClientData::open(&mul_dir.0, &[Facet::Tokuno])?;
        assert_same(&generated, &from_mul.terrain(Facet::Tokuno)?, 97);

        // Re-export the reopened facet, edits included, as UOP and read it back again.
        from_mul.set_land(Facet::Tokuno, 700, 700, LandCell { id: 0x16, z: 3 })?;
        let patched = from_mul.terrain(Facet::Tokuno)?;
        let exported = export_facet(&patched, &uop_dir.0, map_id, MapFormat::Uop)?;
        assert_eq!(exported.maps, [uop_dir.0.join("map4LegacyMUL.uop")]);
        let from_uop = ClientData::open(&uop_dir.0, &[Facet::Tokuno])?;
        assert_same(&patched, &from_uop.terrain(Facet::Tokuno)?, 1);
        assert_eq!(
            from_uop.land(Facet::Tokuno, 700, 700)?,
            LandCell { id: 0x16, z: 3 }
        );
        Ok(())
    }

    #[test]
    fn both_formats_hold_the_same_land_and_a_linked_file_is_not_written_through()
    -> Result<(), DataError> {
        let generated = FractalTerrain::new(7, 1024, 264)?; // 2 UOP chunks
        let dir = Scratch::new("export-both");
        // A folder of links to a client's files, as people make to patch one of them.
        let stock = dir.0.join("stock.mul");
        std::fs::write(&stock, b"stock").map_err(write_error(&stock))?;
        let names = [
            "map0.mul",
            "map0LegacyMUL.uop",
            "staidx0.mul",
            "statics0.mul",
        ];
        for name in names {
            let link = dir.0.join(name);
            std::fs::hard_link(&stock, &link).map_err(write_error(&link))?;
        }

        let exported = export_facet(&generated, &dir.0, 0, MapFormat::Both)?;
        let read = |path: &Path| Blob::open(path)?.read_all();
        assert_eq!(read(&stock)?[..], *b"stock");
        let mut written = exported.maps.clone();
        written.extend([exported.staidx, exported.statics]);
        assert_eq!(written, names.map(|name| dir.0.join(name)));

        // The two land files are what each writer makes of the source itself.
        let (mut mul, mut uop) = (Vec::new(), Vec::new());
        write_map_mul(&generated, &mut mul)?;
        write_map_uop(&generated, 0, &mut uop)?;
        assert!(read(&exported.maps[0])?[..] == mul[..], "map0.mul");
        assert!(read(&exported.maps[1])?[..] == uop[..], "map0LegacyMUL.uop");
        Ok(())
    }

    #[test]
    fn a_failed_write_says_so_and_names_the_file() -> Result<(), DataError> {
        let generated = FractalTerrain::new(7, 64, 48)?;
        let gone = std::env::temp_dir().join("uo-data-no-such-folder");
        let err = export_facet(&generated, &gone, 0, MapFormat::Both).expect_err("no folder");
        let file = gone.join("map0.mul");
        let start = format!("cannot write `{}`: ", file.display());
        assert!(err.to_string().starts_with(&start), "{err}");

        // A disk that fills up in the middle of the file.
        let full = write_map_mul(&generated, &mut &mut [0u8; 300][..]).expect_err("no room");
        let err = at(&file)(full);
        assert!(err.to_string().starts_with(&start), "{err}");
        // A source that cannot be read is not the output's fault.
        let unread = DataError::Io {
            path: "map1.mul".into(),
            source: ErrorKind::PermissionDenied.into(),
        };
        let err = at(&file)(unread).to_string();
        assert!(err.starts_with("cannot read `map1.mul`: "), "{err}");
        Ok(())
    }

    #[test]
    fn adler32_matches_the_reference() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        let long = vec![0xFFu8; 100_000];
        let naive = long.iter().fold((1u32, 0u32), |(a, b), &x| {
            let a = (a + u32::from(x)) % 0xFFF1;
            (a, (b + a) % 0xFFF1)
        });
        assert_eq!(adler32(&long), (naive.1 << 16) | naive.0);
    }
}
