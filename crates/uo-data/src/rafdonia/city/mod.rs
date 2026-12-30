//! The city inside the walls (RFC-0040 §4): streets, houses, shops, public buildings, squares
//! and gardens, grown from the island's seed and `data/rafdonia/city.toml` on the ground plan of
//! `data/rafdonia/chart.toml`.
//!
//! A district is laid out whole, the first time anything asks for one of its blocks, and kept:
//! a block is then cut out of it. So the city costs nothing to a program that never looks inside
//! the walls, and the same block comes out in whatever order blocks are asked for.

mod art;
mod building;
mod canvas;
mod drawn;
mod layout;
mod manifest;
mod outdoors;
mod parcels;
mod people;
mod plan;
#[cfg(test)]
mod tests;
mod upstairs;

use std::sync::{Arc, OnceLock};

use crate::error::DataError;
use crate::procgen::hash;
use crate::statics::StaticTile;

pub(crate) use self::art::{is_set_down, is_underfoot, piece as city_piece, stair_of, wall_of};
pub use self::building::{BuildingKind, Fixture};
use self::canvas::{Area, Canvas, Ground, Piece, Tile};
pub(crate) use self::drawn::{check_drawing, project_drawing};
use self::layout::{Plan, Site};
pub(super) use self::manifest::CITY;
use self::manifest::{CityManifest, Program};
pub use self::people::Person;
use self::people::Register;
pub use self::plan::{
    Beyond, BuildingPlan, Filling, Leaf, Room, RoomUse, Wall, WallOpening, WallSide,
};
use super::core::{Core, SIDE};
use super::{DISTRICT_COUNT, PLAZA_HALF, Zone, palette};

/// Block side of the core.
const BLOCK: i32 = 8;

const SALT_LIVES: u64 = 0x1F83_D9AB_FB41_BD6B;

/// A building of the city, in facet tiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Building {
    /// What it is.
    pub kind: BuildingKind,
    /// What its sign says; `None` for a home.
    pub name: Option<String>,
    /// Whose it is: whoever serves there, or lives there.
    pub owner: Person,
    /// Whether whoever it belongs to is at home there, or minds it from afar and is not to be met.
    pub lived_in: bool,
    /// The storey and the tile they sleep on, where they have a bed.
    pub bedside: Option<(u8, (u16, u16))>,
    /// Tiles of its ground floor, in the room one walks into, where one stands in nobody's way.
    pub stands: Vec<(u16, u16)>,
    /// One in each of the other rooms of its ground floor, by what the room is for.
    pub nooks: Vec<(RoomUse, (u16, u16))>,
    /// The district it stands in.
    pub district: u8,
    /// Whether it was drawn by hand in `city.toml`.
    pub drawn: bool,
    /// West, north, east and south of its walls, inclusive.
    pub bounds: (u16, u16, u16, u16),
    /// Its storeys.
    pub storeys: u8,
    /// The tile just outside its door.
    pub door: (u16, u16),
    /// Where whoever serves there stands.
    pub post: Option<(u16, u16)>,
    /// Where its sign hangs, and the graphic of the sign.
    pub sign: Option<((u16, u16), u16)>,
    /// What the shard has to stand in it, on tiles kept clear for them.
    pub fixtures: Vec<(Fixture, (u16, u16))>,
    /// The rooms of its ground floor and the walls between them.
    pub plan: BuildingPlan,
    /// The same of each storey above that one gets to, the lowest first. A temple and a theatre
    /// have none: their hall is as high as the building.
    pub above: Vec<BuildingPlan>,
    /// The stairs between them: the first go up from the ground floor.
    pub stairs: Vec<Stairs>,
}

impl Building {
    /// The plan of each storey one gets to, from the ground floor. Each is [`STOREY`] over the one
    /// before it.
    pub fn storeys(&self) -> impl Iterator<Item = &BuildingPlan> {
        std::iter::once(&self.plan).chain(&self.above)
    }
}

/// Z from the floor of a storey to that of the next.
pub const STOREY: i8 = canvas::STOREY as i8;

/// Stairs from a storey to the next: straight, along a wall, a step to each tile between their two
/// ends. Over the steps but the lowest there is no floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Stairs {
    /// The tile one goes up from.
    pub foot: (u16, u16),
    /// The tile of the storey above one comes out on.
    pub head: (u16, u16),
}

