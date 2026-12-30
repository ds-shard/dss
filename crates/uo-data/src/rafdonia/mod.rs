//! Rafdonia (RFC-0033 §1): the island facet, generated block by block.
//!
//! A [`ISLAND_SIDE`]-tile island sits in the middle of a facet of sea. From the centre out:
//!
//! - **The walled core** ([`CORE_SIDE`] tiles square): a flat city of thirteen districts on
//!   islands, cut by rivers and canals after the plan of Recife of 1906 (`chart.rs`), the same on
//!   every island. Water separates every district from every other, a moat runs inside the
//!   wall, and bridges are the only way from one district to the next (forced crossings). Four
//!   gate bridges cross the wall and the moat. District 1 holds the Dimensional Plaza ([`RafdoniaTerrain::plaza`]).
//! - **The wild ring** (`wilds.rs`): a plain with rivers, mangroves by the tide and sands along
//!   the sea, closed by hills, after the land round Recife. Meadows (herbs), forests (lumber) and
//!   rocky ground (boulders to mine) lie over it, with ruins scattered about, and roads lead out
//!   of the four gates.
//! - **The grey perimeter**: where the witch's miasma ([`RafdoniaTerrain::miasma`]) reaches
//!   [`MIASMA_GREY_THRESHOLD`], the ground turns grey. It runs all round the coast and
//!   swells inland at Bipron, the exile zone on the south coast.
//!
//! Like [`crate::FractalTerrain`], everything is integer math on SplitMix64 hashes
//! (`procgen.rs`), so a seed yields the same tiles on every platform, in any request
//! order. The bridges are planned once in [`RafdoniaTerrain::new`]; every query after that
//! is a pure function of the tile. Land is worked out a whole block at a time, statics only
//! on the tiles where something can stand.

mod bridges;
mod chart;
mod city;
mod core;
pub(crate) mod palette;
#[cfg(test)]
mod tests;
mod wilds;

use uo_types::Point3D;

use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
use crate::procgen::{FractalConfig, FractalTerrain, WATER_Z, hash};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range, validate_dimensions};

pub(crate) use self::chart::{Course, fill, stroke};
pub use self::city::{
    Beyond, Building, BuildingKind, BuildingPlan, Filling, Fixture, Leaf, Person, Place, PlaceKind,
    Room, RoomUse, STOREY, Stairs, Wall, WallOpening, WallSide,
};
use self::city::{City, Land};
pub(crate) use self::city::{check_drawing, city_piece, project_drawing};
use self::city::{is_set_down, is_underfoot, stair_of, wall_of};
use self::core::Core;
use self::wilds::{FREE, Lie, Wilds};

/// The version of what [`RafdoniaTerrain`] grows. Raise it whenever its documents and a seed come
/// to give another island (RFC-0068 §1).
pub const RAFDONIA_VERSION: u32 = 2;

/// Side of the island's square, in tiles. A facet must be at least this big on both axes.
pub const ISLAND_SIDE: u16 = 2400;
/// Side of the walled core, in tiles.
pub const CORE_SIDE: u16 = core::SIDE as u16;
/// Number of districts in the core, numbered `1..=DISTRICT_COUNT`.
pub const DISTRICT_COUNT: usize = 13;
/// The district that holds the Dimensional Plaza.
pub const PLAZA_DISTRICT: u8 = 1;
/// Miasma at and above which a cell is grey: the ground is grey there and the shard dims
/// and greys the view of whoever stands in it.
pub const MIASMA_GREY_THRESHOLD: u8 = 128;
/// Graphics of the boulders on the wild ring's rocky ground, where ore is mined.
pub const BOULDERS: [u16; 4] = palette::BOULDERS;

