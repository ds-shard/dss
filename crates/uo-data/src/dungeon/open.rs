//! Open floors (RFC-0045 §2): regions of wild ground side by side under one manifest, with
//! places in them and trails between the places.
//!
//! A cave floor is void with rooms cut out of it ([`super::synthesize`]); an open floor is the
//! other way round: ground everywhere, on which cliffs, trees and ruins stand but in the places
//! and on the trails of its [`OpenManifest`]. So whoever keeps to the trails reaches every place,
//! whatever the seed, and that is checked before anything is grown: the trails join all places.
//!
//! Like every generator (`procgen.rs`), a tile is a pure function of the manifest, the seed and
//! its coordinates, in integer math. Everything lies at Z 0 but the cliffs.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::manifest::{PortalSlot, SpaceSpec};
use super::synth::palette::VOID_LAND;
use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
use crate::procgen::{FractalConfig, FractalTerrain, HEIGHT_RANGE, hash, mix64};
use crate::rafdonia::palette::{BOULDERS, COBBLES, DIRT, FOREST, GRASS, RUINS, SAND, TREES};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range, validate_dimensions};

/// The version of what [`OpenFloor`] grows. Raise it whenever a manifest and a seed come to give
/// another floor (RFC-0068 §1).
pub const OPEN_FLOOR_VERSION: u32 = 1;

/// The face of a cliff (land, `IMPASSABLE`; what mountains are made of, so it is mined).
const ROCK: [u16; 4] = [0x00DC, 0x00DD, 0x00DE, 0x00DF];
/// Gravestones (static, `IMPASSABLE`).
const GRAVES: [u16; 4] = [0x1165, 0x1166, 0x1167, 0x1168];
/// Cacti (static, `IMPASSABLE`).
const CACTI: [u16; 4] = [0x0D25, 0x0D26, 0x0D27, 0x0D28];

/// Least Z of a cliff: nobody steps onto one, whatever its tiles' flags.
const CLIFF_Z: i8 = 20;
/// Tiles of ground between a cliff and any place or trail: a tile next to a cliff slopes up to
/// it.
const CLIFF_CLEARANCE: u16 = 2;
/// The rim of the floor is cliff, at least this wide and at most [`RIM_SPREAD`] wider.
const RIM: u16 = 12;
const RIM_SPREAD: u16 = 12;
/// How near the edge of the floor a place or a trail may come: past the rim.
const EDGE: u16 = RIM + RIM_SPREAD + CLIFF_CLEARANCE;
/// About how long a stretch of a trail runs before it bends, in tiles.
const STRETCH: u32 = 96;
/// How far to the side of the straight line a bend may lie, in tiles.
const SWAY: u16 = 28;
/// How far the border between two regions may lie from where the manifest puts it.
const BORDER_SWAY: i64 = 42;
/// Side of the squares that hold a ruin each, at most, and how many of a hundred do.
const RUIN_SECTOR: u16 = 48;
const RUIN_PERCENT: u64 = 30;
/// Percentage of a ruin's outline still standing.
const RUIN_STANDING: u64 = 60;
/// Tiles per side of a cell of the index of places and trails.
const CELL: u16 = 64;

const SALT_CLIFF: u64 = 0x51C6_4A2E_9D03_77B1;
const SALT_COVER: u64 = 0x0E8B_D7F4_1C96_A25D;
const SALT_TRAIL: u64 = 0xA3F1_06C9_5EB2_48D7;
const SALT_VARIANT: u64 = 0x3D94_E8A0_B17C_62F5;
const SALT_SCATTER: u64 = 0xC27A_5B13_F0E6_9D48;
const SALT_PICK: u64 = 0x7F05_91DC_26B8_E43A;
const SALT_RUIN: u64 = 0x94BD_3E67_48A1_0CF2;

/// What the wild of a region is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    /// Trees on forest floor, thicker here and there, and grassy clearings.
    Forest,
    /// Bare earth between winding walls of rock that fork and break off.
    Canyon,
    /// Bare earth with gravestones, a tree here and there and the outlines of ruins.
    Graveyard,
    /// Sand with cacti, boulders and a table of rock now and then.
    Desert,
}

