//! The `[[creatures]]` table of a TOML file (RFC-0019): one spawn rule, as the shard's
//! configuration (`uo-server.example.toml`) and the Labyrinth's catalog
//! (`data/labyrinth/floors_1_2.toml`, [`crate::catalog`]) both write it, and what makes it a
//! [`CreatureSpawn`]. One parser, so the two read every field the same way.

use std::collections::BTreeMap;

use serde::Deserialize;
use uo_types::{Facet, Point3D, SKILL_CAP, skill_id, skill_ids};

use crate::{CreatureSpawn, CreatureStats, DamageRange, Loot, Stats, Temper, rule_keys};

const fn one() -> u16 {
    1
}

/// One `[[creatures]]` table: a spawn rule of creatures the shard plays by itself.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureFile {
    /// What the shard knows the species by (RFC-0053). Every table needs one; it is optional here
    /// so that [`rule_keys::required`] says what to write.
    #[serde(default)]
    pub(crate) key: Option<String>,
    /// Shown when one is clicked. Text only: no rule reads it.
    pub(crate) name: String,
    pub(crate) body: u16,
    #[serde(default)]
    pub(crate) hue: u16,
    /// Map id (`0` Felucca to `5` Ter Mur).
    #[serde(default)]
    pub(crate) facet: u8,
    pub(crate) x: u16,
    pub(crate) y: u16,
    /// Used as is on a flat world; with terrain each creature's Z is snapped to its tile.
    #[serde(default)]
    pub(crate) z: i8,
    pub(crate) range: u8,
    pub(crate) count: u16,
    /// `"calm"` (the default), `"timid"` (runs from players, RFC-0020) or `"aggressive"`
    /// (attacks a player who comes near, RFC-0020 §5).
    #[serde(default)]
    pub(crate) temper: Option<String>,
    /// Hits each one is born with and its max (RFC-0023 §11). Defaults to its Strength.
    #[serde(default)]
    pub(crate) hits: Option<u16>,
    /// Strength, Dexterity and Intelligence. Each defaults to 50. Stamina is as much as
    /// Dexterity and mana as much as Intelligence.
    #[serde(default, rename = "str")]
    pub(crate) str_val: Option<u16>,
    #[serde(default, rename = "dex")]
    pub(crate) dex_val: Option<u16>,
    #[serde(default, rename = "int")]
    pub(crate) int_val: Option<u16>,
    /// `[min, max]` hits a swing does before Tactics and Strength. Defaults to fists, `[1, 8]`.
    #[serde(default)]
    pub(crate) damage: Option<[u16; 2]>,
    /// Skill name to value in points, `{ wrestling = 7.5, tactics = 7.5 }`.
    #[serde(default)]
    pub(crate) skills: BTreeMap<String, f64>,
    /// What a corpse of one of them holds (RFC-0023 §8).
    #[serde(default)]
    pub(crate) loot: Vec<LootFile>,
    /// The poison its blows carry, `"lesser"`, `"regular"`, `"greater"`, `"deadly"` or
    /// `"lethal"`: half the blows that land poison the one struck (RFC-0029 §6).
    #[serde(default)]
    pub(crate) poison: Option<String>,
}

/// The poison levels a `[[creatures]]` table may name, from lesser (`0`) to lethal (`4`).
const POISON_LEVELS: [&str; 5] = ["lesser", "regular", "greater", "deadly", "lethal"];

/// One line of a `[[creatures]]` table's `loot`: `{ type = "GoldCoin", min = 10, max = 25 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LootFile {
    /// An item type; `"GoldCoin"` is built in when the config does not define it.
    #[serde(rename = "type")]
    pub(crate) item_type: String,
    /// Chance in percent, `1` to `100` (the default).
    #[serde(default = "always")]
    pub(crate) chance: u8,
    /// Fewest units in the stack, at least `1` (the default).
    #[serde(default = "one")]
    pub(crate) min: u16,
    /// Most units in the stack, at least `min` (the default).
    pub(crate) max: Option<u16>,
}

pub(crate) const fn always() -> u8 {
    100
}

impl LootFile {
    fn into_loot(self, creature: &str) -> Result<Loot, String> {
        let max = self.max.unwrap_or(self.min);
        if !(1..=100).contains(&self.chance) || self.min == 0 || max < self.min {
            return Err(format!(
                "creatures {creature:?}: loot {:?} needs a chance of 1 to 100 and 1 <= min <= max",
                self.item_type
            ));
        }
        Ok(Loot {
            item_type: self.item_type,
            chance: self.chance,
            min: self.min,
            max,
        })
    }
}

impl CreatureFile {
    /// The spawn rule this table describes, or why it is not one.
    ///
    /// # Errors
    /// No key, or one that is none, a facet, temper, poison, skill or loot line it does not know, a home off its map, no
    /// hits or damage upside down.
    pub fn into_spawn(self) -> Result<CreatureSpawn, String> {
        self.into_spawn_with(&crate::Content::default_embedded().skills)
    }