/// Island-local tile of the island's centre.
const CENTER: i32 = ISLAND_SIDE as i32 / 2;
/// Island-local tile of the core's north-west corner.
const CORE_MIN: i32 = CENTER - core::SIDE / 2;
/// Mean radius of the coastline.
const SHORE_RADIUS: i32 = 1100;
/// Largest displacement of the coastline by its warp noise.
const COAST_WARP: i64 = 96;
/// Width of the beach inside the coastline.
const BEACH_WIDTH: i32 = 8;
/// The miasma starts rising this far inside the coastline...
const MIASMA_BAND: i32 = 150;
/// ...and reaches its full strength over this many tiles.
const MIASMA_RAMP: i32 = 64;
/// Centre of Bipron, island-local, on the south coast where the wild ring is widest: the
/// miasma swells inland around it.
const BIPRON: (i32, i32) = (800, 2240);
/// Reach of Bipron's miasma from its centre.
const BIPRON_RADIUS: i32 = 330;
/// Highest Z of the rolls of the open plain.
const RELIEF_Z: i32 = 8;
/// Of the height of a hill, the share its rolls add at most: one in this many.
const RELIEF_SHARE: i32 = 3;
/// Hills flatten to Z 0 over this many tiles towards the wall and the beach.
const RELIEF_RAMP: i32 = 64;
/// Half side of the Dimensional Plaza around the seed of district 1.
const PLAZA_HALF: i32 = 24;
/// Ruins are placed one per square of this many tiles at most.
const RUIN_SECTOR: u32 = 64;
/// Percentage of sectors that hold a ruin.
const RUIN_PERCENT: u64 = 22;
/// Percentage of a ruin's outline still standing.
const RUIN_STANDING: u64 = 70;
/// Trees, and rushes besides, per thousand tiles of mangrove.
const MANGROVE_PERMILLE: [u64; 2] = [110, 100];
/// Palms per thousand tiles of sand.
const PALM_PERMILLE: u64 = 14;
/// Rocks per thousand tiles of reef.
const REEF_PERMILLE: u64 = 450;
/// Tiles round a gate's deck where nothing stands.
const GATE_CLEARANCE: u16 = 12;
/// Trees per thousand forest tiles.
const TREE_PERMILLE: u64 = 100;
/// Boulders per thousand rocky tiles.
const BOULDER_PERMILLE: u64 = 60;
/// Herbs per thousand meadow tiles.
const HERB_PERMILLE: u64 = 15;

const SALT_COAST_X: u64 = 0x2F0F_5A8B_0C2D_9E11;
const SALT_COAST_Y: u64 = 0x7C3A_91E4_55D0_B6A3;
const SALT_RELIEF: u64 = 0x4A1D_C0FF_EE15_8E77;
const SALT_COVER: u64 = 0x1B87_3593_CC9E_2D51;
const SALT_VARIANT: u64 = 0x6C62_272E_07BB_0142;
const SALT_SCATTER: u64 = 0x85EB_CA6B_C2B2_AE35;
const SALT_PICK: u64 = 0x27D4_EB2F_1656_67C5;
const SALT_RUIN: u64 = 0x1656_67B1_9E37_79F9;
const SALT_RUIN_GAP: u64 = 0xD6E8_FEB8_6659_FD93;

/// What a tile of Rafdonia is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Zone {
    /// Open sea, off the island or past its coast.
    Sea,
    /// The beach.
    Shore,
    /// Grey ground: the miasma is at or above [`MIASMA_GREY_THRESHOLD`].
    Miasma,
    /// The wild ring between the walls and the grey perimeter.
    Wild,
    /// The city wall.
    Wall,
    /// Water inside the walls: rivers, canals and the moat.
    Canal,
    /// A river outside the walls.
    River,
    /// A bridge deck (over water, the wall of a gate, or the land at its ends).
    Bridge,
    /// Land of a district (`1..=DISTRICT_COUNT`).
    District(u8),
}

/// A district of the walled core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct District {
    /// `1..=DISTRICT_COUNT`.
    pub id: u8,
    /// Facet tile at the heart of the district (always its own land, at Z 0).
    pub center: (u16, u16),
}

/// A bridge deck: the only way between two districts, or through a gate in the wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bridge {
    /// The district it leaves, or `None` for a gate (it leaves the wild ring).
    pub from: Option<u8>,
    /// The district it reaches.
    pub to: u8,
    /// Westmost facet column of the deck.
    pub west: u16,
    /// Northmost facet row of the deck.
    pub north: u16,
    /// Eastmost facet column (inclusive).
    pub east: u16,
    /// Southmost facet row (inclusive).
    pub south: u16,
}

impl Bridge {
    /// Whether facet tile `(x, y)` is on the deck.
    #[must_use]
    pub fn contains(&self, x: u16, y: u16) -> bool {
        (self.west..=self.east).contains(&x) && (self.north..=self.south).contains(&y)
    }
}

/// The Rafdonia generator (see the module docs).
///
/// Besides tiles it answers questions a shard asks about the island itself: [`Self::zone`],
/// [`Self::miasma`] / [`Self::cell_miasma`] and [`Self::plaza`]. [`crate::ClientData::mount`]
/// takes it as an `Arc<dyn TerrainSource>`, which hides those, so a shard keeps its own
/// concrete `Arc<RafdoniaTerrain>` and mounts a clone of it.
#[derive(Debug, Clone)]
pub struct RafdoniaTerrain {
    seed: u64,
    width: u16,
    height: u16,
    /// Facet tile of the island's north-west corner.
    origin: (i32, i32),
    coast_x: FractalTerrain,
    coast_y: FractalTerrain,
    relief: FractalTerrain,
    cover: FractalTerrain,
    core: Core,
    wilds: Wilds,
    districts: [District; DISTRICT_COUNT],
    bridges: Vec<Bridge>,
    city: City,
}

