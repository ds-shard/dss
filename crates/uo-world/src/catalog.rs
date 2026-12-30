//! The Labyrinth's catalog of its first two floors (RFC-0033 §3.3, §7 front 5): essences,
//! creatures, monster parts and artifacts, written in `data/labyrinth/floors_1_2.toml` and
//! embedded when the crate is built. That file owns these numbers; the code only says where
//! the creatures live and when they rise ([`crate::floor1`], [`crate::floor2`],
//! [`crate::rift`]).
//!
//! In play: both floors' creatures and the Bloody Citadel's, the essences they leave, the magic
//! stone and the monster parts of their loot. Read and checked but not yet in play: the
//! artifacts (no rule gives them an effect yet).
//!
//! The file is parsed once, the first time something asks for it. A test parses it too
//! (`the_catalog_parses`), so a broken file fails `cargo xtask check`, never a
//! running shard.

use std::collections::BTreeSet;

use serde::Deserialize;
use uo_ecsr::{
    EssenceColor, EssenceProps, GRADE_HIGHEST, GRADE_LOWEST, GameCommand, RuleKey,
    is_valid_prefab_name,
};
use uo_types::{Facet, Point3D};

use crate::bestiary::Page;
use crate::cavern::Chamber;
use crate::creature_file::{CreatureFile, LootFile};
use crate::creatures::{CreatureSpawn, MAX_SPAWNS_PER_TICK};
use crate::items::ItemType;
use crate::plans::{Plans, WayDown};

/// The catalog's file, by its path under `data/`.
pub(crate) const FILE: &str = "labyrinth/floors_1_2.toml";
/// The catalog as written.
pub(crate) const SOURCE: &str = include_str!("../../../data/labyrinth/floors_1_2.toml");
/// The one schema this code reads.
const SCHEMA: u32 = 1;
/// Graphic of an essence lying on the ground, unless its entry names another.
const ESSENCE_GRAPHIC: u16 = 0x1F1C;
/// The most one essence adds to its holder's size, or takes from it, in percent.
const MOST_SIZE: i16 = 100;
/// An artifact's chance is in hundredths of a percent: at most certain.
const CHANCE_BASIS_POINTS: u16 = 10_000;

/// Where on its floor a creature lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Place {
    /// In the nests of its species, rising with each cycle.
    Floor,
    /// In the Bloody Citadel, rising when its rift opens (first floor only).
    Citadel,
}

/// What a creature is to the rules, which look for the role and never for a species' key
/// (RFC-0055, decision 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    /// The citadel's guardian, whose death closes the rift ([`crate::rift`]). There is one.
    RiftGuardian,
    /// Rises on the first floor where explorers died ([`crate::floor1`], RFC-0040 §3). At most
    /// one species does.
    Echo,
}

impl Role {
    /// The role as the file writes it.
    const fn written(self) -> &'static str {
        match self {
            Self::RiftGuardian => "rift_guardian",
            Self::Echo => "echo",
        }
    }
}

/// An essence kind: the prefab a creature's drop is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EssenceKind {
    /// Prefab name (`"Essence_Goblin_Green"`).
    pub(crate) id: String,
    pub(crate) props: EssenceProps,
    pub(crate) graphic: u16,
    pub(crate) hue: u16,
    /// What it adds to its holder's size, in percent, or takes from it (RFC-0041 §1).
    pub(crate) size: i16,
}

impl EssenceKind {
    /// The command that defines this kind.
    pub(crate) fn define(&self) -> GameCommand {
        GameCommand::DefineEssence {
            name: self.id.clone(),
            props: self.props,
            graphic: self.graphic,
            hue: self.hue,
        }
    }
}

/// A creature of the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CatalogCreature {
    pub(crate) floor: u8,
    pub(crate) place: Place,
    /// Its rule, on its floor's facet, with its home at the origin until [`Self::spawn_at`]
    /// puts it somewhere.
    spawn: CreatureSpawn,
    /// What it is to the rules, if to any.
    role: Option<Role>,
    /// The essence kind its kill may leave.
    pub(crate) essence: Option<String>,
    /// The tag its nests have in the floor's plan (`data/places/`, RFC-0045 §3, RFC-0067 §5). The guardian
    /// of the first floor has none: it rises in one of the great nests.
    pub(crate) nest: Option<String>,
}

impl CatalogCreature {
    /// Its name (`"a goblin"`), for people to read.
    pub(crate) fn name(&self) -> &str {
        &self.spawn.name
    }

