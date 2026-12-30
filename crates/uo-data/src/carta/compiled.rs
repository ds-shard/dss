//! A whole carta: the leaves of a facet's chunks, its root, and how it is compiled.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use super::{CHUNK_BLOCKS, CHUNK_SIDE, Digest, FORMAT, Look, Matter, Piece, Recipe, malformed};
use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
use crate::matter::{Body, Catalogue, Ground, MatterBlock};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, validate_dimensions};

/// Tiles across a block.
const SIDE: u16 = LAND_BLOCK_SIDE as u16;

/// A map as content. Nobody edits one: it is compiled from a [`TerrainSource`], and changes only
/// by being compiled again. See the module's documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carta {
    pub(super) recipe: Digest,
    pub(super) width: u16,
    pub(super) height: u16,
    /// The two leaves of each chunk, column by column as the client orders its blocks.
    pub(super) chunks: Vec<ChunkLeaves>,
    /// The bytes of every leaf, by its name.
    pub(super) leaves: BTreeMap<Digest, Vec<u8>>,
}

/// The names of a chunk's leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ChunkLeaves {
    pub(super) matter: Digest,
    pub(super) look: Digest,
}

/// A chunk that is not the same in two cartas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    /// The north-west tile of the chunk.
    pub at: (u16, u16),
    /// Whether something came, went, or is there in another way or at another height.
    pub matter: bool,
    /// Whether something looks different.
    pub look: bool,
}

/// 8x8 tiles of a carta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The land, as a client's files have it.
    pub land: LandBlock,
    /// What stands on it, as they have it. Tile by tile, which is not how they order it.
    pub statics: Vec<StaticTile>,
    /// What is there.
    pub matter: MatterBlock,
}

/// `(columns, rows)` of the chunks of a facet of this size. Those on its east and south edges
/// may be cut short.
pub(super) const fn chunk_dimensions(width: u16, height: u16) -> (u16, u16) {
    (width.div_ceil(CHUNK_SIDE), height.div_ceil(CHUNK_SIDE))
}

/// Tiles of the chunk at place `chunk` along a facet's side of `size` tiles.
pub(super) fn span(chunk: u16, size: u16) -> u8 {
    (size - chunk * CHUNK_SIDE).min(CHUNK_SIDE) as u8
}

/// The matter and the look, each with its name, of the chunk of `source` at `(cx, cy)`, in chunks.
fn cut(
    source: &dyn TerrainSource,
    catalogue: &Catalogue,
    cx: u16,
    cy: u16,
) -> Result<[(Digest, Vec<u8>); 2], DataError> {
    let (facet_width, facet_height) = source.dimensions();
    let (width, height) = (span(cx, facet_width), span(cy, facet_height));
    let tiles = usize::from(width) * usize::from(height);
    let mut cells = vec![LandCell::ZERO; tiles];
    let mut standing: Vec<Vec<StaticTile>> = vec![Vec::new(); tiles];
    for by in 0..u16::from(height) / SIDE {
        for bx in 0..u16::from(width) / SIDE {
            let pos = BlockPos::new(cx * CHUNK_BLOCKS + bx, cy * CHUNK_BLOCKS + by);
            let place = |x: u16, y: u16| {
                usize::from(by * SIDE + y) * usize::from(width) + usize::from(bx * SIDE + x)
            };
            let land = source.land_block(pos)?;
            for (cell, it) in (0..).zip(land.cells) {
                cells[place(cell % SIDE, cell / SIDE)] = it;
            }
            for it in source.static_block(pos)? {
                if u16::from(it.x) >= SIDE || u16::from(it.y) >= SIDE {
                    return Err(malformed(format!("a static outside its block, {pos:?}")));
                }
                standing[place(it.x.into(), it.y.into())].push(it);
            }
        }
    }
    let unknown = |what: &str, id: u16| {
        malformed(format!(
            "nothing says what {what} {id:04X} is there as: add it with `cargo xtask matter add`"
        ))
    };
    let ground = cells.iter().map(|it| {
        let ground = catalogue.ground(it.id);
        Ok((it.z.into(), ground.ok_or_else(|| unknown("land", it.id))?))
    });
    let pieces = standing.iter().map(|tile| {
        let shapes = tile.iter().map(|it| {
            let shape = catalogue.piece(it.id);
            Ok((it.z.into(), shape.ok_or_else(|| unknown("art", it.id))?))
        });
        shapes.collect::<Result<_, DataError>>()
    });
    let matter = Matter {
        width,
        height,
        ground: ground.collect::<Result<_, DataError>>()?,
        pieces: pieces.collect::<Result<_, _>>()?,
    };
    let piece = |it: &StaticTile| Piece {
        id: it.id,
        hue: it.hue,
    };
    let look = Look {
        width,
        height,
        ground: cells.iter().map(|it| it.id).collect(),
        pieces: standing.iter().flatten().map(piece).collect(),
    };
    let named = |bytes: Vec<u8>| (Digest::of(&bytes), bytes);
    Ok([named(matter.encode()?), named(look.encode()?)])
}