/// Ground of the wild ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cover {
    Rocky,
    Meadow,
    Forest,
}

impl Cover {
    /// The ground where the cover noise is `height` and the hills of the map rise `hill`: woods
    /// and bare rock on the hills, meadows on the plain.
    fn of(height: u32, hill: i32) -> Self {
        let (rocky, wooded) = if hill >= 12 { (440, 520) } else { (400, 620) };
        match height {
            _ if height < rocky => Self::Rocky,
            _ if height < wooded => Self::Meadow,
            _ => Self::Forest,
        }
    }
}

/// The outline of a ruin in facet tiles, inclusive.
#[derive(Debug, Clone, Copy)]
struct Ruin {
    west: u32,
    north: u32,
    east: u32,
    south: u32,
    /// The eastern tile of the two-tile doorway in the south side.
    door: u32,
}

/// The documents [`RafdoniaTerrain`] is grown from that are not places, each with its name.
pub(crate) const DOCUMENTS: [(&str, &str); 2] = [("chart", chart::CHART), ("city", city::CITY)];

impl RafdoniaTerrain {
    /// Rafdonia from `seed`, in the middle of a `width`x`height`-tile facet of sea (for
    /// facet 0, pass `Facet::Felucca.dimensions()` so exports stay readable by clients).
    ///
    /// # Errors
    /// A dimension is not a non-zero multiple of 8 or is smaller than [`ISLAND_SIDE`], or
    /// the seed's layout leaves a district without a bridge to the plaza, a side of the
    /// wall without a gate, a district centre off its own land, or the plaza not wholly on
    /// the land of district [`PLAZA_DISTRICT`].
    pub fn new(seed: u64, width: u16, height: u16) -> Result<Self, DataError> {
        if width < ISLAND_SIDE || height < ISLAND_SIDE {
            return Err(DataError::Malformed {
                what: format!(
                    "Rafdonia needs a facet of at least {ISLAND_SIDE}x{ISLAND_SIDE} tiles, got {width}x{height}"
                ),
            });
        }
        let side = LAND_BLOCK_SIDE as u16;
        let origin = (
            i32::from((width - ISLAND_SIDE) / 2 / side * side),
            i32::from((height - ISLAND_SIDE) / 2 / side * side),
        );
        let noise = |salt: u64, base_shift: u8, octaves: u8| {
            let config = FractalConfig {
                base_shift,
                octaves,
                ..FractalConfig::default()
            };
            FractalTerrain::with_config(seed ^ salt, width, height, config)
        };
        let core = Core::new()?;
        let mut districts = [District {
            id: 0,
            center: (0, 0),
        }; DISTRICT_COUNT];
        for (index, district) in districts.iter_mut().enumerate() {
            let id = index as u8 + 1;
            let (x, y) = core.center_of(id);
            *district = District {
                id,
                center: (
                    (origin.0 + CORE_MIN + x) as u16,
                    (origin.1 + CORE_MIN + y) as u16,
                ),
            };
        }
        let mut terrain = Self {
            seed,
            width,
            height,
            origin,
            coast_x: noise(SALT_COAST_X, 9, 3)?,
            coast_y: noise(SALT_COAST_Y, 9, 3)?,
            relief: noise(SALT_RELIEF, 7, 3)?,
            cover: noise(SALT_COVER, 6, 2)?,
            core,
            wilds: Wilds::new()?,
            districts,
            bridges: Vec::new(),
            city: City::new(seed, (origin.0 + CORE_MIN, origin.1 + CORE_MIN))?,
        };
        validate_dimensions(&terrain)?;
        terrain.bridges = bridges::plan(&terrain)?;
        terrain.check_landing()?;
        Ok(terrain)
    }

    /// Every district centre stands on its own land and the whole plaza on the land of
    /// [`PLAZA_DISTRICT`] (no water, wall or deck): explorers arrive there, so a seed that
    /// breaks either is rejected rather than generated.
    fn check_landing(&self) -> Result<(), DataError> {
        let malformed = |what: String| DataError::Malformed {
            what: format!("Rafdonia seed {:#x}: {what}", self.seed),
        };
        for district in &self.districts {
            let (x, y) = district.center;
            let zone = self.zone(x, y);
            if zone != Zone::District(district.id) {
                return Err(malformed(format!(
                    "the centre of district {} at ({x}, {y}) is {zone:?}",
                    district.id
                )));
            }
        }
        let (w, n, e, s) = self.plaza_bounds();
        for y in n..=s {
            for x in w..=e {
                let zone = self.zone(x, y);
                if zone != Zone::District(PLAZA_DISTRICT) {
                    return Err(malformed(format!("the plaza at ({x}, {y}) is {zone:?}")));
                }
            }
        }
        Ok(())
    }

