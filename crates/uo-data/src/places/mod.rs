//! One language for buildings, dungeon floors and landscape, and the one reader of it (RFC-0067).
//!
//! A place is a TOML document in `data/places/` that says in `[document]` which of the three it
//! is. [`Place::read`] refuses the whole of it, with the file, the place in it and the reason,
//! when a word, a name, a measure or a way to get somewhere is wrong; [`Places::read`] also looks
//! at what documents say of each other. Nothing is built here: the generators take what is read.
//!
//! No game reads these documents yet. Until the cycle of RFC-0067 §10 that moves each file over,
//! the generators read the older one, and a test holds the two to the same place.

mod building;
mod drainage;
mod floor;
mod landscape;
mod materials;
mod meaning;
mod project;
mod spans;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use self::building::{Building, Storey};
pub use self::drainage::{D8_OFFSETS, DrainageGrid, HydrologyKind};
pub use self::floor::{Floor, FloorPlan};
pub use self::landscape::{
    Band, Feature, Fill, Front, GroundKind, Hill, Landscape, Point, Region, Shape, Site, Stand,
    WaterKind, WayKind,
};
pub use self::materials::{
    FloorArt, Materials, Openings, Passage, RoofMaterial, StairArt, WallMaterial,
};
pub use self::project::{
    DoorSide, ProjectedBuilding, ProjectedDoor, ProjectedRoom, ProjectedStair, ProjectedStatic,
    ProjectedWall, WallOpeningKind,
};
pub use self::spans::{ColumnSpans, SpanGrid, VerticalSpan};

/// The format of the documents this reader knows.
const FORMAT: u32 = 1;

/// The documents compiled in, each with its path in the repository.
const DOCUMENTS: [(&str, &str); 11] = [
    (
        "data/places/aurora_house.toml",
        include_str!("../../../../data/places/aurora_house.toml"),
    ),
    (
        "data/places/bloody_citadel.toml",
        include_str!("../../../../data/places/bloody_citadel.toml"),
    ),
    (
        "data/places/rafdonia_island.toml",
        include_str!("../../../../data/places/rafdonia_island.toml"),
    ),
    (
        "data/places/stone_cottage.toml",
        include_str!("../../../../data/places/stone_cottage.toml"),
    ),
    (
        "data/places/blacksmith.toml",
        include_str!("../../../../data/places/blacksmith.toml"),
    ),
    (
        "data/places/inn_tavern.toml",
        include_str!("../../../../data/places/inn_tavern.toml"),
    ),
    (
        "data/places/temple.toml",
        include_str!("../../../../data/places/temple.toml"),
    ),
    (
        "data/places/watchtower_gatehouse.toml",
        include_str!("../../../../data/places/watchtower_gatehouse.toml"),
    ),
    (
        "data/places/crystal_cavern.toml",
        include_str!("../../../../data/places/crystal_cavern.toml"),
    ),
    (
        "data/places/open_lands.toml",
        include_str!("../../../../data/places/open_lands.toml"),
    ),
    (
        "data/places/rafdonia_city.toml",
        include_str!("../../../../data/places/rafdonia_city.toml"),
    ),
];

/// Why a document is refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{file}: {at}: {why}")]
pub struct PlaceError {
    /// The document.
    pub file: String,
    /// Where in it.
    pub at: String,
    /// What is wrong there.
    pub why: String,
}

/// What is wrong and where, before the reader says in which file.
#[derive(Debug)]
struct Fault {
    at: String,
    why: String,
}

impl Fault {
    fn new(at: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            why: why.into(),
        }
    }

    fn of(self, file: &str) -> PlaceError {
        PlaceError {
            file: file.to_string(),
            at: self.at,
            why: self.why,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Building,
    Floor,
    Landscape,
}

/// `[document]`, how every one of them opens.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    format: u32,
    kind: Kind,
    id: String,
    name: String,
}

/// A document of which only the opening is read.
#[derive(Debug, Deserialize)]
struct Opening {
    document: Head,
}

/// What a document describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// A building.
    Building(Building),
    /// A floor of a dungeon.
    Floor(Floor),
    /// Land: hills, waters, ways and what stands there.
    Landscape(Landscape),
}

/// A document, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    id: String,
    name: String,
    body: Body,
    meaning: u64,
}

fn parsed<T: DeserializeOwned>(source: &str) -> Result<T, Fault> {
    toml::from_str(source).map_err(|err| {
        let start = err.span().map_or(0, |span| span.start);
        let line = source.bytes().take(start).filter(|&it| it == b'\n').count() + 1;
        Fault::new(format!("line {line}"), err.message())
    })
}