/// A region: a strip of the floor from north to south.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionSpec {
    /// Unique name.
    pub name: String,
    /// What its wild is made of.
    pub ground: Ground,
    /// Its westmost column.
    pub x: u16,
    /// Its width in tiles.
    pub width: u16,
}

/// Ground nothing grows on, from the middle of one space to the middle of another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrailSpec {
    /// Space key at one end.
    pub from: String,
    /// Space key at the other.
    pub to: String,
    /// Clear width in tiles, odd: as many on either side of the line it follows.
    pub width: u8,
}

/// Declarative TOML manifest of an open floor. Its spaces and portal slots are those of a
/// [`super::DungeonManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenManifest {
    /// Stable floor identifier (e.g. `"open_lands"`).
    pub floor_id: String,
    /// Floor `[width, height]` in tiles; both must be non-zero multiples of 8.
    pub dimensions: [u16; 2],
    /// The regions, west to east; together they cover the floor.
    pub regions: Vec<RegionSpec>,
    /// Fixed places keyed by unique name, all at Z 0.
    pub spaces: BTreeMap<String, SpaceSpec>,
    /// The trails between them, which join them all.
    #[serde(default)]
    pub trails: Vec<TrailSpec>,
    /// Portal candidate slots grouped by space key.
    #[serde(default)]
    pub portal_slots: Vec<PortalSlot>,
}

fn malformed(what: String) -> DataError {
    DataError::Malformed { what }
}

/// The middle tile of a space.
const fn middle(space: &SpaceSpec) -> (u16, u16) {
    (space.x + space.width / 2, space.y + space.height / 2)
}

impl OpenManifest {
    /// Parses and validates a manifest.
    ///
    /// # Errors
    /// The TOML does not parse, the regions do not cover the floor from west to east, a space
    /// or a portal slot lies off the floor or off Z 0, a trail names no space or is of even
    /// width, or the trails leave a space cut off from the others.
    pub fn from_toml(source: &str) -> Result<Self, DataError> {
        let manifest: Self =
            toml::from_str(source).map_err(|err| malformed(format!("open floor: {err}")))?;
        manifest
            .validate()
            .map_err(|why| malformed(format!("open floor {:?}: {why}", manifest.floor_id)))?;
        Ok(manifest)
    }

    /// Checks what [`Self::from_toml`] says it does.
    pub(crate) fn validate(&self) -> Result<(), String> {
        let [width, height] = self.dimensions;
        let side = LAND_BLOCK_SIDE as u16;
        if width == 0 || height == 0 || width % side != 0 || height % side != 0 {
            return Err(format!(
                "{width}x{height} tiles are not whole blocks of {side}"
            ));
        }
        let mut names = BTreeSet::new();
        let mut covered = 0_u16;
        for region in &self.regions {
            if region.x != covered || region.width == 0 {
                return Err(format!(
                    "region {:?} does not begin where the one before ends, at {covered}",
                    region.name
                ));
            }
            covered = covered.saturating_add(region.width);
            if !names.insert(&region.name) {
                return Err(format!("two regions are called {:?}", region.name));
            }
        }
        if covered != width {
            return Err(format!("the regions cover {covered} of {width} columns"));
        }
        let inside = |x: u16, y: u16, w: u16, h: u16| {
            let fits = |at: u16, size: u16, limit: u16| {
                size > 0 && at >= EDGE && u32::from(at) + u32::from(size) <= u32::from(limit - EDGE)
            };
            width > 2 * EDGE && height > 2 * EDGE && fits(x, w, width) && fits(y, h, height)
        };
        for (name, space) in &self.spaces {
            if !inside(space.x, space.y, space.width, space.height) || space.z != 0 {
                return Err(format!(
                    "space {name:?} is not at Z 0 and {EDGE} tiles or more from the edge"
                ));
            }
        }
        for slot in &self.portal_slots {
            let Some(space) = self.spaces.get(&slot.zone) else {
                return Err(format!("a portal slot is in {:?}, no space", slot.zone));
            };
            let points = slot.candidate_points().unwrap_or_default();
            let within = |at: &uo_types::Point3D| {
                (space.x..space.x + space.width).contains(&at.x)
                    && (space.y..space.y + space.height).contains(&at.y)
                    && at.z == 0
            };
            if points.is_empty() || !points.iter().all(within) {
                return Err(format!("a portal slot lies outside {:?}", slot.zone));
            }
        }
        // Every place reached from the first, going along the trails until nothing is new.
        let mut reached: BTreeSet<&str> = self.spaces.keys().take(1).map(String::as_str).collect();
        if reached.is_empty() {
            return Err("there is no space".to_string());
        }
        for trail in &self.trails {
            for end in [&trail.from, &trail.to] {
                if !self.spaces.contains_key(end) {
                    return Err(format!("a trail leads to {end:?}, no space"));
                }
            }
            if trail.width % 2 == 0 {
                return Err(format!(
                    "the trail from {:?} to {:?} is {} wide, not odd",
                    trail.from, trail.to, trail.width
                ));
            }
        }
        loop {
            let before = reached.len();
            for trail in &self.trails {
                let ends = [trail.from.as_str(), trail.to.as_str()];
                if ends.iter().any(|end| reached.contains(end)) {
                    reached.extend(ends);
                }
            }
            if reached.len() == before {
                break;
            }
        }
        match self
            .spaces
            .keys()
            .find(|name| !reached.contains(name.as_str()))
        {
            Some(name) => Err(format!("no trail leads to {name:?}")),
            None => Ok(()),
        }
    }
}