/// What an open place of the city is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaceKind {
    /// The square in the middle of a district.
    Square,
    /// A garden.
    Garden,
    /// A market.
    Market,
    /// A yard.
    Yard,
    /// Beds of vegetables.
    Allotment,
    /// A graveyard.
    Graveyard,
}

/// An open place of the city, in facet tiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// What it is.
    pub kind: PlaceKind,
    /// Its name, when it has one.
    pub name: Option<String>,
    /// The district it lies in.
    pub district: u8,
    /// West, north, east and south, inclusive.
    pub bounds: (u16, u16, u16, u16),
    /// Tiles of it where one stands in nobody's way.
    pub stands: Vec<(u16, u16)>,
}

/// The city of one seed.
#[derive(Debug, Clone)]
pub(super) struct City {
    seed: u64,
    /// Facet tile of core `(0, 0)`.
    origin: (i32, i32),
    manifest: Arc<CityManifest>,
    drawn: Arc<Drawn>,
}

/// What has been laid out so far.
#[derive(Debug, Default)]
struct Drawn {
    /// District of every tile of the core, 0 where none has land or a deck covers it.
    land: OnceLock<Vec<u8>>,
    districts: [OnceLock<District>; DISTRICT_COUNT],
    buildings: OnceLock<Vec<Building>>,
    places: OnceLock<Vec<Place>>,
}

/// A district laid out, ready to have blocks cut out of it.
#[derive(Debug)]
struct District {
    plan: Plan,
    /// The first piece of each block of the canvas, column-major; one more at the end.
    blocks: Vec<u32>,
    /// West and north of the canvas, and its size, in blocks of the core.
    corner: (i32, i32),
    size: (i32, i32),
}

/// What the city needs to know of the land it stands on.
pub(super) struct Land<'a> {
    pub(super) core: &'a Core,
    /// Decks in core tiles: west, north, east, south.
    pub(super) decks: Vec<(i32, i32, i32, i32)>,
}

impl City {
    pub(super) fn new(seed: u64, origin: (i32, i32)) -> Result<Self, DataError> {
        Ok(Self {
            seed,
            origin,
            manifest: Arc::new(CityManifest::embedded()?),
            drawn: Arc::default(),
        })
    }

    /// What the district `id` is called.
    pub(super) fn district_name(&self, id: u8) -> &str {
        let index = usize::from(id).checked_sub(1);
        let spec = index.and_then(|index| self.manifest.districts.get(index));
        spec.map_or("", |spec| &spec.name)
    }

    fn land(&self, land: &Land<'_>) -> &[u8] {
        self.drawn.land.get_or_init(|| {
            let mut ids = vec![0; (SIDE * SIDE) as usize];
            for y in (0..SIDE).step_by(BLOCK as usize) {
                for x in (0..SIDE).step_by(BLOCK as usize) {
                    for (cell, zone) in (0..).zip(land.core.block_zones(x, y)) {
                        if let Zone::District(id) = zone {
                            let (x, y) = (x + cell % BLOCK, y + cell / BLOCK);
                            ids[(y * SIDE + x) as usize] = id;
                        }
                    }
                }
            }
            for &(west, north, east, south) in &land.decks {
                let core = Area::new(0, 0, SIDE - 1, SIDE - 1);
                for (x, y) in Area::new(west, north, east, south).meet(&core).tiles() {
                    ids[(y * SIDE + x) as usize] = 0;
                }
            }
            ids
        })
    }

    fn district(&self, land: &Land<'_>, id: u8) -> &District {
        self.drawn.districts[usize::from(id - 1)].get_or_init(|| self.lay_out(land, id))
    }