    /// The key every rule knows it by (`"goblin"`, RFC-0053).
    pub(crate) fn key(&self) -> &str {
        self.spawn.key.as_str()
    }

    /// How many of it a cycle brings, or a rift, shared out among its nests.
    pub(crate) const fn count(&self) -> u16 {
        self.spawn.count
    }

    /// What its corpse holds.
    pub(crate) fn loot(&self) -> &[crate::Loot] {
        &self.spawn.loot
    }

    /// Its spawn rule around `home` on `facet`.
    pub(crate) fn spawn_at(&self, facet: Facet, home: Point3D) -> CreatureSpawn {
        CreatureSpawn {
            facet,
            home,
            ..self.spawn.clone()
        }
    }

    /// The spawn rule of `count` of it that live in `nest`, on its own floor.
    pub(crate) fn living_in(&self, nest: Chamber, count: u16) -> CreatureSpawn {
        CreatureSpawn {
            range: nest.reach,
            count,
            ..self.spawn_at(self.spawn.facet, nest.middle)
        }
    }
}

/// An artifact: a guardian's rare piece. Catalog only until a rule gives it its effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Artifact {
    pub(crate) item: ItemType,
    pub(crate) floor: u8,
    /// The key of the creature that may drop it.
    pub(crate) drops_from: String,
    /// In hundredths of a percent.
    pub(crate) chance: u16,
    /// What it would do, in words.
    pub(crate) effect: String,
}

/// The parsed catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Catalog {
    /// The magic stone's type and grade.
    pub(crate) magic_stone: (ItemType, u8),
    pub(crate) essences: Vec<EssenceKind>,
    pub(crate) creatures: Vec<CatalogCreature>,
    /// The monster parts.
    pub(crate) item_types: Vec<ItemType>,
    pub(crate) artifacts: Vec<Artifact>,
}

impl Catalog {
    /// The creatures of `place` on `floor`, in the file's order.
    pub(crate) fn creatures_of(
        &self,
        floor: u8,
        place: Place,
    ) -> impl Iterator<Item = &CatalogCreature> {
        self.creatures
            .iter()
            .filter(move |creature| creature.floor == floor && creature.place == place)
    }

    /// The creature known by `key` that lives on a floor, outside the citadel.
    pub(crate) fn on_a_floor(&self, key: &str) -> Option<&CatalogCreature> {
        let mut creatures = self.creatures.iter();
        creatures.find(|creature| creature.place == Place::Floor && creature.key() == key)
    }

    /// The creature that has `role`. A catalog that was read has a [`Role::RiftGuardian`].
    pub(crate) fn of_role(&self, role: Role) -> Option<&CatalogCreature> {
        let mut creatures = self.creatures.iter();
        creatures.find(|creature| creature.role == Some(role))
    }

    /// The essence kind named `id`.
    pub(crate) fn essence(&self, id: &str) -> Option<&EssenceKind> {
        self.essences.iter().find(|kind| kind.id == id)
    }

    /// The essence the creature of `floor` known by `key` leaves, if it leaves one.
    pub(crate) fn essence_of(&self, floor: u8, key: &RuleKey) -> Option<&EssenceKind> {
        let mut creatures = self.creatures.iter();
        let creature = creatures.find(|c| c.floor == floor && c.spawn.key == *key)?;
        self.essence(creature.essence.as_deref()?)
    }

    /// The monster part named `item_type`.
    pub(crate) fn item_type(&self, item_type: &str) -> Option<&ItemType> {
        self.item_types.iter().find(|t| t.item_type == item_type)
    }

    /// The built-in type of a monster part of the catalog.
    pub(crate) fn builtin_type(&self, item_type: &str) -> Option<ItemType> {
        self.item_type(item_type).cloned()
    }

    /// What the bestiary says of the species whose essence is `essence`. The citadel's knights
    /// leave none, and have no page.
    pub(crate) fn page(&self, essence: &str) -> Option<Page> {
        let kind = self.essence(essence)?;
        let mut creatures = self.creatures.iter();
        let creature = creatures.find(|c| c.essence.as_deref() == Some(essence))?;
        let stats = creature.spawn.stats.as_ref()?;
        let stone = &self.magic_stone.0.item_type;
        let stones = creature.loot().iter().find(|l| &l.item_type == stone);
        Some(Page {
            name: creature.name().to_string(),
            grade: kind.props.grade,
            color: kind.props.color,
            hits: stats.hits,
            damage: [stats.damage.min, stats.damage.max],
            stones: stones.map_or([0, 0], |line| [line.min, line.max]),
        })
    }

