//! `data/rafdonia/city.toml`: what each district is for and what it is built of (RFC-0040 §4).

use std::collections::{BTreeMap, BTreeSet};

use std::sync::Arc;

use serde::Deserialize;

use super::art::{ROOFS, RoofSet, WALLS, WallSet};
use super::building::BuildingKind;
use super::canvas::Side;
use super::drawn::{Drawing, Turned};
use crate::error::DataError;
use crate::places::{Body, Places};
use crate::rafdonia::DISTRICT_COUNT;

/// What a block nobody asked anything of becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Program {
    /// Houses side by side round a shared courtyard.
    Terrace,
    /// One great house with wings and a garden of its own.
    Estate,
    /// A public garden.
    Garden,
    /// Stalls in the open.
    Market,
    /// A workshop's or a carter's yard.
    Yard,
    /// Beds of vegetables and fruit trees, fenced.
    Allotment,
    /// Graves.
    Graveyard,
}

/// What a street is paved with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Paving {
    Cobbles,
    Flagstone,
    Dirt,
}

/// How a district is laid out and what it is built of.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Character {
    /// Least and most side of a block, in tiles.
    pub(super) blocks: [i32; 2],
    /// Least and most frontage of a house.
    pub(super) lots: [i32; 2],
    /// Least and most depth of a house.
    pub(super) depths: [i32; 2],
    walls: Vec<String>,
    roofs: Vec<String>,
    /// Houses with an upper storey, per mille.
    pub(super) upper: u64,
    /// Houses with an alley beside them, per mille.
    pub(super) alley: u64,
    /// Houses set back behind a strip of garden, per mille.
    pub(super) setback: u64,
    pub(super) street: Paving,
    /// Weight of each program.
    pub(super) mix: BTreeMap<Program, u64>,
}

impl Character {
    /// The walls it builds with.
    pub(super) fn walls(&self) -> Vec<&'static WallSet> {
        let named = |name: &String| WALLS.iter().find(|set| set.name == name);
        self.walls.iter().filter_map(named).collect()
    }

    /// The roofs it builds with; `None` is a terrace.
    pub(super) fn roofs(&self) -> Vec<Option<&'static RoofSet>> {
        let named = |name: &String| ROOFS.iter().find(|set| set.name == name);
        self.roofs.iter().map(named).collect()
    }
}

/// One of the thirteen.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DistrictSpec {
    pub(super) name: String,
    character: String,
    /// Name of its square.
    pub(super) square: String,
    /// Its public buildings, the most important first.
    pub(super) public: Vec<BuildingKind>,
    /// Its shops, those nearest to the square first.
    pub(super) trades: Vec<BuildingKind>,
}

/// A kind of building.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BuildingSpec {
    /// What one is called when there are more of them than `names`.
    pub(super) title: String,
    /// Frontage and depth of a public building.
    #[serde(default)]
    pub(super) size: Option<[i32; 2]>,
    pub(super) names: Vec<String>,
}

/// A reference from `city.toml` to a building document in `data/places/` (RFC-0067 §3).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawnRef {
    document: String,
    district: u8,
}

/// The whole file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CityManifest {
    pub(super) women: Vec<String>,
    pub(super) men: Vec<String>,
    pub(super) families: Vec<String>,
    /// Homes whose people are at home, per mille.
    pub(super) residents: u64,
    pub(super) districts: Vec<DistrictSpec>,
    characters: BTreeMap<String, Character>,
    buildings: BTreeMap<BuildingKind, BuildingSpec>,
    /// References to buildings drawn in `data/places/`.
    #[serde(default, rename = "drawn")]
    drawn_refs: Vec<DrawnRef>,
    /// The resolved buildings drawn for the city.
    #[serde(skip)]
    drawn: Vec<Drawing>,
    /// Each of them looking to the north, the east, the south and the west.
    #[serde(skip)]
    turned: Vec<[Arc<Turned>; 4]>,
}

/// The city the island is grown with.
pub(in crate::rafdonia) const CITY: &str = include_str!("../../../../../data/rafdonia/city.toml");

impl CityManifest {
    /// The manifest compiled in.
    pub(super) fn embedded() -> Result<Self, DataError> {
        Self::from_toml(CITY)
    }

