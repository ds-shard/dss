//! What blueprints share: the leaves of a material profile, and what the client can draw
//! (RFC-0065 §3 and §6). Both are files of `blueprints/`.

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

/// What the client can draw of a building.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    schema_version: u32,
    /// The corners it has a rule for.
    pub junctions: BTreeSet<Junction>,
    /// The number the server sends for each assembly.
    pub assemblies: BTreeMap<String, u16>,
}

impl Projection {
    /// Reads `blueprints/projection.toml`.
    ///
    /// # Errors
    /// It is no manifest of this schema's version, or gives two assemblies one number.
    pub fn parse(text: &str) -> Result<Self, SourceError> {
        let it: Self = read(text)?;
        version(it.schema_version)?;
        let mut taken = BTreeSet::new();
        for (name, number) in &it.assemblies {
            if !taken.insert(number) {
                return fail(format!("assemblies.{name}: {number} is another's number"));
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
