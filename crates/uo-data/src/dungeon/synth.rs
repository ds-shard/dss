//! Deterministic BIM-lite dungeon synthesizer and clash detection (RFC-0040 §2).
//!
//! Given a validated [`DungeonManifest`], a `cycle_seed`, and a [`CycleEchoSummary`],
//! [`synthesize`] materializes a pure, bit-deterministic [`SynthesizedDungeon`] implementing
//! [`TerrainSource`]. Before returning, it performs automatic clash detection:
//!
//! - 4-connected BFS over walkable carved tiles from the hub (`"monument_hall"` if present, else
//!   the first space in sorted key order) to verify every declared `Space` center and every active
//!   portal slot is reachable.
//! - Walk-Z validation (`physics::MAX_STEP_HEIGHT`) across every carved step visited by BFS,
//!   once tunnels that cross at different heights are ramped into each other (`heights.rs`).
//! - Interior line-of-sight sanity checks (`los::bresenham_3d`) inside every anchor `Space`.
//!
//! The rects are in `carving.rs`, the tunnels in `corridors.rs` and the checks in `reach.rs`.
//!
//! All arithmetic is pure integer math (no `f32`/`f64`, no `HashMap`/`HashSet`, no
//! `DefaultHasher`). Randomness comes solely from SplitMix64 (`procgen::mix64` / `procgen::hash`)
//! seeded from `(manifest.manifest_hash(), cycle_seed, echo.echo_hash())`.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uo_types::{Point3D, TileRect};

use crate::dungeon::carving::{
    Bounds, CarvedRect, CellSample, RectKind, at_levelled_height, narrow_floor, sample_floor,
    sample_from_refs,
};
use crate::dungeon::corridors::{BuiltGeometry, OpeningPlan, build_anthill_branch, build_geometry};
use crate::dungeon::heights::{Tile, TooSteep, level_tunnels};
use crate::dungeon::interiors::{Interior, Look};
use crate::dungeon::manifest::{
    DEFAULT_SOUND_TRANSMISSION_PERMILLE, DungeonManifest, Fnv1a64, ManifestError, OpeningKind,
    OpeningSpec, SpaceSpec, TunnelState,
};
use crate::dungeon::niches::{self, Niches};
use crate::dungeon::reach::{bfs_walkable, giants_floor, validate_anchor_los};
use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
use crate::physics::MAX_STEP_HEIGHT;
use crate::procgen::{hash, mix64};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range};

/// Schema version tag folded into [`SynthesizedDungeon::derivation_hash`].
///
/// Bump this whenever synthesizer output changes for an identical
/// `(manifest_hash, cycle_seed, echo_hash)` tuple (RFC-0040 functional reproducibility).
pub const SYNTH_SCHEMA_VERSION: u32 = 6;
/// Canonical hash schema version tag for [`CycleEchoSummary::echo_hash`].
const ECHO_HASH_SCHEMA_VERSION: u32 = 1;
/// Hub space preferred as the BFS connectivity root when declared.
const HUB_SPACE_NAME: &str = "monument_hall";

/// SplitMix64 increment constant (golden ratio).
const SPLITMIX_INC: u64 = 0x9E37_79B9_7F4A_7C15;
/// Domain-separation salts for tile rendering hashes.
const SALT_TILE_VARIANT: u64 = 0x517C_C1B7_2722_0A95;
const SALT_WALL_VARIANT: u64 = 0x94D0_49BB_1331_11EB;

/// Classic UO palette IDs aligned with `rafdonia/palette.rs` and 7.0.x tiledata flags.
pub(crate) mod palette {
    /// Void/uncarved dungeon background land tile (no-draw / impassable).
    pub(crate) const VOID_LAND: u16 = 0x0002;
    /// Flagstone floor inside fixed anchor `Space` rooms (walkable).
    pub(crate) const ANCHOR_FLOOR: [u16; 4] = [0x0201, 0x0202, 0x0203, 0x0204];
    /// Cave/dungeon stone floor inside carved corridors (walkable).
    pub(crate) const STONE_FLOOR: [u16; 4] = [0x0245, 0x0246, 0x0247, 0x0248];
    /// Cobblestone floor marking `FloodedMiasma` openings (walkable).
    pub(crate) const MIASMA_FLOOR: [u16; 4] = [0x03E9, 0x03EA, 0x03EB, 0x03EC];
    /// Beaten earth in warrens, diggings and dens (walkable).
    pub(crate) const DIRT_FLOOR: [u16; 4] = [0x0071, 0x0072, 0x0073, 0x0074];
    /// Moss where something grows (walkable).
    pub(crate) const MOSS_FLOOR: [u16; 4] = [0x00C4, 0x00C5, 0x00C6, 0x00C7];
    /// The shores of a lake (walkable).
    pub(crate) const SAND_FLOOR: [u16; 4] = [0x0016, 0x0017, 0x0018, 0x0019];
    /// Lakes (`IMPASSABLE | WET`).
    pub(crate) const WATER: [u16; 4] = [0x00A8, 0x00A9, 0x00AA, 0x00AB];
    /// Solid stone wall statics ringing carved rooms and corridors (`IMPASSABLE | WALL`, h=22).
    pub(crate) const WALL_STATIC: [u16; 3] = [0x0080, 0x0081, 0x0082];
}

