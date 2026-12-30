//! What stands on Rafdonia's plaza and around the city, as `data/rafdonia/plaza.toml` writes it
//! (RFC-0055 step 5a): the townsfolk with their wares and their days, the town's anvil and forge,
//! and the herds. That file owns these numbers; [`crate::plaza`], [`crate::fauna`] and
//! [`crate::townsfolk`] say what becomes of them.
//!
//! Its tables are those of `uo-server.toml` and read by the same readers ([`NpcFile`],
//! [`ItemTypeFile`], [`CreatureFile`]), but that places count from the middle of the plaza,
//! wherever an island has it.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use uo_types::Point3D;

use crate::catalog::Catalog;
use crate::creature_file::CreatureFile;
use crate::creatures::CreatureSpawn;
use crate::item_file::ItemTypeFile;
use crate::items::ItemType;
use crate::npc_file::{NpcFile, WareFile};
use crate::npcs::NpcSpawn;
use crate::routines::Activity;
use crate::skills_catalog::SkillCatalog;
use crate::vendors::Ware;
use crate::{blacksmithy, fauna, harvest, smelting, townsfolk};

/// The file as written.
pub(crate) const SOURCE: &str = include_str!("../../../data/rafdonia/plaza.toml");
/// The one schema this code reads.
const SCHEMA: u32 = 1;

/// Tiles east and south of the middle of the plaza.
pub(crate) type Offset = (i16, i16);

/// The plaza, read and checked.
#[derive(Debug)]
pub(crate) struct Plaza {
    pub(crate) people: Vec<Resident>,
    /// The types of [`Self::items`].
    pub(crate) item_types: Vec<ItemType>,
    /// The type of each thing that stands there, and where.
    pub(crate) items: Vec<(String, Offset)>,
    pub(crate) herds: Vec<Herd>,
}

/// Someone who keeps a post on the plaza.
#[derive(Debug)]
pub(crate) struct Resident {
    /// Its home is only filled in once the plaza has a place ([`Self::at`]).
    pub(crate) npc: NpcSpawn,
    pub(crate) at: Offset,
    /// Whether it thinks before it speaks to who comes near (RFC-0018).
    pub(crate) thinks: bool,
    /// What it is called besides its name.
    pub(crate) called: Vec<String>,
    /// What it does away from its post.
    pub(crate) day: Vec<Outing>,
}

/// A part of somebody's day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Outing {
    pub(crate) activity: Activity,
    /// From and until which hour of the world.
    pub(crate) from: u16,
    pub(crate) until: u16,
    pub(crate) at: Offset,
}

/// Beasts to tame that graze together.
#[derive(Debug)]
pub(crate) struct Herd {
    /// Its home is only filled in once there is an island for it to graze on.
    pub(crate) rule: CreatureSpawn,
    pub(crate) side: Side,
}

/// A side of the city.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Side {
    North,
    East,
    South,
    West,
}

impl Plaza {
    /// What whoever has the key `key` sells.
    pub(crate) fn wares_of(&self, key: &str) -> &[Ware] {
        let mut people = self.people.iter();
        let whose = people.find(|it| it.npc.key.as_str() == key);
        whose.map_or(&[], |it| &it.npc.sells)
    }

    /// The herd of the species `key`.
    pub(crate) fn herd(&self, key: &str) -> Option<&Herd> {
        self.herds.iter().find(|it| it.rule.key.as_str() == key)
    }
}

// --- The file ------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlazaFile {
    schema: u32,
    npcs: Vec<ResidentFile>,
    item_types: Vec<ItemTypeFile>,
    items: Vec<ItemFile>,
    creatures: Vec<HerdFile>,
}

/// One `[[npcs]]` table: the fields of [`NpcFile`] the plaza uses, and its day.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResidentFile {
    key: Option<String>,
    name: String,
    title: Option<String>,
    role: Option<String>,
    at: Offset,
    #[serde(default)]
    thinks: bool,
    #[serde(default)]
    called: Vec<String>,
    #[serde(default)]
    day: Vec<Outing>,
    #[serde(default)]
    sells: Vec<WareFile>,
}

impl ResidentFile {
    fn into_resident(self) -> Result<Resident, String> {
        let name = self.name.clone();
        for outing in &self.day {
            let wrong = |why: &str| Err(format!("npcs {name:?}: day {:?}: {why}", outing.activity));
            if matches!(outing.activity, Activity::Work | Activity::Home) {
                return wrong("that is what it does at its post, the rest of the day");
            }
            if outing.from > 23 || outing.until > 23 || outing.from == outing.until {
                return wrong("from one hour until another, each 0 to 23");
            }
        }
        let npc = NpcFile {
            key: self.key,
            name: self.name,
            title: self.title,
            role: self.role,
            body: 0x0190,
            hue: 0x83EA,
            facet: 0,
            x: 0,
            y: 0,
            z: 0,
            range: 0,
            outfit: None,
            sells: self.sells,
            buys: Vec::new(),
        };
        Ok(Resident {
            npc: npc.into_spawn()?,
            at: self.at,
            thinks: self.thinks,
            called: self.called,
            day: self.day,
        })
    }
}

/// One `[[items]]` table: a thing that stands on the plaza.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    #[serde(rename = "type")]
    item_type: String,
    at: Offset,
}

