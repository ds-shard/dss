//! What players make by hand, as `data/recipes.toml` writes it (RFC-0055 step 5c): the menu of
//! each craft, what each item needs and what it uses up. That file owns these numbers;
//! [`crate::crafting`], [`crate::blacksmithy`] and [`crate::alchemy`] say what becomes of them.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use uo_ecsr::{EcsrWorld, is_valid_prefab_name};

use crate::catalog::Catalog;
use crate::crafting::Craft;
use crate::harvest;
use crate::items::{ItemType, is_shards_own_type};
use crate::metals::Metals;
use crate::skills_catalog::SkillCatalog;
use crate::townsfolk;

/// Where the recipes are under `data/`, and the text of it.
pub(crate) const FILE: &str = "recipes.toml";
pub(crate) const SOURCE: &str = include_str!("../../../data/recipes.toml");
/// The one schema this code reads.
const SCHEMA: u32 = 1;
/// The most categories, and the most items of one, that a page of the menu shows.
const MOST_SHOWN: usize = 10;

/// Words the menu shows: a notice, or the name of a category or an item.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub(crate) enum Words {
    /// A cliloc the client looks up.
    Cliloc(u32),
    /// The shard's own words.
    Text(Cow<'static, str>),
}

/// What a craft uses up.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Supply {
    #[serde(rename = "type")]
    pub(crate) item_type: String,
    /// Stones one unit of it weighs, rounded down.
    pub(crate) unit_weight: u32,
    /// The notice when it is short.
    pub(crate) short: Words,
}

/// What a draught does to whoever drinks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Draught {
    /// Gives an explorer this much soul power back, up to its most.
    RestoresSoul(u16),
    /// Keeps the miasma's grey off for this many ticks.
    ShieldsFromMiasma(u64),
}

/// One item a craft makes: what it is, the skill it needs and what it uses up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Recipe {
    /// The item type it makes, the shard's own unless the configuration defines it.
    pub(crate) item: ItemType,
    /// Its name in the menu.
    pub(crate) label: Words,
    /// Lowest skill, in tenths, that may try it.
    pub(crate) min: i16,
    /// Skill, in tenths, from which it never fails.
    pub(crate) max: i16,
    pub(crate) supply: Supply,
    /// Units of [`Self::supply`] it uses up.
    pub(crate) units: u16,
    /// What it does when drunk: the alchemist's do something, and nobody else's.
    pub(crate) draught: Option<Draught>,
}

/// A category of the menu: its name and its items, few enough for one page to show them.
#[derive(Debug)]
pub(crate) struct Category {
    pub(crate) label: Words,
    pub(crate) recipes: Vec<Recipe>,
}

/// What a craft makes, and by which skill.
#[derive(Debug)]
pub(crate) struct CraftBook {
    /// The skill checked, by its id in the catalog.
    pub(crate) skill: u16,
    /// Cliloc of the menu's title.
    pub(crate) title: u32,
    /// The tool's sound.
    pub(crate) sound: u16,
    pub(crate) menu: Vec<Category>,
}

/// The recipes of every craft.
#[derive(Debug)]
pub(crate) struct Recipes(BTreeMap<Craft, CraftBook>);

impl Recipes {
    /// What `craft` makes. The reader refuses a file that lacks one of them.
    pub(crate) fn of(&self, craft: Craft) -> &CraftBook {
        &self.0[&craft]
    }

    /// The type of the item a recipe makes, if one makes `item_type`: the shard's own, defined
    /// when it first needs it and the configuration does not define it.
    pub(crate) fn builtin_type(&self, item_type: &str) -> Option<ItemType> {
        self.making(item_type).map(|it| it.item.clone())
    }

    /// What `item_type`, one of the alchemist's, does when drunk (RFC-0053). Its graphic would not
    /// do: other bottles share it.
    pub(crate) fn draught(&self, item_type: &str) -> Option<Draught> {
        self.making(item_type)?.draught
    }

    /// The item of iron that a smith makes of the type `item_type`.
    pub(crate) fn forged(&self, item_type: &str) -> Option<&ItemType> {
        let menu = &self.of(Craft::Blacksmithy).menu;
        let mut forged = menu.iter().flat_map(|category| &category.recipes);
        let recipe = forged.find(|it| it.item.item_type == item_type)?;
        Some(&recipe.item)
    }

    fn making(&self, item_type: &str) -> Option<&Recipe> {
        self.all().find(|it| it.item.item_type == item_type)
    }

    fn all(&self) -> impl Iterator<Item = &Recipe> {
        let menus = self.0.values().flat_map(|book| &book.menu);
        menus.flat_map(|category| &category.recipes)
    }
}

// --- The file ------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipesFile {
    schema: u32,
    supplies: Vec<Supply>,
    crafts: Vec<CraftFile>,
}

/// One `[[crafts]]` table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CraftFile {
    craft: Craft,
    /// The slug of its skill in `data/skills.toml`.
    skill: String,
    title: u32,
    sound: u16,
    /// What its items use up, but those that name their own.
    supply: String,
    menu: Vec<CategoryFile>,
}

/// One `[[crafts.menu]]` table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryFile {
    label: Words,
    recipes: Vec<RecipeFile>,
}

/// One entry of a category's `recipes`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipeFile {
    #[serde(rename = "type")]
    item_type: String,
    name: String,
    label: Words,
    graphic: u16,
    #[serde(default)]
    hue: u16,
    weight: u16,
    skill: (i16, i16),
    supply: Option<String>,
    units: u16,
    draught: Option<Draught>,
}

