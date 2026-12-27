//! Pictures of the land: a facet, or part of one, drawn from above as a PNG (RFC-0040 §5).
//!
//! Every tile is a square of a few pixels, coloured by what its ground and the highest thing on it
//! are, not by the client's art, so a picture needs no client files. [`Cut::Roofs`] is the land
//! from the sky, and [`Cut::Rooms`] the ground floor with everything over a person's head taken
//! off, which is where the shape of a building, a chamber or a maze shows. [`Cut::Upstairs`] is
//! the same of the storey above.

use std::io::Write as _;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LandCell};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource};

/// How much of what stands on the land is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// Everything, as from the sky.
    Roofs,
    /// Nothing that starts more than a person's height over the ground.
    Rooms,
    /// Nothing that starts more than a person's height over the first storey above the ground. A
    /// building that has none shows its roof.
    Upstairs,
}

impl Cut {
    /// Whether what starts `over` the ground is drawn.
    fn draws(self, over: i32) -> bool {
        match self {
            Self::Roofs => true,
            Self::Rooms => over < HEAD,
            Self::Upstairs => over < i32::from(crate::rafdonia::STOREY) + HEAD,
        }
    }
}

/// A rectangle of a facet, in tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    /// Westmost column.
    pub west: u16,
    /// Northmost row.
    pub north: u16,
    /// Columns.
    pub width: u16,
    /// Rows.
    pub height: u16,
}

impl Frame {
    /// The rectangle of the inclusive bounds `(west, north, east, south)`, with a margin.
    #[must_use]
    pub fn of((west, north, east, south): (u16, u16, u16, u16), margin: u16) -> Self {
        let (west, north) = (west.saturating_sub(margin), north.saturating_sub(margin));
        Self {
            west,
            north,
            width: east.saturating_add(margin + 1).saturating_sub(west),
            height: south.saturating_add(margin + 1).saturating_sub(north),
        }
    }
}

type Colour = [u8; 3];

/// A picture, 8 bits a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    width: u32,
    height: u32,
    pixels: Vec<Colour>,
}

/// Highest Z over the ground that [`Cut::Rooms`] draws: a person's height.
const HEAD: i32 = 16;

impl Picture {
    /// Draws `frame` of `source`, `scale` pixels a tile. Tiles past the facet's edge stay black.
    ///
    /// # Errors
    /// The source cannot read one of the blocks.
    pub fn draw(
        source: &dyn TerrainSource,
        frame: Frame,
        scale: u8,
        cut: Cut,
    ) -> Result<Self, DataError> {
        let scale = u32::from(scale.max(1));
        let (width, height) = (
            u32::from(frame.width) * scale,
            u32::from(frame.height) * scale,
        );
        let mut picture = Self {
            width,
            height,
            pixels: vec![[0; 3]; (width * height) as usize],
        };
        let side = LAND_BLOCK_SIDE as u16;
        let last = (
            u32::from(frame.west) + u32::from(frame.width),
            u32::from(frame.north) + u32::from(frame.height),
        );
        let blocks = |from: u16, to: u32| from / side..=(to.saturating_sub(1) / 8) as u16;
        for bx in blocks(frame.west, last.0) {
            for by in blocks(frame.north, last.1) {
                let pos = BlockPos::new(bx, by);
                if source.contains_block(pos) {
                    picture.draw_block(source, pos, frame, scale, cut)?;
                }
            }
        }
        Ok(picture)
    }

    fn draw_block(
        &mut self,
        source: &dyn TerrainSource,
        pos: BlockPos,
        frame: Frame,
        scale: u32,
        cut: Cut,
    ) -> Result<(), DataError> {
        let land = source.land_block(pos)?;
        let statics = source.static_block(pos)?;
        let (ox, oy) = pos.origin();
        for (cell, ground) in (0..).zip(&land.cells) {
            let (cx, cy) = (cell % LAND_BLOCK_SIDE as u16, cell / LAND_BLOCK_SIDE as u16);
            let (x, y) = (ox + cx, oy + cy);
            let inside = (frame.west..frame.west + frame.width).contains(&x)
                && (frame.north..frame.north + frame.height).contains(&y);
            if !inside {
                continue;
            }
            let at = (
                u32::from(x - frame.west) * scale,
                u32::from(y - frame.north) * scale,
            );
            let here = statics
                .iter()
                .filter(|it| (u16::from(it.x), u16::from(it.y)) == (cx, cy));
            self.draw_tile(at, scale, cut, *ground, here);
        }
        Ok(())
    }

