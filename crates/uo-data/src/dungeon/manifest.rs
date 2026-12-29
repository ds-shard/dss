//! TOML BIM-lite dungeon manifest schema, strict validation, and canonical deterministic hashing.
//!
//! See RFC-0040 §1. All arithmetic is pure integer math (no floats, no `HashMap`/`HashSet`
//! iteration order, no `DefaultHasher`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uo_types::Point3D;

use crate::dungeon::heights::steps_apart;
use crate::map::LAND_BLOCK_SIDE;
use crate::physics::MAX_STEP_HEIGHT;

/// Maximum legal value for any permille density/ratio/transmission field (`1000` = 100%).
pub const MAX_PERMILLE: u16 = 1000;
/// Maximum legal width for a narrow passage (`NarrowPassage`, RFC-0040/RFC-0041).
pub const MAX_NARROW_WIDTH: u8 = 2;
/// Maximum UO ambient light level (`0` = bright daylight, `30` = pitch dark).
pub const MAX_BASE_LIGHT: u8 = 30;
/// Default space acoustic damping/resonance ratio (`500` = 50%).
pub const DEFAULT_ACOUSTICS_PERMILLE: u16 = 500;
/// Default opening sound transmission ratio (`500` = 50%).
pub const DEFAULT_SOUND_TRANSMISSION_PERMILLE: u16 = 500;

/// Canonical hash schema version tag for domain separation.
const HASH_SCHEMA_VERSION: u32 = 1;
/// FNV-1a 64-bit offset basis.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const fn default_acoustics_permille() -> u16 {
    DEFAULT_ACOUSTICS_PERMILLE
}

const fn default_sound_transmission_permille() -> u16 {
    DEFAULT_SOUND_TRANSMISSION_PERMILLE
}

/// Regeneration strategy for a dungeon floor (RFC-0040 §3, RFC-0067 §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResetMode {
    /// Floors 1–4: corridors, openings, and portal slots re-roll each cycle around fixed spaces.
    CyclicRegeneration,
    /// Rafdonia and floors 5+: fixed base terrain with continuous ecological regeneration.
    ContinuousOrganic,
    /// Fixed floor built once and never regenerated automatically (RFC-0067).
    Persistent,
    /// Ephemeral instanced dungeon spawned on demand and discarded when done (RFC-0067).
    Instanced,
}

impl ResetMode {
    const fn tag(self) -> u8 {
        match self {
            Self::CyclicRegeneration => 0,
            Self::ContinuousOrganic => 1,
            Self::Persistent => 2,
            Self::Instanced => 3,
        }
    }
}

/// Possible runtime state of a switchable opening (RFC-0040 §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelState {
    /// Passable opening.
    Open,
    /// Blocked by rubble; may be cleared with tools/chemistry.
    Collapsed,
    /// Blocked or hazed by miasma; may be countered with chemistry/alchemy.
    FloodedMiasma,
}

impl TunnelState {
    pub(crate) const fn tag(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Collapsed => 1,
            Self::FloodedMiasma => 2,
        }
    }
}

/// Semantic kind of an opening linking two spaces in the BIM-lite floor graph.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    /// Carved tunnel or corridor passage.
    #[default]
    Tunnel,
    /// Framed doorway between spaces.
    Door,
    /// Iron or stone grate (may pass sound/sight while blocking bodies).
    Grate,
    /// Structural wall segment that can be breached via tools/chemistry.
    BreakableWall,
    /// Magical or dimensional portal opening.
    Portal,
}

impl OpeningKind {
    const fn tag(self) -> u8 {
        match self {
            Self::Tunnel => 0,
            Self::Door => 1,
            Self::Grate => 2,
            Self::BreakableWall => 3,
            Self::Portal => 4,
        }
    }
}

/// A fixed BIM-lite space (anchor room) preserved across procedural regeneration cycles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceSpec {
    /// North-west corner X coordinate (tiles).
    pub x: u16,
    /// North-west corner Y coordinate (tiles).
    pub y: u16,
    /// Floor elevation in UO Z units (`-128..=127`).
    pub z: i8,
    /// Space width in tiles (must be non-zero).
    pub width: u16,
    /// Space height in tiles (must be non-zero).
    pub height: u16,
    /// Optional hand-authored stamp identifier.
    #[serde(default)]
    pub stamp: Option<String>,
    /// Ambient UO light level (`0..=30`, default `0`).
    #[serde(default)]
    pub base_light: u8,
    /// Acoustic damping/resonance factor in permille (`0..=1000`, default `500`).
    #[serde(default = "default_acoustics_permille")]
    pub acoustics_permille: u16,
    /// Baseline miasma concentration (default `0`).
    #[serde(default)]
    pub base_miasma: u16,
    /// Optional semantic ownership tag mapped to an `OwnedBy` collective in `uo-ecsr`.
    #[serde(default)]
    pub owner_tag: Option<String>,
}

/// A declared semantic opening linking two distinct spaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningSpec {
    /// Unique identifier for this opening within the floor.
    pub id: String,
    /// Space key at the first endpoint.
    pub from: String,
    /// Space key at the second endpoint (must differ from `from`).
    pub to: String,
    /// Semantic kind of opening (default `tunnel`).
    #[serde(default)]
    pub kind: OpeningKind,
    /// Material name (e.g. `"stone"`, `"wood"`, `"iron"`; must not be empty).
    pub material: String,
    /// Clear opening width in tiles (must be `>= 1`; `<= 2` marks a `NarrowPassage`).
    pub width: u8,
    /// Sound transmission factor in permille (`0..=1000`, default `500`).
    #[serde(default = "default_sound_transmission_permille")]
    pub sound_transmission_permille: u16,
    /// Pool of states sampled during cycle generation (duplicates weight selection).
    pub state_pool: Vec<TunnelState>,
}

impl OpeningSpec {
    /// Returns `true` when this opening qualifies as a `NarrowPassage` (`width <= 2`),
    /// which restricts bodies with `BodyScale > 135%` (RFC-0041).
    ///
    /// Validated manifests guarantee `width >= 1`.
    #[must_use]
    pub const fn is_narrow_passage(&self) -> bool {
        self.width <= MAX_NARROW_WIDTH
    }
}

