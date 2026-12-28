//! A blueprint as it is written (RFC-0065 §3): the TOML, read and nothing more. What it means is
//! worked out by [`crate::compile`].

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde::de::IgnoredAny;
use thiserror::Error;
use toml::Spanned;

use crate::building::{Enclosure, PortalKind, PortalState, QUANTUM_MM, TILE_MM};

/// The highest schema version this compiler reads (v1 single-storey, v2 multi-storey + stairs).
pub const SCHEMA_VERSION: u32 = 2;

/// How many cells, and how many portals, a blueprint may have.
const MAX_THINGS: usize = 512;

/// Why a file is no blueprint.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SourceError(pub(crate) String);

/// A blueprint, read.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blueprint {
    pub(crate) meta: Meta,
    #[serde(default)]
    pub(crate) params: BTreeMap<String, Param>,
    #[serde(default)]
    pub(crate) derived: BTreeMap<String, String>,
    pub(crate) assemblies: BTreeMap<String, Assembly>,
    pub(crate) grids: Grids,
    pub(crate) levels: Vec<Level>,
    pub(crate) cells: Vec<CellSource>,
    #[serde(default)]
    pub(crate) portals: Vec<PortalSource>,
    #[serde(default)]
    pub(crate) stairs: Vec<StairSource>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Meta {
    pub(crate) id: String,
    schema_version: u32,
    authoring_quantum_mm: i64,
    tile_mm: i64,
    pub(crate) base_material_profile: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ParamType {
    Int,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Param {
    #[serde(rename = "type")]
    _type: ParamType,
    pub(crate) default: i64,
    pub(crate) min: Option<i64>,
    pub(crate) max: Option<i64>,
    pub(crate) step: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AssemblyKind {
    Wall,
    Roof,
}

/// A number with a decimal point, as it is written: read from the text, since a float is not the
/// number one wrote.
type Decimal = Spanned<IgnoredAny>;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Assembly {
    pub(crate) kind: AssemblyKind,
    pub(crate) thickness_mm: i64,
    pub(crate) max_hp: u32,
    opacity: Decimal,
    pub(crate) sound_attenuation_db: u16,
    thermal_r: Decimal,
    flammability: Decimal,
    #[serde(default)]
    pub(crate) load_bearing: bool,
    pub(crate) max_clear_span_q: Option<i64>,
    #[serde(skip)]
    pub(crate) opacity_permille: u16,
    #[serde(skip)]
    pub(crate) flammability_permille: u16,
    #[serde(skip)]
    pub(crate) thermal_r_milli: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grids {
    pub(crate) x: BTreeMap<String, Quantity>,
    pub(crate) y: BTreeMap<String, Quantity>,
}

/// A whole number, or an expression over the parameters.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum Quantity {
    Number(i64),
    Expr(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Level {
    pub(crate) index: i16,
    pub(crate) floor_z_mm: Quantity,
    pub(crate) clear_height_mm: Quantity,
    pub(crate) slab_thickness_mm: u16,
    pub(crate) default_exterior_wall: Option<String>,
    pub(crate) default_interior_wall: Option<String>,
    pub(crate) default_cover: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CellSource {
    pub(crate) id: String,
    pub(crate) level: i16,
    pub(crate) x: [String; 2],
    pub(crate) y: [String; 2],
    pub(crate) enclosure: Enclosure,
    pub(crate) playable: bool,
    #[serde(default)]
    pub(crate) tags: Vec<String>,
}

/// How a portal is said to stand. A window is as often spoken of by its shutters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StateSource {
    #[serde(alias = "shuttered_open")]
    Open,
    #[serde(alias = "shuttered_closed")]
    Closed,
    Locked,
    Barricaded,
}

impl From<StateSource> for PortalState {
    fn from(state: StateSource) -> Self {
        match state {
            StateSource::Open => Self::Open,
            StateSource::Closed => Self::Closed,
            StateSource::Locked => Self::Locked,
            StateSource::Barricaded => Self::Barricaded,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortalSource {
    pub(crate) id: String,
    pub(crate) kind: PortalKind,
    pub(crate) level: i16,
    pub(crate) between: [String; 2],
    pub(crate) on_axis: String,
    pub(crate) offset_q: Quantity,
    pub(crate) width_q: Quantity,
    pub(crate) sill_mm: Quantity,
    pub(crate) head_mm: Quantity,
    pub(crate) default_state: StateSource,
    /// The leaf; an archway has none.
    pub(crate) material: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StairSource {
    pub(crate) id: String,
    pub(crate) from_cell: String,
    pub(crate) to_cell: String,
    pub(crate) width_q: Quantity,
    #[serde(default)]
    pub(crate) clear_height_mm: Option<Quantity>,
}

impl Blueprint {
    /// Reads a blueprint.
    ///
    /// # Errors
    /// The text is no TOML of this schema and version, or a number of its is out of its bounds.
    pub fn parse(text: &str) -> Result<Self, SourceError> {
        let mut it: Self = read(text)?;
        let Meta {
            id,
            schema_version,
            authoring_quantum_mm,
            tile_mm,
            base_material_profile,
        } = &it.meta;
        if !(1..=SCHEMA_VERSION).contains(schema_version) {
            return fail(format!(
                "schema_version {schema_version}: this compiler reads 1..={SCHEMA_VERSION}"
            ));
        }
        if (*authoring_quantum_mm, *tile_mm) != (QUANTUM_MM, TILE_MM) {
            return fail(format!(
                "a quantum of {authoring_quantum_mm} mm on tiles of {tile_mm} mm: the contract is \
                 {QUANTUM_MM} on {TILE_MM}"
            ));
        }
        for id in [id, base_material_profile] {
            named(id)?;
        }
        if it.levels.is_empty() {
            return fail("a building needs at least one `[[levels]]`");
        }
        if *schema_version < 2 && (it.levels.len() > 1 || !it.stairs.is_empty()) {
            return fail("multiple `[[levels]]` or `[[stairs]]` require `schema_version = 2`");
        }
        let mut level_indices = BTreeSet::new();
        for level in &it.levels {
            if !level_indices.insert(level.index) {
                return fail(format!("there are two storeys with index {}", level.index));
            }
        }
        let cells = it.cells.iter().map(|cell| (&cell.id, cell.level));
        let portals = it.portals.iter().map(|it| (&it.id, it.level));
        for things in [cells.collect::<Vec<_>>(), portals.collect()] {
            if things.len() > MAX_THINGS {
                return fail(format!("{} of a kind: {MAX_THINGS} at most", things.len()));
            }
            let mut taken = BTreeSet::new();
            for (id, level) in things {
                named(id)?;
                if !taken.insert(id) {
                    return fail(format!("there are two `{id}`"));
                }
                if !level_indices.contains(&level) {
                    return fail(format!("`{id}` is on storey {level}, which there is not"));
                }
            }
        }
        if it.stairs.len() > MAX_THINGS {
            return fail(format!("{} stairs: {MAX_THINGS} at most", it.stairs.len()));
        }
        let mut stair_ids = BTreeSet::new();
        for stair in &it.stairs {
            named(&stair.id)?;
            if !stair_ids.insert(&stair.id) {
                return fail(format!("there are two `{}`", stair.id));
            }
            if stair.from_cell == stair.to_cell {
                return fail(format!(
                    "stair `{}` joins `{}` to itself",
                    stair.id, stair.from_cell
                ));
            }
        }
        for (name, assembly) in &mut it.assemblies {
            named(name)?;
            let at = |field: &str| format!("assemblies.{name}.{field}");
            let permille = |value: &Decimal, field: &str| permille(text, value, &at(field));
            assembly.opacity_permille = permille(&assembly.opacity, "opacity")?;
            assembly.flammability_permille = permille(&assembly.flammability, "flammability")?;
            assembly.thermal_r_milli = milli(text, &assembly.thermal_r, &at("thermal_r"))?;
        }
        Ok(it)
    }

    /// Its id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.meta.id
    }

    /// The catalog of leaves its portals choose from.
    #[must_use]
    pub fn material_profile(&self) -> &str {
        &self.meta.base_material_profile
    }
}

/// Reads any of the TOML files of `blueprints/`.
pub(crate) fn read<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, SourceError> {
    toml::from_str(text).map_err(|e| SourceError(e.to_string()))
}

pub(crate) fn fail<T>(why: impl Into<String>) -> Result<T, SourceError> {
    Err(SourceError(why.into()))
}

/// Whether `id` may stand in a path and in a drawing: lower-case letters, digits and `_`.
fn named(id: &str) -> Result<(), SourceError> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if !id.is_empty() && id.len() <= 64 && id.chars().all(plain) && id != "exterior" {
        Ok(())
    } else {
        fail(format!(
            "`{id}` is no id: up to 64 lower-case letters, digits and `_`, and not `exterior`"
        ))
    }
}

/// The decimal written at `value`, in thousandths.
pub(crate) fn milli(
    text: &str,
    value: &Spanned<IgnoredAny>,
    place: &str,
) -> Result<u32, SourceError> {
    let written = text.get(value.span()).unwrap_or_default();
    let (whole, part) = written.split_once('.').unwrap_or((written, "0"));
    let digits = |it: &str| !it.is_empty() && it.bytes().all(|b| b.is_ascii_digit());
    if digits(whole) && whole.len() <= 6 && digits(part) && part.len() <= 3 {
        let number = format!("{whole}{part:0<3}");
        if let Ok(number) = number.parse() {
            return Ok(number);
        }
    }
    fail(format!(
        "{place} = {written}: a number with up to three decimals belongs there"
    ))
}

/// The decimal from 0 to 1 written at `value`, per mille.
pub(crate) fn permille(
    text: &str,
    value: &Spanned<IgnoredAny>,
    place: &str,
) -> Result<u16, SourceError> {
    match u16::try_from(milli(text, value, place)?) {
        Ok(it) if it <= 1_000 => Ok(it),
        _ => fail(format!("{place} lies between 0 and 1")),
    }
}
