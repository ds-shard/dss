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
//! All arithmetic is pure integer math (no `f32`/`f64`, no `HashMap`/`HashSet`, no
//! `DefaultHasher`). Randomness comes solely from SplitMix64 (`procgen::mix64` / `procgen::hash`)
//! seeded from `(manifest.manifest_hash(), cycle_seed, echo.echo_hash())`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uo_types::Point3D;

use crate::dungeon::heights::{Tile, TooSteep, level_tunnels};
use crate::dungeon::manifest::{
    DungeonManifest, Fnv1a64, MAX_NARROW_WIDTH, ManifestError, OpeningKind, OpeningSpec, SpaceSpec,
    TunnelState,
};
use crate::error::DataError;
use crate::los::{EYE_HEIGHT, MAX_LOS_RANGE, bresenham_3d};
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
use crate::physics::MAX_STEP_HEIGHT;
use crate::procgen::{hash, mix64};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range};

/// Schema version tag folded into [`SynthesizedDungeon::derivation_hash`].
///
/// Bump this whenever synthesizer output changes for an identical
/// `(manifest_hash, cycle_seed, echo_hash)` tuple (RFC-0040 functional reproducibility).
pub const SYNTH_SCHEMA_VERSION: u32 = 2;
/// Canonical hash schema version tag for [`CycleEchoSummary::echo_hash`].
const ECHO_HASH_SCHEMA_VERSION: u32 = 1;
/// Hub space preferred as the BFS connectivity root when declared.
const HUB_SPACE_NAME: &str = "monument_hall";

/// SplitMix64 increment constant (golden ratio).
const SPLITMIX_INC: u64 = 0x9E37_79B9_7F4A_7C15;
/// Domain-separation salts for tile rendering hashes.
const SALT_TILE_VARIANT: u64 = 0x517C_C1B7_2722_0A95;
const SALT_WALL_VARIANT: u64 = 0x94D0_49BB_1331_11EB;
const SALT_RUBBLE_VARIANT: u64 = 0xBF58_476D_1CE4_E5B9;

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
    /// Solid stone wall statics ringing carved rooms and corridors (`IMPASSABLE | WALL`, h=22).
    pub(crate) const WALL_STATIC: [u16; 3] = [0x0080, 0x0081, 0x0082];
    /// Boulder/rubble statics blocking `Collapsed` openings (`IMPASSABLE`, h=2..=3; matches
    /// `BOULDERS` in `rafdonia/palette.rs` and 7.0.x `tiledata.mul`).
    pub(crate) const RUBBLE_STATIC: [u16; 4] = [0x1363, 0x1364, 0x1365, 0x1366];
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
    rects: Range<usize>,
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

/// Semantic kind of a carved axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RectKind {
    /// Fixed anchor `SpaceSpec` interior (highest priority; always walkable).
    AnchorFloor,
    /// Open carved corridor floor (walkable).
    CorridorFloor,
    /// Flooded miasma corridor floor (walkable, marked with miasma floor tile).
    MiasmaFloor,
    /// Collapsed opening rubble (blocks walkability outside anchor spaces and open paths).
    CollapsedRubble,
}

impl RectKind {
    const fn priority(self) -> u8 {
        match self {
            Self::CollapsedRubble => 1,
            Self::MiasmaFloor => 2,
            Self::CorridorFloor => 3,
            Self::AnchorFloor => 4,
        }
    }

    const fn is_walkable(self) -> bool {
        !matches!(self, Self::CollapsedRubble)
    }
}

/// Direction along which a corridor segment ramps from `z0` to `z1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RampAxis {
    Flat,
    Horizontal,
    Vertical,
}

/// Compact axis-aligned carved primitive covering inclusive tile bounds `[x0..=x1, y0..=y1]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CarvedRect {
    pub(super) x0: u16,
    pub(super) y0: u16,
    pub(super) x1: u16,
    pub(super) y1: u16,
    kind: RectKind,
    axis: RampAxis,
    /// Start coordinate along `axis` for Z interpolation.
    ramp_start: u16,
    /// End coordinate along `axis` for Z interpolation.
    ramp_end: u16,
    pub(super) z0: i8,
    pub(super) z1: i8,
    /// True if this segment belongs to a narrow passage (`width <= MAX_NARROW_WIDTH`).
    is_narrow: bool,
}

impl CarvedRect {
    const fn bounds(&self) -> (u16, u16, u16, u16) {
        (self.x0, self.y0, self.x1, self.y1)
    }

    const fn overlaps(&self, min_x: u16, min_y: u16, max_x: u16, max_y: u16) -> bool {
        self.x0 <= max_x && self.x1 >= min_x && self.y0 <= max_y && self.y1 >= min_y
    }

    const fn contains(&self, x: u16, y: u16) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }

    fn z_at(&self, x: u16, y: u16) -> i8 {
        match self.axis {
            RampAxis::Flat => self.z0,
            RampAxis::Horizontal => ramp_z(x, self.ramp_start, self.ramp_end, self.z0, self.z1),
            RampAxis::Vertical => ramp_z(y, self.ramp_start, self.ramp_end, self.z0, self.z1),
        }
    }
}