/// Compact summary of cycle *N* fed into cycle *N+1* dungeon synthesis (RFC-0040 §3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleEchoSummary {
    /// Vital-force / death echo intensity accumulated per `Space` key.
    #[serde(default)]
    pub space_mortality: BTreeMap<String, u32>,
    /// Optional explicit opening-state overrides (or resolved states carried from cycle *N*).
    #[serde(default)]
    pub opening_states: BTreeMap<String, TunnelState>,
}

impl CycleEchoSummary {
    /// Computes a canonical, insertion-order-independent 64-bit FNV-1a hash of this echo summary.
    #[must_use]
    pub fn echo_hash(&self) -> u64 {
        let mut h = Fnv1a64::new();
        h.write_u32(ECHO_HASH_SCHEMA_VERSION);
        h.write_u64(self.space_mortality.len() as u64);
        for (space, &count) in &self.space_mortality {
            h.write_str(space);
            h.write_u32(count);
        }
        h.write_u64(self.opening_states.len() as u64);
        for (opening_id, &state) in &self.opening_states {
            h.write_str(opening_id);
            h.write_u8(state.tag());
        }
        h.finish()
    }
}

/// A declared semantic opening after cycle state resolution and corridor carving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedOpening {
    /// Unique opening identifier from the manifest.
    pub id: String,
    /// First endpoint space key.
    pub from: String,
    /// Second endpoint space key.
    pub to: String,
    /// Semantic kind of opening.
    pub kind: OpeningKind,
    /// Material name (maps to `MaterialProps` in simulation crates).
    pub material: String,
    /// Clear opening width in tiles.
    pub width: u8,
    /// Whether this opening is a `NarrowPassage` (`width <= MAX_NARROW_WIDTH`, RFC-0041).
    pub is_narrow_passage: bool,
    /// Sound transmission ratio in permille (`0..=1000`).
    pub sound_transmission_permille: u16,
    /// Resolved runtime state for this cycle.
    pub state: TunnelState,
    /// Inclusive tile bounds `(min_x, min_y, max_x, max_y)` of the opening's primary straight
    /// corridor segment, when materialized outside overlapping spaces.
    pub corridor_rect: Option<(u16, u16, u16, u16)>,
    /// Which of the floor's carved rects are this opening's corridor.
    pub(super) rects: Range<usize>,
}

/// A tunnel of the floor, whether the manifest declares it or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Corridor {
    /// The opening's identifier in the manifest, or a name of its own.
    pub name: String,
    /// Its floor, where it fell in included. It lies over whatever else it crosses.
    pub floor: Vec<TileRect>,
    /// Sound transmission ratio in permille (`0..=1000`).
    pub sound_transmission_permille: u16,
    /// Whether miasma fills it this cycle, except where it crosses something else.
    pub flooded: bool,
}

/// Where a collapsed opening fell in (RFC-0040 §1). The map has only the tunnel's floor there:
/// whoever lays the floor puts something in the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fall {
    /// The opening's identifier in the manifest.
    pub opening: String,
    /// What the opening was before it fell in.
    pub kind: OpeningKind,
    /// What the opening is made of ([`ResolvedOpening::material`]).
    pub material: String,
    /// The tiles that are blocked, with their floor.
    pub tiles: Vec<(u16, u16, i8)>,
}

/// Error returned when synthesis or BIM-lite clash detection fails.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SynthError {
    /// The input manifest failed validation.
    #[error(transparent)]
    InvalidManifest(#[from] ManifestError),
    /// A declared space center cannot be reached from the hub over walkable carved tiles.
    #[error("space `{space}` is unreachable from hub `{hub}` over walkable carved tiles")]
    DisconnectedSpace {
        /// Hub space key used as BFS root.
        hub: String,
        /// Unreachable space key.
        space: String,
    },
    /// An active portal candidate cannot be reached from the hub over walkable carved tiles.
    #[error("portal in zone `{zone}` at ({x}, {y}, {z}) is unreachable from hub `{hub}`")]
    DisconnectedPortal {
        /// Hub space key used as BFS root.
        hub: String,
        /// Portal zone space key.
        zone: String,
        /// Portal X coordinate.
        x: u16,
        /// Portal Y coordinate.
        y: u16,
        /// Portal Z coordinate.
        z: i8,
    },
    /// A carved tile transition violates walk-Z rules.
    #[error(
        "unwalkable walk-Z transition from ({from_x}, {from_y}, {from_z}) to ({to_x}, {to_y}, {to_z}): {reason}"
    )]
    UnwalkableStep {
        /// Origin X.
        from_x: u16,
        /// Origin Y.
        from_y: u16,
        /// Origin Z.
        from_z: i8,
        /// Target X.
        to_x: u16,
        /// Target Y.
        to_y: u16,
        /// Target Z.
        to_z: i8,
        /// Short explanation of why the step failed.
        reason: &'static str,
    },
    /// Openings bring two spaces of different heights too close together to ramp between them.
    #[error(
        "openings `{}` join space `{high}` (z={high_z}) to `{low}` (z={low_z}) in {steps} steps, \
         but a step climbs at most {MAX_STEP_HEIGHT}",
        .openings.join("`, `")
    )]
    TooSteepToJoin {
        /// The openings along the carved walk between the two spaces.
        openings: Vec<String>,
        /// Key of the higher space.
        high: String,
        /// Its floor height.
        high_z: i8,
        /// Key of the lower space.
        low: String,
        /// Its floor height.
        low_z: i8,
        /// Steps that walk takes.
        steps: usize,
    },
    /// Interior line-of-sight sanity check failed inside an anchor space.
    #[error(
        "line-of-sight blocked inside anchor space `{space}` between ({ax}, {ay}, {az}) and ({bx}, {by}, {bz})"
    )]
    BlockedAnchorSight {
        /// Space key.
        space: String,
        /// First X.
        ax: u16,
        /// First Y.
        ay: u16,
        /// First Z.
        az: i8,
        /// Second X.
        bx: u16,
        /// Second Y.
        by: u16,
        /// Second Z.
        bz: i8,
    },
    /// A portal slot could not be converted into valid UO coordinates.
    #[error("portal slot in zone `{zone}` has invalid candidate coordinates")]
    InvalidPortalSlot {
        /// Zone key.
        zone: String,
    },
}