    /// The command that defines the magic stone.
    pub(crate) fn define_magic_stone(&self) -> GameCommand {
        let (stone, grade) = &self.magic_stone;
        GameCommand::DefineMagicStone {
            item_type: stone.item_type.clone(),
            name: stone.name.clone(),
            graphic: stone.graphic,
            hue: stone.hue,
            weight: stone.weight,
            grade: *grade,
        }
    }
}

// --- The file ------------------------------------------------------------------------------

/// The catalog as written, before it is checked against the floors' plans.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CatalogFile {
    schema: u32,
    magic_stone: ItemFile,
    #[serde(default)]
    essences: Vec<EssenceFile>,
    #[serde(default)]
    creatures: Vec<CreatureEntry>,
    #[serde(default)]
    item_types: Vec<ItemFile>,
    #[serde(default)]
    artifacts: Vec<ArtifactFile>,
}

/// What every entry may say of itself besides its numbers (its Portuguese name `pt`, whether
/// it is `provisional`, which of its fields the owner `decided`) is read for the people who edit
/// the file and kept by no one: the shard plays an entry the same either way. A macro so every
/// table takes the same three.
macro_rules! notes {
    ($(#[$meta:meta])* struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        struct $name {
            $($body)*
            #[serde(default, rename = "pt")]
            _pt: Option<String>,
            #[serde(default, rename = "provisional")]
            _provisional: bool,
            #[serde(default, rename = "decided")]
            _decided: Vec<String>,
        }
    };
}

notes! {
/// `[magic_stone]`, an `[[item_types]]` table and the item part of an `[[artifacts]]` table:
/// the fields of `uo-server.example.toml`'s `[[item_types]]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    #[serde(rename = "type")]
    item_type: String,
    name: String,
    graphic: u16,
    #[serde(default)]
    hue: u16,
    #[serde(default)]
    weight: u16,
    /// The magic stone's grade.
    #[serde(default)]
    grade: Option<u8>,
    #[serde(default)]
    floor: Option<u8>,
}
}

impl ItemFile {
    fn into_type(self) -> Result<ItemType, String> {
        if !is_valid_prefab_name(&self.item_type) || self.name.is_empty() {
            return Err(format!(
                "item {:?}: a type is 1 to 64 letters, digits or underscores starting with a \
                 letter, and needs a name",
                self.item_type
            ));
        }
        Ok(ItemType {
            item_type: self.item_type,
            name: self.name,
            graphic: self.graphic,
            hue: self.hue,
            weight: self.weight,
        })
    }
}

notes! {
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EssenceFile {
    id: String,
    color: String,
    grade: u8,
    #[serde(default)]
    guardian: bool,
    passive: u16,
    actives: Vec<u16>,
    soul_cost: u16,
    #[serde(default)]
    graphic: Option<u16>,
    #[serde(default)]
    hue: u16,
    #[serde(default)]
    size: i16,
}
}

impl EssenceFile {
    fn into_kind(self) -> Result<EssenceKind, String> {
        let id = self.id;
        if !is_valid_prefab_name(&id) {
            return Err(format!("essence {id:?}: not a prefab name"));
        }
        let color = color_named(&self.color).ok_or_else(|| {
            format!(
                "essence {id:?}: unknown color {:?} (white, yellow, red, green, black, blue or \
                 rainbow)",
                self.color
            )
        })?;
        if !(GRADE_HIGHEST..=GRADE_LOWEST).contains(&self.grade) {
            return Err(format!(
                "essence {id:?}: grade {} is out of {GRADE_HIGHEST} to {GRADE_LOWEST}",
                self.grade
            ));
        }
        if self.actives.is_empty() || self.actives.len() > 4 || self.actives.contains(&0) {
            return Err(format!("essence {id:?}: 1 to 4 actives, none of them 0"));
        }
        if self.size.abs() > MOST_SIZE {
            return Err(format!(
                "essence {id:?}: size {} is past {MOST_SIZE} either way",
                self.size
            ));
        }
        let mut active_ids = [0; 4];
        active_ids[..self.actives.len()].copy_from_slice(&self.actives);
        Ok(EssenceKind {
            id,
            props: EssenceProps {
                grade: self.grade,
                color,
                is_guardian: self.guardian,
                passive_id: self.passive,
                active_ids,
                soul_cost: self.soul_cost,
            },
            graphic: self.graphic.unwrap_or(ESSENCE_GRAPHIC),
            hue: self.hue,
            size: self.size,
        })
    }
}