/// A stretch of a trail: every tile within `half` of the line between its ends is clear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch {
    from: (u16, u16),
    to: (u16, u16),
    half: u16,
}

impl Stretch {
    /// Whether `(x, y)` lies within `half + margin` tiles of the line, in a straight line.
    fn covers(&self, x: u16, y: u16, margin: u16) -> bool {
        let at = |v: u16| i64::from(v);
        let (ax, ay) = (at(self.from.0), at(self.from.1));
        let (dx, dy) = (at(self.to.0) - ax, at(self.to.1) - ay);
        let (px, py) = (at(x) - ax, at(y) - ay);
        // The nearest point of the line is `along / length²` of the way; both sides of the
        // comparison are scaled by `length²` to stay in integers.
        let square = (dx * dx + dy * dy).max(1);
        let along = (px * dx + py * dy).clamp(0, square);
        let (ox, oy) = (px * square - dx * along, py * square - dy * along);
        let reach = at(self.half + margin) * square;
        ox.abs() <= reach && oy.abs() <= reach && ox * ox + oy * oy <= reach * reach
    }

    /// The tiles it may cover with a margin of [`CLIFF_CLEARANCE`], `(west, north, east,
    /// south)`.
    fn bounds(&self) -> (u16, u16, u16, u16) {
        let reach = self.half + CLIFF_CLEARANCE;
        let least = |a: u16, b: u16| a.min(b).saturating_sub(reach);
        let most = |a: u16, b: u16| a.max(b).saturating_add(reach);
        (
            least(self.from.0, self.to.0),
            least(self.from.1, self.to.1),
            most(self.from.0, self.to.0),
            most(self.from.1, self.to.1),
        )
    }
}

/// What of the floor is kept clear near one cell of it.
#[derive(Debug, Clone, Default)]
struct Kept {
    /// `(west, north, east, south)` of each space, all inclusive.
    spaces: Vec<(u16, u16, u16, u16)>,
    stretches: Vec<Stretch>,
}

impl Kept {
    /// Whether a place lies within `margin` tiles of `(x, y)`.
    fn in_space(&self, x: u16, y: u16, margin: u16) -> bool {
        self.spaces.iter().any(|&(west, north, east, south)| {
            x + margin >= west && x <= east + margin && y + margin >= north && y <= south + margin
        })
    }

    fn on_trail(&self, x: u16, y: u16, margin: u16) -> bool {
        self.stretches.iter().any(|s| s.covers(x, y, margin))
    }

    fn clear(&self, x: u16, y: u16, margin: u16) -> bool {
        self.in_space(x, y, margin) || self.on_trail(x, y, margin)
    }
}