/// Pure integer SplitMix64 PRNG stream.
#[derive(Debug, Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn from_tuple(manifest_hash: u64, cycle_seed: u64, echo_hash: u64) -> Self {
        let s = mix64(manifest_hash ^ SPLITMIX_INC);
        let s = mix64(s ^ cycle_seed.wrapping_mul(0xBF58_476D_1CE4_E5B9));
        let s = mix64(s ^ echo_hash.wrapping_mul(0x94D0_49BB_1331_11EB));
        Self::new(s)
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(SPLITMIX_INC);
        mix64(self.state)
    }

    fn next_range(&mut self, len: usize) -> usize {
        debug_assert!(len > 0);
        (self.next_u64() % len as u64) as usize
    }

    fn next_permille(&mut self) -> u16 {
        (self.next_u64() % 1000) as u16
    }
}

/// Computes the canonical derivation hash for a `(manifest_hash, cycle_seed, echo_hash)` tuple.
fn compute_derivation_hash(manifest_hash: u64, cycle_seed: u64, echo_hash: u64) -> u64 {
    let mut h = Fnv1a64::new();
    h.write_u32(SYNTH_SCHEMA_VERSION);
    h.write_u64(manifest_hash);
    h.write_u64(cycle_seed);
    h.write_u64(echo_hash);
    h.finish()
}

/// A deterministic, validated BIM-lite dungeon floor implementing [`TerrainSource`].
///
/// Geometry is stored compactly as axis-aligned carved rectangles, so `land_block` and
/// `static_block` are pure, allocation-light, and bit-identical in any request order.
#[derive(Debug, Clone)]
pub struct SynthesizedDungeon {
    manifest_hash: u64,
    cycle_seed: u64,
    derivation_hash: u64,
    render_seed: u64,
    width: u16,
    height: u16,
    spaces: BTreeMap<String, SpaceSpec>,
    resolved_openings: Vec<ResolvedOpening>,
    narrow_passage_rects: Vec<Bounds>,
    active_portals: BTreeMap<String, Point3D>,
    space_mortality: BTreeMap<String, u32>,
    rects: Vec<CarvedRect>,
    /// Tunnel tiles that lie at another height than their rect draws them at.
    levelled: BTreeMap<Tile, i8>,
    dropped_extras: bool,
    /// Which of `rects` are each tunnel the corridor grammar dug.
    extras: Vec<Range<usize>>,
    /// The insides of the spaces whose stamp has one drawn.
    interiors: Vec<Interior>,
    /// What widens the tunnels here and there.
    niches: Niches,
}

impl SynthesizedDungeon {
    /// Canonical hash of the source [`DungeonManifest`].
    #[must_use]
    pub const fn manifest_hash(&self) -> u64 {
        self.manifest_hash
    }

    /// Cycle seed used for this synthesis.
    #[must_use]
    pub const fn cycle_seed(&self) -> u64 {
        self.cycle_seed
    }

    /// Canonical FNV-1a derivation hash of `(SYNTH_SCHEMA_VERSION, manifest_hash, cycle_seed,
    /// echo_hash)` identifying this pure synthesis output (RFC-0040).
    #[must_use]
    pub const fn derivation_hash(&self) -> u64 {
        self.derivation_hash
    }

    /// Fixed anchor `Space` definitions preserved across regeneration cycles.
    #[must_use]
    pub const fn spaces(&self) -> &BTreeMap<String, SpaceSpec> {
        &self.spaces
    }

    /// Declared openings with their resolved cycle states and corridor bounds.
    #[must_use]
    pub fn resolved_openings(&self) -> &[ResolvedOpening] {
        &self.resolved_openings
    }