notes! {
/// One `[[creatures]]` table: the fields of `uo-server.example.toml`'s, read by the same
/// [`CreatureFile`], with its floor and place instead of a map and a home.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreatureEntry {
    floor: u8,
    place: Place,
    #[serde(default)]
    role: Option<Role>,
    /// The region of the second floor its people's way down leads to ([`CatalogFile::ways`]).
    #[serde(default)]
    leads_to: Option<String>,
    #[serde(default)]
    essence: Option<String>,
    key: String,
    name: String,
    body: u16,
    #[serde(default)]
    hue: u16,
    /// The tag of its nests. A species that has nests has no `range`: each nest is as wide as
    /// its chamber.
    #[serde(default)]
    nest: Option<String>,
    /// How far from the citadel's middle it roams.
    #[serde(default)]
    range: u8,
    count: u16,
    #[serde(default)]
    temper: Option<String>,
    #[serde(default)]
    hits: Option<u16>,
    #[serde(default, rename = "str")]
    str_val: Option<u16>,
    #[serde(default, rename = "dex")]
    dex_val: Option<u16>,
    #[serde(default, rename = "int")]
    int_val: Option<u16>,
    #[serde(default)]
    damage: Option<[u16; 2]>,
    #[serde(default)]
    skills: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    loot: Vec<LootFile>,
    #[serde(default)]
    poison: Option<String>,
}
}

impl CreatureEntry {
    fn into_creature(
        self,
        skills: &crate::skills_catalog::SkillCatalog,
        plans: &Plans,
    ) -> Result<CatalogCreature, String> {
        let facet = uo_ecsr::floor_facet(self.floor)
            .filter(|_| (1..=2).contains(&self.floor))
            .ok_or_else(|| {
                format!(
                    "creature {:?}: floor {} is not 1 or 2",
                    self.name, self.floor
                )
            })?;
        if self.place == Place::Citadel && self.floor != 1 {
            return Err(format!(
                "creature {:?}: the citadel is on the first floor",
                self.name
            ));
        }
        let placed = match (self.place, &self.nest) {
            (Place::Citadel, nest) => nest.is_none() && self.range > 0,
            (Place::Floor, Some(nest)) => {
                let nests = match self.floor {
                    1 => plans.cavern.nests(nest).len(),
                    _ => plans.wilds.nests(nest).len(),
                };
                self.range == 0 && nests > 0
            }
            (Place::Floor, None) => self.range == 0 && self.floor == 1,
        };
        if !placed {
            return Err(format!(
                "creature {:?}: on a floor it has a nest of the floor's plan (the first floor's \
                 guardian none) and no range, in the citadel a range and no nest",
                self.name
            ));
        }
        let file = CreatureFile {
            key: Some(self.key),
            name: self.name,
            body: self.body,
            hue: self.hue,
            facet: facet.id(),
            x: 0,
            y: 0,
            z: 0,
            range: self.range,
            count: self.count,
            temper: self.temper,
            hits: self.hits,
            str_val: self.str_val,
            dex_val: self.dex_val,
            int_val: self.int_val,
            damage: self.damage,
            skills: self.skills,
            loot: self.loot,
            poison: self.poison,
        };
        Ok(CatalogCreature {
            floor: self.floor,
            place: self.place,
            role: self.role,
            spawn: file.into_spawn_with(skills)?,
            essence: self.essence,
            nest: self.nest,
        })
    }
}

notes! {
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactFile {
    #[serde(rename = "type")]
    item_type: String,
    name: String,
    graphic: u16,
    #[serde(default)]
    hue: u16,
    #[serde(default)]
    weight: u16,
    floor: u8,
    drops_from: String,
    chance: u16,
    effect: String,
}
}

const fn color_named(name: &str) -> Option<EssenceColor> {
    Some(match name.as_bytes() {
        b"white" => EssenceColor::White,
        b"yellow" => EssenceColor::Yellow,
        b"red" => EssenceColor::Red,
        b"green" => EssenceColor::Green,
        b"black" => EssenceColor::Black,
        b"blue" => EssenceColor::Blue,
        b"rainbow" => EssenceColor::Rainbow,
        _ => return None,
    })
}