    fn lay_out(&self, land: &Land<'_>, id: u8) -> District {
        let ids = self.land(land);
        let of = |(x, y): Tile| {
            let inside = (0..SIDE).contains(&x) && (0..SIDE).contains(&y);
            if inside {
                ids[(y * SIDE + x) as usize]
            } else {
                0
            }
        };
        let mut area = Area::new(SIDE, SIDE, 0, 0);
        for tile in Area::new(0, 0, SIDE - 1, SIDE - 1).tiles() {
            if of(tile) == id {
                area = Area::new(
                    area.west.min(tile.0),
                    area.north.min(tile.1),
                    area.east.max(tile.0),
                    area.south.max(tile.1),
                );
            }
        }
        let mut canvas = Canvas::new(area, |tile| of(tile) == id);
        for &(west, north, east, south) in &land.decks {
            for tile in Area::new(west, north, east, south).grown(6).tiles() {
                canvas.keep(tile);
            }
        }
        let spec = &self.manifest.districts[usize::from(id) - 1];
        let mut plan = layout::plan(Site {
            seed: hash(self.seed, u64::from(id), 0, 0),
            canvas,
            core: land.core,
            center: land.core.center_of(id),
            plaza: (id == super::PLAZA_DISTRICT).then_some(PLAZA_HALF),
            spec,
            character: self.manifest.character_of(spec),
            manifest: &self.manifest,
            drawn: self.manifest.drawn_in(id),
        });
        let area = plan.canvas.area;
        let corner = (area.west.div_euclid(BLOCK), area.north.div_euclid(BLOCK));
        let size = (
            area.east.div_euclid(BLOCK) - corner.0 + 1,
            area.south.div_euclid(BLOCK) - corner.1 + 1,
        );
        let block_of = |piece: &Piece| {
            let (y, x) = piece.at;
            (x.div_euclid(BLOCK) - corner.0) * size.1 + y.div_euclid(BLOCK) - corner.1
        };
        plan.canvas
            .pieces
            .sort_by_key(|piece| (block_of(piece), *piece));
        let mut blocks = Vec::with_capacity((size.0 * size.1) as usize + 1);
        let mut next = 0;
        for block in 0..=size.0 * size.1 {
            while plan
                .canvas
                .pieces
                .get(next)
                .is_some_and(|it| block_of(it) < block)
            {
                next += 1;
            }
            blocks.push(next as u32);
        }
        District {
            plan,
            blocks,
            corner,
            size,
        }
    }

    /// The ground of core tile `(x, y)` of the district `id`.
    pub(super) fn ground(&self, land: &Land<'_>, id: u8, tile: Tile) -> &'static [u16; 4] {
        match self.district(land, id).plan.canvas.ground(tile) {
            Ground::Cobbles => &palette::COBBLES,
            Ground::Flagstone => &palette::FLAGSTONE,
            Ground::Dirt => &palette::DIRT,
            Ground::Grass => &palette::GRASS,
            Ground::Water => &palette::WATER,
        }
    }

    /// What stands on the 8x8 block whose north-west tile is core `(x, y)` in the district `id`.
    pub(super) fn statics(
        &self,
        land: &Land<'_>,
        id: u8,
        (x, y): Tile,
    ) -> impl Iterator<Item = StaticTile> + '_ {
        let district = self.district(land, id);
        let (column, row) = (x / BLOCK - district.corner.0, y / BLOCK - district.corner.1);
        let (columns, rows) = district.size;
        let inside = (0..columns).contains(&column) && (0..rows).contains(&row);
        let block = (column * rows + row) as usize;
        let range = if inside {
            district.blocks[block] as usize..district.blocks[block + 1] as usize
        } else {
            0..0
        };
        district.plan.canvas.pieces[range]
            .iter()
            .map(|piece| StaticTile {
                id: piece.id,
                x: piece.at.1.rem_euclid(BLOCK) as u8,
                y: piece.at.0.rem_euclid(BLOCK) as u8,
                z: piece.z,
                hue: 0,
            })
    }

    /// Everything that stands in the city, by id: whether it stops whoever walks into it.
    #[cfg(test)]
    pub(super) fn static_ids(
        &self,
        land: &Land<'_>,
    ) -> std::collections::BTreeMap<u16, (bool, u8)> {
        let mut ids = std::collections::BTreeMap::new();
        for id in 1..=DISTRICT_COUNT as u8 {
            for piece in &self.district(land, id).plan.canvas.pieces {
                let on = piece.z.rem_euclid(STOREY) as u8;
                let (_, highest) = ids.entry(piece.id).or_default();
                let highest = on.max(*highest);
                ids.insert(piece.id, (!art::is_underfoot(piece.id), highest));
            }
        }
        ids
    }

    fn facet(&self, (x, y): Tile) -> (u16, u16) {
        ((self.origin.0 + x) as u16, (self.origin.1 + y) as u16)
    }

    fn bounds(&self, area: Area) -> (u16, u16, u16, u16) {
        let (west, north) = self.facet((area.west, area.north));
        let (east, south) = self.facet((area.east, area.south));
        (west, north, east, south)
    }