    /// Every tunnel of the floor: the openings in the order of the manifest, then those the
    /// corridor grammar dug besides.
    pub fn corridors(&self) -> impl Iterator<Item = Corridor> {
        let floor = |rects: &Range<usize>| {
            let niches = self.niches.areas.iter();
            let niches = niches.filter(|(nth, _)| rects.contains(nth));
            let own = self.rects[rects.clone()].iter().map(CarvedRect::bounds);
            own.chain(niches.map(|&(_, area)| area)).collect()
        };
        let declared = self.resolved_openings.iter().map(move |opening| Corridor {
            name: opening.id.clone(),
            floor: floor(&opening.rects),
            sound_transmission_permille: opening.sound_transmission_permille,
            flooded: opening.state == TunnelState::FloodedMiasma,
        });
        let extras = self
            .extras
            .iter()
            .zip(1..)
            .map(move |(rects, nth)| Corridor {
                name: format!("tunnel_{nth}"),
                floor: floor(rects),
                sound_transmission_permille: DEFAULT_SOUND_TRANSMISSION_PERMILLE,
                flooded: false,
            });
        declared.chain(extras)
    }

    /// Inclusive tile rectangles `(min_x, min_y, max_x, max_y)` of the floor where one stands in
    /// a narrow passage (`width <= MAX_NARROW_WIDTH`, RFC-0041), or will once it is cleared: not
    /// where it crosses a room or a wider tunnel.
    #[must_use]
    pub fn narrow_passage_rects(&self) -> Vec<(u16, u16, u16, u16)> {
        self.narrow_passage_rects.clone()
    }

    /// Where each collapsed opening fell in, in the order of the manifest. No tile comes twice.
    #[must_use]
    pub fn falls(&self) -> Vec<Fall> {
        let fell = |opening: &&ResolvedOpening| opening.state == TunnelState::Collapsed;
        let fall = |opening: &ResolvedOpening| {
            let rects = self.rects[opening.rects.clone()].iter();
            let rubble = rects.filter(|rect| rect.kind == RectKind::CollapsedRubble);
            let tiles = rubble
                .flat_map(|rect| (rect.y0..=rect.y1).map(move |y| (rect, y)))
                .flat_map(|(rect, y)| (rect.x0..=rect.x1).map(move |x| (x, y)))
                .filter_map(|(x, y)| {
                    let cell = self.sample_tile(x, y)?;
                    (cell.kind == RectKind::CollapsedRubble).then_some((x, y, cell.z))
                });
            Fall {
                opening: opening.id.clone(),
                kind: opening.kind,
                material: opening.material.clone(),
                tiles: tiles.collect(),
            }
        };
        let falls = self.resolved_openings.iter().filter(fell).map(fall);
        // Where two cross, the tiles they share are of the first.
        let mut taken = BTreeSet::new();
        let mut falls: Vec<Fall> = falls.collect();
        for fall in &mut falls {
            fall.tiles.retain(|&(x, y, _)| taken.insert((x, y)));
        }
        falls.retain(|fall| !fall.tiles.is_empty());
        falls
    }

    /// Active portal coordinates selected for each declared portal zone.
    #[must_use]
    pub const fn active_portals(&self) -> &BTreeMap<String, Point3D> {
        &self.active_portals
    }

    /// Vital-force / death echo intensity recorded for `space` (`0` if absent).
    #[must_use]
    pub fn echo_intensity_for(&self, space: &str) -> u32 {
        self.space_mortality.get(space).copied().unwrap_or(0)
    }

    /// Whether this cycle went without the grammar's shortcuts and side branches, because they
    /// brought two spaces too close together for the height between them.
    #[must_use]
    pub const fn dropped_extras(&self) -> bool {
        self.dropped_extras
    }

    /// Samples a single tile `(x, y)` directly from the carved geometry.
    fn sample_tile(&self, x: u16, y: u16) -> Option<CellSample> {
        sample_floor(&self.rects, &self.levelled, x, y)
    }

    /// Builds the 10×10 neighborhood scratchpad covering `[ox-1..=ox+8, oy-1..=oy+8]`.
    /// Returns `None` when no carved geometry touches the block or its 1-tile perimeter.
    fn block_scratch(&self, ox: u16, oy: u16) -> Option<[[Option<TileLook>; 10]; 10]> {
        let min_x = ox.saturating_sub(1);
        let min_y = oy.saturating_sub(1);
        let max_x = ox.saturating_add(8).min(self.width - 1);
        let max_y = oy.saturating_add(8).min(self.height - 1);

        let mut touching: Vec<&CarvedRect> = Vec::new();
        for rect in &self.rects {
            if rect.overlaps(min_x, min_y, max_x, max_y) {
                touching.push(rect);
            }
        }
        // A niche never lies without its tunnel in the same block or beside it, but for its far
        // side; there it still needs floor and walls.
        let reach = self.niches.floor.range((min_x, 0)..=(max_x, u16::MAX));
        let has_a_niche = || {
            reach
                .into_iter()
                .any(|(&(_, y), _)| (min_y..=max_y).contains(&y))
        };
        if touching.is_empty() && !has_a_niche() {
            return None;
        }

        let mut pad = [[None; 10]; 10];
        let ox_i = i32::from(ox);
        let oy_i = i32::from(oy);
        for (py, row) in pad.iter_mut().enumerate() {
            let ty = oy_i + py as i32 - 1;
            if ty < 0 || ty >= i32::from(self.height) {
                continue;
            }
            for (px, slot) in row.iter_mut().enumerate() {
                let tx = ox_i + px as i32 - 1;
                if tx < 0 || tx >= i32::from(self.width) {
                    continue;
                }
                let (tx, ty) = (tx as u16, ty as u16);
                *slot = self.tile_look(sample_from_refs(&touching, tx, ty), tx, ty);
            }
        }
        Some(pad)
    }