    /// The seed this generator was built from.
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Facet tile of the island square's north-west corner.
    #[must_use]
    pub fn origin(&self) -> (u16, u16) {
        (self.origin.0 as u16, self.origin.1 as u16)
    }

    /// The thirteen districts, district `n` at index `n - 1`.
    #[must_use]
    pub fn districts(&self) -> &[District] {
        &self.districts
    }

    /// Every bridge: district bridges first, then the four gates (north, east, south, west).
    #[must_use]
    pub fn bridges(&self) -> &[Bridge] {
        &self.bridges
    }

    /// The centre of the Dimensional Plaza, where explorers arrive.
    #[must_use]
    pub fn plaza(&self) -> Point3D {
        let (x, y) = self.districts[usize::from(PLAZA_DISTRICT - 1)].center;
        Point3D::new(x, y, 0)
    }

    /// `(west, north, east, south)` facet tiles of the plaza, inclusive.
    #[must_use]
    pub fn plaza_bounds(&self) -> (u16, u16, u16, u16) {
        let (x, y) = self.districts[usize::from(PLAZA_DISTRICT - 1)].center;
        let half = PLAZA_HALF as u16;
        (x - half, y - half, x + half, y + half)
    }

    /// What lies at facet tile `(x, y)`.
    #[must_use]
    pub fn zone(&self, x: u16, y: u16) -> Zone {
        if self.bridges.iter().any(|bridge| bridge.contains(x, y)) {
            return Zone::Bridge;
        }
        let (lx, ly) = self.local(x, y);
        self.base_zone(lx, ly)
    }

    /// The district whose land (bridges excluded) is at facet tile `(x, y)`.
    #[must_use]
    pub fn district_at(&self, x: u16, y: u16) -> Option<u8> {
        match self.zone(x, y) {
            Zone::District(id) => Some(id),
            _ => None,
        }
    }

    /// What a district (`1..=DISTRICT_COUNT`) is called.
    #[must_use]
    pub fn district_name(&self, id: u8) -> &str {
        self.city.district_name(id)
    }

    /// Every building of the city, district by district.
    #[must_use]
    pub fn buildings(&self) -> &[Building] {
        self.city.buildings(&self.land())
    }

    /// Every square, garden and other open place of the city, district by district.
    #[must_use]
    pub fn places(&self) -> &[Place] {
        self.city.places(&self.land())
    }