/// Integer linear ramp from `(start, z0)` to `(end, z1)`, clamping outside `[start, end]`.
fn ramp_z(pos: u16, start: u16, end: u16, z0: i8, z1: i8) -> i8 {
    if start == end || z0 == z1 {
        return z0;
    }
    let lo = start.min(end);
    let hi = start.max(end);
    let clamped = pos.clamp(lo, hi);
    let len = i32::from(end) - i32::from(start);
    let off = i32::from(clamped) - i32::from(start);
    let dz = i32::from(z1) - i32::from(z0);
    // Integer division truncates deterministically toward zero across all platforms.
    (i32::from(z0) + (dz * off) / len) as i8
}

/// Resolved cell content stored in the 10×10 block scratchpad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CellSample {
    pub(super) kind: RectKind,
    pub(super) z: i8,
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
    narrow_passage_rects: Vec<(u16, u16, u16, u16)>,
    active_portals: BTreeMap<String, Point3D>,
    space_mortality: BTreeMap<String, u32>,
    rects: Vec<CarvedRect>,
    /// Tunnel tiles that lie at another height than their rect draws them at.
    levelled: BTreeMap<Tile, i8>,
    dropped_extras: bool,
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

    /// Inclusive tile rectangles `(min_x, min_y, max_x, max_y)` for narrow passages
    /// (`width <= MAX_NARROW_WIDTH`, RFC-0041).
    #[must_use]
    pub fn narrow_passage_rects(&self) -> Vec<(u16, u16, u16, u16)> {
        self.narrow_passage_rects.clone()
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
    #[cfg(test)]
    fn sample_tile(&self, x: u16, y: u16) -> Option<CellSample> {
        sample_floor(&self.rects, &self.levelled, x, y)
    }

    /// Builds the 10×10 neighborhood scratchpad covering `[ox-1..=ox+8, oy-1..=oy+8]`.
    /// Returns `None` when no carved geometry touches the block or its 1-tile perimeter.
    fn block_scratch(&self, ox: u16, oy: u16) -> Option<[[Option<CellSample>; 10]; 10]> {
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
        if touching.is_empty() {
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
                *slot = sample_from_refs(&touching, tx, ty)
                    .map(|cell| at_levelled_height(cell, &self.levelled, (tx, ty)));
            }
        }
        Some(pad)
    }

    fn check_block(&self, pos: BlockPos) -> Result<(u16, u16), DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        Ok(pos.origin())
    }
}

/// Evaluates the winning [`CellSample`] at `(x, y)` across `rects`.
pub(super) fn sample_from_rects(rects: &[CarvedRect], x: u16, y: u16) -> Option<CellSample> {
    let mut best: Option<CellSample> = None;
    for rect in rects {
        if !rect.contains(x, y) {
            continue;
        }
        let better = match best {
            None => true,
            Some(prev) => rect.kind.priority() > prev.kind.priority(),
        };
        if better {
            best = Some(CellSample {
                kind: rect.kind,
                z: rect.z_at(x, y),
            });
        }
    }
    best
}

/// `cell` at the height its tile was levelled to, if it was.
fn at_levelled_height(cell: CellSample, levelled: &BTreeMap<Tile, i8>, tile: Tile) -> CellSample {
    let z = levelled.get(&tile).copied().unwrap_or(cell.z);
    CellSample { z, ..cell }
}

/// The floor at `(x, y)`: the winning rect there, at its levelled height.
fn sample_floor(
    rects: &[CarvedRect],
    levelled: &BTreeMap<Tile, i8>,
    x: u16,
    y: u16,
) -> Option<CellSample> {
    sample_from_rects(rects, x, y).map(|cell| at_levelled_height(cell, levelled, (x, y)))
}

/// Evaluates the winning [`CellSample`] at `(x, y)` across a filtered slice of rect refs.
fn sample_from_refs(rects: &[&CarvedRect], x: u16, y: u16) -> Option<CellSample> {
    let mut best: Option<CellSample> = None;
    for rect in rects {
        if !rect.contains(x, y) {
            continue;
        }
        let better = match best {
            None => true,
            Some(prev) => rect.kind.priority() > prev.kind.priority(),
        };
        if better {
            best = Some(CellSample {
                kind: rect.kind,
                z: rect.z_at(x, y),
            });
        }
    }
    best
}

/// If void cell `(px, py)` in the 10×10 pad has an 8-adjacent carved neighbor, returns that
/// neighbor's Z so the perimeter wall sits at floor level and edge land corners stay flat.
fn adjacent_carved_z(pad: &[[Option<CellSample>; 10]; 10], px: usize, py: usize) -> Option<i8> {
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
                Some(sample) => {
                    let id = match sample.kind {
                        RectKind::AnchorFloor => palette::ANCHOR_FLOOR[variant],
                        RectKind::CorridorFloor | RectKind::CollapsedRubble => {
                            palette::STONE_FLOOR[variant]
                        }
                        RectKind::MiasmaFloor => palette::MIASMA_FLOOR[variant],
                    };
                    LandCell { id, z: sample.z }
                }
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
                Some(sample) if sample.kind == RectKind::CollapsedRubble => {
                    let pick = (hash(
                        self.render_seed,
                        SALT_RUBBLE_VARIANT,
                        u64::from(gx),
                        u64::from(gy),
                    ) & 3) as usize;
                    tiles.push(StaticTile {
                        id: palette::RUBBLE_STATIC[pick],
                        x: lx as u8,
                        y: ly as u8,
                        z: sample.z,
                        hue: 0,
                    });
                }
                Some(_) => {}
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
const fn space_center(space: &SpaceSpec) -> (u16, u16) {
    (space.x + space.width / 2, space.y + space.height / 2)
}

/// Internal working record for a resolved opening during synthesis and fallback promotion.
struct OpeningPlan<'a> {
    spec: &'a OpeningSpec,
    state: TunnelState,
    forced_by_echo: bool,
    bend_ratio_roll: u64,
    offset_a: u64,
    offset_b: u64,
}

