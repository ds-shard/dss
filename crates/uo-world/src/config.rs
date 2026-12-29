//! The shard's configuration: every knob `uo-server` reads from its TOML.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use uo_data::{ClientData, RafdoniaTerrain};
use uo_db::Retention;
use uo_ecsr::{Door, StructurePlan};
use uo_net::NetConfig;
use uo_types::{Facet, Point3D};

use crate::DEFAULT_SPAWN_POS;
use crate::accounts::SeedAccount;
use crate::creatures::CreatureSpawn;
use crate::history::TimelineStart;
use crate::items::{ItemPlacement, ItemType};
use crate::law::GuardedArea;
use crate::minds::thinkers::MindsConfig;
use crate::npcs::NpcSpawn;
use crate::routines::Routine;
use crate::sky::SkyConfig;

/// Configuration for booting a `uo-world` shard instance.
#[derive(Debug, Clone)]
pub struct ShardConfig {
    /// Human-readable shard name advertised in `0xA8` ServerList and welcome messages.
    pub shard_name: String,
    /// Underlying `uo-net` TCP listener configuration.
    pub net: NetConfig,
    /// Optional public IPv4 address advertised in `0xA8` and `0x8C`.
    ///
    /// When `None`, uses the bound IPv4 address (or `127.0.0.1` if bound to `0.0.0.0` or IPv6).
    pub advertise_ip: Option<Ipv4Addr>,
    /// Fixed deterministic simulation tick interval (default: 50 ms / 20 Hz).
    pub tick_interval: Duration,
    /// Most ticks run back-to-back to catch up after the loop falls behind wall time; beyond
    /// that the missed ticks are skipped and logged (RFC-0008 §1).
    pub max_catch_up_ticks: u32,
    /// When `true`, accepts a non-zero `0x91` `auth_id` even if no prior `0xA0` relay issued it.
    /// With a database the password is still checked, on that `0x91`.
    pub dev_accept_any_auth: bool,
    /// With a database, whether a login with an unknown account name creates that account with
    /// the password it gave (RFC-0012). When `false`, only accounts created beforehand (for
    /// example with `uo-server --add-account`) can log in. Without a database there are no
    /// accounts: any name and password enter as a guest whose character leaves with its session.
    pub auto_create_accounts: bool,
    /// Client terrain (map, statics, tiledata). `None` keeps the legacy flat world where every
    /// step is accepted at constant Z.
    pub terrain: Option<Arc<ClientData>>,
    /// The island of Rafdonia when it is the land of facet 0 (RFC-0033 §1), as
    /// [`crate::open_rafdonia`] mounts it in [`Self::terrain`]. Its miasma dims the view of
    /// whoever stands in a grey cell. `None` by default.
    pub rafdonia: Option<Arc<RafdoniaTerrain>>,
    /// Whether clients are sent the land around their player that their own map files have
    /// otherwise (`live_map.rs`, RFC-0009 §8). Each then keeps a copy of its maps for this
    /// shard, made the first time it enters. Needs [`Self::terrain`]. `false` by default.
    pub live_map: bool,
    /// Where the shard keeps its atlas (`atlas.rs`): pictures of the city, the island and the
    /// Labyrinth's floors and a page that shows them, drawn as it opens and as each cycle digs
    /// the first floor anew. Needs [`Self::terrain`] and [`Self::rafdonia`]. `None` by default:
    /// no atlas.
    pub atlas: Option<PathBuf>,
    /// SQLite world database. When set, the world is loaded from it at boot, autosaved every
    /// [`Self::autosave_interval`] and saved on shutdown.
    pub db_path: Option<PathBuf>,
    /// Period between autosaves when [`Self::db_path`] is set.
    pub autosave_interval: Duration,
    /// Facet and tile where new characters appear. With terrain, Z is snapped to the highest
    /// standable surface of that tile.
    pub spawn: (Facet, Point3D),
    /// Which timeline branch the shard boots on, and whether it first rewinds to a past tick
    /// (RFC-0008 phase 4b). Needs [`Self::db_path`] when anything is set.
    pub timeline: TimelineStart,
    /// How much op-log history the shard keeps (RFC-0008 phase 4c): applied at boot and after
    /// every autosave. `None` keeps everything. Defaults to a week of whole history, then one
    /// checkpoint world per day.
    pub history_retention: Option<Retention>,
    /// Spawn rules of the creatures the shard plays by itself (RFC-0019). Empty by default. With
    /// [`Self::explorers`] or [`Self::labyrinth`], those on facet 1, the Labyrinth's first floor,
    /// rise only as a cycle starts (RFC-0043 §5).
    pub creatures: Vec<CreatureSpawn>,
    /// Item types the shard defines (RFC-0021). Empty by default.
    pub item_types: Vec<ItemType>,
    /// Items the shard keeps lying on the ground, by type (RFC-0021). Empty by default.
    pub items: Vec<ItemPlacement>,
    /// The doors on facet 0 (RFC-0040 §1), those of the city's buildings among them. Empty by
    /// default.
    pub doors: Vec<Door>,
    /// Compiled BIM-lite buildings (`.dssbim`) to raise idempotently at boot (RFC-0065 §4). Empty
    /// by default.
    pub structures: Vec<StructurePlacement>,
    /// When `true`, Rafdonia's procedural city buildings are hydrated as live BIM-lite
    /// `Structure` entities (RFC-0065 Cycle 8 / Option 2). Defaults to `false`.
    pub rafdonia_bim_structures: bool,
    /// Where guards answer a "guards" call (RFC-0027). Empty by default: no guards anywhere.
    pub guarded: Vec<GuardedArea>,
    /// People the shard keeps at their posts, bankers among them (RFC-0026). Empty by default.
    pub npcs: Vec<NpcSpawn>,
    /// Which of [`Self::npcs`] think, who is asked for them and how often (RFC-0018 §4). Nobody
    /// by default; the plaza of Rafdonia names a few.
    pub minds: MindsConfig,
    /// The day of the townsfolk (RFC-0018 §1): where each is when it is not at its post. Empty by
    /// default; the plaza of Rafdonia brings its own, unless `keep_posts` says nobody leaves.
    pub routines: Vec<Routine>,
    /// Whether everybody of the plaza stays at its post all day.
    pub keep_posts: bool,
    /// Accounts and characters made at boot when missing; the characters through logged
    /// commands, so a replay from the boot checkpoint covers them (a test shard's testers,
    /// dss-client `testers/README.md`). Needs [`Self::db_path`] when not empty.
    pub seed_accounts: Vec<SeedAccount>,
    /// The season and light the shard shows (RFC-0024 §2): summer and the clock by default.
    pub sky: SkyConfig,
    /// Whether a player sees only whom it looks at, or is close to, with nothing in the way
    /// (`field_of_view.rs`, RFC-0066). `true` by default; without it, it sees everyone in its
    /// view range.
    pub field_of_view: bool,
    /// Whether every newly created character (and guest entering the world) gets a tamed,
    /// mountable horse beside it (issue #512). `true` by default.
    pub starter_horse: bool,
    /// Where the tester's box lies, a test aid: a box of bags with tools, resources, weapons,
    /// armor, bandages, potions, food and gold, with an anvil and a forge beside it, kept full
    /// (`tester_box.rs`). `None` by default; [`crate::TESTER_BOX_POS`] puts it by the birth tile.
    pub tester_box: Option<(Facet, Point3D)>,
    /// Whether characters entering the world are enlisted as explorers (RFC-0033 §6): a lethal
    /// blow knocks one out, with three charges, and the fourth fall is for good. It also gives
    /// each cycle of [`Self::labyrinth`] the first floor's creatures, whose kills may leave
    /// essences (`floor1.rs`, provisional numbers). `false` by default, so a character dies and
    /// rises at an ankh as before (RFC-0023 §6).
    pub explorers: bool,
    /// Where the Labyrinth's portals stand (RFC-0033 §2.2): with it, the shard opens a new
    /// cycle whenever none is running, and a player who steps onto an open portal goes down
    /// to the first floor. `None` by default: no cycles.
    pub labyrinth: Option<LabyrinthPlaza>,
    /// A test aid for load runs and testers: the most ticks each stretch of the Labyrinth's
    /// timetable lasts before the shard's tick leaps to the end of it (`hurry.rs`). `None` by
    /// default: a cycle takes its two hours. Needs [`Self::labyrinth`].
    pub labyrinth_hurry: Option<u16>,
    /// A test aid for testers and load runs: where everyone who goes down to the first floor
    /// arrives, in every cycle, instead of on a drawn tile. `None` by default, and a cycle in
    /// which nobody can stand there, or a tile off the cavern, draws as ever.
    pub labyrinth_landing: Option<Landing>,
}