    /// The land the city stands on.
    fn land(&self) -> Land<'_> {
        let decks = self.bridges.iter().map(|deck| {
            let (west, north) = self.local(deck.west, deck.north);
            let (east, south) = self.local(deck.east, deck.south);
            (
                west - CORE_MIN,
                north - CORE_MIN,
                east - CORE_MIN,
                south - CORE_MIN,
            )
        });
        Land {
            core: &self.core,
            decks: decks.collect(),
        }
    }

    /// The witch's miasma at facet tile `(x, y)`: 0 inside the walls and over the wild
    /// ring, rising towards the coast and around Bipron to 255, and 255 over the sea.
    /// Grey from [`MIASMA_GREY_THRESHOLD`] up.
    #[must_use]
    pub fn miasma(&self, x: u16, y: u16) -> u8 {
        let (lx, ly) = self.local(x, y);
        if !in_island(lx, ly) {
            return u8::MAX;
        }
        if in_core(lx, ly) {
            return 0;
        }
        self.miasma_at(lx, ly, self.radius(lx, ly))
    }

    /// The miasma of the 8x8 cell (block) `cell` (RFC-0009 cells): the miasma at its middle
    /// tile, so every tile of a cell agrees on whether it is grey.
    #[must_use]
    pub fn cell_miasma(&self, cell: BlockPos) -> u8 {
        let (x, y) = cell.origin();
        let half = LAND_BLOCK_SIDE as u16 / 2;
        self.miasma(x.saturating_add(half), y.saturating_add(half))
    }

    /// Island-local coordinates of facet tile `(x, y)`.
    fn local(&self, x: u16, y: u16) -> (i32, i32) {
        (i32::from(x) - self.origin.0, i32::from(y) - self.origin.1)
    }

    /// Island-local tile of the core's north-west corner.
    fn core_origin(&self) -> (i32, i32) {
        (CORE_MIN, CORE_MIN)
    }

    /// Distance of island-local `(lx, ly)` from the island's centre through the coast warp,
    /// so that the coastline (`SHORE_RADIUS`) wanders.
    fn radius(&self, lx: i32, ly: i32) -> i32 {
        let (fx, fy) = ((lx + self.origin.0) as u32, (ly + self.origin.1) as u32);
        warped_radius(
            (lx, ly),
            self.coast_x.height(fx, fy),
            self.coast_y.height(fx, fy),
        )
    }

    /// Miasma outside the core at island-local `(lx, ly)`, `r` being its [`Self::radius`].
    fn miasma_at(&self, lx: i32, ly: i32, r: i32) -> u8 {
        let ramp = |depth: i32| (depth.clamp(0, MIASMA_RAMP) * 255 / MIASMA_RAMP) as u8;
        let coast = ramp(r - (SHORE_RADIUS - MIASMA_BAND));
        let bipron = ramp(BIPRON_RADIUS - core::distance((lx, ly), BIPRON) as i32);
        coast.max(bipron)
    }

    /// What lies at island-local `(lx, ly)`, bridges aside.
    pub(super) fn base_zone(&self, lx: i32, ly: i32) -> Zone {
        if !in_island(lx, ly) {
            return Zone::Sea;
        }
        if in_core(lx, ly) {
            return self.core.zone(lx - CORE_MIN, ly - CORE_MIN);
        }
        self.ring_zone(lx, ly, self.radius(lx, ly))
    }

    /// What lies outside the core at island-local `(lx, ly)`, `r` being its [`Self::radius`].
    fn ring_zone(&self, lx: i32, ly: i32, r: i32) -> Zone {
        if r >= SHORE_RADIUS {
            Zone::Sea
        } else if r >= SHORE_RADIUS - BEACH_WIDTH {
            Zone::Shore
        } else if self.wilds.land(lx, ly) == wilds::Land::River {
            Zone::River
        } else if self.miasma_at(lx, ly, r) >= MIASMA_GREY_THRESHOLD {
            Zone::Miasma
        } else {
            Zone::Wild
        }
    }

    /// Land of the block at facet tile `(ox, oy)` in the core.
    fn city_land(&self, ox: u16, oy: u16) -> [LandCell; LAND_CELLS] {
        let (lx, ly) = self.local(ox, oy);
        let zones = self.core.block_zones(lx - CORE_MIN, ly - CORE_MIN);
        let land = self.land();
        self.paint(ox, oy, |cell, x, y| match zones[cell] {
            Zone::Canal => (&palette::WATER, WATER_Z),
            Zone::District(id) => {
                let (lx, ly) = self.local(x, y);
                (
                    self.city.ground(&land, id, (lx - CORE_MIN, ly - CORE_MIN)),
                    0,
                )
            }
            _ => (&palette::COBBLES, 0),
        })
    }

    /// Land of the block at facet tile `(ox, oy)` on the island outside the core.
    fn ring_land(&self, ox: u16, oy: u16) -> [LandCell; LAND_CELLS] {
        let (lx, ly) = self.local(ox, oy);
        if past_the_coast(lx, ly) {
            return self.sea(ox, oy);
        }
        let (fx, fy) = (u32::from(ox), u32::from(oy));
        let coast_x = self.coast_x.block_heights(fx, fy);
        let coast_y = self.coast_y.block_heights(fx, fy);
        let relief = self.relief.block_heights(fx, fy);
        let cover = self.cover.block_heights(fx, fy);
        self.paint(ox, oy, |cell, x, y| {
            let (lx, ly) = self.local(x, y);
            let r = warped_radius((lx, ly), coast_x[cell], coast_y[cell]);
            let zone = self.ring_zone(lx, ly, r);
            if zone == Zone::Shore {
                return (&palette::SAND, 0);
            } else if !matches!(zone, Zone::Miasma | Zone::Wild) {
                return (&palette::WATER, WATER_Z);
            }
            let lie = self.wilds.lie(lx, ly);
            let z = hill(lx, ly, r, relief[cell], lie);
            let grey = zone == Zone::Miasma;
            let ids = match self.wilds.land(lx, ly) {
                // Sand where a road fords a river, and earth where it does not.
                wilds::Land::Road if lie.ease == 0 => &palette::SAND,
                wilds::Land::Road => &palette::DIRT,
                _ if grey => &palette::ASH,
                wilds::Land::Mangrove if cover[cell] < 500 => &palette::DIRT,
                wilds::Land::Mangrove => &palette::GRASS,
                wilds::Land::Sands if cover[cell] < 600 => &palette::SAND,
                wilds::Land::Sands => &palette::GRASS,
                _ => match Cover::of(cover[cell], lie.hill) {
                    Cover::Rocky => &palette::DIRT,
                    Cover::Meadow => &palette::GRASS,
                    Cover::Forest => &palette::FOREST,
                },
            };
            (ids, z)
        })
    }

    /// Land of a block of open sea at facet tile `(ox, oy)`.
    fn sea(&self, ox: u16, oy: u16) -> [LandCell; LAND_CELLS] {
        self.paint(ox, oy, |_, _, _| (&palette::WATER, WATER_Z))
    }

    /// The block at facet tile `(ox, oy)` with the palette and Z that `ground` gives for each
    /// cell and its facet tile.
    fn paint(
        &self,
        ox: u16,
        oy: u16,
        ground: impl Fn(usize, u16, u16) -> (&'static [u16; 4], i8),
    ) -> [LandCell; LAND_CELLS] {
        std::array::from_fn(|cell| {
            let (x, y) = (ox + cell as u16 % 8, oy + cell as u16 / 8);
            let (ids, z) = ground(cell, x, y);
            LandCell {
                id: ids[self.variant(x, y)],
                z,
            }
        })
    }

    /// The ruin of the sector facet tile `(fx, fy)` lies in, if it holds one.
    fn ruin(&self, fx: u32, fy: u32) -> Option<Ruin> {
        let (sx, sy) = (fx / RUIN_SECTOR, fy / RUIN_SECTOR);
        let h = hash(self.seed, SALT_RUIN, u64::from(sx), u64::from(sy));
        if h % 100 >= RUIN_PERCENT {
            return None;
        }
        let w = 8 + ((h >> 8) % 13) as u32;
        let d = 8 + ((h >> 16) % 13) as u32;
        let west = sx * RUIN_SECTOR + 4 + ((h >> 24) % u64::from(RUIN_SECTOR - 8 - w)) as u32;
        let north = sy * RUIN_SECTOR + 4 + ((h >> 40) % u64::from(RUIN_SECTOR - 8 - d)) as u32;
        Some(Ruin {
            west,
            north,
            east: west + w - 1,
            south: north + d - 1,
            door: west + w / 2,
        })
    }

    /// Whether a wall of `ruin` still stands at facet `(fx, fy)`: its outline, with a doorway
    /// in the middle of its south side and gaps where it fell.
    fn ruin_stands(&self, ruin: Ruin, fx: u32, fy: u32) -> bool {
        if !(ruin.west..=ruin.east).contains(&fx) || !(ruin.north..=ruin.south).contains(&fy) {
            return false;
        }
        let outline = fx == ruin.west || fx == ruin.east || fy == ruin.north || fy == ruin.south;
        let door = fy == ruin.south && (fx == ruin.door || fx + 1 == ruin.door);
        outline
            && !door
            && hash(self.seed, SALT_RUIN_GAP, u64::from(fx), u64::from(fy)) % 100 < RUIN_STANDING
    }

    /// Id and Z of what stands on facet tile `(x, y)` outside the core, off the decks: a piece
    /// of the sector's `ruin`, or what grows or lies on that ground. Most tiles hold nothing, so
    /// the cheap questions come first and the zone last.
    fn wild_static(&self, x: u16, y: u16, ruin: Option<Ruin>) -> Option<(u16, i8)> {
        let (fx, fy) = (u32::from(x), u32::from(y));
        let (lx, ly) = self.local(x, y);
        let land = self.wilds.land(lx, ly);
        let roll = hash(self.seed, SALT_SCATTER, u64::from(x), u64::from(y)) % 1000;
        // What stands there, how many to a thousand tiles, and in which zone.
        let (ids, permille, zone) = match land {
            wilds::Land::River | wilds::Land::Road => return None,
            wilds::Land::Reef => (&palette::BOULDERS, REEF_PERMILLE, Zone::Sea),
            wilds::Land::Mangrove if roll < MANGROVE_PERMILLE[0] => {
                (&palette::TREES, MANGROVE_PERMILLE[0], Zone::Wild)
            }
            wilds::Land::Mangrove => {
                let both = MANGROVE_PERMILLE[0] + MANGROVE_PERMILLE[1];
                (&palette::RUSHES, both, Zone::Wild)
            }
            _ if ruin.is_some_and(|ruin| self.ruin_stands(ruin, fx, fy)) => {
                (&palette::RUINS, 1000, Zone::Wild)
            }
            wilds::Land::Sands => (&palette::PALMS, PALM_PERMILLE, Zone::Wild),
            wilds::Land::Open => {
                if roll >= TREE_PERMILLE.max(BOULDER_PERMILLE).max(HERB_PERMILLE) {
                    return None;
                }
                let hill = self.wilds.lie(lx, ly).hill;
                let (ids, permille) = match Cover::of(self.cover.height(fx, fy), hill) {
                    Cover::Rocky => (&palette::BOULDERS, BOULDER_PERMILLE),
                    Cover::Meadow => (&palette::HERBS, HERB_PERMILLE),
                    Cover::Forest => (&palette::TREES, TREE_PERMILLE),
                };
                (ids, permille, Zone::Wild)
            }
        };
        if roll >= permille {
            return None;
        }
        let r = self.radius(lx, ly);
        if self.ring_zone(lx, ly, r) != zone || self.is_before_a_gate(x, y) {
            return None;
        }
        let pick = (hash(self.seed, SALT_PICK, u64::from(x), u64::from(y)) & 3) as usize;
        let z = if zone == Zone::Sea {
            WATER_Z
        } else {
            let relief = self.relief.height(fx, fy);
            hill(lx, ly, r, relief, self.wilds.lie(lx, ly))
        };
        Some((ids[pick], z))
    }

    /// Whether facet tile `(x, y)` lies just outside a gate, where nothing may shut it.
    fn is_before_a_gate(&self, x: u16, y: u16) -> bool {
        let near = |low: u16, high: u16, at: u16| {
            (low.saturating_sub(GATE_CLEARANCE)..=high.saturating_add(GATE_CLEARANCE)).contains(&at)
        };
        let mut gates = self.bridges.iter().filter(|it| it.from.is_none());
        gates.any(|it| near(it.west, it.east, x) && near(it.north, it.south, y))
    }

    /// Which of a palette's four ids facet tile `(x, y)` shows.
    fn variant(&self, x: u16, y: u16) -> usize {
        (hash(self.seed, SALT_VARIANT, u64::from(x), u64::from(y)) & 3) as usize
    }

    /// Whether the block at facet tile `(ox, oy)` lies off the island's square, where every
    /// tile is open sea with nothing on it. Four fifths of a facet of Felucca's size are, and
    /// blocks there skip the island's noise. The square starts and ends on block borders, so
    /// no block is half in it.
    fn is_open_sea(&self, ox: u16, oy: u16) -> bool {
        let (lx, ly) = self.local(ox, oy);
        !in_island(lx, ly)
    }

    fn check(&self, pos: BlockPos) -> Result<(u16, u16), DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        Ok(pos.origin())
    }
}