impl OpeningPlan<'_> {
    fn fallback_state(&self) -> Option<TunnelState> {
        if self.forced_by_echo || self.state != TunnelState::Collapsed {
            return None;
        }
        if self.spec.state_pool.contains(&TunnelState::Open) {
            Some(TunnelState::Open)
        } else if self.spec.state_pool.contains(&TunnelState::FloodedMiasma) {
            Some(TunnelState::FloodedMiasma)
        } else {
            None
        }
    }
}

/// Clamps `desired` inside `[lo, hi]` with margins for corridor width `w` when the span permits.
fn clamp_with_margin(desired: u16, lo: u16, hi: u16, width: u8) -> u16 {
    let half_before = u16::from(width / 2);
    let half_after = u16::from(width - 1 - width / 2);
    let span = hi.saturating_sub(lo).saturating_add(1);
    if span <= u16::from(width) {
        return lo + span / 2;
    }
    let m_lo = lo.saturating_add(half_before);
    let m_hi = hi.saturating_sub(half_after);
    desired.clamp(m_lo, m_hi)
}

/// Axis orientation of the doorway leaving space `a` toward space `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CorridorAxis {
    Horizontal,
    Vertical,
}

/// Picks facing doorway coordinates `(ax, ay)` on `a` and `(bx, by)` on `b`, slightly jittered
/// by `offset_a`/`offset_b` so re-seeded cycles reshape corridors while preserving anchor rooms.
fn pick_endpoints(
    a: &SpaceSpec,
    b: &SpaceSpec,
    width: u8,
    offset_a: u64,
    offset_b: u64,
) -> ((u16, u16), (u16, u16), CorridorAxis) {
    let a_x1 = a.x + a.width - 1;
    let a_y1 = a.y + a.height - 1;
    let b_x1 = b.x + b.width - 1;
    let b_y1 = b.y + b.height - 1;

    let jitter = |lo: u16, hi: u16, roll: u64| -> u16 {
        let half_before = u16::from(width / 2);
        let half_after = u16::from(width - 1 - width / 2);
        let span = hi.saturating_sub(lo).saturating_add(1);
        if span <= u16::from(width) {
            return lo + span / 2;
        }
        let m_lo = lo + half_before;
        let m_hi = hi - half_after;
        let usable = m_hi - m_lo + 1;
        // Stay within the middle half when wide enough for clean looking doorways.
        let pad = usable / 4;
        let sub_lo = m_lo + pad;
        let sub_hi = m_hi - pad;
        let sub_span = sub_hi - sub_lo + 1;
        sub_lo + (roll % u64::from(sub_span)) as u16
    };

    if a.x > b_x1 {
        // `a` is east of `b`.
        let ay = jitter(a.y, a_y1, offset_a);
        let by = jitter(b.y, b_y1, offset_b);
        ((a.x, ay), (b_x1, by), CorridorAxis::Horizontal)
    } else if b.x > a_x1 {
        // `a` is west of `b`.
        let ay = jitter(a.y, a_y1, offset_a);
        let by = jitter(b.y, b_y1, offset_b);
        ((a_x1, ay), (b.x, by), CorridorAxis::Horizontal)
    } else if a.y > b_y1 {
        // `a` is south of `b`.
        let ax = jitter(a.x, a_x1, offset_a);
        let bx = jitter(b.x, b_x1, offset_b);
        ((ax, a.y), (bx, b_y1), CorridorAxis::Vertical)
    } else if b.y > a_y1 {
        // `a` is north of `b`.
        let ax = jitter(a.x, a_x1, offset_a);
        let bx = jitter(b.x, b_x1, offset_b);
        ((ax, a_y1), (bx, b.y), CorridorAxis::Vertical)
    } else {
        // Overlapping spaces: connect their centers.
        let (acx, acy) = space_center(a);
        let (bcx, bcy) = space_center(b);
        (
            (
                clamp_with_margin(acx, a.x, a_x1, width),
                clamp_with_margin(acy, a.y, a_y1, width),
            ),
            (
                clamp_with_margin(bcx, b.x, b_x1, width),
                clamp_with_margin(bcy, b.y, b_y1, width),
            ),
            CorridorAxis::Horizontal,
        )
    }
}

/// Clamps `[start, end]` into `[min_bound, max_bound]` **before** expanding by
/// `half_before`/`half_after`, guaranteeing `lo <= hi` and staying within bounds even when a
/// space touches the map border.
fn clamp_span(
    start: u16,
    end: u16,
    min_bound: u16,
    max_bound: u16,
    half_before: u16,
    half_after: u16,
) -> (u16, u16) {
    let s = start.min(end).clamp(min_bound, max_bound);
    let e = start.max(end).clamp(min_bound, max_bound);
    (
        s.saturating_sub(half_before).max(min_bound),
        e.saturating_add(half_after).min(max_bound),
    )
}