/// Source of a configured building raised at shard boot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StructureSource {
    /// Compiled `.dssbim` bytes (RFC-0065 §4, kept until Cycle 23).
    Compiled(Vec<u8>),
    /// Ready `StructurePlan` produced from a `data/places/` building document (RFC-0067 §3, §7).
    Plan(StructurePlan),
}

/// A configured building placed on a facet at shard boot (RFC-0065 §4 / RFC-0067 §7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructurePlacement {
    /// Facet where the building stands.
    pub facet: Facet,
    /// Tile whose north-west corner the building's plan is measured from.
    pub origin: Point3D,
    /// Quarter turns clockwise about `origin` (`0..=3`).
    pub rotation: u8,
    /// Where the building's geometry comes from.
    pub(crate) source: StructureSource,
}

impl StructurePlacement {
    /// Creates a placement from compiled `.dssbim` bytes already in memory.
    #[must_use]
    pub const fn from_bytes(
        compiled: Vec<u8>,
        facet: Facet,
        origin: Point3D,
        rotation: u8,
    ) -> Self {
        Self {
            facet,
            origin,
            rotation,
            source: StructureSource::Compiled(compiled),
        }
    }

    /// Creates a placement from a [`StructurePlan`] already produced from a `data/places/`
    /// building document.
    #[must_use]
    pub const fn from_plan(
        plan: StructurePlan,
        facet: Facet,
        origin: Point3D,
        rotation: u8,
    ) -> Self {
        Self {
            facet,
            origin,
            rotation,
            source: StructureSource::Plan(plan),
        }
    }

