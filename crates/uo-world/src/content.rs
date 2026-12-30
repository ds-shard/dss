//! Validated world content carried as a value instead of read from globals (RFC-0055 step 1a).
//!
//! `Content` holds the Labyrinth catalog (`data/labyrinth/floors_1_2.toml`), the two-layer skills
//! catalog (`data/skills.toml`) and the pre-packed wire chunks for `0xBF 0x4E57` (`skills_ext`).
//! Rules read it from [`crate::ShardConfig`] or [`crate::command::CommandRules`]; only
//! [`ShardConfig::default`] and standalone test/reference helpers call [`Content::default_embedded`].

use std::sync::{Arc, OnceLock};

use crate::catalog::{self, Catalog};
use crate::skills_catalog::{EMBEDDED_SKILLS_TOML, SkillCatalog};
use crate::skills_ext::{CachedWireCatalog, build_wire_catalog};

/// Validated content value carried through shard state and command execution.
#[derive(Debug)]
pub struct Content {
    pub(crate) catalog: Catalog,
    /// Two-layer skills catalog (`data/skills.toml`).
    pub skills: SkillCatalog,
    pub(crate) skills_wire: CachedWireCatalog,
}

impl Content {
    /// Parses and validates a [`Content`] value from raw TOML sources.
    ///
    /// # Errors
    /// Returns a human-readable error if either TOML fails to parse/validate or the wire skill
    /// catalog cannot be chunked.
    pub fn from_sources(labyrinth_toml: &str, skills_toml: &str) -> Result<Self, String> {
        let skills = SkillCatalog::parse_toml(skills_toml).map_err(|err| err.to_string())?;
        let catalog = catalog::parse(labyrinth_toml, &skills)?;
        let skills_wire = build_wire_catalog(&skills)?;
        Ok(Self {
            catalog,
            skills,
            skills_wire,
        })
    }

    /// Parses and validates the embedded world content compiled into `uo-world`.
    ///
    /// # Errors
    /// Returns an error if the embedded TOML files fail validation.
    pub fn embedded() -> Result<Self, String> {
        Self::from_sources(catalog::SOURCE, EMBEDDED_SKILLS_TOML)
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