/// An open floor grown from its manifest and a seed. See the module docs.
#[derive(Debug, Clone)]
pub struct OpenFloor {
    seed: u64,
    width: u16,
    height: u16,
    /// The first column past each region and its ground, west to east.
    regions: Vec<(u16, Ground)>,
    cliffs: FractalTerrain,
    cover: FractalTerrain,
    columns: u16,
    kept: Vec<Kept>,
}

/// The two noises of a tile, each in `0..HEIGHT_RANGE`.
#[derive(Clone, Copy)]
struct Noise {
    cliff: u32,
    cover: u32,
}

impl OpenFloor {
    /// Grows the floor of `manifest` from `seed`.
    ///
    /// # Errors
    /// The manifest was not one [`OpenManifest::from_toml`] accepts.
    pub fn new(manifest: &OpenManifest, seed: u64) -> Result<Self, DataError> {
        manifest
            .validate()
            .map_err(|why| malformed(format!("open floor {:?}: {why}", manifest.floor_id)))?;
        let [width, height] = manifest.dimensions;
        let noise = |salt: u64, base_shift: u8, octaves: u8| {
            let config = FractalConfig {
                base_shift,
                octaves,
                ..FractalConfig::default()
            };
            FractalTerrain::with_config(mix64(seed ^ salt), width, height, config)
        };
        let columns = width.div_ceil(CELL);
        let rows = height.div_ceil(CELL);
        let mut floor = Self {
            seed,
            width,
            height,
            regions: manifest
                .regions
                .iter()
                .map(|region| (region.x + region.width, region.ground))
                .collect(),
            cliffs: noise(SALT_CLIFF, 5, 3)?,
            cover: noise(SALT_COVER, 6, 4)?,
            columns,
            kept: vec![Kept::default(); usize::from(columns) * usize::from(rows)],
        };
        for space in manifest.spaces.values() {
            let rect = (
                space.x,
                space.y,
                space.x + space.width - 1,
                space.y + space.height - 1,
            );
            let near = (
                rect.0.saturating_sub(CLIFF_CLEARANCE),
                rect.1.saturating_sub(CLIFF_CLEARANCE),
                rect.2 + CLIFF_CLEARANCE,
                rect.3 + CLIFF_CLEARANCE,
            );
            floor.keep(near, |kept| kept.spaces.push(rect));
        }
        for (nth, trail) in (0..).zip(&manifest.trails) {
            let ends = [&trail.from, &trail.to].map(|end| manifest.spaces.get(end).map(middle));
            let [Some(from), Some(to)] = ends else {
                continue; // `validate` refused such a trail.
            };
            let half = u16::from(trail.width / 2);
            let bends = floor.bends(nth, from, to, half);
            for pair in bends.windows(2) {
                let stretch = Stretch {
                    from: pair[0],
                    to: pair[1],
                    half,
                };
                floor.keep(stretch.bounds(), |kept| kept.stretches.push(stretch));
            }
        }
        validate_dimensions(&floor)?;
        Ok(floor)
    }

    /// Puts something in every cell of the index that `(west, north, east, south)` touches.
    fn keep(
        &mut self,
        (west, north, east, south): (u16, u16, u16, u16),
        mut put: impl FnMut(&mut Kept),
    ) {
        let last = |to: u16, limit: u16| to.min(limit - 1) / CELL;
        for row in north / CELL..=last(south, self.height) {
            for column in west / CELL..=last(east, self.width) {
                let cell = usize::from(row) * usize::from(self.columns) + usize::from(column);
                put(&mut self.kept[cell]);
            }
        }
    }

    fn kept_near(&self, x: u16, y: u16) -> &Kept {
        &self.kept[usize::from(y / CELL) * usize::from(self.columns) + usize::from(x / CELL)]
    }

