//! Thin CLI entrypoint for the `dss` Ultima Online shard server.
//!
//! Settings are layered: built-in defaults, then a TOML config file, then CLI flags.
//! The config file is `--config <file>` or, when present, `uo-server.toml` in the working
//! directory (see `uo-server.example.toml`). Relative paths in it resolve against its directory.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, BufRead};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::Deserialize;

mod export;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use uo_net::NetConfig;
use uo_types::{ClientVersion, Facet, Layer, Point3D, TileRect};
use uo_world::{
    Branch, CreatureFile, CreatureSpawn, GuardedArea, ItemPlacement, ItemType, Landing, MAX_WARES,
    MetricsLine, MindsConfig, NpcRole, NpcSpawn, Purchase, Retention, RuleKey, Season, SeedAccount,
    ShardConfig, ShardMetrics, SkyConfig, StructurePlacement, TimelineStart, Ware, WornLook,
    add_account, branches, default_outfit, is_shards_own_type, is_valid_prefab_name, lay_map_edits,
    open_rafdonia, replay_op_log, replay_op_log_from, required_rule_key, reset_password,
    spawn_shard, world_at_tick,
};

const DEFAULT_IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_PORT: u16 = 2593;
const DEFAULT_SHARD_NAME: &str = "DSS";
const DEFAULT_CONFIG_FILE: &str = "uo-server.toml";
/// The island a shard grows when it is told no other.
const DEFAULT_RAFDONIA_SEED: u64 = 24301;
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
    /// The seed the island of Rafdonia grows from (RFC-0033 §1), on the tile data of `data_dir`:
    /// [`DEFAULT_RAFDONIA_SEED`] unless said.
    rafdonia_seed: Option<u64>,
    /// A test aid: grows that land without a `data_dir`, on tile data made up in memory
    /// ([`uo_world::stand_in_rafdonia`]).
    stand_in_land: Option<bool>,
    /// World project of GUO's editor whose map edits are laid over the land.
    map_edits: Option<PathBuf>,
    /// Where the shard keeps its atlas ([`ShardConfig::atlas`]).
    atlas: Option<PathBuf>,
    /// Days of whole op-log history to keep; older history keeps one world per day.
    history_days: Option<u16>,
    /// Whether a login with an unknown account name creates the account (default `true`).
    auto_create_accounts: Option<bool>,
    /// `[[creatures]]` spawn rules (RFC-0019), besides those the land has of its own.
    #[serde(default)]
    creatures: Vec<CreatureFile>,
    /// `creatures`, checked by [`FileConfig::parse`].
    #[serde(skip)]
    creature_spawns: Vec<CreatureSpawn>,
    /// `[[guarded]]` areas (RFC-0027).
    #[serde(default)]
    guarded: Vec<GuardedFile>,
    /// `guarded`, checked by [`FileConfig::parse`].
    #[serde(skip)]
    guarded_areas: Vec<GuardedArea>,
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
    /// `[minds]`: which NPCs think, and what may be spent on it (RFC-0018).
    minds: Option<MindsFile>,
    /// `[[structures]]`: compiled buildings raised at boot (RFC-0065 §4).
    #[serde(default)]
    structures: Vec<StructureFile>,
    /// `structures`, checked by [`FileConfig::parse`].
    #[serde(skip)]
    structure_placements: Vec<StructurePlacement>,
    /// `[test]`: makes this a test shard (dss-client `testers/README.md`).
    test: Option<TestFile>,
    /// The season every facet shows (RFC-0024 §2): `"summer"` by default.
    season: Option<String>,
    /// A light level kept at every hour instead of day and night, `0` (day) to `31`.
    light: Option<u8>,
    /// Whether rain and snow fall (RFC-0024 §3): yes unless `false`.
    weather: Option<bool>,
    /// Whether a player sees only whom it looks at or is close to (RFC-0066): yes unless `false`.
    field_of_view: Option<bool>,
    /// Whether every newly created character gets a tamed, mountable horse (issue #512): yes
    /// unless `false`.
    starter_horse: Option<bool>,
    /// `minds`, checked by [`FileConfig::parse`]. On a `[test]` shard nobody thinks unless it
    /// says who.
    #[serde(skip)]
    minds_config: MindsConfig,
    /// `season` and `light`, checked by [`FileConfig::parse`].
    #[serde(skip)]
    sky: SkyConfig,
    /// Whether the tester's box lies by the birth tile ([`uo_world::TESTER_BOX_POS`]): yes
    /// unless `false`, except on a `[test]` shard.
    tester_box: Option<bool>,
    /// Whether the townsfolk of the plaza leave their posts for a meal, the evening and the night
    /// ([`ShardConfig::keep_posts`]): yes unless `false`, except on a `[test]` shard.
    routines: Option<bool>,
    /// Whether clients are sent the land their own map files have otherwise
    /// ([`ShardConfig::live_map`]): unless said, when the shard grows any.
    live_map: Option<bool>,
    /// A test aid: plays the Labyrinth's plaza at the birth tile, on any land, and cuts each
    /// stretch of its timetable to this many ticks ([`ShardConfig::labyrinth_hurry`]).
    labyrinth_hurry: Option<u16>,
    /// A test aid: the `[x, y]` of the Labyrinth's first floor everyone arrives around, in every
    /// cycle, or `"nests"` for the creatures' nests ([`ShardConfig::labyrinth_landing`]).
    labyrinth_landing: Option<LandingFile>,
}