/// The columns of chunks one thread compiled, each with its place.
type Columns = Vec<(u16, Vec<[(Digest, Vec<u8>); 2]>)>;

impl Carta {
    /// Compiles all of `source`, which `recipe` made, on `threads` threads. How many changes
    /// nothing but the time it takes.
    ///
    /// The four unnamed bytes at the head of a client's land block are left out: nothing reads
    /// them.
    ///
    /// # Errors
    /// The source fails, has a size no facet has or that is not the recipe's, or uses art whose
    /// matter its catalogue does not know.
    pub fn compile(
        recipe: &Recipe,
        source: &dyn TerrainSource,
        threads: NonZeroUsize,
    ) -> Result<Self, DataError> {
        validate_dimensions(source)?;
        let (width, height) = source.dimensions();
        if recipe.size() != (width, height) {
            return Err(malformed(format!(
                "a land of {width}x{height} tiles by a recipe for {:?}",
                recipe.size()
            )));
        }
        let catalogue = source.catalogue()?;
        let catalogue = catalogue.ok_or_else(|| malformed("land with no catalogue of its art"))?;
        let (columns, rows) = chunk_dimensions(width, height);
        // Each takes the next column nobody has; where it goes is by its place, not by who was
        // first.
        let next = AtomicU32::new(0);
        let work = || -> Result<Columns, DataError> {
            let mut done = Vec::new();
            while let Ok(cx) = u16::try_from(next.fetch_add(1, Ordering::Relaxed)) {
                if cx >= columns {
                    break;
                }
                let column = (0..rows).map(|cy| cut(source, catalogue, cx, cy));
                done.push((cx, column.collect::<Result<_, _>>()?));
            }
            Ok(done)
        };
        let mut done: Columns = thread::scope(|scope| {
            let workers: Vec<_> = (0..threads.get()).map(|_| scope.spawn(work)).collect();
            let mut done = Vec::new();
            for worker in workers {
                let columns = worker
                    .join()
                    .map_err(|_| malformed("a thread that compiled it panicked"))?;
                done.extend(columns?);
            }
            Ok::<_, DataError>(done)
        })?;
        done.sort_by_key(|&(cx, _)| cx);

        let mut leaves = BTreeMap::new();
        let mut keep = |(name, bytes): (Digest, Vec<u8>)| {
            leaves.entry(name).or_insert(bytes);
            name
        };
        let chunks = done
            .into_iter()
            .flat_map(|(_, column)| column)
            .map(|[matter, look]| ChunkLeaves {
                matter: keep(matter),
                look: keep(look),
            })
            .collect();
        Ok(Self {
            recipe: recipe.digest(),
            width,
            height,
            chunks,
            leaves,
        })
    }

