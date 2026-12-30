//! Matter: what is there on a tile, whatever draws it (RFC-0068 §2).
//!
//! Walking and sight ask a [`MatterBlock`] and nothing else. A block of matter comes from one of
//! three places: a [`crate::carta`], which holds it; the shard's [`Catalogue`], which says what
//! each art is there as; or, for art that is in neither (a client's own maps, an edit), the
//! flags of `tiledata.mul`.

mod catalogue;
#[cfg(test)]
mod tests;

pub use catalogue::Catalogue;

use crate::map::{LAND_CELLS, LandBlock};
use crate::physics::WalkObject;
use crate::statics::StaticTile;
use crate::tiledata::{TileData, TileFlags};

/// Tiles across a block.
const SIDE: u8 = crate::map::LAND_BLOCK_SIDE as u8;

/// What the ground of a tile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Ground {
    /// To be walked on.
    Open = 0,
    /// Rock: in the way.
    Solid = 1,
    /// Water: in the way too.
    Liquid = 2,
    /// None at all ([`crate::LandCell::is_void`]).
    Void = 3,
}

impl Ground {
    /// Every ground, each at the place of its number.
    pub const ALL: [Self; 4] = [Self::Open, Self::Solid, Self::Liquid, Self::Void];
}

/// How a thing on the ground is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Form {
    /// In nobody's way, and seen past: a flower, a loaf.
    Loose = 0,
    /// Hides what is behind it and is in nobody's way: an arch, a secret door.
    Curtain = 1,
    /// In the way of a step and of sight: a wall, a tree.
    Solid = 2,
    /// Stood on at its top, and hides what is under it: a floor.
    Slab = 3,
    /// Stood on halfway up: a stair.
    Step = 4,
    /// Held water: as solid.
    Liquid = 5,
}

impl Form {
    /// Every form, each at the place of its number.
    pub const ALL: [Self; 6] = [
        Self::Loose,
        Self::Curtain,
        Self::Solid,
        Self::Slab,
        Self::Step,
        Self::Liquid,
    ];
}

/// The room a thing takes up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Shape {
    /// How it is there.
    pub form: Form,
    /// How high it stands over its own Z. Zero for what is flat, or as high as whoever meets it.
    pub height: u8,
}

/// What walking and sight ask of a thing: a [`Shape`], or flags of `tiledata.mul` no shape has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Body {
    bits: u8,
    pub(crate) height: u8,
}

impl Body {
    /// Takes room nobody can share.
    pub(crate) const BLOCK: u8 = 1;
    /// Can be stood on at its top.
    pub(crate) const SURFACE: u8 = 2;
    /// Can be stood on at half its height.
    pub(crate) const BRIDGE: u8 = 4;
    /// Cannot be walked through, even with no height.
    pub(crate) const SOLID: u8 = 8;
    /// Hides what is behind it.
    pub(crate) const OPAQUE: u8 = 16;

    /// What the client's data says of a static tile.
    pub(crate) fn of_flags(flags: TileFlags, height: u8) -> Self {
        let solid = flags.contains(TileFlags::IMPASSABLE);
        let surface = flags.contains(TileFlags::SURFACE);
        let mut bits = 0;
        for (bit, set) in [
            (Self::BLOCK, solid || surface),
            (
                Self::SURFACE,
                surface && !solid && !flags.contains(TileFlags::WET),
            ),
            (Self::BRIDGE, flags.contains(TileFlags::BRIDGE) && !solid),
            (Self::SOLID, solid),
            (Self::OPAQUE, flags.blocks_sight()),
        ] {
            if set {
                bits |= bit;
            }
        }
        Self { bits, height }
    }

    pub(crate) const fn has(self, bit: u8) -> bool {
        self.bits & bit != 0
    }

    /// The bits [`WalkObject`] goes by.
    pub(crate) const fn walk_bits(self) -> u8 {
        self.bits & (Self::BLOCK | Self::SURFACE | Self::BRIDGE)
    }

    /// Whether a sight line at height `at` meets it when it stands at `z`.
    fn hides(self, z: i16, at: i32) -> bool {
        if !self.has(Self::OPAQUE) {
            return false;
        }
        let (z, height) = (i32::from(z), i32::from(self.height));
        // What is flat hides what is just under it.
        if height == 0 {
            at == z - 1
        } else {
            (z..z + height).contains(&at)
        }
    }
}