/// Candidate coordinates for portal placement inside a declared space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalSlot {
    /// Space key that owns this portal slot.
    pub zone: String,
    /// Candidate `[x, y, z]` coordinates in TOML array form.
    pub candidates: Vec<[i32; 3]>,
}

impl PortalSlot {
    /// Converts candidates to [`Point3D`] if every coordinate fits within UO bounds.
    #[must_use]
    pub fn candidate_points(&self) -> Option<Vec<Point3D>> {
        let mut points = Vec::with_capacity(self.candidates.len());
        for &[x, y, z] in &self.candidates {
            let x = u16::try_from(x).ok()?;
            let y = u16::try_from(y).ok()?;
            let z = i8::try_from(z).ok()?;
            points.push(Point3D::new(x, y, z));
        }
        Some(points)
    }
}

/// Corridor synthesis parameters using integer permille ratios (`0..=1000`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorridorGrammar {
    /// Branching ("anthill") density in permille (`0..=1000`).
    pub branching_density_permille: u16,
    /// Minimum standard corridor width in tiles (must be `>= 1` and `<= max_width`).
    pub min_width: u8,
    /// Maximum standard corridor width in tiles.
    pub max_width: u8,
    /// Width in tiles of narrow passages (`1..=2`, RFC-0041 `NarrowPassage`).
    pub narrow_width: u8,
    /// Ratio of corridors generated as narrow passages, in permille (`0..=1000`).
    pub narrow_passage_ratio_permille: u16,
    /// Number of extra cycles/shortcuts connecting corridors.
    pub shortcut_count: u16,
    /// Trap placement density in permille (`0..=1000`).
    pub trap_density_permille: u16,
}

/// Declarative TOML BIM-lite manifest for a dungeon floor (RFC-0040 §1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DungeonManifest {
    /// Stable floor identifier (e.g. `"crystal_cavern"`).
    pub floor_id: String,
    /// Floor regeneration mode.
    pub reset_mode: ResetMode,
    /// Floor `[width, height]` in tiles; both must be non-zero multiples of 8.
    pub dimensions: [u16; 2],
    /// Fixed semantic spaces keyed by unique room name.
    pub spaces: BTreeMap<String, SpaceSpec>,
    /// Semantic openings linking distinct spaces.
    #[serde(default)]
    pub openings: Vec<OpeningSpec>,
    /// Portal candidate slots grouped by space key.
    #[serde(default)]
    pub portal_slots: Vec<PortalSlot>,
    /// Corridor generation grammar parameters.
    pub corridors: CorridorGrammar,
}

