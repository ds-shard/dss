//! Thin CLI entrypoint for the `notatree-uo` Ultima Online shard server.
//!
//! Settings are layered: built-in defaults, then a TOML config file, then CLI flags.
//! The config file is `--config <file>` or, when present, `uo-server.toml` in the working
//! directory (see `uo-server.example.toml`). Relative paths in it resolve against its directory.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, BufRead};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::Deserialize;

mod defaults;
mod export;
use defaults::default_creatures;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use uo_net::NetConfig;
use uo_types::{ClientVersion, Facet, Layer, Point3D, SKILL_CAP, skill_id, skill_ids};
use uo_world::{
    Branch, CreatureSpawn, CreatureStats, DamageRange, GuardedArea, ItemPlacement, ItemType, Loot,
    MAX_WARES, MetricsLine, NpcRole, NpcSpawn, Purchase, Retention, Season, SeedAccount,
    ShardConfig, ShardMetrics, SkyConfig, Stats, Temper, TimelineStart, Ware, WornLook,
    add_account, branches, default_outfit, is_shards_own_type, is_valid_prefab_name, lay_map_edits,
    open_client_data, open_rafdonia, replay_op_log, replay_op_log_from, reset_password,
    spawn_shard, world_at_tick,
};

const DEFAULT_IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_PORT: u16 = 2593;
const DEFAULT_SHARD_NAME: &str = "NotATree UO";
const DEFAULT_CONFIG_FILE: &str = "uo-server.toml";
/// Environment variable naming a file the shard's measurements are appended to, one JSON line
/// a second (RFC-0022). An environment variable, not a flag: an older binary run by the
/// performance pipeline ignores it instead of refusing to start.
const METRICS_FILE_ENV: &str = "UO_METRICS_FILE";

/// Shortest stretch `labyrinth_hurry` may ask for: two seconds.
const MIN_HURRY_TICKS: u16 = 40;

/// Contents of the TOML config file; every key is optional.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    name: Option<String>,
    ip: Option<IpAddr>,
    port: Option<u16>,
    data_dir: Option<PathBuf>,
    db_path: Option<PathBuf>,
    /// Grow the island of Rafdonia from this seed as facet 0 (RFC-0033 §1), on the tile data
    /// of `data_dir`.
    rafdonia_seed: Option<u64>,
    /// World project of GUO's editor whose map edits are laid over the land.
    map_edits: Option<PathBuf>,
    /// Days of whole op-log history to keep; older history keeps one world per day.
    history_days: Option<u16>,
    /// Whether a login with an unknown account name creates the account (default `true`).
    auto_create_accounts: Option<bool>,
    /// `[[creatures]]` spawn rules (RFC-0019); without the key a shard gets
    /// [`default_creatures`], and `creatures = []` keeps the world empty.
    creatures: Option<Vec<CreatureFile>>,
    /// `creatures`, checked by [`FileConfig::parse`]; `None` when the key is absent.
    #[serde(skip)]
    creature_spawns: Option<Vec<CreatureSpawn>>,
    /// `[[guarded]]` areas (RFC-0027); without the key a shard guards Britain
    /// ([`GuardedArea::britain`]), and `guarded = []` guards nowhere.
    guarded: Option<Vec<GuardedFile>>,
    /// `guarded`, checked by [`FileConfig::parse`]; `None` when the key is absent.
    #[serde(skip)]
    guarded_areas: Option<Vec<GuardedArea>>,
    /// `[[item_types]]` (RFC-0021).
    #[serde(default)]
    item_types: Vec<ItemTypeFile>,
    /// `[[items]]` placement rules (RFC-0021).
    #[serde(default)]
    items: Vec<ItemFile>,
    /// `item_types` and `items`, checked by [`FileConfig::parse`].
    #[serde(skip)]
    ground_items: GroundItems,
    /// `[[npcs]]`: people the shard keeps at their posts (RFC-0026).
    #[serde(default)]
    npcs: Vec<NpcFile>,
    /// `npcs`, checked by [`FileConfig::parse`].
    #[serde(skip)]
    npc_spawns: Vec<NpcSpawn>,
    /// `[test]`: makes this a test shard (notatree-cuo RFC-0002 §4).
    test: Option<TestFile>,
    /// The season every facet shows (RFC-0024 §2): `"summer"` by default.
    season: Option<String>,
    /// A light level kept at every hour instead of day and night, `0` (day) to `31`.
    light: Option<u8>,
    /// Whether rain and snow fall (RFC-0024 §3): yes unless `false`.
    weather: Option<bool>,
    /// `season` and `light`, checked by [`FileConfig::parse`].
    #[serde(skip)]
    sky: SkyConfig,
    /// Whether the tester's box lies by the birth tile ([`uo_world::TESTER_BOX_POS`]): yes
    /// unless `false`, except on a `[test]` shard.
    tester_box: Option<bool>,
    /// Whether clients are sent the land their own map files have otherwise
    /// ([`ShardConfig::live_map`]): unless said, when the shard grows or edits any.
    live_map: Option<bool>,
    /// A test aid: plays the Labyrinth's plaza at the birth tile, on any land, and cuts each
    /// stretch of its timetable to this many ticks ([`ShardConfig::labyrinth_hurry`]).
    labyrinth_hurry: Option<u16>,
}

/// The `[test]` table: a test shard for automated testers. It binds only to loopback, starts
/// on a fresh database, logs in only the listed accounts and keeps its whole op-log, so the
/// run can be replayed from its boot checkpoint with `--replay-from 0`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestFile {
    /// `[[test.accounts]]`: accounts, and their characters, made at boot.
    #[serde(default)]
    accounts: Vec<TestAccountFile>,
}

/// One `[[test.accounts]]` table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestAccountFile {
    name: String,
    password: String,
    #[serde(default)]
    characters: Vec<String>,
}