    /// What tile `(x, y)` shows, given the winning rect there: a chamber's rock is no floor, and
    /// a niche is floor where no rect is.
    fn tile_look(&self, carved: Option<CellSample>, x: u16, y: u16) -> Option<TileLook> {
        let Some(cell) = carved else {
            let z = *self.niches.floor.get(&(x, y))?;
            return Some(TileLook {
                z,
                ground: &palette::STONE_FLOOR,
            });
        };
        let cell = at_levelled_height(cell, &self.levelled, (x, y));
        let ground = match cell.kind {
            RectKind::AnchorFloor => {
                let mut inside = self.interiors.iter().filter_map(|it| it.look(x, y));
                match inside.next() {
                    Some(Look::Rock) => return None,
                    Some(Look::Ground(ground)) => ground,
                    None => &palette::ANCHOR_FLOOR,
                }
            }
            RectKind::CorridorFloor | RectKind::CollapsedRubble => &palette::STONE_FLOOR,
            RectKind::MiasmaFloor => &palette::MIASMA_FLOOR,
        };
        Some(TileLook { z: cell.z, ground })
    }

    /// What stands on tile `(x, y)` of the floor.
    fn thing(&self, x: u16, y: u16) -> Option<u16> {
        let inside = self.interiors.iter().find_map(|it| it.thing(x, y));
        inside.or_else(|| self.niches.finds.get(&(x, y)).copied())
    }

    fn check_block(&self, pos: BlockPos) -> Result<(u16, u16), DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        Ok(pos.origin())
    }
}

/// What a tile of floor shows.
#[derive(Debug, Clone, Copy)]
struct TileLook {
    z: i8,
    ground: &'static [u16; 4],
}

/// If void cell `(px, py)` in the 10×10 pad has an 8-adjacent carved neighbor, returns that
/// neighbor's Z so the perimeter wall sits at floor level and edge land corners stay flat.
fn adjacent_carved_z(pad: &[[Option<TileLook>; 10]; 10], px: usize, py: usize) -> Option<i8> {
    // Prefer orthogonal neighbors first for flatter edge slopes.
    const OFFSETS: [(isize, isize); 8] = [
        (0, -1),
        (1, 0),
        (0, 1),
        (-1, 0),
        (-1, -1),
        (1, -1),
        (1, 1),
        (-1, 1),
    ];
    for (dx, dy) in OFFSETS {
        let nx = px as isize + dx;
        let ny = py as isize + dy;
        if (0..10).contains(&nx)
            && (0..10).contains(&ny)
            && let Some(sample) = pad[ny as usize][nx as usize]
        {
            return Some(sample.z);
        }
    }
    None
}

impl TerrainSource for SynthesizedDungeon {
    fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn catalogue(&self) -> Result<Option<&'static crate::matter::Catalogue>, DataError> {
        crate::matter::Catalogue::embedded().map(Some)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        let (ox, oy) = self.check_block(pos)?;
        let Some(pad) = self.block_scratch(ox, oy) else {
            return Ok(LandBlock {
                header: 0,
                cells: [LandCell {
                    id: palette::VOID_LAND,
                    z: 0,
                }; LAND_CELLS],
            });
        };

        let mut cells = [LandCell::ZERO; LAND_CELLS];
        for (index, cell) in cells.iter_mut().enumerate() {
            let lx = (index as u32 % LAND_BLOCK_SIDE) as usize;
            let ly = (index as u32 / LAND_BLOCK_SIDE) as usize;
            let gx = ox + lx as u16;
            let gy = oy + ly as u16;
            let variant = (hash(
                self.render_seed,
                SALT_TILE_VARIANT,
                u64::from(gx),
                u64::from(gy),
            ) & 3) as usize;

            *cell = match pad[ly + 1][lx + 1] {
                Some(look) => LandCell {
                    id: look.ground[variant],
                    z: look.z,
                },
                None => LandCell {
                    id: palette::VOID_LAND,
                    z: adjacent_carved_z(&pad, lx + 1, ly + 1).unwrap_or(0),
                },
            };
        }
        Ok(LandBlock { header: 0, cells })
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        let (ox, oy) = self.check_block(pos)?;
        let Some(pad) = self.block_scratch(ox, oy) else {
            return Ok(Vec::new());
        };