/// `labyrinth_landing` as a config file writes it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(untagged, expecting = "a tile, [x, y], or \"nests\"")]
enum LandingFile {
    Tile(u16, u16),
    Place(LandingPlace),
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LandingPlace {
    Nests,
}

impl From<LandingFile> for Landing {
    fn from(file: LandingFile) -> Self {
        match file {
            LandingFile::Tile(x, y) => Self::Tile(x, y),
            LandingFile::Place(LandingPlace::Nests) => Self::Nests,
        }
    }
}

/// The `[minds]` table: who of the NPCs thinks, whom the shard asks for them, and the most it may
/// spend in a day (RFC-0018 §4).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct MindsFile {
    who: Option<Vec<String>>,
    /// `"none"` (the default) or `"played"`.
    model: Option<String>,
    calls_each: Option<u16>,
    calls_in_all: Option<u32>,
    tokens_in_all: Option<u64>,
}

impl MindsFile {
    fn into_config(self) -> Result<MindsConfig, String> {
        let by_default = MindsConfig::default();
        Ok(MindsConfig {
            who: self.who,
            model: match self.model.as_deref() {
                None | Some("none") => by_default.model,
                Some("played") => Some(uo_world::Simulated::default()),
                Some(other) => {
                    return Err(format!("minds model {other:?}: \"played\" or \"none\""));
                }
            },
            calls_each: self.calls_each.unwrap_or(by_default.calls_each),
            calls_in_all: self.calls_in_all.unwrap_or(by_default.calls_in_all),
            tokens_in_all: self.tokens_in_all.unwrap_or(by_default.tokens_in_all),
        })
    }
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

/// One `[[structures]]` table: a building placed on the map at boot (RFC-0067 §7 / RFC-0065 §4).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StructureFile {
    /// Embedded `data/places/` building document id (RFC-0067 §3).
    place: Option<String>,
    /// Path to a `data/places/` building TOML file, relative to this config file.
    place_file: Option<PathBuf>,
    /// Blueprint TOML (`blueprints/buildings/<id>.toml`), compiled with its default parameters.
    blueprint: Option<PathBuf>,
    /// Compiled `.dssbim` bytes, instead of `blueprint`.
    file: Option<PathBuf>,
    /// Map id (`0` Felucca to `5` Ter Mur).
    #[serde(default)]
    facet: u8,
    x: u16,
    y: u16,
    /// Elevation of the plan's origin.
    #[serde(default)]
    z: i8,
    /// Quarter turns clockwise about the origin (`0..=3`).
    #[serde(default)]
    rotation: u8,
    /// Seed for a blueprint's derived parameters (default `0`).
    #[serde(default)]
    seed: u64,
}

