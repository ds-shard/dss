//! Single table of building materials (`data/places/materials.toml`, RFC-0067 §4).
//!
//! Holds wall and roof physics (integrity, flammability, thermal resistance, load-bearing span,
//! sound attenuation in permille) and what gets through doors, windows and stairs, alongside the
//! classic client static art ids for walls, roofs, floors and stairs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Fault, PlaceError, parsed};

/// The material table compiled in.
const MATERIALS_PATH: &str = "data/places/materials.toml";
const MATERIALS_TOML: &str = include_str!("../../../../data/places/materials.toml");

/// Physical properties and client art for a wall material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallMaterial {
    /// Integrity points before a wall tile breaks (matches `breaches.rs`).
    pub max_integrity: u32,
    /// Flammability in permille (`0..=1000`).
    pub flammability: u16,
    /// Thermal resistance in permille (`0..=1000`).
    pub thermal_resistance: u16,
    /// Whether this wall carries weight from storeys or roofs above it.
    pub load_bearing: bool,
    /// Maximum unsupported span in tiles.
    pub max_span: u16,
    /// Sound attenuation through a solid wall in permille (`0..=1000`).
    pub sound_attenuation_permille: u16,
    /// South-edge wall static id.
    pub south: u16,
    /// South-east corner wall static id.
    pub corner: u16,
    /// East-edge wall static id.
    pub east: u16,
    /// Meeting post static id.
    pub post: u16,
    /// South-edge window static id.
    pub window_south: u16,
    /// East-edge window static id.
    pub window_east: u16,
    /// Parapet edge static ids: `[south, corner, east, post]`.
    pub parapet: [u16; 4],
}

/// Physical properties and client art for a roof material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofMaterial {
    /// Flammability in permille (`0..=1000`).
    pub flammability: u16,
    /// Maximum unsupported span in tiles.
    pub max_span: u16,
    /// Slope falling north.
    pub north: u16,
    /// Slope falling east.
    pub east: u16,
    /// Slope falling south.
    pub south: u16,
    /// Slope falling west.
    pub west: u16,
    /// Ridge running north–south.
    pub ridge_ns: u16,
    /// Ridge running east–west.
    pub ridge_ew: u16,
}

/// Floor tile art variants for ground and upper storeys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorArt {
    /// Ground-storey floor static ids.
    pub ground: Vec<u16>,
    /// Upper-storey floor static ids.
    pub upper: Vec<u16>,
}

/// Stair static art ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairArt {
    /// Supporting block under raised steps.
    pub block: u16,
    /// Step ascending north.
    pub north: u16,
    /// Step ascending west.
    pub west: u16,
    /// Step ascending south.
    pub south: u16,
    /// Step ascending east.
    pub east: u16,
}

/// What gets through an opening while it is shut, in permille (`0..=1000`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passage {
    /// Of sight.
    pub sight: u16,
    /// Of sound.
    pub sound: u16,
    /// Of gas and smoke.
    pub gas: u16,
    /// Of heat.
    pub heat: u16,
}

/// What gets through each kind of opening of a building.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Openings {
    /// A door between a room and the outdoors, locked or not.
    pub outer_door: Passage,
    /// A door between two rooms, locked or not.
    pub inner_door: Passage,
    /// A door with something piled against it.
    pub barricade: Passage,
    /// A window with its shutters closed.
    pub window: Passage,
    /// An arch, which has no leaf.
    pub archway: Passage,
    /// The well of a stair, between one storey and the next.
    pub stair: Passage,
}

/// The complete material table parsed from `data/places/materials.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Materials {
    /// Floor art variants.
    pub floors: FloorArt,
    /// Stair art ids.
    pub stairs: StairArt,
    /// Wall materials by name.
    pub walls: BTreeMap<String, WallMaterial>,
    /// Roof materials by name.
    pub roofs: BTreeMap<String, RoofMaterial>,
    /// What gets through the openings.
    pub openings: Openings,
}

impl Materials {
    /// Loads and validates the embedded `data/places/materials.toml`.
    ///
    /// # Errors
    /// Returns [`PlaceError`] if the embedded TOML fails to parse or validate.
    pub fn embedded() -> Result<Self, PlaceError> {
        Self::from_toml(MATERIALS_PATH, MATERIALS_TOML)
    }

