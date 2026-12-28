//! What blueprints share: the leaves of a material profile, what the client can draw and the
//! static art of each material (RFC-0065 §3 and §6, cycle 16). All are files of `blueprints/`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde::de::IgnoredAny;
use toml::Spanned;

use crate::building::Transmission;
use crate::source::{SCHEMA_VERSION, SourceError, fail, milli, permille, read};

/// The factor of a sound's reach left past `db` decibels, per mille: `1000 * 10^(-db / 20)`,
/// rounded. A table, so that no machine's logarithm has a say.
const SOUND_PERMILLE: [u16; 61] = [
    1000, 891, 794, 708, 631, 562, 501, 447, 398, 355, 316, 282, 251, 224, 200, 178, 158, 141, 126,
    112, 100, 89, 79, 71, 63, 56, 50, 45, 40, 35, 32, 28, 25, 22, 20, 18, 16, 14, 13, 11, 10, 9, 8,
    7, 6, 6, 5, 4, 4, 4, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1,
];

/// What is left of a sound past `db` decibels, per mille; nothing past 60.
#[must_use]
pub fn sound_permille(db: u16) -> u16 {
    SOUND_PERMILLE.get(usize::from(db)).copied().unwrap_or(0)
}

/// What is left of the heat past a thermal resistance, per mille: all where there is none, half
/// at `R = 1`.
pub(crate) fn heat_permille(r_milli: u32) -> u16 {
    u16::try_from(1_000_000 / (1_000 + u64::from(r_milli))).unwrap_or(1_000)
}

/// The leaves a blueprint of a `base_material_profile` may hang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Its id.
    pub id: String,
    /// What each leaf lets through while shut.
    pub leaves: BTreeMap<String, Transmission>,
}

impl Profile {
    /// Reads a file of `blueprints/profiles/`.
    ///
    /// # Errors
    /// It is no profile of this schema's version, or a number of its is out of its bounds.
    pub fn parse(text: &str) -> Result<Self, SourceError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct File {
            schema_version: u32,
            id: String,
            leaves: BTreeMap<String, Leaf>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Leaf {
            opacity: Spanned<IgnoredAny>,
            sound_attenuation_db: u16,
            thermal_r: Spanned<IgnoredAny>,
            gas_leak: Spanned<IgnoredAny>,
        }
        let file: File = read(text)?;
        version(file.schema_version)?;
        let mut leaves = BTreeMap::new();
        for (name, leaf) in file.leaves {
            let at = |field: &str| format!("leaves.{name}.{field}");
            let through = Transmission {
                sight: 1_000 - permille(text, &leaf.opacity, &at("opacity"))?,
                sound: sound_permille(leaf.sound_attenuation_db),
                gas: permille(text, &leaf.gas_leak, &at("gas_leak"))?,
                heat: heat_permille(milli(text, &leaf.thermal_r, &at("thermal_r"))?),
            };
            leaves.insert(name, through);
        }
        Ok(Self {
            id: file.id,
            leaves,
        })
    }
}

/// How walls may meet, named by the shape of the corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub enum Junction {
    /// A wall that ends by itself.
    End,
    /// Two, straight on.
    I,
    /// Two, at a corner.
    L,
    /// Three.
    T,
    /// Four.
    X,
}

/// The static art of a wall assembly: one classic-client piece per orientation, as the city
/// paints its own walls (RFC-0040 §4, RFC-0065 §5, cycle 16).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallArt {
    /// The piece lying on the south edge of its tile.
    pub south: u16,
    /// The piece meeting another wall at the south-east corner.
    pub corner: u16,
    /// The piece lying on the east edge of its tile.
    pub east: u16,
    /// The post where walls meet at a corner.
    pub post: u16,
    /// The window piece on the south edge.
    pub window_south: u16,
    /// The window piece on the east edge.
    pub window_east: u16,
}

/// The static art of a roof assembly: the four slopes and the two ridges.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofArt {
    /// The slope whose low side lies north.
    pub north: u16,
    /// The slope whose low side lies east.
    pub east: u16,
    /// The slope whose low side lies south.
    pub south: u16,
    /// The slope whose low side lies west.
    pub west: u16,
    /// The ridge of a roof that falls east and west.
    pub ridge_ns: u16,
    /// The ridge of a roof that falls north and south.
    pub ridge_ew: u16,
}