    /// The points the `nth` trail goes through: its ends, and bends between them that lie to
    /// either side of the straight line.
    fn bends(&self, nth: u64, from: (u16, u16), to: (u16, u16), half: u16) -> Vec<(u16, u16)> {
        let long = from.0.abs_diff(to.0).max(from.1.abs_diff(to.1));
        let stretches = (u32::from(long) / STRETCH).max(1);
        let between = |a: u16, b: u16, step: u32| {
            let (a, b) = (i64::from(a), i64::from(b));
            a + (b - a) * i64::from(step) / i64::from(stretches)
        };
        let mut points = vec![from];
        for step in 1..stretches {
            let roll = hash(self.seed, SALT_TRAIL, nth, u64::from(step));
            let sway = |bits: u64| (bits % u64::from(2 * SWAY + 1)) as i64 - i64::from(SWAY);
            let keep_in = |at: i64, limit: u16| {
                let edge = i64::from(EDGE + half);
                at.clamp(edge, (i64::from(limit) - 1 - edge).max(edge)) as u16
            };
            points.push((
                keep_in(
                    between(from.0, to.0, step) + sway(roll & 0xFFFF),
                    self.width,
                ),
                keep_in(
                    between(from.1, to.1, step) + sway((roll >> 16) & 0xFFFF),
                    self.height,
                ),
            ));
        }
        points.push(to);
        points
    }

    fn noise(&self, x: u16, y: u16) -> Noise {
        let (x, y) = (u32::from(x), u32::from(y));
        Noise {
            cliff: self.cliffs.height(x, y),
            cover: self.cover.height(x, y),
        }
    }

    /// The ground of the region `(x, y)` is in, whose border wanders with the cover.
    fn ground(&self, x: u16, noise: Noise) -> Ground {
        let half = i64::from(HEIGHT_RANGE / 2);
        // The noise seldom leaves the middle half of its range.
        let sway = (i64::from(noise.cover) - half) * 2 * BORDER_SWAY / half;
        let x = i64::from(x) + sway.clamp(-BORDER_SWAY, BORDER_SWAY);
        let mut regions = self.regions.iter();
        let here = regions.find(|(end, _)| x < i64::from(*end));
        here.or(self.regions.last())
            .map_or(Ground::Forest, |&(_, ground)| ground)
    }

    /// Whether a cliff stands on `(x, y)`.
    fn is_cliff(&self, x: u16, y: u16, ground: Ground, noise: Noise) -> bool {
        let edge = x.min(self.width - 1 - x).min(y.min(self.height - 1 - y));
        let ragged = noise.cliff * u32::from(RIM_SPREAD) / HEIGHT_RANGE;
        if u32::from(edge) < u32::from(RIM) + ragged {
            return true;
        }
        let from_middle = noise.cliff.abs_diff(HEIGHT_RANGE / 2);
        let rock = match ground {
            // Walls follow the line where the noise crosses its middle, and break off where the
            // cover is thin.
            Ground::Canyon => from_middle < 46 && noise.cover > 400,
            Ground::Desert => noise.cliff > 740,
            Ground::Forest => noise.cliff > 800,
            Ground::Graveyard => false,
        };
        rock && !self.kept_near(x, y).clear(x, y, CLIFF_CLEARANCE)
    }

    fn land_at(&self, x: u16, y: u16) -> LandCell {
        let noise = self.noise(x, y);
        let ground = self.ground(x, noise);
        let variant = (hash(self.seed, SALT_VARIANT, u64::from(x), u64::from(y)) & 3) as usize;
        if self.is_cliff(x, y, ground, noise) {
            return LandCell {
                id: ROCK[variant],
                z: CLIFF_Z + (noise.cover * 12 / HEIGHT_RANGE) as i8,
            };
        }
        let trail = self.kept_near(x, y).on_trail(x, y, 0);
        let ids = match ground {
            Ground::Forest if trail => DIRT,
            Ground::Forest if noise.cover < 430 => GRASS,
            Ground::Forest => FOREST,
            Ground::Canyon if trail => SAND,
            Ground::Graveyard if trail => COBBLES,
            Ground::Desert if trail => DIRT,
            Ground::Canyon | Ground::Graveyard => DIRT,
            Ground::Desert => SAND,
        };
        LandCell {
            id: ids[variant],
            z: 0,
        }
    }