/// The file written in `source`.
pub(crate) fn read(source: &str) -> Result<CatalogFile, String> {
    let file: CatalogFile = toml::from_str(source).map_err(|why| why.to_string())?;
    if file.schema != SCHEMA {
        return Err(format!(
            "schema {} (this shard reads {SCHEMA})",
            file.schema
        ));
    }
    Ok(file)
}

impl CatalogFile {
    /// The ways down to the second floor, in the file's order: each people of the first floor
    /// that `leads_to` a region, by its nest.
    ///
    /// # Errors
    /// One that leads there has no nest on the first floor, or another already leads to its
    /// region or from its nest.
    pub(crate) fn ways(&self) -> Result<Vec<WayDown<'_>>, String> {
        let mut ways: Vec<WayDown<'_>> = Vec::new();
        for creature in &self.creatures {
            let Some(region) = creature.leads_to.as_deref() else {
                continue;
            };
            let key = &creature.key;
            let below = (creature.floor, creature.place) == (1, Place::Floor);
            let Some(people) = creature.nest.as_deref().filter(|_| below) else {
                return Err(format!(
                    "creature {key:?}: leads_to {region:?}, and only a species with a nest on the \
                     first floor has a way down in it"
                ));
            };
            let taken = |way: &WayDown<'_>| way.region == region || way.people == people;
            if let Some(way) = ways.iter().find(|&way| taken(way)) {
                return Err(format!(
                    "creature {key:?}: leads_to {region:?} from `{people}`, and `{}` already leads \
                     to {:?}",
                    way.people, way.region
                ));
            }
            ways.push(WayDown {
                key,
                people,
                region,
            });
        }
        Ok(ways)
    }
}

/// The creature of `creatures` that has `role`, if one does.
///
/// # Errors
/// Two have it.
fn only(creatures: &[CatalogCreature], role: Role) -> Result<Option<&CatalogCreature>, String> {
    let mut having = creatures.iter().filter(|it| it.role == Some(role));
    let first = having.next();
    if let (Some(first), Some(second)) = (first, having.next()) {
        return Err(format!(
            "creature {:?}: role {:?}, which {:?} already has",
            second.key(),
            role.written(),
            first.key()
        ));
    }
    Ok(first)
}

/// Checks that `creatures` can play the roles they have.
fn check_roles(creatures: &[CatalogCreature]) -> Result<(), String> {
    let role = Role::RiftGuardian.written();
    let guardian = only(creatures, Role::RiftGuardian)?.ok_or_else(|| {
        format!("creatures: none has role {role:?}, and only its death closes a rift")
    })?;
    let key = guardian.key();
    if guardian.place != Place::Citadel || guardian.count() != 1 {
        return Err(format!(
            "creature {key:?}: role {role:?} is for one creature of the citadel (place \
             \"citadel\", count 1)"
        ));
    }
    if guardian.essence.is_none() {
        return Err(format!(
            "creature {key:?}: role {role:?} needs the essence it leaves"
        ));
    }
    let echo = only(creatures, Role::Echo)?;
    if let Some(echo) = echo.filter(|echo| (echo.floor, echo.place) != (1, Place::Floor)) {
        return Err(format!(
            "creature {:?}: role {:?} is for a species of the first floor (place \"floor\")",
            echo.key(),
            Role::Echo.written()
        ));
    }
    Ok(())
}