/// What static pieces an assembly draws on the map.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaterialArt {
    /// A wall assembly.
    Wall {
        /// The south edge.
        south: u16,
        /// The corner.
        corner: u16,
        /// The east edge.
        east: u16,
        /// The post.
        post: u16,
        /// The south window.
        window_south: u16,
        /// The east window.
        window_east: u16,
    },
    /// A roof assembly.
    Roof {
        /// The north slope.
        north: u16,
        /// The east slope.
        east: u16,
        /// The south slope.
        south: u16,
        /// The west slope.
        west: u16,
        /// The north-south ridge.
        ridge_ns: u16,
        /// The east-west ridge.
        ridge_ew: u16,
    },
}

impl MaterialArt {
    /// Its wall art, if it is a wall.
    #[must_use]
    pub fn wall(&self) -> Option<WallArt> {
        match self {
            Self::Wall {
                south,
                corner,
                east,
                post,
                window_south,
                window_east,
            } => Some(WallArt {
                south: *south,
                corner: *corner,
                east: *east,
                post: *post,
                window_south: *window_south,
                window_east: *window_east,
            }),
            Self::Roof { .. } => None,
        }
    }

    /// Its roof art, if it is a roof.
    #[must_use]
    pub fn roof(&self) -> Option<RoofArt> {
        match self {
            Self::Roof {
                north,
                east,
                south,
                west,
                ridge_ns,
                ridge_ew,
            } => Some(RoofArt {
                north: *north,
                east: *east,
                south: *south,
                west: *west,
                ridge_ns: *ridge_ns,
                ridge_ew: *ridge_ew,
            }),
            Self::Wall { .. } => None,
        }
    }
}

/// The floor art of a material profile: variants for the ground and for storeys above.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorArt {
    /// Ground-floor variants.
    pub ground: Vec<u16>,
    /// Upper-storey variants.
    pub upper: Vec<u16>,
}

/// The static art of stairs: the blocks under a step, and one step for each direction it climbs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairArt {
    /// The block under a step.
    pub block: u16,
    /// The step climbing north.
    pub north: u16,
    /// The step climbing west.
    pub west: u16,
    /// The step climbing south.
    pub south: u16,
    /// The step climbing east.
    pub east: u16,
}

/// What the client can draw of a building.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    schema_version: u32,
    /// The corners it has a rule for.
    pub junctions: BTreeSet<Junction>,
    /// The number the server sends for each assembly.
    pub assemblies: BTreeMap<String, u16>,
    /// The static art of each assembly, by its name.
    pub materials: BTreeMap<String, MaterialArt>,
    /// Floor art by material profile id.
    pub floors: BTreeMap<String, FloorArt>,
    /// Stair art; required only when a blueprint has stairs.
    pub stairs: Option<StairArt>,
}

impl Projection {
    /// Reads `blueprints/projection.toml`.
    ///
    /// # Errors
    /// It is no manifest of this schema's version, gives two assemblies one number, leaves an
    /// assembly without static art, or has a floor or stair list that is empty.
    pub fn parse(text: &str) -> Result<Self, SourceError> {
        let it: Self = read(text)?;
        version(it.schema_version)?;
        let mut taken = BTreeSet::new();
        for (name, number) in &it.assemblies {
            if !taken.insert(number) {
                return fail(format!("assemblies.{name}: {number} is another's number"));
            }
            if !it.materials.contains_key(name) {
                return fail(format!("materials.{name}: the assembly has no static art"));
            }
        }
        for name in it.materials.keys() {
            if !it.assemblies.contains_key(name) {
                return fail(format!("materials.{name}: there is no such assembly"));
            }
        }
        for (profile, art) in &it.floors {
            if art.ground.is_empty() || art.upper.is_empty() {
                return fail(format!(
                    "floors.{profile}: both ground and upper need at least one tile"
                ));
            }
        }
        Ok(it)
    }
}

fn version(found: u32) -> Result<(), SourceError> {
    if (1..=SCHEMA_VERSION).contains(&found) {
        Ok(())
    } else {
        fail(format!(
            "schema_version {found}: this compiler reads 1..={SCHEMA_VERSION}"
        ))
    }
}
