//! The leaves of a chunk, and the one way to write each.
//!
//! Every number is little-endian and of a fixed width. Tiles go row by row from the north-west
//! corner, and the pieces of a tile in the order they came, which decides what is drawn over
//! what. A leaf starts with its tag, [`FORMAT`] and its width and height in tiles (`u8` each).
//!
//! | Leaf | After that |
//! | :--- | :--- |
//! | `MATR` | the ground's Z of each tile (`i16`); the number of its [`Ground`] (`u8`); how many pieces each has (`u16`); each piece's Z (`i16`); the number of its [`Form`] (`u8`); its height (`u8`) |
//! | `LOOK` | the ground's palette (`u16` length, then `u16` art); the pieces' (`u32` length, then `u16` art and `u16` hue); how many pieces (`u32`); each tile's place in the first palette; each piece's in the second |
//!
//! A palette holds what the leaf uses, each once, in ascending order. A place in one takes a byte
//! if it has at most 256 entries, and two if not.
//!
//! A reader writes what it read again and refuses the leaf if the bytes differ, so there is never
//! a second way to write the same land, with another name.

use std::collections::BTreeSet;

use super::{CHUNK_SIDE, FORMAT, malformed};
use crate::bytes::Reader;
use crate::error::DataError;
use crate::matter::{Form, Ground, Shape};

const MATTER: [u8; 4] = *b"MATR";
const LOOK: [u8; 4] = *b"LOOK";

/// What is there in a chunk, and how high. Walking and sight need nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matter {
    /// Tiles across, up to [`CHUNK_SIDE`].
    pub width: u8,
    /// Tiles down, up to [`CHUNK_SIDE`].
    pub height: u8,
    /// The Z and the kind of ground of each tile, row by row.
    pub ground: Vec<(i16, Ground)>,
    /// The Z and the shape of the pieces of each tile, in the order they lie.
    pub pieces: Vec<Vec<(i16, Shape)>>,
}

/// The art of a thing put on the ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Piece {
    /// Static tile id.
    pub id: u16,
    /// Colour; zero for its own.
    pub hue: u16,
}

/// What a chunk looks like. No rule of the game reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// Tiles across, up to [`CHUNK_SIDE`].
    pub width: u8,
    /// Tiles down, up to [`CHUNK_SIDE`].
    pub height: u8,
    /// The land tile id of each tile, row by row.
    pub ground: Vec<u16>,
    /// The pieces of the whole chunk, tile by tile, as the [`Matter`] counts them.
    pub pieces: Vec<Piece>,
}

/// Starts a leaf of `width`x`height` tiles, `tiles` of which are given.
fn start(tag: [u8; 4], width: u8, height: u8, tiles: usize) -> Result<Vec<u8>, DataError> {
    let side = 1..=CHUNK_SIDE;
    if !side.contains(&width.into()) || !side.contains(&height.into()) {
        return Err(malformed(format!("a leaf of {width}x{height} tiles")));
    }
    if tiles != usize::from(width) * usize::from(height) {
        return Err(malformed(format!(
            "{tiles} tiles in a leaf of {width}x{height}"
        )));
    }
    let mut out = tag.to_vec();
    out.extend(FORMAT.to_le_bytes());
    out.extend([width, height]);
    Ok(out)
}

/// Reads what [`start`] wrote: the leaf's width and height, and its number of tiles.
fn open(tag: [u8; 4], reader: &mut Reader<'_>) -> Result<(u8, u8, usize), DataError> {
    if reader.array::<4>()? != tag {
        return Err(malformed("the leaf is of another kind"));
    }
    let format = reader.u16()?;
    if format != FORMAT {
        return Err(malformed(format!("format {format}, not {FORMAT}")));
    }
    let (width, height) = (reader.u8()?, reader.u8()?);
    Ok((width, height, usize::from(width) * usize::from(height)))
}

/// Refuses `leaf` read from `bytes` unless it is written so.
fn only_way(bytes: &[u8], written: Result<Vec<u8>, DataError>) -> Result<(), DataError> {
    if written? == bytes {
        Ok(())
    } else {
        Err(malformed(
            "a leaf that is not written the one way it can be",
        ))
    }
}

/// How many of a thing of `each` bytes are to come, unless so many bytes are not there: a length
/// that lies must not make room for what it claims.
fn count(reader: &Reader<'_>, many: usize, each: usize) -> Result<usize, DataError> {
    if many
        .checked_mul(each)
        .is_none_or(|it| it > reader.remaining())
    {
        return Err(malformed("a leaf that is cut short"));
    }
    Ok(many)
}

/// The distinct `things`, in order.
fn palette<T: Ord + Copy>(things: &[T]) -> Vec<T> {
    let distinct: BTreeSet<T> = things.iter().copied().collect();
    distinct.into_iter().collect()
}

/// Writes where each of `things` is in `palette`.
fn write_places<T: Ord>(things: &[T], palette: &[T], out: &mut Vec<u8>) -> Result<(), DataError> {
    for thing in things {
        let place = palette.binary_search(thing).unwrap_or_default();
        if palette.len() <= 256 {
            out.push(place as u8);
        } else {
            let place = u16::try_from(place).map_err(|_| malformed("over 65536 kinds of piece"))?;
            out.extend(place.to_le_bytes());
        }
    }
    Ok(())
}

/// Reads the `many` things [`write_places`] wrote.
fn read_places<T: Copy>(
    reader: &mut Reader<'_>,
    many: usize,
    palette: &[T],
) -> Result<Vec<T>, DataError> {
    let narrow = palette.len() <= 256;
    let many = count(reader, many, if narrow { 1 } else { 2 })?;
    let mut things = Vec::with_capacity(many);
    for _ in 0..many {
        let place = if narrow {
            usize::from(reader.u8()?)
        } else {
            usize::from(reader.u16()?)
        };
        let thing = palette.get(place);
        things.push(*thing.ok_or_else(|| malformed("a place past the end of its palette"))?);
    }
    Ok(things)
}