        let mut tiles = Vec::new();
        for index in 0..LAND_CELLS as u32 {
            let lx = (index % LAND_BLOCK_SIDE) as usize;
            let ly = (index / LAND_BLOCK_SIDE) as usize;
            let gx = ox + lx as u16;
            let gy = oy + ly as u16;

            match pad[ly + 1][lx + 1] {
                Some(look) => {
                    if let Some(id) = self.thing(gx, gy) {
                        tiles.push(StaticTile {
                            id,
                            x: lx as u8,
                            y: ly as u8,
                            z: look.z,
                            hue: 0,
                        });
                    }
                }
                None => {
                    if let Some(wall_z) = adjacent_carved_z(&pad, lx + 1, ly + 1) {
                        let pick = (hash(
                            self.render_seed,
                            SALT_WALL_VARIANT,
                            u64::from(gx),
                            u64::from(gy),
                        ) % palette::WALL_STATIC.len() as u64)
                            as usize;
                        tiles.push(StaticTile {
                            id: palette::WALL_STATIC[pick],
                            x: lx as u8,
                            y: ly as u8,
                            z: wall_z,
                            hue: 0,
                        });
                    }
                }
            }
        }
        Ok(tiles)
    }
}

/// Center tile `(x, y)` of a [`SpaceSpec`].
pub(super) const fn space_center(space: &SpaceSpec) -> (u16, u16) {
    (space.x + space.width / 2, space.y + space.height / 2)
}

/// Says which spaces and openings a walk that is too steep belongs to.
fn too_steep_to_join(
    steep: &TooSteep,
    spaces: &BTreeMap<String, SpaceSpec>,
    rects: &[CarvedRect],
    openings: &[ResolvedOpening],
) -> SynthError {
    let along = |rect: &CarvedRect| steep.walk.iter().any(|&(x, y)| rect.contains(x, y));
    let space_at = |tile: Option<&Tile>| {
        spaces
            .iter()
            .zip(rects)
            .find(|(_, room)| tile.is_some_and(|&(x, y)| room.contains(x, y)))
            .map_or_else(Default::default, |((name, space), _)| {
                (name.clone(), space.z)
            })
    };
    let (high, high_z) = space_at(steep.walk.first());
    let (low, low_z) = space_at(steep.walk.last());
    SynthError::TooSteepToJoin {
        openings: openings
            .iter()
            .filter(|opening| rects[opening.rects.clone()].iter().any(along))
            .map(|opening| opening.id.clone())
            .collect(),
        high,
        high_z,
        low,
        low_z,
        steps: steep.walk.len().saturating_sub(1),
    }
}

/// Samples a corridor width from the manifest's [`CorridorGrammar`].
fn pick_grammar_width(manifest: &DungeonManifest, rng: &mut SplitMix64) -> u8 {
    let g = &manifest.corridors;
    if rng.next_permille() < g.narrow_passage_ratio_permille {
        g.narrow_width
    } else {
        let span = usize::from(g.max_width - g.min_width + 1);
        g.min_width + rng.next_range(span) as u8
    }
}

/// Digs out the first opening of `plans` that fell in by chance, may be open and is `wanted`.
/// Returns whether there was one.
fn dig_out(plans: &mut [OpeningPlan<'_>], wanted: impl Fn(&OpeningPlan<'_>) -> bool) -> bool {
    let fell = |plan: &&mut OpeningPlan<'_>| plan.fallback_state().is_some() && wanted(plan);
    let Some(plan) = plans.iter_mut().find(fell) else {
        return false;
    };
    plan.state = plan.fallback_state().unwrap_or(plan.state);
    true
}