    /// Parses and checks a manifest.
    ///
    /// # Errors
    /// The TOML does not parse, or it names something it does not define, or a size makes no
    /// sense.
    pub(super) fn from_toml(source: &str) -> Result<Self, DataError> {
        let malformed = |what: String| DataError::Malformed {
            what: format!("city manifest: {what}"),
        };
        let mut manifest: Self =
            toml::from_str(source).map_err(|err| malformed(err.to_string()))?;
        manifest.validate().map_err(malformed)?;
        if !manifest.drawn_refs.is_empty() {
            let places = Places::embedded().map_err(|err| malformed(err.to_string()))?;
            for entry in &manifest.drawn_refs {
                if !(1..=DISTRICT_COUNT).contains(&usize::from(entry.district)) {
                    return Err(malformed(format!(
                        "{}: no district {}",
                        entry.document, entry.district
                    )));
                }
                let Some(place) = places.get(&entry.document) else {
                    return Err(malformed(format!("no place document {}", entry.document)));
                };
                let Body::Building(building) = place.body() else {
                    return Err(malformed(format!("{} is not a building", entry.document)));
                };
                let drawing = Drawing::of(place.name(), building, entry.district);
                let name = &drawing.name;
                let turn = |side| {
                    let read = drawing.turned(side);
                    let read = read.map_err(|why| malformed(format!("{name}, {side:?}: {why}")));
                    read.map(Arc::new)
                };
                // As it was drawn first, so that what is wrong is told of the drawing as it is
                // read.
                turn(Side::South)?;
                let [north, east, south, west] = Side::ALL.map(turn);
                let sides = [north?, east?, south?, west?];
                manifest.drawn.push(drawing);
                manifest.turned.push(sides);
            }
        }
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), String> {
        if self.districts.len() != DISTRICT_COUNT {
            return Err(format!(
                "{} districts, not {DISTRICT_COUNT}",
                self.districts.len()
            ));
        }
        if self.women.is_empty() || self.men.is_empty() || self.families.is_empty() {
            return Err("nobody lives here".to_string());
        }
        for (name, it) in &self.characters {
            let range = |what: &str, [least, most]: [i32; 2], floor: i32| {
                if least < floor || most < least {
                    return Err(format!("{name}: {what} = [{least}, {most}]"));
                }
                Ok(())
            };
            range("blocks", it.blocks, 24)?;
            range("lots", it.lots, 7)?;
            range("depths", it.depths, 7)?;
            if it.blocks[0] < 2 * it.depths[1] {
                return Err(format!("{name}: two rows of houses do not fit in a block"));
            }
            if it.walls.is_empty() || it.walls().len() != it.walls.len() {
                return Err(format!("{name}: unknown walls among {:?}", it.walls));
            }
            let known =
                |roof: &String| roof == "terrace" || ROOFS.iter().any(|set| set.name == roof);
            if it.roofs.is_empty() || !it.roofs.iter().all(known) {
                return Err(format!("{name}: unknown roofs among {:?}", it.roofs));
            }
            if it.mix.values().sum::<u64>() == 0 {
                return Err(format!("{name}: an empty mix"));
            }
        }
        let mut names = BTreeSet::new();
        for district in &self.districts {
            if !names.insert(&district.name) {
                return Err(format!("two districts are called {}", district.name));
            }
            if !self.characters.contains_key(&district.character) {
                return Err(format!(
                    "{}: no character {}",
                    district.name, district.character
                ));
            }
            for &kind in &district.public {
                let spec = self.building(kind);
                let fits = |size: [i32; 2]| size.iter().all(|&side| (9..=30).contains(&side));
                if !spec.is_some_and(|spec| spec.size.is_some_and(fits)) {
                    return Err(format!("{kind:?} is public and has no size from 9 to 30"));
                }
            }
            for &kind in &district.trades {
                if !kind.is_trade() || self.building(kind).is_none() {
                    return Err(format!("{}: {kind:?} is no trade", district.name));
                }
            }
        }
        Ok(())
    }

    /// The buildings drawn for the district `id`, each with how it is inside by the side it looks
    /// to, in the order of [`Side::ALL`].
    pub(super) fn drawn_in(&self, id: u8) -> Vec<(&Drawing, &[Arc<Turned>; 4])> {
        let all = self.drawn.iter().zip(&self.turned);
        all.filter(|(it, _)| it.district == id).collect()
    }

    pub(super) fn building(&self, kind: BuildingKind) -> Option<&BuildingSpec> {
        self.buildings.get(&kind)
    }

    /// The character of a district.
    pub(super) fn character_of(&self, district: &DistrictSpec) -> &Character {
        // `validate` looked every one of them up.
        &self.characters[&district.character]
    }
}