    fn draw_tile<'a>(
        &mut self,
        at: (u32, u32),
        scale: u32,
        cut: Cut,
        ground: LandCell,
        statics: impl Iterator<Item = &'a StaticTile>,
    ) {
        let whole = scale;
        let mut stacked = Vec::new();
        self.fill(
            at,
            (0, 0, whole, whole),
            lit(ground_colour(ground.id), ground.z),
        );
        for it in statics {
            let over = i32::from(it.z) - i32::from(ground.z);
            if cut.draws(over) {
                stacked.push(it);
            }
        }
        // Floors lie under what stands on them, and walls show past the furniture.
        let stacked = stacked.into_iter().filter_map(|it| {
            let (colour, shape) = look(it.id)?;
            let over = match shape {
                Shape::Whole => 0,
                Shape::Thing => 1,
                _ => 2,
            };
            Some(((it.z, over), colour, shape))
        });
        let mut stacked: Vec<_> = stacked.collect();
        stacked.sort_by_key(|&(order, ..)| order);
        for (_, colour, shape) in stacked {
            let edge = (scale / 4).max(1);
            let part = match shape {
                Shape::Whole => (0, 0, whole, whole),
                Shape::South => (0, whole - edge, whole, edge),
                Shape::East => (whole - edge, 0, edge, whole),
                Shape::Post => (whole - edge, whole - edge, edge, edge),
                Shape::Corner => {
                    self.fill(at, (whole - edge, 0, edge, whole), colour);
                    (0, whole - edge, whole, edge)
                }
                Shape::Thing if scale < 3 => (0, 0, whole, whole),
                Shape::Thing => (edge.min(1), edge.min(1), whole - 1, whole - 1),
            };
            self.fill(at, part, colour);
        }
    }

    fn fill(&mut self, at: (u32, u32), part: (u32, u32, u32, u32), colour: Colour) {
        let (x, y, w, h) = part;
        for row in at.1 + y..(at.1 + y + h).min(self.height) {
            let start = (row * self.width + at.0 + x) as usize;
            self.pixels[start..start + w as usize].fill(colour);
        }
    }

    /// Width and height, in pixels.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The colour of pixel `(x, y)`, or `None` outside the picture.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        let inside = x < self.width && y < self.height;
        inside.then(|| self.pixels[(y * self.width + x) as usize])
    }

    /// The picture as a PNG file.
    #[must_use]
    pub fn png(&self) -> Vec<u8> {
        let mut rows = Vec::with_capacity(self.pixels.len() * 3 + self.height as usize);
        let width = (self.width as usize).max(1);
        for row in self.pixels.chunks(width) {
            // Filter 0: the bytes as they are. Flat colours pack well enough without one.
            rows.push(0);
            rows.extend(row.iter().flatten());
        }
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend(self.width.to_be_bytes());
        header.extend(self.height.to_be_bytes());
        // 8 bits a channel, RGB, and the only compression, filtering and order there are.
        header.extend([8, 2, 0, 0, 0]);
        chunk(&mut file, *b"IHDR", &header);
        chunk(&mut file, *b"IDAT", &deflate(&rows));
        chunk(&mut file, *b"IEND", &[]);
        file
    }
}

/// `bytes` packed as zlib, which writing to memory cannot fail at.
fn deflate(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    let written = encoder.write_all(bytes);
    debug_assert!(written.is_ok(), "writing to memory fails at nothing");
    encoder.finish().unwrap_or_default()
}

/// Appends a PNG chunk: its length, its kind, its bytes and their check.
fn chunk(file: &mut Vec<u8>, kind: [u8; 4], bytes: &[u8]) {
    file.extend((bytes.len() as u32).to_be_bytes());
    let from = file.len();
    file.extend(kind);
    file.extend(bytes);
    let mut crc = flate2::Crc::new();
    crc.update(&file[from..]);
    file.extend(crc.sum().to_be_bytes());
}

