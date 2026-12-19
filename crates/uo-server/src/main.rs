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
use tracing::{error, info};
use tracing_subscriber::EnvFilter;
use uo_net::NetConfig;
use uo_types::{ClientVersion, Facet, Layer, Point3D, SKILL_CAP, skill_id};
use uo_world::{
    Branch, CreatureSpawn, CreatureStats, DamageRange, GuardedArea, ItemPlacement, ItemType, Loot,
    MAX_WARES, MetricsLine, NpcRole, NpcSpawn, Purchase, Retention, Season, SeedAccount,
    ShardConfig, ShardMetrics, SkyConfig, Stats, Temper, TimelineStart, Ware, WornLook,
    add_account, branches, default_outfit, is_valid_prefab_name, open_client_data, replay_op_log,
    replay_op_log_from, reset_password, spawn_shard, world_at_tick,
};

const DEFAULT_IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_PORT: u16 = 2593;
const DEFAULT_SHARD_NAME: &str = "NotATree UO";
const DEFAULT_CONFIG_FILE: &str = "uo-server.toml";
/// Environment variable naming a file the shard's measurements are appended to, one JSON line
/// a second (RFC-0022). An environment variable, not a flag: an older binary run by the
/// performance pipeline ignores it instead of refusing to start.
const METRICS_FILE_ENV: &str = "UO_METRICS_FILE";