    /// The static that stands on `(x, y)`, if any.
    fn static_at(&self, x: u16, y: u16) -> Option<u16> {
        let (tx, ty) = (u64::from(x), u64::from(y));
        let roll = hash(self.seed, SALT_SCATTER, tx, ty) % 1000;
        let pick = (hash(self.seed, SALT_PICK, tx, ty) & 3) as usize;
        let noise = self.noise(x, y);
        let ground = self.ground(x, noise);
        // Graphics and how many of a thousand tiles hold one of them.
        let scattered: [([u16; 4], u64); 2] = match ground {
            Ground::Forest if noise.cover < 430 => [(TREES, 15), (BOULDERS, 3)],
            Ground::Forest if noise.cover > 590 => [(TREES, 170), (BOULDERS, 5)],
            Ground::Forest => [(TREES, 90), (BOULDERS, 5)],
            Ground::Canyon => [(BOULDERS, 18), (TREES, 2)],
            Ground::Graveyard => [(GRAVES, if noise.cover > 560 { 45 } else { 6 }), (TREES, 5)],
            Ground::Desert => [(CACTI, 10), (BOULDERS, 6)],
        };
        let mut from = 0;
        let mut found = scattered.iter().find_map(|&(ids, permille)| {
            from += permille;
            (roll < from).then_some(ids[pick])
        });
        if ground == Ground::Graveyard && self.is_ruin(x, y) {
            found = Some(RUINS[pick]);
        }
        let id = found?;
        let bare = self.kept_near(x, y).clear(x, y, 0) || self.is_cliff(x, y, ground, noise);
        (!bare).then_some(id)
    }

    /// Whether a standing piece of a ruin's outline is on `(x, y)`.
    fn is_ruin(&self, x: u16, y: u16) -> bool {
        let sector = (u64::from(x / RUIN_SECTOR), u64::from(y / RUIN_SECTOR));
        let roll = hash(self.seed, SALT_RUIN, sector.0, sector.1);
        if roll % 100 >= RUIN_PERCENT {
            return false;
        }
        let draw = |shift: u32, least: u16, spread: u16| {
            least + ((roll >> shift) % u64::from(spread)) as u16
        };
        let (width, height) = (draw(8, 8, 10), draw(16, 8, 10));
        let (west, north) = (draw(24, 0, RUIN_SECTOR - 18), draw(40, 0, RUIN_SECTOR - 18));
        let (x_in, y_in) = (x % RUIN_SECTOR, y % RUIN_SECTOR);
        let within =
            (west..west + width).contains(&x_in) && (north..north + height).contains(&y_in);
        let outline =
            x_in == west || y_in == north || x_in + 1 == west + width || y_in + 1 == north + height;
        let standing = hash(self.seed, SALT_RUIN ^ 1, u64::from(x), u64::from(y)) % 100;
        within && outline && standing < RUIN_STANDING
    }

    /// The tiles of the block at `pos`, in cell order.
    fn tiles(&self, pos: BlockPos) -> Result<impl Iterator<Item = (u16, u16)> + use<>, DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        let (ox, oy) = pos.origin();
        let side = LAND_BLOCK_SIDE as u16;
        Ok((0..side).flat_map(move |y| (0..side).map(move |x| (ox + x, oy + y))))
    }
}

impl TerrainSource for OpenFloor {
    fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn catalogue(&self) -> Result<Option<&'static crate::matter::Catalogue>, DataError> {
        crate::matter::Catalogue::embedded().map(Some)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        let mut cells = [LandCell {
            id: VOID_LAND,
            z: 0,
        }; LAND_CELLS];
        for (cell, (x, y)) in cells.iter_mut().zip(self.tiles(pos)?) {
            *cell = self.land_at(x, y);
        }
        Ok(LandBlock { header: 0, cells })
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        let side = LAND_BLOCK_SIDE as u16;
        let standing = self.tiles(pos)?.filter_map(|(x, y)| {
            Some(StaticTile {
                id: self.static_at(x, y)?,
                x: (x % side) as u8,
                y: (y % side) as u8,
                z: 0,
                hue: 0,
            })
        });
        Ok(standing.collect())
    }
}