    /// Reads a compiled `.dssbim` file from disk for raising at shard boot.
    ///
    /// # Errors
    /// Propagates any [`io::Error`] reading `path`.
    pub fn from_file(path: &Path, facet: Facet, origin: Point3D, rotation: u8) -> io::Result<Self> {
        let compiled = std::fs::read(path)?;
        Ok(Self::from_bytes(compiled, facet, origin, rotation))
    }
}

/// Where [`ShardConfig::labyrinth_landing`] takes those who go down to the first floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// Everyone around this tile.
    Tile(u16, u16),
    /// Each party in one of the creatures' nests, shared out among them all, so that a crowd
    /// wakes the floor and fights at once.
    Nests,
}

/// The plaza tiles where each cycle's portals stand (RFC-0033 §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabyrinthPlaza {
    /// The plaza's facet.
    pub facet: Facet,
    /// Where the Blue portal stands, and where the expelled come back.
    pub blue_at: Point3D,
    /// Where the Red portal stands.
    pub red_at: Point3D,
}

impl Default for ShardConfig {
    fn default() -> Self {
        Self {
            shard_name: "DSS".to_string(),
            net: NetConfig::default(),
            advertise_ip: None,
            tick_interval: Duration::from_millis(50),
            max_catch_up_ticks: 5,
            dev_accept_any_auth: true,
            auto_create_accounts: true,
            terrain: None,
            rafdonia: None,
            live_map: false,
            atlas: None,
            db_path: None,
            autosave_interval: Duration::from_secs(300),
            spawn: (Facet::Felucca, DEFAULT_SPAWN_POS),
            timeline: TimelineStart::default(),
            history_retention: Some(Retention::WEEK_THEN_DAILY),
            creatures: Vec::new(),
            item_types: Vec::new(),
            items: Vec::new(),
            doors: Vec::new(),
            structures: Vec::new(),
            rafdonia_bim_structures: false,
            guarded: Vec::new(),
            npcs: Vec::new(),
            minds: MindsConfig::default(),
            routines: Vec::new(),
            keep_posts: false,
            seed_accounts: Vec::new(),
            sky: SkyConfig::default(),
            field_of_view: true,
            starter_horse: true,
            tester_box: None,
            explorers: false,
            labyrinth: None,
            labyrinth_hurry: None,
            labyrinth_landing: None,
        }
    }
}

impl ShardConfig {
    /// Creates a [`ShardConfig`] bound to `bind_addr` with default shard settings.
    #[must_use]
    pub fn for_bind(bind_addr: SocketAddr) -> Self {
        let mut cfg = Self::default();
        cfg.net.bind_addr = bind_addr;
        cfg
    }
}