impl StructureFile {
    fn into_placement(
        self,
        base_dir: &Path,
    ) -> Result<(StructurePlacement, String, TileRect), String> {
        let facet = Facet::from_id(self.facet)
            .ok_or_else(|| format!("structures: unknown facet {}", self.facet))?;
        if self.rotation > 3 {
            return Err(format!(
                "structures: rotation {}: give 0 to 3 quarter turns",
                self.rotation
            ));
        }
        let origin = Point3D::new(self.x, self.y, self.z);
        let given = usize::from(self.place.is_some())
            + usize::from(self.place_file.is_some())
            + usize::from(self.blueprint.is_some())
            + usize::from(self.file.is_some());
        if given != 1 {
            return Err(
                "structures: give exactly one of `place`, `place_file`, `blueprint` or `file`"
                    .to_owned(),
            );
        }
        let (placement, name, footprint) = if let Some(id) = self.place {
            let plan = uo_world::compile_place(&id).map_err(|err| format!("structures: {err}"))?;
            let footprint =
                uo_world::plan_footprint(&plan, origin, self.rotation).map_err(|err| {
                    format!(
                        "structures: {id} at ({}, {}) on {facet:?} does not fit: {err}",
                        self.x, self.y
                    )
                })?;
            let name = plan.blueprint.clone();
            (
                StructurePlacement::from_plan(plan, facet, origin, self.rotation),
                name,
                footprint,
            )
        } else if let Some(path) = self.place_file {
            let path = base_dir.join(path);
            let plan =
                uo_world::compile_place_file(&path).map_err(|err| format!("structures: {err}"))?;
            let name = plan.blueprint.clone();
            let footprint =
                uo_world::plan_footprint(&plan, origin, self.rotation).map_err(|err| {
                    format!(
                        "structures: {name} at ({}, {}) on {facet:?} does not fit: {err}",
                        self.x, self.y
                    )
                })?;
            (
                StructurePlacement::from_plan(plan, facet, origin, self.rotation),
                name,
                footprint,
            )
        } else {
            let (source, bytes) = match (self.blueprint, self.file) {
                (Some(path), None) => {
                    let path = base_dir.join(path);
                    let bytes = uo_world::compile_blueprint(&path, self.seed)
                        .map_err(|err| format!("structures: {err}"))?;
                    (path, bytes)
                }
                (None, Some(path)) => {
                    let path = base_dir.join(path);
                    let bytes = fs::read(&path)
                        .map_err(|err| format!("structures: {}: {err}", path.display()))?;
                    (path, bytes)
                }
                _ => unreachable!("checked given == 1 above"),
            };
            let name =
                uo_world::structure_name(&bytes).unwrap_or_else(|| source.display().to_string());
            let footprint =
                uo_world::structure_footprint(&bytes, origin, self.rotation).map_err(|err| {
                    format!(
                        "structures: {name} at ({}, {}) on {facet:?} does not fit: {err}",
                        self.x, self.y
                    )
                })?;
            (
                StructurePlacement::from_bytes(bytes, facet, origin, self.rotation),
                name,
                footprint,
            )
        };
        let (width, height) = facet.dimensions();
        if footprint.max_x >= width || footprint.max_y >= height {
            return Err(format!(
                "structures: {name} at ({}, {}) on {facet:?} does not fit: its footprint is \
                 ({}, {})..=({}, {}), and {facet:?} is {width}x{height} tiles",
                self.x, self.y, footprint.min_x, footprint.min_y, footprint.max_x, footprint.max_y
            ));
        }
        Ok((placement, name, footprint))
    }
}

const fn footprints_overlap(a: TileRect, b: TileRect) -> bool {
    a.min_x <= b.max_x && b.min_x <= a.max_x && a.min_y <= b.max_y && b.min_y <= a.max_y
}

/// One `[[guarded]]` table: a rectangle where guards answer a call (RFC-0027).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GuardedFile {
    /// What the shard knows the town by (RFC-0053). Areas of one town share it.
    key: Option<String>,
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
            key: required_rule_key("guarded", &self.name, self.key.as_deref())?,
            name: self.name,
            facet,
            x1: self.x1,
            y1: self.y1,
            x2: self.x2,
            y2: self.y2,
        })
    }
}

/// One `[[npcs]]` table: a person the shard keeps at its post (RFC-0026).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NpcFile {
    /// What the shard knows whoever keeps the post by (RFC-0053).
    key: Option<String>,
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
        let key = required_rule_key("npcs", &self.name, self.key.as_deref())?;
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
            key,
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

/// Fails when two entries of `table` share their key, facet and tile: the shard could not tell
/// whose is whose.
fn apart<'a>(
    table: &str,
    entries: impl Iterator<Item = (&'a RuleKey, Facet, Point3D)>,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for (key, facet, at) in entries {
        if !seen.insert((key, facet.id(), at.x, at.y)) {
            return Err(format!(
                "{table}: two with the key \"{key}\" at ({}, {}); give each its own",
                at.x, at.y
            ));
        }
    }
    Ok(())
}