/// Error returned when parsing or validating a [`DungeonManifest`].
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ManifestError {
    /// TOML syntax or schema deserialization failure.
    #[error("failed to parse dungeon manifest TOML: {0}")]
    Parse(#[from] toml::de::Error),
    /// `floor_id` is empty or whitespace-only.
    #[error("floor_id must not be empty")]
    EmptyFloorId,
    /// `dimensions` contains zero or a value not divisible by 8.
    #[error("dimensions {width}x{height} must be non-zero multiples of 8")]
    InvalidDimensions {
        /// Declared width.
        width: u16,
        /// Declared height.
        height: u16,
    },
    /// `spaces` map is empty.
    #[error("manifest must declare at least one space")]
    NoSpaces,
    /// A space key is empty or whitespace-only.
    #[error("space key must not be empty")]
    EmptySpaceName,
    /// A space has zero width or height.
    #[error("space `{name}` has zero dimension ({width}x{height})")]
    EmptySpaceBounds {
        /// Space key.
        name: String,
        /// Declared width.
        width: u16,
        /// Declared height.
        height: u16,
    },
    /// A space extends outside floor `dimensions`.
    #[error(
        "space `{name}` at ({x}, {y}) size {width}x{height} exceeds floor bounds {floor_w}x{floor_h}"
    )]
    SpaceOutOfBounds {
        /// Space key.
        name: String,
        /// Space X.
        x: u16,
        /// Space Y.
        y: u16,
        /// Space width.
        width: u16,
        /// Space height.
        height: u16,
        /// Floor width.
        floor_w: u16,
        /// Floor height.
        floor_h: u16,
    },
    /// A space specifies an empty `stamp` string.
    #[error("space `{name}` stamp must not be empty when specified")]
    EmptySpaceStamp {
        /// Space key.
        name: String,
    },
    /// A space specifies a `base_light` outside `0..=30`.
    #[error("space `{name}` base_light={value} exceeds {MAX_BASE_LIGHT}")]
    InvalidBaseLight {
        /// Space key.
        name: String,
        /// Declared light level.
        value: u8,
    },
    /// A space specifies an empty `owner_tag` string.
    #[error("space `{name}` owner_tag must not be empty when specified")]
    EmptyOwnerTag {
        /// Space key.
        name: String,
    },
    /// An opening ID is empty or whitespace-only.
    #[error("opening id must not be empty")]
    EmptyOpeningId,
    /// Two openings share the same ID.
    #[error("duplicate opening id `{id}`")]
    DuplicateOpeningId {
        /// Conflicting opening ID.
        id: String,
    },
    /// An opening connects a space to itself.
    #[error("opening `{id}` cannot connect space `{space}` to itself")]
    SelfLoopOpening {
        /// Opening ID.
        id: String,
        /// Repeated space key.
        space: String,
    },
    /// An opening specifies an empty or whitespace-only `material`.
    #[error("opening `{id}` material must not be empty")]
    EmptyOpeningMaterial {
        /// Opening ID.
        id: String,
    },
    /// An opening has zero width.
    #[error("opening `{id}` width must be at least 1")]
    ZeroOpeningWidth {
        /// Opening ID.
        id: String,
    },
    /// An opening has an empty `state_pool`.
    #[error("opening `{id}` state_pool must not be empty")]
    EmptyOpeningStatePool {
        /// Opening ID.
        id: String,
    },
    /// An opening endpoint references an unknown space key.
    #[error("opening `{id}` references unknown {endpoint} space `{space}`")]
    UnknownOpeningSpace {
        /// Opening ID.
        id: String,
        /// `"from"` or `"to"`.
        endpoint: &'static str,
        /// Missing space key.
        space: String,
    },
    /// An opening joins two spaces too near each other for the height between them. Bends often
    /// make a tunnel longer than this counts on, but no seed is sure to draw them.
    #[error(
        "opening `{id}` joins space `{from}` (z={from_z}) to `{to}` (z={to_z}), {steps} steps apart, \
         but a step climbs at most {MAX_STEP_HEIGHT}"
    )]
    OpeningTooSteep {
        /// Opening ID.
        id: String,
        /// Space key at the first endpoint.
        from: String,
        /// Its floor height.
        from_z: i8,
        /// Space key at the second endpoint.
        to: String,
        /// Its floor height.
        to_z: i8,
        /// Steps between their nearest tiles.
        steps: u32,
    },
    /// Two spaces touch or overlap, and where they do the floor drops more than a step.
    #[error(
        "spaces `{a}` (z={a_z}) and `{b}` (z={b_z}) touch, but a step climbs at most \
         {MAX_STEP_HEIGHT}"
    )]
    SpacesTooSteep {
        /// The first space key, in sorted order.
        a: String,
        /// Its floor height.
        a_z: i8,
        /// The other space key.
        b: String,
        /// Its floor height.
        b_z: i8,
    },
    /// A portal slot references an unknown space zone.
    #[error("portal slot references unknown zone `{zone}`")]
    UnknownPortalZone {
        /// Missing zone key.
        zone: String,
    },
    /// A portal slot has no candidate coordinates.
    #[error("portal slot for zone `{zone}` must list at least one candidate coordinate")]
    EmptyPortalCandidates {
        /// Zone key.
        zone: String,
    },
    /// A portal candidate coordinate lies outside floor X/Y bounds or `i8` Z range.
    #[error(
        "portal slot candidate ({x}, {y}, {z}) in zone `{zone}` is out of bounds for {floor_w}x{floor_h} (z in -128..=127)"
    )]
    PortalCandidateOutOfBounds {
        /// Zone key.
        zone: String,
        /// Candidate X.
        x: i32,
        /// Candidate Y.
        y: i32,
        /// Candidate Z.
        z: i32,
        /// Floor width.
        floor_w: u16,
        /// Floor height.
        floor_h: u16,
    },
    /// Corridor width constraints are violated.
    #[error(
        "invalid corridor width range: min_width={min_width}, max_width={max_width} (need 1 <= min_width <= max_width)"
    )]
    InvalidCorridorWidth {
        /// Declared minimum width.
        min_width: u8,
        /// Declared maximum width.
        max_width: u8,
    },
    /// Narrow corridor width is outside `1..=2`.
    #[error("invalid narrow_width={narrow_width} (must be in 1..={MAX_NARROW_WIDTH})")]
    InvalidNarrowWidth {
        /// Declared narrow width.
        narrow_width: u8,
    },
    /// A permille field exceeds `1000`.
    #[error("field `{field}` value {value} exceeds {MAX_PERMILLE} permille")]
    InvalidPermille {
        /// Field name.
        field: &'static str,
        /// Declared value.
        value: u16,
    },
}