    /// Parses and validates a materials table from TOML text.
    ///
    /// # Errors
    /// Returns [`PlaceError`] with file, location and reason on invalid input.
    pub fn from_toml(file: &str, source: &str) -> Result<Self, PlaceError> {
        let table: Self = parsed(source).map_err(|fault| fault.of(file))?;
        table.validate().map_err(|fault| fault.of(file))?;
        Ok(table)
    }

    fn validate(&self) -> Result<(), Fault> {
        if self.walls.is_empty() {
            return Err(Fault::new("walls", "no wall materials defined"));
        }
        if self.roofs.is_empty() {
            return Err(Fault::new("roofs", "no roof materials defined"));
        }
        if self.floors.ground.is_empty() || self.floors.ground.contains(&0) {
            return Err(Fault::new(
                "floors.ground",
                "must be non-empty non-zero ids",
            ));
        }
        if self.floors.upper.is_empty() || self.floors.upper.contains(&0) {
            return Err(Fault::new("floors.upper", "must be non-empty non-zero ids"));
        }
        for (part, id) in [
            ("block", self.stairs.block),
            ("north", self.stairs.north),
            ("west", self.stairs.west),
            ("south", self.stairs.south),
            ("east", self.stairs.east),
        ] {
            if id == 0 {
                return Err(Fault::new(format!("stairs.{part}"), "art id cannot be 0"));
            }
        }
        for (name, passage) in [
            ("outer_door", self.openings.outer_door),
            ("inner_door", self.openings.inner_door),
            ("barricade", self.openings.barricade),
            ("window", self.openings.window),
            ("archway", self.openings.archway),
            ("stair", self.openings.stair),
        ] {
            let Passage {
                sight,
                sound,
                gas,
                heat,
            } = passage;
            if [sight, sound, gas, heat].iter().any(|it| *it > 1_000) {
                return Err(Fault::new(
                    format!("openings.{name}"),
                    "sight, sound, gas and heat must be <= 1000",
                ));
            }
        }
        for (name, wall) in &self.walls {
            let at = || format!("walls.{name}");
            if wall.max_integrity == 0 {
                return Err(Fault::new(at(), "max_integrity must be > 0"));
            }
            if wall.max_span < 1 {
                return Err(Fault::new(at(), "max_span must be >= 1"));
            }
            if wall.flammability > 1_000 {
                return Err(Fault::new(at(), "flammability must be <= 1000"));
            }
            if wall.thermal_resistance > 1_000 {
                return Err(Fault::new(at(), "thermal_resistance must be <= 1000"));
            }
            if wall.sound_attenuation_permille > 1_000 {
                return Err(Fault::new(
                    at(),
                    "sound_attenuation_permille must be <= 1000",
                ));
            }
            let ids = [
                wall.south,
                wall.corner,
                wall.east,
                wall.post,
                wall.window_south,
                wall.window_east,
                wall.parapet[0],
                wall.parapet[1],
                wall.parapet[2],
                wall.parapet[3],
            ];
            if ids.contains(&0) {
                return Err(Fault::new(at(), "art id cannot be 0"));
            }
        }
        for (name, roof) in &self.roofs {
            let at = || format!("roofs.{name}");
            if roof.max_span < 1 {
                return Err(Fault::new(at(), "max_span must be >= 1"));
            }
            if roof.flammability > 1_000 {
                return Err(Fault::new(at(), "flammability must be <= 1000"));
            }
            let ids = [
                roof.north,
                roof.east,
                roof.south,
                roof.west,
                roof.ridge_ns,
                roof.ridge_ew,
            ];
            if ids.contains(&0) {
                return Err(Fault::new(at(), "art id cannot be 0"));
            }
        }
        Ok(())
    }

    /// Looks up a wall material by name.
    #[must_use]
    pub fn wall(&self, name: &str) -> Option<&WallMaterial> {
        self.walls.get(name)
    }

    /// Looks up a roof material by name.
    #[must_use]
    pub fn roof(&self, name: &str) -> Option<&RoofMaterial> {
        self.roofs.get(name)
    }
}