impl Matter {
    /// The bytes of this leaf.
    ///
    /// # Errors
    /// Its lists do not fit its size, or a tile has more pieces than can be counted.
    pub fn encode(&self) -> Result<Vec<u8>, DataError> {
        let mut out = start(MATTER, self.width, self.height, self.ground.len())?;
        if self.pieces.len() != self.ground.len() {
            return Err(malformed("matter whose lists are of two lengths"));
        }
        out.extend(self.ground.iter().flat_map(|(z, _)| z.to_le_bytes()));
        out.extend(self.ground.iter().map(|&(_, ground)| ground as u8));
        for tile in &self.pieces {
            let many = u16::try_from(tile.len())
                .map_err(|_| malformed(format!("{} pieces on a tile", tile.len())))?;
            out.extend(many.to_le_bytes());
        }
        let pieces = || self.pieces.iter().flatten();
        out.extend(pieces().flat_map(|(z, _)| z.to_le_bytes()));
        out.extend(pieces().map(|(_, shape)| shape.form as u8));
        out.extend(pieces().map(|(_, shape)| shape.height));
        Ok(out)
    }

    /// The leaf of these bytes.
    ///
    /// # Errors
    /// They are no matter, or not the bytes [`Matter::encode`] gives.
    pub fn decode(bytes: &[u8]) -> Result<Self, DataError> {
        let mut reader = Reader::new("matter", bytes);
        let (width, height, tiles) = open(MATTER, &mut reader)?;
        let zs = |reader: &mut Reader<'_>, many: usize| -> Result<Vec<i16>, DataError> {
            (0..count(reader, many, 2)?).map(|_| reader.i16()).collect()
        };
        let at = zs(&mut reader, tiles)?;
        let kinds = reader.bytes(tiles)?.iter().map(|&number| {
            let kind = Ground::ALL.get(usize::from(number)).copied();
            kind.ok_or_else(|| malformed(format!("no ground has the number {number}")))
        });
        let kinds: Vec<Ground> = kinds.collect::<Result<_, _>>()?;
        let counts: Vec<u16> = (0..count(&reader, tiles, 2)?)
            .map(|_| reader.u16())
            .collect::<Result<_, _>>()?;
        let many = counts.iter().map(|&it| usize::from(it)).sum();
        let piece_at = zs(&mut reader, many)?;
        let forms = reader.bytes(many)?;
        let heights = reader.bytes(many)?;
        let mut all = piece_at.into_iter().zip(forms).zip(heights);
        let mut pieces = Vec::with_capacity(tiles);
        for many in counts {
            let tile = all.by_ref().take(many.into()).map(|((z, &form), &height)| {
                let known = Form::ALL.get(usize::from(form)).copied();
                let form = known.ok_or_else(|| malformed(format!("no form has the number {form}")));
                Ok((
                    z,
                    Shape {
                        form: form?,
                        height,
                    },
                ))
            });
            pieces.push(tile.collect::<Result<_, DataError>>()?);
        }
        let leaf = Self {
            width,
            height,
            ground: at.into_iter().zip(kinds).collect(),
            pieces,
        };
        only_way(bytes, leaf.encode())?;
        Ok(leaf)
    }
}

impl Look {
    /// The bytes of this leaf.
    ///
    /// # Errors
    /// Its ground does not fit its size, or it has more kinds of piece than can be numbered.
    pub fn encode(&self) -> Result<Vec<u8>, DataError> {
        let mut out = start(LOOK, self.width, self.height, self.ground.len())?;
        let (ground, pieces) = (palette(&self.ground), palette(&self.pieces));
        let many = |it: usize| u32::try_from(it).map_err(|_| malformed("too many pieces"));
        // At most one a tile, so it always fits.
        out.extend((ground.len() as u16).to_le_bytes());
        out.extend(ground.iter().flat_map(|id| id.to_le_bytes()));
        out.extend(many(pieces.len())?.to_le_bytes());
        for piece in &pieces {
            out.extend(piece.id.to_le_bytes());
            out.extend(piece.hue.to_le_bytes());
        }
        out.extend(many(self.pieces.len())?.to_le_bytes());
        write_places(&self.ground, &ground, &mut out)?;
        write_places(&self.pieces, &pieces, &mut out)?;
        Ok(out)
    }

    /// The leaf of these bytes.
    ///
    /// # Errors
    /// They are no look, or not the bytes [`Look::encode`] gives.
    pub fn decode(bytes: &[u8]) -> Result<Self, DataError> {
        let mut reader = Reader::new("look", bytes);
        let (width, height, tiles) = open(LOOK, &mut reader)?;
        let kinds = reader.u16()?.into();
        let ground: Vec<u16> = (0..count(&reader, kinds, 2)?)
            .map(|_| reader.u16())
            .collect::<Result<_, _>>()?;
        let kinds = reader.u32()? as usize;
        let pieces: Vec<Piece> = (0..count(&reader, kinds, 4)?)
            .map(|_| {
                Ok(Piece {
                    id: reader.u16()?,
                    hue: reader.u16()?,
                })
            })
            .collect::<Result<_, DataError>>()?;
        let many = reader.u32()? as usize;
        let leaf = Self {
            width,
            height,
            ground: read_places(&mut reader, tiles, &ground)?,
            pieces: read_places(&mut reader, many, &pieces)?,
        };
        only_way(bytes, leaf.encode())?;
        Ok(leaf)
    }
}