/// Contents of the TOML config file; every key is optional.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    name: Option<String>,
    ip: Option<IpAddr>,
    port: Option<u16>,
    data_dir: Option<PathBuf>,
    db_path: Option<PathBuf>,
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
            let skill = skill_id(name)
                .ok_or_else(|| format!("creatures {:?}: unknown skill {name:?}", self.name))?;
            let tenths = (points * 10.0).round();
            if !(0.0..=f64::from(SKILL_CAP)).contains(&tenths) {
                return Err(format!(
                    "creatures {:?}: {name} {points} is out of 0 to {}",
                    self.name,
                    SKILL_CAP / 10
                ));
            }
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
                    format!(
                        "npcs {:?}: unknown role {name:?} (banker, vendor, healer)",
                        self.name
                    )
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
    flat: bool,
    replay: bool,
    replay_from: Option<u64>,
    at_tick: Option<u64>,
    branches: bool,
    branch: Option<u64>,
    rewind_to: Option<u64>,
    account: Option<AccountAction>,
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
            "--at-tick" => cli.at_tick = Some(number(&flag, &value("tick")?)?),
            "--replay-from" => cli.replay_from = Some(number(&flag, &value("tick")?)?),
            "--branch" => cli.branch = Some(number(&flag, &value("id")?)?),
            "--rewind-to" => cli.rewind_to = Some(number(&flag, &value("tick")?)?),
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
        ]
        .into_iter()
        .flatten()
        .next();
        if let Some(other) = other {
            return Err(format!("{flag} cannot be used with {other}"));
        }
    }
    let readers: Vec<&str> = [
        cli.replay.then_some("--replay"),
        cli.replay_from.map(|_| "--replay-from"),
        cli.at_tick.map(|_| "--at-tick"),
        cli.branches.then_some("--branches"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let [first, second, ..] = readers[..] {
        return Err(format!("{first} and {second} cannot be used together"));
    }
    let boot_flag = cli
        .branch
        .map(|_| "--branch")
        .or(cli.rewind_to.map(|_| "--rewind-to"));
    if let (Some(reader), Some(boot_flag)) = (readers.first(), boot_flag) {
        return Err(format!(
            "{boot_flag} chooses where the shard boots and cannot be used with {reader}, which \
             only reads the database"
        ));
    }
    Ok(cli)
}

fn number(flag: &str, raw: &str) -> Result<u64, String> {
    raw.parse()
        .map_err(|e| format!("invalid {flag} '{raw}': {e}"))
}

/// The creatures of a shard whose config has no `creatures` key: timid rabbits, calm cats and
/// horses to tame and ride (RFC-0032) a few steps from where a new character is born (`uo_world::DEFAULT_SPAWN_POS`), so there
/// is something to fight (RFC-0023) on a shard started with no config at all, and aggressive
/// skeletons and zombies (RFC-0020 §5) in Britain's cemetery, about 150 tiles north-west of
/// the birth tile, so a new character meets them only when it goes looking. The undead carry
/// a little gold (RFC-0023 §8). Each is made of ModernUO's hits, attributes, damage and skills
/// for the same creature, at the middle of its ranges (RFC-0023 §11).
fn default_creatures() -> Vec<CreatureSpawn> {
    const WRESTLING: u8 = 43;
    const TACTICS: u8 = 27;
    const MAGIC_RESIST: u8 = 26;
    let gold = |min, max| {
        vec![Loot {
            item_type: uo_world::GOLD.to_string(),
            chance: 100,
            min,
            max,
        }]
    };
    let rule = |name: &str, body, x, y, range, count, temper, stats| CreatureSpawn {
        name: name.to_string(),
        body,
        hue: 0,
        temper,
        facet: Facet::Felucca,
        home: Point3D::new(x, y, 10),
        range,
        count,
        loot: Vec::new(),
        stats: Some(stats),
        poison: None,
    };
    // Resisting Spells, Tactics and Wrestling, in tenths.
    let made =
        |hits, str_val, dex_val, int_val, [min, max]: [u16; 2], skills: [u16; 3]| CreatureStats {
            hits,
            stats: Stats {
                str_val,
                dex_val,
                int_val,
            },
            damage: DamageRange { min, max },
            skills: vec![
                (MAGIC_RESIST, skills[0]),
                (TACTICS, skills[1]),
                (WRESTLING, skills[2]),
            ],
        };
    vec![
        rule(
            "a rabbit",
            205,
            1500,
            1622,
            6,
            4,
            Temper::Timid,
            made(5, 8, 32, 10, [1, 1], [75, 75, 75]),
        ),
        rule(
            "a cat",
            201,
            1490,
            1634,
            4,
            2,
            Temper::Calm,
            made(6, 9, 35, 5, [1, 1], [50, 40, 50]),
        ),
        // Tamable and ridden (RFC-0032).
        rule(
            "a horse",
            200,
            1505,
            1636,
            6,
            2,
            Temper::Calm,
            made(36, 60, 65, 8, [3, 4], [275, 365, 365]),
        ),
        CreatureSpawn {
            loot: gold(10, 25),
            ..rule(
                "a skeleton",
                50,
                1367,
                1474,
                6,
                3,
                Temper::Aggressive,
                made(41, 68, 65, 28, [3, 7], [525, 525, 500]),
            )
        },
        CreatureSpawn {
            loot: gold(15, 35),
            ..rule(
                "a zombie",
                3,
                1367,
                1474,
                6,
                2,
                Temper::Aggressive,
                made(35, 58, 40, 33, [3, 7], [275, 425, 425]),
            )
        },
        // ModernUO's `GiantSpider`: its bite carries regular poison (RFC-0029 §6).
        CreatureSpawn {
            loot: gold(10, 30),
            poison: Some(1),
            ..rule(
                "a giant spider",
                28,
                1367,
                1474,
                6,
                1,
                Temper::Aggressive,
                made(53, 88, 85, 48, [5, 17], [325, 425, 575]),
            )
        },
    ]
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
    CliOptions {
        bind_addr: cli.bind.unwrap_or(SocketAddr::new(ip, port)),
        shard_name: cli
            .name
            .or(file.name)
            .unwrap_or_else(|| DEFAULT_SHARD_NAME.to_string()),
        data_dir,
        db_path: cli.db_path.or(file.db_path),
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
        // A test shard starts empty unless it asks for creatures, so testers see only theirs.
        creatures: file.creature_spawns.unwrap_or_else(|| {
            if file.test.is_some() {
                Vec::new()
            } else {
                default_creatures()
            }
        }),
        ground_items: file.ground_items,
        // A test shard guards nowhere unless it asks, like its creatures.
        guarded: file.guarded_areas.unwrap_or_else(|| {
            if file.test.is_some() {
                Vec::new()
            } else {
                GuardedArea::britain()
            }
        }),
        npcs: file.npc_spawns,
        sky: file.sky,
        // A test shard lays no box unless it asks, like its creatures.
        tester_box: file.tester_box.unwrap_or(file.test.is_none()),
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
    println!("        --flat                Ignore any data_dir and run a flat world");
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
    if let Some(dir) = &opts.data_dir {
        match open_client_data(dir) {
            Ok(terrain) => config.terrain = Some(terrain),
            Err(err) => {
                error!(dir = %dir.display(), %err, "failed to load UO client data");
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
    let terrain = if config.terrain.is_some() {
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
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<CliArgs, String> {
        parse_args(list.iter().map(ToString::to_string))
    }

    #[test]
    fn defaults_without_config_or_flags() -> Result<(), String> {
        let opts = resolve(args(&[])?, FileConfig::default());
        assert_eq!(opts.bind_addr, SocketAddr::new(DEFAULT_IP, DEFAULT_PORT));
        assert_eq!(opts.shard_name, DEFAULT_SHARD_NAME);
        assert_eq!(opts.data_dir, None);
        assert_eq!(opts.db_path, None);
        assert!(!opts.replay);
        assert_eq!(opts.at_tick, None);
        Ok(())
    }

    #[test]
    fn file_values_resolve_relative_paths_against_its_directory() -> Result<(), String> {
        let file = FileConfig::parse(
            "name = \"Dev\"\nip = \"0.0.0.0\"\nport = 2600\ndata_dir = \"../UO\"\ndb_path = \"/abs/w.db\"\n",
            Path::new("/repo"),
        )?;
        let opts = resolve(args(&[])?, file);
        assert_eq!(
            opts.bind_addr,
            "0.0.0.0:2600"
                .parse::<SocketAddr>()
                .map_err(|e| e.to_string())?
        );
        assert_eq!(opts.shard_name, "Dev");
        assert_eq!(opts.data_dir, Some(PathBuf::from("/repo/../UO")));
        assert_eq!(opts.db_path, Some(PathBuf::from("/abs/w.db")));
        assert_eq!(opts.history_retention, Retention::WEEK_THEN_DAILY);
        assert!(opts.auto_create_accounts);
        let file = FileConfig::parse("auto_create_accounts = false\n", Path::new("/repo"))?;
        assert!(!resolve(args(&[])?, file).auto_create_accounts);
        let file = FileConfig::parse(
            "[[creatures]]\nname = \"a rabbit\"\nbody = 205\nx = 1500\ny = 1625\nz = 10\n\
             range = 8\ncount = 4\ntemper = \"timid\"\n\
             loot = [{ type = \"GoldCoin\", min = 2, max = 5 }, { type = \"Bone\", chance = 30 }]\n",
            Path::new("/repo"),
        )?;
        assert_eq!(
            resolve(args(&[])?, file).creatures,
            vec![CreatureSpawn {
                name: "a rabbit".to_string(),
                body: 205,
                hue: 0,
                temper: Temper::Timid,
                facet: Facet::Felucca,
                home: Point3D::new(1500, 1625, 10),
                range: 8,
                count: 4,
                stats: None,
                poison: None,
                loot: vec![
                    Loot {
                        item_type: "GoldCoin".to_string(),
                        chance: 100,
                        min: 2,
                        max: 5,
                    },
                    Loot {
                        item_type: "Bone".to_string(),
                        chance: 30,
                        min: 1,
                        max: 1,
                    },
                ],
            }]
        );
        let file = FileConfig::parse(
            "[[creatures]]\nname = \"a cat\"\nbody = 201\nx = 1\ny = 1\nrange = 1\ncount = 1\n\
             str = 9\ndex = 35\ndamage = [1, 2]\nskills = { wrestling = 5, \"resisting_spells\" = 7.5 }\n",
            Path::new("/repo"),
        )?;
        assert_eq!(
            resolve(args(&[])?, file).creatures[0].stats,
            Some(CreatureStats {
                hits: 9,
                stats: Stats {
                    str_val: 9,
                    dex_val: 35,
                    int_val: 50,
                },
                damage: DamageRange { min: 1, max: 2 },
                skills: vec![(26, 75), (43, 50)],
            }),
            "hits default to Strength and other attributes to 50"
        );
        // No `creatures` key: the built-in ones near the birth tile; `creatures = []`: none;
        // a test shard: none unless it asks.
        assert_eq!(
            resolve(args(&[])?, FileConfig::default()).creatures,
            default_creatures()
        );
        let file = FileConfig::parse(
            "[[creatures]]\nname = \"a scorpion\"\nbody = 48\nx = 1\ny = 1\nrange = 1\ncount = 1\n\
             poison = \"greater\"\n",
            Path::new("/repo"),
        )?;
        assert_eq!(resolve(args(&[])?, file).creatures[0].poison, Some(2));
        let file = FileConfig::parse("creatures = []\n", Path::new("/repo"))?;
        assert!(resolve(args(&[])?, file).creatures.is_empty());
        let file = FileConfig::parse("[test]\n", Path::new("/repo"))?;
        assert!(resolve(args(&[])?, file).creatures.is_empty());
        for bad in [
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nfacet = 9\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 9000\ny = 1\nrange = 1\ncount = 1\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\ntemper = \"angry\"\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nhits = 0\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\ndamage = [3, 2]\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nskills = { cooking = 101 }\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nskills = { juggling = 1 }\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nloot = [{ type = \"G\", chance = 0 }]\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nloot = [{ type = \"G\", min = 0 }]\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nloot = [{ type = \"G\", min = 3, max = 2 }]\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\npoison = \"deadlier\"\n",
        ] {
            assert!(FileConfig::parse(bad, Path::new(".")).is_err(), "{bad}");
        }
        let file = FileConfig::parse(
            "[[item_types]]\ntype = \"GoldCoin\"\nname = \"gold coin\"\ngraphic = 3821\n\
             [[items]]\ntype = \"GoldCoin\"\nx = 1497\ny = 1630\nz = 10\namount = 50\n\
             [[items]]\ntype = \"GoldCoin\"\nfacet = 3\nx = 10\ny = 20\nhue = 53\n",
            Path::new("/repo"),
        )?;
        assert_eq!(
            resolve(args(&[])?, file).ground_items,
            GroundItems {
                types: vec![ItemType {
                    item_type: "GoldCoin".to_string(),
                    name: "gold coin".to_string(),
                    graphic: 3821,
                    hue: 0,
                    weight: 0,
                }],
                placements: vec![
                    ItemPlacement {
                        item_type: "GoldCoin".to_string(),
                        facet: Facet::Felucca,
                        at: Point3D::new(1497, 1630, 10),
                        amount: 50,
                        hue: None,
                    },
                    ItemPlacement {
                        item_type: "GoldCoin".to_string(),
                        facet: Facet::Malas,
                        at: Point3D::new(10, 20, 0),
                        amount: 1,
                        hue: Some(53),
                    },
                ],
            }
        );
        let coin = "[[item_types]]\ntype = \"Coin\"\nname = \"a\"\ngraphic = 1\n";
        for bad in [
            "[[item_types]]\ntype = \"gold coin\"\nname = \"a\"\ngraphic = 1\n".to_string(),
            "[[item_types]]\ntype = \"\"\nname = \"a\"\ngraphic = 1\n".to_string(),
            format!("{coin}{coin}"),
            "[[items]]\ntype = \"Coin\"\nx = 1\ny = 1\n".to_string(),
            format!("{coin}[[items]]\ntype = \"Coin\"\nx = 1\ny = 1\nfacet = 9\n"),
            format!("{coin}[[items]]\ntype = \"Coin\"\nx = 9000\ny = 1\n"),
            format!("{coin}[[items]]\ntype = \"Coin\"\nx = 1\ny = 1\namount = 0\n"),
        ] {
            assert!(FileConfig::parse(&bad, Path::new(".")).is_err(), "{bad}");
        }
        let file = FileConfig::parse("history_days = 30\n", Path::new("/repo"))?;
        assert_eq!(
            resolve(args(&[])?, file).history_retention.full,
            Duration::from_secs(30 * 24 * 60 * 60)
        );
        Ok(())
    }

    #[test]
    fn guarded_areas_default_to_britain_and_are_checked() -> Result<(), String> {
        // No `guarded` key: Britain; `guarded = []`: nowhere; a test shard: nowhere.
        assert_eq!(
            resolve(args(&[])?, FileConfig::default()).guarded,
            GuardedArea::britain()
        );
        let file = FileConfig::parse("guarded = []\n", Path::new("/repo"))?;
        assert!(resolve(args(&[])?, file).guarded.is_empty());
        let file = FileConfig::parse("[test]\n", Path::new("/repo"))?;
        assert!(resolve(args(&[])?, file).guarded.is_empty());
        let file = FileConfig::parse(
            "[[guarded]]\nname = \"Moonglow\"\nx1 = 4400\ny1 = 1040\nx2 = 4520\ny2 = 1200\n",
            Path::new("/repo"),
        )?;
        assert_eq!(
            resolve(args(&[])?, file).guarded,
            vec![GuardedArea {
                name: "Moonglow".to_string(),
                facet: Facet::Felucca,
                x1: 4400,
                y1: 1040,
                x2: 4520,
                y2: 1200,
            }]
        );
        for bad in [
            "[[guarded]]\nname = \"a\"\nx1 = 5\ny1 = 1\nx2 = 5\ny2 = 9\n",
            "[[guarded]]\nname = \"a\"\nx1 = 1\ny1 = 1\nx2 = 9000\ny2 = 9\n",
            "[[guarded]]\nname = \"a\"\nfacet = 9\nx1 = 1\ny1 = 1\nx2 = 5\ny2 = 9\n",
            "[[guarded]]\nname = \"a\"\nx1 = 1\ny1 = 1\nx2 = 5\n",
            "[[creatures]]\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\ntemper = \"guard\"\n",
        ] {
            assert!(
                FileConfig::parse(bad, Path::new("/repo")).is_err(),
                "{bad:?} is refused"
            );
        }
        Ok(())
    }

    #[test]
    fn the_example_config_parses() -> Result<(), String> {
        let file = FileConfig::parse(
            include_str!("../../../uo-server.example.toml"),
            Path::new("."),
        )?;
        let stats = |rules: &[CreatureSpawn]| {
            rules
                .iter()
                .map(|rule| (rule.name.clone(), rule.stats.clone(), rule.poison))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            file.creature_spawns.as_deref().map(stats),
            Some(stats(&default_creatures())),
            "the example's creatures are made like the ones a config without creatures gets"
        );
        assert!(!file.ground_items.placements.is_empty());
        assert!(
            file.npc_spawns
                .iter()
                .any(|npc| npc.name == "Ada the banker" && npc.role == Some(NpcRole::Banker))
        );
        let types: Vec<&str> = file
            .ground_items
            .types
            .iter()
            .map(|t| t.item_type.as_str())
            .collect();
        let vendor = file
            .npc_spawns
            .iter()
            .find(|npc| npc.role == Some(NpcRole::Vendor))
            .ok_or("the example has no vendor")?;
        assert!(
            vendor
                .sells
                .iter()
                .all(|ware| types.contains(&ware.item_type.as_str()))
                && vendor
                    .buys
                    .iter()
                    .all(|purchase| types.contains(&purchase.item_type.as_str())),
            "every ware is an item type the example defines"
        );
        assert!(!vendor.buys.is_empty(), "the example vendor buys too");
        Ok(())
    }

    #[test]
    fn npcs_take_a_title_from_their_role_and_clothes_by_default() -> Result<(), String> {
        let file = FileConfig::parse(
            "[[npcs]]
name = \"Bo\"
role = \"banker\"
x = 10
y = 20
             [[npcs]]
name = \"Cy\"
title = \"the tailor\"
body = 0x0191
x = 11
y = 20
             outfit = [{ layer = 0x16, graphic = 0x1F03, hue = 2 }]
             [[npcs]]
name = \"Di\"
role = \"vendor\"
x = 12
y = 20
             sells = [{ item_type = \"Torch\", price = 8 }]
             buys = [{ item_type = \"Torch\", price = 4 }]
",
            Path::new("."),
        )?;
        let npcs = resolve(args(&[])?, file).npcs;
        assert_eq!(npcs.len(), 3);
        assert_eq!(npcs[2].name, "Di the vendor");
        assert_eq!(
            npcs[2].sells,
            vec![Ware {
                item_type: "Torch".to_string(),
                price: 8,
                stock: 20
            }]
        );
        assert_eq!(
            npcs[2].buys,
            vec![Purchase {
                item_type: "Torch".to_string(),
                price: 4
            }]
        );
        assert_eq!(npcs[0].name, "Bo the banker");
        assert_eq!(npcs[0].outfit, default_outfit(0x0190));
        assert_eq!((npcs[0].range, npcs[0].body), (2, 0x0190));
        assert_eq!(
            (npcs[1].name.as_str(), npcs[1].role),
            ("Cy the tailor", None)
        );
        assert_eq!(
            npcs[1].outfit,
            vec![WornLook {
                layer: Layer::OuterTorso,
                graphic: 0x1F03,
                hue: 2
            }]
        );
        for bad in [
            "[[npcs]]
name = \"a\"
x = 1
y = 1
role = \"thief\"
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
facet = 9
",
            "[[npcs]]
name = \"a\"
x = 9000
y = 1
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
outfit = [{ layer = 0x99, graphic = 1 }]
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
outfit = [{ layer = 0x1A, graphic = 0x0E75 }]
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
role = \"vendor\"
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
sells = [{ item_type = \"Torch\", price = 8 }]
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
role = \"vendor\"
sells = [{ item_type = \"Torch\", price = 8, stock = 0 }]
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
buys = [{ item_type = \"Torch\", price = 4 }]
",
            "[[npcs]]
name = \"a\"
x = 1
y = 1
role = \"vendor\"
buys = [{ item_type = \"Torch\", price = 0 }]
",
        ] {
            assert!(FileConfig::parse(bad, Path::new(".")).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn season_and_light_are_checked() -> Result<(), String> {
        let file = FileConfig::parse("season = \"winter\"\nlight = 26\n", Path::new("."))?;
        let sky = resolve(args(&[])?, file).sky;
        assert_eq!((sky.season, sky.fixed_light), (Season::Winter, Some(26)));
        let default = resolve(args(&[])?, FileConfig::parse("", Path::new("."))?).sky;
        assert_eq!(default, SkyConfig::default());
        assert!(FileConfig::parse("season = \"monsoon\"\n", Path::new(".")).is_err());
        assert!(FileConfig::parse("light = 32\n", Path::new(".")).is_err());
        assert!(default.weather);
        let dry = FileConfig::parse("weather = false\n", Path::new("."))?;
        assert!(!resolve(args(&[])?, dry).sky.weather);
        Ok(())
    }

    #[test]
    fn the_testers_box_lies_unless_turned_off() -> Result<(), String> {
        let config = |text: &str| -> Result<bool, String> {
            Ok(resolve(args(&[])?, FileConfig::parse(text, Path::new("."))?).tester_box)
        };
        assert!(config("")?, "on by default");
        assert!(!config("tester_box = false\n")?);
        assert!(!config("[test]\n")?, "a test shard starts empty");
        assert!(config("tester_box = true\n[test]\n")?);
        Ok(())
    }

    #[test]
    fn flags_override_file() -> Result<(), String> {
        let file = FileConfig::parse(
            "port = 2600\ndata_dir = \"/uo\"\nname = \"File\"\n",
            Path::new("."),
        )?;
        let opts = resolve(args(&["--port=2700", "--name", "Flag", "--flat"])?, file);
        assert_eq!(opts.bind_addr.port(), 2700);
        assert_eq!(opts.shard_name, "Flag");
        assert_eq!(opts.data_dir, None);

        let file = FileConfig::parse("ip = \"10.0.0.1\"\nport = 2600\n", Path::new("."))?;
        let opts = resolve(args(&["--bind", "127.0.0.1:2593"])?, file);
        assert_eq!(opts.bind_addr.to_string(), "127.0.0.1:2593");

        let opts = resolve(
            args(&["--replay", "--db-path", "w.db"])?,
            FileConfig::default(),
        );
        assert!(opts.replay);
        assert_eq!(opts.db_path, Some(PathBuf::from("w.db")));
        let opts = resolve(args(&["--replay-from=0"])?, FileConfig::default());
        assert_eq!((opts.replay, opts.replay_from), (false, Some(0)));

        let opts = resolve(
            args(&["--at-tick=40", "--db-path", "w.db"])?,
            FileConfig::default(),
        );
        assert_eq!(opts.at_tick, Some(40));
        assert!(!opts.replay);

        let opts = resolve(
            args(&["--rewind-to", "120", "--branch=2", "--db-path", "w.db"])?,
            FileConfig::default(),
        );
        assert_eq!(
            opts.timeline,
            TimelineStart {
                branch: Some(2),
                rewind_to: Some(120)
            }
        );
        let opts = resolve(
            args(&["--add-account", "Ann", "--db-path", "w.db"])?,
            FileConfig::default(),
        );
        assert_eq!(opts.account, Some(AccountAction::Add("Ann".to_string())));
        let opts = resolve(args(&["--reset-password=Ann"])?, FileConfig::default());
        assert_eq!(
            opts.account,
            Some(AccountAction::ResetPassword("Ann".to_string()))
        );
        let opts = resolve(args(&["--branches"])?, FileConfig::default());
        assert!(opts.branches);
        assert_eq!(opts.timeline, TimelineStart::default());
        Ok(())
    }

    #[test]
    fn describes_branches() {
        let main = Branch {
            id: 0,
            fork: None,
            head_tick: 412,
            active: false,
        };
        assert_eq!(
            describe_branch(&main),
            "branch 0: main timeline, up to tick 412"
        );
        let fork = Branch {
            id: 3,
            fork: Some(uo_world::Fork {
                parent: 0,
                op_id: 900,
                tick: 300,
            }),
            head_tick: 350,
            active: true,
        };
        assert_eq!(
            describe_branch(&fork),
            "branch 3: forked from branch 0 at tick 300, up to tick 350, active"
        );
    }

    #[test]
    fn rejects_unknown_keys_and_flags() {
        assert!(FileConfig::parse("bnid = \"x\"\n", Path::new(".")).is_err());
        assert!(args(&["--nope"]).is_err());
        assert!(args(&["--port"]).is_err());
        assert!(args(&["--at-tick", "soon"]).is_err());
        assert!(args(&["--replay", "--at-tick", "3"]).is_err());
        assert!(args(&["--replay", "--replay-from", "0"]).is_err());
        assert!(args(&["--replay-from", "0", "--rewind-to", "3"]).is_err());
        assert!(args(&["--replay-from", "soon"]).is_err());
        assert!(args(&["--branches", "--replay"]).is_err());
        assert!(args(&["--branch", "main"]).is_err());
        assert!(args(&["--rewind-to", "3", "--at-tick", "3"]).is_err());
        assert!(args(&["--branch", "1", "--branches"]).is_err());
        assert!(args(&["--add-account"]).is_err());
        assert!(args(&["--add-account", "Ann", "--replay"]).is_err());
        assert!(args(&["--reset-password", "Ann", "--rewind-to", "3"]).is_err());
    }

    #[test]
    fn a_test_table_makes_a_test_shard() -> Result<(), String> {
        let file = FileConfig::parse(
            "[test]\n[[test.accounts]]\nname = \"tester1\"\npassword = \"secret1\"\n\
             characters = [\"Tester One\"]\n[[test.accounts]]\nname = \"tester2\"\n\
             password = \"secret2\"\n",
            Path::new("/repo"),
        )?;
        let accounts = resolve(args(&[])?, file)
            .test_accounts
            .ok_or("no test accounts")?;
        assert_eq!(
            accounts,
            [
                SeedAccount {
                    name: "tester1".to_string(),
                    password: "secret1".to_string(),
                    characters: vec!["Tester One".to_string()],
                },
                SeedAccount {
                    name: "tester2".to_string(),
                    password: "secret2".to_string(),
                    characters: Vec::new(),
                },
            ]
        );
        assert_eq!(
            resolve(args(&[])?, FileConfig::default()).test_accounts,
            None
        );
        assert!(FileConfig::parse("[test]\nseed = 1\n", Path::new(".")).is_err());

        let mut config = ShardConfig::default();
        let db_path = make_test_shard(&mut config, accounts.clone())?;
        assert!(db_path.starts_with(env::temp_dir()) && !db_path.exists());
        assert_eq!(config.db_path.as_deref(), Some(db_path.as_path()));
        assert!(!config.auto_create_accounts);
        assert_eq!(config.history_retention, None);
        assert_eq!(config.seed_accounts, accounts);
        if let Some(dir) = db_path.parent() {
            fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
        }

        let mut config = ShardConfig::default();
        config.net.bind_addr = "0.0.0.0:2593".parse().map_err(|e| format!("{e}"))?;
        assert!(
            make_test_shard(&mut config, Vec::new()).is_err(),
            "not loopback"
        );
        let mut config = ShardConfig {
            db_path: Some(env::current_exe().map_err(|e| e.to_string())?),
            ..ShardConfig::default()
        };
        assert!(
            make_test_shard(&mut config, Vec::new()).is_err(),
            "not fresh"
        );
        Ok(())
    }
}