/// Builds 1 to 3 axis-aligned [`CarvedRect`] segments forming a Z-shaped corridor from
/// `(ax, ay, z_a)` to `(bx, by, z_b)` with clear width `width`.
///
/// Leaving both doorways orthogonally and bending at a midpoint strictly inside the gap ensures
/// the perpendicular segment never scrapes along a room wall with a steep elevation cliff.
#[allow(clippy::too_many_arguments)]
fn build_z_corridor(
    ax: u16,
    ay: u16,
    z_a: i8,
    bx: u16,
    by: u16,
    z_b: i8,
    width: u8,
    kind: RectKind,
    axis: CorridorAxis,
    bend_ratio_roll: u64,
    floor_w: u16,
    floor_h: u16,
) -> Vec<CarvedRect> {
    let half_before = u16::from(width / 2);
    let half_after = u16::from(width - 1 - width / 2);
    let is_narrow = width <= MAX_NARROW_WIDTH;
    let max_x_bound = floor_w.saturating_sub(2);
    let max_y_bound = floor_h.saturating_sub(2);
    let min_bound = u16::from(floor_w > 2 && floor_h > 2);

    let make_h = |x_start: u16, x_end: u16, y_mid: u16, zs: i8, ze: i8| {
        let (x0, x1) = clamp_span(
            x_start,
            x_end,
            min_bound,
            max_x_bound,
            half_before,
            half_after,
        );
        let (y0, y1) = clamp_span(
            y_mid,
            y_mid,
            min_bound,
            max_y_bound,
            half_before,
            half_after,
        );
        CarvedRect {
            x0,
            x1,
            y0,
            y1,
            kind,
            axis: if x_start == x_end || zs == ze {
                RampAxis::Flat
            } else {
                RampAxis::Horizontal
            },
            ramp_start: x_start,
            ramp_end: x_end,
            z0: zs,
            z1: ze,
            is_narrow,
        }
    };

    let make_v = |y_start: u16, y_end: u16, x_mid: u16, zs: i8, ze: i8| {
        let (x0, x1) = clamp_span(
            x_mid,
            x_mid,
            min_bound,
            max_x_bound,
            half_before,
            half_after,
        );
        let (y0, y1) = clamp_span(
            y_start,
            y_end,
            min_bound,
            max_y_bound,
            half_before,
            half_after,
        );
        CarvedRect {
            x0,
            x1,
            y0,
            y1,
            kind,
            axis: if y_start == y_end || zs == ze {
                RampAxis::Flat
            } else {
                RampAxis::Vertical
            },
            ramp_start: y_start,
            ramp_end: y_end,
            z0: zs,
            z1: ze,
            is_narrow,
        }
    };

    let dx = i32::from(ax.abs_diff(bx));
    let dy = i32::from(ay.abs_diff(by));
    let total = dx + dy;

    if dx == 0 {
        return vec![make_v(ay, by, ax, z_a, z_b)];
    }
    if dy == 0 {
        return vec![make_h(ax, bx, ay, z_a, z_b)];
    }

    let lerp_z = |dist: i32| -> i8 {
        (i32::from(z_a) + ((i32::from(z_b) - i32::from(z_a)) * dist) / total) as i8
    };
    // Pick midpoint in the middle third of the gap so the turn stays well clear of both walls.
    let pick_mid = |s: u16, e: u16| -> u16 {
        let lo = s.min(e);
        let hi = s.max(e);
        let span = hi - lo;
        if span <= 2 {
            return lo + span / 2;
        }
        let pad = (span / 3).max(1);
        let sub_lo = lo + pad;
        let sub_hi = hi - pad;
        if sub_lo >= sub_hi {
            lo + span / 2
        } else {
            sub_lo + (bend_ratio_roll % u64::from(sub_hi - sub_lo + 1)) as u16
        }
    };

    match axis {
        CorridorAxis::Horizontal => {
            let mid_x = pick_mid(ax, bx);
            let d1 = i32::from(ax.abs_diff(mid_x));
            let d2 = dy;
            let z1 = lerp_z(d1);
            let z2 = lerp_z(d1 + d2);
            vec![
                make_h(ax, mid_x, ay, z_a, z1),
                make_v(ay, by, mid_x, z1, z2),
                make_h(mid_x, bx, by, z2, z_b),
            ]
        }
        CorridorAxis::Vertical => {
            let mid_y = pick_mid(ay, by);
            let d1 = i32::from(ay.abs_diff(mid_y));
            let d2 = dx;
            let z1 = lerp_z(d1);
            let z2 = lerp_z(d1 + d2);
            vec![
                make_v(ay, mid_y, ax, z_a, z1),
                make_h(ax, bx, mid_y, z1, z2),
                make_v(mid_y, by, bx, z2, z_b),
            ]
        }
    }
}

/// Returns true if any segment overlaps a space other than `from_key` or `to_key`.
fn overlaps_other_space(
    segments: &[CarvedRect],
    spaces: &BTreeMap<String, SpaceSpec>,
    from_key: &str,
    to_key: &str,
) -> bool {
    for (name, space) in spaces {
        if name == from_key || name == to_key {
            continue;
        }
        let sx1 = space.x + space.width - 1;
        let sy1 = space.y + space.height - 1;
        if segments
            .iter()
            .any(|seg| seg.overlaps(space.x, space.y, sx1, sy1))
        {
            return true;
        }
    }
    false
}