/// Whether the static `id` is one the island lays for people to walk on or through: a bridge's
/// deck, a building's floor, flowers and crops.
#[must_use]
pub fn is_walked_on(id: u16) -> bool {
    palette::DECK.contains(&id) || palette::RUSHES.contains(&id) || is_underfoot(id)
}

/// Whether the static `id` is one the city lays on tables and counters, a few high.
#[must_use]
pub fn is_on_a_table(id: u16) -> bool {
    is_set_down(id)
}

/// What the static `id` is built of, as `city.toml` calls it, if it is a wall of a building.
#[must_use]
pub fn wall_material(id: u16) -> Option<&'static str> {
    wall_of(id)
}

/// Whether the static `id` is one of stairs, 5 high, and if so whether one stands half way up it, as
/// on a step, and not on top of it, as on the blocks beneath.
#[must_use]
pub fn is_step(id: u16) -> Option<bool> {
    stair_of(id)
}

/// Distance of island-local `(lx, ly)` from the island's centre once the coast noises
/// `(x, y)` have displaced it by up to [`COAST_WARP`] on each axis.
fn warped_radius((lx, ly): (i32, i32), x: u32, y: u32) -> i32 {
    let shift = |height: u32| (i64::from(height) - 512) * COAST_WARP / 512;
    let dx = i64::from(lx - CENTER) + shift(x);
    let dy = i64::from(ly - CENTER) + shift(y);
    (dx * dx + dy * dy).unsigned_abs().isqrt() as i32
}