/// `colour` lighter the higher it lies.
fn lit(colour: Colour, z: i8) -> Colour {
    let by = i16::from(z.clamp(-10, 40)) * 2;
    colour.map(|channel| (i16::from(channel) + by).clamp(0, 255) as u8)
}

/// Where on its tile something stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Whole,
    South,
    East,
    Corner,
    Post,
    Thing,
}

/// What a tile of ground looks like from above, by land id.
fn ground_colour(id: u16) -> Colour {
    match id {
        0x00A8..=0x00AB | 0x0136 | 0x0137 => [54, 92, 134],
        0x0016..=0x0019 => [216, 200, 154],
        0x0003..=0x0006 => [112, 148, 84],
        0x00C4..=0x00C7 => [74, 108, 62],
        0x0071..=0x0074 => [150, 122, 88],
        0x00DC..=0x00DF => [92, 82, 74],
        0x0201..=0x0204 => [190, 182, 166],
        0x03E9..=0x03EC => [162, 156, 146],
        0x0245..=0x0248 => [122, 112, 104],
        // Nothing: the rock between the chambers of a floor.
        0x0002 => [22, 20, 24],
        _ => [120, 116, 108],
    }
}

/// What something looks like from above, by static id; `None` for what does not show.
fn look(id: u16) -> Option<(Colour, Shape)> {
    if let Some(piece) = crate::rafdonia::city_piece(id) {
        return Some(piece_look(piece));
    }
    let look = match id {
        // The city wall and the walls of the Labyrinth.
        0x0080..=0x0082 => ([70, 66, 64], Shape::Whole),
        // Bridge decks.
        0x04A9..=0x04AC => ([146, 110, 74], Shape::Whole),
        // Trees and what grows.
        0x0CCA..=0x0D93 | 0x0D94..=0x0DAB | 0x12B5..=0x12CF => ([46, 82, 44], Shape::Whole),
        0x0C8F..=0x0C92 => ([54, 96, 52], Shape::Whole),
        0x0C4F..=0x0C7E => ([150, 164, 74], Shape::Thing),
        0x0C45..=0x0CC7 | 0x18DE..=0x18EB => ([176, 112, 126], Shape::Thing),
        // Rocks, stalagmites, crystals and mushrooms.
        0x1363..=0x136D | 0x1771..=0x177C | 0x08E0..=0x08EA => ([84, 78, 74], Shape::Thing),
        0x2206..=0x222C => ([126, 196, 214], Shape::Thing),
        0x0277..=0x027A => ([128, 122, 112], Shape::Whole),
        // Fences, water and everything else that stands.
        0x0821..=0x0826 | 0x085C..=0x0868 => ([98, 78, 56], Shape::Thing),
        0x1731..=0x1741 | 0x19C3..=0x19D3 => ([86, 140, 176], Shape::Whole),
        0x0B20..=0x0B25 => ([236, 206, 110], Shape::Thing),
        0x1224..=0x1228 | 0x139A..=0x139D => ([236, 234, 228], Shape::Thing),
        0x0ED3..=0x0EE8 | 0x1165..=0x1184 => ([206, 204, 200], Shape::Thing),
        _ => ([112, 84, 60], Shape::Thing),
    };
    Some(look)
}

/// A piece of a building, as the city's art knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildingPiece {
    /// A wall on the south, the east or both edges of its tile, or the post at their corner, and
    /// whether it has a window.
    Wall {
        south: bool,
        east: bool,
        window: bool,
    },
    /// A roof: which of the roofs, and the way it falls, if it does.
    Roof { set: usize, light: i16 },
    /// A floor: which of the floors.
    Floor(usize),
    /// Stairs: whether a step, or a block one stands on.
    Stair(bool),
}

