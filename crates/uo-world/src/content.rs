//! Validated world content carried as a value instead of read from globals (RFC-0055 step 1).
//!
//! `Content` holds the Labyrinth catalog (`data/labyrinth/floors_1_2.toml`), the plans of its
//! floors (`data/places/`, `plans.rs`), its metals (`data/labyrinth/metals.toml`, `metals.rs`), the
//! plaza (`data/rafdonia/plaza.toml`, `plaza_file.rs`), the recipes of the crafts
//! (`data/recipes.toml`, `recipes.rs`), the two-layer skills catalog (`data/skills.toml`) and the
//! pre-packed wire chunks for `0xBF 0x4E57` (`skills_ext`).
//! Rules read it from [`crate::ShardConfig`] or [`crate::command::CommandRules`]; only
//! [`ShardConfig::default`] and standalone test/reference helpers call [`Content::default_embedded`].

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use uo_data::places::Places;

use crate::catalog::{self, Catalog};
use crate::creatures::CreatureSpawn;
use crate::floor1;
use crate::metals::{self, Metals};
use crate::plans::{self, Plans};
use crate::plaza_file::{self, Plaza};
use crate::recipes::{self, Recipes};
use crate::skills_catalog::{self, EMBEDDED_SKILLS_TOML, SkillCatalog};
use crate::skills_ext::{CachedWireCatalog, build_wire_catalog};

/// The files compiled into `uo-world`, each by its path under `data/`. The place documents are
/// compiled into `uo-data` ([`Places::raw_source`]).
const EMBEDDED: [(&str, &str); 5] = [
    (catalog::FILE, catalog::SOURCE),
    (metals::FILE, metals::SOURCE),
    (plaza_file::FILE, plaza_file::SOURCE),
    (recipes::FILE, recipes::SOURCE),
    (skills_catalog::FILE, EMBEDDED_SKILLS_TOML),
];

/// The text of the embedded file at `path` under `data/`.
pub(crate) fn embedded_source(path: &str) -> Option<&'static str> {
    let ours = EMBEDDED.iter().find(|(file, _)| *file == path);
    ours.map(|&(_, text)| text).or_else(|| {
        let id = plans::id_at(path)?;
        Places::raw_source(id)
    })
}

/// Validated content value carried through shard state and command execution.
#[derive(Debug)]
pub struct Content {
    /// The text of every file this was read from, by its path under `data/`.
    files: BTreeMap<String, String>,
    pub(crate) catalog: Catalog,
    /// The rules of whatever an echo raises, wherever on the first floor, for their loot.
    pub(crate) echo_rules: Vec<CreatureSpawn>,
    pub(crate) metals: Metals,
    pub(crate) plans: Plans,
    pub(crate) plaza: Plaza,
    pub(crate) recipes: Recipes,
    /// Two-layer skills catalog (`data/skills.toml`).
    pub skills: SkillCatalog,
    pub(crate) skills_wire: CachedWireCatalog,
}

impl Content {
    /// Reads and checks a [`Content`]. `source` gives the text of each of its files by the file's
    /// path under `data/` (`"skills.toml"`).
    ///
    /// # Errors
    /// Returns a human-readable error if a file is missing, if a TOML fails to parse/validate or
    /// if the wire skill catalog cannot be chunked. One in the Labyrinth's catalog or its
    /// metals, in a floor's plan, in the plaza or in the recipes names the file and the entry in it.
    pub fn from_sources<'a>(source: impl Fn(&str) -> Option<&'a str>) -> Result<Self, String> {
        let files = RefCell::new(BTreeMap::new());
        let text = |path: &str| {
            let text = source(path).ok_or_else(|| format!("data/{path}: missing"))?;
            files.borrow_mut().insert(path.to_owned(), text.to_owned());
            Ok::<_, String>(text)
        };
        let skills = SkillCatalog::parse_toml(text(skills_catalog::FILE)?);
        let skills = skills.map_err(|err| err.to_string())?;
        let in_catalog = |err| format!("data/{}: {err}", catalog::FILE);
        let labyrinth = catalog::read(text(catalog::FILE)?).map_err(in_catalog)?;
        let plans = Plans::read(text, &labyrinth.ways().map_err(in_catalog)?)?;
        let metals = metals::parse(text(metals::FILE)?)
            .map_err(|err| format!("data/{}: {err}", metals::FILE))?;
        let in_recipes = |err| format!("data/{}: {err}", recipes::FILE);
        let recipes = recipes::parse(text(recipes::FILE)?, &skills).map_err(in_recipes)?;
        let catalog =
            catalog::parse(labyrinth, &skills, &plans, &recipes, &metals).map_err(in_catalog)?;
        recipes.check(&catalog, &metals).map_err(in_recipes)?;
        let echo_rules = floor1::echo_rules(&catalog, &plans.cavern);
        let plaza = plaza_file::parse(
            text(plaza_file::FILE)?,
            &skills,
            &catalog,
            &recipes,
            &metals,
        )
        .map_err(|err| format!("data/{}: {err}", plaza_file::FILE))?;
        let skills_wire = build_wire_catalog(&skills)?;
        Ok(Self {
            files: files.into_inner(),
            catalog,
            echo_rules,
            metals,
            plans,
            plaza,
            recipes,
            skills,
            skills_wire,
        })
    }

    /// The text of the file at `path` under `data/`, if this was read from it.
    pub(crate) fn text(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    /// This content with the texts of `files`, by path under `data/`, in place of its own.
    ///
    /// # Errors
    /// As [`Self::from_sources`]: the files do not go together.
    pub(crate) fn with(&self, files: &BTreeMap<String, String>) -> Result<Self, String> {
        Self::from_sources(|path| files.get(path).map(String::as_str).or(self.text(path)))
    }

    /// Parses and validates the embedded world content compiled into `uo-world`.
    ///
    /// # Errors
    /// Returns an error if the embedded TOML files fail validation.
    pub fn embedded() -> Result<Self, String> {
        Self::from_sources(embedded_source)
    }

    /// The embedded content with `text` for the file at `path` under `data/`, or without the file.
    ///
    /// # Errors
    /// As [`Self::from_sources`], and if the embedded content has no such file.
    #[cfg(test)]
    pub(crate) fn embedded_but(path: &str, text: Option<&str>) -> Result<Self, String> {
        embedded_source(path).ok_or_else(|| format!("no file {path:?} to replace"))?;
        Self::from_sources(|asked| {
            if asked == path {
                text
            } else {
                embedded_source(asked)
            }
        })
    }

    /// Shared handle to the default embedded content. Intended for [`crate::ShardConfig::default`],
    /// CLI parsing before a shard opens, and tests/reference tools — never for game rules.
    #[must_use]
    pub fn default_embedded() -> Arc<Self> {
        Arc::clone(Self::default_cell())
    }

    fn default_cell() -> &'static Arc<Self> {
        static DEFAULT: OnceLock<Arc<Content>> = OnceLock::new();
        DEFAULT.get_or_init(|| {
            Arc::new(
                Self::embedded()
                    .unwrap_or_else(|err| panic!("embedded world content failed: {err}")),
            )
        })
    }

    #[cfg(test)]
    pub(crate) fn test_embedded() -> &'static Self {
        Self::default_cell().as_ref()
    }
}