/// Whether the block at island-local `(lx, ly)`, outside the core, is open sea however far the
/// coast warp moves its tiles.
fn past_the_coast(lx: i32, ly: i32) -> bool {
    // The centre is on a block border, so on each axis a block lies on one side of it.
    let nearest = |v: i32| {
        let ends = [v, v + LAND_BLOCK_SIDE as i32 - 1].map(|v| i64::from(v - CENTER).abs());
        (ends[0].min(ends[1]) - COAST_WARP).max(0)
    };
    let (dx, dy) = (nearest(lx), nearest(ly));
    let shore = i64::from(SHORE_RADIUS);
    dx * dx + dy * dy >= shore * shore
}

/// Height of the land outside the core at island-local `(lx, ly)`, `r` being its radius, `height`
/// its relief noise and `lie` what the map says of it: the hills of the map with the rolls of the
/// noise over them, flattened towards the wall, the beach and the rivers.
fn hill(lx: i32, ly: i32, r: i32, height: u32, lie: Lie) -> i8 {
    let from_core = (CORE_MIN - lx)
        .max(lx - (CORE_MIN + core::SIDE - 1))
        .max(CORE_MIN - ly)
        .max(ly - (CORE_MIN + core::SIDE - 1));
    let from_beach = SHORE_RADIUS - BEACH_WIDTH - r;
    let ramp = from_core.min(from_beach).clamp(0, RELIEF_RAMP);
    let rolls = height as i32 * (RELIEF_Z + lie.hill / RELIEF_SHARE) / 1024;
    let z = (lie.hill + rolls) * lie.ease.min(FREE) / FREE;
    (z * ramp / RELIEF_RAMP) as i8
}