fn piece_look(piece: BuildingPiece) -> (Colour, Shape) {
    match piece {
        BuildingPiece::Wall {
            south,
            east,
            window,
        } => {
            let colour = if window {
                [120, 150, 170]
            } else {
                [62, 54, 50]
            };
            let shape = match (south, east) {
                (true, true) => Shape::Corner,
                (true, false) => Shape::South,
                (false, true) => Shape::East,
                (false, false) => Shape::Post,
            };
            (colour, shape)
        }
        BuildingPiece::Roof { set, light } => {
            const ROOFS: [Colour; 7] = [
                [178, 92, 66],
                [132, 100, 72],
                [118, 88, 60],
                [186, 158, 96],
                [146, 144, 142],
                [98, 108, 126],
                [150, 116, 82],
            ];
            let colour = ROOFS[set % ROOFS.len()];
            let lit = colour.map(|channel| (i16::from(channel) + light).clamp(0, 255) as u8);
            (lit, Shape::Whole)
        }
        BuildingPiece::Floor(set) => {
            const FLOORS: [Colour; 7] = [
                [196, 192, 184],
                [214, 192, 150],
                [170, 104, 84],
                [128, 152, 180],
                [184, 112, 96],
                [140, 104, 72],
                [196, 160, 112],
            ];
            (FLOORS[set % FLOORS.len()], Shape::Whole)
        }
        BuildingPiece::Stair(_) => ([112, 76, 48], Shape::Whole),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procgen::FractalTerrain;

    /// The file is a PNG another program reads: its chunks are whole and its pixels are the ones
    /// drawn.
    #[test]
    fn a_picture_is_a_png_of_the_land() -> Result<(), Box<dyn std::error::Error>> {
        use std::io::Read as _;

        let terrain = FractalTerrain::new(7, 64, 64)?;
        let frame = Frame {
            west: 4,
            north: 12,
            width: 20,
            height: 9,
        };
        let picture = Picture::draw(&terrain, frame, 3, Cut::Roofs)?;
        assert_eq!(picture.size(), (60, 27));
        let file = picture.png();
        assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
        let (mut at, mut kinds, mut packed) = (8, Vec::new(), Vec::new());
        while at < file.len() {
            let length = u32::from_be_bytes(file[at..at + 4].try_into()?) as usize;
            let body = &file[at + 4..at + 8 + length];
            let mut crc = flate2::Crc::new();
            crc.update(body);
            let sum = u32::from_be_bytes(file[at + 8 + length..at + 12 + length].try_into()?);
            assert_eq!(crc.sum(), sum);
            kinds.push(body[..4].to_vec());
            if &body[..4] == b"IDAT" {
                packed.extend_from_slice(&body[4..]);
            }
            at += 12 + length;
        }
        assert_eq!(kinds, [b"IHDR", b"IDAT", b"IEND"]);
        let mut rows = Vec::new();
        flate2::read::ZlibDecoder::new(&packed[..]).read_to_end(&mut rows)?;
        assert_eq!(rows.len(), 27 * (1 + 60 * 3));
        let land = terrain.land_block(BlockPos::new(1, 2))?;
        // Tile (12, 17): cell (4, 1) of block (1, 2), 8 columns and 5 rows in.
        let cell = land.cells[8 + 4];
        let statics = terrain.static_block(BlockPos::new(1, 2))?;
        if !statics.iter().any(|it| (it.x, it.y) == (4, 1)) {
            let start = (5 * 3) * (1 + 60 * 3) + 1 + 8 * 3 * 3;
            assert_eq!(rows[start..start + 3], lit(ground_colour(cell.id), cell.z));
        }
        Ok(())
    }

    #[test]
    fn a_frame_past_the_edge_of_the_facet_stays_black_there() -> Result<(), DataError> {
        let terrain = FractalTerrain::new(7, 64, 64)?;
        let frame = Frame {
            west: 60,
            north: 0,
            width: 10,
            height: 2,
        };
        let picture = Picture::draw(&terrain, frame, 1, Cut::Rooms)?;
        assert_ne!(picture.pixel(3, 0), Some([0; 3]));
        assert_eq!(picture.pixel(4, 0), Some([0; 3]));
        assert_eq!(picture.pixel(10, 0), None);
        Ok(())
    }
}