    /// The spawn rule this table describes, resolving skill slugs against `skills`.
    ///
    /// # Errors
    /// No key, or one that is none, a facet, temper, poison, skill or loot line it does not know, a home off its map, no
    /// hits or damage upside down.
    pub fn into_spawn_with(
        self,
        skills: &crate::skills_catalog::SkillCatalog,
    ) -> Result<CreatureSpawn, String> {
        let key = rule_keys::required("creatures", &self.name, self.key.as_deref())?;
        let facet = Facet::from_id(self.facet)
            .ok_or_else(|| format!("creatures {:?}: unknown facet {}", self.name, self.facet))?;
        let (width, height) = facet.dimensions();
        if self.x >= width || self.y >= height {
            return Err(format!(
                "creatures {:?}: home ({}, {}) is off the {facet:?} map",
                self.name, self.x, self.y
            ));
        }
        let temper = match self.temper.as_deref() {
            None => Temper::Calm,
            // Guards come only when called (RFC-0027).
            Some(name) => Temper::from_name(name)
                .filter(|&temper| temper != Temper::Guard)
                .ok_or_else(|| {
                    format!(
                        "creatures {:?}: unknown temper {name:?} (calm, timid or aggressive)",
                        self.name
                    )
                })?,
        };
        let stats = self.stats(skills)?;
        let poison = match self.poison.as_deref() {
            None => None,
            Some(name) => Some(
                POISON_LEVELS
                    .iter()
                    .position(|&level| level == name)
                    .and_then(|level| u8::try_from(level).ok())
                    .ok_or_else(|| {
                        format!(
                            "creatures {:?}: unknown poison {name:?} (lesser, regular, greater, \
                             deadly or lethal)",
                            self.name
                        )
                    })?,
            ),
        };
        let loot = self
            .loot
            .into_iter()
            .map(|line| line.into_loot(&self.name))
            .collect::<Result<_, _>>()?;
        Ok(CreatureSpawn {
            name: self.name,
            key,
            body: self.body,
            hue: self.hue,
            temper,
            facet,
            home: Point3D::new(self.x, self.y, self.z),
            range: self.range,
            count: self.count,
            stats,
            loot,
            poison,
        })
    }

    /// What each creature of the rule is made of, or `None` when the rule names none of it.
    fn stats(
        &self,
        catalog: &crate::skills_catalog::SkillCatalog,
    ) -> Result<Option<CreatureStats>, String> {
        if self.hits.is_none()
            && self.str_val.is_none()
            && self.dex_val.is_none()
            && self.int_val.is_none()
            && self.damage.is_none()
            && self.skills.is_empty()
        {
            return Ok(None);
        }
        let defaults = Stats::default();
        let stats = Stats {
            str_val: self.str_val.unwrap_or(defaults.str_val),
            dex_val: self.dex_val.unwrap_or(defaults.dex_val),
            int_val: self.int_val.unwrap_or(defaults.int_val),
        };
        let hits = self.hits.unwrap_or(stats.str_val);
        if hits == 0 {
            return Err(format!(
                "creatures {:?}: hits must be at least 1",
                self.name
            ));
        }
        let [min, max] = self.damage.unwrap_or([1, 8]);
        if min > max {
            return Err(format!(
                "creatures {:?}: damage [{min}, {max}] is upside down",
                self.name
            ));
        }
        let mut skills = Vec::with_capacity(self.skills.len());
        for (name, &points) in &self.skills {
            // A catalog slug, or a classic skill's name for the catalog skill it stands for
            // (RFC-0046). A classic skill the catalog has no stand-in for is left out.
            let skill = match catalog.by_slug(name) {
                Some(def) => Some(def.id),
                None => skill_id(name)
                    .map(skill_ids::from_legacy)
                    .ok_or_else(|| format!("creatures {:?}: unknown skill {name:?}", self.name))?,
            };
            let tenths = (points * 10.0).round();
            if !(0.0..=f64::from(SKILL_CAP)).contains(&tenths) {
                return Err(format!(
                    "creatures {:?}: {name} {points} is out of 0 to {}",
                    self.name,
                    SKILL_CAP / 10
                ));
            }
            let Some(skill) = skill else {
                tracing::warn!(
                    creatures = %self.name,
                    skill = %name,
                    "classic skill with no catalog skill left out"
                );
                continue;
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            skills.push((skill, tenths as u16));
        }
        skills.sort_unstable();
        skills.dedup_by_key(|(skill, _)| *skill);
        Ok(Some(CreatureStats {
            hits,
            stats,
            damage: DamageRange { min, max },
            skills,
        }))
    }
}