/// Returns true if any segment overlaps **or is 4-adjacent to** an existing walkable carved rect
/// with a Z jump above `MAX_STEP_HEIGHT` across any shared or exiting tile boundary.
///
/// Checking every boundary tile pair (both non-overlapping 4-adjacent seams and the tiles stepping
/// out of an overlap rectangle from one rect into the other) matches `bfs_walkable` exactly,
/// including integer-division truncation on linear ramps.
fn clashes_existing_elevation(segments: &[CarvedRect], existing: &[CarvedRect]) -> bool {
    let step_too_steep = |a: i8, b: i8| (i32::from(a) - i32::from(b)).abs() > MAX_STEP_HEIGHT;

    for seg in segments {
        for other in existing {
            if !other.kind.is_walkable() {
                continue;
            }

            // 1. Overlapping tiles: check interior differences AND steps exiting the overlap
            //    from `other` into `seg` (or `seg` into `other`).
            if seg.overlaps(other.x0, other.y0, other.x1, other.y1) {
                let ix0 = seg.x0.max(other.x0);
                let iy0 = seg.y0.max(other.y0);
                let ix1 = seg.x1.min(other.x1);
                let iy1 = seg.y1.min(other.y1);

                for cy in iy0..=iy1 {
                    for cx in ix0..=ix1 {
                        if step_too_steep(seg.z_at(cx, cy), other.z_at(cx, cy)) {
                            return true;
                        }
                    }
                    // West exit seam (ix0 - 1 <-> ix0)
                    if let Some(wx) = ix0.checked_sub(1) {
                        if seg.contains(wx, cy)
                            && step_too_steep(seg.z_at(wx, cy), other.z_at(ix0, cy))
                        {
                            return true;
                        }
                        if other.contains(wx, cy)
                            && step_too_steep(other.z_at(wx, cy), seg.z_at(ix0, cy))
                        {
                            return true;
                        }
                    }
                    // East exit seam (ix1 <-> ix1 + 1)
                    if let Some(ex) = ix1.checked_add(1) {
                        if seg.contains(ex, cy)
                            && step_too_steep(seg.z_at(ex, cy), other.z_at(ix1, cy))
                        {
                            return true;
                        }
                        if other.contains(ex, cy)
                            && step_too_steep(other.z_at(ex, cy), seg.z_at(ix1, cy))
                        {
                            return true;
                        }
                    }
                }
                for cx in ix0..=ix1 {
                    // North exit seam (iy0 - 1 <-> iy0)
                    if let Some(ny) = iy0.checked_sub(1) {
                        if seg.contains(cx, ny)
                            && step_too_steep(seg.z_at(cx, ny), other.z_at(cx, iy0))
                        {
                            return true;
                        }
                        if other.contains(cx, ny)
                            && step_too_steep(other.z_at(cx, ny), seg.z_at(cx, iy0))
                        {
                            return true;
                        }
                    }
                    // South exit seam (iy1 <-> iy1 + 1)
                    if let Some(sy) = iy1.checked_add(1) {
                        if seg.contains(cx, sy)
                            && step_too_steep(seg.z_at(cx, sy), other.z_at(cx, iy1))
                        {
                            return true;
                        }
                        if other.contains(cx, sy)
                            && step_too_steep(other.z_at(cx, sy), seg.z_at(cx, iy1))
                        {
                            return true;
                        }
                    }
                }
                continue;
            }

            // 2. Non-overlapping 4-adjacent horizontal seam (seg north or south of other).
            if seg.x0 <= other.x1 && seg.x1 >= other.x0 {
                let ix0 = seg.x0.max(other.x0);
                let ix1 = seg.x1.min(other.x1);
                let seam_y = if seg.y1.saturating_add(1) == other.y0 {
                    Some((seg.y1, other.y0))
                } else if other.y1.saturating_add(1) == seg.y0 {
                    Some((seg.y0, other.y1))
                } else {
                    None
                };
                if let Some((sy, oy)) = seam_y {
                    for cx in ix0..=ix1 {
                        if step_too_steep(seg.z_at(cx, sy), other.z_at(cx, oy)) {
                            return true;
                        }
                    }
                    continue;
                }
            }

            // 3. Non-overlapping 4-adjacent vertical seam (seg west or east of other).
            if seg.y0 <= other.y1 && seg.y1 >= other.y0 {
                let iy0 = seg.y0.max(other.y0);
                let iy1 = seg.y1.min(other.y1);
                let seam_x = if seg.x1.saturating_add(1) == other.x0 {
                    Some((seg.x1, other.x0))
                } else if other.x1.saturating_add(1) == seg.x0 {
                    Some((seg.x0, other.x1))
                } else {
                    None
                };
                if let Some((sx, ox)) = seam_x {
                    for cy in iy0..=iy1 {
                        if step_too_steep(seg.z_at(sx, cy), other.z_at(ox, cy)) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

/// Picks the longest straight segment bounds from a corridor's carved segments.
fn primary_segment_rect(segments: &[CarvedRect]) -> Option<(u16, u16, u16, u16)> {
    segments
        .iter()
        .max_by_key(|seg| {
            let w = u32::from(seg.x1 - seg.x0 + 1);
            let h = u32::from(seg.y1 - seg.y0 + 1);
            w.max(h)
        })
        .map(CarvedRect::bounds)
}

/// Generates a deterministic short anthill side-corridor branching outward from `space`.
fn build_anthill_branch(
    space: &SpaceSpec,
    width: u8,
    side: usize,
    offset_roll: u64,
    len_roll: u64,
    floor_w: u16,
    floor_h: u16,
) -> Option<CarvedRect> {
    let min_b = u16::from(floor_w > 2 && floor_h > 2);
    let max_x = floor_w.saturating_sub(2);
    let max_y = floor_h.saturating_sub(2);
    let half_before = u16::from(width / 2);
    let half_after = u16::from(width - 1 - width / 2);
    let len = 6 + (len_roll % 13) as u16;
    let is_narrow = width <= MAX_NARROW_WIDTH;

    let s_x1 = space.x + space.width - 1;
    let s_y1 = space.y + space.height - 1;

    let rect = match side % 4 {
        0 => {
            // North branch
            if space.y <= min_b + 1 || space.y > max_y {
                return None;
            }
            let cx = space.x + (offset_roll % u64::from(space.width)) as u16;
            let cx = clamp_with_margin(cx, space.x, s_x1, width);
            let y1 = space.y;
            let y0 = y1.saturating_sub(len).max(min_b);
            if y0 >= y1 {
                return None;
            }
            let (x0, x1) = clamp_span(cx, cx, min_b, max_x, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: y0,
                ramp_end: y1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
        1 => {
            // East branch
            if s_x1 >= max_x.saturating_sub(1) {
                return None;
            }
            let cy = space.y + (offset_roll % u64::from(space.height)) as u16;
            let cy = clamp_with_margin(cy, space.y, s_y1, width);
            let x0 = s_x1.max(min_b);
            let x1 = x0.saturating_add(len).min(max_x);
            if x1 <= x0 {
                return None;
            }
            let (y0, y1) = clamp_span(cy, cy, min_b, max_y, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: x0,
                ramp_end: x1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
        2 => {
            // South branch
            if s_y1 >= max_y.saturating_sub(1) {
                return None;
            }
            let cx = space.x + (offset_roll % u64::from(space.width)) as u16;
            let cx = clamp_with_margin(cx, space.x, s_x1, width);
            let y0 = s_y1.max(min_b);
            let y1 = y0.saturating_add(len).min(max_y);
            if y1 <= y0 {
                return None;
            }
            let (x0, x1) = clamp_span(cx, cx, min_b, max_x, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: y0,
                ramp_end: y1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
        _ => {
            // West branch
            if space.x <= min_b + 1 || space.x > max_x {
                return None;
            }
            let cy = space.y + (offset_roll % u64::from(space.height)) as u16;
            let cy = clamp_with_margin(cy, space.y, s_y1, width);
            let x1 = space.x;
            let x0 = x1.saturating_sub(len).max(min_b);
            if x0 >= x1 {
                return None;
            }
            let (y0, y1) = clamp_span(cy, cy, min_b, max_y, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: x0,
                ramp_end: x1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
    };
    Some(rect)
}

/// Intermediate output of [`build_geometry`].
struct BuiltGeometry {
    rects: Vec<CarvedRect>,
    resolved_openings: Vec<ResolvedOpening>,
    narrow_passage_rects: Vec<(u16, u16, u16, u16)>,
}

/// Assembles all carved rects (anchor rooms, resolved openings, grammar shortcuts and branches).
fn build_geometry(
    manifest: &DungeonManifest,
    plans: &[OpeningPlan<'_>],
    shortcuts: &[(usize, usize, u8, u64, u64, u64)],
    branches: &[CarvedRect],
) -> BuiltGeometry {
    let [floor_w, floor_h] = manifest.dimensions;
    let space_list: Vec<(&str, &SpaceSpec)> = manifest
        .spaces
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();

    let mut rects = Vec::new();
    let mut narrow_rects = BTreeSet::new();

    // 1. Anchor spaces (always flat, highest priority).
    for space in manifest.spaces.values() {
        rects.push(CarvedRect {
            x0: space.x,
            y0: space.y,
            x1: space.x + space.width - 1,
            y1: space.y + space.height - 1,
            kind: RectKind::AnchorFloor,
            axis: RampAxis::Flat,
            ramp_start: space.x,
            ramp_end: space.x,
            z0: space.z,
            z1: space.z,
            is_narrow: false,
        });
    }

    // 2. Declared openings.
    let mut resolved = Vec::with_capacity(plans.len());
    for plan in plans {
        let spec = plan.spec;
        let from_space = &manifest.spaces[&spec.from];
        let to_space = &manifest.spaces[&spec.to];
        let kind = match plan.state {
            TunnelState::Open => RectKind::CorridorFloor,
            TunnelState::Collapsed => RectKind::CollapsedRubble,
            TunnelState::FloodedMiasma => RectKind::MiasmaFloor,
        };
        let ((ax, ay), (bx, by), axis) = pick_endpoints(
            from_space,
            to_space,
            spec.width,
            plan.offset_a,
            plan.offset_b,
        );
        let segments = build_z_corridor(
            ax,
            ay,
            from_space.z,
            bx,
            by,
            to_space.z,
            spec.width,
            kind,
            axis,
            plan.bend_ratio_roll,
            floor_w,
            floor_h,
        );
        let corridor_rect = primary_segment_rect(&segments);
        let is_narrow = spec.is_narrow_passage();
        if is_narrow {
            for seg in &segments {
                narrow_rects.insert(seg.bounds());
            }
        }
        let first_rect = rects.len();
        rects.extend(segments);

        resolved.push(ResolvedOpening {
            id: spec.id.clone(),
            from: spec.from.clone(),
            to: spec.to.clone(),
            kind: spec.kind,
            material: spec.material.clone(),
            width: spec.width,
            is_narrow_passage: is_narrow,
            sound_transmission_permille: spec.sound_transmission_permille,
            state: plan.state,
            corridor_rect,
            rects: first_rect..rects.len(),
        });
    }

    // 3. Grammar shortcuts (skip any shortcut that would bisect a third room or create a Z cliff).
    for &(ia, ib, width, bend_roll, off_a, off_b) in shortcuts {
        let (key_a, space_a) = space_list[ia];
        let (key_b, space_b) = space_list[ib];
        let ((ax, ay), (bx, by), axis) = pick_endpoints(space_a, space_b, width, off_a, off_b);
        let segments = build_z_corridor(
            ax,
            ay,
            space_a.z,
            bx,
            by,
            space_b.z,
            width,
            RectKind::CorridorFloor,
            axis,
            bend_roll,
            floor_w,
            floor_h,
        );
        if overlaps_other_space(&segments, &manifest.spaces, key_a, key_b)
            || clashes_existing_elevation(&segments, &rects)
        {
            continue;
        }
        if width <= MAX_NARROW_WIDTH {
            for seg in &segments {
                narrow_rects.insert(seg.bounds());
            }
        }
        rects.extend(segments);
    }

    // 4. Grammar anthill side branches (skip any branch creating a steep Z clash).
    for &branch in branches {
        if clashes_existing_elevation(std::slice::from_ref(&branch), &rects) {
            continue;
        }
        if branch.is_narrow {
            narrow_rects.insert(branch.bounds());
        }
        rects.push(branch);
    }

    BuiltGeometry {
        rects,
        resolved_openings: resolved,
        narrow_passage_rects: narrow_rects.into_iter().collect(),
    }
}

/// Compact bitset over a `width × height` grid.
struct BitGrid {
    width: usize,
    words: Vec<u64>,
}

impl BitGrid {
    fn new(width: usize, height: usize) -> Self {
        let bits = width * height;
        Self {
            width,
            words: vec![0; bits.div_ceil(64)],
        }
    }

    fn insert(&mut self, x: u16, y: u16) -> bool {
        let idx = y as usize * self.width + x as usize;
        let word = idx / 64;
        let mask = 1u64 << (idx % 64);
        if self.words[word] & mask != 0 {
            return false;
        }
        self.words[word] |= mask;
        true
    }

    fn contains(&self, x: u16, y: u16) -> bool {
        let idx = y as usize * self.width + x as usize;
        (self.words[idx / 64] & (1u64 << (idx % 64))) != 0
    }
}

/// Tiles per side of a [`RectIndex`] cell.
const RECT_INDEX_CELL: usize = 64;

/// The carved rects that touch each 64×64-tile cell, in carving order, so sampling a tile reads
/// a handful of rects instead of the whole floor's. Same answers as [`sample_from_rects`].
struct RectIndex<'a> {
    columns: usize,
    cells: Vec<Vec<&'a CarvedRect>>,
}

impl<'a> RectIndex<'a> {
    fn new(rects: &'a [CarvedRect], width: u16, height: u16) -> Self {
        let columns = usize::from(width).div_ceil(RECT_INDEX_CELL);
        let rows = usize::from(height).div_ceil(RECT_INDEX_CELL);
        let mut cells = vec![Vec::new(); columns * rows];
        for rect in rects {
            let last_column = (usize::from(rect.x1) / RECT_INDEX_CELL).min(columns - 1);
            let last_row = (usize::from(rect.y1) / RECT_INDEX_CELL).min(rows - 1);
            for row in usize::from(rect.y0) / RECT_INDEX_CELL..=last_row {
                for column in usize::from(rect.x0) / RECT_INDEX_CELL..=last_column {
                    cells[row * columns + column].push(rect);
                }
            }
        }
        Self { columns, cells }
    }

    /// Samples a tile inside the floor.
    fn sample(&self, x: u16, y: u16) -> Option<CellSample> {
        let cell =
            usize::from(y) / RECT_INDEX_CELL * self.columns + usize::from(x) / RECT_INDEX_CELL;
        sample_from_refs(&self.cells[cell], x, y)
    }
}

/// Runs 4-connected BFS over walkable carved tiles starting at `start`, enforcing
/// `|z_next - z_cur| <= MAX_STEP_HEIGHT` on every transition.
///
/// Returns `(visited, first_unwalkable_step)` so callers can detect steep cliff ramps.
fn bfs_walkable(
    rects: &[CarvedRect],
    levelled: &BTreeMap<Tile, i8>,
    width: u16,
    height: u16,
    start: (u16, u16),
) -> (BitGrid, Option<SynthError>) {
    let index = RectIndex::new(rects, width, height);
    let mut visited = BitGrid::new(usize::from(width), usize::from(height));
    let sample = |x, y| {
        index
            .sample(x, y)
            .map(|cell| at_levelled_height(cell, levelled, (x, y)))
    };
    let Some(start_cell) = sample(start.0, start.1) else {
        return (visited, None);
    };
    if !start_cell.kind.is_walkable() {
        return (visited, None);
    }

    let mut queue = VecDeque::new();
    visited.insert(start.0, start.1);
    queue.push_back((start.0, start.1, start_cell.z));
    let mut step_err: Option<SynthError> = None;

    const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    while let Some((x, y, z)) = queue.pop_front() {
        for (dx, dy) in DIRS {
            let nx = i32::from(x) + dx;
            let ny = i32::from(y) + dy;
            if nx < 0 || ny < 0 || nx >= i32::from(width) || ny >= i32::from(height) {
                continue;
            }
            let (nx, ny) = (nx as u16, ny as u16);
            if visited.contains(nx, ny) {
                continue;
            }
            let Some(next) = sample(nx, ny) else {
                continue;
            };
            if !next.kind.is_walkable() {
                continue;
            }
            if (i32::from(next.z) - i32::from(z)).abs() > MAX_STEP_HEIGHT {
                if step_err.is_none() {
                    step_err = Some(SynthError::UnwalkableStep {
                        from_x: x,
                        from_y: y,
                        from_z: z,
                        to_x: nx,
                        to_y: ny,
                        to_z: next.z,
                        reason: "elevation delta exceeds MAX_STEP_HEIGHT",
                    });
                }
                continue;
            }
            visited.insert(nx, ny);
            queue.push_back((nx, ny, next.z));
        }
    }
    (visited, step_err)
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

/// Validates interior line-of-sight inside every anchor space using `los::bresenham_3d`.
fn validate_anchor_los(
    spaces: &BTreeMap<String, SpaceSpec>,
    rects: &[CarvedRect],
) -> Result<(), SynthError> {
    for (name, space) in spaces {
        let (cx, cy) = space_center(space);
        let eye_z = i32::from(space.z) + EYE_HEIGHT;
        let dx = (space.width / 4).min(MAX_LOS_RANGE as u16);
        let dy = (space.height / 4).min(MAX_LOS_RANGE as u16);

        let targets = [
            (cx.saturating_add(dx), cy),
            (cx.saturating_sub(dx), cy),
            (cx, cy.saturating_add(dy)),
            (cx, cy.saturating_sub(dy)),
        ];

        for (tx, ty) in targets {
            if (tx, ty) == (cx, cy) {
                continue;
            }
            let (start, end) = if cy > ty {
                (
                    (i32::from(tx), i32::from(ty), eye_z),
                    (i32::from(cx), i32::from(cy), eye_z),
                )
            } else {
                (
                    (i32::from(cx), i32::from(cy), eye_z),
                    (i32::from(tx), i32::from(ty), eye_z),
                )
            };
            for (px, py, pz) in bresenham_3d(start, end) {
                if (px == i32::from(cx) && py == i32::from(cy))
                    || (px == i32::from(tx) && py == i32::from(ty))
                {
                    continue;
                }
                let blocked = match sample_from_rects(rects, px as u16, py as u16) {
                    None => true,
                    Some(cell) => !cell.kind.is_walkable() || i32::from(cell.z) > pz,
                };
                if blocked {
                    return Err(SynthError::BlockedAnchorSight {
                        space: name.clone(),
                        ax: cx,
                        ay: cy,
                        az: space.z,
                        bx: tx,
                        by: ty,
                        bz: space.z,
                    });
                }
            }
        }
    }
    Ok(())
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
    let mut dropped_extras;
    let (rects, levelled, resolved_openings, narrow_passage_rects, visited) = loop {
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
            narrow_passage_rects,
        } = built;
        let levelled = levelled.map_err(|steep| {
            too_steep_to_join(&steep, &manifest.spaces, &rects, &resolved_openings)
        })?;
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
            let promote_idx = plans.iter().position(|plan| {
                if plan.fallback_state().is_none() {
                    return false;
                }
                let (fx, fy) = space_center(&manifest.spaces[&plan.spec.from]);
                let (tx, ty) = space_center(&manifest.spaces[&plan.spec.to]);
                visited.contains(fx, fy) != visited.contains(tx, ty)
            });
            if let Some(idx) = promote_idx
                && let Some(new_state) = plans[idx].fallback_state()
            {
                plans[idx].state = new_state;
                continue;
            }
            return Err(SynthError::DisconnectedSpace {
                hub: hub_name,
                space: missing,
            });
        }

        break (
            rects,
            levelled,
            resolved_openings,
            narrow_passage_rects,
            visited,
        );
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

    Ok(SynthesizedDungeon {
        manifest_hash,
        cycle_seed,
        derivation_hash,
        render_seed,
        width: floor_w,
        height: floor_h,
        spaces: manifest.spaces.clone(),
        resolved_openings,
        narrow_passage_rects,
        active_portals,
        space_mortality: echo.space_mortality.clone(),
        rects,
        levelled,
        dropped_extras,
    })
}

#[cfg(test)]
#[path = "synth_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "crossing_tests.rs"]
mod crossing_tests;