/// The catalog `file` writes, resolving creature skills against `skills` and their nests against
/// `plans`.
pub(crate) fn parse(
    file: CatalogFile,
    skills: &crate::skills_catalog::SkillCatalog,
    plans: &Plans,
    recipes: &crate::recipes::Recipes,
    metals: &crate::metals::Metals,
) -> Result<Catalog, String> {
    let grade = file
        .magic_stone
        .grade
        .filter(|grade| (GRADE_HIGHEST..=GRADE_LOWEST).contains(grade))
        .ok_or("magic_stone: a grade of 1 to 10")?;
    let magic_stone = (file.magic_stone.into_type()?, grade);

    let essences = file
        .essences
        .into_iter()
        .map(EssenceFile::into_kind)
        .collect::<Result<Vec<_>, _>>()?;
    unique(essences.iter().map(|kind| kind.id.as_str()), "essence")?;

    let item_types = file
        .item_types
        .into_iter()
        .map(|item| {
            let floor = item.floor;
            let item = item.into_type()?;
            match floor {
                Some(1 | 2) => Ok(item),
                _ => Err(format!("item {:?}: floor 1 or 2", item.item_type)),
            }
        })
        .collect::<Result<Vec<_>, String>>()?;

    let creatures = file
        .creatures
        .into_iter()
        .map(|entry| entry.into_creature(skills, plans))
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = BTreeSet::new();
    for creature in &creatures {
        let name = creature.key();
        // Every rule knows a species by its key.
        if !seen.insert(name) {
            return Err(format!("creature {name:?}: twice"));
        }
        if let Some(essence) = &creature.essence
            && !essences.iter().any(|kind| &kind.id == essence)
        {
            return Err(format!("creature {name:?}: no essence {essence:?}"));
        }
        for line in creature.loot() {
            let known = line.item_type == magic_stone.0.item_type
                || item_types.iter().any(|t| t.item_type == line.item_type)
                || crate::metal_tiers::material_builtin_type(recipes, metals, &line.item_type)
                    .is_some()
                || crate::harvest::builtin_type(&line.item_type).is_some();
            if !known {
                return Err(format!(
                    "creature {name:?}: loot {:?} is no item the shard knows",
                    line.item_type
                ));
            }
        }
    }
    let citadel: usize = creatures
        .iter()
        .filter(|creature| creature.place == Place::Citadel)
        .map(|creature| usize::from(creature.spawn.count))
        .sum();
    // Every creature of the citadel rises on the tick its rift opens.
    if citadel > MAX_SPAWNS_PER_TICK {
        return Err(format!(
            "the citadel holds {citadel} creatures, more than the {MAX_SPAWNS_PER_TICK} that rise \
             in a tick"
        ));
    }
    check_roles(&creatures)?;

    let artifacts = file
        .artifacts
        .into_iter()
        .map(|artifact| {
            if !creatures
                .iter()
                .any(|c| c.floor == artifact.floor && c.key() == artifact.drops_from)
            {
                return Err(format!(
                    "artifact {:?}: no {:?} on floor {}",
                    artifact.item_type, artifact.drops_from, artifact.floor
                ));
            }
            if !(1..=CHANCE_BASIS_POINTS).contains(&artifact.chance) {
                return Err(format!(
                    "artifact {:?}: a chance of 1 to {CHANCE_BASIS_POINTS}",
                    artifact.item_type
                ));
            }
            let item = ItemFile {
                item_type: artifact.item_type,
                name: artifact.name,
                graphic: artifact.graphic,
                hue: artifact.hue,
                weight: artifact.weight,
                grade: None,
                floor: None,
                _pt: None,
                _provisional: false,
                _decided: Vec::new(),
            }
            .into_type()?;
            Ok(Artifact {
                item,
                floor: artifact.floor,
                drops_from: artifact.drops_from,
                chance: artifact.chance,
                effect: artifact.effect,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    unique(
        std::iter::once(magic_stone.0.item_type.as_str())
            .chain(item_types.iter().map(|t| t.item_type.as_str()))
            .chain(artifacts.iter().map(|a| a.item.item_type.as_str())),
        "item",
    )?;
    Ok(Catalog {
        magic_stone,
        essences,
        creatures,
        item_types,
        artifacts,
    })
}

/// Fails on the first name `names` holds twice.
fn unique<'a>(names: impl Iterator<Item = &'a str>, what: &str) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(format!("{what} {name:?}: twice"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(source: &str) -> Result<Catalog, String> {
        let crate::Content {
            skills,
            plans,
            recipes,
            metals,
            ..
        } = crate::Content::test_embedded();
        parse(read(source)?, skills, plans, recipes, metals)
    }

    #[test]
    fn the_catalog_parses() {
        let catalog = parsed(SOURCE).unwrap_or_else(|why| panic!("{why}"));
        assert!(catalog.creatures_of(1, Place::Floor).count() >= 1);
        assert!(catalog.creatures_of(2, Place::Floor).count() >= 1);
        assert!(!catalog.artifacts.is_empty());
        assert!(!catalog.item_types.is_empty());
        assert_eq!(catalog.magic_stone.0.item_type, crate::floor1::MAGIC_STONE);
    }

    #[test]
    fn every_creature_essence_and_part_is_named_once_and_known() {
        let catalog = &crate::Content::test_embedded().catalog;
        for creature in &catalog.creatures {
            if let Some(essence) = &creature.essence {
                assert!(catalog.essence(essence).is_some(), "{essence}");
            }
        }
        // Every essence belongs to some creature: none is listed for nothing.
        for kind in &catalog.essences {
            assert!(
                catalog
                    .creatures
                    .iter()
                    .any(|c| c.essence.as_deref() == Some(kind.id.as_str())),
                "{} is no creature's",
                kind.id
            );
        }
        // Every monster part drops from some creature of its floor.
        for part in &catalog.item_types {
            assert!(
                catalog
                    .creatures
                    .iter()
                    .flat_map(|c| &c.spawn.loot)
                    .any(|line| line.item_type == part.item_type),
                "{} drops from nobody",
                part.item_type
            );
        }
    }

    #[test]
    fn a_broken_catalog_says_what_is_wrong() {
        let base = |extra: &str| {
            format!(
                "schema = 1\n[magic_stone]\ntype = \"MagicStone\"\nname = \"magic stone\"\n\
                 graphic = 1\ngrade = 9\n[[essences]]\nid = \"G\"\ncolor = \"red\"\ngrade = 7\n\
                 passive = 1\nactives = [1]\nsoul_cost = 1\n[[creatures]]\nfloor = 1\n\
                 place = \"citadel\"\nrole = \"rift_guardian\"\nkey = \"g\"\nname = \"g\"\nbody = 1\n\
                 range = 1\ncount = 1\nessence = \"G\"\n{extra}"
            )
        };
        assert_eq!(parsed(&base("")).err(), None);
        let wrong = [
            ("schema = 2", "schema"),
            (
                "[[essences]]\nid = \"E\"\ncolor = \"pink\"\ngrade = 9\npassive = 1\n\
                 actives = [1]\nsoul_cost = 1",
                "unknown color",
            ),
            (
                "[[essences]]\nid = \"E\"\ncolor = \"red\"\ngrade = 11\npassive = 1\n\
                 actives = [1]\nsoul_cost = 1",
                "grade 11",
            ),
            (
                "[[creatures]]\nfloor = 3\nplace = \"floor\"\nkey = \"a\"\nname = \"a\"\nbody = 1\n\
                 range = 1\ncount = 1",
                "floor 3",
            ),
            (
                "[[creatures]]\nfloor = 2\nplace = \"citadel\"\nkey = \"a\"\nname = \"a\"\nbody = 1\n\
                 range = 1\ncount = 1",
                "citadel",
            ),
            (
                "[[creatures]]\nfloor = 1\nplace = \"floor\"\nkey = \"a\"\nname = \"a\"\nbody = 1\n\
                 nest = \"goblin_pack\"\ncount = 1\nessence = \"Nope\"",
                "no essence",
            ),
            (
                "[[creatures]]\nfloor = 1\nplace = \"floor\"\nkey = \"a\"\nname = \"a\"\nbody = 1\n\
                 nest = \"goblin_pack\"\ncount = 1\nloot = [{ type = \"Nothing\" }]",
                "no item",
            ),
            (
                "[[creatures]]\nfloor = 1\nplace = \"floor\"\nkey = \"a\"\nname = \"a\"\nbody = 1\n\
                 nest = \"dragon_roost\"\ncount = 1",
                "a nest of the floor's plan",
            ),
            (
                "[[creatures]]\nfloor = 1\nplace = \"citadel\"\nkey = \"a\"\nname = \"a\"\nbody = 1\n\
                 range = 1\ncount = 8",
                "citadel holds 9",
            ),
            (
                "[[creatures]]\nfloor = 1\nplace = \"floor\"\nkey = \"a\"\nname = \"a\"\nbody = 1\n\
                 nest = \"goblin_pack\"\ncount = 1\n[[artifacts]]\ntype = \"A\"\nname = \"a\"\n\
                 graphic = 1\nfloor = 2\ndrops_from = \"a\"\nchance = 1\neffect = \"\"",
                "no \"a\" on floor 2",
            ),
            (
                "[[item_types]]\ntype = \"MagicStone\"\nname = \"x\"\ngraphic = 1\nfloor = 1",
                "twice",
            ),
        ];
        for (extra, says) in wrong {
            let why = parsed(&base(extra)).err().unwrap_or_default();
            assert!(why.contains(says), "{extra:?} gave {why:?}");
        }
    }
}