impl DungeonManifest {
    /// Parses a TOML string into a [`DungeonManifest`] and validates all invariants.
    ///
    /// # Errors
    /// Returns [`ManifestError`] on TOML syntax/schema mismatch or any validation failure.
    pub fn from_toml(input: &str) -> Result<Self, ManifestError> {
        let manifest: Self = toml::from_str(input)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validates all structural, spatial, reference, semantic, and grammar invariants.
    ///
    /// # Errors
    /// Returns [`ManifestError`] describing the first violated invariant.
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.floor_id.trim().is_empty() {
            return Err(ManifestError::EmptyFloorId);
        }

        let [floor_w, floor_h] = self.dimensions;
        let block = LAND_BLOCK_SIDE as u16;
        if floor_w == 0 || floor_h == 0 || floor_w % block != 0 || floor_h % block != 0 {
            return Err(ManifestError::InvalidDimensions {
                width: floor_w,
                height: floor_h,
            });
        }

        if self.spaces.is_empty() {
            return Err(ManifestError::NoSpaces);
        }

        for (name, space) in &self.spaces {
            if name.trim().is_empty() {
                return Err(ManifestError::EmptySpaceName);
            }
            if space.width == 0 || space.height == 0 {
                return Err(ManifestError::EmptySpaceBounds {
                    name: name.clone(),
                    width: space.width,
                    height: space.height,
                });
            }
            let max_x = u32::from(space.x) + u32::from(space.width);
            let max_y = u32::from(space.y) + u32::from(space.height);
            if max_x > u32::from(floor_w) || max_y > u32::from(floor_h) {
                return Err(ManifestError::SpaceOutOfBounds {
                    name: name.clone(),
                    x: space.x,
                    y: space.y,
                    width: space.width,
                    height: space.height,
                    floor_w,
                    floor_h,
                });
            }
            if let Some(stamp) = &space.stamp
                && stamp.trim().is_empty()
            {
                return Err(ManifestError::EmptySpaceStamp { name: name.clone() });
            }
            if space.base_light > MAX_BASE_LIGHT {
                return Err(ManifestError::InvalidBaseLight {
                    name: name.clone(),
                    value: space.base_light,
                });
            }
            if space.acoustics_permille > MAX_PERMILLE {
                return Err(ManifestError::InvalidPermille {
                    field: "acoustics_permille",
                    value: space.acoustics_permille,
                });
            }
            if let Some(owner_tag) = &space.owner_tag
                && owner_tag.trim().is_empty()
            {
                return Err(ManifestError::EmptyOwnerTag { name: name.clone() });
            }
        }

        let mut seen_opening_ids = BTreeSet::new();
        for opening in &self.openings {
            if opening.id.trim().is_empty() {
                return Err(ManifestError::EmptyOpeningId);
            }
            if !seen_opening_ids.insert(opening.id.as_str()) {
                return Err(ManifestError::DuplicateOpeningId {
                    id: opening.id.clone(),
                });
            }
            if !self.spaces.contains_key(&opening.from) {
                return Err(ManifestError::UnknownOpeningSpace {
                    id: opening.id.clone(),
                    endpoint: "from",
                    space: opening.from.clone(),
                });
            }
            if !self.spaces.contains_key(&opening.to) {
                return Err(ManifestError::UnknownOpeningSpace {
                    id: opening.id.clone(),
                    endpoint: "to",
                    space: opening.to.clone(),
                });
            }
            if opening.from == opening.to {
                return Err(ManifestError::SelfLoopOpening {
                    id: opening.id.clone(),
                    space: opening.from.clone(),
                });
            }
            if opening.material.trim().is_empty() {
                return Err(ManifestError::EmptyOpeningMaterial {
                    id: opening.id.clone(),
                });
            }
            if opening.width == 0 {
                return Err(ManifestError::ZeroOpeningWidth {
                    id: opening.id.clone(),
                });
            }
            if opening.sound_transmission_permille > MAX_PERMILLE {
                return Err(ManifestError::InvalidPermille {
                    field: "sound_transmission_permille",
                    value: opening.sound_transmission_permille,
                });
            }
            if opening.state_pool.is_empty() {
                return Err(ManifestError::EmptyOpeningStatePool {
                    id: opening.id.clone(),
                });
            }
            let (from, to) = (&self.spaces[&opening.from], &self.spaces[&opening.to]);
            let steps = steps_apart(from, to);
            if i64::from(from.z.abs_diff(to.z)) > i64::from(steps) * i64::from(MAX_STEP_HEIGHT) {
                return Err(ManifestError::OpeningTooSteep {
                    id: opening.id.clone(),
                    from: opening.from.clone(),
                    from_z: from.z,
                    to: opening.to.clone(),
                    to_z: to.z,
                    steps,
                });
            }
        }

        // Rooms are built where the manifest puts them and are never levelled, so a cliff
        // between two of them is there under every seed.
        for (i, (a, first)) in self.spaces.iter().enumerate() {
            for (b, second) in self.spaces.iter().skip(i + 1) {
                if steps_apart(first, second) == 1
                    && i32::from(first.z.abs_diff(second.z)) > MAX_STEP_HEIGHT
                {
                    return Err(ManifestError::SpacesTooSteep {
                        a: a.clone(),
                        a_z: first.z,
                        b: b.clone(),
                        b_z: second.z,
                    });
                }
            }
        }

        let fw_i32 = i32::from(floor_w);
        let fh_i32 = i32::from(floor_h);
        for slot in &self.portal_slots {
            if !self.spaces.contains_key(&slot.zone) {
                return Err(ManifestError::UnknownPortalZone {
                    zone: slot.zone.clone(),
                });
            }
            if slot.candidates.is_empty() {
                return Err(ManifestError::EmptyPortalCandidates {
                    zone: slot.zone.clone(),
                });
            }
            for &[x, y, z] in &slot.candidates {
                if x < 0 || x >= fw_i32 || y < 0 || y >= fh_i32 || i8::try_from(z).is_err() {
                    return Err(ManifestError::PortalCandidateOutOfBounds {
                        zone: slot.zone.clone(),
                        x,
                        y,
                        z,
                        floor_w,
                        floor_h,
                    });
                }
            }
        }

        let c = &self.corridors;
        if c.min_width == 0 || c.min_width > c.max_width {
            return Err(ManifestError::InvalidCorridorWidth {
                min_width: c.min_width,
                max_width: c.max_width,
            });
        }
        if c.narrow_width == 0 || c.narrow_width > MAX_NARROW_WIDTH {
            return Err(ManifestError::InvalidNarrowWidth {
                narrow_width: c.narrow_width,
            });
        }
        for (field, value) in [
            ("branching_density_permille", c.branching_density_permille),
            (
                "narrow_passage_ratio_permille",
                c.narrow_passage_ratio_permille,
            ),
            ("trap_density_permille", c.trap_density_permille),
        ] {
            if value > MAX_PERMILLE {
                return Err(ManifestError::InvalidPermille { field, value });
            }
        }

        Ok(())
    }