    /// The name of what it was made of ([`Recipe::digest`]).
    #[must_use]
    pub const fn recipe(&self) -> Digest {
        self.recipe
    }

    /// `(width, height)` in tiles.
    #[must_use]
    pub const fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// How many leaves it keeps, equal ones once.
    #[must_use]
    pub fn leaf_count(&self) -> usize {
        self.leaves.len()
    }

    /// The name of all its matter together.
    #[must_use]
    pub fn matter_root(&self) -> Digest {
        self.root_of(b"MATR", |chunk| chunk.matter)
    }

    /// The name of all its looks together.
    #[must_use]
    pub fn look_root(&self) -> Digest {
        self.root_of(b"LOOK", |chunk| chunk.look)
    }

    /// The name of everything in it: the land it holds, whatever it was made of.
    #[must_use]
    pub fn root(&self) -> Digest {
        let mut bytes = b"ROOT".to_vec();
        bytes.extend(FORMAT.to_le_bytes());
        bytes.extend(self.matter_root().0);
        bytes.extend(self.look_root().0);
        Digest::of(&bytes)
    }

    fn root_of(&self, kind: &[u8; 4], leaf: impl Fn(&ChunkLeaves) -> Digest) -> Digest {
        let mut bytes = b"KIND".to_vec();
        bytes.extend(kind);
        bytes.extend(FORMAT.to_le_bytes());
        bytes.extend(self.width.to_le_bytes());
        bytes.extend(self.height.to_le_bytes());
        bytes.extend(self.chunks.iter().flat_map(|chunk| leaf(chunk).0));
        Digest::of(&bytes)
    }

    /// The matter and the look of the chunk that holds tile `(x, y)`.
    ///
    /// # Errors
    /// The tile lies outside the facet.
    pub fn chunk(&self, x: u16, y: u16) -> Result<(Matter, Look), DataError> {
        if x >= self.width || y >= self.height {
            return Err(malformed(format!("no tile ({x}, {y})")));
        }
        let (_, rows) = chunk_dimensions(self.width, self.height);
        let at = usize::from(x / CHUNK_SIDE) * usize::from(rows) + usize::from(y / CHUNK_SIDE);
        self.leaves_at(at)
    }

    fn leaves_at(&self, at: usize) -> Result<(Matter, Look), DataError> {
        let bytes = |leaf: Digest| {
            let bytes = self.leaves.get(&leaf);
            bytes.ok_or_else(|| malformed(format!("leaf {leaf} is missing")))
        };
        let chunk = self.chunks.get(at);
        let chunk = chunk.ok_or_else(|| malformed("it has too few chunks"))?;
        let matter = Matter::decode(bytes(chunk.matter)?)?;
        let look = Look::decode(bytes(chunk.look)?)?;
        if matter.pieces.iter().map(Vec::len).sum::<usize>() != look.pieces.len() {
            return Err(malformed("a matter and a look of different pieces"));
        }
        Ok((matter, look))
    }

    /// The name of what all its art is there as: each art it uses, with its ground or its shape.
    /// It changes when the catalogue does, for art this land uses.
    ///
    /// # Errors
    /// A leaf is missing or malformed.
    pub fn kinds(&self) -> Result<Digest, DataError> {
        let (mut grounds, mut shapes) = (BTreeMap::new(), BTreeMap::new());
        let mut seen = BTreeSet::new();
        for (index, chunk) in self.chunks.iter().enumerate() {
            if !seen.insert((chunk.matter, chunk.look)) {
                continue;
            }
            let (matter, look) = self.leaves_at(index)?;
            grounds.extend(
                look.ground
                    .iter()
                    .zip(matter.ground.iter().map(|it| it.1))
                    .map(|(&id, ground)| (id, ground as u8)),
            );
            let standing = matter.pieces.iter().flatten().map(|it| it.1);
            shapes.extend(look.pieces.iter().map(|it| it.id).zip(standing));
        }
        let mut bytes = b"KNDS".to_vec();
        bytes.extend((grounds.len() as u32).to_le_bytes());
        for (id, ground) in grounds {
            bytes.extend(id.to_le_bytes());
            bytes.push(ground);
        }
        for (id, shape) in shapes {
            bytes.extend(id.to_le_bytes());
            bytes.extend([shape.form as u8, shape.height]);
        }
        Ok(Digest::of(&bytes))
    }

