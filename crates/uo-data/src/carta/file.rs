//! A carta as a file.
//!
//! | Bytes | What |
//! | :--- | :--- |
//! | 8 | `DSCARTA` and a zero |
//! | 2 | [`FORMAT`] |
//! | 32, 32 | the recipe and the root |
//! | 2, 2 | width and height in tiles |
//! | 4 | how many leaves |
//! | 40 each | a leaf: its name, its length and its length in the file (`u32` each), by name |
//! | 8 a chunk | which leaves are its relief and its look (`u32` each), column by column |
//! | the rest | the leaves, each compressed with zlib, in the same order |
//!
//! Only the leaves are compressed, and no name covers how: a newer zlib may make another file of
//! the same carta. The reader believes nothing. It checks the name of every leaf, that each is
//! written the one way it can be, and the root.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use super::compiled::{ChunkLeaves, chunk_dimensions, span};
use super::{CHUNK_SIDE, Carta, Digest, FORMAT, malformed};
use crate::bytes::Reader;
use crate::error::DataError;

const MAGIC: [u8; 8] = *b"DSCARTA\0";
/// Bytes of a leaf's line in the table.
const LEAF_LINE: usize = 40;
/// Bytes of a chunk's line.
const CHUNK_LINE: usize = 8;
/// The longest leaf read, compressed or not. The longest the shard grows takes some 20 KiB.
const MAX_LEAF_BYTES: u32 = 4 * 1024 * 1024;

impl Carta {
    /// This carta as the bytes of a file.
    ///
    /// # Errors
    /// A leaf is longer than a file may hold.
    pub fn to_file(&self) -> Result<Vec<u8>, DataError> {
        let mut packed = Vec::new();
        let mut table = Vec::new();
        let mut places = BTreeMap::new();
        for (place, (name, bytes)) in (0u32..).zip(&self.leaves) {
            let start = packed.len();
            let mut encoder = ZlibEncoder::new(&mut packed, Compression::best());
            let wrote = encoder.write_all(bytes).and_then(|()| encoder.finish());
            wrote.map_err(|err| malformed(format!("cannot compress a leaf: {err}")))?;
            table.extend(name.0);
            for length in [bytes.len(), packed.len() - start] {
                let length = u32::try_from(length)
                    .ok()
                    .filter(|&it| it <= MAX_LEAF_BYTES);
                let length = length.ok_or_else(|| malformed(format!("leaf {name} is too long")))?;
                table.extend(length.to_le_bytes());
            }
            places.insert(*name, place);
        }
        let mut out = MAGIC.to_vec();
        out.extend(FORMAT.to_le_bytes());
        out.extend(self.recipe.0);
        out.extend(self.root().0);
        out.extend(self.width.to_le_bytes());
        out.extend(self.height.to_le_bytes());
        out.extend((places.len() as u32).to_le_bytes());
        out.extend(table);
        for chunk in &self.chunks {
            for leaf in [chunk.relief, chunk.look] {
                let place = places.get(&leaf);
                let place = place.ok_or_else(|| malformed(format!("leaf {leaf} is missing")))?;
                out.extend(place.to_le_bytes());
            }
        }
        out.extend(packed);
        Ok(out)
    }

    /// The carta in the bytes of a file.
    ///
    /// # Errors
    /// Anything in it is not as [`Carta::to_file`] writes it, or not what its name says.
    pub fn from_file(file: &[u8]) -> Result<Self, DataError> {
        let mut reader = Reader::new("carta", file);
        if reader.array::<8>()? != MAGIC {
            return Err(malformed("the file is no carta"));
        }
        let format = reader.u16()?;
        if format != FORMAT {
            return Err(malformed(format!("format {format}, not {FORMAT}")));
        }
        let recipe = Digest(reader.array()?);
        let root = Digest(reader.array()?);
        let (width, height) = (reader.u16()?, reader.u16()?);
        if width == 0 || height == 0 || width % 8 != 0 || height % 8 != 0 {
            return Err(malformed(format!("a facet of {width}x{height} tiles")));
        }
        let (columns, rows) = chunk_dimensions(width, height);
        let chunk_count = usize::from(columns) * usize::from(rows);
        let leaf_count = reader.u32()? as usize;
        let tables = leaf_count
            .checked_mul(LEAF_LINE)
            .and_then(|it| it.checked_add(chunk_count * CHUNK_LINE));
        if tables.is_none_or(|it| it > reader.remaining()) {
            return Err(malformed("the file is cut short"));
        }

        let mut lines: Vec<(Digest, u32, u32)> = Vec::with_capacity(leaf_count);
        for _ in 0..leaf_count {
            let line = (Digest(reader.array()?), reader.u32()?, reader.u32()?);
            if lines.last().is_some_and(|last| last.0 >= line.0) {
                return Err(malformed("its leaves are not in order"));
            }
            if line.1.max(line.2) > MAX_LEAF_BYTES {
                return Err(malformed(format!("leaf {} is too long", line.0)));
            }
            lines.push(line);
        }
        let mut used = vec![false; leaf_count];
        let mut leaf = |reader: &mut Reader<'_>| -> Result<Digest, DataError> {
            let place = reader.u32()? as usize;
            let line = lines.get(place);
            let line = line.ok_or_else(|| malformed("a chunk names a leaf that is not there"))?;
            used[place] = true;
            Ok(line.0)
        };
        let mut chunks = Vec::with_capacity(chunk_count);
        for _ in 0..chunk_count {
            chunks.push(ChunkLeaves {
                relief: leaf(&mut reader)?,
                look: leaf(&mut reader)?,
            });
        }
        if used.contains(&false) {
            return Err(malformed("it holds a leaf of no chunk"));
        }

        let mut leaves = BTreeMap::new();
        for &(name, length, packed) in &lines {
            let bytes = unpack(reader.bytes(packed as usize)?, length)?;
            if Digest::of(&bytes) != name {
                return Err(malformed(format!("leaf {name} is not what its name says")));
            }
            leaves.insert(name, bytes);
        }
        if reader.remaining() != 0 {
            return Err(malformed("there is more after its last leaf"));
        }
        let carta = Self {
            recipe,
            width,
            height,
            chunks,
            leaves,
        };
        carta.check_chunks()?;
        if carta.root() != root {
            return Err(malformed("its root is not that of its leaves"));
        }
        Ok(carta)
    }

    /// Reads every chunk once: each must have a relief and a look, of the size it has there.
    fn check_chunks(&self) -> Result<(), DataError> {
        for x in (0..self.width).step_by(CHUNK_SIDE.into()) {
            for y in (0..self.height).step_by(CHUNK_SIDE.into()) {
                let (relief, look) = self.chunk(x, y)?;
                let here = (
                    span(x / CHUNK_SIDE, self.width),
                    span(y / CHUNK_SIDE, self.height),
                );
                if (relief.width, relief.height) != here || (look.width, look.height) != here {
                    return Err(malformed(format!(
                        "the chunk at ({x}, {y}) is of another size"
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Inflates a leaf of `length` bytes, and never more than that.
fn unpack(packed: &[u8], length: u32) -> Result<Vec<u8>, DataError> {
    let mut decoder = ZlibDecoder::new(packed);
    let mut bytes = Vec::new();
    let read = (&mut decoder)
        .take(u64::from(length) + 1)
        .read_to_end(&mut bytes);
    read.map_err(|err| malformed(format!("cannot inflate a leaf: {err}")))?;
    if bytes.len() != length as usize || decoder.total_in() != packed.len() as u64 {
        return Err(malformed("a leaf is not as long as it says"));
    }
    Ok(bytes)
}