    /// Computes a canonical, serialization-order-independent 64-bit FNV-1a hash of this manifest.
    ///
    /// Identical logical manifests produce the same hash regardless of TOML key ordering, opening
    /// declaration order, `state_pool` element order, portal slot order, or candidate coordinate
    /// order. Uses pure integer hashing with length-prefixed framing (no `DefaultHasher`).
    #[must_use]
    pub fn manifest_hash(&self) -> u64 {
        let mut h = Fnv1a64::new();
        h.write_u32(HASH_SCHEMA_VERSION);
        h.write_str(&self.floor_id);
        h.write_u8(self.reset_mode.tag());
        h.write_u16(self.dimensions[0]);
        h.write_u16(self.dimensions[1]);

        // Spaces are stored in a BTreeMap, so iteration is already canonically sorted by name.
        h.write_u64(self.spaces.len() as u64);
        for (name, space) in &self.spaces {
            h.write_str(name);
            h.write_u16(space.x);
            h.write_u16(space.y);
            h.write_u8(space.z as u8);
            h.write_u16(space.width);
            h.write_u16(space.height);
            h.write_opt_str(space.stamp.as_deref());
            h.write_u8(space.base_light);
            h.write_u16(space.acoustics_permille);
            h.write_u16(space.base_miasma);
            h.write_opt_str(space.owner_tag.as_deref());
        }

        // Canonicalize openings by sorting by full tuple and sorting each state_pool.
        // Duplicates inside state_pool are preserved after sorting because they may carry weight.
        let mut openings: Vec<(&OpeningSpec, Vec<TunnelState>)> = self
            .openings
            .iter()
            .map(|o| {
                let mut pool = o.state_pool.clone();
                pool.sort_unstable();
                (o, pool)
            })
            .collect();
        openings.sort_unstable_by(|(a, ap), (b, bp)| {
            (
                a.id.as_str(),
                a.from.as_str(),
                a.to.as_str(),
                a.kind,
                a.material.as_str(),
                a.width,
                a.sound_transmission_permille,
                ap.as_slice(),
            )
                .cmp(&(
                    b.id.as_str(),
                    b.from.as_str(),
                    b.to.as_str(),
                    b.kind,
                    b.material.as_str(),
                    b.width,
                    b.sound_transmission_permille,
                    bp.as_slice(),
                ))
        });
        h.write_u64(openings.len() as u64);
        for (opening, pool) in openings {
            h.write_str(&opening.id);
            h.write_str(&opening.from);
            h.write_str(&opening.to);
            h.write_u8(opening.kind.tag());
            h.write_str(&opening.material);
            h.write_u8(opening.width);
            h.write_u16(opening.sound_transmission_permille);
            h.write_u64(pool.len() as u64);
            for state in pool {
                h.write_u8(state.tag());
            }
        }

        // Canonicalize portal slots by sorting candidates within each slot, then sorting slots
        // by (zone, sorted_candidates).
        let mut slots: Vec<(&str, Vec<[i32; 3]>)> = self
            .portal_slots
            .iter()
            .map(|s| {
                let mut coords = s.candidates.clone();
                coords.sort_unstable();
                (s.zone.as_str(), coords)
            })
            .collect();
        slots.sort_unstable_by(|(az, ac), (bz, bc)| (az, ac.as_slice()).cmp(&(bz, bc.as_slice())));
        h.write_u64(slots.len() as u64);
        for (zone, coords) in slots {
            h.write_str(zone);
            h.write_u64(coords.len() as u64);
            for [x, y, z] in coords {
                h.write_i32(x);
                h.write_i32(y);
                h.write_i32(z);
            }
        }

        let c = &self.corridors;
        h.write_u16(c.branching_density_permille);
        h.write_u8(c.min_width);
        h.write_u8(c.max_width);
        h.write_u8(c.narrow_width);
        h.write_u16(c.narrow_passage_ratio_permille);
        h.write_u16(c.shortcut_count);
        h.write_u16(c.trap_density_permille);

        h.finish()
    }
}

/// Pure integer 64-bit FNV-1a hasher with little-endian fixed-width framing.
pub(crate) struct Fnv1a64(u64);