impl RecipeFile {
    /// The recipe of `craft`, whose items use up `usual` unless they name one of `supplies`.
    fn into_recipe(
        self,
        craft: Craft,
        usual: &str,
        supplies: &BTreeMap<String, Supply>,
    ) -> Result<Recipe, String> {
        let wrong = |why: &str| Err(format!("recipe {:?}: {why}", self.item_type));
        if !is_valid_prefab_name(&self.item_type) {
            return wrong("bad item type");
        }
        if self.name.is_empty() {
            return wrong("no name");
        }
        if self.graphic == 0 {
            return wrong("no graphic");
        }
        let (min, max) = self.skill;
        if min >= max {
            return wrong(&format!("skill {:?} is upside down", [min, max]));
        }
        if self.units == 0 {
            return wrong("uses nothing up");
        }
        if self.draught.is_some() != (craft == Craft::Alchemy) {
            return wrong("the alchemist's items, and no other, say what their `draught` does");
        }
        if let Some(Draught::RestoresSoul(0) | Draught::ShieldsFromMiasma(0)) = self.draught {
            return wrong("its draught does nothing");
        }
        let supply = self.supply.as_deref().unwrap_or(usual);
        let Some(supply) = supplies.get(supply) else {
            return wrong(&format!("no [[supplies]] table is of {supply:?}"));
        };
        let units = u32::from(self.units);
        if units.checked_mul(supply.unit_weight).is_none() {
            let used = &supply.item_type;
            return wrong(&format!(
                "{units} units of {used:?} weigh more than can be counted"
            ));
        }
        Ok(Recipe {
            supply: supply.clone(),
            item: ItemType {
                item_type: self.item_type,
                name: self.name,
                graphic: self.graphic,
                hue: self.hue,
                weight: self.weight,
            },
            label: self.label,
            min,
            max,
            units: self.units,
            draught: self.draught,
        })
    }
}

/// The recipes written in `source`, by the skills of `skills`. Whether what they use up is an item
/// is for [`Recipes::check`] to say, once there is a catalog to ask.
///
/// # Errors
/// It does not read, or an entry makes no sense: which, and why.
pub(crate) fn parse(source: &str, skills: &SkillCatalog) -> Result<Recipes, String> {
    let file: RecipesFile = toml::from_str(source).map_err(|why| why.to_string())?;
    if file.schema != SCHEMA {
        let found = file.schema;
        return Err(format!("schema {found} (this shard reads {SCHEMA})"));
    }
    let mut supplies = BTreeMap::new();
    for supply in file.supplies {
        let name = supply.item_type.clone();
        if supplies.insert(name.clone(), supply).is_some() {
            return Err(format!("supplies {name:?}: written twice"));
        }
    }
    let mut made = BTreeSet::new();
    let mut books = BTreeMap::new();
    for craft in file.crafts {
        let which = craft.craft;
        let wrong = |why: String| Err(format!("crafts {which:?}: {why}"));
        let Some(skill) = skills.by_slug(&craft.skill) else {
            return wrong(format!("no skill {:?} in the catalog", craft.skill));
        };
        let categories = craft.menu.len();
        if !(1..=MOST_SHOWN).contains(&categories) {
            return wrong(format!("{categories} categories, not 1 to {MOST_SHOWN}"));
        }
        let mut menu = Vec::new();
        for category in craft.menu {
            let items = category.recipes.len();
            if !(1..=MOST_SHOWN).contains(&items) {
                let label = category.label;
                return wrong(format!(
                    "{label:?} has {items} items, not 1 to {MOST_SHOWN}"
                ));
            }
            let recipes = category.recipes.into_iter();
            let recipes = recipes.map(|it| it.into_recipe(which, &craft.supply, &supplies));
            let recipes = recipes.collect::<Result<Vec<_>, _>>()?;
            for it in &recipes {
                if !made.insert(it.item.item_type.clone()) {
                    return Err(format!("recipe {:?}: written twice", it.item.item_type));
                }
            }
            menu.push(Category {
                label: category.label,
                recipes,
            });
        }
        let book = CraftBook {
            skill: skill.id,
            title: craft.title,
            sound: craft.sound,
            menu,
        };
        if books.insert(which, book).is_some() {
            return wrong("written twice".to_string());
        }
    }
    if let Some(craft) = Craft::ALL.iter().find(|it| !books.contains_key(it)) {
        return Err(format!("crafts: none is {craft:?}"));
    }
    Ok(Recipes(books))
}

impl Recipes {
    /// Refuses a recipe that uses up what is no item of the shard or of `catalog`, or makes what
    /// something else of the shard already is.
    pub(crate) fn check(&self, catalog: &Catalog, metals: &Metals) -> Result<(), String> {
        let new_world = EcsrWorld::new();
        for Recipe { item, supply, .. } in self.all() {
            let (made, used) = (&item.item_type, &supply.item_type);
            let known = harvest::builtin_command(catalog, self, metals, used).is_some();
            if !known {
                let why = "is no item the shard knows";
                return Err(format!("recipe {made:?}: uses up {used:?}, which {why}"));
            }
            let taken = is_shards_own_type(&new_world, self, metals, made)
                || [townsfolk::ANVIL, townsfolk::FORGE].contains(&made.as_str())
                || harvest::not_crafted_type(catalog, metals, made).is_some();
            if taken {
                let why = "the shard has an item of this type already";
                return Err(format!("recipe {made:?}: {why}"));
            }
        }
        Ok(())
    }
}