/// Whether island-local `(lx, ly)` lies in the island's square.
fn in_island(lx: i32, ly: i32) -> bool {
    let side = i32::from(ISLAND_SIDE);
    (0..side).contains(&lx) && (0..side).contains(&ly)
}

/// Whether island-local `(lx, ly)` lies in the walled core.
fn in_core(lx: i32, ly: i32) -> bool {
    let core = CORE_MIN..CORE_MIN + core::SIDE;
    core.contains(&lx) && core.contains(&ly)
}

impl TerrainSource for RafdoniaTerrain {
    fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn catalogue(&self) -> Result<Option<&'static crate::matter::Catalogue>, DataError> {
        crate::matter::Catalogue::embedded().map(Some)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        let (ox, oy) = self.check(pos)?;
        let (lx, ly) = self.local(ox, oy);
        // The island's square and the core start and end on block borders: no block is half
        // in either.
        let cells = if self.is_open_sea(ox, oy) {
            self.sea(ox, oy)
        } else if in_core(lx, ly) {
            self.city_land(ox, oy)
        } else {
            self.ring_land(ox, oy)
        };
        Ok(LandBlock { header: 0, cells })
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        let (ox, oy) = self.check(pos)?;
        if self.is_open_sea(ox, oy) {
            return Ok(Vec::new());
        }
        let last = LAND_BLOCK_SIDE as u16 - 1;
        let decks: Vec<&Bridge> = self
            .bridges
            .iter()
            .filter(|b| {
                b.west <= ox + last && ox <= b.east && b.north <= oy + last && oy <= b.south
            })
            .collect();
        let (lx, ly) = self.local(ox, oy);
        let city = in_core(lx, ly);
        // No deck reaches here: a gate's bridge is planned only where it lands on the wild.
        if !city && past_the_coast(lx, ly) {
            return Ok(Vec::new());
        }
        // Sectors are whole blocks, so one ruin at most reaches into a block.
        let ruin = self.ruin(u32::from(ox), u32::from(oy));
        let standing = |x: u16, y: u16| {
            if decks.iter().any(|deck| deck.contains(x, y)) {
                return Some((palette::DECK[self.variant(x, y)], 0));
            }
            if !city {
                return self.wild_static(x, y, ruin);
            }
            let (lx, ly) = self.local(x, y);
            core::on_wall(lx - CORE_MIN, ly - CORE_MIN).then(|| {
                let pick = (hash(self.seed, SALT_PICK, u64::from(x), u64::from(y)) & 3) as usize;
                (palette::WALL[pick % palette::WALL.len()], 0)
            })
        };
        let mut statics: Vec<StaticTile> = (0..LAND_CELLS as u16)
            .filter_map(|cell| {
                let (x, y) = (cell % 8, cell / 8);
                standing(ox + x, oy + y).map(|(id, z)| StaticTile {
                    id,
                    x: x as u8,
                    y: y as u8,
                    z,
                    hue: 0,
                })
            })
            .collect();
        if city {
            let (x, y) = (lx - CORE_MIN, ly - CORE_MIN);
            let mut ids = self.core.block_zones(x, y).map(|zone| match zone {
                Zone::District(id) => id,
                _ => 0,
            });
            ids.sort_unstable();
            let land = self.land();
            let mut last = 0;
            for id in ids {
                if id != last {
                    statics.extend(self.city.statics(&land, id, (x, y)));
                    last = id;
                }
            }
            // Tile by tile, as the client's files have them.
            statics.sort_by_key(|it| (it.y, it.x));
        }
        Ok(statics)
    }
}