    /// The blocks of the chunk that holds tile `(x, y)`, each with its matter and with the land
    /// and the statics a client's files would have.
    ///
    /// # Errors
    /// As [`Carta::chunk`], or something stands at a Z those files cannot hold.
    pub fn blocks(&self, x: u16, y: u16) -> Result<BTreeMap<BlockPos, Block>, DataError> {
        let (matter, look) = self.chunk(x, y)?;
        let low = |z: i16| i8::try_from(z).map_err(|_| malformed(format!("Z {z} in a block")));
        let (width, height) = (u16::from(matter.width), u16::from(matter.height));
        // Where the pieces of each tile begin among all of the chunk's look.
        let mut firsts = Vec::with_capacity(matter.pieces.len());
        let mut before = 0;
        for tile in &matter.pieces {
            firsts.push(before);
            before += tile.len();
        }
        let mut blocks = BTreeMap::new();
        for (by, bx) in (0..height / SIDE).flat_map(|by| (0..width / SIDE).map(move |bx| (by, bx)))
        {
            let mut cells = [LandCell::ZERO; LAND_CELLS];
            let mut ground = [(0, Ground::Void); LAND_CELLS];
            let (mut statics, mut standing) = (Vec::new(), Vec::new());
            for (cell, (land, here)) in cells.iter_mut().zip(&mut ground).enumerate() {
                let (tx, ty) = (cell as u16 % SIDE, cell as u16 / SIDE);
                let tile = usize::from((by * SIDE + ty) * width + bx * SIDE + tx);
                *here = matter.ground[tile];
                *land = LandCell {
                    id: look.ground[tile],
                    z: low(here.0)?,
                };
                let art = look.pieces[firsts[tile]..].iter();
                for (&(z, shape), piece) in matter.pieces[tile].iter().zip(art) {
                    standing.push((cell, z, Body::from(shape)));
                    statics.push(StaticTile {
                        id: piece.id,
                        x: tx as u8,
                        y: ty as u8,
                        z: low(z)?,
                        hue: piece.hue,
                    });
                }
            }
            let pos = BlockPos::new(
                x / CHUNK_SIDE * CHUNK_BLOCKS + bx,
                y / CHUNK_SIDE * CHUNK_BLOCKS + by,
            );
            let block = Block {
                land: LandBlock { header: 0, cells },
                statics,
                matter: MatterBlock::new(ground, standing),
            };
            blocks.insert(pos, block);
        }
        Ok(blocks)
    }

    /// The chunks that differ between this carta and `other`.
    ///
    /// # Errors
    /// They are of two sizes.
    pub fn diff(&self, other: &Self) -> Result<Vec<Changed>, DataError> {
        if self.dimensions() != other.dimensions() {
            return Err(malformed(format!(
                "one is {:?} tiles and the other {:?}",
                self.dimensions(),
                other.dimensions()
            )));
        }
        let (_, rows) = chunk_dimensions(self.width, self.height);
        let both = self.chunks.iter().zip(&other.chunks).zip(0u32..);
        let changed = both.filter(|((a, b), _)| a != b);
        Ok(changed
            .map(|((a, b), index)| Changed {
                at: (
                    (index / u32::from(rows)) as u16 * CHUNK_SIDE,
                    (index % u32::from(rows)) as u16 * CHUNK_SIDE,
                ),
                matter: a.matter != b.matter,
                look: a.look != b.look,
            })
            .collect())
    }
}