    /// Every building of the city, district by district.
    pub(super) fn buildings(&self, land: &Land<'_>) -> &[Building] {
        self.drawn.buildings.get_or_init(|| {
            let mut register = Register::new(&self.manifest, self.seed);
            let mut served = [0; BuildingKind::ALL.len()];
            let mut buildings = Vec::new();
            for id in 1..=DISTRICT_COUNT as u8 {
                let laid = &self.district(land, id).plan;
                let beds = people::beds(laid);
                let Plan {
                    canvas,
                    above,
                    buildings: raised_here,
                    ..
                } = laid;
                for raised in raised_here {
                    let design = &raised.design;
                    let public = !design.kind.is_home();
                    let drawn = design.drawn.as_ref().map(|it| it.name.clone());
                    let name = drawn.or_else(|| {
                        public.then(|| {
                            let nth = &mut served[design.kind as usize];
                            *nth += 1;
                            self.name(design.kind, *nth - 1, id)
                        })
                    });
                    let mut dice = canvas::Dice::new(self.seed, SALT_LIVES, raised.step);
                    let lived_in = public || dice.chance(self.manifest.residents);
                    let bedside = people::bedside(laid, &beds, raised);
                    let stands = people::indoors(canvas, raised, &mut dice);
                    let plan = plan::of(canvas, raised_here, raised, |tile| self.facet(tile));
                    let nooks = people::nooks(canvas, raised, &plan).into_iter();
                    let lot = design.lot;
                    // The walls of the north and west sides stand one tile out.
                    let walls = Area::new(lot.west - 1, lot.north - 1, lot.east, lot.south);
                    buildings.push(Building {
                        kind: design.kind,
                        name,
                        owner: register.next(),
                        lived_in,
                        bedside: bedside.map(|(storey, tile)| (storey, self.facet(tile))),
                        stands: stands.into_iter().map(|tile| self.facet(tile)).collect(),
                        nooks: nooks
                            .map(|(usage, tile)| (usage, self.facet(tile)))
                            .collect(),
                        district: id,
                        drawn: design.drawn.is_some(),
                        bounds: self.bounds(walls),
                        storeys: design.storeys as u8,
                        door: self.facet(raised.step),
                        post: raised.post.map(|tile| self.facet(tile)),
                        sign: raised.sign.map(|(tile, sign)| (self.facet(tile), sign)),
                        fixtures: raised
                            .fixtures
                            .iter()
                            .map(|&(fixture, tile)| (fixture, self.facet(tile)))
                            .collect(),
                        plan,
                        above: above
                            .iter()
                            .take(raised.stairs.len())
                            .map(|it| plan::of(it, raised_here, raised, |tile| self.facet(tile)))
                            .collect(),
                        stairs: raised
                            .stairs
                            .iter()
                            .map(|it| Stairs {
                                foot: self.facet(it.foot),
                                head: self.facet(it.head()),
                            })
                            .collect(),
                    });
                }
            }
            buildings
        })
    }

    fn name(&self, kind: BuildingKind, nth: usize, district: u8) -> String {
        let spec = self.manifest.building(kind);
        spec.map_or_else(String::new, |spec| {
            spec.names
                .get(nth)
                .cloned()
                .unwrap_or_else(|| format!("{}, {}", spec.title, self.district_name(district)))
        })
    }

    /// Every square, garden and other open place of the city, district by district.
    pub(super) fn places(&self, land: &Land<'_>) -> &[Place] {
        self.drawn.places.get_or_init(|| {
            let mut places = Vec::new();
            for (id, spec) in (1..).zip(&self.manifest.districts) {
                let plan = &self.district(land, id).plan;
                let stands = |area: Area| {
                    let mut dice = canvas::Dice::new(self.seed, SALT_LIVES, area.middle());
                    let stands = people::outdoors(&plan.canvas, area, &mut dice);
                    stands.into_iter().map(|tile| self.facet(tile)).collect()
                };
                places.push(Place {
                    kind: PlaceKind::Square,
                    name: Some(spec.square.clone()),
                    district: id,
                    bounds: self.bounds(plan.square),
                    stands: stands(plan.square),
                });
                places.extend(plan.places.iter().filter_map(|&(program, area)| {
                    let kind = match program {
                        Program::Garden => PlaceKind::Garden,
                        Program::Market => PlaceKind::Market,
                        Program::Yard => PlaceKind::Yard,
                        Program::Allotment => PlaceKind::Allotment,
                        Program::Graveyard => PlaceKind::Graveyard,
                        Program::Terrace | Program::Estate => return None,
                    };
                    Some(Place {
                        kind,
                        name: None,
                        district: id,
                        bounds: self.bounds(area),
                        stands: stands(area),
                    })
                }));
            }
            places
        })
    }
}