impl FileConfig {
    fn parse(text: &str, base_dir: &Path) -> Result<Self, String> {
        let mut cfg: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        cfg.data_dir = cfg.data_dir.map(|p| base_dir.join(p));
        cfg.map_edits = cfg.map_edits.map(|p| base_dir.join(p));
        cfg.atlas = cfg.atlas.map(|p| base_dir.join(p));
        cfg.db_path = cfg.db_path.map(|p| base_dir.join(p));
        cfg.creature_spawns = std::mem::take(&mut cfg.creatures)
            .into_iter()
            .map(CreatureFile::into_spawn)
            .collect::<Result<_, _>>()?;
        let homes = cfg.creature_spawns.iter();
        apart("creatures", homes.map(|it| (&it.key, it.facet, it.home)))?;
        cfg.guarded_areas = std::mem::take(&mut cfg.guarded)
            .into_iter()
            .map(GuardedFile::into_area)
            .collect::<Result<_, _>>()?;
        let mut placements = Vec::new();
        let mut placed: Vec<(String, Facet, TileRect)> = Vec::new();
        for file in std::mem::take(&mut cfg.structures) {
            let (placement, name, footprint) = file.into_placement(base_dir)?;
            if let Some((other, ..)) = placed.iter().find(|(_, facet, rect)| {
                *facet == placement.facet && footprints_overlap(*rect, footprint)
            }) {
                return Err(format!(
                    "structures: {name} at ({}, {}) on {:?} overlaps {other}",
                    placement.origin.x, placement.origin.y, placement.facet
                ));
            }
            placed.push((name, placement.facet, footprint));
            placements.push(placement);
        }
        cfg.structure_placements = placements;
        cfg.npc_spawns = std::mem::take(&mut cfg.npcs)
            .into_iter()
            .map(NpcFile::into_spawn)
            .collect::<Result<_, _>>()?;
        let posts = cfg.npc_spawns.iter();
        apart("npcs", posts.map(|it| (&it.key, it.facet, it.home)))?;
        cfg.minds_config = cfg.minds.take().unwrap_or_default().into_config()?;
        if cfg.test.is_some() {
            cfg.minds_config.who.get_or_insert_default();
        }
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
    export_atlas: Option<PathBuf>,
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
    /// The seed of Rafdonia (RFC-0033 §1). `None` on flat ground.
    rafdonia_seed: Option<u64>,
    /// Whether that land grows without `data_dir`, a test aid.
    stand_in_land: bool,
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
    /// Draw the atlas of the land into this folder and exit instead of serving.
    export_atlas: Option<PathBuf>,
    /// Where the shard keeps its atlas while it serves.
    atlas: Option<PathBuf>,
    /// Creature spawn rules (RFC-0019).
    creatures: Vec<CreatureSpawn>,
    /// Item types and ground item placements (RFC-0021).
    ground_items: GroundItems,
    /// Compiled buildings raised at boot (RFC-0065).
    structures: Vec<StructurePlacement>,
    /// Where guards answer a call (RFC-0027).
    guarded: Vec<GuardedArea>,
    /// People at their posts (RFC-0026).
    npcs: Vec<NpcSpawn>,
    /// Which of them think (RFC-0018).
    minds: MindsConfig,
    /// The accounts of `[test]`, when the config makes this a test shard.
    test_accounts: Option<Vec<SeedAccount>>,
    /// The season and light (RFC-0024 §2).
    sky: SkyConfig,
    /// Whether a player sees only whom it looks at or is close to (RFC-0066).
    field_of_view: bool,
    /// Whether every newly created character gets a tamed, mountable horse (issue #512).
    starter_horse: bool,
    /// Whether the tester's box lies by the birth tile.
    tester_box: bool,
    /// Whether the townsfolk of the plaza leave their posts by the hour.
    routines: bool,
    /// Whether clients are sent the land around their player.
    live_map: bool,
    /// Most ticks each stretch of the Labyrinth's timetable lasts, a test aid.
    labyrinth_hurry: Option<u16>,
    /// Where everyone arrives on the Labyrinth's first floor, a test aid.
    labyrinth_landing: Option<Landing>,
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
            "--export-atlas" => cli.export_atlas = Some(PathBuf::from(value("dir")?)),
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
            cli.export_atlas.as_ref().map(|_| "--export-atlas"),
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
        cli.export_atlas.as_ref().map(|_| "--export-atlas"),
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
    let stand_in_land = !cli.flat && file.stand_in_land.unwrap_or(false);
    let any = (data_dir.is_some() || stand_in_land).then_some(DEFAULT_RAFDONIA_SEED);
    let rafdonia_seed = cli.rafdonia_seed.or(file_seed).or(any);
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
        stand_in_land,
        // No client has the island in its own files.
        live_map: file.live_map.unwrap_or(rafdonia_seed.is_some()),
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
        export_atlas: cli.export_atlas,
        atlas: file.atlas,
        creatures: file.creature_spawns,
        ground_items: file.ground_items,
        structures: file.structure_placements,
        guarded: file.guarded_areas,
        npcs: file.npc_spawns,
        minds: file.minds_config,
        sky: file.sky,
        field_of_view: file.field_of_view.unwrap_or(true),
        starter_horse: file.starter_horse.unwrap_or(true),
        // A test shard lays no box unless it asks, so testers find only what is theirs.
        tester_box: file.tester_box.unwrap_or(file.test.is_none()),
        // Its testers go to each post whatever the hour.
        routines: file.routines.unwrap_or(file.test.is_none()),
        labyrinth_hurry: file.labyrinth_hurry,
        labyrinth_landing: file.labyrinth_landing.map(Landing::from),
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

/// Hurries the Labyrinth, a test aid ([`ShardConfig::labyrinth_hurry`]): each stretch
/// of its timetable lasts at most `ticks`. A shard on flat ground plays the plaza at the birth
/// tile, so a load run needs no client data.
fn hurry_labyrinth(config: &mut ShardConfig, ticks: u16) {
    if config.labyrinth.is_none() {
        let (_, birth) = config.spawn;
        uo_world::play_rafdonia_plaza(config, birth);
    }
    config.labyrinth_hurry = Some(ticks);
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
            let dir = env::temp_dir().join(format!("dss-test-{}-{stamp}", std::process::id()));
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
    println!("dss shard server");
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
    println!("        --data-dir <path>     UO client data dir, for its tiledata: grows the");
    println!("                              island of Rafdonia as facet 0 and the Labyrinth's");
    println!("                              floors as facets 1 and 2 (default: flat ground)");
    println!(
        "        --flat                Run on flat ground: ignore the data_dir of the config,"
    );
    println!("                              and the land it sets on it");
    println!("        --rafdonia <seed>     The seed that land grows from");
    println!("                              (default: {DEFAULT_RAFDONIA_SEED})");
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
    println!("                              land the shard grows, with --map-edits laid,");
    println!("                              into <dir>, with the");
    println!(
        "                              {} that names them, and",
        export::OVERRIDE_FILE
    );
    println!("                              exit. Never writes into the client data dir");
    println!("        --export-atlas <dir>  Draw the land the shard grows, with --map-edits laid,");
    println!("                              as pictures and a page that shows them, into <dir>,");
    println!("                              and exit. Needs no client data dir");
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

    // These read at most the client data, so they need neither the database nor a port.
    let land = export::Land {
        data_dir: opts.data_dir.as_deref(),
        rafdonia_seed: opts.rafdonia_seed.unwrap_or(DEFAULT_RAFDONIA_SEED),
        map_edits: opts.map_edits.as_deref(),
    };
    if let Some(dir) = &opts.export_maps {
        return export::run(dir, &land);
    }
    if let Some(dir) = &opts.export_atlas {
        return export::run_atlas(dir, &land);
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
    config.structures = opts.structures;
    config.guarded = opts.guarded;
    config.npcs = opts.npcs;
    config.minds = opts.minds;
    config.sky = opts.sky;
    config.field_of_view = opts.field_of_view;
    config.starter_horse = opts.starter_horse;
    config.keep_posts = !opts.routines;
    config.live_map = opts.live_map;
    config.atlas = opts.atlas;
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
    let land = match (&opts.data_dir, opts.rafdonia_seed) {
        (Some(dir), Some(seed)) => Some((seed, open_rafdonia(dir, seed))),
        (None, Some(seed)) if opts.stand_in_land => {
            warn!("stand_in_land: a test aid that plays on made-up tile data");
            Some((seed, uo_world::stand_in_rafdonia(seed)))
        }
        (None, Some(_)) => {
            eprintln!("error: Rafdonia needs --data-dir for its tile data");
            return ExitCode::FAILURE;
        }
        (_, None) => None,
    };
    if let Some((seed, land)) = land {
        match land {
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
                uo_world::play_rafdonia_plaza(&mut config, plaza);
            }
            Err(err) => {
                error!(dir = ?opts.data_dir, seed, %err, "failed to grow Rafdonia");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(ticks) = opts.labyrinth_hurry {
        hurry_labyrinth(&mut config, ticks);
        warn!(
            ticks,
            "labyrinth_hurry: a test aid that makes the shard's clock leap"
        );
    }
    if let Some(landing) = opts.labyrinth_landing {
        config.labyrinth_landing = Some(landing);
        warn!(
            ?landing,
            "labyrinth_landing: a test aid that says where everyone arrives"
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
    let terrain = match opts.rafdonia_seed {
        Some(seed) => format!("rafdonia from seed {seed}"),
        None => "flat".to_string(),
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