/// Checks that no two of `names` are the same.
fn all_different<'a>(what: &str, names: impl IntoIterator<Item = &'a str>) -> Result<(), Fault> {
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if name.trim().is_empty() {
            return Err(Fault::new(what, "one of them has an empty name"));
        }
        if !seen.insert(name) {
            return Err(Fault::new(what, format!("two are called `{name}`")));
        }
    }
    Ok(())
}

impl Place {
    /// Reads the document `source`; `file` is only what an error calls it.
    ///
    /// # Errors
    /// It does not parse, or something in it makes no sense.
    pub fn read(file: &str, source: &str) -> Result<Self, PlaceError> {
        Self::of(source).map_err(|fault| fault.of(file))
    }

    fn of(source: &str) -> Result<Self, Fault> {
        let Opening { document: head } = parsed(source)?;
        if head.format != FORMAT {
            let why = format!("format {}, and this reader knows {FORMAT}", head.format);
            return Err(Fault::new("document", why));
        }
        let plain = |it: u8| it.is_ascii_lowercase() || it.is_ascii_digit() || it == b'_';
        if head.id.is_empty() || !head.id.bytes().all(plain) {
            let why = format!("`{}` is no id: small letters, digits and `_`", head.id);
            return Err(Fault::new("document", why));
        }
        if head.name.trim().is_empty() {
            return Err(Fault::new("document", "it has no name"));
        }
        let (body, meaning) = match head.kind {
            Kind::Building => {
                let file: building::File = parsed(source)?;
                let meaning = meaning::hash(&file)?;
                (Body::Building(file.checked()?), meaning)
            }
            Kind::Floor => {
                let file: floor::File = parsed(source)?;
                let meaning = meaning::hash(&file)?;
                (Body::Floor(file.checked()?), meaning)
            }
            Kind::Landscape => {
                let file: landscape::File = parsed(source)?;
                let meaning = meaning::hash(&file)?;
                (Body::Landscape(file.checked()?), meaning)
            }
        };
        Ok(Self {
            id: head.id,
            name: head.name,
            body,
            meaning,
        })
    }

    /// What other documents call it.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// What people call it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What it describes.
    #[must_use]
    pub const fn body(&self) -> &Body {
        &self.body
    }

    /// A hash of what the document says (RFC-0067 §8): no comment, indentation or order of what
    /// has no order changes it, nor does writing out a measure it already had.
    #[must_use]
    pub const fn meaning(&self) -> u64 {
        self.meaning
    }
}

/// Documents that may speak of each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    by_id: BTreeMap<String, Place>,
}

impl Places {
    /// The documents compiled in.
    ///
    /// # Errors
    /// One of them makes no sense.
    pub fn embedded() -> Result<Self, PlaceError> {
        Self::read(&DOCUMENTS)
    }

    /// Raw TOML source of the embedded document with `id`, if compiled in.
    #[must_use]
    pub fn raw_source(id: &str) -> Option<&'static str> {
        let suffix = format!("/{id}.toml");
        DOCUMENTS
            .iter()
            .find(|(path, _)| path.ends_with(&suffix))
            .map(|(_, src)| *src)
    }

    /// Reads documents, each a file and its text.
    ///
    /// # Errors
    /// One of them makes no sense, two have one id, or a landscape puts up a building that is not
    /// among them or that does not fit there.
    pub fn read(documents: &[(&str, &str)]) -> Result<Self, PlaceError> {
        let mut by_id = BTreeMap::new();
        for &(file, source) in documents {
            let place = Place::read(file, source)?;
            if by_id.contains_key(&place.id) {
                let why = format!("another document is `{}` already", place.id);
                return Err(Fault::new("document", why).of(file));
            }
            by_id.insert(place.id.clone(), (file, place));
        }
        for (file, place) in by_id.values() {
            if let Body::Landscape(land) = &place.body {
                let building = |id: &str| match by_id.get(id).map(|(_, it)| &it.body) {
                    Some(Body::Building(it)) => Some(it),
                    _ => None,
                };
                land.fits(building).map_err(|fault| fault.of(file))?;
            }
        }
        let by_id = by_id.into_iter().map(|(id, (_, place))| (id, place));
        Ok(Self {
            by_id: by_id.collect(),
        })
    }

    /// The document `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Place> {
        self.by_id.get(id)
    }

    /// Every document, by its id.
    pub fn iter(&self) -> impl Iterator<Item = &Place> {
        self.by_id.values()
    }
}