impl Fnv1a64 {
    pub(crate) const fn new() -> Self {
        Self(FNV_OFFSET_BASIS)
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(FNV_PRIME);
        }
    }

    pub(crate) fn write_u8(&mut self, value: u8) {
        self.write_bytes(&[value]);
    }

    pub(crate) fn write_u16(&mut self, value: u16) {
        self.write_bytes(&value.to_le_bytes());
    }

    pub(crate) fn write_u32(&mut self, value: u32) {
        self.write_bytes(&value.to_le_bytes());
    }

    pub(crate) fn write_i32(&mut self, value: i32) {
        self.write_bytes(&value.to_le_bytes());
    }

    pub(crate) fn write_u64(&mut self, value: u64) {
        self.write_bytes(&value.to_le_bytes());
    }

    pub(crate) fn write_str(&mut self, value: &str) {
        self.write_u64(value.len() as u64);
        self.write_bytes(value.as_bytes());
    }

    pub(crate) fn write_opt_str(&mut self, value: Option<&str>) {
        match value {
            None => self.write_u8(0),
            Some(s) => {
                self.write_u8(1);
                self.write_str(s);
            }
        }
    }

    pub(crate) const fn finish(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRYSTAL_CAVERN_TOML: &str = r#"
floor_id = "crystal_cavern"
reset_mode = "cyclic_regeneration"
dimensions = [512, 512]

[spaces.monument_hall]
x = 224
y = 224
z = 0
width = 64
height = 64
stamp = "monument_v1"
base_light = 6
acoustics_permille = 800
base_miasma = 10
owner_tag = "crown_wardens"

[spaces.east_bladewolves]
x = 304
y = 176
z = 0
width = 64
height = 80
base_light = 18

[spaces.west_gnomes]
x = 64
y = 200
z = -5
width = 64
height = 64
acoustics_permille = 300
base_miasma = 40

[spaces.south_ghouls]
x = 224
y = 352
z = 0
width = 64
height = 64

[spaces.north_goblins]
x = 224
y = 64
z = 2
width = 64
height = 64

[[openings]]
id = "west_shortcut"
from = "monument_hall"
to = "west_gnomes"
kind = "breakable_wall"
material = "stone"
width = 2
sound_transmission_permille = 250
state_pool = ["open", "collapsed", "flooded_miasma"]

[[openings]]
id = "east_run"
from = "monument_hall"
to = "east_bladewolves"
kind = "grate"
material = "iron"
width = 4
sound_transmission_permille = 900
state_pool = ["open", "collapsed"]

[[portal_slots]]
zone = "east_bladewolves"
candidates = [[312, 180, 0], [340, 215, 0], [295, 240, 0]]

[[portal_slots]]
zone = "west_gnomes"
candidates = [[80, 216, -5], [96, 232, -5]]

[corridors]
branching_density_permille = 450
min_width = 3
max_width = 5
narrow_width = 2
narrow_passage_ratio_permille = 200
shortcut_count = 3
trap_density_permille = 150
"#;

    const CRYSTAL_CAVERN_REORDERED_TOML: &str = r#"
dimensions = [512, 512]
reset_mode = "cyclic_regeneration"
floor_id = "crystal_cavern"

[corridors]
trap_density_permille = 150
shortcut_count = 3
narrow_passage_ratio_permille = 200
narrow_width = 2
max_width = 5
min_width = 3
branching_density_permille = 450

[[portal_slots]]
candidates = [[96, 232, -5], [80, 216, -5]]
zone = "west_gnomes"

[[portal_slots]]
zone = "east_bladewolves"
candidates = [[295, 240, 0], [312, 180, 0], [340, 215, 0]]

[[openings]]
state_pool = ["collapsed", "open"]
sound_transmission_permille = 900
width = 4
material = "iron"
kind = "grate"
to = "east_bladewolves"
from = "monument_hall"
id = "east_run"

[[openings]]
id = "west_shortcut"
from = "monument_hall"
to = "west_gnomes"
kind = "breakable_wall"
material = "stone"
width = 2
sound_transmission_permille = 250
state_pool = ["flooded_miasma", "open", "collapsed"]

[spaces.north_goblins]
height = 64
width = 64
z = 2
y = 64
x = 224

[spaces.south_ghouls]
x = 224
y = 352
z = 0
width = 64
height = 64

[spaces.west_gnomes]
base_miasma = 40
acoustics_permille = 300
width = 64
height = 64
z = -5
y = 200
x = 64

[spaces.east_bladewolves]
base_light = 18
height = 80
width = 64
z = 0
y = 176
x = 304

[spaces.monument_hall]
owner_tag = "crown_wardens"
base_miasma = 10
acoustics_permille = 800
base_light = 6
stamp = "monument_v1"
height = 64
width = 64
z = 0
y = 224
x = 224
"#;

    fn parse(input: &str) -> Result<DungeonManifest, ManifestError> {
        DungeonManifest::from_toml(input)
    }

    fn base_manifest() -> Result<DungeonManifest, ManifestError> {
        parse(CRYSTAL_CAVERN_TOML)
    }

    #[test]
    fn parses_crystal_cavern_manifest() -> Result<(), ManifestError> {
        let m = base_manifest()?;
        assert_eq!(m.floor_id, "crystal_cavern");
        assert_eq!(m.reset_mode, ResetMode::CyclicRegeneration);
        assert_eq!(m.dimensions, [512, 512]);
        assert_eq!(m.spaces.len(), 5);

        let hall = m.spaces.get("monument_hall");
        assert!(hall.is_some());
        if let Some(hall) = hall {
            assert_eq!(hall.stamp.as_deref(), Some("monument_v1"));
            assert_eq!(hall.base_light, 6);
            assert_eq!(hall.acoustics_permille, 800);
            assert_eq!(hall.base_miasma, 10);
            assert_eq!(hall.owner_tag.as_deref(), Some("crown_wardens"));
        }

        // Defaults apply cleanly when omitted.
        if let Some(ghouls) = m.spaces.get("south_ghouls") {
            assert_eq!(ghouls.base_light, 0);
            assert_eq!(ghouls.acoustics_permille, DEFAULT_ACOUSTICS_PERMILLE);
            assert_eq!(ghouls.base_miasma, 0);
            assert_eq!(ghouls.owner_tag, None);
        }

        assert_eq!(m.openings.len(), 2);
        assert_eq!(m.openings[0].kind, OpeningKind::BreakableWall);
        assert_eq!(m.openings[0].material, "stone");
        assert!(m.openings[0].is_narrow_passage());
        assert_eq!(m.openings[1].kind, OpeningKind::Grate);
        assert!(!m.openings[1].is_narrow_passage());

        assert_eq!(m.portal_slots.len(), 2);
        assert_eq!(
            m.portal_slots[0].candidate_points(),
            Some(vec![
                Point3D::new(312, 180, 0),
                Point3D::new(340, 215, 0),
                Point3D::new(295, 240, 0),
            ])
        );
        assert_eq!(m.corridors.min_width, 3);
        assert_eq!(m.corridors.max_width, 5);
        assert_eq!(m.corridors.narrow_width, 2);
        Ok(())
    }

    #[test]
    fn parses_minimal_manifest_with_defaults() -> Result<(), ManifestError> {
        let minimal = r#"
floor_id = "rafdonia_wild"
reset_mode = "continuous_organic"
dimensions = [64, 64]

[spaces.spawn]
x = 8
y = 8
z = 0
width = 16
height = 16

[spaces.gate]
x = 32
y = 8
z = 0
width = 16
height = 16

[[openings]]
id = "gate_door"
from = "spawn"
to = "gate"
material = "wood"
width = 1
state_pool = ["open"]

[corridors]
branching_density_permille = 0
min_width = 3
max_width = 3
narrow_width = 1
narrow_passage_ratio_permille = 0
shortcut_count = 0
trap_density_permille = 0
"#;
        let m = parse(minimal)?;
        assert_eq!(m.reset_mode, ResetMode::ContinuousOrganic);
        assert!(m.portal_slots.is_empty());
        assert_eq!(m.openings[0].kind, OpeningKind::Tunnel);
        assert_eq!(
            m.openings[0].sound_transmission_permille,
            DEFAULT_SOUND_TRANSMISSION_PERMILLE
        );
        assert!(m.openings[0].is_narrow_passage());
        assert_eq!(m.corridors.narrow_width, 1);
        Ok(())
    }

    #[test]
    fn is_narrow_passage_boundary_values() -> Result<(), ManifestError> {
        let mut m = base_manifest()?;
        for (width, expected) in [(1, true), (2, true), (3, false), (5, false)] {
            m.openings[0].width = width;
            assert_eq!(m.openings[0].is_narrow_passage(), expected);
        }
        Ok(())
    }

    #[test]
    fn canonical_hash_is_independent_of_serialization_order() -> Result<(), ManifestError> {
        let a = parse(CRYSTAL_CAVERN_TOML)?;
        let b = parse(CRYSTAL_CAVERN_REORDERED_TOML)?;
        assert_eq!(a.manifest_hash(), b.manifest_hash());
        Ok(())
    }

    #[test]
    fn canonical_hash_changes_when_any_field_changes() -> Result<(), ManifestError> {
        let base = base_manifest()?;
        let base_hash = base.manifest_hash();

        let mut mod_id = base.clone();
        mod_id.floor_id = "crystal_cavern_2".into();
        assert_ne!(base_hash, mod_id.manifest_hash());

        let mut mod_mode = base.clone();
        mod_mode.reset_mode = ResetMode::ContinuousOrganic;
        assert_ne!(base_hash, mod_mode.manifest_hash());

        let mut mod_dims = base.clone();
        mod_dims.dimensions = [520, 512];
        assert_ne!(base_hash, mod_dims.manifest_hash());

        let mut mod_space = base.clone();
        if let Some(room) = mod_space.spaces.get_mut("monument_hall") {
            room.z = 1;
        }
        assert_ne!(base_hash, mod_space.manifest_hash());

        let mut mod_stamp = base.clone();
        if let Some(room) = mod_stamp.spaces.get_mut("monument_hall") {
            room.stamp = None;
        }
        assert_ne!(base_hash, mod_stamp.manifest_hash());

        let mut mod_light = base.clone();
        if let Some(room) = mod_light.spaces.get_mut("monument_hall") {
            room.base_light = 7;
        }
        assert_ne!(base_hash, mod_light.manifest_hash());

        let mut mod_acoustics = base.clone();
        if let Some(room) = mod_acoustics.spaces.get_mut("monument_hall") {
            room.acoustics_permille = 801;
        }
        assert_ne!(base_hash, mod_acoustics.manifest_hash());

        let mut mod_miasma = base.clone();
        if let Some(room) = mod_miasma.spaces.get_mut("monument_hall") {
            room.base_miasma = 11;
        }
        assert_ne!(base_hash, mod_miasma.manifest_hash());

        let mut mod_owner = base.clone();
        if let Some(room) = mod_owner.spaces.get_mut("monument_hall") {
            room.owner_tag = Some("guild".into());
        }
        assert_ne!(base_hash, mod_owner.manifest_hash());

        let mut mod_kind = base.clone();
        mod_kind.openings[0].kind = OpeningKind::Door;
        assert_ne!(base_hash, mod_kind.manifest_hash());

        let mut mod_material = base.clone();
        mod_material.openings[0].material = "wood".into();
        assert_ne!(base_hash, mod_material.manifest_hash());

        let mut mod_width = base.clone();
        mod_width.openings[0].width = 3;
        assert_ne!(base_hash, mod_width.manifest_hash());

        let mut mod_sound = base.clone();
        mod_sound.openings[0].sound_transmission_permille = 251;
        assert_ne!(base_hash, mod_sound.manifest_hash());

        let mut mod_pool = base.clone();
        mod_pool.openings[0].state_pool.push(TunnelState::Open);
        assert_ne!(base_hash, mod_pool.manifest_hash());

        let mut mod_portal = base.clone();
        mod_portal.portal_slots[0].candidates[0] = [313, 180, 0];
        assert_ne!(base_hash, mod_portal.manifest_hash());

        let mut mod_corridor = base.clone();
        mod_corridor.corridors.trap_density_permille = 151;
        assert_ne!(base_hash, mod_corridor.manifest_hash());

        let mut mod_shortcut = base;
        mod_shortcut.corridors.shortcut_count = 4;
        assert_ne!(base_hash, mod_shortcut.manifest_hash());

        Ok(())
    }

    #[test]
    fn canonical_hash_is_prefix_free_for_strings() -> Result<(), ManifestError> {
        let mut a = base_manifest()?;
        a.spaces.clear();
        a.openings.clear();
        a.portal_slots.clear();
        a.spaces.insert(
            "ab".into(),
            SpaceSpec {
                x: 0,
                y: 0,
                z: 0,
                width: 8,
                height: 8,
                stamp: Some("c".into()),
                base_light: 0,
                acoustics_permille: 500,
                base_miasma: 0,
                owner_tag: None,
            },
        );

        let mut b = a.clone();
        b.spaces.clear();
        b.spaces.insert(
            "a".into(),
            SpaceSpec {
                x: 0,
                y: 0,
                z: 0,
                width: 8,
                height: 8,
                stamp: Some("bc".into()),
                base_light: 0,
                acoustics_permille: 500,
                base_miasma: 0,
                owner_tag: None,
            },
        );

        assert_ne!(a.manifest_hash(), b.manifest_hash());
        Ok(())
    }

    #[test]
    fn rejects_empty_floor_id() -> Result<(), ManifestError> {
        let mut m = base_manifest()?;
        m.floor_id = "   ".into();
        assert!(matches!(m.validate(), Err(ManifestError::EmptyFloorId)));
        Ok(())
    }

    #[test]
    fn rejects_invalid_dimensions() -> Result<(), ManifestError> {
        for dims in [[0, 64], [64, 0], [510, 512], [512, 513]] {
            let mut m = base_manifest()?;
            m.dimensions = dims;
            assert!(matches!(
                m.validate(),
                Err(ManifestError::InvalidDimensions { .. })
            ));
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_spaces() -> Result<(), ManifestError> {
        let mut m = base_manifest()?;
        m.spaces.clear();
        assert!(matches!(m.validate(), Err(ManifestError::NoSpaces)));

        let mut m = base_manifest()?;
        m.spaces.insert(
            "".into(),
            SpaceSpec {
                x: 0,
                y: 0,
                z: 0,
                width: 8,
                height: 8,
                stamp: None,
                base_light: 0,
                acoustics_permille: 500,
                base_miasma: 0,
                owner_tag: None,
            },
        );
        assert!(matches!(m.validate(), Err(ManifestError::EmptySpaceName)));

        let mut m = base_manifest()?;
        if let Some(s) = m.spaces.get_mut("monument_hall") {
            s.width = 0;
        }
        assert!(matches!(
            m.validate(),
            Err(ManifestError::EmptySpaceBounds { .. })
        ));

        let mut m = base_manifest()?;
        if let Some(s) = m.spaces.get_mut("monument_hall") {
            s.x = 500;
            s.width = 16;
        }
        assert!(matches!(
            m.validate(),
            Err(ManifestError::SpaceOutOfBounds { .. })
        ));

        let mut m = base_manifest()?;
        if let Some(s) = m.spaces.get_mut("monument_hall") {
            s.y = u16::MAX;
            s.height = 8;
        }
        assert!(matches!(
            m.validate(),
            Err(ManifestError::SpaceOutOfBounds { .. })
        ));

        let mut m = base_manifest()?;
        if let Some(s) = m.spaces.get_mut("monument_hall") {
            s.stamp = Some("  ".into());
        }
        assert!(matches!(
            m.validate(),
            Err(ManifestError::EmptySpaceStamp { .. })
        ));

        let mut m = base_manifest()?;
        if let Some(s) = m.spaces.get_mut("monument_hall") {
            s.base_light = 31;
        }
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidBaseLight { .. })
        ));

        let mut m = base_manifest()?;
        if let Some(s) = m.spaces.get_mut("monument_hall") {
            s.acoustics_permille = 1001;
        }
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidPermille {
                field: "acoustics_permille",
                ..
            })
        ));

        let mut m = base_manifest()?;
        if let Some(s) = m.spaces.get_mut("monument_hall") {
            s.owner_tag = Some("".into());
        }
        assert!(matches!(
            m.validate(),
            Err(ManifestError::EmptyOwnerTag { .. })
        ));

        Ok(())
    }

    #[test]
    fn rejects_invalid_openings() -> Result<(), ManifestError> {
        let mut m = base_manifest()?;
        m.openings[0].id = " ".into();
        assert!(matches!(m.validate(), Err(ManifestError::EmptyOpeningId)));

        let mut m = base_manifest()?;
        m.openings[1].id = m.openings[0].id.clone();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::DuplicateOpeningId { .. })
        ));

        let mut m = base_manifest()?;
        m.openings[0].from = "missing_room".into();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::UnknownOpeningSpace {
                endpoint: "from",
                ..
            })
        ));

        let mut m = base_manifest()?;
        m.openings[0].to = "missing_room".into();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::UnknownOpeningSpace { endpoint: "to", .. })
        ));

        let mut m = base_manifest()?;
        m.openings[0].to = m.openings[0].from.clone();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::SelfLoopOpening { .. })
        ));

        let mut m = base_manifest()?;
        m.openings[0].material = "  ".into();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::EmptyOpeningMaterial { .. })
        ));

        let mut m = base_manifest()?;
        m.openings[0].width = 0;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::ZeroOpeningWidth { .. })
        ));

        let mut m = base_manifest()?;
        m.openings[0].sound_transmission_permille = 1001;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidPermille {
                field: "sound_transmission_permille",
                ..
            })
        ));

        let mut m = base_manifest()?;
        m.openings[0].state_pool.clear();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::EmptyOpeningStatePool { .. })
        ));

        Ok(())
    }

    #[test]
    fn rejects_invalid_portal_slots() -> Result<(), ManifestError> {
        let mut m = base_manifest()?;
        m.portal_slots[0].zone = "nowhere".into();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::UnknownPortalZone { .. })
        ));

        let mut m = base_manifest()?;
        m.portal_slots[0].candidates.clear();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::EmptyPortalCandidates { .. })
        ));

        for bad in [
            [-1, 10, 0],
            [512, 10, 0],
            [10, -1, 0],
            [10, 512, 0],
            [10, 10, 128],
            [10, 10, -129],
        ] {
            let mut m = base_manifest()?;
            m.portal_slots[0].candidates = vec![bad];
            assert!(
                matches!(
                    m.validate(),
                    Err(ManifestError::PortalCandidateOutOfBounds { .. })
                ),
                "expected rejection for candidate {bad:?}"
            );
        }

        // Exact edges: (0, 0, -128) and (511, 511, 127) must be accepted.
        let mut m = base_manifest()?;
        m.portal_slots[0].candidates = vec![[0, 0, -128], [511, 511, 127]];
        assert!(m.validate().is_ok());

        Ok(())
    }

    #[test]
    fn rejects_invalid_corridor_grammar() -> Result<(), ManifestError> {
        let mut m = base_manifest()?;
        m.corridors.min_width = 0;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidCorridorWidth { .. })
        ));

        let mut m = base_manifest()?;
        m.corridors.min_width = 6;
        m.corridors.max_width = 5;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidCorridorWidth { .. })
        ));

        for nw in [0, 3, 255] {
            let mut m = base_manifest()?;
            m.corridors.narrow_width = nw;
            assert!(matches!(
                m.validate(),
                Err(ManifestError::InvalidNarrowWidth { .. })
            ));
        }

        let mut m = base_manifest()?;
        m.corridors.branching_density_permille = 1001;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidPermille {
                field: "branching_density_permille",
                ..
            })
        ));

        let mut m = base_manifest()?;
        m.corridors.narrow_passage_ratio_permille = 1001;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidPermille {
                field: "narrow_passage_ratio_permille",
                ..
            })
        ));

        let mut m = base_manifest()?;
        m.corridors.trap_density_permille = 1001;
        assert!(matches!(
            m.validate(),
            Err(ManifestError::InvalidPermille {
                field: "trap_density_permille",
                ..
            })
        ));

        Ok(())
    }

    #[test]
    fn rejects_unknown_toml_fields_and_invalid_enum_variants() {
        let unknown_field = format!("{CRYSTAL_CAVERN_TOML}\nunknown_extra = 42\n");
        assert!(matches!(
            parse(&unknown_field),
            Err(ManifestError::Parse(_))
        ));

        let bad_mode = CRYSTAL_CAVERN_TOML.replace("cyclic_regeneration", "random_soup");
        assert!(matches!(parse(&bad_mode), Err(ManifestError::Parse(_))));

        let bad_kind = CRYSTAL_CAVERN_TOML.replace("breakable_wall", "drawbridge");
        assert!(matches!(parse(&bad_kind), Err(ManifestError::Parse(_))));

        let bad_state = CRYSTAL_CAVERN_TOML.replace("flooded_miasma", "lava_pit");
        assert!(matches!(parse(&bad_state), Err(ManifestError::Parse(_))));
    }
}