/// One `[[creatures]]` table: the fields of [`CreatureFile`] a herd uses, and its side of the city.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HerdFile {
    key: Option<String>,
    name: String,
    body: u16,
    side: Side,
    range: u8,
    count: u16,
    hits: u16,
    #[serde(rename = "str")]
    str_val: u16,
    #[serde(rename = "dex")]
    dex_val: u16,
    #[serde(rename = "int")]
    int_val: u16,
    damage: [u16; 2],
}

impl HerdFile {
    fn into_herd(self, skills: &SkillCatalog) -> Result<Herd, String> {
        let rule = CreatureFile {
            key: self.key,
            name: self.name,
            body: self.body,
            hue: 0,
            facet: 0,
            x: 0,
            y: 0,
            z: 0,
            range: self.range,
            count: self.count,
            temper: None,
            hits: Some(self.hits),
            str_val: Some(self.str_val),
            dex_val: Some(self.dex_val),
            int_val: Some(self.int_val),
            damage: Some(self.damage),
            skills: BTreeMap::new(),
            loot: Vec::new(),
            poison: None,
        };
        Ok(Herd {
            rule: rule.into_spawn_with(skills)?,
            side: self.side,
        })
    }
}

/// The plaza written in `source`, whose wares are items of `catalog` or the shard's own.
///
/// # Errors
/// It does not read, or an entry makes no sense: which, and why.
pub(crate) fn parse(
    source: &str,
    skills: &SkillCatalog,
    catalog: &Catalog,
) -> Result<Plaza, String> {
    let file: PlazaFile = toml::from_str(source).map_err(|why| why.to_string())?;
    if file.schema != SCHEMA {
        let found = file.schema;
        return Err(format!("schema {found} (this shard reads {SCHEMA})"));
    }
    let people = file.npcs.into_iter().map(ResidentFile::into_resident);
    let people = people.collect::<Result<Vec<_>, _>>()?;
    let item_types = file.item_types.into_iter().map(ItemTypeFile::into_type);
    let item_types = item_types.collect::<Result<Vec<_>, _>>()?;
    let herds = file.creatures.into_iter().map(|it| it.into_herd(skills));
    let plaza = Plaza {
        people,
        item_types,
        items: file
            .items
            .into_iter()
            .map(|it| (it.item_type, it.at))
            .collect(),
        herds: herds.collect::<Result<_, _>>()?,
    };
    plaza.check(catalog)?;
    Ok(plaza)
}

impl Plaza {
    /// Refuses what each entry cannot tell by itself.
    fn check(&self, catalog: &Catalog) -> Result<(), String> {
        let mut taken = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for Resident { npc, at, .. } in &self.people {
            let name = &npc.name;
            if !keys.insert(&npc.key) {
                return Err(format!(
                    "npcs {name:?}: another has the key {:?}",
                    npc.key.as_str()
                ));
            }
            if !taken.insert(*at) {
                return Err(format!("npcs {name:?}: something stands at {at:?} already"));
            }
            let mut sold = BTreeSet::new();
            for Ware {
                item_type, price, ..
            } in &npc.sells
            {
                if harvest::any_builtin_type(catalog, item_type).is_none() {
                    let why = "is no item the shard knows";
                    return Err(format!("npcs {name:?}: sells {item_type:?}, which {why}"));
                }
                if *price == 0 {
                    return Err(format!("npcs {name:?}: sells {item_type:?} for nothing"));
                }
                if !sold.insert(item_type) {
                    return Err(format!("npcs {name:?}: sells {item_type:?} twice"));
                }
            }
        }
        for key in townsfolk::PLAZA_SHOPS {
            if self.wares_of(key).is_empty() {
                let why = "the city's shops of the trade sell what it sells";
                return Err(format!("npcs: no vendor has the key {key:?}, and {why}"));
            }
        }

        let mut types = BTreeSet::new();
        for it in &self.item_types {
            if !types.insert(it.item_type.as_str()) {
                return Err(format!("item_types {:?}: defined twice", it.item_type));
            }
        }
        for (item_type, at) in &self.items {
            if !types.contains(item_type.as_str()) {
                let why = "no [[item_types]] table defines this type";
                return Err(format!("items {item_type:?}: {why}"));
            }
            if !taken.insert(*at) {
                return Err(format!(
                    "items {item_type:?}: something stands at {at:?} already"
                ));
            }
        }
        let works: [(&str, fn(u16) -> bool); 2] = [
            (townsfolk::ANVIL, blacksmithy::is_anvil),
            (townsfolk::FORGE, smelting::is_forge),
        ];
        for (name, serves) in works {
            let mut types = self.item_types.iter();
            if !types.any(|it| it.item_type == name && serves(it.graphic)) {
                let why = "missing, or its graphic is of something no smith works at";
                return Err(format!("item_types {name:?}: {why}"));
            }
        }

        let mut keys = BTreeSet::new();
        for Herd { rule, .. } in &self.herds {
            if !keys.insert(&rule.key) {
                let (name, key) = (&rule.name, rule.key.as_str());
                return Err(format!("creatures {name:?}: another has the key {key:?}"));
            }
        }
        if self.herd(fauna::STARTER).is_none() {
            let why = "a new character's first horse is one of them";
            return Err(format!(
                "creatures: none has the key {:?}, and {why}",
                fauna::STARTER
            ));
        }
        Ok(())
    }
}

/// `offset` from the middle of the plaza at `middle`.
pub(crate) fn place(middle: Point3D, (dx, dy): Offset) -> Point3D {
    Point3D::new(
        middle.x.saturating_add_signed(dx),
        middle.y.saturating_add_signed(dy),
        middle.z,
    )
}