/// The checked `[[item_types]]` and `[[items]]` of a config file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct GroundItems {
    types: Vec<ItemType>,
    placements: Vec<ItemPlacement>,
}

/// One `[[item_types]]` table: what every item of a type shares (RFC-0021).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemTypeFile {
    /// Type name placements use: ASCII letters, digits or `_`, starting with a letter.
    #[serde(rename = "type")]
    item_type: String,
    name: String,
    graphic: u16,
    #[serde(default)]
    hue: u16,
    #[serde(default)]
    weight: u16,
}

impl ItemTypeFile {
    fn into_type(self) -> Result<ItemType, String> {
        if !is_valid_prefab_name(&self.item_type) {
            return Err(format!(
                "item_types {:?}: a type is 1 to 64 ASCII letters, digits or _, starting with a letter",
                self.item_type
            ));
        }
        if is_shards_own_type(&self.item_type) {
            return Err(format!(
                "item_types {:?}: the shard defines this type itself, with what no table can \
                 give",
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

/// One `[[items]]` table: keep an item of a type lying on a tile (RFC-0021).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    #[serde(rename = "type")]
    item_type: String,
    /// Map id (`0` Felucca to `5` Ter Mur).
    #[serde(default)]
    facet: u8,
    x: u16,
    y: u16,
    /// Used as is on a flat world; with terrain the item's Z is snapped to its tile.
    #[serde(default)]
    z: i8,
    #[serde(default = "one")]
    amount: u16,
    /// Hue of this item when it differs from its type's.
    #[serde(default)]
    hue: Option<u16>,
}

const fn one() -> u16 {
    1
}

impl ItemFile {
    fn into_placement(self, types: &[ItemType]) -> Result<ItemPlacement, String> {
        let what = format!("items {:?} at ({}, {})", self.item_type, self.x, self.y);
        if !types.iter().any(|t| t.item_type == self.item_type) {
            return Err(format!("{what}: no [[item_types]] table defines this type"));
        }
        let facet = Facet::from_id(self.facet)
            .ok_or_else(|| format!("{what}: unknown facet {}", self.facet))?;
        let (width, height) = facet.dimensions();
        if self.x >= width || self.y >= height {
            return Err(format!("{what}: off the {facet:?} map"));
        }
        if self.amount == 0 {
            return Err(format!("{what}: amount must be at least 1"));
        }
        Ok(ItemPlacement {
            item_type: self.item_type,
            facet,
            at: Point3D::new(self.x, self.y, self.z),
            amount: self.amount,
            hue: self.hue,
        })
    }
}

impl GroundItems {
    fn parse(types: Vec<ItemTypeFile>, items: Vec<ItemFile>) -> Result<Self, String> {
        let types = types
            .into_iter()
            .map(ItemTypeFile::into_type)
            .collect::<Result<Vec<_>, _>>()?;
        for (i, t) in types.iter().enumerate() {
            if types[..i]
                .iter()
                .any(|other| other.item_type == t.item_type)
            {
                return Err(format!("item_types {:?}: defined twice", t.item_type));
            }
        }
        let placements = items
            .into_iter()
            .map(|item| item.into_placement(&types))
            .collect::<Result<_, _>>()?;
        Ok(Self { types, placements })
    }
}

/// One `[[creatures]]` table: a spawn rule of creatures the shard plays by itself.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreatureFile {
    name: String,
    body: u16,
    #[serde(default)]
    hue: u16,
    /// Map id (`0` Felucca to `5` Ter Mur).
    #[serde(default)]
    facet: u8,
    x: u16,
    y: u16,
    /// Used as is on a flat world; with terrain each creature's Z is snapped to its tile.
    #[serde(default)]
    z: i8,
    range: u8,
    count: u16,
    /// `"calm"` (the default), `"timid"` (runs from players, RFC-0020) or `"aggressive"`
    /// (attacks a player who comes near, RFC-0020 §5).
    #[serde(default)]
    temper: Option<String>,
    /// Hits each one is born with and its max (RFC-0023 §11). Defaults to its Strength.
    #[serde(default)]
    hits: Option<u16>,
    /// Strength, Dexterity and Intelligence. Each defaults to 50. Stamina is as much as
    /// Dexterity and mana as much as Intelligence.
    #[serde(default, rename = "str")]
    str_val: Option<u16>,
    #[serde(default, rename = "dex")]
    dex_val: Option<u16>,
    #[serde(default, rename = "int")]
    int_val: Option<u16>,
    /// `[min, max]` hits a swing does before Tactics and Strength. Defaults to fists, `[1, 8]`.
    #[serde(default)]
    damage: Option<[u16; 2]>,
    /// Skill name to value in points, `{ wrestling = 7.5, tactics = 7.5 }`.
    #[serde(default)]
    skills: BTreeMap<String, f64>,
    /// What a corpse of one of them holds (RFC-0023 §8).
    #[serde(default)]
    loot: Vec<LootFile>,
    /// The poison its blows carry, `"lesser"`, `"regular"`, `"greater"`, `"deadly"` or
    /// `"lethal"`: half the blows that land poison the one struck (RFC-0029 §6).
    #[serde(default)]
    poison: Option<String>,
}

/// The poison levels a `[[creatures]]` table may name, from lesser (`0`) to lethal (`4`).
const POISON_LEVELS: [&str; 5] = ["lesser", "regular", "greater", "deadly", "lethal"];

/// One `[[guarded]]` table: a rectangle where guards answer a call (RFC-0027).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GuardedFile {
    name: String,
    /// Map id (`0` Felucca to `5` Ter Mur).
    #[serde(default)]
    facet: u8,
    x1: u16,
    y1: u16,
    /// Excluded.
    x2: u16,
    /// Excluded.
    y2: u16,
}

impl GuardedFile {
    fn into_area(self) -> Result<GuardedArea, String> {
        let facet = Facet::from_id(self.facet)
            .ok_or_else(|| format!("guarded {:?}: unknown facet {}", self.name, self.facet))?;
        let (width, height) = facet.dimensions();
        if self.x1 >= self.x2 || self.y1 >= self.y2 || self.x2 > width || self.y2 > height {
            return Err(format!(
                "guarded {:?}: ({}, {}) to ({}, {}) is not a rectangle on the {facet:?} map",
                self.name, self.x1, self.y1, self.x2, self.y2
            ));
        }
        Ok(GuardedArea {
            name: self.name,
            facet,
            x1: self.x1,
            y1: self.y1,
            x2: self.x2,
            y2: self.y2,
        })
    }
}

/// One line of a `[[creatures]]` table's `loot`: `{ type = "GoldCoin", min = 10, max = 25 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LootFile {
    /// An item type; `"GoldCoin"` is built in when the config does not define it.
    #[serde(rename = "type")]
    item_type: String,
    /// Chance in percent, `1` to `100` (the default).
    #[serde(default = "always")]
    chance: u8,
    /// Fewest units in the stack, at least `1` (the default).
    #[serde(default = "one")]
    min: u16,
    /// Most units in the stack, at least `min` (the default).
    max: Option<u16>,
}

const fn always() -> u8 {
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
    fn into_spawn(self) -> Result<CreatureSpawn, String> {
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
        let stats = self.stats()?;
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
    fn stats(&self) -> Result<Option<CreatureStats>, String> {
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
            let skill = match uo_world::skills_catalog::SkillCatalog::embedded().by_slug(name) {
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
                warn!(creatures = %self.name, skill = %name, "classic skill with no catalog skill left out");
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

/// One `[[npcs]]` table: a person the shard keeps at its post (RFC-0026).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NpcFile {
    name: String,
    /// Shown after the name; defaults to the role's (`"the banker"`).
    title: Option<String>,
    /// `"banker"`, `"vendor"`, or none for a townsperson who only stands around.
    role: Option<String>,
    /// `0x0190` a man (the default), `0x0191` a woman.
    #[serde(default = "man")]
    body: u16,
    /// Skin hue (default `0x83EA`, a light skin).
    #[serde(default = "light_skin")]
    hue: u16,
    /// Map id (`0` Felucca to `5` Ter Mur).
    #[serde(default)]
    facet: u8,
    x: u16,
    y: u16,
    /// Used as is on a flat world; with terrain it is snapped to the tile.
    #[serde(default)]
    z: i8,
    /// How far from its post it wanders, in tiles (default `2`).
    #[serde(default = "two")]
    range: u8,
    /// What it wears; without it, hair, a shirt, pants or a skirt and shoes.
    outfit: Option<Vec<WornFile>>,
    /// What a vendor sells: `[[npcs.sells]]`.
    #[serde(default)]
    sells: Vec<WareFile>,
    /// What a vendor buys from players: `[[npcs.buys]]`.
    #[serde(default)]
    buys: Vec<PurchaseFile>,
}

/// One item type a vendor buys: `{ item_type = "Torch", price = 4 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PurchaseFile {
    /// An `[[item_types]]` name.
    item_type: String,
    /// Gold for one unit (at least 1).
    price: u16,
}

/// One ware of a vendor: `{ item_type = "Torch", price = 8, stock = 20 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WareFile {
    /// An `[[item_types]]` name.
    item_type: String,
    /// Gold for one unit.
    price: u32,
    /// Units after a restock (default `20`).
    #[serde(default = "twenty")]
    stock: u16,
}

const fn twenty() -> u16 {
    20
}

/// One item of an `[[npcs]]` outfit: `{ layer = 5, graphic = 0x1F03, hue = 0 }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WornFile {
    /// Wire layer (`0x05` shirt, `0x04` pants, `0x16` robe...).
    layer: u8,
    graphic: u16,
    #[serde(default)]
    hue: u16,
}

const fn man() -> u16 {
    0x0190
}

const fn light_skin() -> u16 {
    0x83EA
}

const fn two() -> u8 {
    2
}

impl NpcFile {
    fn into_spawn(self) -> Result<NpcSpawn, String> {
        let facet = Facet::from_id(self.facet)
            .ok_or_else(|| format!("npcs {:?}: unknown facet {}", self.name, self.facet))?;
        let (width, height) = facet.dimensions();
        if self.x >= width || self.y >= height {
            return Err(format!(
                "npcs {:?}: post ({}, {}) is off the {facet:?} map",
                self.name, self.x, self.y
            ));
        }
        let role = self
            .role
            .as_deref()
            .map(|name| {
                NpcRole::parse(name).ok_or_else(|| {
                    let known: Vec<_> = NpcRole::ALL.iter().map(|role| role.as_str()).collect();
                    let known = known.join(", ");
                    format!("npcs {:?}: unknown role {name:?} ({known})", self.name)
                })
            })
            .transpose()?;
        let outfit = match self.outfit {
            None => default_outfit(self.body),
            Some(worn) => worn
                .into_iter()
                .map(|w| {
                    Layer::from_wire(w.layer)
                        .filter(|layer| {
                            !matches!(
                                layer,
                                Layer::ShopBuy | Layer::ShopResale | Layer::ShopSell | Layer::Bank
                            )
                        })
                        .map(|layer| WornLook {
                            layer,
                            graphic: w.graphic,
                            hue: w.hue,
                        })
                        .ok_or_else(|| format!("npcs {:?}: unknown layer {}", self.name, w.layer))
                })
                .collect::<Result<_, _>>()?,
        };
        if role == Some(NpcRole::Vendor) && self.sells.is_empty() && self.buys.is_empty() {
            return Err(format!(
                "npcs {:?}: a vendor neither sells nor buys",
                self.name
            ));
        }
        if role != Some(NpcRole::Vendor) && !(self.sells.is_empty() && self.buys.is_empty()) {
            return Err(format!("npcs {:?}: only a vendor sells or buys", self.name));
        }
        if self.sells.len() > MAX_WARES || self.buys.len() > MAX_WARES {
            return Err(format!(
                "npcs {:?}: sells {} wares and buys {}, at most {MAX_WARES} each",
                self.name,
                self.sells.len(),
                self.buys.len()
            ));
        }
        let buys = self
            .buys
            .into_iter()
            .map(|purchase| {
                if !is_valid_prefab_name(&purchase.item_type) {
                    return Err(format!(
                        "npcs {:?}: bad item type {:?}",
                        self.name, purchase.item_type
                    ));
                }
                if purchase.price == 0 {
                    return Err(format!(
                        "npcs {:?}: buys {} for nothing",
                        self.name, purchase.item_type
                    ));
                }
                Ok(Purchase {
                    item_type: purchase.item_type,
                    price: purchase.price,
                })
            })
            .collect::<Result<_, _>>()?;
        let sells = self
            .sells
            .into_iter()
            .map(|ware| {
                if !is_valid_prefab_name(&ware.item_type) {
                    return Err(format!(
                        "npcs {:?}: bad item type {:?}",
                        self.name, ware.item_type
                    ));
                }
                if ware.stock == 0 {
                    return Err(format!(
                        "npcs {:?}: {} has no stock",
                        self.name, ware.item_type
                    ));
                }
                Ok(Ware {
                    item_type: ware.item_type,
                    price: ware.price,
                    stock: ware.stock,
                })
            })
            .collect::<Result<_, _>>()?;
        let title = self.title.or_else(|| role.map(|r| r.title().to_string()));
        let name = match title {
            Some(title) if !title.is_empty() => format!("{} {title}", self.name),
            _ => self.name,
        };
        Ok(NpcSpawn {
            name,
            role,
            body: self.body,
            hue: self.hue,
            facet,
            home: Point3D::new(self.x, self.y, self.z),
            range: self.range,
            outfit,
            sells,
            buys,
        })
    }
}

impl FileConfig {
    fn parse(text: &str, base_dir: &Path) -> Result<Self, String> {
        let mut cfg: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        cfg.data_dir = cfg.data_dir.map(|p| base_dir.join(p));
        cfg.map_edits = cfg.map_edits.map(|p| base_dir.join(p));
        cfg.db_path = cfg.db_path.map(|p| base_dir.join(p));
        cfg.creature_spawns = cfg
            .creatures
            .take()
            .map(|rules| {
                rules
                    .into_iter()
                    .map(CreatureFile::into_spawn)
                    .collect::<Result<_, _>>()
            })
            .transpose()?;
        cfg.guarded_areas = cfg
            .guarded
            .take()
            .map(|areas| {
                areas
                    .into_iter()
                    .map(GuardedFile::into_area)
                    .collect::<Result<_, _>>()
            })
            .transpose()?;
        cfg.npc_spawns = std::mem::take(&mut cfg.npcs)
            .into_iter()
            .map(NpcFile::into_spawn)
            .collect::<Result<_, _>>()?;
        cfg.ground_items = GroundItems::parse(
            std::mem::take(&mut cfg.item_types),
            std::mem::take(&mut cfg.items),
        )?;
        cfg.sky = SkyConfig {
            season: match cfg.season.as_deref() {
                None => Season::default(),
                Some(name) => Season::parse(name).ok_or_else(|| {
                    format!(
                        "season {name:?}: one of \"spring\", \"summer\", \"fall\", \"winter\" or \"desolation\""
                    )
                })?,
            },
            fixed_light: match cfg.light {
                Some(level) if level > 31 => {
                    return Err(format!("light {level}: from 0 (day) to 31 (darkest)"));
                }
                level => level,
            },
            weather: cfg.weather.unwrap_or(true),
        };
        if let Some(ticks) = cfg.labyrinth_hurry
            && ticks < MIN_HURRY_TICKS
        {
            return Err(format!(
                "labyrinth_hurry {ticks}: at least {MIN_HURRY_TICKS} ticks, so the first floor's creatures have time to rise"
            ));
        }
        Ok(cfg)
    }

    fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
        Self::parse(&text, base_dir).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Flags given on the command line; `None` means "not given".
#[derive(Debug, Default)]
struct CliArgs {
    config: Option<PathBuf>,
    bind: Option<SocketAddr>,
    ip: Option<IpAddr>,
    port: Option<u16>,
    name: Option<String>,
    data_dir: Option<PathBuf>,
    db_path: Option<PathBuf>,
    rafdonia_seed: Option<u64>,
    map_edits: Option<PathBuf>,
    flat: bool,
    replay: bool,
    replay_from: Option<u64>,
    at_tick: Option<u64>,
    branches: bool,
    branch: Option<u64>,
    rewind_to: Option<u64>,
    account: Option<AccountAction>,
    export_maps: Option<PathBuf>,
    show_help: bool,
}

/// An account change made with the shard stopped; the password is read from stdin.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AccountAction {
    /// `--add-account <name>`.
    Add(String),
    /// `--reset-password <name>`.
    ResetPassword(String),
}

/// Fully resolved settings the shard boots with.
#[derive(Debug, PartialEq)]
struct CliOptions {
    bind_addr: SocketAddr,
    shard_name: String,
    data_dir: Option<PathBuf>,
    db_path: Option<PathBuf>,
    /// The seed of Rafdonia, when it is facet 0 (RFC-0033 §1).
    rafdonia_seed: Option<u64>,
    /// World project of GUO's editor whose map edits are laid over the land.
    map_edits: Option<PathBuf>,
    /// Replay the op-log of `db_path` and exit instead of serving.
    replay: bool,
    /// Like `replay`, from the checkpoint at or before this tick, and check the world it ends
    /// with against the newest save.
    replay_from: Option<u64>,
    /// Rebuild the world of `db_path` at this tick, print it and exit instead of serving.
    at_tick: Option<u64>,
    /// List the timeline branches of `db_path` and exit instead of serving.
    branches: bool,
    /// Timeline branch to boot on, and tick to rewind to first.
    timeline: TimelineStart,
    /// How much op-log history the shard keeps.
    history_retention: Retention,
    /// Whether a login with an unknown account name creates the account.
    auto_create_accounts: bool,
    /// Change an account in `db_path` and exit instead of serving.
    account: Option<AccountAction>,
    /// Write the client map files of the facets the shard grows into this folder and exit
    /// instead of serving.
    export_maps: Option<PathBuf>,
    /// Creature spawn rules (RFC-0019).
    creatures: Vec<CreatureSpawn>,
    /// Item types and ground item placements (RFC-0021).
    ground_items: GroundItems,
    /// Where guards answer a call (RFC-0027).
    guarded: Vec<GuardedArea>,
    /// People at their posts (RFC-0026).
    npcs: Vec<NpcSpawn>,
    /// The accounts of `[test]`, when the config makes this a test shard.
    test_accounts: Option<Vec<SeedAccount>>,
    /// The season and light (RFC-0024 §2).
    sky: SkyConfig,
    /// Whether the tester's box lies by the birth tile.
    tester_box: bool,
    /// Whether clients are sent the land around their player.
    live_map: bool,
    /// Most ticks each stretch of the Labyrinth's timetable lasts, a test aid.
    labyrinth_hurry: Option<u16>,
}

fn parse_args<I>(args: I) -> Result<CliArgs, String>
where
    I: IntoIterator<Item = String>,
{
    let mut cli = CliArgs::default();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let mut value = |what: &str| {
            inline
                .clone()
                .or_else(|| iter.next())
                .ok_or_else(|| format!("missing value for {flag} <{what}>"))
        };
        match flag.as_str() {
            "-h" | "--help" => cli.show_help = true,
            "--flat" => cli.flat = true,
            "--replay" => cli.replay = true,
            "--branches" => cli.branches = true,
            "-c" | "--config" => cli.config = Some(PathBuf::from(value("file")?)),
            "-b" | "--bind" => {
                let raw = value("ip:port")?;
                cli.bind = Some(
                    raw.parse()
                        .map_err(|e| format!("invalid --bind address '{raw}': {e}"))?,
                );
            }
            "--ip" => {
                let raw = value("ip")?;
                cli.ip = Some(
                    raw.parse()
                        .map_err(|e| format!("invalid --ip '{raw}': {e}"))?,
                );
            }
            "--port" => {
                let raw = value("port")?;
                cli.port = Some(
                    raw.parse()
                        .map_err(|e| format!("invalid --port '{raw}': {e}"))?,
                );
            }
            "--name" => cli.name = Some(value("shard-name")?),
            "--data-dir" => cli.data_dir = Some(PathBuf::from(value("path")?)),
            "--db-path" => cli.db_path = Some(PathBuf::from(value("file")?)),
            "--rafdonia" => cli.rafdonia_seed = Some(number(&flag, &value("seed")?)?),
            "--map-edits" => cli.map_edits = Some(PathBuf::from(value("dir")?)),
            "--at-tick" => cli.at_tick = Some(number(&flag, &value("tick")?)?),
            "--replay-from" => cli.replay_from = Some(number(&flag, &value("tick")?)?),
            "--branch" => cli.branch = Some(number(&flag, &value("id")?)?),
            "--rewind-to" => cli.rewind_to = Some(number(&flag, &value("tick")?)?),
            "--export-maps" => cli.export_maps = Some(PathBuf::from(value("dir")?)),
            "--add-account" => {
                cli.account = Some(AccountAction::Add(value("name")?));
            }
            "--reset-password" => {
                cli.account = Some(AccountAction::ResetPassword(value("name")?));
            }
            other => {
                return Err(format!(
                    "unknown argument '{other}'. Run with --help for usage."
                ));
            }
        }
    }
    if let Some(action) = &cli.account {
        let flag = match action {
            AccountAction::Add(_) => "--add-account",
            AccountAction::ResetPassword(_) => "--reset-password",
        };
        let other = [
            cli.replay.then_some("--replay"),
            cli.replay_from.map(|_| "--replay-from"),
            cli.at_tick.map(|_| "--at-tick"),
            cli.branches.then_some("--branches"),
            cli.branch.map(|_| "--branch"),
            cli.rewind_to.map(|_| "--rewind-to"),
            cli.export_maps.as_ref().map(|_| "--export-maps"),
        ]
        .into_iter()
        .flatten()
        .next();
        if let Some(other) = other {
            return Err(format!("{flag} cannot be used with {other}"));
        }
    }
    // The modes that do one thing and exit instead of booting the shard.
    let one_shots: Vec<&str> = [
        cli.replay.then_some("--replay"),
        cli.replay_from.map(|_| "--replay-from"),
        cli.at_tick.map(|_| "--at-tick"),
        cli.branches.then_some("--branches"),
        cli.export_maps.as_ref().map(|_| "--export-maps"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let [first, second, ..] = one_shots[..] {
        return Err(format!("{first} and {second} cannot be used together"));
    }
    let boot_flag = cli
        .branch
        .map(|_| "--branch")
        .or(cli.rewind_to.map(|_| "--rewind-to"));
    if let (Some(one_shot), Some(boot_flag)) = (one_shots.first(), boot_flag) {
        return Err(format!(
            "{boot_flag} chooses where the shard boots and cannot be used with {one_shot}, \
             which exits without booting it"
        ));
    }
    Ok(cli)
}

fn number(flag: &str, raw: &str) -> Result<u64, String> {
    raw.parse()
        .map_err(|e| format!("invalid {flag} '{raw}': {e}"))
}

/// Layers CLI flags over the config file over built-in defaults.
fn resolve(cli: CliArgs, file: FileConfig) -> CliOptions {
    let ip = cli.ip.or(file.ip).unwrap_or(DEFAULT_IP);
    let port = cli.port.or(file.port).unwrap_or(DEFAULT_PORT);
    let data_dir = if cli.flat {
        None
    } else {
        cli.data_dir.or(file.data_dir)
    };
    // Without the client data there is no land for these to go with.
    let (file_seed, file_edits) = if cli.flat {
        (None, None)
    } else {
        (file.rafdonia_seed, file.map_edits)
    };
    let rafdonia_seed = cli.rafdonia_seed.or(file_seed);
    let rafdonia = rafdonia_seed.is_some();
    let map_edits = cli.map_edits.or(file_edits);
    CliOptions {
        bind_addr: cli.bind.unwrap_or(SocketAddr::new(ip, port)),
        shard_name: cli
            .name
            .or(file.name)
            .unwrap_or_else(|| DEFAULT_SHARD_NAME.to_string()),
        data_dir,
        db_path: cli.db_path.or(file.db_path),
        rafdonia_seed,
        // Clients have every other land in their own files.
        live_map: file.live_map.unwrap_or(rafdonia || map_edits.is_some()),
        map_edits,
        replay: cli.replay,
        replay_from: cli.replay_from,
        at_tick: cli.at_tick,
        branches: cli.branches,
        timeline: TimelineStart {
            branch: cli.branch,
            rewind_to: cli.rewind_to,
        },
        history_retention: match file.history_days {
            Some(days) => Retention {
                full: Duration::from_secs(u64::from(days) * 24 * 60 * 60),
                ..Retention::WEEK_THEN_DAILY
            },
            None => Retention::WEEK_THEN_DAILY,
        },
        auto_create_accounts: file.auto_create_accounts.unwrap_or(true),
        account: cli.account,
        export_maps: cli.export_maps,
        // A test shard starts empty unless it asks for creatures, so testers see only theirs;
        // so does Rafdonia, where the built-in creatures' Britain is open sea.
        creatures: file.creature_spawns.unwrap_or_else(|| {
            if file.test.is_some() || rafdonia {
                Vec::new()
            } else {
                default_creatures()
            }
        }),
        ground_items: file.ground_items,
        // A test shard guards nowhere unless it asks, like its creatures, and nor does Rafdonia.
        guarded: file.guarded_areas.unwrap_or_else(|| {
            if file.test.is_some() || rafdonia {
                Vec::new()
            } else {
                GuardedArea::britain()
            }
        }),
        npcs: file.npc_spawns,
        sky: file.sky,
        // A test shard lays no box unless it asks, like its creatures.
        tester_box: file.tester_box.unwrap_or(file.test.is_none()),
        labyrinth_hurry: file.labyrinth_hurry,
        test_accounts: file.test.map(|test| {
            test.accounts
                .into_iter()
                .map(|account| SeedAccount {
                    name: account.name,
                    password: account.password,
                    characters: account.characters,
                })
                .collect()
        }),
    }
}

/// Makes `config` a test shard: loopback only, a fresh database (a new temporary one when none
/// is given), only the listed accounts, and the whole op-log kept. Returns the database path.
fn make_test_shard(
    config: &mut ShardConfig,
    accounts: Vec<SeedAccount>,
) -> Result<PathBuf, String> {
    let ip = config.net.bind_addr.ip();
    if !ip.is_loopback() {
        return Err(format!(
            "a test shard binds only to a loopback address, not {ip}"
        ));
    }
    let db_path = match config.db_path.take() {
        Some(path) if path.exists() => {
            return Err(format!(
                "a test shard starts on a fresh database, and {} exists",
                path.display()
            ));
        }
        Some(path) => path,
        None => {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos());
            let dir = env::temp_dir().join(format!("notatree-test-{}-{stamp}", std::process::id()));
            fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            dir.join("world.db")
        }
    };
    config.db_path = Some(db_path.clone());
    config.auto_create_accounts = false;
    config.history_retention = None;
    config.seed_accounts = accounts;
    Ok(db_path)
}

/// Loads `--config`, or `uo-server.toml` from the working directory when it exists.
fn load_config(cli: &CliArgs) -> Result<(Option<PathBuf>, FileConfig), String> {
    let path = match &cli.config {
        Some(path) => path.clone(),
        None => {
            let path = PathBuf::from(DEFAULT_CONFIG_FILE);
            if !path.is_file() {
                return Ok((None, FileConfig::default()));
            }
            path
        }
    };
    let cfg = FileConfig::load(&path)?;
    Ok((Some(path), cfg))
}

fn print_usage() {
    println!("notatree-uo shard server");
    println!();
    println!("USAGE:");
    println!("    uo-server [OPTIONS]");
    println!();
    println!("Settings come from built-in defaults, then the config file, then these flags.");
    println!();
    println!("OPTIONS:");
    println!(
        "    -c, --config <file>       TOML config (default: ./{DEFAULT_CONFIG_FILE} if present)"
    );
    println!("        --ip <ip>             Address to bind (default: {DEFAULT_IP})");
    println!("        --port <port>         TCP port to bind (default: {DEFAULT_PORT})");
    println!("    -b, --bind <ip:port>      Shorthand for --ip and --port");
    println!("        --name <shard-name>   Shard display name (default: {DEFAULT_SHARD_NAME})");
    println!("        --data-dir <path>     UO client data dir (map0, statics0, tiledata);");
    println!("                              enables terrain Z and walkability (default: flat)");
    println!("        --flat                Run a flat world: ignore the data_dir of the config,");
    println!("                              and the land it sets on it");
    println!("        --rafdonia <seed>     Grow the island of Rafdonia from <seed> as facet 0");
    println!("                              and the Labyrinth's first floor as facet 1, on");
    println!("                              the tiledata and Ilshenar map of --data-dir");
    println!("        --map-edits <dir>     Lay the map edits of GUO's editor (a world project)");
    println!("                              over that land; clients need its --export-maps");
    println!("        --db-path <file>      SQLite world database: loaded at boot, autosaved,");
    println!("                              saved on shutdown (default: no persistence)");
    println!("        --replay              Re-run the commands logged in the database since its");
    println!("                              newest checkpoint and check that they cause the");
    println!("                              logged facts again, then exit (0 when they do).");
    println!("                              Reads the database only; safe beside a running shard");
    println!(
        "        --replay-from <tick>  Like --replay, from the checkpoint at or before <tick>"
    );
    println!("                              (0: the boot checkpoint of a fresh database), and");
    println!("                              also check that the replayed world equals the newest");
    println!("                              save. Must not cross a restart of the shard");
    println!(
        "        --at-tick <tick>      Rebuild the world in the database as it was at the end"
    );
    println!("                              of <tick> from its kept history, print a summary and");
    println!("                              exit. Reads the database only");
    println!("        --branches            List the timeline branches in the database and exit.");
    println!("                              Reads the database only");
    println!("        --branch <id>         Boot on this timeline branch, from its newest save");
    println!(
        "        --rewind-to <tick>    Boot from the world as it was at the end of <tick>, on"
    );
    println!("                              a new timeline branch; the branch it leaves is kept");
    println!("        --add-account <name>  Create an account in the database, with the password");
    println!("                              read from stdin, and exit. The shard must be stopped");
    println!("        --reset-password <name>");
    println!("                              Replace an account's password, read from stdin, and");
    println!("                              exit. The shard must be stopped");
    println!("        --export-maps <dir>   Write the map files a client needs to play on the");
    println!("                              land the shard grows (Rafdonia) or --map-edits");
    println!("                              changes into <dir>, with the");
    println!(
        "                              {} that names them, and",
        export::OVERRIDE_FILE
    );
    println!("                              exit. Never writes into the client data dir");
    println!("    -h, --help                Print help information");
    println!();
    println!("ENVIRONMENT:");
    println!("    {METRICS_FILE_ENV}=<file>   Append the shard's measurements to <file>, one JSON");
    println!("                              line a second (RFC-0022)");
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = match parse_args(env::args().skip(1)) {
        Ok(cli) => cli,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    if cli.show_help {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let (config_path, file) = match load_config(&cli) {
        Ok(loaded) => loaded,
        Err(err) => {
            eprintln!("error: config: {err}");
            return ExitCode::FAILURE;
        }
    };
    let opts = resolve(cli, file);

    // Reads only the client data, so it needs neither the database nor a port.
    if let Some(dir) = &opts.export_maps {
        let land = export::Land {
            data_dir: opts.data_dir.as_deref(),
            rafdonia_seed: opts.rafdonia_seed,
            map_edits: opts.map_edits.as_deref(),
        };
        return export::run(dir, &land);
    }

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mut config = ShardConfig {
        shard_name: opts.shard_name,
        net: NetConfig::default(),
        ..ShardConfig::default()
    };
    config.net.bind_addr = opts.bind_addr;
    config.db_path = opts.db_path;
    config.timeline = opts.timeline;
    config.history_retention = Some(opts.history_retention);
    config.auto_create_accounts = opts.auto_create_accounts;
    // How many creatures the shard keeps alive, so the ready line says whether there is any.
    let creatures: u32 = opts
        .creatures
        .iter()
        .map(|rule| u32::from(rule.count))
        .sum();
    config.creatures = opts.creatures;
    config.item_types = opts.ground_items.types;
    config.items = opts.ground_items.placements;
    config.guarded = opts.guarded;
    config.npcs = opts.npcs;
    config.sky = opts.sky;
    config.live_map = opts.live_map;
    config.tester_box = opts
        .tester_box
        .then_some((Facet::Felucca, uo_world::TESTER_BOX_POS));
    if let Some(action) = &opts.account {
        return run_account(&config, action);
    }
    // These read only the database, so they need no client data.
    if let Some(tick) = opts.at_tick {
        return run_at_tick(&config, tick);
    }
    if opts.branches {
        return run_branches(&config);
    }
    match (&opts.data_dir, opts.rafdonia_seed) {
        (Some(dir), Some(seed)) => match open_rafdonia(dir, seed) {
            Ok((terrain, island)) => {
                let plaza = island.plaza();
                config.spawn = (Facet::Felucca, plaza);
                config.tester_box = config.tester_box.map(|(facet, _)| {
                    (
                        facet,
                        Point3D::new(plaza.x.saturating_add(2), plaza.y, plaza.z),
                    )
                });
                config.terrain = Some(terrain);
                config.rafdonia = Some(island);
                defaults::play_rafdonia_plaza(&mut config, plaza);
            }
            Err(err) => {
                error!(dir = %dir.display(), seed, %err, "failed to grow Rafdonia");
                return ExitCode::FAILURE;
            }
        },
        (None, Some(_)) => {
            eprintln!("error: Rafdonia needs --data-dir for its tile data");
            return ExitCode::FAILURE;
        }
        (Some(dir), None) => match open_client_data(dir) {
            Ok(terrain) => config.terrain = Some(terrain),
            Err(err) => {
                error!(dir = %dir.display(), %err, "failed to load UO client data");
                return ExitCode::FAILURE;
            }
        },
        (None, None) => {}
    }
    if let Some(ticks) = opts.labyrinth_hurry {
        defaults::hurry_labyrinth(&mut config, ticks);
        warn!(
            ticks,
            "labyrinth_hurry: a test aid that makes the shard's clock leap"
        );
    }
    if let Some(dir) = &opts.map_edits {
        let Some(terrain) = &mut config.terrain else {
            eprintln!("error: --map-edits needs --data-dir for the land it changes");
            return ExitCode::FAILURE;
        };
        match lay_map_edits(terrain, dir) {
            Ok(edited) => {
                for (facet, blocks) in edited {
                    info!(dir = %dir.display(), ?facet, blocks, "map edits laid");
                }
            }
            Err(err) => {
                error!(%err, "failed to lay the map edits");
                return ExitCode::FAILURE;
            }
        }
    }
    if opts.replay {
        return run_replay(&config, None);
    }
    if let Some(tick) = opts.replay_from {
        return run_replay(&config, Some(tick));
    }
    if let Some(accounts) = opts.test_accounts {
        match make_test_shard(&mut config, accounts) {
            Ok(db_path) => info!(db_path = %db_path.display(), "test shard"),
            Err(err) => {
                eprintln!("error: test shard: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    let terrain = if config.rafdonia.is_some() {
        "rafdonia"
    } else if config.terrain.is_some() {
        "client-data"
    } else {
        "flat"
    };
    let persistence = if config.db_path.is_some() {
        "sqlite"
    } else {
        "none"
    };

    let shard = match spawn_shard(config).await {
        Ok(handle) => handle,
        Err(err) => {
            error!(bind = %opts.bind_addr, %err, "failed to boot uo-world shard");
            return ExitCode::FAILURE;
        }
    };

    let metrics_writer = env::var_os(METRICS_FILE_ENV).map(|path| {
        let path = PathBuf::from(path);
        info!(file = %path.display(), "writing shard metrics");
        tokio::spawn(write_metrics(path, shard.metrics()))
    });

    let config = config_path.map_or_else(|| "none".to_string(), |p| p.display().to_string());
    info!(
        local_addr = %shard.local_addr,
        config,
        baseline_client = %ClientVersion::DEFAULT_CLASSIC_UO,
        terrain,
        persistence,
        creatures,
        "uo-server ready; press Ctrl-C to shut down"
    );

    if let Err(err) = tokio::signal::ctrl_c().await {
        error!(%err, "failed waiting for Ctrl-C signal");
        shard.shutdown_and_wait().await;
        return ExitCode::FAILURE;
    }

    info!("Ctrl-C received; shutting down shard gracefully");
    shard.shutdown_and_wait().await;
    if let Some(writer) = metrics_writer {
        // The loop's last snapshot is sent before it exits; give the writer time to save it.
        let _ = tokio::time::timeout(Duration::from_secs(5), writer).await;
    }
    info!("uo-server stopped cleanly");
    ExitCode::SUCCESS
}

/// Appends every snapshot the shard publishes to `path` as a [`MetricsLine`], until the shard
/// stops. A write error is logged once and ends the writing, never the shard.
async fn write_metrics(path: PathBuf, mut rx: tokio::sync::watch::Receiver<ShardMetrics>) {
    use std::io::Write;
    let mut file = match fs::OpenOptions::new().create(true).append(true).open(&path) {
        Ok(file) => file,
        Err(err) => {
            error!(file = %path.display(), %err, "cannot open the metrics file");
            return;
        }
    };
    let mut written_ticks = None;
    loop {
        let closed = rx.changed().await.is_err();
        let metrics = rx.borrow_and_update().clone();
        if written_ticks != Some(metrics.ticks_run) {
            written_ticks = Some(metrics.ticks_run);
            let line = match serde_json::to_string(&MetricsLine::now(metrics)) {
                Ok(line) => line,
                Err(err) => {
                    error!(%err, "cannot encode shard metrics");
                    return;
                }
            };
            if let Err(err) = writeln!(file, "{line}") {
                error!(file = %path.display(), %err, "cannot write the metrics file");
                return;
            }
        }
        if closed {
            return;
        }
    }
}

/// Creates an account or replaces its password, with the password read from one line of stdin.
fn run_account(config: &ShardConfig, action: &AccountAction) -> ExitCode {
    let mut line = String::new();
    if let Err(err) = io::stdin().lock().read_line(&mut line) {
        eprintln!("error: reading the password from stdin: {err}");
        return ExitCode::FAILURE;
    }
    let password = line.trim_end_matches(['\r', '\n']);
    let (result, done) = match action {
        AccountAction::Add(name) => (add_account(config, name, password), "created"),
        AccountAction::ResetPassword(name) => {
            (reset_password(config, name, password), "password replaced")
        }
    };
    match result {
        Ok(()) => {
            let (AccountAction::Add(name) | AccountAction::ResetPassword(name)) = action;
            println!("account '{}': {done}", name.trim());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Replays the op-log of the configured database (RFC-0008 invariant 2), from its newest
/// checkpoint or from the one at or before `from_tick`, and prints the report.
fn run_replay(config: &ShardConfig, from_tick: Option<u64>) -> ExitCode {
    let report = match from_tick {
        None => replay_op_log(config),
        Some(tick) => replay_op_log_from(config, tick),
    };
    match report {
        Ok(report) => {
            println!("{report}");
            if report.divergence.is_none() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(err) => {
            eprintln!("error: replay: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Rebuilds the world of the configured database at `tick` and prints a summary of it.
fn run_at_tick(config: &ShardConfig, tick: u64) -> ExitCode {
    match world_at_tick(config, tick) {
        Ok(world) => {
            println!("{world}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: at tick {tick}: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Lists the timeline branches of the configured database.
fn run_branches(config: &ShardConfig) -> ExitCode {
    match branches(config) {
        Ok(list) => {
            for branch in &list {
                println!("{}", describe_branch(branch));
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: branches: {err}");
            ExitCode::FAILURE
        }
    }
}

fn describe_branch(branch: &Branch) -> String {
    let origin = branch.fork.map_or_else(
        || "main timeline".to_string(),
        |fork| format!("forked from branch {} at tick {}", fork.parent, fork.tick),
    );
    let active = if branch.active { ", active" } else { "" };
    format!(
        "branch {}: {origin}, up to tick {}{active}",
        branch.id, branch.head_tick
    )
}

#[cfg(test)]
mod tests;
