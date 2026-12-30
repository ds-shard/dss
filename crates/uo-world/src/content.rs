//! Validated world content carried as a value instead of read from globals (RFC-0055 step 1).
//!
//! `Content` holds the Labyrinth catalog (`data/labyrinth/floors_1_2.toml`), the plans of its
//! floors (`data/places/`, `plans.rs`), the recipes of the crafts (`data/recipes.toml`,
//! `recipes.rs`), the two-layer skills catalog (`data/skills.toml`) and the pre-packed wire chunks
//! for `0xBF 0x4E57` (`skills_ext`).
//! Rules read it from [`crate::ShardConfig`] or [`crate::command::CommandRules`]; only
//! [`ShardConfig::default`] and standalone test/reference helpers call [`Content::default_embedded`].

use std::sync::{Arc, OnceLock};

use uo_data::places::Places;

use crate::catalog::{self, Catalog};
use crate::creatures::CreatureSpawn;
use crate::floor1;
use crate::plans::Plans;
use crate::recipes::{self, Recipes};
use crate::skills_catalog::{EMBEDDED_SKILLS_TOML, SkillCatalog};
use crate::skills_ext::{CachedWireCatalog, build_wire_catalog};

/// Validated content value carried through shard state and command execution.
#[derive(Debug)]
pub struct Content {
    pub(crate) catalog: Catalog,
    /// The rules of whatever an echo raises, wherever on the first floor, for their loot.
    pub(crate) echo_rules: Vec<CreatureSpawn>,
    pub(crate) plans: Plans,
    pub(crate) recipes: Recipes,
    /// Two-layer skills catalog (`data/skills.toml`).
    pub skills: SkillCatalog,
    pub(crate) skills_wire: CachedWireCatalog,
}

impl Content {
    /// Parses and validates a [`Content`] value from raw TOML sources; `places` gives the text of
    /// the place document (`data/places/`) with an id.
    ///
    /// # Errors
    /// Returns a human-readable error if a TOML fails to parse/validate or the wire skill
    /// catalog cannot be chunked. One in a floor's plan or in a recipe names the file and the
    /// entry in it.
    pub fn from_sources<'a>(
        labyrinth_toml: &str,
        places: impl Fn(&str) -> Option<&'a str>,
        recipes_toml: &str,
        skills_toml: &str,
    ) -> Result<Self, String> {
        let skills = SkillCatalog::parse_toml(skills_toml).map_err(|err| err.to_string())?;
        let in_catalog = |err| format!("{}: {err}", catalog::FILE);
        let labyrinth = catalog::read(labyrinth_toml).map_err(in_catalog)?;
        let plans = Plans::read(places, &labyrinth.ways().map_err(in_catalog)?)?;
        let in_recipes = |err| format!("{}: {err}", recipes::FILE);
        let recipes = recipes::parse(recipes_toml, &skills).map_err(in_recipes)?;
        let catalog = catalog::parse(labyrinth, &skills, &plans, &recipes).map_err(in_catalog)?;
        let echo_rules = floor1::echo_rules(&catalog, &plans.cavern);
        recipes.check(&catalog).map_err(in_recipes)?;
        let skills_wire = build_wire_catalog(&skills)?;
        Ok(Self {
            catalog,
            echo_rules,
            plans,
            recipes,
            skills,
            skills_wire,
        })
    }

    /// Parses and validates the embedded world content compiled into `uo-world`.
    ///
    /// # Errors
    /// Returns an error if the embedded TOML files fail validation.
    pub fn embedded() -> Result<Self, String> {
        Self::from_sources(
            catalog::SOURCE,
            Places::raw_source,
            recipes::SOURCE,
            EMBEDDED_SKILLS_TOML,
        )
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