/// The inside of every space whose stamp has one drawn, told of the tunnels that come in and of
/// the places a portal may stand on. The cycle's seed has no say but in the tunnels.
fn furnish_spaces(manifest: &DungeonManifest, rects: &[CarvedRect]) -> Vec<Interior> {
    let tunnels = &rects[manifest.spaces.len()..];
    let inside = |(name, space): (&String, &SpaceSpec)| {
        let stamp = space.stamp.as_deref()?;
        let room = TileRect::new(
            space.x,
            space.y,
            space.x + space.width - 1,
            space.y + space.height - 1,
        );
        let mouths = tunnels
            .iter()
            .filter(|tunnel| tunnel.touches_area(room))
            .flat_map(|tunnel| {
                // Both ends of the stretch of it that lies in the room, for one that runs through.
                let (x0, x1) = (tunnel.x0.max(room.min_x), tunnel.x1.min(room.max_x));
                let (y0, y1) = (tunnel.y0.max(room.min_y), tunnel.y1.min(room.max_y));
                let (x, y) = (tunnel.x0.midpoint(tunnel.x1), tunnel.y0.midpoint(tunnel.y1));
                if tunnel.x1 - tunnel.x0 > tunnel.y1 - tunnel.y0 {
                    [(x0, y), (x1, y)]
                } else {
                    [(x, y0), (x, y1)]
                }
            })
            .map(|(x, y)| {
                (
                    x.clamp(room.min_x, room.max_x),
                    y.clamp(room.min_y, room.max_y),
                )
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let slots = manifest
            .portal_slots
            .iter()
            .filter(|slot| slot.zone == *name);
        let portals = slots
            .filter_map(|slot| slot.candidate_points())
            .flatten()
            .map(|at| (at.x, at.y))
            .collect();
        let size = (space.width, space.height);
        Interior::new((name, stamp), (space.x, space.y), size, mouths, portals)
    };
    manifest.spaces.iter().filter_map(inside).collect()
}

/// Synthesizes a deterministic BIM-lite dungeon floor and validates connectivity, walk-Z, and LOS.
///
/// The output blocks are bit-identical for any equal `(manifest.manifest_hash(), cycle_seed,
/// echo.echo_hash())` tuple regardless of TOML key/element ordering or block query order.
///
/// # Errors
/// Returns [`SynthError`] if the manifest is invalid, any required space or active portal is
/// unreachable from the hub (`"monument_hall"` if present, else the first space in sorted key
/// order), openings bring two spaces too close together for the height between them, a carved step
/// violates `MAX_STEP_HEIGHT`, or an anchor space fails LOS sanity.
pub fn synthesize(
    manifest: &DungeonManifest,
    cycle_seed: u64,
    echo: &CycleEchoSummary,
) -> Result<SynthesizedDungeon, SynthError> {
    manifest.validate()?;

    let manifest_hash = manifest.manifest_hash();
    let echo_hash = echo.echo_hash();
    let mut rng = SplitMix64::from_tuple(manifest_hash, cycle_seed, echo_hash);
    let render_seed = mix64(manifest_hash ^ cycle_seed ^ echo_hash);
    let [floor_w, floor_h] = manifest.dimensions;

    // Canonical hub selection: "monument_hall" if declared, else first sorted space key.
    let hub_name = if manifest.spaces.contains_key(HUB_SPACE_NAME) {
        HUB_SPACE_NAME.to_owned()
    } else {
        manifest
            .spaces
            .keys()
            .next()
            .cloned()
            .ok_or(ManifestError::NoSpaces)?
    };
    let hub_center = space_center(&manifest.spaces[&hub_name]);

    // Sort openings by ID so synthesis is independent of TOML declaration order.
    let mut sorted_openings: Vec<&OpeningSpec> = manifest.openings.iter().collect();
    sorted_openings.sort_unstable_by(|a, b| a.id.cmp(&b.id));

    let mut plans: Vec<OpeningPlan<'_>> = Vec::with_capacity(sorted_openings.len());
    for spec in sorted_openings {
        let mut pool = spec.state_pool.clone();
        pool.sort_unstable();
        let (state, forced_by_echo) = match echo.opening_states.get(&spec.id) {
            Some(&override_state) => (override_state, true),
            None => (pool[rng.next_range(pool.len())], false),
        };
        let bend_ratio_roll = rng.next_u64();
        let offset_a = rng.next_u64();
        let offset_b = rng.next_u64();
        plans.push(OpeningPlan {
            spec,
            state,
            forced_by_echo,
            bend_ratio_roll,
            offset_a,
            offset_b,
        });
    }

    // Generate deterministic shortcut pairs from CorridorGrammar.
    let space_names: Vec<&str> = manifest.spaces.keys().map(String::as_str).collect();
    let mut shortcuts = Vec::new();
    if space_names.len() >= 2 {
        for _ in 0..manifest.corridors.shortcut_count {
            let ia = rng.next_range(space_names.len());
            let mut ib = rng.next_range(space_names.len() - 1);
            if ib >= ia {
                ib += 1;
            }
            let width = pick_grammar_width(manifest, &mut rng);
            let bend_roll = rng.next_u64();
            let off_a = rng.next_u64();
            let off_b = rng.next_u64();
            shortcuts.push((ia, ib, width, bend_roll, off_a, off_b));
        }
    }

    // Generate deterministic anthill side-corridors per space.
    let mut branches = Vec::new();
    for &name in &space_names {
        let space = &manifest.spaces[name];
        if rng.next_permille() < manifest.corridors.branching_density_permille {
            let count = 1 + rng.next_range(2);
            for _ in 0..count {
                let width = pick_grammar_width(manifest, &mut rng);
                let side = rng.next_range(4);
                let off = rng.next_u64();
                let len = rng.next_u64();
                if let Some(rect) =
                    build_anthill_branch(space, width, side, off, len, floor_w, floor_h)
                {
                    branches.push(rect);
                }
            }
        }
    }

    // Select active portal coordinate per slot in canonical order.
    let mut canonical_slots: Vec<(String, Vec<Point3D>)> =
        Vec::with_capacity(manifest.portal_slots.len());
    for slot in &manifest.portal_slots {
        let mut pts = slot
            .candidate_points()
            .ok_or_else(|| SynthError::InvalidPortalSlot {
                zone: slot.zone.clone(),
            })?;
        pts.sort_unstable_by_key(|p| (p.x, p.y, p.z));
        canonical_slots.push((slot.zone.clone(), pts));
    }
    canonical_slots.sort_unstable_by(|(za, pa), (zb, pb)| {
        let ka: Vec<(u16, u16, i8)> = pa.iter().map(|p| (p.x, p.y, p.z)).collect();
        let kb: Vec<(u16, u16, i8)> = pb.iter().map(|p| (p.x, p.y, p.z)).collect();
        (za, ka).cmp(&(zb, kb))
    });

    let mut active_portals: BTreeMap<String, Point3D> = BTreeMap::new();
    let mut all_selected_portals: Vec<(String, Point3D)> =
        Vec::with_capacity(canonical_slots.len());
    for (zone, pts) in canonical_slots {
        let chosen = pts[rng.next_range(pts.len())];
        active_portals.entry(zone.clone()).or_insert(chosen);
        all_selected_portals.push((zone, chosen));
    }

    // Build geometry & run BIM-lite clash detection. If an unforced random Collapse isolates a
    // declared space AND that opening offers Open/FloodedMiasma in its pool, promote it and recheck.
    let bridges = |plan: &OpeningPlan<'_>, reached: &dyn Fn(Tile) -> bool| {
        let end = |space: &String| reached(space_center(&manifest.spaces[space]));
        end(&plan.spec.from) != end(&plan.spec.to)
    };
    let mut dropped_extras;
    let (rects, levelled, resolved_openings, extras, visited) = loop {
        let mut built = build_geometry(manifest, &plans, &shortcuts, &branches);
        let mut levelled = level_tunnels(&built.rects);
        dropped_extras = levelled.is_err();
        if dropped_extras {
            // The grammar's extras may bring two rooms too close; the floor does without them.
            built = build_geometry(manifest, &plans, &[], &[]);
            levelled = level_tunnels(&built.rects);
        }
        let BuiltGeometry {
            rects,
            resolved_openings,
            extras,
        } = built;
        let levelled = levelled.map_err(|steep| {
            too_steep_to_join(&steep, &manifest.spaces, &rects, &resolved_openings)
        })?;

        // A giant fits no narrow passage: where only those are left to a space, a wider tunnel
        // that fell in is dug out, if the plan has one.
        let wide = giants_floor(&rects, hub_center);
        let reached = |(x, y): Tile| wide.iter().any(|rect| rect.contains(x, y));
        let fits = |plan: &OpeningPlan<'_>| !plan.spec.is_narrow_passage();
        if dig_out(&mut plans, |plan| fits(plan) && bridges(plan, &reached)) {
            continue;
        }

        let (visited, step_err) = bfs_walkable(&rects, &levelled, floor_w, floor_h, hub_center);

        if let Some(err) = step_err {
            return Err(err);
        }

        let unreachable_space: Option<String> = manifest
            .spaces
            .iter()
            .find(|(_, spec)| {
                let (cx, cy) = space_center(spec);
                !visited.contains(cx, cy)
            })
            .map(|(name, _)| name.clone());

        if let Some(missing) = unreachable_space {
            // Try promoting a randomly collapsed opening bridging reachable <-> unreachable.
            if dig_out(&mut plans, |plan| {
                bridges(plan, &|(x, y)| visited.contains(x, y))
            }) {
                continue;
            }
            return Err(SynthError::DisconnectedSpace {
                hub: hub_name,
                space: missing,
            });
        }

        break (rects, levelled, resolved_openings, extras, visited);
    };

    // Verify every selected portal coordinate is reachable by BFS and rests at a walkable Z.
    for (zone, portal) in &all_selected_portals {
        if !visited.contains(portal.x, portal.y) {
            return Err(SynthError::DisconnectedPortal {
                hub: hub_name,
                zone: zone.clone(),
                x: portal.x,
                y: portal.y,
                z: portal.z,
            });
        }
        if let Some(cell) = sample_floor(&rects, &levelled, portal.x, portal.y)
            && (i32::from(portal.z) - i32::from(cell.z)).abs() > MAX_STEP_HEIGHT
        {
            return Err(SynthError::UnwalkableStep {
                from_x: portal.x,
                from_y: portal.y,
                from_z: cell.z,
                to_x: portal.x,
                to_y: portal.y,
                to_z: portal.z,
                reason: "portal Z differs from floor surface by more than MAX_STEP_HEIGHT",
            });
        }
    }

    // Sanity-check interior LOS inside every anchor space.
    validate_anchor_los(&manifest.spaces, &rects)?;

    let derivation_hash = compute_derivation_hash(manifest_hash, cycle_seed, echo_hash);
    let interiors = furnish_spaces(manifest, &rects);
    let niches = niches::dig(&rects, &levelled, (floor_w, floor_h), render_seed);

    Ok(SynthesizedDungeon {
        manifest_hash,
        cycle_seed,
        derivation_hash,
        render_seed,
        width: floor_w,
        height: floor_h,
        spaces: manifest.spaces.clone(),
        resolved_openings,
        narrow_passage_rects: narrow_floor(&rects),
        active_portals,
        space_mortality: echo.space_mortality.clone(),
        rects,
        levelled,
        dropped_extras,
        extras,
        interiors,
        niches,
    })
}

#[cfg(test)]
#[path = "synth_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "crossing_tests.rs"]
mod crossing_tests;

#[cfg(test)]
#[path = "interiors_floor_tests.rs"]
mod interiors_floor_tests;