impl From<Shape> for Body {
    fn from(shape: Shape) -> Self {
        let bits = match shape.form {
            Form::Loose => 0,
            Form::Curtain => Self::OPAQUE,
            Form::Solid | Form::Liquid => Self::BLOCK | Self::SOLID | Self::OPAQUE,
            Form::Slab => Self::BLOCK | Self::SURFACE | Self::OPAQUE,
            Form::Step => Self::BLOCK | Self::SURFACE | Self::BRIDGE | Self::OPAQUE,
        };
        Self {
            bits,
            height: shape.height,
        }
    }
}

impl Ground {
    /// What the client's data says of a land tile that is not void.
    fn of_flags(flags: TileFlags) -> Self {
        if flags.contains(TileFlags::WET) {
            Self::Liquid
        } else if flags.contains(TileFlags::IMPASSABLE) {
            Self::Solid
        } else {
            Self::Open
        }
    }
}

/// The matter of 8x8 tiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatterBlock {
    ground: [(i16, Ground); LAND_CELLS],
    /// What stands on each tile, tile by tile, in the order it came.
    pieces: Vec<(i16, Body)>,
    /// Where in `pieces` those of each tile begin, and where the last ones end.
    starts: [u32; LAND_CELLS + 1],
}

impl MatterBlock {
    /// The matter of a block, given for each cell its ground and what stands on it.
    pub(crate) fn new(
        ground: [(i16, Ground); LAND_CELLS],
        mut standing: Vec<(usize, i16, Body)>,
    ) -> Self {
        // Stable: what stands on one tile keeps its order.
        standing.sort_by_key(|&(cell, ..)| cell);
        let mut starts = [0; LAND_CELLS + 1];
        for &(cell, ..) in &standing {
            for start in starts.iter_mut().skip(cell + 1) {
                *start += 1;
            }
        }
        Self {
            ground,
            pieces: standing.into_iter().map(|(_, z, body)| (z, body)).collect(),
            starts,
        }
    }

    /// The matter that art stands for: by `catalogue`, and by `tiledata` where that is silent.
    pub(crate) fn of_art(
        land: &LandBlock,
        statics: &[StaticTile],
        catalogue: Option<&Catalogue>,
        tiledata: &TileData,
    ) -> Self {
        let ground = land.cells.map(|cell| {
            let ground = if cell.is_void() {
                Ground::Void
            } else {
                let known = catalogue.and_then(|it| it.ground(cell.id));
                known.unwrap_or_else(|| {
                    let info = tiledata.land(cell.id);
                    info.map_or(Ground::Open, |info| Ground::of_flags(info.flags))
                })
            };
            (cell.z.into(), ground)
        });
        let standing = statics.iter().filter(|it| it.x < SIDE && it.y < SIDE);
        let standing = standing.map(|it| {
            let known = catalogue.and_then(|known| known.piece(it.id));
            let body = known.map_or_else(
                || {
                    let info = tiledata.static_tile(it.id);
                    info.map_or(Body::of_flags(TileFlags::NONE, 0), |info| {
                        Body::of_flags(info.flags, info.height)
                    })
                },
                Body::from,
            );
            let cell = LandBlock::cell_index(it.x.into(), it.y.into());
            (cell, it.z.into(), body)
        });
        Self::new(ground, standing.collect())
    }

    /// The Z and the kind of ground of cell `cell`.
    pub(crate) fn ground(&self, cell: usize) -> (i32, Ground) {
        let (z, ground) = self.ground[cell % LAND_CELLS];
        (z.into(), ground)
    }

    fn standing(&self, cell: usize) -> &[(i16, Body)] {
        let cell = cell % LAND_CELLS;
        let (start, end) = (self.starts[cell] as usize, self.starts[cell + 1] as usize);
        self.pieces.get(start..end).unwrap_or_default()
    }

    /// What stands on cell `cell`, as walking sees it.
    pub(crate) fn walk_objects(&self, cell: usize) -> impl Iterator<Item = WalkObject> + '_ {
        let standing = self.standing(cell).iter();
        standing.map(|&(z, body)| WalkObject::piece(z.into(), body))
    }

    /// Whether something that stands on cell `cell` hides what is behind it at height `z`.
    pub(crate) fn hides(&self, cell: usize, z: i32) -> bool {
        let mut standing = self.standing(cell).iter();
        standing.any(|&(base, body)| body.hides(base, z))
    }
}
