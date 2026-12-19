//! Deterministic Ultima Online shard loop bridging `uo-net` events/commands and `uo-ecsr`.
//!
//! [`spawn_shard`] boots a real `uo-net` TCP server and runs a single-threaded deterministic
//! ECSR simulation loop so both `uo-server` and `uo-smoke --self-hosted` share the exact same
//! login, relay, character spawn, movement, war-mode, and speech pipeline.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use tracing::{debug, error, info, warn};
pub use uo_data::ClientData;
use uo_data::TileFlags;
use uo_db::{CommandRecord, DbError, LogEntry, Recovery, WorldDb};
use uo_ecsr::{
    ClaimControl, CommandRejection, Creature, DropTarget, EcsrWorld, Fact, GameCommand, ItemRoot,
    MobileSnapshot, RelationTarget, SkillValue, WorldSnapshot,
};
use uo_net::{NetCommand, NetConfig, NetEvent, SessionId, spawn_network_server};
use uo_protocol::{
    CharacterCreation, CharacterSlot, CityEntry, ClientPacket, DeleteCharacterRefusal, GroundItem,
    HEALTHBAR_POISON, LiftRejectReason, LoginPopup, LoginRejectReason, MobileItem, PacketReader,
    ServerPacket, ShardEntry, SkillEntry, StatusDetails, StatusRequest, WorldItemLayout,
};
use uo_types::{
    Capabilities, ClientVersion, Direction, Facet, Layer, MobileFlags, MoveSequence, Notoriety,
    Point3D, SKILL_CAP, SKILL_COUNT, STAT_CAP, Serial, SkillLock, Stat,
};

mod accounts;
mod appearance;
mod armor;
mod bank;
mod blacksmithy;
mod bodies;
pub mod chronicler;
mod combat;
mod command;
mod containers;
mod crafting;
mod creatures;
mod doors;
#[cfg(test)]
mod equivalence;
mod food;
mod gains;
mod guards;
mod harvest;
mod healing;
mod hiding;
mod history;
mod items;
mod law;
mod login_guard;
mod loot;
pub mod metrics;
pub mod minds;
mod moongates;
mod mounts;
mod npcs;
mod party;
mod pets;
mod poison;
mod regen;
mod regions;
mod replay;
mod sky;
mod smelting;
mod stacks;
mod taming;
mod targeting;
mod teleporters;
mod tester_box;
mod trade;
mod uses;
mod vendors;
mod weapons;
mod weather;
mod weight;

use accounts::{
    AfterCheck, CheckOutcome, CheckRequest, PasswordCheck, PasswordDigest, credential_problem,
    digests_match, password_digest,
};
pub use accounts::{SeedAccount, add_account, reset_password};
pub use chronicler::{CausalAudit, ChroniclerSidecar, verify_causal_record};
use command::CommandRules;
pub use command::MAX_MIND_STALENESS_TICKS;
pub use creatures::CreatureSpawn;
use creatures::Wander;
pub use history::{TimelineStart, WorldAtTick, branches, world_at_tick};
pub use items::{ItemPlacement, ItemType};
pub use law::GuardedArea;
use login_guard::{LoginGuard, Refusal};
pub use loot::{GOLD, Loot, gold_coin};
pub use metrics::{Histogram, MetricsLine, ShardMetrics};
pub use minds::{
    BudgetMetrics, CalibratedChoiceProvider, DigestItem, DigestMobile, DigestRelation,
    MindBudgetConfig, MindDecision, MindProvider, MindScheduler, ObservationDigest, RulesProvider,
    WakeEntry, WakeMetrics, WakeReason,
};
pub use npcs::{NpcRole, NpcSpawn, default_outfit};
pub use replay::{Divergence, ReplayReport, replay_op_log, replay_op_log_from};
pub use sky::{Season, SkyConfig};
pub use tester_box::TESTER_BOX_POS;
pub use uo_db::{Branch, Fork, Retention};
pub use uo_ecsr::{CreatureStats, DamageRange, Stats, Temper, WornLook, is_valid_prefab_name};
pub use vendors::{MAX_WARES, Purchase, Ware};

/// Default Felucca spawn point (Britain / New Haven plaza).
pub const DEFAULT_SPAWN_POS: Point3D = Point3D::new(1495, 1629, 10);
/// Default Area-of-Interest tile radius (Chebyshev distance) for movement and removal broadcasts.
pub const DEFAULT_AOI_RANGE: u16 = 18;

/// How many tiles away a player reaches to lift an item or drop it (ModernUO's 2; ClassicUO
/// lets the player try from 3 and shows the server's refusal).
pub const ITEM_REACH: u16 = 2;
/// Default speech hear radius (Chebyshev distance).
pub const DEFAULT_SPEECH_RANGE: u16 = 18;

/// Standard modern UO expansion bitmask sent in `0xB9` SupportedFeatures.
const SUPPORTED_FEATURES_FLAGS: u32 = 0x0003_801F;
/// Capability bits this shard uses (RFC-0017 §3). A session gets the bits it announced and
/// this set holds; each capability-gated feature adds its bit here when it lands. Until then the
/// answer is empty and every session keeps the vanilla limits.
const SHARD_CAPABILITIES: Capabilities = Capabilities::NONE;
/// Standard character list flags sent in `0xA9`.
const CHARACTER_LIST_FLAGS: u32 = 0x0000_0010;
/// Character slots per account, as the `0xA9` list shows them (RFC-0013).
const CHARACTER_SLOTS: u8 = 5;
/// Refused creations or deletions a connection may have before it is closed (RFC-0013 §5).
const MAX_REFUSED_CHARACTER_REQUESTS: u8 = 3;
/// Hue of what a poisoned mobile feels and shows (ModernUO `OnPoisoned`).
const POISON_HUE: u16 = 0x21;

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
    /// Spawn rules of the creatures the shard plays by itself (RFC-0019). Empty by default.
    pub creatures: Vec<CreatureSpawn>,
    /// Item types the shard defines (RFC-0021). Empty by default.
    pub item_types: Vec<ItemType>,
    /// Items the shard keeps lying on the ground, by type (RFC-0021). Empty by default.
    pub items: Vec<ItemPlacement>,
    /// Where guards answer a "guards" call (RFC-0027). Empty by default: no guards anywhere.
    /// [`GuardedArea::britain`] gives Britain.
    pub guarded: Vec<GuardedArea>,
    /// People the shard keeps at their posts, bankers among them (RFC-0026). Empty by default.
    pub npcs: Vec<NpcSpawn>,
    /// Accounts and characters made at boot when missing; the characters through logged
    /// commands, so a replay from the boot checkpoint covers them (a test shard's testers,
    /// notatree-cuo RFC-0002 §4). Needs [`Self::db_path`] when not empty.
    pub seed_accounts: Vec<SeedAccount>,
    /// The season and light the shard shows (RFC-0024 §2): summer and the clock by default.
    pub sky: SkyConfig,
    /// Where the tester's box lies, a test aid: a box of bags with tools, resources, weapons,
    /// armor, bandages, potions, food and gold, with an anvil and a forge beside it, kept full
    /// (`tester_box.rs`). `None` by default; [`TESTER_BOX_POS`] puts it by the birth tile.
    pub tester_box: Option<(Facet, Point3D)>,
}

impl Default for ShardConfig {
    fn default() -> Self {
        Self {
            shard_name: "NotATree UO".to_string(),
            net: NetConfig::default(),
            advertise_ip: None,
            tick_interval: Duration::from_millis(50),
            max_catch_up_ticks: 5,
            dev_accept_any_auth: true,
            auto_create_accounts: true,
            terrain: None,
            db_path: None,
            autosave_interval: Duration::from_secs(300),
            spawn: (Facet::Felucca, DEFAULT_SPAWN_POS),
            timeline: TimelineStart::default(),
            history_retention: Some(Retention::WEEK_THEN_DAILY),
            creatures: Vec::new(),
            item_types: Vec::new(),
            items: Vec::new(),
            guarded: Vec::new(),
            npcs: Vec::new(),
            seed_accounts: Vec::new(),
            sky: SkyConfig::default(),
            tester_box: None,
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

/// Opens the client data of Felucca from a UO install (`map0LegacyMUL.uop` or `map0.mul`,
/// `staidx0.mul`, `statics0.mul`, `tiledata.mul`).
///
/// # Errors
/// Missing or malformed client files, reported as [`io::ErrorKind::InvalidData`].
pub fn open_client_data(dir: &Path) -> io::Result<Arc<ClientData>> {
    ClientData::open(dir, &[Facet::Felucca])
        .map(Arc::new)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))
}

/// Opens the database and reads what recovery needs: the newest checkpoint and the facts
/// logged after it. The Flecs world itself is built on the shard thread (`build_world`):
/// `World` is `!Send`, so it never crosses threads.
/// Opens the world database, moves it to the timeline `timeline` asks for, and reads what
/// recovery needs.
fn open_db(
    db_path: Option<&Path>,
    timeline: TimelineStart,
) -> io::Result<(Option<WorldDb>, Option<Recovery>)> {
    let Some(path) = db_path else {
        if timeline == TimelineStart::default() {
            return Ok((None, None));
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "choosing a timeline branch or rewinding needs a database path",
        ));
    };
    let mut db = WorldDb::open_writer(path).map_err(|e| match e {
        DbError::InUse(_) => io::Error::new(io::ErrorKind::ResourceBusy, e.to_string()),
        e => invalid_data(format!("open {}: {e}", path.display())),
    })?;
    history::start_timeline(&mut db, timeline, path)?;
    let recovery = db
        .load_recovery()
        .map_err(|e| invalid_data(format!("load {}: {e}", path.display())))?;
    Ok((Some(db), recovery))
}

/// Builds the ECSR world on the shard thread and returns it with the tick it is at.
///
/// With a database, the newest checkpoint is restored and every fact logged after it is
/// replayed (RFC-0008 recovery), so a crash loses at most the tick that was running. The world
/// the shard starts from is then saved as a checkpoint (at tick 0 for a new database) and fact
/// recording is switched on. So every logged fact has a world to replay onto, and the ops after
/// the newest checkpoint never span a restart: a command replay ([`replay_op_log`]) never meets
/// a player who was online before a crash and is gone from the restarted world.
fn build_world(
    db: Option<&mut WorldDb>,
    recovery: Option<&Recovery>,
    db_path: Option<&Path>,
) -> io::Result<(EcsrWorld, u64)> {
    let path = || db_path.map(|p| p.display().to_string()).unwrap_or_default();
    let (mut world, tick) = match recovery {
        Some(recovery) => {
            let mut world = EcsrWorld::from_snapshot(&recovery.snapshot)
                .map_err(|e| invalid_data(format!("restore {}: {e}", path())))?;
            for logged in &recovery.facts {
                world.apply_fact(&logged.fact).map_err(|e| {
                    invalid_data(format!("replay op {} of {}: {e}", logged.id, path()))
                })?;
            }
            (world, recovery.tick)
        }
        None => (EcsrWorld::new(), 0),
    };
    if let Some(db) = db {
        db.save_checkpoint(&world.snapshot(), tick)
            .map_err(|e| invalid_data(format!("boot checkpoint of {}: {e}", path())))?;
        world.set_fact_recording(true);
    }
    if let Some(recovery) = recovery {
        info!(
            tick,
            checkpoint_tick = recovery.checkpoint.tick,
            replayed = recovery.facts.len(),
            "world recovered from the op-log"
        );
    }
    Ok((world, tick))
}

/// Applies `retention` to `db` and logs what it deleted, or why it could not.
fn compact(db: &mut WorldDb, retention: &Retention) {
    match db.compact_history(retention) {
        Ok(done) if done == uo_db::Compaction::default() => {}
        Ok(done) => info!(
            ops = done.ops_deleted,
            worlds = done.worlds_deleted,
            "old op-log history compacted"
        ),
        Err(err) => warn!(%err, "op-log history compaction failed"),
    }
}

fn invalid_data(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Whether `fact` concerns one of `mobiles` (as its subject or as a relation's target).
fn touches_any(fact: &Fact, mobiles: &BTreeSet<Serial>) -> bool {
    match fact {
        Fact::Spawn { serial, .. }
        | Fact::SpawnSocial { serial, .. }
        | Fact::Despawn { serial }
        | Fact::SetComponent { serial, .. }
        | Fact::RemoveComponent { serial, .. } => mobiles.contains(serial),
        Fact::AddRelation(relation) | Fact::RemoveRelation(relation) => {
            mobiles.contains(&relation.subject)
                || matches!(relation.target, RelationTarget::Entity(target) if mobiles.contains(&target))
        }
        Fact::DefineFaction { .. } | Fact::DefinePrefab { .. } | Fact::ReserveSerial { .. } => {
            false
        }
    }
}

/// Player mobiles that live only as long as their session. They are never persisted (see
/// `without_session_mobiles`), so their facts stay out of the op-log; their commands do not.
/// The shard and the command replay filter facts with the same rules.
#[derive(Debug, Default)]
struct SessionMobiles(BTreeSet<Serial>);

impl SessionMobiles {
    fn insert(&mut self, serial: Serial) {
        self.0.insert(serial);
    }

    #[cfg(test)]
    fn contains(&self, serial: &Serial) -> bool {
        self.0.contains(serial)
    }

    /// Starts tracking the mobile that an applied [`GameCommand::EnterWorld`] created.
    fn note(&mut self, command: &GameCommand, outcome: Result<Option<Serial>, CommandRejection>) {
        if let (GameCommand::EnterWorld { .. }, Ok(Some(serial))) = (command, outcome) {
            self.insert(serial);
        }
    }

    /// `facts` without those about session mobiles, which is what the op-log keeps. A session
    /// mobile's spawn is kept as a [`Fact::ReserveSerial`], so a world rebuilt from the log
    /// never hands its serial out again; its despawn ends its tracking.
    fn loggable(&mut self, facts: Vec<Fact>) -> Vec<Fact> {
        let mut logged = Vec::new();
        for fact in facts {
            if touches_any(&fact, &self.0) {
                match fact {
                    Fact::Spawn { serial, .. } => logged.push(Fact::ReserveSerial { serial }),
                    Fact::Despawn { serial } => {
                        self.0.remove(&serial);
                    }
                    _ => {}
                }
            } else {
                logged.push(fact);
            }
        }
        logged
    }
}

/// Removes online players (and every relation touching them) from a snapshot.
///
/// Until characters are bound to accounts by an ECSR relation, a player mobile only lives as
/// long as its session, so persisting it would leave unowned bodies behind on reload.
fn without_session_mobiles(
    mut snapshot: WorldSnapshot,
    online: &BTreeSet<Serial>,
) -> WorldSnapshot {
    snapshot.entities.retain(|e| !online.contains(&e.serial));
    snapshot.relations.retain(|r| {
        !online.contains(&r.subject)
            && !matches!(r.target, RelationTarget::Entity(target) if online.contains(&target))
    });
    snapshot
}

/// Handle to a running `uo-world` shard instance.
#[derive(Debug)]
pub struct ShardHandle {
    /// Actual bound TCP address (useful when binding `127.0.0.1:0`).
    pub local_addr: SocketAddr,
    shutdown_tx: watch::Sender<bool>,
    done_rx: Option<oneshot::Receiver<()>>,
    metrics_rx: watch::Receiver<ShardMetrics>,
}

impl ShardHandle {
    /// The shard's measurements (RFC-0022): a new snapshot every
    /// [`metrics::PUBLISH_EVERY_TICKS`] ticks and a last one after the shutdown save.
    #[must_use]
    pub fn metrics(&self) -> watch::Receiver<ShardMetrics> {
        self.metrics_rx.clone()
    }

    /// Triggers graceful shutdown of the shard loop and underlying TCP listener.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// Triggers graceful shutdown and awaits shard loop teardown.
    pub async fn shutdown_and_wait(mut self) {
        self.shutdown();
        if let Some(rx) = self.done_rx.take() {
            let _ = rx.await;
        }
    }
}

impl Drop for ShardHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Boots `uo-net` and spawns the deterministic `uo-world` ECSR shard loop on a dedicated thread.
pub async fn spawn_shard(mut config: ShardConfig) -> io::Result<ShardHandle> {
    let (mut db, recovery) = open_db(config.db_path.as_deref(), config.timeline)?;
    // Taken out of the config the loop keeps, so the plain passwords are dropped here, once
    // they are hashed into the accounts.
    let seed_accounts = std::mem::take(&mut config.seed_accounts);
    let seeds = match (&db, seed_accounts.is_empty()) {
        (_, true) => Vec::new(),
        (Some(db), false) => accounts::seed_accounts(db, &seed_accounts)?,
        (None, false) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seed accounts need a database path",
            ));
        }
    };

    // The shard thread builds the world first and reports the result, so a restore error
    // still fails `spawn_shard` before the network boots; it then waits for the network.
    let (ready_tx, ready_rx) = oneshot::channel::<io::Result<()>>();
    let (start_tx, start_rx) = oneshot::channel::<(uo_net::NetHandle, SocketAddr, Ipv4Addr)>();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (done_tx, done_rx) = oneshot::channel();
    let (metrics_tx, metrics_rx) = watch::channel(ShardMetrics::new(config.tick_interval));

    // A rule that loots gold needs the gold coin type (RFC-0023 §8).
    config.item_types = loot::with_gold(std::mem::take(&mut config.item_types), &config.creatures);
    let shard_config = config.clone();
    thread::Builder::new()
        .name("uo-world-loop".to_string())
        .spawn(move || {
            // Build everything the loop needs before reporting ready, so a failure here
            // is reported before the caller boots the network.
            let built = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .map_err(|err| io::Error::other(format!("uo-world runtime: {err}")))
                .and_then(|rt| {
                    build_world(
                        db.as_mut(),
                        recovery.as_ref(),
                        shard_config.db_path.as_deref(),
                    )
                    .map(|world| (rt, world))
                });
            drop(recovery);
            let (rt, (world, tick)) = match built {
                Ok(built) => {
                    let _ = ready_tx.send(Ok(()));
                    built
                }
                Err(err) => {
                    // Close the database before the caller sees the error.
                    drop(db);
                    let _ = ready_tx.send(Err(err));
                    let _ = done_tx.send(());
                    return;
                }
            };
            // Boot runs the retention too: a shard that was down for a while catches up here.
            if let (Some(db), Some(retention)) = (db.as_mut(), shard_config.history_retention) {
                compact(db, &retention);
            }
            rt.block_on(async move {
                // The caller drops `start_tx` if the network fails to boot.
                let Ok((net_handle, local_addr, advertise_ip)) = start_rx.await else {
                    return;
                };
                run_shard_loop(
                    shard_config,
                    local_addr,
                    advertise_ip,
                    net_handle,
                    LoopControl {
                        shutdown_rx,
                        metrics_tx,
                    },
                    Persistence { db, world, tick },
                    &seeds,
                )
                .await;
            });
            let _ = done_tx.send(());
        })?;

    ready_rx
        .await
        .map_err(|_| io::Error::other("uo-world thread exited before building the world"))??;

    let net_handle = spawn_network_server(config.net.clone()).await?;
    let local_addr = net_handle.local_addr;
    let advertise_ip = config
        .advertise_ip
        .unwrap_or_else(|| advertise_ipv4_for(local_addr));
    let shard_name = config.shard_name.clone();
    if let Err((net_handle, ..)) = start_tx.send((net_handle, local_addr, advertise_ip)) {
        net_handle.shutdown();
        return Err(io::Error::other(
            "uo-world thread exited before the network booted",
        ));
    }

    info!(%local_addr, %advertise_ip, %shard_name, "uo-world shard booted");

    Ok(ShardHandle {
        local_addr,
        shutdown_tx,
        done_rx: Some(done_rx),
        metrics_rx,
    })
}

#[derive(Debug, Clone)]
struct SessionState {
    username: String,
    client_version: ClientVersion,
    authenticated: bool,
    /// The logged-in account, with a database (RFC-0012); `None` for a guest.
    account: Option<u64>,
    /// Whether a password check for this session is running off the loop.
    checking_password: bool,
    /// The client's address, for the login limits.
    peer: Option<IpAddr>,
    /// Digest of the password the `0x80` login checked, handed on to the `0x91` (RFC-0012).
    login_digest: Option<PasswordDigest>,
    /// Character creations and deletions this connection had refused (RFC-0013 §5).
    refused_character_requests: u8,
    /// Wire movement sequence tracker (`255 -> 1` wrap; resets to `0` on `0x20` or `0x21`).
    expected_move_seq: MoveSequence,
    /// Containers this client opened (`0x24`), which get `0x25` and `0x1D` as items move.
    open_containers: BTreeSet<Serial>,
    /// The banker this player asked for its bank box, while the box is open (RFC-0025 §3).
    bank_with: Option<Serial>,
    /// Capability bits the client announced after `0x91`; the first announcement counts.
    announced_capabilities: Option<Capabilities>,
    /// Capability bits the server answered with and uses on this session (RFC-0017 §3).
    capabilities: Capabilities,
    /// Whether the capability answer went out (once per connection).
    capabilities_answered: bool,
    /// The global light level this client was last sent (`0x4F`), once in the world.
    light: Option<u8>,
    /// The region music this client was last sent (`0x6D`); `None` outside a region that has
    /// music.
    music: Option<u16>,
    /// The weather this client was last sent (`0x65`), `None` when it stands under no front.
    weather: Option<weather::Weather>,
    /// The moongate whose list this client was last sent and has not answered (RFC-0024 §6).
    moongate: Option<moongates::Gate>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            username: String::new(),
            client_version: ClientVersion::DEFAULT_CLASSIC_UO,
            authenticated: false,
            account: None,
            checking_password: false,
            peer: None,
            login_digest: None,
            refused_character_requests: 0,
            expected_move_seq: MoveSequence::INITIAL,
            open_containers: BTreeSet::new(),
            bank_with: None,
            announced_capabilities: None,
            capabilities: Capabilities::NONE,
            capabilities_answered: false,
            light: None,
            music: None,
            weather: None,
            moongate: None,
        }
    }
}

#[derive(Debug, Clone)]
struct PendingAuth {
    username: String,
    client_version: ClientVersion,
    /// The account whose password the `0x80` login checked, with a database.
    account: Option<u64>,
    /// Digest of that password: the `0x91` must carry the same one.
    digest: Option<PasswordDigest>,
    /// When the relay was handed out; it is good for [`AUTH_ID_TTL`].
    issued: Instant,
}

/// How long a relay `auth_id` handed out by `0xA0` may be used for the `0x91` game login.
const AUTH_ID_TTL: Duration = Duration::from_secs(30);

/// Something the shard loop applies between ticks, in arrival order.
#[derive(Debug)]
enum ShardEvent {
    /// A connection, packet or disconnection from `uo-net`.
    Net(NetEvent),
    /// A password check that finished off the loop.
    Password(PasswordCheck),
}

/// What the shard loop starts from: the database (if any), the world built on the shard
/// thread, and the tick that world is at.
struct Persistence {
    db: Option<WorldDb>,
    world: EcsrWorld,
    tick: u64,
}

struct ShardState {
    config: ShardConfig,
    local_addr: SocketAddr,
    advertise_ip: Ipv4Addr,
    world: EcsrWorld,
    db: Option<WorldDb>,
    sessions: BTreeMap<SessionId, SessionState>,
    pending_auth: BTreeMap<u32, PendingAuth>,
    session_to_serial: BTreeMap<SessionId, Serial>,
    serial_to_session: BTreeMap<Serial, SessionId>,
    commands_tx: mpsc::Sender<NetCommand>,
    /// Simulation clock: ticks completed since the world was created (RFC-0008 §1). Facts
    /// are logged with the number of the tick they happened in.
    tick: u64,
    /// Player mobiles spawned for a session, whose facts are not logged.
    session_mobiles: SessionMobiles,
    /// The first tick whose batch could be neither appended nor covered by a checkpoint. While
    /// set, nothing is appended until a checkpoint is written again, and that checkpoint marks
    /// the ticks from this one on as lost from the history.
    lost_since: Option<u64>,
    /// The running tick's op-log batch: each applied command with the facts it caused, and the
    /// facts no command caused. Written at the end of the tick; empty without a database.
    pending: Vec<LogEntry>,
    /// Events received since the last tick, in arrival order, each with its arrival `seq`.
    inbox: VecDeque<(u64, ShardEvent)>,
    next_seq: u64,
    /// Accounts with a character in the world, and the game session playing it. One session
    /// per account (RFC-0012).
    online_accounts: BTreeMap<u64, SessionId>,
    /// Where finished password checks are sent; the loop owns the receiver.
    checks_tx: mpsc::UnboundedSender<PasswordCheck>,
    checks_rx: mpsc::UnboundedReceiver<PasswordCheck>,
    /// Limits on password checks and account creation (RFC-0012).
    login_guard: LoginGuard,
    /// Where each creature is walking to (RFC-0019). Not world state: never saved or logged.
    wander: Wander,
    /// When each fighter swings next (RFC-0023). Not world state: never saved or logged.
    combat: combat::Combat,
    /// The regeneration planner (RFC-0023 §10): never saved.
    regen: regen::Regen,
    /// The poison planner (RFC-0029): never saved.
    poisons: poison::Poisons,
    /// Bandages being applied (basic parity front 8): never saved.
    bandaging: healing::Bandaging,
    /// Tamings under way (RFC-0032): never saved.
    taming: taming::Taming,
    /// When each pet steps next (RFC-0032): never saved.
    pets: pets::Pets,
    /// Harvest banks and harvests under way (RFC-0028 §1): never saved.
    harvesting: harvest::Harvesting,
    /// Craft menus open and crafts under way (RFC-0028 §3): never saved.
    crafting: crafting::Crafting,
    /// The target cursor each session has out (basic parity front 8): never saved.
    targets: BTreeMap<SessionId, targeting::Pending>,
    /// Id of the last target cursor sent.
    next_cursor: u32,
    /// The tick each mobile may drink a heal potion again (basic parity front 8): never saved.
    potion_ready: BTreeMap<Serial, u64>,
    /// The tick each mobile may use a skill again (basic parity front 8): never saved.
    skill_ready: BTreeMap<Serial, u64>,
    /// The tick the players online next grow hungrier (basic parity front 8).
    next_hunger_decay: u64,
    /// When each stat last rolled to gain (RFC-0015 §5). Not world state: never saved or logged.
    stat_gains: gains::StatGains,
    /// Crimes, attacks and guard calls (RFC-0027). Not world state: never saved or logged.
    law: law::Law,
    /// The guards on duty and when each leaves (RFC-0027). Never saved.
    guards: guards::Guards,
    /// The secure trades open between players (RFC-0030 §1): never saved.
    trades: trade::Trades,
    /// Parties and invitations out (RFC-0030 §3): session state, never saved.
    parties: party::Parties,
    /// What each vendor has left, by its place in `config.npcs` (RFC-0026 §4): never saved.
    vendor_stock: BTreeMap<usize, vendors::Stock>,
    /// The tick at which the spawner next tops the creature rules up.
    next_spawn_check: u64,
    /// The tick at which the shard next defines its item types and fills its placements.
    next_item_check: u64,
    /// The tick at which the shard next fills the tester's box.
    next_tester_box_check: u64,
    /// The tick at which the shard next looks at every player's light (RFC-0024 §2).
    next_light_check: u64,
    /// The tick at which the shard next looks at every player's weather (RFC-0024 §3).
    next_weather_check: u64,
    /// Which doors stand open (RFC-0024 §4); never saved.
    doors: doors::OpenDoors,
    /// What the shard measures about itself (RFC-0022). Write-only: the simulation never
    /// reads it.
    metrics: ShardMetrics,
    /// Pure fact-driven wake queue and protagonist homeostasis scheduler (RFC-0018).
    mind_scheduler: MindScheduler,
    /// Model-agnostic decision provider (RFC-0018 §4).
    mind_provider: ActiveMindProvider,
    /// Maximum coalesced mind dispatches served per tick.
    mind_dispatch_per_tick: usize,
}

#[derive(Debug, Clone)]
enum ActiveMindProvider {
    Rules(RulesProvider),
    Calibrated(CalibratedChoiceProvider),
}

impl MindProvider for ActiveMindProvider {
    fn provider_name(&self) -> &'static str {
        match self {
            Self::Rules(p) => p.provider_name(),
            Self::Calibrated(p) => p.provider_name(),
        }
    }

    fn release_name(&self) -> &'static str {
        match self {
            Self::Rules(p) => p.release_name(),
            Self::Calibrated(p) => p.release_name(),
        }
    }

    fn decide(&mut self, digest: &ObservationDigest) -> Option<MindDecision> {
        match self {
            Self::Rules(p) => p.decide(digest),
            Self::Calibrated(p) => p.decide(digest),
        }
    }
}

impl ShardState {
    fn new(
        config: ShardConfig,
        local_addr: SocketAddr,
        advertise_ip: Ipv4Addr,
        commands_tx: mpsc::Sender<NetCommand>,
        Persistence {
            db,
            mut world,
            tick,
        }: Persistence,
    ) -> Self {
        if !world.minds().is_empty() && !world.is_recording_facts() {
            world.set_fact_recording(true);
        }
        let (checks_tx, checks_rx) = mpsc::unbounded_channel();
        let metrics = ShardMetrics::new(config.tick_interval);
        Self {
            config,
            local_addr,
            advertise_ip,
            world,
            db,
            sessions: BTreeMap::new(),
            pending_auth: BTreeMap::new(),
            session_to_serial: BTreeMap::new(),
            serial_to_session: BTreeMap::new(),
            commands_tx,
            tick,
            session_mobiles: SessionMobiles::default(),
            lost_since: None,
            pending: Vec::new(),
            inbox: VecDeque::new(),
            next_seq: 0,
            online_accounts: BTreeMap::new(),
            checks_tx,
            checks_rx,
            login_guard: LoginGuard::default(),
            wander: Wander::default(),
            combat: combat::Combat::default(),
            regen: regen::Regen::default(),
            poisons: poison::Poisons::default(),
            bandaging: healing::Bandaging::default(),
            taming: taming::Taming::default(),
            pets: pets::Pets::default(),
            harvesting: harvest::Harvesting::default(),
            crafting: crafting::Crafting::default(),
            targets: BTreeMap::new(),
            next_cursor: 0,
            potion_ready: BTreeMap::new(),
            skill_ready: BTreeMap::new(),
            next_hunger_decay: food::HUNGER_DECAY_TICKS,
            stat_gains: gains::StatGains::default(),
            law: law::Law::default(),
            guards: guards::Guards::default(),
            trades: trade::Trades::default(),
            parties: party::Parties::default(),
            vendor_stock: BTreeMap::new(),
            next_spawn_check: 0,
            next_item_check: 0,
            next_tester_box_check: 0,
            next_light_check: 0,
            next_weather_check: 0,
            doors: doors::OpenDoors::default(),
            metrics,
            mind_scheduler: MindScheduler::new(),
            mind_provider: ActiveMindProvider::Calibrated(CalibratedChoiceProvider::new(
                0x0018_2026,
                MindBudgetConfig::default(),
            )),
            mind_dispatch_per_tick: 16,
        }
    }

    /// A snapshot of the metrics with the gauges set from the world as it is now.
    fn metrics_snapshot(&mut self) -> ShardMetrics {
        self.metrics.set_gauges(
            self.tick,
            self.sessions.len(),
            self.serial_to_session.len(),
            self.world.census(),
        );
        self.metrics.clone()
    }

    /// Saves the world (minus guest mobiles) as a checkpoint at the current tick when a
    /// database is configured, and reports whether it was written. Facts are flushed at the
    /// end of every tick, so the checkpoint contains every fact logged so far. A written
    /// checkpoint also ends a gap in the log (`lost_since`) and records it, so the lost ticks
    /// are never rebuilt without their facts.
    fn save_world(&mut self) -> bool {
        let Some(db) = self.db.as_mut() else {
            return false;
        };
        let snapshot = without_session_mobiles(self.world.snapshot(), &self.session_mobiles.0);
        let saved = match self.lost_since {
            Some(first_lost) => {
                db.save_checkpoint_after_lost_ticks(&snapshot, self.tick, first_lost)
            }
            None => db.save_checkpoint(&snapshot, self.tick),
        };
        match saved {
            Ok(checkpoint) => {
                debug!(
                    entities = snapshot.entities.len(),
                    tick = checkpoint.tick,
                    last_op = checkpoint.last_op_id,
                    "world checkpoint saved"
                );
                if let Some(first_lost) = self.lost_since.take() {
                    info!(
                        tick = checkpoint.tick,
                        first_lost, "op-log resumed after a checkpoint"
                    );
                }
                true
            }
            Err(err) => {
                // While the log is broken this is retried every tick: report it only once.
                if self.lost_since.is_none() {
                    error!(%err, "world save failed");
                }
                false
            }
        }
    }

    /// Applies the configured history retention to the database, if any. Each run after an
    /// autosave deletes only what aged out since the last one, so it stays short. A failure is
    /// logged and retried after the next autosave: it never stops the shard.
    fn compact_history(&mut self) {
        let (Some(db), Some(retention)) = (self.db.as_mut(), self.config.history_retention) else {
            return;
        };
        compact(db, &retention);
    }

    /// Applies `command` to the world and adds it, with its outcome and the facts it caused, to
    /// the running tick's op-log batch. Returns the mobile it created, if any. This and
    /// `progress` are the only ways the shard changes the world.
    fn apply_command(&mut self, command: GameCommand) -> Result<Option<Serial>, CommandRejection> {
        self.metrics.commands_applied += 1;
        // Facts recorded before the command are not its effects.
        self.collect_uncaused_facts();
        if matches!(command, GameCommand::AssignMind { .. }) && !self.world.is_recording_facts() {
            self.world.set_fact_recording(true);
        }
        let rules = CommandRules {
            terrain: self.config.terrain.as_deref(),
            spawn: self.config.spawn,
            tick: self.tick.saturating_add(1),
        };
        let result = command::execute(&mut self.world, rules, &command);
        self.session_mobiles.note(&command, result);
        if result.is_ok()
            && let Some(mobile) = regen::watched_by(&command)
        {
            self.regen.watch(mobile);
        }
        if result.is_ok() {
            self.poisons.note(&self.world, &command, self.tick);
        }
        let facts = if self.world.is_recording_facts() {
            self.take_logged_facts()
        } else {
            Vec::new()
        };
        if self.db.is_none() {
            return result;
        }
        self.pending.push(LogEntry {
            command: Some(CommandRecord {
                command,
                result: result.map(|_| ()),
            }),
            facts,
        });
        result
    }

    /// Adds the facts recorded since the last command (if any) to the batch, with no cause.
    fn collect_uncaused_facts(&mut self) {
        if !self.world.is_recording_facts() {
            return;
        }
        let facts = self.take_logged_facts();
        if !facts.is_empty() && self.db.is_some() {
            self.pending.push(LogEntry {
                command: None,
                facts,
            });
        }
    }

    /// Drains the recorded facts, feeding the raw stream to [`MindScheduler`] before filtering
    /// out guest/session mobiles for op-log persistence (RFC-0018 §2).
    fn take_logged_facts(&mut self) -> Vec<Fact> {
        let facts = self.world.drain_facts();
        if !facts.is_empty() {
            self.mind_scheduler
                .observe_facts(&facts, self.tick.saturating_add(1), &self.world);
        }
        if self.db.is_some() {
            self.session_mobiles.loggable(facts)
        } else {
            Vec::new()
        }
    }

    /// Appends the batch of the tick that just ran (its commands, the facts they caused, then
    /// the facts no command caused) to the op-log.
    ///
    /// If the append fails, a checkpoint is saved instead, so recovery never replays a log
    /// with a gap in it. If that fails too, the log is marked broken: nothing more is appended
    /// (a later fact could depend on the lost batch) and every tick retries the checkpoint
    /// until one is written. Recovery meanwhile still finds a consistent prefix of the log.
    fn flush_tick(&mut self) {
        self.collect_uncaused_facts();
        let entries = std::mem::take(&mut self.pending);
        let Some(db) = self.db.as_mut() else {
            return;
        };
        if self.lost_since.is_some() {
            self.save_world();
            return;
        }
        self.metrics.oplog_entries += u64::try_from(entries.len()).unwrap_or(u64::MAX);
        if let Err(err) = db.append_tick(self.tick, &entries) {
            error!(%err, tick = self.tick, "op-log append failed; saving a checkpoint instead");
            if !self.save_world() {
                error!(
                    tick = self.tick,
                    "op-log stopped until a checkpoint can be saved; retrying every tick"
                );
                self.lost_since = Some(self.tick);
            }
        }
    }

    /// A fresh relay `auth_id`: random, so one client's id says nothing about another's
    /// (RFC-0012). Expired relays are dropped first.
    fn next_auth_id(&mut self) -> u32 {
        self.forget_expired_auth();
        loop {
            let candidate = accounts::random_u32();
            if is_valid_auth_id(candidate) && !self.pending_auth.contains_key(&candidate) {
                return candidate;
            }
        }
    }

    fn forget_expired_auth(&mut self) {
        let now = Instant::now();
        self.pending_auth
            .retain(|_, p| now.saturating_duration_since(p.issued) < AUTH_ID_TTL);
    }

    /// Sends `0x20` DrawGamePlayer and atomically resets the session's expected move sequence to `0`
    /// (ClassicUO unconditionally calls `Walker.DenyWalk(0xFF)` upon receiving `0x20`).
    async fn send_draw_game_player(&mut self, session: SessionId, snapshot: &MobileSnapshot) {
        self.sessions.entry(session).or_default().expected_move_seq = MoveSequence::INITIAL;
        self.send_packet(
            session,
            ServerPacket::DrawGamePlayer {
                serial: snapshot.serial,
                body: snapshot.body,
                hue: snapshot.hue,
                flags: mobile_flags(snapshot, self.version_of(session)),
                pos: snapshot.pos,
                direction: snapshot.direction,
            },
        )
        .await;
        self.send_poison_bar(session, snapshot).await;
    }

    /// `0x17` with `mobile`'s poison to a session whose client reads poison from it (from
    /// `7.0.0.0`, RFC-0029 §4), when `mobile` is poisoned. Older clients see it in the mobile
    /// flags.
    async fn send_poison_bar(&self, session: SessionId, mobile: &MobileSnapshot) {
        if !mobile.poisoned || !self.version_of(session).stygian_abyss() {
            return;
        }
        let value = self
            .world
            .poison_of(mobile.serial)
            .map_or(0, |level| level.saturating_add(1));
        self.send_packet(
            session,
            ServerPacket::Healthbar {
                serial: mobile.serial,
                color: HEALTHBAR_POISON,
                value,
            },
        )
        .await;
    }

    async fn send_packet(&self, session: SessionId, packet: ServerPacket) {
        if let Err(err) = self
            .commands_tx
            .send(NetCommand::Send { session, packet })
            .await
        {
            warn!(?session, %err, "failed to enqueue outbound server packet");
        }
    }

    async fn disconnect(&self, session: SessionId, reason: impl Into<String>) {
        let _ = self
            .commands_tx
            .send(NetCommand::Disconnect {
                session,
                reason: reason.into(),
            })
            .await;
    }

    /// Queues an event for the next tick, stamping its arrival order. Never touches the world.
    fn enqueue(&mut self, event: NetEvent) {
        self.push_event(ShardEvent::Net(event));
    }

    /// Queues a finished password check, like a network event.
    fn enqueue_check(&mut self, check: PasswordCheck) {
        self.push_event(ShardEvent::Password(check));
    }

    fn push_event(&mut self, event: ShardEvent) {
        self.inbox.push_back((self.next_seq, event));
        self.next_seq += 1;
    }

    /// Logs out every character the world has online, and returns how many there were. At
    /// boot, only a shard that stopped without logging its players out (a crash) leaves any,
    /// and nobody plays them now; at shutdown, it saves everyone logged out.
    fn log_out_characters(&mut self) -> usize {
        let online: Vec<Serial> = self
            .world
            .characters()
            .into_iter()
            .filter(|(_, character)| character.online)
            .map(|(serial, _)| serial)
            .collect();
        for &mobile in &online {
            info!(%mobile, "logging out a character");
            let _ = self.apply_command(GameCommand::LogOut { mobile });
        }
        online.len()
    }

    /// Makes the characters of the seed accounts that are missing (an account's character of
    /// that name), offline at the spawn point, through logged `CreateCharacter` commands. A
    /// name another account's character has, or a full account, is skipped with a warning.
    fn seed_characters(&mut self, seeds: &[(u64, Vec<String>)]) {
        for (account, names) in seeds {
            for name in names {
                let name = appearance::tidy_name(name);
                let mine = self
                    .world
                    .characters_of(*account)
                    .into_iter()
                    .any(|(_, serial)| {
                        self.world
                            .mobile_snapshot(serial)
                            .is_ok_and(|mobile| mobile.name.eq_ignore_ascii_case(&name))
                    });
                if mine {
                    continue;
                }
                if let Some(popup) = appearance::name_refusal(&name).or_else(|| {
                    self.name_taken(&name)
                        .then_some(LoginPopup::CharacterExists)
                }) {
                    warn!(account, %name, ?popup, "seed character not made");
                    continue;
                }
                let used: BTreeSet<u8> = self
                    .world
                    .characters_of(*account)
                    .into_iter()
                    .map(|(slot, _)| slot)
                    .collect();
                let Some(slot) = (0..CHARACTER_SLOTS).find(|slot| !used.contains(slot)) else {
                    warn!(account, %name, "seed character not made: every slot is taken");
                    continue;
                };
                let request = CharacterCreation {
                    name: name.clone(),
                    strength: 45,
                    dexterity: 35,
                    intelligence: 10,
                    skin_hue: 1020,
                    hair_graphic: 0x203B,
                    hair_hue: 1120,
                    shirt_hue: 0x0030,
                    pants_hue: 0x0040,
                    ..CharacterCreation::default()
                };
                let look = appearance::settle_look(&request, ClientVersion::DEFAULT_CLASSIC_UO);
                match self.apply_command(GameCommand::CreateCharacter {
                    account: *account,
                    slot,
                    name: name.clone(),
                    look: Some(look),
                }) {
                    Ok(_) => info!(account, slot, %name, "seed character made"),
                    Err(rejection) => warn!(account, %name, ?rejection, "seed character not made"),
                }
            }
        }
    }

    /// Runs one simulation tick: applies every queued event in arrival order, then advances
    /// the Flecs world by the fixed `dt_secs` (RFC-0008 §2).
    ///
    /// Each step is timed as a named phase of [`ShardMetrics::phases_us`] (RFC-0022); a new
    /// step gets a phase of its own.
    async fn run_tick(&mut self, dt_secs: f32) {
        let start = std::time::Instant::now();
        let mut lap = start;
        while let Some((_seq, event)) = self.inbox.pop_front() {
            self.metrics.events_applied += 1;
            match event {
                ShardEvent::Net(event) => self.handle_event(event).await,
                ShardEvent::Password(check) => self.handle_password_check(check).await,
            }
        }
        self.metrics.lap("events", &mut lap);
        self.run_trades().await;
        self.run_parties().await;
        self.run_items().await;
        self.run_tester_box().await;
        self.metrics.lap("items", &mut lap);
        self.run_creatures().await;
        self.metrics.lap("creatures", &mut lap);
        self.run_law().await;
        self.metrics.lap("law", &mut lap);
        self.run_combat().await;
        self.metrics.lap("combat", &mut lap);
        self.run_regen().await;
        self.metrics.lap("regen", &mut lap);
        self.run_poison().await;
        self.metrics.lap("poison", &mut lap);
        self.run_targets().await;
        self.run_bandages().await;
        self.run_taming().await;
        self.run_harvests().await;
        self.run_crafts().await;
        self.run_hunger();
        self.metrics.lap("uses", &mut lap);
        self.run_sky().await;
        self.run_weather().await;
        self.run_doors().await;
        self.metrics.lap("sky", &mut lap);
        self.run_chemistry().await;
        self.metrics.lap("chemistry", &mut lap);
        self.run_minds().await;
        self.metrics.lap("minds", &mut lap);
        self.world.progress(dt_secs);
        self.metrics.lap("progress", &mut lap);
        self.tick += 1;
        self.flush_tick();
        self.metrics.lap("oplog", &mut lap);
        self.metrics.finish_tick(start);
    }

    async fn run_chemistry(&mut self) {
        if self.world.has_active_chemistry() {
            let _ = self.apply_command(GameCommand::StepChemistryTick { tick: self.tick });
        }
    }

    async fn handle_event(&mut self, event: NetEvent) {
        match event {
            NetEvent::Connected { session, peer } => {
                debug!(?session, %peer, "shard registered session");
                self.sessions.insert(
                    session,
                    SessionState {
                        peer: Some(peer.ip()),
                        ..SessionState::default()
                    },
                );
            }
            NetEvent::Packet {
                session,
                client_version,
                packet,
            } => {
                self.handle_packet(session, client_version, packet).await;
            }
            NetEvent::Disconnected { session, reason } => {
                debug!(?session, %reason, "shard handling session disconnect");
                self.handle_disconnect(session).await;
            }
        }
    }

    async fn handle_packet(
        &mut self,
        session: SessionId,
        net_client_version: ClientVersion,
        packet: ClientPacket,
    ) {
        match packet {
            ClientPacket::SeedExtended { seed, version } => {
                debug!(?session, seed = format_args!("0x{seed:08X}"), %version, "0xEF seed received");
                let state = self.sessions.entry(session).or_default();
                state.client_version = version;
            }
            ClientPacket::AccountLogin {
                username,
                password,
                next_login_key: _,
            } => {
                let effective_user = username.trim().to_string();
                if effective_user.is_empty() {
                    warn!(
                        ?session,
                        "rejected 0x80 account login with empty username (ClassicUO requires non-empty Account)"
                    );
                    self.send_packet(
                        session,
                        ServerPacket::AccountLoginRejected {
                            reason: LoginRejectReason::Invalid,
                        },
                    )
                    .await;
                    self.disconnect(session, "empty username").await;
                    return;
                }
                debug!(?session, username = %effective_user, "0x80 account login");
                if self.has_logged_in(session) {
                    warn!(?session, "rejected a second login on one connection");
                    self.disconnect(session, "second login").await;
                    return;
                }
                let state = self.sessions.entry(session).or_default();
                state.username = effective_user.clone();

                if self.db.is_some() {
                    self.begin_password_check(
                        session,
                        effective_user,
                        password,
                        AfterCheck::ServerList,
                    )
                    .await;
                } else {
                    self.send_server_list(session).await;
                }
            }
            ClientPacket::SelectServer { shard_index } => {
                debug!(?session, shard_index, "0xA0 select server");
                let (username, client_version, account, digest) = self
                    .sessions
                    .get(&session)
                    .map(|s| {
                        (
                            s.username.clone(),
                            s.client_version,
                            s.account,
                            s.login_digest,
                        )
                    })
                    .unwrap_or_else(|| ("Adventurer".to_string(), net_client_version, None, None));
                if self.db.is_some() && account.is_none() {
                    warn!(?session, "rejected 0xA0 before the account login passed");
                    self.reject_login(session, LoginRejectReason::Invalid, "no account login")
                        .await;
                    return;
                }

                let auth_id = self.next_auth_id();
                self.pending_auth.insert(
                    auth_id,
                    PendingAuth {
                        username,
                        client_version,
                        account,
                        digest,
                        issued: Instant::now(),
                    },
                );

                self.send_packet(
                    session,
                    ServerPacket::PlayServerRelay {
                        address: self.advertise_ip,
                        port: self.local_addr.port(),
                        auth_id,
                    },
                )
                .await;
            }
            ClientPacket::GameServerLogin {
                auth_id,
                username,
                password,
            } => {
                self.handle_game_server_login(
                    session,
                    auth_id,
                    username,
                    password,
                    net_client_version,
                )
                .await;
            }
            ClientPacket::ClientVersionReport { version } => {
                if let Ok(parsed) = version.parse::<ClientVersion>() {
                    debug!(?session, %parsed, "0xBD client version updated");
                    let state = self.sessions.entry(session).or_default();
                    state.client_version = parsed;
                }
            }
            ClientPacket::LoginCharacter {
                name,
                client_flags: _,
                slot,
                client_ip: _,
            } => {
                if !self.plays_account_or_guest(session) {
                    warn!(
                        ?session,
                        "rejected 0x5D before a game login for the account"
                    );
                    self.disconnect(session, "no account login").await;
                    return;
                }
                self.handle_login_character(session, name, slot).await;
            }
            ClientPacket::CreateCharacter(request) => {
                if !self.plays_account_or_guest(session) {
                    warn!(?session, "rejected character creation before a game login");
                    self.disconnect(session, "no account login").await;
                    return;
                }
                self.handle_create_character(session, request).await;
            }
            ClientPacket::DeleteCharacter {
                password,
                index,
                client_ip: _,
            } => {
                if !self.plays_account_or_guest(session) {
                    warn!(?session, "rejected character deletion before a game login");
                    self.disconnect(session, "no account login").await;
                    return;
                }
                self.handle_delete_character(session, &password, index)
                    .await;
            }
            ClientPacket::Ping { sequence } => {
                self.send_packet(session, ServerPacket::PingAck { sequence })
                    .await;
            }
            ClientPacket::MoveRequest {
                direction,
                running,
                sequence,
                fastwalk_key: _,
            } => {
                self.handle_move_request(session, direction, running, sequence)
                    .await;
            }
            ClientPacket::ResyncRequest => {
                self.handle_resync_request(session).await;
            }
            ClientPacket::WarModeRequest { war_mode } => {
                self.handle_war_mode(session, war_mode).await;
            }
            ClientPacket::AttackRequest { serial } => {
                self.handle_attack_request(session, serial).await;
            }
            ClientPacket::StatusRequest { request, serial } => {
                self.handle_status_request(session, request, serial).await;
            }
            packet @ ClientPacket::TextCommand { .. } => {
                if let Some(skill) = packet.used_skill() {
                    self.handle_use_skill(session, skill).await;
                } else {
                    debug!(?session, ?packet, "0x12 text command ignored");
                }
            }
            ClientPacket::SkillLockRequest { skill, lock } => {
                self.handle_skill_lock(session, skill, lock).await;
            }
            ClientPacket::StatLockRequest { stat, lock } => {
                self.handle_stat_lock(session, stat, lock).await;
            }
            ClientPacket::SingleClick { serial } => {
                self.handle_single_click(session, serial).await;
            }
            packet @ ClientPacket::TargetResponse { .. } => {
                self.handle_target_response(session, packet).await;
            }
            ClientPacket::DoubleClick { serial, paperdoll } => {
                self.handle_double_click(session, serial, paperdoll).await;
            }
            ClientPacket::GumpResponse {
                serial,
                gump_id,
                button,
                switches,
                ..
            } => {
                if gump_id == moongates::GUMP_ID {
                    self.answer_moongate(session, serial, button, &switches)
                        .await;
                } else if gump_id == crafting::CRAFT_GUMP {
                    self.answer_craft_menu(session, serial, button).await;
                } else {
                    debug!(?session, %serial, gump_id, "0xB1 to a gump this shard never sends");
                }
            }
            ClientPacket::UnicodeSpeechRequest {
                speech_type,
                hue,
                font,
                lang,
                keywords,
                text,
            } => {
                let shouts_guards = keywords.contains(&law::GUARDS_KEYWORD)
                    || text.to_ascii_lowercase().contains("guards");
                self.handle_unicode_speech(session, speech_type, hue, font, lang, text)
                    .await;
                if shouts_guards && let Some(&caller) = self.session_to_serial.get(&session) {
                    self.call_guards(caller).await;
                }
            }
            ClientPacket::Capabilities { announced } => {
                self.handle_capabilities(session, announced).await;
            }
            ClientPacket::SecureTrade { container, action } => {
                self.handle_trade_action(session, container, action).await;
            }
            ClientPacket::Party(request) => {
                self.handle_party_request(session, request).await;
            }
            ClientPacket::GeneralInfo {
                subcommand,
                payload,
            } => {
                debug!(
                    ?session,
                    subcommand = format_args!("0x{subcommand:04X}"),
                    len = payload.len(),
                    "0xBF general info ignored"
                );
            }
            ClientPacket::Unknown {
                packet_id: 0x07,
                raw,
            } => {
                self.handle_lift_request(session, &raw).await;
            }
            ClientPacket::Unknown {
                packet_id: 0x08,
                raw,
            } => {
                self.handle_drop_request(session, net_client_version, &raw)
                    .await;
            }
            ClientPacket::Unknown {
                packet_id: 0x3B,
                raw,
            } => {
                self.handle_buy_order(session, &raw).await;
            }
            ClientPacket::Unknown {
                packet_id: 0x9F,
                raw,
            } => {
                self.handle_sell_order(session, &raw).await;
            }
            ClientPacket::Unknown {
                packet_id: 0x13,
                raw,
            } => {
                self.handle_equip_request(session, net_client_version, &raw)
                    .await;
            }
            ClientPacket::Unknown { packet_id, raw } => {
                debug!(
                    ?session,
                    packet_id = format_args!("0x{packet_id:02X}"),
                    len = raw.len(),
                    "unhandled client packet ignored"
                );
            }
        }
    }

    async fn handle_game_server_login(
        &mut self,
        session: SessionId,
        auth_id: u32,
        username: String,
        password: String,
        net_client_version: ClientVersion,
    ) {
        if self.has_logged_in(session) {
            warn!(?session, "rejected a second game login on one connection");
            self.disconnect(session, "second login").await;
            return;
        }
        self.forget_expired_auth();
        let resolved = if let Some(pending) = self.pending_auth.remove(&auth_id) {
            if self.db.is_some() && !relay_matches(&pending, &username, &password) {
                warn!(
                    ?session,
                    "rejected 0x91: account or password differs from the 0x80 login"
                );
                self.reject_login(session, LoginRejectReason::BadPassword, "relay mismatch")
                    .await;
                return;
            }
            let final_user = if !pending.username.trim().is_empty() {
                Some(pending.username)
            } else if !username.trim().is_empty() {
                Some(username.trim().to_string())
            } else {
                None
            };
            final_user
                .filter(|_| self.db.is_none() || pending.account.is_some())
                .map(|user| (user, pending.client_version, pending.account))
        } else if self.config.dev_accept_any_auth && auth_id != 0 {
            let trimmed = username.trim();
            if trimmed.is_empty() {
                None
            } else if self.db.is_some() {
                // No `0x80` checked a password on this path, so this login does.
                self.sessions.entry(session).or_default().username = trimmed.to_string();
                self.begin_password_check(
                    session,
                    trimmed.to_string(),
                    password,
                    AfterCheck::GameLogin {
                        client_version: net_client_version,
                    },
                )
                .await;
                return;
            } else {
                Some((trimmed.to_string(), net_client_version, None))
            }
        } else {
            None
        };

        if self.db.is_some() && resolved.is_some() {
            // The relay matched the `0x80` password; deleting a character asks for it again.
            self.sessions.entry(session).or_default().login_digest =
                Some(password_digest(&password));
        }
        let Some((account_name, version, account)) = resolved else {
            warn!(
                ?session,
                auth_id = format_args!("0x{auth_id:08X}"),
                "rejected invalid 0x91 auth_id"
            );
            self.reject_login(session, LoginRejectReason::BadComm, "invalid auth_id")
                .await;
            return;
        };

        self.finish_game_login(session, account_name, version, account)
            .await;
    }

    /// Answers a `0x80` login with the server list (`0xA8`).
    async fn send_server_list(&mut self, session: SessionId) {
        let server_list = ServerPacket::ServerList {
            flags: 0x5D,
            servers: vec![ShardEntry {
                index: 0,
                name: self.config.shard_name.clone(),
                full_percent: 0,
                time_zone: 0,
                address: self.advertise_ip,
            }],
        };
        self.send_packet(session, server_list).await;
    }

    /// Rejects a login with `reason` (`0x82`) and closes the session.
    async fn reject_login(
        &mut self,
        session: SessionId,
        reason: LoginRejectReason,
        why: &'static str,
    ) {
        self.send_packet(session, ServerPacket::AccountLoginRejected { reason })
            .await;
        self.disconnect(session, why).await;
    }

    /// Looks `username` up and starts the password work its login needs, off the loop
    /// (RFC-0012). The result comes back as a [`PasswordCheck`]; see
    /// [`ShardState::handle_password_check`]. Needs a database.
    /// Whether `session` already logged in to an account or the game: a connection logs in
    /// once (RFC-0012).
    fn has_logged_in(&self, session: SessionId) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|s| s.account.is_some() || s.authenticated)
            || self.session_to_serial.contains_key(&session)
    }

    async fn begin_password_check(
        &mut self,
        session: SessionId,
        username: String,
        password: String,
        after: AfterCheck,
    ) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        if self.has_logged_in(session) {
            warn!(?session, "rejected a second login on one connection");
            self.disconnect(session, "second login").await;
            return;
        }
        if self
            .sessions
            .get(&session)
            .is_some_and(|s| s.checking_password)
        {
            debug!(
                ?session,
                "ignored a second login while a password check runs"
            );
            return;
        }
        let address = self.sessions.get(&session).and_then(|s| s.peer);
        let now = std::time::Instant::now();
        match self.login_guard.admit(&username, address, now) {
            Ok(()) => {}
            Err(Refusal::Busy) => {
                info!(?session, %username, "rejected login: too many password checks running");
                self.reject_login(session, LoginRejectReason::BadComm, "login busy")
                    .await;
                return;
            }
            Err(Refusal::TooManyFailures) => {
                info!(?session, %username, "rejected login: too many wrong passwords");
                self.reject_login(session, LoginRejectReason::Blocked, "too many failures")
                    .await;
                return;
            }
        }
        let request = match db.find_account(&username) {
            Ok(Some(account)) => {
                if account_id(&account).is_some_and(|id| self.online_accounts.contains_key(&id)) {
                    info!(?session, %username, "rejected login: account already in the world");
                    self.reject_login(session, LoginRejectReason::InUse, "account in use")
                        .await;
                    return;
                }
                match account.password_hash {
                    Some(hash) => CheckRequest::Verify { hash },
                    None => CheckRequest::SetPassword,
                }
            }
            Ok(None) if self.config.auto_create_accounts => {
                if let Some(problem) = credential_problem(&username) {
                    info!(?session, %username, problem, "rejected new account name");
                    self.reject_login(session, LoginRejectReason::Invalid, "bad account name")
                        .await;
                    return;
                }
                if !self.login_guard.may_create(address, now) {
                    info!(?session, %username, "rejected login: address created enough accounts");
                    self.reject_login(session, LoginRejectReason::Blocked, "too many accounts")
                        .await;
                    return;
                }
                CheckRequest::Create
            }
            Ok(None) => {
                info!(?session, %username, "rejected login: no such account");
                self.reject_login(session, LoginRejectReason::Invalid, "no such account")
                    .await;
                return;
            }
            Err(err) => {
                error!(?session, %username, %err, "account lookup failed");
                self.reject_login(session, LoginRejectReason::BadComm, "account lookup failed")
                    .await;
                return;
            }
        };
        if password.is_empty() && !matches!(request, CheckRequest::Verify { .. }) {
            info!(?session, %username, "rejected login: a new password cannot be empty");
            self.reject_login(session, LoginRejectReason::Invalid, "empty password")
                .await;
            return;
        }
        let state = self.sessions.entry(session).or_default();
        state.checking_password = true;
        state.login_digest = Some(password_digest(&password));
        self.login_guard.started(address);
        accounts::spawn_check(
            self.checks_tx.clone(),
            session,
            address,
            username,
            password,
            after,
            request,
        );
    }

    /// Applies a finished password check: records the login (creating the account or setting
    /// its first password if that is what the check was for), then carries the login on.
    async fn handle_password_check(&mut self, check: PasswordCheck) {
        let PasswordCheck {
            session,
            address,
            username,
            after,
            outcome,
        } = check;
        self.login_guard.finished(address);
        let now = std::time::Instant::now();
        match &outcome {
            CheckOutcome::WrongPassword => self.login_guard.failed(&username, address, now),
            CheckOutcome::Verified | CheckOutcome::NewPassword(_) => {
                self.login_guard.succeeded(&username);
            }
            CheckOutcome::NewAccount(_) | CheckOutcome::Failed(_) => {}
        }
        let Some(state) = self.sessions.get_mut(&session) else {
            return; // the client left meanwhile
        };
        state.checking_password = false;
        let Some(db) = self.db.as_ref() else {
            return;
        };
        let recorded = match outcome {
            CheckOutcome::Verified => db.record_login(&username).map(Some),
            CheckOutcome::NewPassword(hash) => match db.find_account(&username) {
                // Only this loop writes accounts, so the row is as the check saw it unless the
                // account changed in between; then the login starts over.
                Ok(Some(account)) if account.password_hash.is_none() => db
                    .set_password_hash(&username, &hash)
                    .and_then(|_| db.record_login(&username))
                    .map(Some),
                Ok(_) => Ok(None),
                Err(err) => Err(err),
            },
            CheckOutcome::NewAccount(hash) => match db.create_account(&username, &hash) {
                Ok(Some(_)) => {
                    info!(?session, %username, "created account on first login");
                    self.login_guard.created(address, now);
                    db.record_login(&username).map(Some)
                }
                other => other,
            },
            CheckOutcome::WrongPassword => {
                info!(?session, %username, "rejected login: wrong password");
                self.reject_login(session, LoginRejectReason::BadPassword, "wrong password")
                    .await;
                return;
            }
            CheckOutcome::Failed(err) => {
                error!(?session, %username, %err, "password hashing failed");
                self.reject_login(session, LoginRejectReason::BadComm, "password check failed")
                    .await;
                return;
            }
        };
        let account = match recorded {
            Ok(Some(account)) => account,
            Ok(None) => {
                info!(?session, %username, "rejected login: account changed during the check");
                self.reject_login(session, LoginRejectReason::Invalid, "account changed")
                    .await;
                return;
            }
            Err(err) => {
                error!(?session, %username, %err, "recording the login failed");
                self.reject_login(session, LoginRejectReason::BadComm, "account update failed")
                    .await;
                return;
            }
        };
        let Some(id) = account_id(&account) else {
            error!(?session, %username, id = account.id, "account id out of range");
            self.reject_login(session, LoginRejectReason::BadComm, "bad account id")
                .await;
            return;
        };
        if let Some(state) = self.sessions.get_mut(&session) {
            state.account = Some(id);
        }
        match after {
            AfterCheck::ServerList => self.send_server_list(session).await,
            AfterCheck::GameLogin { client_version } => {
                self.finish_game_login(session, username, client_version, Some(id))
                    .await;
            }
        }
    }

    /// Accepts a game login (`0x91`): sends the features and the character list. With an
    /// account, the session becomes the account's one session in the world.
    async fn finish_game_login(
        &mut self,
        session: SessionId,
        account_name: String,
        version: ClientVersion,
        account: Option<u64>,
    ) {
        if let Some(id) = account {
            if self
                .online_accounts
                .get(&id)
                .is_some_and(|&other| other != session)
            {
                info!(?session, account = %account_name, "rejected game login: account in use");
                self.reject_login(session, LoginRejectReason::InUse, "account in use")
                    .await;
                return;
            }
            self.online_accounts.insert(id, session);
        }

        debug!(?session, account = %account_name, %version, "0x91 game server login accepted");
        let state = self.sessions.entry(session).or_default();
        state.username = account_name.clone();
        state.client_version = version;
        state.authenticated = true;
        state.account = account;

        self.send_packet(
            session,
            ServerPacket::SupportedFeatures {
                flags: SUPPORTED_FEATURES_FLAGS,
                extended: version.extended_supported_features(),
            },
        )
        .await;

        let cities = vec![CityEntry {
            city: "New Haven".to_string(),
            building: "Britannia".to_string(),
            location: DEFAULT_SPAWN_POS,
            facet: Facet::Felucca,
            description_cliloc: 1_150_168,
        }];

        // A guest has one slot named after the login; an account lists its characters by slot,
        // and an empty list sends the client to the creation screen (RFC-0013).
        let characters = match account {
            Some(id) => self.character_slots(id),
            None => vec![CharacterSlot { name: account_name }],
        };

        self.send_packet(
            session,
            ServerPacket::CharacterList {
                characters,
                cities,
                flags: CHARACTER_LIST_FLAGS,
                new_format: version.new_character_list(),
            },
        )
        .await;

        self.send_packet(session, ServerPacket::ClientVersionRequest)
            .await;

        // The shard client may have announced its bits while the password was checked.
        self.answer_capabilities(session).await;
    }

    /// Records the client's capability bits (RFC-0017 §3). The first announcement on a
    /// connection counts. The answer goes out now when the game login is already accepted,
    /// and otherwise from [`Self::finish_game_login`]. Session plumbing, not a command.
    async fn handle_capabilities(&mut self, session: SessionId, announced: Capabilities) {
        let state = self.sessions.entry(session).or_default();
        if state.announced_capabilities.is_some() {
            debug!(?session, %announced, "repeated capability announcement ignored");
            return;
        }
        state.announced_capabilities = Some(announced);
        if state.authenticated {
            self.answer_capabilities(session).await;
        }
    }

    /// Answers an announcement with the bits this shard uses, once per connection, and logs
    /// the set. Does nothing for a client that announced nothing (a vanilla client).
    async fn answer_capabilities(&mut self, session: SessionId) {
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        let Some(announced) = state.announced_capabilities else {
            return;
        };
        if state.capabilities_answered {
            return;
        }
        let accepted = announced.intersection(SHARD_CAPABILITIES);
        state.capabilities = accepted;
        state.capabilities_answered = true;
        info!(?session, account = %state.username, %announced, %accepted, "capabilities");
        self.send_packet(session, ServerPacket::CapabilitiesAccepted { accepted })
            .await;
    }

    async fn handle_login_character(
        &mut self,
        session: SessionId,
        requested_name: String,
        slot: u32,
    ) {
        let account = self.sessions.get(&session).and_then(|s| s.account);
        let Some(id) = account else {
            // A guest's mobile is made on each login and named as asked.
            if let Some(prev_serial) = self.session_to_serial.remove(&session) {
                self.serial_to_session.remove(&prev_serial);
                self.leave(account, prev_serial).await;
            }
            let name = if requested_name.trim().is_empty() {
                self.guest_name(session)
            } else {
                requested_name
            };
            let entered = self.apply_command(GameCommand::EnterWorld { name });
            self.enter_world(session, entered, slot).await;
            return;
        };
        if self.session_to_serial.contains_key(&session) {
            warn!(
                ?session,
                "ignored 0x5D: a character is already in the world"
            );
            return;
        }
        let character = self
            .world
            .characters_of(id)
            .into_iter()
            .find(|&(s, _)| u32::from(s) == slot)
            .map(|(_, serial)| serial);
        let Some(mobile) = character else {
            info!(?session, slot, "0x5D names an empty slot");
            self.send_packet(
                session,
                ServerPacket::PopupMessage {
                    popup: LoginPopup::CharacterNotFound,
                },
            )
            .await;
            return;
        };
        let entered = self
            .apply_command(GameCommand::LogIn { mobile })
            .map(|_| Some(mobile));
        self.enter_world(session, entered, slot).await;
    }

    /// Answers a creation request (`0x00`/`0xF8`): makes the character in the first empty slot
    /// and brings it into the world (RFC-0013).
    async fn handle_create_character(&mut self, session: SessionId, request: CharacterCreation) {
        if self.too_many_refused_character_requests(session) {
            return;
        }
        if self.session_to_serial.contains_key(&session) {
            warn!(?session, "ignored character creation: already in the world");
            return;
        }
        let state = self.sessions.get(&session);
        let account = state.and_then(|s| s.account);
        let version = state.map_or(ClientVersion::DEFAULT_CLASSIC_UO, |s| s.client_version);
        let name = appearance::tidy_name(&request.name);

        let Some(id) = account else {
            let name = if name.is_empty() {
                self.guest_name(session)
            } else {
                name
            };
            let entered = self.apply_command(GameCommand::EnterWorld { name });
            self.enter_world(session, entered, 0).await;
            return;
        };

        let refusal = appearance::name_refusal(&name).or_else(|| {
            self.name_taken(&name)
                .then_some(LoginPopup::CharacterExists)
        });
        if let Some(popup) = refusal {
            info!(?session, %name, ?popup, "refused a character name");
            self.send_packet(session, ServerPacket::PopupMessage { popup })
                .await;
            self.note_refused_character_request(session).await;
            return;
        }
        let used: BTreeSet<u8> = self
            .world
            .characters_of(id)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        let Some(slot) = (0..CHARACTER_SLOTS).find(|slot| !used.contains(slot)) else {
            warn!(?session, "character creation with every slot taken");
            self.disconnect(session, "no free character slot").await;
            return;
        };

        let look = appearance::settle_look(&request, version);
        let healer = look
            .skills
            .iter()
            .any(|&(skill, base)| skill == healing::HEALING && base > 0);
        let skills = look.skills.clone();
        let entered = self
            .apply_command(GameCommand::CreateCharacter {
                account: id,
                slot,
                name,
                look: Some(look),
            })
            .and_then(|created| match created {
                Some(mobile) => {
                    if healer {
                        self.give_starter_bandages(mobile);
                    }
                    self.give_starter_tools(mobile, &skills);
                    self.apply_command(GameCommand::LogIn { mobile })
                        .map(|_| Some(mobile))
                }
                None => Ok(None),
            });
        self.enter_world(session, entered, u32::from(slot)).await;
    }

    /// Answers a delete request (`0x83`): an offline character of the account goes, with what
    /// it wears; the client always gets the updated list (`0x86`), after the refusal (`0x85`)
    /// if there is one.
    async fn handle_delete_character(&mut self, session: SessionId, password: &str, index: u32) {
        if self.too_many_refused_character_requests(session) {
            return;
        }
        let state = self.sessions.get(&session);
        let Some(id) = state.and_then(|s| s.account) else {
            self.send_packet(
                session,
                ServerPacket::CharacterDeleteRefused {
                    reason: DeleteCharacterRefusal::BadRequest,
                },
            )
            .await;
            return;
        };
        // ClassicUO sends the password field blank; the session already proved the password
        // at login and is the account's only one in the game, so a blank field is accepted.
        // A password that is typed must still be the account's.
        let password_ok = password.is_empty()
            || state
                .and_then(|s| s.login_digest)
                .is_some_and(|digest| digests_match(&digest, &password_digest(password)));
        let character = self
            .world
            .characters_of(id)
            .into_iter()
            .find(|&(slot, _)| u32::from(slot) == index)
            .map(|(_, serial)| serial);
        let refusal = match character {
            _ if !password_ok => Some(DeleteCharacterRefusal::PasswordInvalid),
            None => Some(DeleteCharacterRefusal::CharacterNotFound),
            Some(mobile) if self.serial_to_session.contains_key(&mobile) => {
                Some(DeleteCharacterRefusal::BeingPlayed)
            }
            Some(mobile) => match self.apply_command(GameCommand::DeleteCharacter { mobile }) {
                Ok(_) => {
                    info!(?session, %mobile, slot = index, "character deleted");
                    None
                }
                Err(_) => Some(DeleteCharacterRefusal::BadRequest),
            },
        };
        if let Some(reason) = refusal {
            info!(
                ?session,
                slot = index,
                ?reason,
                "refused a character deletion"
            );
            self.send_packet(session, ServerPacket::CharacterDeleteRefused { reason })
                .await;
        }
        let characters = self.character_slots(id);
        self.send_packet(session, ServerPacket::CharacterListUpdate { characters })
            .await;
        if refusal.is_some() {
            self.note_refused_character_request(session).await;
        }
    }

    /// Whether this connection already used up its refused character requests; it is being
    /// closed, so its queued packets cost no more world scans.
    fn too_many_refused_character_requests(&self, session: SessionId) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|s| s.refused_character_requests >= MAX_REFUSED_CHARACTER_REQUESTS)
    }

    /// Counts a refused creation or deletion and closes the connection at the limit, so one
    /// connection cannot keep the loop scanning every character.
    async fn note_refused_character_request(&mut self, session: SessionId) {
        let state = self.sessions.entry(session).or_default();
        state.refused_character_requests = state.refused_character_requests.saturating_add(1);
        if state.refused_character_requests >= MAX_REFUSED_CHARACTER_REQUESTS {
            warn!(?session, "too many refused character requests");
            self.disconnect(session, "too many refused character requests")
                .await;
        }
    }

    /// The account's characters by slot, for `0xA9` and `0x86`; an empty name is a free slot.
    fn character_slots(&self, account: u64) -> Vec<CharacterSlot> {
        let mut slots = vec![CharacterSlot::default(); usize::from(CHARACTER_SLOTS)];
        for (slot, serial) in self.world.characters_of(account) {
            if let (Some(entry), Ok(snapshot)) = (
                slots.get_mut(usize::from(slot)),
                self.world.mobile_snapshot(serial),
            ) {
                entry.name = snapshot.name;
            }
        }
        slots
    }

    /// Whether some character on the shard already has `name`, ignoring case.
    fn name_taken(&self, name: &str) -> bool {
        self.world.characters().into_iter().any(|(serial, _)| {
            self.world
                .mobile_snapshot(serial)
                .is_ok_and(|snapshot| snapshot.name.eq_ignore_ascii_case(name))
        })
    }

    /// The name a guest gets when it asks for none: its login, or "Adventurer".
    fn guest_name(&self, session: SessionId) -> String {
        self.sessions
            .get(&session)
            .map(|s| s.username.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Adventurer".to_string())
    }

    /// Whether a session may pick, make or delete characters: it played the `0x91` that holds
    /// its account, or, without a database, it is a guest.
    fn plays_account_or_guest(&self, session: SessionId) -> bool {
        if self.db.is_none() {
            return true;
        }
        let account = self.sessions.get(&session).and_then(|s| s.account);
        account.is_some_and(|id| self.online_accounts.get(&id) == Some(&session))
    }

    /// Sends the packets that put a mobile that just came into the world on the client's
    /// screen, or disconnects if bringing it in failed.
    async fn enter_world(
        &mut self,
        session: SessionId,
        entered: Result<Option<Serial>, CommandRejection>,
        slot: u32,
    ) {
        let serial = match entered {
            Ok(Some(serial)) => serial,
            Ok(None) | Err(_) => {
                error!(?session, "failed to spawn player mobile");
                self.disconnect(session, "failed to spawn player").await;
                return;
            }
        };

        self.session_to_serial.insert(session, serial);
        self.serial_to_session.insert(serial, session);
        // Before the snapshot below, so the worn items sent to the client include it.
        self.ensure_backpack(serial);

        let snapshot = match self.world.mobile_snapshot(serial) {
            Ok(snap) => snap,
            Err(err) => {
                error!(?session, %serial, %err, "failed to snapshot spawned player");
                return;
            }
        };

        let (map_width, map_height) = snapshot.facet.dimensions();
        info!(
            ?session,
            %serial,
            name = %snapshot.name,
            slot,
            pos = ?snapshot.pos,
            "player entered world"
        );

        self.send_packet(
            session,
            ServerPacket::LoginConfirm {
                serial: snapshot.serial,
                body: snapshot.body,
                pos: snapshot.pos,
                direction: snapshot.direction,
                map_width,
                map_height,
            },
        )
        .await;

        self.send_packet(
            session,
            ServerPacket::MapChange {
                facet: snapshot.facet,
            },
        )
        .await;
        self.send_packet(
            session,
            ServerPacket::Season {
                season: self.config.sky.season.id(),
                play_sound: true,
            },
        )
        .await;

        self.send_draw_game_player(session, &snapshot).await;
        for worn in self.world.worn_items(serial).unwrap_or_default() {
            self.send_packet(
                session,
                ServerPacket::WornItem {
                    serial: worn.serial,
                    graphic: worn.graphic,
                    layer: worn.layer,
                    mobile: serial,
                    hue: worn.hue,
                },
            )
            .await;
        }
        // Nothing a player carries lights it yet; Night Sight will (RFC-0024 §2).
        self.send_packet(session, ServerPacket::PersonalLight { serial, level: 0 })
            .await;
        // A client entering the world (again) has no light, music or weather yet.
        if let Some(state) = self.sessions.get_mut(&session) {
            state.light = None;
            state.music = None;
            state.moongate = None;
            state.weather = None;
        }
        self.send_light(session, &snapshot).await;
        self.send_music(session, &snapshot).await;
        self.send_weather(session, &snapshot).await;

        // Everyone already in view appears to the newcomer, and the newcomer to them (RFC-0014).
        let nearby = self.others_in_view(&snapshot);
        for &other in &nearby {
            self.send_mobile_incoming(session, other).await;
        }
        // And what lies on the ground around it (RFC-0021).
        for item in self.items_in_view(&snapshot) {
            self.send_world_item(session, item).await;
        }

        self.send_packet(session, ServerPacket::LoginComplete).await;

        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: Serial::MINUS_ONE,
                graphic: 0xFFFF,
                msg_type: 0x00,
                hue: 0x0035,
                font: 3,
                lang: "ENU".to_string(),
                name: "System".to_string(),
                text: format!("Welcome to {}, {}!", self.config.shard_name, snapshot.name),
            },
        )
        .await;

        for other in nearby {
            if let Some(&other_session) = self.serial_to_session.get(&other) {
                self.send_mobile_incoming(other_session, serial).await;
            }
        }
        self.startle_near(serial);
    }

    /// Every [`sky::LIGHT_CHECK_TICKS`], sends each player whose light changed (the hour
    /// turned, or it walked into or out of a dungeon) its new global light (RFC-0024 §2).
    async fn run_sky(&mut self) {
        if self.tick < self.next_light_check {
            return;
        }
        self.next_light_check = self.tick.saturating_add(sky::LIGHT_CHECK_TICKS);
        let players: Vec<(SessionId, Serial)> = self
            .session_to_serial
            .iter()
            .map(|(&session, &serial)| (session, serial))
            .collect();
        for (session, serial) in players {
            if let Ok(snapshot) = self.world.mobile_snapshot(serial) {
                self.send_light(session, &snapshot).await;
            }
        }
    }

    /// Every [`weather::STAGE_TICKS`], sends each player the weather it stands under, as
    /// ModernUO's fronts do each stage, and tells one that walked out from under its front to
    /// stop (RFC-0024 §3).
    async fn run_weather(&mut self) {
        if self.tick < self.next_weather_check {
            return;
        }
        self.next_weather_check = self.tick.saturating_add(weather::STAGE_TICKS);
        if !self.config.sky.weather {
            return;
        }
        let players: Vec<(SessionId, Serial)> = self
            .session_to_serial
            .iter()
            .map(|(&session, &serial)| (session, serial))
            .collect();
        for (session, serial) in players {
            if let Ok(snapshot) = self.world.mobile_snapshot(serial) {
                self.send_weather(session, &snapshot).await;
            }
        }
    }

    /// Sends `session` the `0x65` weather `snapshot` stands under, or a stop when it stands
    /// under none and its client last got some.
    async fn send_weather(&mut self, session: SessionId, snapshot: &MobileSnapshot) {
        let now = if self.config.sky.weather {
            weather::at(self.tick, snapshot.facet, snapshot.pos)
        } else {
            None
        };
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        let before = std::mem::replace(&mut state.weather, now);
        let packet = match (now, before) {
            (Some(w), _) => ServerPacket::SetWeather {
                kind: w.kind,
                density: w.density,
                temperature: w.temperature,
            },
            (None, Some(w)) if w.kind != weather::NO_WEATHER => ServerPacket::SetWeather {
                kind: weather::STOP_WEATHER,
                density: 0,
                temperature: 0,
            },
            (None, _) => return,
        };
        self.send_packet(session, packet).await;
    }

    /// Sends `session` the `0x6D` music of the region `snapshot` stands in, when it differs
    /// from the last music its client got (ModernUO `Region.OnRegionChange`). Walking out of a
    /// region with music into one without lets the tune play out.
    async fn send_music(&mut self, session: SessionId, snapshot: &MobileSnapshot) {
        let music = regions::at(snapshot.facet, snapshot.pos).and_then(|region| region.music);
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        if state.music == music {
            return;
        }
        state.music = music;
        if let Some(music) = music {
            self.send_packet(session, ServerPacket::PlayMusic { music })
                .await;
        }
    }

    /// Sends `session` the global light `0x4F` of where `snapshot` stands, unless it was the
    /// last level that client got.
    async fn send_light(&mut self, session: SessionId, snapshot: &MobileSnapshot) {
        let level = sky::global_light(self.config.sky, self.tick, snapshot.facet, snapshot.pos);
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        if state.light == Some(level) {
            return;
        }
        state.light = Some(level);
        self.send_packet(session, ServerPacket::GlobalLight { level })
            .await;
    }

    /// Mobiles other than `snapshot`'s own within its view range, sorted by serial.
    fn others_in_view(&self, snapshot: &MobileSnapshot) -> BTreeSet<Serial> {
        self.world
            .mobiles_in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter(|&other| other != snapshot.serial)
            .collect()
    }

    /// Sends `0x78` MobileIncoming for `mobile`, with what it wears, in the item format the
    /// session's client reads. Nothing is sent when the session's player does not see `mobile`
    /// (a ghost, see [`Self::sees`]).
    async fn send_mobile_incoming(&self, session: SessionId, mobile: Serial) {
        let snapshot = match self.world.mobile_snapshot(mobile) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                warn!(?session, %mobile, %err, "mobile_snapshot failed for 0x78");
                return;
            }
        };
        if let Some(&viewer) = self.session_to_serial.get(&session)
            && !self.sees(viewer, &snapshot)
        {
            return;
        }
        let item_hues = self
            .sessions
            .get(&session)
            .is_none_or(|s| s.client_version.new_mobile_incoming());
        let items = self
            .world
            .worn_items(mobile)
            .unwrap_or_default()
            .into_iter()
            .filter(|worn| worn.graphic & 0x8000 == 0 && worn.layer != Layer::Bank)
            .map(|worn| MobileItem {
                serial: worn.serial,
                graphic: worn.graphic,
                layer: worn.layer,
                hue: worn.hue,
            })
            .collect();
        self.send_packet(
            session,
            ServerPacket::MobileIncoming {
                serial: snapshot.serial,
                body: snapshot.body,
                pos: snapshot.pos,
                direction: snapshot.direction,
                hue: snapshot.hue,
                flags: mobile_flags(&snapshot, self.version_of(session)),
                notoriety: self
                    .notoriety_for(self.session_to_serial.get(&session).copied(), mobile),
                items,
                item_hues,
            },
        )
        .await;
        self.send_poison_bar(session, &snapshot).await;
    }

    async fn handle_move_request(
        &mut self,
        session: SessionId,
        direction: Direction,
        running: bool,
        sequence: u8,
    ) {
        let Some(&serial) = self.session_to_serial.get(&session) else {
            return;
        };

        let expected = self
            .sessions
            .get(&session)
            .map(|s| s.expected_move_seq)
            .unwrap_or(MoveSequence::INITIAL);

        if sequence != expected.raw() {
            // Reset expected wire sequence to 0 on reject (matching ClassicUO Walker.DenyWalk).
            self.sessions.entry(session).or_default().expected_move_seq = MoveSequence::INITIAL;
            match self.world.mobile_snapshot(serial) {
                Ok(snapshot) => {
                    self.send_packet(
                        session,
                        ServerPacket::MoveReject {
                            sequence,
                            pos: snapshot.pos,
                            direction: snapshot.direction,
                        },
                    )
                    .await;
                }
                Err(err) => {
                    warn!(?session, %serial, %err, "mobile_snapshot failed on move reject");
                }
            }
            return;
        }

        let (in_view_before, items_before) = self
            .world
            .mobile_snapshot(serial)
            .map(|before| (self.others_in_view(&before), self.items_in_view(&before)))
            .unwrap_or_default();
        let tire = self.overload_loss(serial, direction, running);
        if let Some(loss) = tire
            && self.world.vitals_of(serial).map_or(0, |v| v.stam) <= loss
        {
            self.reject_move(session, serial, sequence).await;
            self.system_message(session, TOO_HEAVY_TO_MOVE).await;
            return;
        }
        let pos_before = self
            .world
            .mobile_snapshot(serial)
            .ok()
            .map(|before| (before.facet, before.pos));
        let moved = self.apply_command(GameCommand::Move {
            mobile: serial,
            direction,
            running,
        });
        if moved.is_err() {
            self.reject_move(session, serial, sequence).await;
            return;
        }
        if let Some(stam) = tire
            && self
                .apply_command(GameCommand::Tire {
                    mobile: serial,
                    stam,
                })
                .is_ok()
        {
            self.send_stamina(session, serial).await;
        }

        match self.world.mobile_snapshot(serial) {
            Ok(snapshot) => {
                self.sessions.entry(session).or_default().expected_move_seq = expected.next();

                self.send_packet(
                    session,
                    ServerPacket::MoveAck {
                        sequence,
                        notoriety: self.notoriety_for(Some(serial), serial),
                    },
                )
                .await;

                if let Some(teleporter) = teleporters::at(snapshot.facet, snapshot.pos) {
                    self.take_teleporter(
                        session,
                        serial,
                        teleporter,
                        &in_view_before,
                        &items_before,
                    )
                    .await;
                    return;
                }
                self.announce_move(serial, &in_view_before).await;
                self.close_bank_if_far(session, serial).await;
                self.refresh_items_in_view(session, &items_before, &snapshot)
                    .await;
                if pos_before.map(|(_, pos)| pos) != Some(snapshot.pos)
                    && self.world.hidden(serial).is_some()
                {
                    self.step_while_hidden(serial).await;
                }
                if let Some(before) = pos_before {
                    self.warn_murderer_entering(serial, before, &snapshot).await;
                }
                self.send_music(session, &snapshot).await;
                self.resurrect_near_ankh(serial).await;
                if let Some(gate) = moongates::at(snapshot.facet, snapshot.pos) {
                    self.open_moongate(session, gate).await;
                }
            }
            Err(err) => {
                warn!(?session, %serial, %err, "mobile_snapshot failed after move");
            }
        }
    }

    /// A player's step was accepted onto `teleporter` (RFC-0024 §5): it is moved to the far
    /// end. `in_view_before` and `items_before` are from before the step.
    async fn take_teleporter(
        &mut self,
        session: SessionId,
        serial: Serial,
        teleporter: &teleporters::Teleporter,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) {
        debug!(?session, %serial, from = ?teleporter.at, to = ?teleporter.to, "teleporter");
        self.move_player(
            session,
            serial,
            teleporter.to_facet,
            teleporter.to,
            in_view_before,
            items_before,
        )
        .await;
    }

    /// Moves a player at once to `to` on `facet`, as a teleporter or a moongate does (RFC-0024
    /// §5, §6): the move is logged as a [`GameCommand::Teleport`], the client is told where it
    /// now stands (`0x20`, after `0xBF` 8 when the facet changed), and the world around it, its
    /// light, music and weather are brought up to date as for any move: an open bank box far behind
    /// closes, and a murderer arriving in a guarded town is warned. `in_view_before` and
    /// `items_before` are what it saw before. Whether it moved.
    async fn move_player(
        &mut self,
        session: SessionId,
        serial: Serial,
        facet: Facet,
        to: Point3D,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) -> bool {
        let from = self
            .world
            .mobile_snapshot(serial)
            .map(|s| (s.facet, s.pos))
            .ok();
        if let Err(err) = self.apply_command(GameCommand::Teleport {
            mobile: serial,
            facet,
            to,
        }) {
            warn!(?session, %serial, ?err, "teleport refused");
            return false;
        }
        let snapshot = match self.world.mobile_snapshot(serial) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                warn!(?session, %serial, %err, "mobile_snapshot failed after teleport");
                return false;
            }
        };
        if from.map(|(facet, _)| facet) != Some(snapshot.facet) {
            self.send_packet(
                session,
                ServerPacket::MapChange {
                    facet: snapshot.facet,
                },
            )
            .await;
        }
        self.send_draw_game_player(session, &snapshot).await;
        self.announce_move(serial, in_view_before).await;
        self.close_bank_if_far(session, serial).await;
        self.refresh_items_in_view(session, items_before, &snapshot)
            .await;
        if let Some(before) = from {
            self.warn_murderer_entering(serial, before, &snapshot).await;
        }
        self.send_light(session, &snapshot).await;
        self.send_music(session, &snapshot).await;
        self.send_weather(session, &snapshot).await;
        self.resurrect_near_ankh(serial).await;
        true
    }

    /// Shows a turn or a step of `mobile` to everyone it concerns (RFC-0014). `in_view_before`
    /// is [`Self::others_in_view`] from before the move. Who stayed in view sees the step
    /// (`0x77`); who came into view, mover and other each see the other arrive (`0x78`); who
    /// left view, each sees the other removed (`0x1D`). A mobile with no session (a creature,
    /// RFC-0019) is only shown, never sent anything.
    async fn announce_move(&mut self, mobile: Serial, in_view_before: &BTreeSet<Serial>) {
        let snapshot = match self.world.mobile_snapshot(mobile) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                warn!(%mobile, %err, "mobile_snapshot failed after move");
                return;
            }
        };
        let own_session = self.serial_to_session.get(&mobile).copied();
        let in_view = self.others_in_view(&snapshot);
        for &other in &in_view {
            let other_session = self.serial_to_session.get(&other).copied();
            if in_view_before.contains(&other) {
                if let Some(other_session) = other_session
                    && self.sees(other, &snapshot)
                {
                    let moving = self.moving_packet(&snapshot, other);
                    self.send_packet(other_session, moving).await;
                }
            } else {
                if let Some(own_session) = own_session {
                    self.send_mobile_incoming(own_session, other).await;
                }
                if let Some(other_session) = other_session {
                    self.send_mobile_incoming(other_session, mobile).await;
                }
            }
        }
        for &other in in_view_before.difference(&in_view) {
            if let Some(own_session) = own_session {
                self.send_packet(own_session, ServerPacket::RemoveEntity { serial: other })
                    .await;
            }
            if let Some(&other_session) = self.serial_to_session.get(&other) {
                self.send_packet(other_session, ServerPacket::RemoveEntity { serial: mobile })
                    .await;
            }
        }
        self.startle_near(mobile);
    }

    /// Queues the reflexes `mover`'s move or entry sets off (RFC-0020): timid creatures it
    /// came near, or the player near the timid creature it is, for the wander planner; and
    /// aggressive creatures it came near, or the player the aggressive creature it is goes
    /// for, for the combat planner (§5). Only marks the planners; the creatures act on the
    /// next tick, through logged commands.
    fn startle_near(&mut self, mover: Serial) {
        let sessions = &self.serial_to_session;
        let is_player = |serial: Serial| sessions.contains_key(&serial);
        for (creature, threat) in creatures::startled_by(&self.world, mover, is_player) {
            self.wander.startle(creature, threat);
        }
        for (creature, prey) in creatures::provoked_by(&self.world, mover, is_player) {
            self.combat.provoke(creature, prey);
        }
    }

    /// Plays the creatures for one tick (RFC-0019): tops the spawn rules up every
    /// [`creatures::SPAWN_PERIOD`] ticks (a few per tick while a rule is short), then takes the
    /// steps the wander planner has due. Both go through [`Self::apply_command`], so they are
    /// logged and replayed like a player's, and players in view are shown what changed.
    async fn run_creatures(&mut self) {
        let tick = self.tick;
        let terrain = self.config.terrain.clone();
        if !self.config.npcs.is_empty() && tick >= self.next_spawn_check {
            for command in npcs::spawn_commands(&self.world, terrain.as_deref(), &self.config.npcs)
            {
                if let Ok(Some(npc)) = self.apply_command(command) {
                    self.announce_arrival(npc).await;
                }
            }
            if self.config.creatures.is_empty() {
                self.next_spawn_check = tick + creatures::SPAWN_PERIOD;
            }
        }
        if !self.config.creatures.is_empty() && tick >= self.next_spawn_check {
            let (spawns, more) = creatures::spawn_commands(
                &self.world,
                terrain.as_deref(),
                &self.config.creatures,
                tick,
            );
            self.next_spawn_check = if more {
                tick + 1
            } else {
                tick + creatures::SPAWN_PERIOD
            };
            for command in spawns {
                if let Ok(Some(creature)) = self.apply_command(command) {
                    self.announce_arrival(creature).await;
                }
            }
        }
        let due = {
            let world = &self.world;
            let sessions = &self.serial_to_session;
            self.wander
                .due_steps(world, terrain.as_deref(), tick, |facet, pos| {
                    world
                        .mobiles_in_range(facet, pos, creatures::WAKE_RANGE)
                        .iter()
                        .any(|mobile| sessions.contains_key(mobile))
                })
        };
        for step in due {
            let mobile = step.mobile;
            let in_view_before = self
                .world
                .mobile_snapshot(mobile)
                .map(|before| self.others_in_view(&before))
                .unwrap_or_default();
            for command in creatures::step_commands(&self.world, step) {
                if self.apply_command(command).is_err() {
                    self.wander.refused(mobile, tick);
                    break;
                }
            }
            self.announce_move(mobile, &in_view_before).await;
        }
        for step in self.pets.due(&self.world, tick) {
            let mobile = step.mobile;
            let in_view_before = self
                .world
                .mobile_snapshot(mobile)
                .map(|before| self.others_in_view(&before))
                .unwrap_or_default();
            for command in creatures::step_commands(&self.world, step) {
                if self.apply_command(command).is_err() {
                    break;
                }
            }
            self.announce_move(mobile, &in_view_before).await;
        }
        for (pet, foe) in pets::guard_attacks(&self.world) {
            let _ = self.apply_command(GameCommand::Attack {
                mobile: pet,
                target: Some(foe),
            });
        }
    }

    /// Drives tiered minds (wake queue, cadenced collective aggregate refreshes, protagonist
    /// homeostasis, and bounded provider dispatches) through [`Self::apply_command`].
    async fn run_minds(&mut self) {
        if self.world.minds().is_empty() {
            return;
        }
        if !self.world.is_recording_facts() {
            self.world.set_fact_recording(true);
        }
        self.collect_uncaused_facts();
        let tick = self.tick.saturating_add(1);

        for cmd in self.mind_scheduler.aggregate_commands(&self.world, tick) {
            let _ = self.apply_command(cmd);
        }
        for cmd in self.mind_scheduler.homeostasis_commands(&self.world, tick) {
            let _ = self.apply_command(cmd);
        }

        self.mind_scheduler.enqueue_cadence_wakes(&self.world, tick);
        let commands = self.mind_scheduler.dispatch_due(
            &self.world,
            tick,
            &mut self.mind_provider,
            self.mind_dispatch_per_tick,
        );
        for cmd in commands {
            let moved_mobile = match &cmd {
                GameCommand::MindAct {
                    mobile,
                    action: uo_ecsr::MindAction::StepToward { .. },
                    ..
                } => Some(*mobile),
                _ => None,
            };
            let in_view_before = moved_mobile.map(|mobile| {
                self.world
                    .mobile_snapshot(mobile)
                    .map(|before| self.others_in_view(&before))
                    .unwrap_or_default()
            });
            if self.apply_command(cmd).is_ok()
                && let (Some(mobile), Some(before)) = (moved_mobile, in_view_before)
            {
                self.announce_move(mobile, &before).await;
            }
        }
    }

    /// Defines the configured item types and fills the placements whose tile lacks their item
    /// (RFC-0021), on the creature spawner's cadence (a few placements per tick while many are
    /// due). Both go through [`Self::apply_command`], so they are logged and replayed, and
    /// players in view are shown each new item.
    async fn run_items(&mut self) {
        let tick = self.tick;
        if (self.config.item_types.is_empty() && self.config.items.is_empty())
            || tick < self.next_item_check
        {
            return;
        }
        for command in items::define_commands(&self.world, &self.config.item_types) {
            if let Err(rejection) = self.apply_command(command.clone()) {
                warn!(?command, ?rejection, "item type not defined");
            }
        }
        let terrain = self.config.terrain.clone();
        let (places, more) =
            items::place_commands(&self.world, terrain.as_deref(), &self.config.items);
        self.next_item_check = if more {
            tick + 1
        } else {
            tick + creatures::SPAWN_PERIOD
        };
        for command in places {
            match self.apply_command(command.clone()) {
                Ok(Some(item)) => self.announce_item(item).await,
                Ok(None) => {}
                Err(rejection) => warn!(?command, ?rejection, "item not placed"),
            }
        }
    }

    /// Shows an item that just appeared on the ground to the players who have it in view.
    async fn announce_item(&mut self, item: Serial) {
        let Ok(ground) = self.world.ground_item(item) else {
            return;
        };
        for mobile in self
            .world
            .mobiles_in_range(ground.facet, ground.pos, DEFAULT_AOI_RANGE)
        {
            if let Some(&session) = self.serial_to_session.get(&mobile) {
                self.send_world_item(session, item).await;
            }
        }
    }

    /// Removes a ground item (`0x1D`) from every player who had `pos` in view.
    async fn remove_ground_item_from_view(&self, facet: Facet, pos: Point3D, item: Serial) {
        for mobile in self.world.mobiles_in_range(facet, pos, DEFAULT_AOI_RANGE) {
            if let Some(&session) = self.serial_to_session.get(&mobile) {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                    .await;
            }
        }
    }

    /// Items lying on the ground within `snapshot`'s view range, doors included (RFC-0024 §4),
    /// sorted by serial.
    fn items_in_view(&self, snapshot: &MobileSnapshot) -> BTreeSet<Serial> {
        self.world
            .items_in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .chain(
                doors::in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
                    .map(doors::serial_of),
            )
            .chain(
                moongates::in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
                    .map(moongates::Gate::serial),
            )
            .collect()
    }

    /// Sends a World Item (`0x1A`, or `0xF3` from 7.0.0.0) for an item lying on the ground,
    /// in the layout the session's client reads (RFC-0021). A legacy client cannot be sent an
    /// item graphic of `0x4000` or more, which its packet reads as a multi, so it is not sent.
    async fn send_world_item(&self, session: SessionId, item: Serial) {
        if let Some(door) = doors::index_of(item) {
            self.send_door(session, door).await;
            return;
        }
        if let Some(gate) = moongates::gate_of(item) {
            self.send_moongate(session, gate).await;
            return;
        }
        let ground = match self.world.ground_item(item) {
            Ok(ground) => ground,
            Err(err) => {
                warn!(?session, %item, %err, "ground_item failed for World Item");
                return;
            }
        };
        let layout = self
            .sessions
            .get(&session)
            .map_or(WorldItemLayout::Legacy, |s| {
                WorldItemLayout::for_version(s.client_version)
            });
        if layout == WorldItemLayout::Legacy && ground.graphic >= 0x4000 {
            debug!(?session, %item, graphic = ground.graphic, "item graphic past a legacy client");
            return;
        }
        self.send_packet(
            session,
            ServerPacket::WorldItem {
                item: GroundItem {
                    serial: ground.serial,
                    graphic: ground.graphic,
                    amount: ground.amount,
                    pos: ground.pos,
                    direction: 0,
                    hue: ground.hue,
                    // Every item on the ground can be lifted by a player within reach.
                    flags: GroundItem::MOVABLE,
                },
                layout,
            },
        )
        .await;
        if ground.graphic == uo_ecsr::CORPSE_GRAPHIC {
            self.send_corpse_clothing(session, item, ground.amount)
                .await;
        }
    }

    /// Brings a player's view of the ground up to date after it moved: items that came into
    /// view are sent, items that left it are removed (`0x1D`).
    async fn refresh_items_in_view(
        &self,
        session: SessionId,
        before: &BTreeSet<Serial>,
        snapshot: &MobileSnapshot,
    ) {
        let now = self.items_in_view(snapshot);
        for &item in now.difference(before) {
            self.send_world_item(session, item).await;
        }
        for &item in before.difference(&now) {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                .await;
        }
    }

    /// Shows a mobile that just appeared to the players who have it in view (`0x78`).
    async fn announce_arrival(&mut self, mobile: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        for other in self.others_in_view(&snapshot) {
            if let Some(&session) = self.serial_to_session.get(&other) {
                self.send_mobile_incoming(session, mobile).await;
            }
        }
    }

    /// `0x22`: the client could not match a step ack and stopped walking until it hears where it
    /// is. `0x20` tells it and restarts both sides' sequence at `0`, as a move reject does.
    async fn handle_resync_request(&mut self, session: SessionId) {
        let Some(&serial) = self.session_to_serial.get(&session) else {
            return;
        };
        match self.world.mobile_snapshot(serial) {
            Ok(snapshot) => {
                debug!(?session, %serial, "0x22 resync answered with 0x20");
                self.send_draw_game_player(session, &snapshot).await;
            }
            Err(err) => warn!(?session, %serial, %err, "mobile_snapshot failed on resync"),
        }
    }

    /// The stamina a step of `mobile` toward `direction` costs for what it carries (RFC-0025
    /// §2), or `None` when it is not overloaded or only turns.
    fn overload_loss(&self, mobile: Serial, direction: Direction, running: bool) -> Option<u16> {
        let facing = self.world.mobile_snapshot(mobile).ok()?.direction;
        if facing != direction {
            return None;
        }
        let strength = self.world.stats_of(mobile).ok().flatten()?.str_val;
        let carried = weight::carried(&self.world, mobile);
        weight::overload_loss(carried.weight, weight::weight_max(strength), running)
    }

    /// `0xA3`: the player's own stamina, after it changed.
    async fn send_stamina(&mut self, session: SessionId, mobile: Serial) {
        let Ok(vitals) = self.world.vitals_of(mobile) else {
            return;
        };
        self.send_packet(
            session,
            ServerPacket::UpdateStamina {
                serial: mobile,
                stam_max: vitals.stam_max,
                stam: vitals.stam,
            },
        )
        .await;
    }

    /// `0xAE` from `System`: a line in the player's journal.
    async fn system_message(&mut self, session: SessionId, text: &str) {
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: Serial::MINUS_ONE,
                graphic: 0xFFFF,
                msg_type: 0x00,
                hue: 0x03B2,
                font: 3,
                lang: "ENU".to_string(),
                name: "System".to_string(),
                text: text.to_string(),
            },
        )
        .await;
    }

    async fn reject_move(&mut self, session: SessionId, serial: Serial, sequence: u8) {
        self.sessions.entry(session).or_default().expected_move_seq = MoveSequence::INITIAL;
        if let Ok(snapshot) = self.world.mobile_snapshot(serial) {
            self.send_packet(
                session,
                ServerPacket::MoveReject {
                    sequence,
                    pos: snapshot.pos,
                    direction: snapshot.direction,
                },
            )
            .await;
        }
    }

    /// `0x05`: the player picks `target` as its combatant (RFC-0023 §1). `0xAA` tells the
    /// client whom it fights now: the target, or no one when the world refused it.
    async fn handle_attack_request(&mut self, session: SessionId, target: Serial) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        self.reveal(mobile).await;
        let accepted = self
            .apply_command(GameCommand::Attack {
                mobile,
                target: Some(target),
            })
            .is_ok();
        let combatant = if accepted { target } else { Serial::ZERO };
        self.send_packet(session, ServerPacket::ChangeCombatant { combatant })
            .await;
        if accepted {
            self.harm(mobile, target).await;
        }
    }

    /// Plays the fights for one tick (RFC-0023): the attacks of aggressive creatures provoked
    /// since the last tick (RFC-0020 §5), then the swings, chases and give-ups the combat
    /// planner has due. Blows, chase steps and changes of combatant go through
    /// [`Self::apply_command`], so they are logged and replayed; a miss changes nothing and is
    /// only shown.
    async fn run_combat(&mut self) {
        let tick = self.tick;
        for (mobile, target) in self.combat.provocations(&self.world) {
            let _ = self.apply_command(GameCommand::Attack {
                mobile,
                target: Some(target),
            });
        }
        let actions = self.combat.due(&self.world, tick);
        for action in actions {
            match action {
                combat::Action::Swing {
                    attacker,
                    defender,
                    action,
                    damage,
                } => self.swing(attacker, defender, action, damage).await,
                combat::Action::Chase(step) => {
                    let mobile = step.mobile;
                    let in_view_before = self
                        .world
                        .mobile_snapshot(mobile)
                        .map(|before| self.others_in_view(&before))
                        .unwrap_or_default();
                    for command in creatures::step_commands(&self.world, step) {
                        if self.apply_command(command).is_err() {
                            break;
                        }
                    }
                    self.announce_move(mobile, &in_view_before).await;
                }
                combat::Action::Face(step) => {
                    let mobile = step.mobile;
                    let in_view_before = self
                        .world
                        .mobile_snapshot(mobile)
                        .map(|before| self.others_in_view(&before))
                        .unwrap_or_default();
                    if self
                        .apply_command(GameCommand::Move {
                            mobile,
                            direction: step.direction,
                            running: false,
                        })
                        .is_ok()
                    {
                        self.announce_move(mobile, &in_view_before).await;
                    }
                }
                combat::Action::GiveUp(mobile) => {
                    let _ = self.apply_command(GameCommand::Attack {
                        mobile,
                        target: None,
                    });
                }
            }
        }
        self.run_decay().await;
    }

    /// Shows `attacker`'s swing at `defender` and, for a hit, lands it (RFC-0023 §5): `0x2F`
    /// to the attacker, `0x6E` to everyone who sees it, then `0x0B` damage to both sides and
    /// `0xA1` hits to everyone who sees the defender, exact to the defender and out of 25 to
    /// the rest. A blow that lands plays the attacker's attack sound (its body's, or else its
    /// weapon's hit sound, a person's punch for bare hands), the defender's hurt sound (a
    /// person's grunt) and its flinch (`0x54`, `0x6E`); a killing blow plays its death sound
    /// instead. A miss by a body with no attack sound plays its weapon's miss sound (a person's
    /// fist cutting air). A creature struck down is removed from view (`0x1D`).
    async fn swing(
        &mut self,
        attacker: Serial,
        defender: Serial,
        action: u16,
        damage: Option<u16>,
    ) {
        let Ok(swinger) = self.world.mobile_snapshot(attacker) else {
            return;
        };
        self.harm(attacker, defender).await;
        if let Some(&session) = self.serial_to_session.get(&attacker) {
            self.send_packet(session, ServerPacket::Swing { attacker, defender })
                .await;
        }
        self.animate(
            &swinger,
            bodies::Animation {
                action,
                frames: bodies::swing(swinger.body).frames,
            },
        )
        .await;
        let chance = combat::hit_chance(&self.world, attacker, defender);
        let difficulty = gains::Difficulty::Direct {
            chance,
            success: damage.is_some(),
        };
        let weapon = weapons::wielded(&self.world, attacker);
        self.use_skill(attacker, weapon.skill, difficulty).await;
        // A body with an attack sound of its own (a creature) makes it on a hit and nothing on
        // a miss; anyone else sounds the weapon (ModernUO `GetHitAttackSound`,
        // `GetMissAttackSound`), a person's bare hands their punches.
        let body_sound = bodies::sounds(swinger.body).attack;
        let weapon_sounds = weapon.sounds_for(swinger.body);
        let Some(damage) = damage else {
            if body_sound.is_none()
                && let Some(sounds) = weapon_sounds
            {
                self.play_sound(&swinger, sounds.miss).await;
            }
            return;
        };
        // A blow that lands checks Tactics and Anatomy, ModernUO's passive checks.
        for skill in [gains::TACTICS, gains::ANATOMY] {
            let difficulty = gains::Difficulty::Range {
                min: 0,
                max: SKILL_CAP,
            };
            self.use_skill(attacker, skill, difficulty).await;
        }
        let Ok(struck) = self.world.mobile_snapshot(defender) else {
            return;
        };
        let creature = self.world.creature(defender);
        let ridden = self
            .mount_item_of(defender)
            .zip(self.world.mount_of(defender));
        let Ok(corpse) = self.apply_command(GameCommand::Strike {
            attacker,
            defender,
            damage,
        }) else {
            return;
        };
        for side in [attacker, defender] {
            if let Some(&session) = self.serial_to_session.get(&side) {
                self.send_packet(
                    session,
                    ServerPacket::Damage {
                        serial: defender,
                        amount: damage,
                    },
                )
                .await;
            }
        }
        if let Some(sound) = body_sound.or(weapon_sounds.map(|sounds| sounds.hit)) {
            self.play_sound(&swinger, sound).await;
        }
        if let Some(corpse) = corpse {
            self.fall(&struck, creature, corpse, ridden).await;
            return;
        }
        // The planner's roll, as for the death cry (`announce_death`), never replayed.
        let roll = creatures::mix(u64::from(defender.raw()) ^ self.tick);
        if let Some(sound) = bodies::hurt_sound(struck.body, roll) {
            self.play_sound(&struck, sound).await;
        }
        self.animate(&struck, bodies::hurt(struck.body)).await;
        self.announce_hits(&struck).await;
        if damage > 0 {
            self.slip_bandage(defender).await;
        }
        if let Some(level) = self.venom_of(&swinger)
            && poison::venom_lands(attacker, self.tick)
        {
            self.poison_mobile(attacker, defender, level).await;
        }
        if let Some(command) = combat::retaliation(&self.world, attacker, defender) {
            let _ = self.apply_command(command);
        }
    }

    /// `fallen` died and left `corpse` (RFC-0023 §6): a creature's corpse gets its loot (a
    /// guard's decays at once, RFC-0027), the law weighs the death, everyone around sees it,
    /// and a poison bar it carried is cleared. `fallen` is the mobile as it stood before the
    /// blow; `creature` is what it was, if a creature; `ridden` is the mount item it wore and
    /// the mount it rode, if it rode one: the rider fell off before it died (RFC-0032 §4).
    async fn fall(
        &mut self,
        fallen: &MobileSnapshot,
        creature: Option<Creature>,
        corpse: Serial,
        ridden: Option<(Serial, Serial)>,
    ) {
        let mobile = fallen.serial;
        if let Some((item, mount)) = ridden {
            let viewers = self.sessions_near(fallen);
            self.show_dismounted(&viewers, item, Some(mount)).await;
        }
        if let Some(creature) = creature {
            self.fill_corpse(&creature, fallen, corpse);
        }
        if creature.is_some_and(|creature| creature.temper == Temper::Guard) {
            // A fallen guard leaves nothing to loot (RFC-0027).
            self.combat.decay_now(corpse, self.tick);
        }
        self.law.corpse_fell(&self.world, mobile, corpse, self.tick);
        let murderers = self.law.murderers_of(&self.world, mobile, self.tick);
        self.announce_death(fallen, corpse).await;
        self.judge_death(mobile, &murderers).await;
        if fallen.poisoned {
            self.show_poison(mobile).await;
        }
    }

    /// Runs the poison in every poisoned mobile (RFC-0029 §2): each pulse due goes through
    /// `PoisonDamage` and a poison that has run its course through `CurePoison`.
    async fn run_poison(&mut self) {
        for pulse in self.poisons.due(&self.world, self.tick) {
            match pulse {
                poison::Pulse::Damage {
                    mobile,
                    damage,
                    source,
                    felt,
                } => self.poison_pulse(mobile, damage, source, felt).await,
                poison::Pulse::WearOff { mobile } => {
                    if self
                        .apply_command(GameCommand::CurePoison {
                            actor: mobile,
                            mobile,
                        })
                        .is_ok()
                    {
                        if let Some(&session) = self.serial_to_session.get(&mobile) {
                            self.tell(session, "The poison seems to have worn off.")
                                .await;
                        }
                        self.show_poison(mobile).await;
                    }
                }
            }
        }
    }

    /// One pulse of poison in `mobile` (RFC-0029 §2): `damage` hits through `PoisonDamage`,
    /// shown like a blow (`0x0B` to the victim and whoever poisoned it, `0xA1` around), with
    /// the bandage on it slipping. A pulse that kills is a death like any other, which the law
    /// weighs against whoever poisoned it. Every second pulse the victim feels it again.
    async fn poison_pulse(
        &mut self,
        mobile: Serial,
        damage: u16,
        source: Option<Serial>,
        felt: bool,
    ) {
        let Ok(victim) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let level = self.world.poison_of(mobile).unwrap_or_default();
        let source = source.filter(|&source| self.world.mobile_snapshot(source).is_ok());
        if let Some(source) = source {
            self.harm(source, mobile).await;
        }
        let creature = self.world.creature(mobile);
        let ridden = self.mount_item_of(mobile).zip(self.world.mount_of(mobile));
        let Ok(corpse) = self.apply_command(GameCommand::PoisonDamage { mobile, damage }) else {
            return;
        };
        for side in std::iter::once(mobile).chain(source) {
            if let Some(&session) = self.serial_to_session.get(&side) {
                self.send_packet(
                    session,
                    ServerPacket::Damage {
                        serial: mobile,
                        amount: damage,
                    },
                )
                .await;
            }
        }
        if let Some(corpse) = corpse {
            self.fall(&victim, creature, corpse, ridden).await;
            return;
        }
        self.announce_hits(&victim).await;
        self.slip_bandage(mobile).await;
        if felt {
            self.announce_poison(&victim, level).await;
        }
    }

    /// `actor` poisons `mobile` at `level` through `Poison` (RFC-0029 §1): unless a poison as
    /// strong is already in it, the victim and those around are told and its bar turns green.
    /// Poisoning someone else is an attack the law weighs. Returns whether the poison took.
    pub(crate) async fn poison_mobile(&mut self, actor: Serial, mobile: Serial, level: u8) -> bool {
        if actor != mobile {
            self.harm(actor, mobile).await;
        }
        if self
            .apply_command(GameCommand::Poison {
                actor,
                mobile,
                level,
            })
            .is_err()
        {
            return false;
        }
        if let Ok(victim) = self.world.mobile_snapshot(mobile) {
            self.announce_poison(&victim, level).await;
        }
        self.show_poison(mobile).await;
        true
    }

    /// What poison `level` does to `victim`, over its head (`0xAE`, hue `0x21`): its own
    /// player feels it, those around see it.
    async fn announce_poison(&self, victim: &MobileSnapshot, level: u8) {
        let own = self.serial_to_session.get(&victim.serial).copied();
        for session in self.sessions_seeing(victim) {
            let text = if Some(session) == own {
                poison::felt_by_victim(level).to_string()
            } else {
                poison::seen_by_others(level, &victim.name)
            };
            self.send_packet(
                session,
                ServerPacket::UnicodeMessage {
                    serial: victim.serial,
                    graphic: victim.body,
                    msg_type: 0x00,
                    hue: POISON_HUE,
                    font: 3,
                    lang: "ENU".to_string(),
                    name: victim.name.clone(),
                    text,
                },
            )
            .await;
        }
    }

    /// Shows `mobile`'s poison as it stands now to everyone who sees it (RFC-0029 §4): `0x17`
    /// to clients from `7.0.0.0`, the mobile flags to older ones (`0x20` to its own player,
    /// `0x77` to the others).
    async fn show_poison(&mut self, mobile: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let own = self.serial_to_session.get(&mobile).copied();
        let value = self
            .world
            .poison_of(mobile)
            .map_or(0, |level| level.saturating_add(1));
        for session in self.sessions_seeing(&snapshot) {
            if self.version_of(session).stygian_abyss() {
                self.send_packet(
                    session,
                    ServerPacket::Healthbar {
                        serial: mobile,
                        color: HEALTHBAR_POISON,
                        value,
                    },
                )
                .await;
            } else if Some(session) == own {
                self.send_draw_game_player(session, &snapshot).await;
            } else if let Some(&viewer) = self.session_to_serial.get(&session) {
                let moving = self.moving_packet(&snapshot, viewer);
                self.send_packet(session, moving).await;
            }
        }
    }

    /// Gives back the hits, stamina and mana due this tick (RFC-0023 §10) through `Regenerate`
    /// commands, and shows them: `0xA1` to everyone who sees a mobile whose hits rose, `0xA3`
    /// and `0xA2` to its own player for stamina and mana.
    async fn run_regen(&mut self) {
        let gains = self.regen.due(&self.world, self.tick);
        for gain in gains {
            let regen::Gain {
                mobile,
                hits,
                stam,
                mana,
            } = gain;
            if self
                .apply_command(GameCommand::Regenerate {
                    mobile,
                    hits,
                    stam,
                    mana,
                })
                .is_err()
            {
                continue;
            }
            if hits > 0
                && let Ok(snapshot) = self.world.mobile_snapshot(mobile)
            {
                self.announce_hits(&snapshot).await;
            }
            let Some(&session) = self.serial_to_session.get(&mobile) else {
                continue;
            };
            let vitals = self.world.vitals_of(mobile).unwrap_or_default();
            if stam > 0 {
                self.send_packet(
                    session,
                    ServerPacket::UpdateStamina {
                        serial: mobile,
                        stam_max: vitals.stam_max,
                        stam: vitals.stam,
                    },
                )
                .await;
            }
            if mana > 0 {
                self.send_packet(
                    session,
                    ServerPacket::UpdateMana {
                        serial: mobile,
                        mana_max: vitals.mana_max,
                        mana: vitals.mana,
                    },
                )
                .await;
            }
        }
    }

    /// One use of `skill` by `mobile` (RFC-0015 phase 2): a gain the roll grants goes through
    /// [`Self::apply_command`] as `GainSkill`, and the mobile's player gets a `0x3A` single
    /// update for each skill that moved (the one that rose, and one set to fall that gave way).
    /// A use that succeeds also rolls [`gains::StatGains`]: each `GainStat` goes the same way,
    /// and the player gets a fresh `0x11` status. Returns whether the use succeeded.
    async fn use_skill(
        &mut self,
        mobile: Serial,
        skill: u8,
        difficulty: gains::Difficulty,
    ) -> bool {
        let used = gains::check(&self.world, mobile, skill, difficulty, self.tick);
        if let Some(gain) = used.gain {
            let before = self.world.skills_of(mobile).unwrap_or_default();
            if self.apply_command(gain).is_ok()
                && let Some(&session) = self.serial_to_session.get(&mobile)
            {
                let after = self.world.skills_of(mobile).unwrap_or_default();
                for (id, (was, now)) in (0_u16..).zip(before.0.iter().zip(&after.0)) {
                    if was != now {
                        self.send_packet(
                            session,
                            ServerPacket::SkillUpdate {
                                skill: skill_entry(id, *now),
                            },
                        )
                        .await;
                    }
                }
            }
        }
        if used.success {
            let gains = self.stat_gains.check(&self.world, mobile, skill, self.tick);
            let mut changed = false;
            for gain in gains {
                changed |= self.apply_command(gain).is_ok();
            }
            if changed && let Some(&session) = self.serial_to_session.get(&mobile) {
                self.send_status(session, mobile, mobile).await;
            }
        }
        used.success
    }

    /// `0x6E`: `mobile` plays `animation` once, for everyone who sees it.
    async fn animate(&self, mobile: &MobileSnapshot, animation: bodies::Animation) {
        let packet = ServerPacket::MobileAnimation {
            serial: mobile.serial,
            action: animation.action,
            frame_count: animation.frames,
            repeat_count: 1,
            forward: true,
            repeat: false,
            delay: 0,
        };
        for session in self.sessions_seeing(mobile) {
            self.send_packet(session, packet.clone()).await;
        }
    }

    /// `0x54`: `sound` plays where `mobile` stands, for everyone who sees it.
    async fn play_sound(&self, mobile: &MobileSnapshot, sound: u16) {
        let packet = ServerPacket::PlaySound {
            sound,
            pos: mobile.pos,
        };
        for session in self.sessions_seeing(mobile) {
            self.send_packet(session, packet.clone()).await;
        }
    }

    /// `0xA1` hits of `mobile` to everyone who sees it: exact to its own player and its party,
    /// out of 25 to the rest (RFC-0016). Its party gets them wherever it is (RFC-0030 §3).
    async fn announce_hits(&self, mobile: &MobileSnapshot) {
        let vitals = self.world.vitals_of(mobile.serial).unwrap_or_default();
        let own = self.serial_to_session.get(&mobile.serial).copied();
        let (hidden, hidden_max) = hidden_hits(vitals.hits, vitals.hits_max);
        let mut sessions = self.sessions_seeing(mobile);
        for (&member, &session) in &self.serial_to_session {
            if self.parties.together(member, mobile.serial) && !sessions.contains(&session) {
                sessions.push(session);
            }
        }
        for session in sessions {
            let exact = Some(session) == own
                || self
                    .session_to_serial
                    .get(&session)
                    .is_some_and(|&viewer| self.parties.together(viewer, mobile.serial));
            let (hits_max, hits) = if exact {
                (vitals.hits_max, vitals.hits)
            } else {
                (hidden_max, hidden)
            };
            self.send_packet(
                session,
                ServerPacket::UpdateHits {
                    serial: mobile.serial,
                    hits_max,
                    hits,
                },
            )
            .await;
        }
    }

    /// The poison level the blows of `swinger` carry: its spawn rule's (RFC-0029 §6), when it
    /// is a creature whose rule names one.
    fn venom_of(&self, swinger: &MobileSnapshot) -> Option<u8> {
        let creature = self.world.creature(swinger.serial)?;
        loot::rule_of(&self.config.creatures, &creature, swinger)?.poison
    }

    /// Fills the corpse of the creature `fallen` with its rule's loot (RFC-0023 §8), before
    /// anyone is shown the corpse, so its contents go out with it.
    fn fill_corpse(&mut self, creature: &Creature, fallen: &MobileSnapshot, corpse: Serial) {
        let Some(rule) = loot::rule_of(&self.config.creatures, creature, fallen) else {
            return;
        };
        for command in loot::loot_commands(&self.world, rule, corpse, self.tick) {
            if let Err(rejection) = self.apply_command(command.clone()) {
                warn!(?command, ?rejection, "loot not put in the corpse");
            }
        }
    }

    /// Shows a death (RFC-0023 §6). `fallen` is the mobile as it stood before the blow. Who
    /// sees it gets `0xAF`, then the corpse with what it wears (`0x89`, `0x3C`). A creature is
    /// gone (`0x1D`). A ghost's own player first loses sight of what went into the corpse
    /// (`0x1D`), then gets the corpse, `0x2C`, and is redrawn (`0x20`,
    /// the robe with `0x2E`, `0xA1`) and now sees the ghosts around it; the living who saw it
    /// die lose sight of the ghost (`0x1D`) and other ghosts see it (`0x78`), see
    /// [`Self::sees`]. Everyone who saw it die hears its death cry (`0x54`).
    async fn announce_death(&mut self, fallen: &MobileSnapshot, corpse: Serial) {
        let mobile = fallen.serial;
        let own = self.serial_to_session.get(&mobile).copied();
        let viewers = self.sessions_near(fallen);
        let roll = creatures::mix(u64::from(mobile.raw()) ^ self.tick);
        if let Some(sound) = bodies::death_sound(fallen.body, roll) {
            let cry = ServerPacket::PlaySound {
                sound,
                pos: fallen.pos,
            };
            for &session in &viewers {
                self.send_packet(session, cry.clone()).await;
            }
        }
        for &session in &viewers {
            if Some(session) == own {
                // Its client still holds what it wore and carried: gone before the corpse comes,
                // which brings back what the corpse wears (`0x89`).
                for item in self.world.items_in_container(corpse).unwrap_or_default() {
                    self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                        .await;
                }
            } else {
                self.send_packet(
                    session,
                    ServerPacket::DeathAnimation {
                        killed: mobile,
                        corpse,
                    },
                )
                .await;
            }
            self.send_world_item(session, corpse).await;
        }
        self.combat.corpse_fell(corpse, self.tick);
        let Ok(ghost) = self.world.mobile_snapshot(mobile) else {
            for session in viewers {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: mobile })
                    .await;
            }
            return;
        };
        if let Some(session) = own {
            self.send_packet(session, ServerPacket::DeathStatus { action: 2 })
                .await;
            self.send_draw_game_player(session, &ghost).await;
        }
        for &session in &viewers {
            if Some(session) == own {
                continue;
            }
            let sees_ghost = self
                .session_to_serial
                .get(&session)
                .is_some_and(|&viewer| self.sees(viewer, &ghost));
            if sees_ghost {
                self.send_mobile_incoming(session, mobile).await;
            } else {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: mobile })
                    .await;
            }
        }
        self.reshow_ghosts_to(&ghost).await;
        let robe = self
            .world
            .worn_items(mobile)
            .unwrap_or_default()
            .into_iter()
            .find(|worn| worn.layer == Layer::OuterTorso);
        if let Some(robe) = robe {
            self.show_worn_item(mobile, robe.serial).await;
        }
        self.announce_hits(&ghost).await;
    }

    /// Resurrects `mobile` when it is a ghost within [`combat::ANKH_RANGE`] of an ankh or
    /// [`npcs::HEALER_RANGE`] of a healer (RFC-0026 §5), and shows it: the healer's line, then
    /// `0x2C` and `0x20` to its own player, `0x78` to everyone else, then `0xA1`. Its player
    /// no longer sees the ghosts around it that do not manifest (`0x1D`).
    async fn resurrect_near_ankh(&mut self, mobile: Serial) {
        if self.world.dead(mobile).is_none() {
            return;
        }
        let Ok(ghost) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let healer = npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Healer,
            ghost.facet,
            ghost.pos,
            npcs::HEALER_RANGE,
        )
        .first()
        .copied();
        if healer.is_none() && !combat::near_ankh(&self.world, &ghost) {
            return;
        }
        if let Some(healer) = healer {
            self.npc_say(healer, npcs::HEALER_LINE).await;
        }
        if self
            .apply_command(GameCommand::Resurrect { mobile })
            .is_err()
        {
            return;
        }
        let Ok(alive) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let own = self.serial_to_session.get(&mobile).copied();
        if let Some(session) = own {
            self.send_packet(session, ServerPacket::DeathStatus { action: 1 })
                .await;
            self.send_draw_game_player(session, &alive).await;
        }
        for session in self.sessions_seeing(&alive) {
            if Some(session) != own {
                self.send_mobile_incoming(session, mobile).await;
            }
        }
        self.reshow_ghosts_to(&alive).await;
        self.announce_hits(&alive).await;
    }

    /// Lets the corpses whose time is up decay (RFC-0023 §6) through `DecayCorpse` commands,
    /// and removes them from view (`0x1D`).
    async fn run_decay(&mut self) {
        let due = self.combat.decayed(&self.world, self.tick);
        for corpse in due {
            let seen_by = self
                .world
                .ground_item(corpse)
                .ok()
                .map(|ground| {
                    self.world
                        .mobiles_in_range(ground.facet, ground.pos, DEFAULT_AOI_RANGE)
                        .into_iter()
                        .filter_map(|seer| self.serial_to_session.get(&seer).copied())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            self.law.corpse_gone(corpse);
            if self
                .apply_command(GameCommand::DecayCorpse { item: corpse })
                .is_ok()
            {
                for session in seen_by {
                    self.send_packet(session, ServerPacket::RemoveEntity { serial: corpse })
                        .await;
                }
            }
        }
    }

    /// `0x72`: enters or leaves war mode. Who keeps seeing the player gets its new stance
    /// (`0x77`); a ghost that enters war mode manifests to the living in view (`0x78`) and
    /// fades from them when it leaves it (`0x1D`), see [`Self::sees`].
    async fn handle_war_mode(&mut self, session: SessionId, war_mode: bool) {
        if war_mode && let Some(&serial) = self.session_to_serial.get(&session) {
            self.reveal(serial).await;
        }
        if let Some(&serial) = self.session_to_serial.get(&session)
            && let Ok(before) = self.world.mobile_snapshot(serial)
        {
            let saw: BTreeSet<SessionId> = self.sessions_seeing(&before).into_iter().collect();
            if self
                .apply_command(GameCommand::SetWarMode {
                    mobile: serial,
                    war_mode,
                })
                .is_ok()
                && let Ok(after) = self.world.mobile_snapshot(serial)
            {
                let sees: BTreeSet<SessionId> = self.sessions_seeing(&after).into_iter().collect();
                for &other in sees.iter().filter(|&&other| other != session) {
                    if saw.contains(&other) {
                        let Some(&viewer) = self.session_to_serial.get(&other) else {
                            continue;
                        };
                        let moving = self.moving_packet(&after, viewer);
                        self.send_packet(other, moving).await;
                    } else {
                        self.send_mobile_incoming(other, serial).await;
                    }
                }
                for &other in saw.difference(&sees) {
                    self.send_packet(other, ServerPacket::RemoveEntity { serial })
                        .await;
                }
            }
        }
        self.send_packet(session, ServerPacket::WarModeAck { war_mode })
            .await;
    }

    /// `0x07`: lifts an item within reach (see [`Self::reach`]) onto the player's cursor, or
    /// refuses it with `0x27`. Who saw it on the ground or worn is sent `0x1D`.
    async fn handle_lift_request(&mut self, session: SessionId, raw: &[u8]) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(actor) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let mut r = PacketReader::new(raw);
        let Ok(0x07) = r.read_u8() else {
            return;
        };
        let Ok(item) = r.read_serial() else {
            return;
        };
        let Ok(amount) = r.read_u16_be() else {
            return;
        };
        if self.world.held_item(mobile).is_some() {
            self.reject_lift(session, LiftRejectReason::AlreadyHolding)
                .await;
            return;
        }
        let from = match self.reach(&actor, item) {
            Ok(from) => from,
            Err(reason) => {
                debug!(?session, %item, ?reason, "0x07 lift refused");
                self.reject_lift(session, reason).await;
                return;
            }
        };
        if !self.lift_from_trade(mobile, item).await {
            self.reject_lift(session, LiftRejectReason::NotYours).await;
            return;
        }
        let prior_container = self.world.contained_item(item).ok();
        let carried_before = weight::carried(&self.world, mobile);
        let worn_by_corpse = prior_container.as_ref().is_some_and(|contained| {
            self.world
                .corpse_clothing(contained.container)
                .is_ok_and(|clothing| clothing.iter().any(|&(worn, _)| worn == item))
        });
        // Only a stack splits: a partial lift of anything else takes it whole (RFC-0025 §1).
        let amount = self
            .world
            .item_stack(item)
            .is_ok_and(|stack| self.stackable(stack.graphic))
            .then_some(amount);
        let Ok(remainder) = self.apply_command(GameCommand::LiftItem {
            mobile,
            item,
            amount,
        }) else {
            self.reject_lift(session, LiftRejectReason::CannotLift)
                .await;
            return;
        };
        if let Some(contained) = prior_container {
            self.hide_from_container(session, contained.container, item)
                .await;
            if let Some(left) = remainder {
                self.show_in_container(contained.container, left).await;
            }
            if worn_by_corpse {
                self.undress_corpse(session, contained.container, item)
                    .await;
            }
        } else if let Some(left) = remainder {
            self.announce_item(left).await;
        }
        if let ClaimControl::OnGround {
            via_container: Some(container),
            ..
        } = from
        {
            let corpse = self.outermost_container(container);
            if let Some(act) = self.law.loot(&self.world, mobile, corpse, self.tick) {
                self.after_act(mobile, act, None).await;
            }
        }
        match from {
            ClaimControl::OnGround {
                facet,
                pos,
                via_container: None,
            } => self.remove_ground_item_from_view(facet, pos, item).await,
            ClaimControl::PossessedBy {
                via_container: None,
                ..
            } => {
                self.remove_from_viewers_of(&actor, item).await;
                // Taking off a weapon or armor changes the damage and armor on the status bar.
                self.send_status(session, mobile, mobile).await;
                return;
            }
            _ => {}
        }
        if weight::carried(&self.world, mobile) != carried_before {
            self.send_status(session, mobile, mobile).await;
        }
    }

    /// Where `item` is, if `actor` may lift it from there or drop into it: on the ground (or
    /// in a container on the ground) within [`ITEM_REACH`] tiles on the same facet, or worn or
    /// carried by `actor` itself. Never from another mobile, or from anyone's cursor.
    fn reach(
        &self,
        actor: &MobileSnapshot,
        item: Serial,
    ) -> Result<ClaimControl, LiftRejectReason> {
        match self.world.effective_claim_holder(item) {
            Ok(at @ ClaimControl::OnGround { facet, pos, .. }) => {
                if facet == actor.facet && actor.pos.chebyshev_distance(pos) <= ITEM_REACH {
                    Ok(at)
                } else {
                    Err(LiftRejectReason::OutOfRange)
                }
            }
            Ok(at @ ClaimControl::PossessedBy { mobile, .. }) if mobile == actor.serial => {
                match self.in_bank(item) {
                    // The bank box itself never moves; what is in it, only while it is open.
                    Some((_, bank)) if bank == item => Err(LiftRejectReason::CannotLift),
                    Some(_) if !self.bank_is_open(mobile) => Err(LiftRejectReason::OutOfRange),
                    _ => Ok(at),
                }
            }
            Ok(ClaimControl::PossessedBy { .. }) => Err(LiftRejectReason::NotYours),
            Ok(ClaimControl::HeldOnCursor { .. } | ClaimControl::Unplaced) | Err(_) => {
                Err(LiftRejectReason::CannotLift)
            }
        }
    }

    /// `0x27`: the client puts the item on its cursor back where it was lifted from.
    async fn reject_lift(&self, session: SessionId, reason: LiftRejectReason) {
        self.send_packet(session, ServerPacket::LiftReject { reason })
            .await;
    }

    /// A refused drop: the client is told (`0x27`), the item goes back where it was lifted from
    /// (or to the holder's feet if that place is gone) and everyone who sees it there is shown it.
    async fn return_held_item(
        &mut self,
        session: SessionId,
        mobile: Serial,
        reason: LiftRejectReason,
    ) {
        self.reject_lift(session, reason).await;
        let Some(item) = self.world.held_item(mobile) else {
            return;
        };
        if self
            .apply_command(GameCommand::ReturnHeldItem { mobile })
            .is_err()
        {
            return;
        }
        match self.world.effective_claim_holder(item) {
            Ok(ClaimControl::OnGround {
                via_container: None,
                ..
            }) => self.announce_item(item).await,
            Ok(ClaimControl::PossessedBy {
                mobile: wearer,
                via_container: None,
            }) => {
                self.show_worn_item(wearer, item).await;
                self.send_status(session, mobile, mobile).await;
            }
            _ => {
                if let Ok(contained) = self.world.contained_item(item) {
                    self.show_in_container(contained.container, item).await;
                }
            }
        }
    }

    /// Sessions whose player sees `mobile` ([`Self::sees`]), `mobile`'s own included.
    fn sessions_seeing(&self, mobile: &MobileSnapshot) -> Vec<SessionId> {
        self.world
            .mobiles_in_range(mobile.facet, mobile.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter(|&seer| self.sees(seer, mobile))
            .filter_map(|seer| self.serial_to_session.get(&seer).copied())
            .collect()
    }

    /// Sessions whose player has `mobile`'s tile in view, whether or not it sees `mobile`.
    fn sessions_near(&self, mobile: &MobileSnapshot) -> Vec<SessionId> {
        self.world
            .mobiles_in_range(mobile.facet, mobile.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter_map(|seer| self.serial_to_session.get(&seer).copied())
            .collect()
    }

    /// Whether `viewer` sees `target` in its view range (RFC-0023 §6): the living see a ghost
    /// only while it is in war mode (it manifests), and ghosts see everyone, as ModernUO's
    /// `Mobile.CanSee`.
    /// A hidden mobile is seen by no one else, ghosts included.
    fn sees(&self, viewer: Serial, target: &MobileSnapshot) -> bool {
        viewer == target.serial
            || (!target.hidden
                && (target.war_mode
                    || self.world.dead(target.serial).is_none()
                    || self.world.dead(viewer).is_some()))
    }

    /// After `mobile` changed how it is seen (hidden or not): its own player gets it redrawn
    /// (`0x20`); who saw it before (`saw`, from [`Self::sessions_seeing`]) and still does gets
    /// `0x77`, who now sees it gets `0x78`, and who no longer does gets `0x1D`.
    pub(crate) async fn show_change(&mut self, mobile: Serial, saw: &BTreeSet<SessionId>) {
        let Ok(after) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let own = self.serial_to_session.get(&mobile).copied();
        if let Some(session) = own {
            self.send_draw_game_player(session, &after).await;
        }
        let sees: BTreeSet<SessionId> = self.sessions_seeing(&after).into_iter().collect();
        let moving = |version| ServerPacket::MobileMoving {
            serial: mobile,
            body: after.body,
            pos: after.pos,
            direction: after.direction,
            running: after.running,
            hue: after.hue,
            flags: mobile_flags(&after, version),
            notoriety: after.notoriety,
        };
        for &other in sees.iter().filter(|&&other| Some(other) != own) {
            if saw.contains(&other) {
                self.send_packet(other, moving(self.version_of(other)))
                    .await;
            } else {
                self.send_mobile_incoming(other, mobile).await;
            }
        }
        for &other in saw.difference(&sees) {
            if Some(other) != own {
                self.send_packet(other, ServerPacket::RemoveEntity { serial: mobile })
                    .await;
            }
        }
    }

    /// Shows the ghosts in `viewer`'s view that do not manifest (see [`Self::sees`]) to its
    /// player after it died (`0x78`), or hides them after it came back to life (`0x1D`).
    async fn reshow_ghosts_to(&self, viewer: &MobileSnapshot) {
        let Some(&session) = self.serial_to_session.get(&viewer.serial) else {
            return;
        };
        let dead = self.world.dead(viewer.serial).is_some();
        for other in self.others_in_view(viewer) {
            let hidden_ghost = self.world.dead(other).is_some()
                && self
                    .world
                    .mobile_snapshot(other)
                    .is_ok_and(|ghost| !ghost.war_mode);
            if !hidden_ghost {
                continue;
            }
            if dead {
                self.send_mobile_incoming(session, other).await;
            } else {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: other })
                    .await;
            }
        }
    }

    /// `0x1D` for an item `wearer` no longer wears, to everyone who sees `wearer`.
    async fn remove_from_viewers_of(&self, wearer: &MobileSnapshot, item: Serial) {
        for session in self.sessions_seeing(wearer) {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                .await;
        }
    }

    /// `0x2E` for an item `wearer` now wears, to everyone who sees `wearer`.
    async fn show_worn_item(&self, wearer: Serial, item: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(wearer) else {
            return;
        };
        let Some(worn) = self
            .world
            .worn_items(wearer)
            .unwrap_or_default()
            .into_iter()
            .find(|worn| worn.serial == item)
        else {
            return;
        };
        for session in self.sessions_seeing(&snapshot) {
            self.send_packet(
                session,
                ServerPacket::WornItem {
                    serial: worn.serial,
                    graphic: worn.graphic,
                    layer: worn.layer,
                    mobile: wearer,
                    hue: worn.hue,
                },
            )
            .await;
        }
    }

    /// `0x08`: drops the held item on the ground or into a container, within [`ITEM_REACH`].
    /// The ground is `0xFFFFFFFF`, as the game window sends it, or `0`, as ClassicUO's
    /// `GameActions.DropItem` callers that name no container do (RunUO reads both as ground). A refused drop sends the item back (`0x27`); an accepted one is
    /// confirmed with `0x29` to clients from 6.0.1.7.
    async fn handle_drop_request(
        &mut self,
        session: SessionId,
        net_client_version: ClientVersion,
        raw: &[u8],
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(actor) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let client_version = self
            .sessions
            .get(&session)
            .map_or(net_client_version, |s| s.client_version);
        let mut r = PacketReader::new(raw);
        let Ok(0x08) = r.read_u8() else {
            return;
        };
        let Ok(item) = r.read_serial() else {
            return;
        };
        let (Ok(x), Ok(y), Ok(z)) = (r.read_u16_be(), r.read_u16_be(), r.read_i8()) else {
            return;
        };
        if client_version.container_grid_lines() && r.read_u8().is_err() {
            return;
        }
        let Ok(target_serial) = r.read_serial() else {
            return;
        };
        if self.world.held_item(mobile) != Some(item) {
            debug!(?session, %item, "0x08 drop of an item not on the cursor ignored");
            return;
        }
        if self
            .drop_into_trade(session, mobile, item, target_serial, (x, y))
            .await
        {
            return;
        }
        let target = if target_serial == Serial::MINUS_ONE || target_serial.raw() == 0 {
            self.ground_drop(&actor, x, y, z)
        } else {
            self.container_drop_target(mobile, target_serial, Point3D::new(x, y, 0))
                .ok_or(LiftRejectReason::OutOfRange)
        };
        let stack = (target_serial != Serial::MINUS_ONE && target_serial.raw() != 0)
            .then(|| self.stack_drop_target(&actor, item, target_serial, (x, y)))
            .flatten();
        let target = match stack.map_or(target, Ok) {
            Ok(target) => target,
            Err(reason) => {
                debug!(?session, %item, ?reason, "0x08 drop refused");
                self.return_held_item(session, mobile, reason).await;
                return;
            }
        };
        if self.overfills_backpack(mobile, item, &target) {
            debug!(?session, %item, "0x08 drop refused: the backpack is full");
            self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                .await;
            self.system_message(session, CONTAINER_TOO_HEAVY).await;
            return;
        }
        let carried_before = weight::carried(&self.world, mobile);
        if self
            .apply_command(GameCommand::DropItem {
                mobile,
                item,
                target,
            })
            .is_err()
        {
            self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                .await;
            return;
        }
        match target {
            DropTarget::Ground { .. } => self.announce_item(item).await,
            DropTarget::Container { container, .. } => {
                self.show_in_container(container, item).await;
            }
            DropTarget::Stack { stack } => {
                // The held item joined the stack and is gone; the stack shows its new amount.
                self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                    .await;
                match self.world.contained_item(stack) {
                    Ok(contained) => self.show_in_container(contained.container, stack).await,
                    Err(_) => self.announce_item(stack).await,
                }
            }
        }
        if weight::carried(&self.world, mobile) != carried_before {
            self.send_status(session, mobile, mobile).await;
        }
        if client_version.container_grid_lines() {
            self.send_packet(session, ServerPacket::DropAck).await;
        }
    }

    /// Whether dropping `item` at `target` would put more than [`weight::BACKPACK_MAX_WEIGHT`]
    /// stones in `mobile`'s own backpack (RFC-0025 §2). Other containers hold any weight.
    fn overfills_backpack(&self, mobile: Serial, item: Serial, target: &DropTarget) -> bool {
        let inside = match *target {
            DropTarget::Container { container, .. } => container,
            DropTarget::Stack { stack } => stack,
            DropTarget::Ground { .. } => return false,
        };
        let Ok(ItemRoot::Worn {
            item: pack,
            mobile: wearer,
        }) = self.world.item_root(inside)
        else {
            return false;
        };
        let is_backpack = self
            .world
            .equipped_items(mobile)
            .unwrap_or_default()
            .contains(&(pack, Layer::Backpack));
        wearer == mobile
            && is_backpack
            && weight::contents_weight(&self.world, pack) + weight::load(&self.world, item)
                > weight::BACKPACK_MAX_WEIGHT
    }

    /// The ground tile a drop at `(x, y, z)` lands on: within [`ITEM_REACH`] of `actor`, and with
    /// terrain on the tile's highest standable surface (a tile with none refuses the drop).
    fn ground_drop(
        &self,
        actor: &MobileSnapshot,
        x: u16,
        y: u16,
        z: i8,
    ) -> Result<DropTarget, LiftRejectReason> {
        let at = Point3D::new(x, y, z);
        if actor.pos.chebyshev_distance(at) > ITEM_REACH {
            return Err(LiftRejectReason::OutOfRange);
        }
        let z = match self.config.terrain.as_deref() {
            Some(data) => match data.top_z(actor.facet, x, y) {
                Ok(Some(top)) => top,
                Ok(None) | Err(_) => return Err(LiftRejectReason::CannotLift),
            },
            None => z,
        };
        Ok(DropTarget::Ground {
            facet: actor.facet,
            pos: Point3D::new(x, y, z),
        })
    }

    /// `0x13`: wears the item on the player's cursor, as ClassicUO sends it when the item is
    /// dropped on the paperdoll. Only the player dresses themselves; a refusal sends `0x27` and
    /// puts the item back. Everyone who sees the player gets `0x2E`, and clients that wait for
    /// it get `0x29`, which also lets ClassicUO forget the item it was holding.
    async fn handle_equip_request(
        &mut self,
        session: SessionId,
        net_client_version: ClientVersion,
        raw: &[u8],
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let mut r = PacketReader::new(raw);
        let Ok(0x13) = r.read_u8() else {
            return;
        };
        let (Ok(item), Ok(layer), Ok(wearer)) = (r.read_serial(), r.read_u8(), r.read_serial())
        else {
            return;
        };
        if self.world.held_item(mobile) != Some(item) {
            debug!(?session, %item, "0x13 equip of an item not on the cursor ignored");
            return;
        }
        // ClassicUO sends `0` (or the player) when the item is dropped on its own paperdoll.
        let wearer = if wearer.raw() == 0 { mobile } else { wearer };
        let layer = if wearer == mobile {
            self.wear_layer(item, layer)
        } else {
            Err(LiftRejectReason::NotYours)
        };
        let layer = match layer {
            Ok(layer) => layer,
            Err(reason) => {
                debug!(?session, %item, ?reason, "0x13 equip refused");
                self.return_held_item(session, mobile, reason).await;
                return;
            }
        };
        if self
            .apply_command(GameCommand::EquipItem {
                mobile,
                item,
                wearer,
                layer,
            })
            .is_err()
        {
            self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                .await;
            return;
        }
        self.show_worn_item(wearer, item).await;
        // What it wields and wears shows on its status bar (damage range, armor rating).
        self.send_status(session, mobile, mobile).await;
        let client_version = self
            .sessions
            .get(&session)
            .map_or(net_client_version, |s| s.client_version);
        if client_version.container_grid_lines() {
            self.send_packet(session, ServerPacket::DropAck).await;
        }
    }

    /// The layer an item may be worn on. The client's choice is taken when it names a layer
    /// a player dresses (not hair, beard, mount or bank box); with tile data loaded, the item
    /// must also be wearable there, as its tile data says.
    fn wear_layer(&self, item: Serial, raw: u8) -> Result<Layer, LiftRejectReason> {
        let layer = Layer::from_wire(raw)
            .filter(|layer| {
                !matches!(
                    layer,
                    Layer::Hair
                        | Layer::FacialHair
                        | Layer::Mount
                        | Layer::ShopBuy
                        | Layer::ShopResale
                        | Layer::ShopSell
                        | Layer::Bank
                )
            })
            .ok_or(LiftRejectReason::CannotLift)?;
        if let Some(data) = self.config.terrain.as_deref() {
            let graphic = self
                .world
                .item_graphic(item)
                .map_err(|_| LiftRejectReason::CannotLift)?;
            let wearable = data.tiledata().static_tile(graphic).is_some_and(|tile| {
                tile.flags.contains(TileFlags::WEARABLE) && tile.quality == raw
            });
            if !wearable {
                return Err(LiftRejectReason::CannotLift);
            }
        }
        Ok(layer)
    }

    /// `0x34`: the client asks for a mobile's status or skills. Only the player's own skills
    /// are answered, with the full `0x3A` list (RFC-0015).
    async fn handle_status_request(
        &mut self,
        session: SessionId,
        request: StatusRequest,
        serial: Serial,
    ) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if request == StatusRequest::Status {
            self.send_status(session, own, serial).await;
            if serial == own {
                self.send_stat_locks(session, own).await;
            }
            return;
        }
        if request != StatusRequest::Skills || serial != own {
            debug!(?session, ?request, %serial, "0x34 status request ignored");
            return;
        }
        let Ok(skills) = self.world.skills_of(own) else {
            return;
        };
        let skills = skills
            .0
            .iter()
            .zip(0u16..)
            .map(|(value, id)| skill_entry(id, *value))
            .collect();
        self.send_packet(session, ServerPacket::SkillList { skills })
            .await;
    }

    /// The player's own mobile and `target`, if the player may look at it: itself, or a mobile
    /// in view (RFC-0016).
    fn visible_to(&self, session: SessionId, target: Serial) -> Option<(Serial, MobileSnapshot)> {
        let own = *self.session_to_serial.get(&session)?;
        let seen = self.world.mobile_snapshot(target).ok()?;
        if target != own {
            let viewer = self.world.mobile_snapshot(own).ok()?;
            if viewer.facet != seen.facet
                || viewer.pos.chebyshev_distance(seen.pos) > DEFAULT_AOI_RANGE
                || !self.sees(own, &seen)
            {
                return None;
            }
        }
        Some((own, seen))
    }

    /// `0x34` type `4`: the status bar. The player's own has every detail; another mobile's
    /// has its name and hits out of 25, as ModernUO hides real hits (RFC-0016), but a party
    /// member's real ones (RFC-0030 §3).
    async fn send_status(&mut self, session: SessionId, own: Serial, target: Serial) {
        let Some((_, seen)) = self.visible_to(session, target) else {
            debug!(?session, %target, "0x34 status request for a mobile out of view ignored");
            return;
        };
        let Ok(vitals) = self.world.vitals_of(target) else {
            return;
        };
        let packet = if target == own {
            let stats = self
                .world
                .stats_of(target)
                .ok()
                .flatten()
                .unwrap_or_default();
            ServerPacket::MobileStatus {
                serial: target,
                name: seen.name,
                hits: vitals.hits,
                hits_max: vitals.hits_max,
                can_rename: false,
                details: Some(status_details(
                    seen.body,
                    stats,
                    &vitals,
                    combat::status_damage(&self.world, target),
                    armor::WornArmor::of(&self.world, target).total(),
                    weight::carried(&self.world, target),
                )),
            }
        } else {
            let (hits, hits_max) = if self.parties.together(own, target) {
                (vitals.hits, vitals.hits_max)
            } else {
                hidden_hits(vitals.hits, vitals.hits_max)
            };
            ServerPacket::MobileStatus {
                serial: target,
                name: seen.name,
                hits,
                hits_max,
                can_rename: false,
                details: None,
            }
        };
        self.send_packet(session, packet).await;
    }

    /// `0x09`: the name of a mobile in view, over its head, in its notoriety color.
    async fn handle_single_click(&mut self, session: SessionId, serial: Serial) {
        let Some((_, seen)) = self.visible_to(session, serial) else {
            debug!(?session, %serial, "0x09 click on nothing in view ignored");
            return;
        };
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial,
                graphic: seen.body,
                msg_type: LABEL_MESSAGE,
                hue: notoriety_hue(
                    self.notoriety_for(self.session_to_serial.get(&session).copied(), serial),
                ),
                font: 3,
                lang: "ENU".to_string(),
                name: seen.name.clone(),
                text: seen.name,
            },
        )
        .await;
    }

    /// `0x06`: double-clicking a person in view, or the paperdoll button, opens a paperdoll;
    /// double-clicking a container opens it, and an item that does something is used.
    async fn handle_double_click(&mut self, session: SessionId, serial: Serial, paperdoll: bool) {
        if !paperdoll && let Some(door) = doors::index_of(serial) {
            self.use_door(session, door).await;
            return;
        }
        if !paperdoll && let Some(gate) = moongates::gate_of(serial) {
            self.use_moongate(session, gate).await;
            return;
        }
        if !paperdoll && serial.is_item() {
            if !self.usable_outside_trade(session, serial).await {
                return;
            }
            if !self.use_item(session, serial).await {
                self.open_container(session, serial).await;
            }
            return;
        }
        if !paperdoll && let Some(&own) = self.session_to_serial.get(&session) {
            if serial == own && self.try_dismount(own).await {
                return;
            }
            if serial != own
                && self.visible_to(session, serial).is_some()
                && self.try_mount(session, own, serial).await
            {
                return;
            }
        }
        let target = if paperdoll {
            match self.session_to_serial.get(&session) {
                Some(&own) => own,
                None => return,
            }
        } else {
            serial
        };
        let Some((own, seen)) = self.visible_to(session, target) else {
            debug!(?session, %target, "0x06 double click on nothing in view ignored");
            return;
        };
        if !has_paperdoll(seen.body) {
            debug!(?session, %target, body = seen.body, "0x06 on a body with no paperdoll");
            return;
        }
        self.send_packet(
            session,
            ServerPacket::OpenPaperdoll {
                serial: target,
                text: seen.name,
                war_mode: seen.war_mode,
                can_lift: target == own,
            },
        )
        .await;
    }

    /// `0x3A`: the player changed the arrow beside one of their skills.
    /// `0xBF` `0x1A`: the player changed a stat's lock arrow in the status gump (RFC-0015 §5).
    /// The change is logged as `SetStatLock` and answered with the locks as they now stand.
    async fn handle_stat_lock(&mut self, session: SessionId, stat: Stat, lock: SkillLock) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        if self
            .apply_command(GameCommand::SetStatLock { mobile, stat, lock })
            .is_ok()
        {
            self.send_stat_locks(session, mobile).await;
        }
    }

    /// `0xBF` `0x19` type 2: `mobile`'s stat locks, for its own status gump.
    async fn send_stat_locks(&mut self, session: SessionId, mobile: Serial) {
        if let Ok(locks) = self.world.stat_locks_of(mobile) {
            self.send_packet(
                session,
                ServerPacket::StatLocks {
                    serial: mobile,
                    locks,
                },
            )
            .await;
        }
    }

    async fn handle_skill_lock(&mut self, session: SessionId, skill: u16, lock: SkillLock) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let Some(skill) = u8::try_from(skill)
            .ok()
            .filter(|&id| usize::from(id) < SKILL_COUNT)
        else {
            warn!(
                ?session,
                skill, "0x3A lock change for an unknown skill ignored"
            );
            return;
        };
        if self
            .apply_command(GameCommand::SetSkillLock {
                mobile,
                skill,
                lock,
            })
            .is_err()
        {
            return;
        }
        let Ok(skills) = self.world.skills_of(mobile) else {
            return;
        };
        if let Some(value) = skills.get(skill) {
            self.send_packet(
                session,
                ServerPacket::SkillUpdate {
                    skill: skill_entry(u16::from(skill), value),
                },
            )
            .await;
        }
    }

    async fn handle_unicode_speech(
        &mut self,
        session: SessionId,
        speech_type: u8,
        hue: u16,
        font: u16,
        lang: String,
        text: String,
    ) {
        let Some(&serial) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(snapshot) = self.world.mobile_snapshot(serial) else {
            return;
        };

        let nearby =
            self.world
                .mobiles_in_range(snapshot.facet, snapshot.pos, DEFAULT_SPEECH_RANGE);

        let message = ServerPacket::UnicodeMessage {
            serial: snapshot.serial,
            graphic: snapshot.body,
            msg_type: speech_type,
            hue,
            font,
            lang,
            name: snapshot.name,
            text,
        };

        for target_serial in nearby {
            if let Some(&target_session) = self.serial_to_session.get(&target_serial) {
                self.send_packet(target_session, message.clone()).await;
            }
        }
        if let ServerPacket::UnicodeMessage { text, .. } = message {
            self.hear(session, serial, &text).await;
            self.hear_buyer(session, serial, &text).await;
            self.hear_seller(session, serial, &text).await;
            self.hear_pets(session, serial, &text).await;
        }
    }

    async fn handle_disconnect(&mut self, session: SessionId) {
        if let Some(&serial) = self.session_to_serial.get(&session) {
            self.cancel_trade_of(serial).await;
            self.leave_party(serial).await;
        }
        self.targets.remove(&session);
        self.crafting.forget(session);
        let account = self.sessions.remove(&session).and_then(|s| s.account);
        if let Some(id) = account
            && self.online_accounts.get(&id) == Some(&session)
        {
            self.online_accounts.remove(&id);
        }
        let Some(serial) = self.session_to_serial.remove(&session) else {
            return;
        };
        self.serial_to_session.remove(&serial);
        self.leave(account, serial).await;
    }

    /// `serial` goes with its session: out of the others' view, then logged out when it is an
    /// account's character, which stays in the world as it is, or removed with all it wears
    /// when it is a guest's. A guest first gets off its mount, shown to those around, so the
    /// mount stays behind in view.
    async fn leave(&mut self, account: Option<u64>, serial: Serial) {
        if account.is_none() {
            self.try_dismount(serial).await;
        }
        self.remove_from_others_view(serial).await;
        let _ = self.apply_command(leave_command(account, serial));
    }

    /// How `target` looks to `viewer`, or to a bystander with `None` (RFC-0027).
    fn notoriety_for(&self, viewer: Option<Serial>, target: Serial) -> Notoriety {
        self.law.notoriety(&self.world, viewer, target, self.tick)
    }

    /// `0x77` for `mobile` as `viewer` sees it, in its notoriety color for that viewer.
    fn moving_packet(&self, mobile: &MobileSnapshot, viewer: Serial) -> ServerPacket {
        ServerPacket::MobileMoving {
            serial: mobile.serial,
            body: mobile.body,
            pos: mobile.pos,
            direction: mobile.direction,
            running: mobile.running,
            hue: mobile.hue,
            flags: mobile_flags(
                mobile,
                self.serial_to_session
                    .get(&viewer)
                    .map_or(ClientVersion::DEFAULT_CLASSIC_UO, |&session| {
                        self.version_of(session)
                    }),
            ),
            notoriety: self.notoriety_for(Some(viewer), mobile.serial),
        }
    }

    /// Redraws each of `mobiles` (`0x77`) for everyone who sees it, its own player included,
    /// after its notoriety may have changed (RFC-0027).
    async fn refresh_notoriety(&self, mobiles: &BTreeSet<Serial>) {
        // A pet looks like its master (RFC-0032 §1), so it is redrawn with it.
        let mobiles: BTreeSet<Serial> = mobiles
            .iter()
            .flat_map(|&mobile| std::iter::once(mobile).chain(self.world.pets_of(mobile)))
            .collect();
        for &mobile in &mobiles {
            let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
                continue;
            };
            for seer in self
                .world
                .mobiles_in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
            {
                if let Some(&session) = self.serial_to_session.get(&seer)
                    && self.sees(seer, &snapshot)
                {
                    let moving = self.moving_packet(&snapshot, seer);
                    self.send_packet(session, moving).await;
                }
            }
        }
    }

    /// A system message to `mobile`'s player, if it has one.
    async fn tell_mobile(&self, mobile: Serial, text: &str) {
        let Some(&session) = self.serial_to_session.get(&mobile) else {
            return;
        };
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: Serial::MINUS_ONE,
                graphic: 0xFFFF,
                msg_type: 0x00,
                hue: 0x0035,
                font: 3,
                lang: "ENU".to_string(),
                name: "System".to_string(),
                text: text.to_string(),
            },
        )
        .await;
    }

    /// `attacker` attacks or swings at `defender` (RFC-0027): the law weighs it.
    async fn harm(&mut self, attacker: Serial, defender: Serial) {
        let act = self.law.attack(&self.world, attacker, defender, self.tick);
        self.after_act(attacker, act, Some(defender)).await;
    }

    /// Tells `doer` and those around what its act changed (RFC-0027): a new criminal hears so
    /// and turns gray, a crime in a guarded area lets guards be called on it for 15 seconds,
    /// and a new fight redraws both sides.
    async fn after_act(&mut self, doer: Serial, act: law::Act, other: Option<Serial>) {
        if act.became_criminal {
            self.tell_mobile(doer, "You've committed a criminal act!!")
                .await;
        }
        if act.criminal {
            let in_town = |serial: Serial| {
                self.world.mobile_snapshot(serial).is_ok_and(|snapshot| {
                    law::guarded(&self.config.guarded, snapshot.facet, snapshot.pos)
                })
            };
            if (in_town(doer) || other.is_some_and(in_town))
                && self.law.make_callable(doer, self.tick)
            {
                self.tell_mobile(doer, "Guards can now be called on you!")
                    .await;
            }
        }
        if act.became_criminal || act.new_aggression {
            let mut changed = BTreeSet::from([doer]);
            changed.extend(other);
            self.refresh_notoriety(&changed).await;
        }
    }

    /// `victim` died (RFC-0027): each person whose crime against it was fresh is counted a
    /// murder (`CountMurder`), as if the victim reported it, and the fight is over for everyone
    /// in it.
    async fn judge_death(&mut self, victim: Serial, murderers: &[Serial]) {
        for &murderer in murderers {
            if self
                .apply_command(GameCommand::CountMurder { murderer, victim })
                .is_err()
            {
                continue;
            }
            self.tell_mobile(murderer, "You have been reported for murder!")
                .await;
            if self.world.murders(murderer) == uo_ecsr::MURDERER_COUNT {
                self.tell_mobile(murderer, "You are now known as a murderer!")
                    .await;
            }
        }
        let fighters = self.law.end_fights(victim);
        self.refresh_notoriety(&fighters).await;
    }

    /// The container at the top of the chain that holds `container`, or itself.
    fn outermost_container(&self, container: Serial) -> Serial {
        let mut top = container;
        for _ in 0..64 {
            match self.world.contained_item(top) {
                Ok(contained) => top = contained.container,
                Err(_) => break,
            }
        }
        top
    }

    /// Plays the law for one tick (RFC-0027): redraws whoever stopped being a criminal or
    /// stopped fighting someone, tells whoever guards can no longer be called on, and sends
    /// away the guards whose work is done (`DespawnCreature`).
    async fn run_law(&mut self) {
        let expired = self.law.expire(self.tick);
        let mut changed: BTreeSet<Serial> = expired.criminals.into_iter().collect();
        for (attacker, defender) in expired.aggressions {
            changed.insert(attacker);
            changed.insert(defender);
        }
        self.refresh_notoriety(&changed).await;
        for mobile in expired.calls {
            self.tell_mobile(mobile, "Guards can no longer be called on you.")
                .await;
        }
        for guard in self.guards.dismissed(&self.world, self.tick) {
            self.remove_from_others_view(guard).await;
            if let Err(rejection) =
                self.apply_command(GameCommand::DespawnCreature { mobile: guard })
            {
                warn!(%guard, ?rejection, "guard not dismissed");
            }
        }
    }

    /// Whether guards called now near `mobile` would come for it (ModernUO
    /// `IsGuardCandidate`): a living criminal whose crime in a guarded area is fresh, or,
    /// inside a guarded area, a murderer or an aggressive creature. Never a guard.
    fn guard_candidate(&self, mobile: Serial) -> bool {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return false;
        };
        let alive = self.world.dead(mobile).is_none()
            && self
                .world
                .vitals_of(mobile)
                .is_ok_and(|vitals| vitals.hits > 0);
        if !alive || guards::is_guard(&self.world, mobile) {
            return false;
        }
        if self.law.is_callable(mobile, self.tick) && self.law.is_criminal(mobile, self.tick) {
            return true;
        }
        self.always_callable(&snapshot)
    }

    /// Whether `mobile` can have guards called on it for as long as it stays in a guarded area:
    /// a murderer or an aggressive creature there.
    fn always_callable(&self, mobile: &MobileSnapshot) -> bool {
        law::guarded(&self.config.guarded, mobile.facet, mobile.pos)
            && (law::is_murderer(&self.world, mobile.serial)
                || self
                    .world
                    .creature(mobile.serial)
                    .is_some_and(|creature| creature.temper == Temper::Aggressive))
    }

    /// `caller` shouted "guards" (RFC-0027). Alive and in a guarded area, it brings a guard
    /// onto every guard candidate within [`law::GUARD_CALL_RANGE`] tiles
    /// ([`Self::guard_candidate`]), by serial.
    async fn call_guards(&mut self, caller: Serial) {
        let Ok(me) = self.world.mobile_snapshot(caller) else {
            return;
        };
        if self.world.dead(caller).is_some()
            || !law::guarded(&self.config.guarded, me.facet, me.pos)
        {
            return;
        }
        let candidates: Vec<Serial> = self
            .world
            .mobiles_in_range(me.facet, me.pos, law::GUARD_CALL_RANGE)
            .into_iter()
            .filter(|&mobile| self.guard_candidate(mobile))
            .collect();
        for target in candidates {
            self.law.called(target);
            self.dispatch_guard(target).await;
            let always = self
                .world
                .mobile_snapshot(target)
                .is_ok_and(|snapshot| self.always_callable(&snapshot));
            if !always {
                self.tell_mobile(target, "Guards can no longer be called on you.")
                    .await;
            }
        }
    }

    /// Brings a guard onto `target`'s tile, dressed in plate with a halberd, shows it, and
    /// sets it on `target` (`SpawnCreature`, `GiveWornItem`, `Attack`).
    async fn dispatch_guard(&mut self, target: Serial) {
        let Ok(prey) = self.world.mobile_snapshot(target) else {
            return;
        };
        let Ok(Some(guard)) = self.apply_command(guards::spawn_command(prey.facet, prey.pos))
        else {
            warn!(%target, "no guard could be brought");
            return;
        };
        for command in guards::dress_commands(guard) {
            if let Err(rejection) = self.apply_command(command) {
                warn!(%guard, ?rejection, "guard not dressed");
            }
        }
        self.guards.arrived(guard);
        self.announce_arrival(guard).await;
        if let Err(rejection) = self.apply_command(GameCommand::Attack {
            mobile: guard,
            target: Some(target),
        }) {
            warn!(%guard, %target, ?rejection, "guard did not attack");
        }
    }

    /// Tells a murderer who just walked into a guarded area that guards can be called on it.
    async fn warn_murderer_entering(
        &self,
        mobile: Serial,
        (facet, pos): (Facet, Point3D),
        now: &MobileSnapshot,
    ) {
        if law::is_murderer(&self.world, mobile)
            && !law::guarded(&self.config.guarded, facet, pos)
            && law::guarded(&self.config.guarded, now.facet, now.pos)
        {
            self.tell_mobile(mobile, "Guards can now be called on you!")
                .await;
        }
    }

    /// Sends `0x1D` for `serial` to every player who has it in view. Call it while the mobile is
    /// still where they see it, before it leaves the world.
    async fn remove_from_others_view(&self, serial: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(serial) else {
            return;
        };
        for other in self.others_in_view(&snapshot) {
            if let Some(&other_session) = self.serial_to_session.get(&other) {
                self.send_packet(other_session, ServerPacket::RemoveEntity { serial })
                    .await;
            }
        }
    }
}

/// An account's id as the world stores it. Ids are SQLite rowids, so never negative.
fn account_id(account: &uo_db::Account) -> Option<u64> {
    u64::try_from(account.id).ok()
}

/// How a session's mobile leaves: an account's character is logged out and stays in the world;
/// a guest's mobile is removed.
fn leave_command(account: Option<u64>, mobile: Serial) -> GameCommand {
    if account.is_some() {
        GameCommand::LogOut { mobile }
    } else {
        GameCommand::LeaveWorld { mobile }
    }
}

/// The shard loop's links to its owner: the shutdown signal in, the metrics out (RFC-0022).
struct LoopControl {
    shutdown_rx: watch::Receiver<bool>,
    metrics_tx: watch::Sender<ShardMetrics>,
}

async fn run_shard_loop(
    config: ShardConfig,
    local_addr: SocketAddr,
    advertise_ip: Ipv4Addr,
    mut net_handle: uo_net::NetHandle,
    control: LoopControl,
    persistence: Persistence,
    seeds: &[(u64, Vec<String>)],
) {
    let LoopControl {
        mut shutdown_rx,
        metrics_tx,
    } = control;
    let dt_secs = config.tick_interval.as_secs_f32().max(0.001);
    let tick_interval = config.tick_interval.max(Duration::from_millis(1));
    let max_catch_up = config.max_catch_up_ticks;
    let mut autosave = tokio::time::interval(config.autosave_interval.max(Duration::from_secs(1)));
    autosave.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    autosave.tick().await; // the first tick fires immediately

    let commands_tx = net_handle.commands_tx.clone();
    let mut state = ShardState::new(config, local_addr, advertise_ip, commands_tx, persistence);
    state.log_out_characters();
    state.seed_characters(seeds);
    let mut deadline = Instant::now() + tick_interval;

    // `biased;` polls in a fixed order (shutdown, tick, events, autosave) instead of tokio's
    // random pick, and events only enter the inbox: the world changes only inside `run_tick`.
    loop {
        tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("uo-world shard loop shutting down");
                    break;
                }
            }
            () = tokio::time::sleep_until(deadline) => {
                state.run_tick(dt_secs).await;
                let (next, skipped) =
                    next_tick_deadline(deadline, Instant::now(), tick_interval, max_catch_up);
                if skipped > 0 {
                    warn!(tick = state.tick, skipped, "shard loop fell behind; skipped ticks");
                    state.metrics.ticks_skipped += skipped;
                }
                deadline = next;
                if state.tick.is_multiple_of(metrics::PUBLISH_EVERY_TICKS) {
                    metrics_tx.send_replace(state.metrics_snapshot());
                }
            }
            maybe_event = net_handle.events_rx.recv() => {
                match maybe_event {
                    Some(event) => state.enqueue(event),
                    None => {
                        info!("uo-net event channel closed; exiting shard loop");
                        break;
                    }
                }
            }
            Some(check) = state.checks_rx.recv() => state.enqueue_check(check),
            _ = autosave.tick(), if state.db.is_some() => {
                let started = std::time::Instant::now();
                if state.save_world() {
                    state.compact_history();
                }
                state.metrics.autosaves += 1;
                state.metrics.autosave_us.record_duration(started.elapsed());
            }
        }
    }

    // Apply what already arrived (disconnects especially), and log the commands still waiting
    // for a tick (the seed characters of a shard stopped before its first tick), then log out
    // whoever is still playing, in a tick of its own so the op-log has it, before the final save.
    if !state.inbox.is_empty() || !state.pending.is_empty() {
        state.run_tick(dt_secs).await;
    }
    if state.log_out_characters() > 0 {
        state.run_tick(dt_secs).await;
    }
    state.save_world();
    metrics_tx.send_replace(state.metrics_snapshot());
    net_handle.shutdown();
}

/// Deadline of the tick after the one due at `deadline`, given that it finished at `now`.
///
/// A late loop runs the following ticks back-to-back (their deadlines are already past) until
/// it is at most `max_catch_up` ticks behind; ticks beyond that are skipped, and the count is
/// returned so the skip is visible. Simulation time is the tick count, so skipping only slows
/// the world relative to wall time and never changes what a replay computes.
fn next_tick_deadline(
    deadline: Instant,
    now: Instant,
    interval: Duration,
    max_catch_up: u32,
) -> (Instant, u64) {
    let next = deadline + interval;
    let behind = now.saturating_duration_since(next);
    let allowed = interval.saturating_mul(max_catch_up);
    if behind <= allowed {
        return (next, 0);
    }
    let excess = behind - allowed;
    let interval_nanos = interval.as_nanos().max(1);
    let skipped = excess.as_nanos().div_ceil(interval_nanos);
    let skipped_u32 = u32::try_from(skipped).unwrap_or(u32::MAX);
    (
        next + interval.saturating_mul(skipped_u32),
        u64::try_from(skipped).unwrap_or(u64::MAX),
    )
}

/// The mobile flags of `snapshot` for a client of `version`: war mode, hidden, and poison in bit
/// `0x04` before `7.0.0.0` (RFC-0029 §4).
const fn mobile_flags(snapshot: &MobileSnapshot, version: ClientVersion) -> u8 {
    let flags = if snapshot.war_mode {
        MobileFlags::WAR_MODE
    } else {
        MobileFlags::EMPTY
    };
    flags
        .with_hidden(snapshot.hidden)
        .with_poisoned(snapshot.poisoned, version)
        .to_wire()
}

/// Whether a relayed `0x91` is the same account and password as the `0x80` that earned the
/// relay. With a database the relay alone is not enough to log in (RFC-0012).
fn relay_matches(pending: &PendingAuth, username: &str, password: &str) -> bool {
    pending.username == username.trim()
        && pending
            .digest
            .is_some_and(|d| digests_match(&d, &password_digest(password)))
}

/// Validates a relay `auth_id` against UO wire seed collisions (RFC-0002 / RFC-0005):
/// - `0x0000_0000` is rejected as a null seed.
/// - `0xFFFF_FFFF` collides with UO:KR 4-byte seeds (`0xE3`).
/// - `0xEFxx_xxxx` collides with 21-byte `0xEF` SeedExtended on shared login/game ports.
const fn is_valid_auth_id(candidate: u32) -> bool {
    candidate != 0 && candidate != u32::MAX && (candidate >> 24) != 0xEF
}

fn advertise_ipv4_for(addr: SocketAddr) -> Ipv4Addr {
    match addr.ip() {
        IpAddr::V4(v4) if !v4.is_unspecified() => v4,
        _ => Ipv4Addr::LOCALHOST,
    }
}

/// `0xAE` message type of a name shown over an object.
const LABEL_MESSAGE: u8 = 0x06;
/// What a player who carries too much and has no stamina left reads (ModernUO cliloc 500109).
const TOO_HEAVY_TO_MOVE: &str =
    "You are too fatigued to move, because you are carrying too much weight!";
/// What a player reads when a drop would put more in a backpack than it holds (cliloc 1080016).
const CONTAINER_TOO_HEAVY: &str = "That container cannot hold more weight.";
/// What another player's status bar counts hits out of (ModernUO `AttributeNormalizer`).
const HIDDEN_HITS_MAX: u16 = 25;
/// Pet control slots a player has (ModernUO's default `FollowersMax`).
const FOLLOWERS_MAX: u8 = 5;

/// Hits as another player's status bar shows them: out of 25, rounded up so a living mobile
/// never shows as dead.
fn hidden_hits(hits: u16, hits_max: u16) -> (u16, u16) {
    if hits_max == 0 {
        return (0, HIDDEN_HITS_MAX);
    }
    let scaled =
        (u32::from(hits.min(hits_max)) * u32::from(HIDDEN_HITS_MAX)).div_ceil(u32::from(hits_max));
    (
        u16::try_from(scaled).unwrap_or(HIDDEN_HITS_MAX),
        HIDDEN_HITS_MAX,
    )
}

/// The details of the player's own status bar, with the damage range of what it wields and the
/// armor rating of what it wears. Gold, resistances and carried items are not modeled yet, so
/// they read `0` and the weight is the body's.
fn status_details(
    body: u16,
    stats: Stats,
    vitals: &uo_ecsr::Vitals,
    (damage_min, damage_max): (u16, u16),
    armor: u16,
    carried: weight::Carried,
) -> StatusDetails {
    let weight_max = weight::weight_max(stats.str_val);
    StatusDetails {
        female: matches!(body, 0x0191 | 0x025E | 0x029B),
        strength: stats.str_val,
        dexterity: stats.dex_val,
        intelligence: stats.int_val,
        stamina: vitals.stam,
        stamina_max: vitals.stam_max,
        mana: vitals.mana,
        mana_max: vitals.mana_max,
        weight: u16::try_from(carried.weight).unwrap_or(u16::MAX),
        weight_max: u16::try_from(weight_max).unwrap_or(u16::MAX),
        race: match body {
            0x025D | 0x025E => 2,
            0x029A | 0x029B => 3,
            _ => 1,
        },
        stat_cap: STAT_CAP,
        followers_max: FOLLOWERS_MAX,
        damage_min,
        damage_max,
        armor,
        gold: carried.gold,
        ..StatusDetails::default()
    }
}

/// Whether a body is one of the people the creation screen makes, the bodies with a paperdoll.
const fn has_paperdoll(body: u16) -> bool {
    matches!(body, 0x0190 | 0x0191 | 0x025D | 0x025E | 0x029A | 0x029B)
}

/// The color of a name shown over a mobile (ModernUO `Notoriety.Hues`).
const fn notoriety_hue(notoriety: Notoriety) -> u16 {
    match notoriety {
        Notoriety::Innocent => 0x0059,
        Notoriety::Ally => 0x003F,
        Notoriety::CanBeAttacked | Notoriety::Criminal => 0x03B2,
        Notoriety::Enemy => 0x0090,
        Notoriety::Murderer => 0x0022,
        Notoriety::Invulnerable => 0x0035,
    }
}

/// One skill as the client's skill window shows it: no modifiers yet, so the value is the base.
fn skill_entry(id: u16, value: SkillValue) -> SkillEntry {
    SkillEntry {
        id,
        value: value.base,
        base: value.base,
        lock: value.lock,
        cap: SKILL_CAP,
    }
}

/// Deterministic headless shard driver exposing the real `ShardState` simulation and op-log
/// persistence loop without binding a TCP listener (used for tests and offline simulations).
pub struct HeadlessShard {
    state: ShardState,
    commands_rx: mpsc::Receiver<NetCommand>,
}

impl std::fmt::Debug for HeadlessShard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeadlessShard")
            .field("tick", &self.state.tick)
            .field("has_db", &self.state.db.is_some())
            .field("entities", &self.state.world.snapshot().entities.len())
            .finish_non_exhaustive()
    }
}

impl HeadlessShard {
    /// Opens the database (if `config.db_path` is set) and builds a deterministic headless shard.
    ///
    /// # Errors
    /// Propagates database open, timeline rewind/branch switch, recovery, or compaction errors
    /// from [`ShardConfig::db_path`] and [`ShardConfig::timeline`].
    pub fn open(config: ShardConfig) -> io::Result<Self> {
        let (mut db, recovery) = open_db(config.db_path.as_deref(), config.timeline)?;
        let (world, tick) = build_world(db.as_mut(), recovery.as_ref(), config.db_path.as_deref())?;
        if let (Some(db), Some(retention)) = (db.as_mut(), config.history_retention) {
            compact(db, &retention);
        }
        let (tx, rx) = mpsc::channel(256);
        let state = ShardState::new(
            config,
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence { db, world, tick },
        );
        Ok(Self {
            state,
            commands_rx: rx,
        })
    }

    /// Alias for [`Self::open`] used by physical claims and chemistry harnesses.
    ///
    /// # Errors
    /// Propagates errors from [`Self::open`].
    pub fn boot(config: ShardConfig) -> io::Result<Self> {
        Self::open(config)
    }

    /// Advances one deterministic tick using `config.tick_interval`.
    pub async fn step_default_tick(&mut self) {
        while self.commands_rx.try_recv().is_ok() {}
        let dt_secs = self.state.config.tick_interval.as_secs_f32();
        self.state.run_tick(dt_secs).await;
    }

    /// Read-only access to the backing [`WorldDb`], if configured.
    #[must_use]
    pub const fn db(&self) -> Option<&WorldDb> {
        self.state.db.as_ref()
    }

    /// Configures a deterministic [`CalibratedChoiceProvider`] with custom seed, budgets, and
    /// per-tick dispatch cap.
    pub fn configure_calibrated_minds(
        &mut self,
        seed: u64,
        budget: MindBudgetConfig,
        dispatch_per_tick: usize,
    ) {
        self.state.mind_provider =
            ActiveMindProvider::Calibrated(CalibratedChoiceProvider::new(seed, budget));
        self.state.mind_dispatch_per_tick = dispatch_per_tick;
    }

    /// Configures the deterministic [`RulesProvider`] with per-tick dispatch cap.
    pub fn configure_rules_minds(&mut self, dispatch_per_tick: usize) {
        self.state.mind_provider = ActiveMindProvider::Rules(RulesProvider);
        self.state.mind_dispatch_per_tick = dispatch_per_tick;
    }

    /// Applies one [`GameCommand`] through the shard's command executor and op-log batcher.
    ///
    /// # Errors
    /// Returns [`CommandRejection`] when the world or rules refuse the command.
    pub fn apply_command(
        &mut self,
        command: GameCommand,
    ) -> Result<Option<Serial>, CommandRejection> {
        self.state.apply_command(command)
    }

    /// Runs one deterministic simulation tick (`run_items`, `run_creatures`, `run_chemistry`,
    /// `run_minds`, `world.progress`, `tick += 1`, `flush_tick`).
    pub async fn step_tick(&mut self, dt_secs: f32) {
        while self.commands_rx.try_recv().is_ok() {}
        self.state.run_tick(dt_secs).await;
    }

    /// Saves a world checkpoint at the current tick.
    pub fn save_checkpoint(&mut self) -> bool {
        self.state.save_world()
    }

    /// Read-only view of the underlying `EcsrWorld`.
    #[must_use]
    pub fn world(&self) -> &EcsrWorld {
        &self.state.world
    }

    /// Mutable access to `EcsrWorld` for initial world setup before running ticks.
    pub fn world_mut(&mut self) -> &mut EcsrWorld {
        &mut self.state.world
    }

    /// Current deterministic simulation tick.
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.state.tick
    }

    /// Active timeline branch id if a database is attached.
    ///
    /// # Errors
    /// Returns [`io::ErrorKind::InvalidData`] if reading the timeline metadata fails.
    pub fn active_branch(&self) -> io::Result<Option<u64>> {
        self.state
            .db
            .as_ref()
            .map(|db| {
                db.active_branch()
                    .map_err(|e| invalid_data(format!("read active branch: {e}")))
            })
            .transpose()
    }

    /// Persisted view of the current world (session mobiles omitted, matching checkpoints).
    #[must_use]
    pub fn saved_snapshot(&self) -> WorldSnapshot {
        without_session_mobiles(self.state.world.snapshot(), &self.state.session_mobiles.0)
    }

    /// Quantitative wake queue metrics from [`MindScheduler`].
    #[must_use]
    pub const fn scheduler_metrics(&self) -> WakeMetrics {
        self.state.mind_scheduler.metrics
    }

    /// Current wake queue depth.
    #[must_use]
    pub fn wake_queue_len(&self) -> usize {
        self.state.mind_scheduler.queue_len()
    }

    /// Budget and fallback metrics when using [`CalibratedChoiceProvider`].
    #[must_use]
    pub fn budget_metrics(&self) -> Option<BudgetMetrics> {
        match &self.state.mind_provider {
            ActiveMindProvider::Calibrated(p) => Some(p.metrics),
            ActiveMindProvider::Rules(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use uo_crypto::huffman::HuffmanDecoder;
    use uo_data::FacetImages;
    use uo_ecsr::{PlayerCharacter, SnapshotComponent, Temper};
    use uo_protocol::{
        ContainedItem, PartyRequest, TradeAction, decode_server_packet, encode_client_packet,
    };
    use uo_types::packet_table::{PacketLength, PacketLengthTable};
    use uo_types::{Layer, Notoriety};

    #[test]
    fn tick_deadline_on_time_and_within_catch_up_budget() {
        let start = Instant::now();
        let tick = Duration::from_millis(50);
        // Finished before the next deadline: no skip.
        assert_eq!(
            next_tick_deadline(start, start + Duration::from_millis(10), tick, 5),
            (start + tick, 0)
        );
        // Three ticks late is inside the budget of five: the next deadlines are in the past and
        // run back-to-back.
        assert_eq!(
            next_tick_deadline(start, start + tick * 4, tick, 5),
            (start + tick, 0)
        );
    }

    #[test]
    fn tick_deadline_skips_beyond_catch_up_budget() {
        let start = Instant::now();
        let tick = Duration::from_millis(50);
        let now = start + tick * 20; // 19 ticks behind the next deadline
        let (next, skipped) = next_tick_deadline(start, now, tick, 5);
        assert_eq!(skipped, 14);
        assert!(now.saturating_duration_since(next) <= tick * 5);
        // No catch-up budget at all: everything past the next deadline is skipped.
        let (next, skipped) = next_tick_deadline(start, now, tick, 0);
        assert_eq!(skipped, 19);
        assert_eq!(next, now);
    }

    /// RFC-0023 §5: a swing plays the attacker's animation and a miss its miss sound; a blow
    /// that lands plays the struck mobile's flinch and the bodies' sounds for everyone who sees
    /// them. People fight bare-handed with punches and grunt when hurt; a creature's miss is
    /// silent.
    #[tokio::test]
    async fn swings_miss_flinch_and_sound_by_body() -> Result<(), String> {
        let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(4_096);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick,
            },
        );
        let session = SessionId(3);
        state
            .handle_login_character(session, "Ann".to_string(), 0)
            .await;
        let player = *state
            .session_to_serial
            .get(&session)
            .ok_or("the player is in the world")?;
        let at = state
            .world
            .mobile_snapshot(player)
            .map_err(|e| e.to_string())?
            .pos;
        let rabbit = state
            .world
            .spawn_mobile(
                "a rabbit",
                None,
                Facet::Felucca,
                Point3D::new(at.x + 1, at.y, at.z),
                Some(0xCD),
            )
            .map_err(|e| e.to_string())?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        sent(&mut rx);
        let sounds_of = |packets: &[ServerPacket]| -> Vec<u16> {
            packets
                .iter()
                .filter_map(|packet| match packet {
                    ServerPacket::PlaySound { sound, .. } => Some(*sound),
                    _ => None,
                })
                .collect()
        };

        state
            .swing(player, rabbit, bodies::swing(0x190).action, None)
            .await;
        let packets = sent(&mut rx);
        let animations: Vec<(Serial, u16, u16)> = packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::MobileAnimation {
                    serial,
                    action,
                    frame_count,
                    ..
                } => Some((*serial, *action, *frame_count)),
                _ => None,
            })
            .collect();
        assert_eq!(animations, [(player, 31, 7)], "a miss has no flinch");
        assert_eq!(sounds_of(&packets), [0x238], "the fist cuts air");

        state
            .swing(player, rabbit, bodies::swing(0x190).action, Some(1))
            .await;
        let packets = sent(&mut rx);
        let animations: Vec<(Serial, u16, u16)> = packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::MobileAnimation {
                    serial,
                    action,
                    frame_count,
                    ..
                } => Some((*serial, *action, *frame_count)),
                _ => None,
            })
            .collect();
        assert_eq!(animations, [(player, 31, 7), (rabbit, 7, 5)]);
        assert_eq!(
            sounds_of(&packets),
            [0x135, 0xCA],
            "the punch lands, the rabbit squeals"
        );

        state
            .swing(rabbit, player, bodies::swing(0xCD).action, Some(1))
            .await;
        let packets = sent(&mut rx);
        let animations: Vec<(Serial, u16, u16)> = packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::MobileAnimation {
                    serial,
                    action,
                    frame_count,
                    ..
                } => Some((*serial, *action, *frame_count)),
                _ => None,
            })
            .collect();
        assert_eq!(animations, [(rabbit, 5, 7), (player, 20, 5)]);
        let sounds = sounds_of(&packets);
        assert_eq!(sounds.len(), 2, "a bite, then a grunt: {sounds:?}");
        assert_eq!(sounds[0], 0xC9, "the rabbit bites");
        assert!(
            (0x154..=0x159).contains(&sounds[1]),
            "the bitten man grunts: {sounds:?}"
        );

        state
            .world
            .spawn_worn(player, "katana", Layer::OneHanded, 0x13FF, 0)
            .map_err(|e| e.to_string())?;
        state.swing(player, rabbit, 9, Some(1)).await;
        assert_eq!(
            sounds_of(&sent(&mut rx)),
            [0x23B, 0xCA],
            "a katana that lands, then the rabbit"
        );
        state.swing(player, rabbit, 9, None).await;
        assert_eq!(sounds_of(&sent(&mut rx)), [0x23A], "a katana that misses");
        state.swing(rabbit, player, 5, None).await;
        assert!(
            sounds_of(&sent(&mut rx)).is_empty(),
            "a creature's miss is silent"
        );
        Ok(())
    }

    /// RFC-0023 §6: the living see a ghost only while it is in war mode, ghosts see everyone,
    /// and everyone who saw the death hears it.
    #[tokio::test]
    async fn only_ghosts_and_manifest_ghosts_are_seen() -> Result<(), String> {
        let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(4_096);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick,
            },
        );
        let (ann_session, bob_session, cy_session) = (SessionId(3), SessionId(4), SessionId(5));
        for (session, name) in [
            (ann_session, "Ann"),
            (bob_session, "Bob"),
            (cy_session, "Cy"),
        ] {
            state
                .handle_login_character(session, name.to_string(), 0)
                .await;
        }
        let serial = |state: &ShardState, session| {
            state
                .session_to_serial
                .get(&session)
                .copied()
                .ok_or("in the world")
        };
        let (ann, bob, cy) = (
            serial(&state, ann_session)?,
            serial(&state, bob_session)?,
            serial(&state, cy_session)?,
        );
        // What `to` was sent about `about`: 'I' for 0x78, 'R' for 0x1D, 'M' for 0x77, and how
        // many sounds.
        let told = |sent: &[NetCommand], to: SessionId, about: Serial| {
            let mut seen = String::new();
            let mut sounds = 0;
            for command in sent {
                let NetCommand::Send { session, packet } = command else {
                    continue;
                };
                if *session != to {
                    continue;
                }
                match packet {
                    ServerPacket::MobileIncoming { serial, .. } if *serial == about => {
                        seen.push('I');
                    }
                    ServerPacket::RemoveEntity { serial } if *serial == about => seen.push('R'),
                    ServerPacket::MobileMoving { serial, .. } if *serial == about => {
                        seen.push('M');
                    }
                    ServerPacket::PlaySound { .. } => sounds += 1,
                    _ => {}
                }
            }
            (seen, sounds)
        };
        let collect = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut all = Vec::new();
            while let Ok(command) = rx.try_recv() {
                all.push(command);
            }
            all
        };
        let hits = |state: &ShardState, mobile| {
            state
                .world
                .vitals_of(mobile)
                .map(|vitals| vitals.hits)
                .map_err(|e| e.to_string())
        };
        collect(&mut rx);

        // Bob dies: Ann and Cy hear him and lose sight of his ghost.
        let fallen = state
            .world
            .mobile_snapshot(bob)
            .map_err(|e| e.to_string())?;
        let corpse = state
            .apply_command(GameCommand::Strike {
                attacker: ann,
                defender: bob,
                damage: hits(&state, bob)?,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("Bob died")?;
        state.announce_death(&fallen, corpse).await;
        let sent = collect(&mut rx);
        assert_eq!(told(&sent, ann_session, bob), ("R".to_string(), 1));
        assert_eq!(told(&sent, cy_session, bob), ("R".to_string(), 1));
        assert!(state.visible_to(ann_session, bob).is_none());

        // In war mode he manifests to the living; out of it he fades again.
        state.handle_war_mode(bob_session, true).await;
        assert_eq!(told(&collect(&mut rx), ann_session, bob).0, "I");
        state.handle_war_mode(bob_session, false).await;
        assert_eq!(told(&collect(&mut rx), ann_session, bob).0, "R");
        // A living player's stance is shown to those who see it.
        state.handle_war_mode(ann_session, true).await;
        assert_eq!(told(&collect(&mut rx), cy_session, ann).0, "M");

        // Cy dies too and sees Bob's ghost; Bob sees Cy's.
        let fallen = state.world.mobile_snapshot(cy).map_err(|e| e.to_string())?;
        let corpse = state
            .apply_command(GameCommand::Strike {
                attacker: ann,
                defender: cy,
                damage: hits(&state, cy)?,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("Cy died")?;
        state.announce_death(&fallen, corpse).await;
        let sent = collect(&mut rx);
        assert_eq!(told(&sent, cy_session, bob).0, "I");
        assert_eq!(told(&sent, bob_session, cy).0, "I");
        assert_eq!(told(&sent, ann_session, cy).0, "R");
        assert!(state.visible_to(cy_session, bob).is_some());
        Ok(())
    }

    /// RFC-0026 §5: a ghost within four tiles of a healer comes back to life, and the healer
    /// says so; with no healer at its post, the ghost stays dead.
    #[tokio::test]
    async fn a_healer_resurrects_a_ghost_nearby() -> Result<(), String> {
        let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(4_096);
        let mut config = ShardConfig::default();
        let (facet, spawn) = config.spawn;
        config.npcs = vec![NpcSpawn {
            name: "Hal the healer".to_string(),
            role: Some(NpcRole::Healer),
            body: 0x0190,
            hue: 0x83EA,
            facet,
            home: Point3D::new(spawn.x, spawn.y + 3, spawn.z),
            range: 0,
            outfit: default_outfit(0x0190),
            sells: Vec::new(),
            buys: Vec::new(),
        }];
        let mut state = ShardState::new(
            config,
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick,
            },
        );
        let (ann_session, bob_session) = (SessionId(3), SessionId(4));
        for (session, name) in [(ann_session, "Ann"), (bob_session, "Bob")] {
            state
                .handle_login_character(session, name.to_string(), 0)
                .await;
        }
        let ann = *state.session_to_serial.get(&ann_session).ok_or("Ann")?;
        let bob = *state.session_to_serial.get(&bob_session).ok_or("Bob")?;
        let hits = state.world.vitals_of(bob).map_err(|e| e.to_string())?.hits;
        state
            .apply_command(GameCommand::Strike {
                attacker: ann,
                defender: bob,
                damage: hits,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.resurrect_near_ankh(bob).await;
        assert!(
            state.world.dead(bob).is_some(),
            "no healer yet: Bob stays a ghost"
        );

        state.run_tick(0.05).await;
        let healer = npcs::near(
            &state.world,
            &state.config.npcs,
            NpcRole::Healer,
            facet,
            spawn,
            npcs::HEALER_RANGE,
        );
        assert_eq!(healer.len(), 1, "Hal stands at his post");
        while rx.try_recv().is_ok() {}
        state.resurrect_near_ankh(bob).await;
        assert!(state.world.dead(bob).is_none(), "Hal brings Bob back");
        let mut heard = false;
        let mut back = false;
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send { session, packet } = command
                && session == bob_session
            {
                heard |= matches!(&packet, ServerPacket::UnicodeMessage { serial, text, .. }
                    if *serial == healer[0] && text == npcs::HEALER_LINE);
                back |= matches!(packet, ServerPacket::DeathStatus { action: 1 });
            }
        }
        assert!(
            heard && back,
            "Bob hears Hal ({heard}) and lives again ({back})"
        );
        Ok(())
    }

    /// RFC-0023 §6: a corpse wears what its mobile wore; whoever sees the corpse is sent it
    /// (`0x89` and `0x3C`), and whoever takes a piece takes it off the body for everyone.
    #[tokio::test]
    async fn a_corpse_wears_what_its_mobile_wore() -> Result<(), String> {
        let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(4_096);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick,
            },
        );
        let (ann_session, bob_session) = (SessionId(3), SessionId(4));
        for (session, name) in [(ann_session, "Ann"), (bob_session, "Bob")] {
            state
                .handle_login_character(session, name.to_string(), 0)
                .await;
        }
        let ann = *state.session_to_serial.get(&ann_session).ok_or("Ann")?;
        let bob = *state.session_to_serial.get(&bob_session).ok_or("Bob")?;
        let collect = |rx: &mut mpsc::Receiver<NetCommand>, to: SessionId| {
            let mut sent = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send { session, packet } = command
                    && session == to
                {
                    sent.push(packet);
                }
            }
            sent
        };
        for (layer, graphic) in [(Layer::Shirt, 0x1517), (Layer::Pants, 0x152E)] {
            state
                .apply_command(GameCommand::GiveWornItem {
                    mobile: bob,
                    layer,
                    graphic,
                    hue: 0,
                })
                .map_err(|e| format!("{e:?}"))?;
        }
        let worn: Vec<(Serial, Layer)> = state
            .world
            .equipped_items(bob)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|(_, layer)| {
                !matches!(layer, Layer::Hair | Layer::FacialHair | Layer::Backpack)
            })
            .collect();
        assert!(!worn.is_empty(), "Bob is dressed");
        collect(&mut rx, ann_session);

        let fallen = state
            .world
            .mobile_snapshot(bob)
            .map_err(|e| e.to_string())?;
        let hits = state.world.vitals_of(bob).map_err(|e| e.to_string())?.hits;
        let corpse = state
            .apply_command(GameCommand::Strike {
                attacker: ann,
                defender: bob,
                damage: hits,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("Bob died")?;
        assert_eq!(
            state
                .world
                .corpse_clothing(corpse)
                .map_err(|e| e.to_string())?,
            worn
        );
        state.announce_death(&fallen, corpse).await;
        let sent = collect(&mut rx, ann_session);
        let clothing = sent
            .iter()
            .find_map(|packet| match packet {
                ServerPacket::CorpseClothing { corpse: c, items } if *c == corpse => {
                    Some(items.clone())
                }
                _ => None,
            })
            .ok_or("Ann is sent what the corpse wears")?;
        assert_eq!(
            clothing,
            worn.iter()
                .map(|&(item, layer)| (layer, item))
                .collect::<Vec<_>>()
        );
        let contents = sent
            .iter()
            .find_map(|packet| match packet {
                ServerPacket::ContainerContents { items, .. } => Some(items.clone()),
                _ => None,
            })
            .ok_or("and what those items look like")?;
        assert_eq!(
            contents.iter().map(|item| item.serial).collect::<Vec<_>>(),
            worn.iter().map(|&(item, _)| item).collect::<Vec<_>>()
        );
        assert!(contents.iter().all(|item| item.container == corpse));

        // Ann takes the first piece: Bob's ghost no longer sees it on the body, Ann holds it.
        let (taken, _) = worn[0];
        collect(&mut rx, bob_session);
        let mut lift = vec![0x07];
        lift.extend_from_slice(&taken.raw().to_be_bytes());
        lift.extend_from_slice(&1u16.to_be_bytes());
        state.handle_lift_request(ann_session, &lift).await;
        assert_eq!(state.world.held_item(ann), Some(taken));
        assert!(
            collect(&mut rx, bob_session).contains(&ServerPacket::RemoveEntity { serial: taken })
        );
        assert!(
            !collect(&mut rx, ann_session).contains(&ServerPacket::RemoveEntity { serial: taken })
        );
        assert_eq!(
            state
                .world
                .corpse_clothing(corpse)
                .map_err(|e| e.to_string())?,
            worn[1..]
        );
        Ok(())
    }

    #[tokio::test]
    async fn events_apply_only_at_tick_boundaries_in_arrival_order() {
        let (tx, _rx) = mpsc::channel(8);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world: EcsrWorld::new(),
                tick: 0,
            },
        );
        let peer = SocketAddr::from(([127, 0, 0, 1], 40_000));
        state.enqueue(NetEvent::Connected {
            session: SessionId(1),
            peer,
        });
        state.enqueue(NetEvent::Disconnected {
            session: SessionId(1),
            reason: "bye".to_string(),
        });
        state.enqueue(NetEvent::Connected {
            session: SessionId(2),
            peer,
        });
        // Queued, not applied.
        assert!(state.sessions.is_empty());
        assert_eq!(state.tick, 0);
        let seqs: Vec<u64> = state.inbox.iter().map(|(seq, _)| *seq).collect();
        assert_eq!(seqs, vec![0, 1, 2]);

        state.run_tick(0.05).await;
        // Session 1 connected then disconnected; session 2 is still connected.
        assert_eq!(state.tick, 1);
        assert!(state.inbox.is_empty());
        assert!(!state.sessions.contains_key(&SessionId(1)));
        assert!(state.sessions.contains_key(&SessionId(2)));
    }

    /// RFC-0008 recovery: a shard that stops without saving comes back with every fact
    /// logged up to its last tick, and facts about session mobiles are never logged.
    #[tokio::test]
    async fn a_crash_loses_at_most_the_running_tick() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-oplog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        let _ = std::fs::remove_file(&path);

        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        assert!(recovery.is_none(), "a new database has nothing to recover");
        let (world, tick) =
            build_world(db.as_mut(), None, Some(&path)).map_err(|e| e.to_string())?;
        assert_eq!(tick, 0);
        let (tx, _rx) = mpsc::channel(8);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence { db, world, tick },
        );

        // Tick 1: a lantern on the ground and a guard.
        let lantern = state
            .world
            .spawn_item("Lantern", None, Some(0x0A25))
            .map_err(|e| e.to_string())?;
        state
            .world
            .place_item_on_ground(lantern, Facet::Felucca, Point3D::new(1496, 1629, 10))
            .map_err(|e| e.to_string())?;
        let guard = state
            .world
            .spawn_mobile(
                "Guard",
                None,
                Facet::Felucca,
                Point3D::new(1497, 1629, 10),
                None,
            )
            .map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;

        // Tick 2: a player logs in and the guard turns hostile to them; then an autosave.
        let player = state
            .world
            .spawn_mobile(
                "Player",
                Some("Human"),
                Facet::Felucca,
                DEFAULT_SPAWN_POS,
                None,
            )
            .map_err(|e| e.to_string())?;
        state.session_mobiles.insert(player);
        state.serial_to_session.insert(player, SessionId(7));
        state
            .world
            .set_hostile(guard, player)
            .map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        state.save_world();

        // Tick 3: a gem appears and the player leaves. Tick 4 changes nothing.
        let gem = state
            .world
            .spawn_item("Gem", None, Some(0x0F10))
            .map_err(|e| e.to_string())?;
        state
            .world
            .place_item_on_ground(gem, Facet::Felucca, Point3D::new(1495, 1630, 10))
            .map_err(|e| e.to_string())?;
        state.serial_to_session.remove(&player);
        state.world.despawn(player).map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        state.run_tick(0.05).await;
        assert!(
            !state.session_mobiles.contains(&player),
            "a despawned session mobile is forgotten"
        );

        // Crash: no final save.
        let expected = state.world.snapshot();
        drop(state);

        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        let recovery = recovery.ok_or("the database must have something to recover")?;
        assert_eq!(recovery.checkpoint.tick, 2);
        assert!(
            recovery
                .facts
                .iter()
                .all(|logged| !touches_any(&logged.fact, &BTreeSet::from([player]))),
            "facts about the player were not logged"
        );
        let (world, tick) =
            build_world(db.as_mut(), Some(&recovery), Some(&path)).map_err(|e| e.to_string())?;
        assert_eq!(tick, 3, "resumes at the tick of the newest fact");
        assert_eq!(world.snapshot(), expected, "nothing logged was lost");
        assert!(world.is_recording_facts());

        drop(db);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// A tick whose facts can be neither appended nor checkpointed stops the log until a
    /// checkpoint succeeds, so recovery never replays across the lost batch.
    /// RFC-0008 phase 3: every world-changing request is logged as a command with its
    /// outcome, in the tick it was applied, and each fact names the command that caused it.
    /// Facts about session mobiles stay out of the log; their commands do not.
    #[tokio::test]
    async fn commands_are_logged_with_the_facts_they_caused() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, _rx) = mpsc::channel(64);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );

        // Before any command: a guard appears (no command caused it).
        let guard = state
            .world
            .spawn_mobile(
                "Guard",
                None,
                Facet::Felucca,
                Point3D::new(1497, 1629, 10),
                None,
            )
            .map_err(|e| e.to_string())?;
        // A player logs in, turns, enters war mode and leaves.
        let session = SessionId(3);
        state
            .handle_login_character(session, "Ann".to_string(), 0)
            .await;
        let player = *state
            .session_to_serial
            .get(&session)
            .ok_or("the player is in the world")?;
        state
            .handle_move_request(session, Direction::East, false, 0)
            .await;
        state.handle_war_mode(session, true).await;
        state.handle_disconnect(session).await;
        // The guard turns, and a command for a mobile that does not exist is refused.
        let guard_turn = GameCommand::Move {
            mobile: guard,
            direction: Direction::West,
            running: false,
        };
        state
            .apply_command(guard_turn.clone())
            .map_err(|e| format!("{e:?}"))?;
        let ghost = GameCommand::SetWarMode {
            mobile: Serial::new(0x0000_7777),
            war_mode: true,
        };
        assert_eq!(
            state.apply_command(ghost.clone()),
            Err(CommandRejection::Failed)
        );
        state.run_tick(0.05).await;

        let db = state.db.as_ref().ok_or("a database")?;
        let commands = db.commands_after(0).map_err(|e| e.to_string())?;
        let ok = |command| CommandRecord {
            command,
            result: Ok(()),
        };
        assert_eq!(
            commands
                .iter()
                .map(|c| c.record.clone())
                .collect::<Vec<_>>(),
            [
                ok(GameCommand::EnterWorld {
                    name: "Ann".to_string()
                }),
                // A guest gets its backpack through the op-log, so a replay makes it too.
                ok(GameCommand::GiveWornItem {
                    mobile: player,
                    layer: Layer::Backpack,
                    graphic: containers::BACKPACK,
                    hue: 0,
                }),
                ok(GameCommand::Move {
                    mobile: player,
                    direction: Direction::East,
                    running: false,
                }),
                ok(GameCommand::SetWarMode {
                    mobile: player,
                    war_mode: true,
                }),
                ok(GameCommand::LeaveWorld { mobile: player }),
                ok(guard_turn),
                CommandRecord {
                    command: ghost,
                    result: Err(CommandRejection::Failed),
                },
            ]
        );
        assert!(commands.iter().all(|c| c.tick == 1));

        let facts = db.facts_after(0).map_err(|e| e.to_string())?;
        assert!(
            facts
                .iter()
                .all(|logged| !touches_any(&logged.fact, &BTreeSet::from([player]))),
            "facts about the session mobile are not logged"
        );
        let first_command = commands.first().map(|c| c.id).ok_or("commands")?;
        let (before, after): (Vec<_>, Vec<_>) =
            facts.iter().partition(|logged| logged.id < first_command);
        assert!(
            !before.is_empty() && before.iter().all(|logged| logged.cause.is_none()),
            "the guard's spawn came before any command"
        );
        let (reserved, turn) = after.split_first().ok_or("facts after the first command")?;
        assert_eq!(
            (&reserved.fact, reserved.cause),
            (&Fact::ReserveSerial { serial: player }, Some(first_command)),
            "Ann's spawn is logged only as the serial it used"
        );
        // The backpack is an item, not the session mobile: it is logged as it comes and goes.
        let (given, left, guard_turn_id) = (commands[1].id, commands[4].id, commands[5].id);
        let (pack, turn): (Vec<&uo_db::LoggedFact>, Vec<_>) = turn
            .iter()
            .copied()
            .partition(|logged| logged.cause != Some(guard_turn_id));
        let causes: Vec<_> = pack.iter().map(|logged| logged.cause).collect();
        assert!(
            matches!(
                (pack.first().map(|l| &l.fact), pack.last().map(|l| &l.fact)),
                (
                    Some(Fact::Spawn { mobile: false, .. }),
                    Some(Fact::Despawn { .. })
                )
            ) && causes.first() == Some(&Some(given))
                && causes.last() == Some(&Some(left))
                && causes
                    .iter()
                    .all(|cause| [Some(given), Some(left)].contains(cause)),
            "Ann's backpack is given at login and goes when she leaves: {pack:?}"
        );
        assert!(!turn.is_empty(), "the guard's turn is logged");
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_write_stops_the_log_until_a_checkpoint() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-oplog-gap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        let _ = std::fs::remove_file(&path);

        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
        let (tx, _rx) = mpsc::channel(8);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence { db, world, tick },
        );
        let ops = |state: &ShardState| -> Result<usize, String> {
            state
                .db
                .as_ref()
                .ok_or("a database")?
                .facts_after(0)
                .map(|facts| facts.len())
                .map_err(|e| e.to_string())
        };

        state
            .world
            .spawn_item("Lantern", None, Some(0x0A25))
            .map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        let logged = ops(&state)?;
        assert!(logged > 0);

        // A tick number SQLite cannot store makes both the append and the checkpoint fail.
        state.tick = u64::MAX - 1;
        state
            .world
            .spawn_item("Gem", None, Some(0x0F10))
            .map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        assert_eq!(
            state.lost_since,
            Some(state.tick),
            "the lost batch stops the log"
        );

        // While broken nothing is appended; the next written checkpoint resumes the log.
        state.tick = 5;
        state
            .world
            .spawn_item("Coin", None, Some(0x0EED))
            .map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        assert_eq!(state.lost_since, None, "a checkpoint resumed the log");
        assert_eq!(ops(&state)?, logged, "nothing was appended while broken");
        state
            .world
            .spawn_item("Ring", None, Some(0x108A))
            .map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        assert!(ops(&state)? > logged, "appends resume after the checkpoint");

        let expected = state.world.snapshot();
        drop(state);
        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
        assert_eq!(tick, 7);
        assert_eq!(
            world.snapshot(),
            expected,
            "gem and coin survive via the checkpoint"
        );

        drop(db);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    struct GameReader {
        stream: TcpStream,
        huff: HuffmanDecoder,
        plain: Vec<u8>,
        table: PacketLengthTable,
        version: ClientVersion,
    }

    impl GameReader {
        fn new(stream: TcpStream, version: ClientVersion) -> Self {
            Self {
                stream,
                huff: HuffmanDecoder::new(),
                plain: Vec::new(),
                table: PacketLengthTable::for_version(version),
                version,
            }
        }

        async fn read_packet(&mut self) -> Result<ServerPacket, String> {
            let mut net_buf = [0u8; 4096];
            loop {
                if let Some(frame) = self.try_take_frame() {
                    return decode_server_packet(&frame, self.version)
                        .map_err(|e| format!("decode error: {e}"));
                }
                let n = self
                    .stream
                    .read(&mut net_buf)
                    .await
                    .map_err(|e| format!("read error: {e}"))?;
                if n == 0 {
                    return Err("unexpected EOF while reading compressed game stream".to_string());
                }
                self.huff
                    .decompress(&net_buf[..n], &mut self.plain, 65536)
                    .map_err(|e| format!("huffman error: {e}"))?;
            }
        }

        fn try_take_frame(&mut self) -> Option<Vec<u8>> {
            if self.plain.is_empty() {
                return None;
            }
            let id = self.plain[0];
            let needed = match self.table.get(id) {
                PacketLength::Fixed(n) => n,
                PacketLength::Dynamic => {
                    if self.plain.len() < 3 {
                        return None;
                    }
                    usize::from(u16::from_be_bytes([self.plain[1], self.plain[2]]))
                }
            };
            if self.plain.len() < needed {
                return None;
            }
            Some(self.plain.drain(..needed).collect())
        }
    }

    async fn read_raw_packet(
        stream: &mut TcpStream,
        version: ClientVersion,
    ) -> Result<(Vec<u8>, ServerPacket), String> {
        let table = PacketLengthTable::for_version(version);
        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        loop {
            if !buf.is_empty() {
                let needed = match table.get(buf[0]) {
                    PacketLength::Fixed(n) => Some(n),
                    PacketLength::Dynamic if buf.len() >= 3 => {
                        Some(usize::from(u16::from_be_bytes([buf[1], buf[2]])))
                    }
                    PacketLength::Dynamic => None,
                };
                if let Some(n) = needed
                    && buf.len() >= n
                {
                    let frame: Vec<u8> = buf.drain(..n).collect();
                    let pkt = decode_server_packet(&frame, version)
                        .map_err(|e| format!("decode raw error: {e}"))?;
                    return Ok((frame, pkt));
                }
            }
            let n = stream
                .read(&mut tmp)
                .await
                .map_err(|e| format!("raw read error: {e}"))?;
            if n == 0 {
                return Err("unexpected EOF on raw login stream".to_string());
            }
            buf.extend_from_slice(&tmp[..n]);
        }
    }

    #[tokio::test]
    async fn full_login_relay_movement_war_mode_and_speech_loopback() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg)
            .await
            .map_err(|e| format!("spawn_shard failed: {e}"))?;
        let addr = shard.local_addr;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        // 1. Login socket: 0xEF + 0x80 -> 0xA8 -> 0xA0 -> 0x8C
        let mut login_stream = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("login connect failed: {e}"))?;
        let ef = encode_client_packet(&ClientPacket::SeedExtended {
            seed: 0x7F00_0001,
            version: ver,
        })
        .map_err(|e| e.to_string())?;
        let acc = encode_client_packet(&ClientPacket::AccountLogin {
            username: "Aldric".to_string(),
            password: "secret".to_string(),
            next_login_key: 0,
        })
        .map_err(|e| e.to_string())?;
        login_stream
            .write_all(&ef)
            .await
            .map_err(|e| e.to_string())?;
        login_stream
            .write_all(&acc)
            .await
            .map_err(|e| e.to_string())?;

        let (a8_raw, a8_pkt) = read_raw_packet(&mut login_stream, ver).await?;
        assert_eq!(&a8_raw[a8_raw.len() - 4..], &[1, 0, 0, 127]);
        assert!(matches!(
            a8_pkt,
            ServerPacket::ServerList { ref servers, .. }
            if servers.len() == 1 && servers[0].name == "NotATree UO"
        ));

        let sel = encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 })
            .map_err(|e| e.to_string())?;
        login_stream
            .write_all(&sel)
            .await
            .map_err(|e| e.to_string())?;

        let (relay_raw, relay_pkt) = read_raw_packet(&mut login_stream, ver).await?;
        assert_eq!(&relay_raw[1..5], &[127, 0, 0, 1]);
        let (relay_port, auth_id) = match relay_pkt {
            ServerPacket::PlayServerRelay {
                address,
                port,
                auth_id,
            } => {
                assert_eq!(address, Ipv4Addr::LOCALHOST);
                assert_ne!(auth_id, 0);
                (port, auth_id)
            }
            other => return Err(format!("expected 0x8C relay, got {other:?}")),
        };
        drop(login_stream);

        // 2. Fresh Game socket: 4-byte auth_id + 0x91 -> Huffman active!
        let mut game_stream =
            TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, relay_port)))
                .await
                .map_err(|e| format!("game connect failed: {e}"))?;
        let mut game_init = auth_id.to_be_bytes().to_vec();
        game_init.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id,
                username: "Aldric".to_string(),
                password: "secret".to_string(),
            })
            .map_err(|e| e.to_string())?,
        );
        game_stream
            .write_all(&game_init)
            .await
            .map_err(|e| e.to_string())?;

        let mut reader = GameReader::new(game_stream, ver);

        let b9 = reader.read_packet().await?;
        assert!(matches!(
            b9,
            ServerPacket::SupportedFeatures { extended: true, .. }
        ));
        let a9 = reader.read_packet().await?;
        assert!(matches!(
            a9,
            ServerPacket::CharacterList {
                ref characters,
                new_format: true,
                ..
            } if !characters.is_empty() && characters[0].name == "Aldric"
        ));
        let bd = reader.read_packet().await?;
        assert_eq!(bd, ServerPacket::ClientVersionRequest);

        // 3. 0x5D LoginCharacter
        let login_char = encode_client_packet(&ClientPacket::LoginCharacter {
            name: "Aldric".to_string(),
            client_flags: 0,
            slot: 0,
            client_ip: 0x7F00_0001,
        })
        .map_err(|e| e.to_string())?;
        reader
            .stream
            .write_all(&login_char)
            .await
            .map_err(|e| e.to_string())?;

        let confirm = reader.read_packet().await?;
        assert!(matches!(
            confirm,
            ServerPacket::LoginConfirm { pos, .. } if pos == DEFAULT_SPAWN_POS
        ));
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::MapChange {
                facet: Facet::Felucca
            }
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::Season {
                season: 1,
                play_sound: true
            },
            "summer by default, after the map (RFC-0024 §2)"
        );
        let own = match reader.read_packet().await? {
            ServerPacket::DrawGamePlayer { serial, pos, .. } if pos == DEFAULT_SPAWN_POS => serial,
            other => return Err(format!("expected 0x20, got {other:?}")),
        };
        let pack = reader.read_packet().await?;
        assert!(
            matches!(
                pack,
                ServerPacket::WornItem {
                    layer: Layer::Backpack,
                    graphic: containers::BACKPACK,
                    mobile,
                    ..
                } if mobile == own
            ),
            "a guest wears a backpack: {pack:?}"
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PersonalLight {
                serial: own,
                level: 0
            }
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::GlobalLight { level: 0 },
            "a new world starts in the morning"
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PlayMusic { music: 9 },
            "Britain plays its tune (RFC-0024 §3); its sky is dry this early"
        );
        assert_eq!(reader.read_packet().await?, ServerPacket::LoginComplete);
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::UnicodeMessage { ref text, .. } if text.contains("NotATree UO")
        ));

        // 4. Ping, WarMode, Movement (turn + step + reject + recover), Speech
        let ping = encode_client_packet(&ClientPacket::Ping { sequence: 42 })
            .map_err(|e| e.to_string())?;
        let war = encode_client_packet(&ClientPacket::WarModeRequest { war_mode: true })
            .map_err(|e| e.to_string())?;
        let mv0 = encode_client_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        let mv1 = encode_client_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: true,
            sequence: 1,
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        let mv_bad = encode_client_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 99,
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        let mv_rec = encode_client_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        let speech = encode_client_packet(&ClientPacket::UnicodeSpeechRequest {
            speech_type: 0,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            keywords: Vec::new(),
            text: "Hail NotATree!".to_string(),
        })
        .map_err(|e| e.to_string())?;

        for bytes in [&ping, &war, &mv0, &mv1, &mv_bad, &mv_rec, &speech] {
            reader
                .stream
                .write_all(bytes)
                .await
                .map_err(|e| e.to_string())?;
        }

        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PingAck { sequence: 42 }
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::WarModeAck { war_mode: true }
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::MoveAck {
                sequence: 0,
                notoriety: Notoriety::Innocent
            }
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::MoveAck {
                sequence: 1,
                notoriety: Notoriety::Innocent
            }
        );
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::MoveReject { sequence: 99, .. }
        ));
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::MoveAck {
                sequence: 0,
                notoriety: Notoriety::Innocent
            }
        );
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::UnicodeMessage { ref text, ref name, .. }
            if text == "Hail NotATree!" && name == "Aldric"
        ));

        shard.shutdown_and_wait().await;
        Ok(())
    }

    async fn login_player(
        addr: SocketAddr,
        username: &str,
        ver: ClientVersion,
    ) -> Result<(GameReader, Serial), String> {
        login_as(addr, username, "pw", ver)
            .await
            .map(|(reader, serial, _)| (reader, serial))
    }

    /// Sends `0xEF` + `0x80` on a new login socket and returns the socket and the reply.
    async fn account_login(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<(TcpStream, ServerPacket), String> {
        let mut login_stream = TcpStream::connect(addr)
            .await
            .map_err(|e| format!("login connect failed: {e}"))?;
        let ef = encode_client_packet(&ClientPacket::SeedExtended {
            seed: 0x7F00_0001,
            version: ver,
        })
        .map_err(|e| e.to_string())?;
        let acc = encode_client_packet(&ClientPacket::AccountLogin {
            username: username.to_string(),
            password: password.to_string(),
            next_login_key: 0,
        })
        .map_err(|e| e.to_string())?;
        login_stream
            .write_all(&ef)
            .await
            .map_err(|e| e.to_string())?;
        login_stream
            .write_all(&acc)
            .await
            .map_err(|e| e.to_string())?;
        let (_, reply) = read_raw_packet(&mut login_stream, ver).await?;
        Ok((login_stream, reply))
    }

    /// Logs in all the way into the world; returns the player and where it entered. An account
    /// with no character first makes one named after the login, with the default look.
    async fn login_as(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<(GameReader, Serial, Point3D), String> {
        let (reader, entered) = login_entry(addr, username, password, ver).await?;
        Ok((reader, entered.serial, entered.pos))
    }

    /// As [`login_as`], returning everything entry showed.
    async fn login_entry(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<(GameReader, Entry), String> {
        let (mut reader, characters) = game_login(addr, username, password, ver).await?;
        let packet = if characters.first().is_none_or(|slot| slot.name.is_empty()) {
            ClientPacket::CreateCharacter(creation(username))
        } else {
            ClientPacket::LoginCharacter {
                name: username.to_string(),
                client_flags: 0,
                slot: 0,
                client_ip: 0x7F00_0001,
            }
        };
        send(&mut reader, &packet).await?;
        let entered = read_entry(&mut reader).await?;
        Ok((reader, entered))
    }

    /// A creation request for a man with short hair, as the screen sends it.
    fn creation(name: &str) -> CharacterCreation {
        CharacterCreation {
            name: name.to_string(),
            gender_race: 0,
            strength: 45,
            dexterity: 35,
            intelligence: 10,
            skills: vec![(0, 50), (1, 50), (2, 0), (3, 0)],
            skin_hue: 1020,
            hair_graphic: 0x203B,
            hair_hue: 1120,
            shirt_hue: 0x0030,
            pants_hue: 0x0040,
            ..CharacterCreation::default()
        }
    }

    async fn send(reader: &mut GameReader, packet: &ClientPacket) -> Result<(), String> {
        let bytes = encode_client_packet(packet).map_err(|e| e.to_string())?;
        reader
            .stream
            .write_all(&bytes)
            .await
            .map_err(|e| e.to_string())
    }

    /// What a client learns when its character comes into the world.
    struct Entry {
        serial: Serial,
        pos: Point3D,
        body: u16,
        hue: u16,
        worn: Vec<Worn>,
        /// Mobiles shown with `0x78` during entry: serial and their items as `worn` lists them.
        others: Vec<(Serial, Vec<Worn>)>,
        /// Items on the ground shown with `0x1A`/`0xF3` during entry, and their layout.
        ground: Vec<(GroundItem, WorldItemLayout)>,
        /// The serial of the backpack the character wears, if it wears one.
        backpack: Option<Serial>,
        /// The season `0xBC` and the global light `0x4F` the client was sent.
        season: u8,
        light: Option<u8>,
        /// The region music `0x6D` and the weather `0x65` the client was sent, if any.
        music: Option<u16>,
        weather: Option<(u8, u8, u8)>,
    }

    /// A worn item as a test compares it: layer, graphic, hue.
    type Worn = (Layer, u16, u16);

    /// The `(layer, graphic, hue)` of each item in a `0x78`, if `packet` is one for `mobile`.
    fn incoming_items(packet: &ServerPacket, mobile: Serial) -> Option<Vec<Worn>> {
        match packet {
            ServerPacket::MobileIncoming { serial, items, .. } if *serial == mobile => Some(
                items
                    .iter()
                    .map(|item| (item.layer, item.graphic, item.hue))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Reads `0x1B`, `0xBF`, `0x20`, the worn items, the `0x78` of mobiles in view and `0x55`,
    /// then the welcome text.
    async fn read_entry(reader: &mut GameReader) -> Result<Entry, String> {
        let (serial, pos) = match reader.read_packet().await? {
            ServerPacket::LoginConfirm { serial, pos, .. } => (serial, pos),
            other => return Err(format!("expected 0x1B, got {other:?}")),
        };
        let _ = reader.read_packet().await?; // 0xBF MapChange
        let season = match reader.read_packet().await? {
            ServerPacket::Season { season, .. } => season,
            other => return Err(format!("expected 0xBC, got {other:?}")),
        };
        let (body, hue) = match reader.read_packet().await? {
            ServerPacket::DrawGamePlayer { body, hue, .. } => (body, hue),
            other => return Err(format!("expected 0x20, got {other:?}")),
        };
        let mut worn = Vec::new();
        let mut others = Vec::new();
        let mut ground = Vec::new();
        let mut backpack = None;
        let mut light = None;
        let mut music = None;
        let mut weather = None;
        loop {
            let packet = reader.read_packet().await?;
            if let ServerPacket::MobileIncoming { serial: other, .. } = packet
                && let Some(items) = incoming_items(&packet, other)
                && other != serial
            {
                others.push((other, items));
                continue;
            }
            match packet {
                ServerPacket::WornItem {
                    serial: item,
                    layer,
                    graphic,
                    hue,
                    mobile,
                } if mobile == serial && others.is_empty() => {
                    if layer == Layer::Backpack {
                        backpack = Some(item);
                    }
                    worn.push((layer, graphic, hue));
                }
                ServerPacket::WorldItem { item, layout } => ground.push((item, layout)),
                ServerPacket::GlobalLight { level } if others.is_empty() => light = Some(level),
                ServerPacket::PersonalLight { serial: own, .. } if own == serial => {}
                ServerPacket::PlayMusic { music: tune } if others.is_empty() => music = Some(tune),
                ServerPacket::SetWeather {
                    kind,
                    density,
                    temperature,
                } if others.is_empty() => weather = Some((kind, density, temperature)),
                ServerPacket::LoginComplete => break,
                other => return Err(format!("expected 0x2E, 0x78, 0x1A or 0x55, got {other:?}")),
            }
        }
        let _ = reader.read_packet().await?; // 0xAE Welcome
        Ok(Entry {
            serial,
            pos,
            body,
            hue,
            worn,
            others,
            ground,
            backpack,
            season,
            light,
            music,
            weather,
        })
    }

    /// Logs in up to the character list; returns the game connection and the list.
    async fn game_login(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<(GameReader, Vec<CharacterSlot>), String> {
        game_login_announcing(addr, username, password, ver, None).await
    }

    /// As [`game_login`]; with `announce`, the capability packet goes out in the same write as
    /// the `0x91`, the way the shard client sends it, so it can arrive before the login is
    /// accepted.
    async fn game_login_announcing(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
        announce: Option<Capabilities>,
    ) -> Result<(GameReader, Vec<CharacterSlot>), String> {
        let (mut login_stream, reply) = account_login(addr, username, password, ver).await?;
        if !matches!(reply, ServerPacket::ServerList { .. }) {
            return Err(format!("expected 0xA8, got {reply:?}"));
        }

        let sel = encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 })
            .map_err(|e| e.to_string())?;
        login_stream
            .write_all(&sel)
            .await
            .map_err(|e| e.to_string())?;
        let (_, relay) = read_raw_packet(&mut login_stream, ver).await?;
        let (port, auth_id) = match relay {
            ServerPacket::PlayServerRelay { port, auth_id, .. } => (port, auth_id),
            other => return Err(format!("expected 0x8C, got {other:?}")),
        };
        drop(login_stream);

        let mut game_stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            .await
            .map_err(|e| format!("game connect failed: {e}"))?;
        let mut init = auth_id.to_be_bytes().to_vec();
        init.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id,
                username: username.to_string(),
                password: password.to_string(),
            })
            .map_err(|e| e.to_string())?,
        );
        if let Some(announced) = announce {
            init.extend(
                encode_client_packet(&ClientPacket::Capabilities { announced })
                    .map_err(|e| e.to_string())?,
            );
        }
        game_stream
            .write_all(&init)
            .await
            .map_err(|e| e.to_string())?;

        let mut reader = GameReader::new(game_stream, ver);
        let b9 = reader.read_packet().await?;
        assert!(matches!(
            b9,
            ServerPacket::SupportedFeatures { extended, .. }
            if extended == ver.extended_supported_features()
        ));
        let characters = match reader.read_packet().await? {
            ServerPacket::CharacterList {
                characters,
                new_format,
                ..
            } if new_format == ver.new_character_list() => characters,
            other => return Err(format!("expected 0xA9, got {other:?}")),
        };
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::ClientVersionRequest
        );
        Ok((reader, characters))
    }

    /// [`login_as`], retried while the shard still has the account's last session in the
    /// world (it learns of a disconnect only on its next tick).
    async fn login_again(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<(GameReader, Serial, Point3D), String> {
        let mut last = String::new();
        for _ in 0..40 {
            match login_as(addr, username, password, ver).await {
                Ok(done) => return Ok(done),
                Err(err) => last = err,
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(last)
    }

    fn temp_db(name: &str) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        Ok((dir, path))
    }

    /// RFC-0022: the loop publishes its measurements while it runs and once more at shutdown,
    /// with the census of the world and every tick phase.
    #[tokio::test]
    async fn the_shard_publishes_its_metrics() -> Result<(), String> {
        let (dir, path) = temp_db("metrics")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        cfg.tick_interval = Duration::from_millis(5);
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let mut rx = shard.metrics();
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut ann, _serial, _) = login_as(shard.local_addr, "Ann", "secret", ver).await?;
        assert!(matches!(
            send_move(&mut ann, Direction::East, 0).await?,
            ServerPacket::MoveAck { .. }
        ));
        let seen = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if rx.changed().await.is_err() {
                    return None;
                }
                let m = rx.borrow_and_update().clone();
                if m.players_in_world == 1 && m.commands_applied >= 2 {
                    return Some(m);
                }
            }
        })
        .await
        .map_err(|_| "no metrics with the player in the world".to_string())?
        .ok_or("metrics channel closed")?;
        assert_eq!(seen.tick_interval_us, 5_000);
        assert_eq!(seen.tick_us.count(), seen.ticks_run);
        for phase in ["events", "creatures", "progress", "oplog"] {
            assert!(seen.phases_us.contains_key(phase), "phase {phase}");
        }
        assert!(seen.events_applied > 0 && seen.oplog_entries > 0);
        assert!(seen.census.serials >= 1 && seen.census.tables > 0);
        drop(ann);
        shard.shutdown_and_wait().await;
        assert!(
            rx.borrow().ticks_run >= seen.ticks_run,
            "a last snapshot at shutdown"
        );
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// RFC-0017 §3: a client that announces its bits with the `0x91` gets one answer, the bits
    /// it announced that the shard uses, after the character list; a repeat gets none. The
    /// answer waits for the password check when there is an account database.
    #[tokio::test]
    async fn the_shard_answers_a_capability_announcement_once() -> Result<(), String> {
        let (dir, path) = temp_db("capabilities")?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let announced = Capabilities::AGENT_SURFACE.union(Capabilities::UI_TREE);
        for db in [Some(path), None] {
            let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
            cfg.db_path = db;
            let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
            let (mut reader, _) =
                game_login_announcing(shard.local_addr, "Ann", "secret", ver, Some(announced))
                    .await?;
            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::CapabilitiesAccepted {
                    accepted: announced.intersection(SHARD_CAPABILITIES)
                }
            );
            send(&mut reader, &ClientPacket::Capabilities { announced }).await?;
            send(&mut reader, &ClientPacket::Ping { sequence: 7 }).await?;
            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::PingAck { sequence: 7 }
            );
            drop(reader);
            shard.shutdown_and_wait().await;
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// RFC-0024 §4: doors show up with the ground; a double-click in reach swings a door and
    /// its other half open with their sound, and a second one closes the first.
    #[tokio::test]
    async fn a_door_opens_with_its_other_half_and_closes() -> Result<(), String> {
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let door_at = Point3D::new(1411, 1621, 30);
        let door = doors::in_range(Facet::Felucca, door_at, 0)
            .find(|&i| doors::DOORS[i].at == door_at)
            .ok_or("a door at the Britain bank")?;
        let serial = doors::serial_of(door);
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.spawn = (Facet::Felucca, Point3D::new(1411, 1623, 30));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entry) = login_entry(shard.local_addr, "Porter", "pw", ver).await?;
        let shown = entry
            .ground
            .iter()
            .find(|(item, _)| item.serial == serial)
            .map(|(item, _)| *item)
            .ok_or("the door is shown on entry")?;
        assert_eq!(
            (shown.graphic, shown.pos, shown.flags),
            (0x0675, door_at, 0)
        );

        let mut swung = Vec::new();
        for _ in 0..2 {
            send(
                &mut reader,
                &ClientPacket::DoubleClick {
                    serial,
                    paperdoll: false,
                },
            )
            .await?;
            send(&mut reader, &ClientPacket::Ping { sequence: 1 }).await?;
            loop {
                match reader.read_packet().await? {
                    ServerPacket::WorldItem { item, .. } => {
                        swung.push((item.graphic, (item.pos.x, item.pos.y)));
                    }
                    ServerPacket::PlaySound { sound, .. } => swung.push((sound, (0, 0))),
                    ServerPacket::PingAck { .. } => break,
                    _ => {}
                }
            }
        }
        assert_eq!(
            swung,
            [
                (0x0676, (1410, 1622)),
                (0xEC, (0, 0)),
                (0x0678, (1413, 1622)),
                (0xEC, (0, 0)),
                (0x0675, (1411, 1621)),
                (0xF3, (0, 0)),
            ],
            "both halves open; the first closes alone"
        );
        drop(reader);
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// RFC-0024 §3: a player hears the music of the region it enters, on entry and when it
    /// walks in; it sees the weather of the front it stands under, unless the shard keeps the
    /// sky dry.
    #[tokio::test]
    async fn music_and_weather_reach_a_player() -> Result<(), String> {
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        // Just north of Britain, in the open.
        let outside = Point3D::new(1450, 1497, 0);
        let ice_island = Point3D::new(4000, 300, 0);
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.spawn = (Facet::Felucca, outside);
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entry) = login_entry(shard.local_addr, "Bard", "pw", ver).await?;
        assert_eq!(entry.music, None, "the open land plays no tune");
        // Face south, then step into Britain.
        for sequence in 0..2 {
            send(
                &mut reader,
                &ClientPacket::MoveRequest {
                    direction: Direction::South,
                    running: false,
                    sequence,
                    fastwalk_key: 0,
                },
            )
            .await?;
        }
        send(&mut reader, &ClientPacket::Ping { sequence: 5 }).await?;
        let mut heard = Vec::new();
        loop {
            match reader.read_packet().await? {
                ServerPacket::PlayMusic { music } => heard.push(music),
                ServerPacket::PingAck { .. } => break,
                _ => {}
            }
        }
        assert_eq!(heard, [9], "Britain's tune, once");
        drop(reader);
        shard.shutdown_and_wait().await;

        for weather in [true, false] {
            let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
            cfg.spawn = (Facet::Felucca, ice_island);
            cfg.sky.weather = weather;
            let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
            let (reader, entry) = login_entry(shard.local_addr, "Frost", "pw", ver).await?;
            let expected = weather
                .then(|| weather::at(0, Facet::Felucca, ice_island))
                .flatten()
                .map(|w| (w.kind, w.density, w.temperature));
            assert!(
                expected.is_some() == weather,
                "the ice island always has a front"
            );
            assert_eq!(entry.weather, expected);
            drop(reader);
            shard.shutdown_and_wait().await;
        }
        Ok(())
    }

    /// RFC-0024 §5: a step onto Shame's entrance takes the player into the dungeon, where the
    /// client is told where it stands, the light goes dark, and its next step starts again at
    /// sequence 0.
    #[tokio::test]
    async fn a_step_onto_a_teleporter_takes_the_player_through() -> Result<(), String> {
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let entrance = Point3D::new(512, 1559, 0);
        let inside = teleporters::at(Facet::Felucca, entrance)
            .map(|t| t.to)
            .ok_or("Shame's entrance is a teleporter")?;
        let dungeon = regions::at(Facet::Felucca, inside).ok_or("Shame is a region")?;
        assert_eq!(dungeon.kind, regions::RegionKind::Dungeon);
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.spawn = (Facet::Felucca, Point3D::new(512, 1560, 0));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entry) = login_entry(shard.local_addr, "Delver", "pw", ver).await?;
        assert_ne!(
            entry.light,
            Some(sky::DUNGEON_LIGHT),
            "outside it is not dark"
        );

        // The first request may only turn the player north; the second steps.
        let mut drawn = None;
        let mut lights = Vec::new();
        let mut music = Vec::new();
        for sequence in 0..2 {
            send(
                &mut reader,
                &ClientPacket::MoveRequest {
                    direction: Direction::North,
                    running: false,
                    sequence,
                    fastwalk_key: 0,
                },
            )
            .await?;
            send(&mut reader, &ClientPacket::Ping { sequence }).await?;
            loop {
                match reader.read_packet().await? {
                    ServerPacket::MoveReject { .. } => return Err("the step was refused".into()),
                    ServerPacket::DrawGamePlayer { serial, pos, .. } => {
                        assert_eq!(serial, entry.serial);
                        drawn = Some(pos);
                    }
                    ServerPacket::GlobalLight { level } => lights.push(level),
                    ServerPacket::PlayMusic { music: tune } => music.push(tune),
                    ServerPacket::PingAck { .. } => break,
                    _ => {}
                }
            }
            if drawn.is_some() {
                break;
            }
        }
        assert_eq!(drawn, Some(inside), "the client is told where it arrived");
        assert_eq!(lights, [sky::DUNGEON_LIGHT]);
        assert_eq!(music, dungeon.music.into_iter().collect::<Vec<_>>());

        // `0x20` started the walk over: the next step is sequence 0 again.
        send(
            &mut reader,
            &ClientPacket::MoveRequest {
                direction: Direction::North,
                running: false,
                sequence: 0,
                fastwalk_key: 0,
            },
        )
        .await?;
        loop {
            match reader.read_packet().await? {
                ServerPacket::MoveAck { sequence, .. } => {
                    assert_eq!(sequence, 0);
                    break;
                }
                ServerPacket::MoveReject { .. } => {
                    return Err("the first step inside was refused".into());
                }
                _ => {}
            }
        }
        drop(reader);
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// RFC-0024 §6: a step into Britain's moongate opens its list; picking Yew sends the
    /// player there, an answer to a list that was not sent does nothing, and picking the gate
    /// it stands at says so.
    #[tokio::test]
    async fn a_moongate_sends_a_player_to_the_gate_it_picks() -> Result<(), String> {
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let britain = moongates::at(Facet::Felucca, Point3D::new(1336, 1997, 5))
            .ok_or("Britain has a gate")?;
        let yew = Point3D::new(771, 752, 5);
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.spawn = (Facet::Felucca, Point3D::new(1336, 1998, 5));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entry) = login_entry(shard.local_addr, "Traveller", "pw", ver).await?;
        assert!(
            entry
                .ground
                .iter()
                .any(|(item, _)| item.serial == britain.serial()
                    && item.graphic == moongates::GRAPHIC),
            "the gate is shown on entry"
        );

        let mut opened = None;
        let mut sounds = Vec::new();
        for sequence in 0..2 {
            send(
                &mut reader,
                &ClientPacket::MoveRequest {
                    direction: Direction::North,
                    running: false,
                    sequence,
                    fastwalk_key: 0,
                },
            )
            .await?;
            send(&mut reader, &ClientPacket::Ping { sequence }).await?;
            loop {
                match reader.read_packet().await? {
                    ServerPacket::CompressedGump {
                        serial, gump_id, ..
                    } => opened = Some((serial, gump_id)),
                    ServerPacket::PlaySound { sound, .. } => sounds.push(sound),
                    ServerPacket::PingAck { .. } => break,
                    _ => {}
                }
            }
            if opened.is_some() {
                break;
            }
        }
        assert_eq!(opened, Some((britain.serial(), moongates::GUMP_ID)));
        assert_eq!(sounds, [0x020E]);

        let pick = |serial, switch| ClientPacket::GumpResponse {
            serial,
            gump_id: moongates::GUMP_ID,
            button: 1,
            switches: vec![switch],
            texts: Vec::new(),
        };
        // Felucca is the second list; Yew its fourth gate.
        send(&mut reader, &pick(britain.serial(), 103)).await?;
        send(&mut reader, &ClientPacket::Ping { sequence: 7 }).await?;
        let mut drawn = None;
        let mut sounds = Vec::new();
        loop {
            match reader.read_packet().await? {
                ServerPacket::DrawGamePlayer { pos, .. } => drawn = Some(pos),
                ServerPacket::PlaySound { sound, .. } => sounds.push(sound),
                ServerPacket::PingAck { .. } => break,
                _ => {}
            }
        }
        assert_eq!(drawn, Some(yew));
        assert_eq!(sounds, [0x01FE]);

        // The list was answered: the same answer again does nothing.
        send(&mut reader, &pick(britain.serial(), 101)).await?;
        // At Yew's gate, picking Yew.
        let yew_gate = moongates::at(Facet::Felucca, yew).ok_or("Yew has a gate")?;
        send(
            &mut reader,
            &ClientPacket::DoubleClick {
                serial: yew_gate.serial(),
                paperdoll: false,
            },
        )
        .await?;
        send(&mut reader, &pick(yew_gate.serial(), 103)).await?;
        send(&mut reader, &ClientPacket::Ping { sequence: 8 }).await?;
        let mut said = Vec::new();
        loop {
            match reader.read_packet().await? {
                ServerPacket::DrawGamePlayer { .. } => return Err("moved again".into()),
                ServerPacket::UnicodeMessage { text, .. } => said.push(text),
                ServerPacket::PingAck { .. } => break,
                _ => {}
            }
        }
        assert_eq!(said, ["You are already there."]);
        drop(reader);
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// RFC-0024 §2: the season and the light reach a player as it enters; a dungeon is dark at
    /// any hour and a fixed light holds everywhere.
    #[tokio::test]
    async fn season_and_light_reach_a_player_on_entry() -> Result<(), String> {
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let despise = Point3D::new(5500, 600, 0);
        let cases = [
            (SkyConfig::default(), DEFAULT_SPAWN_POS, 1, sky::DAY_LIGHT),
            (SkyConfig::default(), despise, 1, sky::DUNGEON_LIGHT),
            (
                SkyConfig {
                    season: Season::Winter,
                    fixed_light: Some(9),
                    weather: true,
                },
                despise,
                3,
                9,
            ),
        ];
        for (sky, at, season, light) in cases {
            let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
            cfg.spawn = (Facet::Felucca, at);
            cfg.sky = sky;
            let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
            let (reader, entry) = login_entry(shard.local_addr, "Sky", "pw", ver).await?;
            assert_eq!((entry.season, entry.light), (season, Some(light)), "{at:?}");
            drop(reader);
            shard.shutdown_and_wait().await;
        }
        Ok(())
    }

    /// RFC-0017 invariant 2: a vanilla client announces nothing and hears nothing about it.
    #[tokio::test]
    async fn a_vanilla_client_gets_no_capability_answer() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, _) = game_login(shard.local_addr, "Bo", "pw", ver).await?;
        send(&mut reader, &ClientPacket::Ping { sequence: 3 }).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PingAck { sequence: 3 }
        );
        drop(reader);
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// RFC-0012: the first login creates the account with its password; the character it gets
    /// stays in the world, logged out, and comes back where it left. Another password is
    /// refused, and so is a second session for an account already playing.
    #[tokio::test]
    async fn an_account_keeps_its_password_and_its_character() -> Result<(), String> {
        let (dir, path) = temp_db("accounts")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path.clone());
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let (mut ann, serial, start) = login_as(shard.local_addr, "Ann", "secret", ver).await?;
        let (_, reply) = account_login(shard.local_addr, "Ann", "secret", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::InUse
            },
            "one session per account"
        );
        // Turn east, then step east.
        assert!(matches!(
            send_move(&mut ann, Direction::East, 0).await?,
            ServerPacket::MoveAck { .. }
        ));
        assert!(matches!(
            send_move(&mut ann, Direction::East, 1).await?,
            ServerPacket::MoveAck { .. }
        ));
        drop(ann);

        let (_, reply) = account_login(shard.local_addr, "Ann", "guess", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::BadPassword
            }
        );
        let (_ann, again, pos) = login_again(shard.local_addr, "Ann", "secret", ver).await?;
        assert_eq!(again, serial, "the same character");
        assert_eq!(
            pos,
            Point3D::new(start.x + 1, start.y, start.z),
            "where it left"
        );
        shard.shutdown_and_wait().await;

        let db = WorldDb::open(&path).map_err(|e| e.to_string())?;
        let account = db
            .find_account("Ann")
            .map_err(|e| e.to_string())?
            .ok_or("the account was created")?;
        let hash = account.password_hash.ok_or("with a password")?;
        assert!(
            hash.starts_with("$argon2id$") && !hash.contains("secret"),
            "{hash}"
        );
        drop(db);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Asks for the player's skills with `0x34` and reads the `0x3A` full list.
    async fn request_skills(
        reader: &mut GameReader,
        serial: Serial,
    ) -> Result<Vec<SkillEntry>, String> {
        send(
            reader,
            &ClientPacket::StatusRequest {
                request: StatusRequest::Skills,
                serial,
            },
        )
        .await?;
        match reader.read_packet().await? {
            ServerPacket::SkillList { skills } => Ok(skills),
            other => Err(format!("expected a 0x3A skill list, got {other:?}")),
        }
    }

    /// RFC-0015: the skills picked on the creation screen show in the skill window, a lock
    /// changed there is answered with that one skill, and both outlast a reconnect and a
    /// restart of the shard.
    #[tokio::test]
    async fn starting_skills_and_their_locks_reach_the_skill_window() -> Result<(), String> {
        let (dir, path) = temp_db("skills")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path.clone());
        let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        // `creation` picks skills 0 and 1 at 50 each.
        let (mut sam, serial, _) = login_as(shard.local_addr, "Sam", "pw", ver).await?;
        let skills = request_skills(&mut sam, serial).await?;
        assert_eq!(skills.len(), SKILL_COUNT);
        let entry = |id: u16, base: u16, lock: SkillLock| SkillEntry {
            id,
            value: base,
            base,
            lock,
            cap: SKILL_CAP,
        };
        assert_eq!(skills[0], entry(0, 500, SkillLock::Up));
        assert_eq!(skills[1], entry(1, 500, SkillLock::Up));
        assert_eq!(skills[57], entry(57, 0, SkillLock::Up));

        send(
            &mut sam,
            &ClientPacket::SkillLockRequest {
                skill: 1,
                lock: SkillLock::Locked,
            },
        )
        .await?;
        assert_eq!(
            sam.read_packet().await?,
            ServerPacket::SkillUpdate {
                skill: entry(1, 500, SkillLock::Locked)
            }
        );
        // A skill that does not exist changes nothing and gets no answer.
        send(
            &mut sam,
            &ClientPacket::SkillLockRequest {
                skill: 99,
                lock: SkillLock::Down,
            },
        )
        .await?;
        let skills = request_skills(&mut sam, serial).await?;
        assert_eq!(skills[1].lock, SkillLock::Locked);
        drop(sam);

        let (mut sam, again, _) = login_again(shard.local_addr, "Sam", "pw", ver).await?;
        assert_eq!(again, serial);
        assert_eq!(
            request_skills(&mut sam, serial).await?[1],
            entry(1, 500, SkillLock::Locked)
        );
        drop(sam);
        shard.shutdown_and_wait().await;

        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut sam, again, _) = login_again(shard.local_addr, "Sam", "pw", ver).await?;
        assert_eq!(again, serial);
        let skills = request_skills(&mut sam, serial).await?;
        assert_eq!(skills[0], entry(0, 500, SkillLock::Up));
        assert_eq!(skills[1], entry(1, 500, SkillLock::Locked));
        drop(sam);
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// RFC-0015 §5: the own status gump gets the stat locks after the `0x11`; an arrow the
    /// player changes is answered, kept, and still there after a restart.
    #[tokio::test]
    async fn stat_locks_reach_the_status_gump_and_are_kept() -> Result<(), String> {
        async fn own_status(
            reader: &mut GameReader,
            serial: Serial,
        ) -> Result<[SkillLock; 3], String> {
            send(
                reader,
                &ClientPacket::StatusRequest {
                    request: StatusRequest::Status,
                    serial,
                },
            )
            .await?;
            let status = reader.read_packet().await?;
            assert!(
                matches!(
                    status,
                    ServerPacket::MobileStatus {
                        details: Some(_),
                        ..
                    }
                ),
                "{status:?}"
            );
            match reader.read_packet().await? {
                ServerPacket::StatLocks { serial: of, locks } if of == serial => Ok(locks),
                other => Err(format!("stat locks after the status: {other:?}")),
            }
        }

        let (dir, path) = temp_db("stat-locks")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut sam, serial, _) = login_as(shard.local_addr, "Sam", "pw", ver).await?;
        assert_eq!(own_status(&mut sam, serial).await?, [SkillLock::Up; 3]);

        send(
            &mut sam,
            &ClientPacket::StatLockRequest {
                stat: Stat::Dex,
                lock: SkillLock::Down,
            },
        )
        .await?;
        let changed = [SkillLock::Up, SkillLock::Down, SkillLock::Up];
        assert_eq!(
            sam.read_packet().await?,
            ServerPacket::StatLocks {
                serial,
                locks: changed
            }
        );
        drop(sam);
        shard.shutdown_and_wait().await;

        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut sam, again, _) = login_again(shard.local_addr, "Sam", "pw", ver).await?;
        assert_eq!(again, serial);
        assert_eq!(own_status(&mut sam, serial).await?, changed);
        drop(sam);
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// RFC-0016: a click shows a name, a double click opens a paperdoll and `0x34` type `4`
    /// fills a status bar, for the player and for others in view, never for what is not.
    #[tokio::test]
    async fn names_paperdolls_and_status_bars_answer_what_is_in_view() -> Result<(), String> {
        let (dir, path) = temp_db("names")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let (_bo, bo_entry) = login_entry(shard.local_addr, "Bo", "pw", ver).await?;
        let (ann_serial, bo_serial) = (ann_entry.serial, bo_entry.serial);
        assert!(incoming_items(&ann.read_packet().await?, bo_serial).is_some());

        send(&mut ann, &ClientPacket::SingleClick { serial: bo_serial }).await?;
        assert_eq!(
            ann.read_packet().await?,
            ServerPacket::UnicodeMessage {
                serial: bo_serial,
                graphic: bo_entry.body,
                msg_type: 0x06,
                hue: 0x0059,
                font: 3,
                lang: "ENU".to_string(),
                name: "Bo".to_string(),
                text: "Bo".to_string(),
            }
        );

        send(
            &mut ann,
            &ClientPacket::DoubleClick {
                serial: bo_serial,
                paperdoll: false,
            },
        )
        .await?;
        assert_eq!(
            ann.read_packet().await?,
            ServerPacket::OpenPaperdoll {
                serial: bo_serial,
                text: "Bo".to_string(),
                war_mode: false,
                can_lift: false,
            }
        );
        // The paperdoll button sends the bit, whatever serial it carries.
        send(
            &mut ann,
            &ClientPacket::DoubleClick {
                serial: Serial(0),
                paperdoll: true,
            },
        )
        .await?;
        assert_eq!(
            ann.read_packet().await?,
            ServerPacket::OpenPaperdoll {
                serial: ann_serial,
                text: "Ann".to_string(),
                war_mode: false,
                can_lift: true,
            }
        );

        let status = |serial| ClientPacket::StatusRequest {
            request: StatusRequest::Status,
            serial,
        };
        send(&mut ann, &status(bo_serial)).await?;
        assert_eq!(
            ann.read_packet().await?,
            ServerPacket::MobileStatus {
                serial: bo_serial,
                name: "Bo".to_string(),
                hits: 25,
                hits_max: 25,
                can_rename: false,
                details: None,
            }
        );

        // Nothing answers a click on a serial that is not in view.
        send(
            &mut ann,
            &ClientPacket::SingleClick {
                serial: Serial(0x7FFF_FFF0),
            },
        )
        .await?;
        send(&mut ann, &status(ann_serial)).await?;
        let ServerPacket::MobileStatus {
            serial,
            name,
            details: Some(details),
            ..
        } = ann.read_packet().await?
        else {
            return Err("expected Ann's own status with details".to_string());
        };
        assert_eq!((serial, name.as_str()), (ann_serial, "Ann"));
        // `creation` asks for a man with 45 / 35 / 10.
        assert_eq!(
            (details.strength, details.dexterity, details.intelligence),
            (45, 35, 10)
        );
        assert!(!details.female);
        assert_eq!(details.race, 1);
        assert_eq!(details.weight_max, 40 + 45 * 7 / 2);
        assert_eq!(details.stat_cap, 225);

        drop(ann);
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn hidden_hits_count_out_of_25_and_never_show_a_living_mobile_dead() {
        assert_eq!(hidden_hits(100, 100), (25, 25));
        assert_eq!(hidden_hits(1, 100), (1, 25));
        assert_eq!(hidden_hits(0, 100), (0, 25));
        assert_eq!(hidden_hits(50, 100), (13, 25));
        assert_eq!(hidden_hits(150, 100), (25, 25));
        assert_eq!(hidden_hits(0, 0), (0, 25));
    }

    /// RFC-0013: an account makes characters on the creation screen, each dressed as asked and
    /// in its own slot, picks any of them from the list, and deletes one that is not playing.
    #[tokio::test]
    async fn an_account_makes_picks_and_deletes_its_characters() -> Result<(), String> {
        let (dir, path) = temp_db("creation")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let addr = shard.local_addr;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let names = |slots: &[CharacterSlot]| -> Vec<String> {
            slots.iter().map(|slot| slot.name.clone()).collect()
        };

        // A new account sees five empty slots and makes a woman.
        let (mut reader, slots) = game_login(addr, "Ann", "secret", ver).await?;
        assert_eq!(names(&slots), ["", "", "", "", ""]);
        let mut ann = creation("  Ann   the Bold ");
        ann.gender_race = 1;
        send(&mut reader, &ClientPacket::CreateCharacter(ann)).await?;
        let entry = read_entry(&mut reader).await?;
        assert_eq!((entry.body, entry.hue), (0x0191, 1020 | 0x8000));
        assert_eq!(
            entry.worn,
            [
                (Layer::Shirt, 0x1517, 0x0030),
                (Layer::Hair, 0x203B, 1120),
                (Layer::Backpack, 0x0E75, 0),
                (Layer::OuterLegs, 0x1516, 0x0040),
            ]
        );
        let first = entry.serial;
        drop(reader);

        // The second character goes in the next slot; the first keeps its clothes.
        let (mut reader, slots) = login_retry(addr, "Ann", "secret", ver).await?;
        assert_eq!(names(&slots), ["Ann the Bold", "", "", "", ""]);
        send(&mut reader, &ClientPacket::CreateCharacter(creation("Bo"))).await?;
        let bo = read_entry(&mut reader).await?;
        assert_ne!(bo.serial, first);
        assert_eq!(bo.body, 0x0190);
        drop(reader);

        let (mut reader, slots) = login_retry(addr, "Ann", "secret", ver).await?;
        assert_eq!(names(&slots), ["Ann the Bold", "Bo", "", "", ""]);
        for (name, popup) in [
            ("ann THE bold", LoginPopup::CharacterExists),
            ("B0", LoginPopup::NameInvalid),
        ] {
            send(&mut reader, &ClientPacket::CreateCharacter(creation(name))).await?;
            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::PopupMessage { popup },
                "{name}"
            );
        }
        drop(reader);

        // Deleting needs a slot with a character in it; a typed password must be the account's.
        let (mut reader, _) = login_retry(addr, "Ann", "secret", ver).await?;
        let delete = |password: &str, index: u32| ClientPacket::DeleteCharacter {
            password: password.to_string(),
            index,
            client_ip: 0x7F00_0001,
        };
        for (password, index, reason) in [
            ("guess", 1, DeleteCharacterRefusal::PasswordInvalid),
            ("secret", 3, DeleteCharacterRefusal::CharacterNotFound),
        ] {
            send(&mut reader, &delete(password, index)).await?;
            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::CharacterDeleteRefused { reason }
            );
            match reader.read_packet().await? {
                ServerPacket::CharacterListUpdate { characters } => {
                    assert_eq!(names(&characters), ["Ann the Bold", "Bo", "", "", ""]);
                }
                other => return Err(format!("expected 0x86, got {other:?}")),
            }
        }
        // ClassicUO leaves the password field blank, which the logged-in session may do.
        send(&mut reader, &delete("", 1)).await?;
        match reader.read_packet().await? {
            ServerPacket::CharacterListUpdate { characters } => {
                assert_eq!(names(&characters), ["Ann the Bold", "", "", "", ""]);
            }
            other => return Err(format!("expected 0x86, got {other:?}")),
        }

        // The freed slot holds nobody now; the first character comes back dressed.
        send(
            &mut reader,
            &ClientPacket::LoginCharacter {
                name: "Bo".to_string(),
                client_flags: 0,
                slot: 1,
                client_ip: 0x7F00_0001,
            },
        )
        .await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PopupMessage {
                popup: LoginPopup::CharacterNotFound
            }
        );
        send(
            &mut reader,
            &ClientPacket::LoginCharacter {
                name: "Ann the Bold".to_string(),
                client_flags: 0,
                slot: 0,
                client_ip: 0x7F00_0001,
            },
        )
        .await?;
        let again = read_entry(&mut reader).await?;
        assert_eq!(again.serial, first);
        assert_eq!(again.worn, entry.worn);

        // A character in the world cannot be deleted.
        send(&mut reader, &delete("secret", 0)).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::CharacterDeleteRefused {
                reason: DeleteCharacterRefusal::BeingPlayed
            }
        );
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::CharacterListUpdate { .. }
        ));
        drop(reader);

        // The third refused request on one connection closes it.
        let (mut reader, _) = login_retry(addr, "Ann", "secret", ver).await?;
        for _ in 0..3 {
            send(&mut reader, &ClientPacket::CreateCharacter(creation("B0"))).await?;
            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::PopupMessage {
                    popup: LoginPopup::NameInvalid
                }
            );
        }
        assert!(
            reader.read_packet().await.is_err(),
            "the connection is closed"
        );
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// [`game_login`], retried while the shard still has the account's last session.
    async fn login_retry(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<(GameReader, Vec<CharacterSlot>), String> {
        let mut last = String::new();
        for _ in 0..40 {
            match game_login(addr, username, password, ver).await {
                Ok(done) => return Ok(done),
                Err(err) => last = err,
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(last)
    }

    /// The `0x80` and `0xA0` half of a login: returns the relay's port and `auth_id`.
    async fn relay_for(
        addr: SocketAddr,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<(u16, u32), String> {
        let (mut login_stream, reply) = account_login(addr, username, password, ver).await?;
        if !matches!(reply, ServerPacket::ServerList { .. }) {
            return Err(format!("expected 0xA8, got {reply:?}"));
        }
        let sel = encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 })
            .map_err(|e| e.to_string())?;
        login_stream
            .write_all(&sel)
            .await
            .map_err(|e| e.to_string())?;
        match read_raw_packet(&mut login_stream, ver).await?.1 {
            ServerPacket::PlayServerRelay { port, auth_id, .. } => Ok((port, auth_id)),
            other => Err(format!("expected 0x8C, got {other:?}")),
        }
    }

    /// Sends a `0x91` game login on a new connection and returns the first packet back.
    async fn game_login_reply(
        port: u16,
        auth_id: u32,
        username: &str,
        password: &str,
        ver: ClientVersion,
    ) -> Result<ServerPacket, String> {
        let stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            .await
            .map_err(|e| format!("game connect failed: {e}"))?;
        let mut init = auth_id.to_be_bytes().to_vec();
        init.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id,
                username: username.to_string(),
                password: password.to_string(),
            })
            .map_err(|e| e.to_string())?,
        );
        let mut reader = GameReader::new(stream, ver);
        reader
            .stream
            .write_all(&init)
            .await
            .map_err(|e| e.to_string())?;
        reader.read_packet().await
    }

    /// RFC-0012: a relay `auth_id` logs in only with the account and password of the `0x80`
    /// that earned it, and a connection already in the game cannot log in again.
    #[tokio::test]
    async fn a_relay_needs_the_login_password_and_a_connection_logs_in_once() -> Result<(), String>
    {
        let (dir, path) = temp_db("relay-bound")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let (port, auth_id) = relay_for(shard.local_addr, "Ann", "secret", ver).await?;
        let bad_password = ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::BadPassword,
        };
        assert_eq!(
            game_login_reply(port, auth_id, "Ann", "guess", ver).await?,
            bad_password,
            "the auth_id alone does not log in"
        );
        let (port, auth_id) = relay_for(shard.local_addr, "Ann", "secret", ver).await?;
        assert_eq!(
            game_login_reply(port, auth_id, "Bob", "secret", ver).await?,
            bad_password,
            "nor with another account's name"
        );

        let (mut ann, _, _) = login_again(shard.local_addr, "Ann", "secret", ver).await?;
        let again = encode_client_packet(&ClientPacket::AccountLogin {
            username: "Bob".to_string(),
            password: "other".to_string(),
            next_login_key: 0,
        })
        .map_err(|e| e.to_string())?;
        ann.stream
            .write_all(&again)
            .await
            .map_err(|e| e.to_string())?;
        let mut closed = false;
        for _ in 0..20 {
            if ann.read_packet().await.is_err() {
                closed = true;
                break;
            }
        }
        assert!(closed, "a second login on a game connection closes it");

        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// RFC-0012: after a few wrong passwords the account is refused for a while, even with the
    /// right one.
    #[tokio::test]
    async fn wrong_passwords_block_the_account_for_a_while() -> Result<(), String> {
        let (dir, path) = temp_db("login-limit")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let (_, reply) = account_login(shard.local_addr, "Ann", "secret", ver).await?;
        assert!(
            matches!(reply, ServerPacket::ServerList { .. }),
            "{reply:?}"
        );
        for _ in 0..login_guard::MAX_FAILURES {
            let (_, reply) = account_login(shard.local_addr, "Ann", "guess", ver).await?;
            assert_eq!(
                reply,
                ServerPacket::AccountLoginRejected {
                    reason: LoginRejectReason::BadPassword
                }
            );
        }
        let (_, reply) = account_login(shard.local_addr, "Ann", "secret", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::Blocked
            }
        );

        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// RFC-0012: with auto-creation off, only accounts made beforehand log in; an account made
    /// without a password takes the one its first login gives.
    #[tokio::test]
    async fn without_auto_create_only_known_accounts_log_in() -> Result<(), String> {
        let (dir, path) = temp_db("no-auto-create")?;
        WorldDb::open(&path)
            .and_then(|db| db.upsert_account("Bob", None).map(|_| ()))
            .map_err(|e| e.to_string())?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path.clone());
        cfg.auto_create_accounts = false;
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let (_, reply) = account_login(shard.local_addr, "Stranger", "pw", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::Invalid
            }
        );
        let (_, reply) = account_login(shard.local_addr, "Bob", "", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::Invalid
            },
            "a first password cannot be empty"
        );
        let (bob, _, _) = login_as(shard.local_addr, "Bob", "hunter2", ver).await?;
        drop(bob);
        let (_, reply) = account_login(shard.local_addr, "Bob", "other", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::BadPassword
            },
            "the first login set the password"
        );
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// notatree-cuo RFC-0002 §4: a test shard makes its seed accounts and their characters at
    /// boot, once; a boot that finds them keeps them, and the account keeps its password.
    #[tokio::test]
    async fn seed_accounts_and_characters_are_made_once_at_boot() -> Result<(), String> {
        let (dir, path) = temp_db("seed-accounts")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path.clone());
        cfg.auto_create_accounts = false;
        cfg.seed_accounts = vec![SeedAccount {
            name: "tester1".to_string(),
            password: "secret1".to_string(),
            characters: vec!["Tester One".to_string(), "Tester Two".to_string()],
        }];
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        for boot in 0..2 {
            let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
            let (_, characters) = game_login(shard.local_addr, "tester1", "secret1", ver).await?;
            let names: Vec<&str> = characters
                .iter()
                .map(|slot| slot.name.as_str())
                .filter(|name| !name.is_empty())
                .collect();
            assert_eq!(names, ["Tester One", "Tester Two"], "boot {boot}");
            shard.shutdown_and_wait().await;
            cfg.seed_accounts[0].password = "changed".to_string();
        }
        let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
        let (_, reply) = account_login(shard.local_addr, "tester1", "changed", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::BadPassword
            },
            "a seed never replaces the password of an account that exists"
        );
        shard.shutdown_and_wait().await;
        assert_eq!(
            seed_creations(&path)?,
            2,
            "each seed character was made once, and logged"
        );
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// A test shard stopped before its first tick still logs the commands that made its seed
    /// characters, so a replay from the boot checkpoint makes them again.
    #[tokio::test]
    async fn seed_characters_are_logged_by_an_immediate_shutdown() -> Result<(), String> {
        let (dir, path) = temp_db("seed-shutdown")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path.clone());
        cfg.tick_interval = Duration::from_secs(3600);
        cfg.seed_accounts = vec![SeedAccount {
            name: "tester1".to_string(),
            password: "secret1".to_string(),
            characters: vec!["Tester One".to_string()],
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        shard.shutdown_and_wait().await;
        assert_eq!(seed_creations(&path)?, 1);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Counts the character creations in the op-log of the database at `path`.
    fn seed_creations(path: &std::path::Path) -> Result<usize, String> {
        let db = WorldDb::open_read_only(path).map_err(|e| e.to_string())?;
        let commands = db.commands_after(0).map_err(|e| e.to_string())?;
        Ok(commands
            .iter()
            .filter(|logged| {
                matches!(logged.record.command, GameCommand::CreateCharacter { .. })
                    && logged.record.result.is_ok()
            })
            .count())
    }

    /// A seed account a client could not log in with stops the boot.
    #[tokio::test]
    async fn a_bad_seed_account_stops_the_boot() -> Result<(), String> {
        let (dir, path) = temp_db("bad-seed")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.seed_accounts = vec![SeedAccount {
            name: "tester".to_string(),
            password: "pw".to_string(),
            characters: Vec::new(),
        }];
        let err = spawn_shard(cfg.clone()).await.err().map(|e| e.to_string());
        assert_eq!(err.as_deref(), Some("seed accounts need a database path"));
        cfg.db_path = Some(path);
        cfg.seed_accounts[0].password = String::new();
        let err = spawn_shard(cfg.clone()).await.err().map(|e| e.kind());
        assert_eq!(err, Some(io::ErrorKind::InvalidInput));
        cfg.seed_accounts[0].password = "pw".to_string();
        cfg.seed_accounts[0].characters = vec!["A".to_string(); 6];
        let err = spawn_shard(cfg).await.err().map(|e| e.kind());
        assert_eq!(err, Some(io::ErrorKind::InvalidInput));
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// A shard that stopped without logging its players out finds them online at boot; nobody
    /// plays them, so they are logged out before the first tick.
    #[tokio::test]
    async fn characters_left_online_are_logged_out_at_boot() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (mut world, tick) =
            build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let ann = world
            .spawn_character(1, 0, "Ann", Facet::Felucca, DEFAULT_SPAWN_POS)
            .map_err(|e| e.to_string())?;
        world
            .set_character_online(ann, true)
            .map_err(|e| e.to_string())?;
        let (tx, _rx) = mpsc::channel(8);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        state.log_out_characters();
        assert_eq!(
            state.world.player_character(ann).map(|c| c.online),
            Some(false)
        );
        assert!(
            state
                .world
                .mobiles_in_range(Facet::Felucca, DEFAULT_SPAWN_POS, 5)
                .is_empty()
        );
        Ok(())
    }

    #[tokio::test]
    async fn multiplayer_aoi_broadcasts_movement_speech_and_disconnect_remove() -> Result<(), String>
    {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let (mut alice, alice_entry) = login_entry(shard.local_addr, "Alice", "pw", ver).await?;
        let alice_serial = alice_entry.serial;
        let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;

        // Each sees the other arrive with what they wear (RFC-0014).
        assert_eq!(
            bob_entry.others,
            vec![(alice_serial, alice_entry.worn.clone())]
        );
        let arrived = alice.read_packet().await?;
        assert_eq!(
            incoming_items(&arrived, bob_entry.serial),
            Some(bob_entry.worn.clone()),
            "Alice sees Bob arrive: {arrived:?}"
        );

        // Alice turns East -> Alice gets MoveAck, Bob gets MobileMoving(alice_serial).
        let mv = encode_client_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        alice
            .stream
            .write_all(&mv)
            .await
            .map_err(|e| e.to_string())?;

        assert_eq!(
            alice.read_packet().await?,
            ServerPacket::MoveAck {
                sequence: 0,
                notoriety: Notoriety::Innocent
            }
        );
        assert!(matches!(
            bob.read_packet().await?,
            ServerPacket::MobileMoving { serial, direction: Direction::East, .. }
            if serial == alice_serial
        ));

        // Alice speaks -> both Alice and Bob receive 0xAE UnicodeMessage.
        let speech = encode_client_packet(&ClientPacket::UnicodeSpeechRequest {
            speech_type: 0,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            keywords: Vec::new(),
            text: "Hello Bob!".to_string(),
        })
        .map_err(|e| e.to_string())?;
        alice
            .stream
            .write_all(&speech)
            .await
            .map_err(|e| e.to_string())?;

        assert!(matches!(
            alice.read_packet().await?,
            ServerPacket::UnicodeMessage { serial, ref text, .. }
            if serial == alice_serial && text == "Hello Bob!"
        ));
        assert!(matches!(
            bob.read_packet().await?,
            ServerPacket::UnicodeMessage { serial, ref text, .. }
            if serial == alice_serial && text == "Hello Bob!"
        ));

        // Alice disconnects -> Bob receives 0x1D RemoveEntity(alice_serial).
        drop(alice);
        assert_eq!(
            bob.read_packet().await?,
            ServerPacket::RemoveEntity {
                serial: alice_serial
            }
        );

        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// A guest who picks a character again gets a new mobile: players in view see the old one
    /// removed before the new one arrives (RFC-0014).
    #[tokio::test]
    async fn a_guest_logging_in_again_is_replaced_in_view() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut alice, _) = login_entry(shard.local_addr, "Alice", "pw", ver).await?;
        let (mut bob, first) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
        let arrived = alice.read_packet().await?;
        assert!(
            incoming_items(&arrived, first.serial).is_some(),
            "{arrived:?}"
        );

        send(
            &mut bob,
            &ClientPacket::LoginCharacter {
                name: "Bob".to_string(),
                client_flags: 0,
                slot: 0,
                client_ip: 0x7F00_0001,
            },
        )
        .await?;
        let second = read_entry(&mut bob).await?;
        assert_ne!(second.serial, first.serial);

        assert_eq!(
            alice.read_packet().await?,
            ServerPacket::RemoveEntity {
                serial: first.serial
            }
        );
        let arrived = alice.read_packet().await?;
        assert!(
            incoming_items(&arrived, second.serial).is_some(),
            "{arrived:?}"
        );

        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// A guest enters with a backpack, as a new account character does, and it opens. Without
    /// a database there was none, so every item, tool and craft was out of a guest's reach.
    #[tokio::test]
    async fn a_guest_enters_with_a_backpack_that_opens() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, gus) = login_entry(shard.local_addr, "Gus", "pw", ver).await?;
        let pack = gus.backpack.ok_or("a guest wears a backpack")?;
        assert!(gus.worn.contains(&(Layer::Backpack, 0x0E75, 0)));
        while maybe_packet(&mut reader).await?.is_some() {}
        send(
            &mut reader,
            &ClientPacket::DoubleClick {
                serial: pack,
                paperdoll: false,
            },
        )
        .await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::OpenContainer {
                serial: pack,
                gump: 0x3C,
                high_seas: ver.high_seas(),
            }
        );
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// A guest's mobile leaves with everything it wears and carries, whether it logs in again
    /// or goes, so no backpack is left in the world with nowhere to be; a horse it rode stays
    /// behind, unridden, where it left it.
    #[tokio::test]
    async fn a_guest_leaves_with_what_it_carries() -> Result<(), String> {
        let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
        let (tx, _rx) = mpsc::channel(4_096);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick,
            },
        );
        let session = SessionId(5);
        state
            .handle_login_character(session, "Gus".to_string(), 0)
            .await;
        let first = *state
            .session_to_serial
            .get(&session)
            .ok_or("the guest is in the world")?;
        let pack = state
            .worn_backpack(first)
            .ok_or("a guest wears a backpack")?;
        let ring = state
            .world
            .spawn_item("Ring", None, None)
            .map_err(|e| e.to_string())?;
        state
            .world
            .put_in_container(ring, pack)
            .map_err(|e| e.to_string())?;

        state
            .handle_login_character(session, "Gus".to_string(), 0)
            .await;
        let second = *state
            .session_to_serial
            .get(&session)
            .ok_or("the guest is back")?;
        assert_ne!(second, first);
        for gone in [first, pack, ring] {
            assert!(
                !state.world.contains(gone),
                "{gone} left with the first mobile"
            );
        }
        let pack = state
            .worn_backpack(second)
            .ok_or("the new mobile wears its own")?;

        let at = state
            .world
            .mobile_snapshot(second)
            .map_err(|e| e.to_string())?
            .pos;
        let horse = state
            .world
            .spawn_mobile("a horse", None, Facet::Felucca, at, Some(0x00C8))
            .map_err(|e| e.to_string())?;
        state
            .world
            .set_creature(
                horse,
                uo_ecsr::Creature {
                    home: at,
                    range: 5,
                    temper: Temper::Calm,
                    damage: None,
                },
            )
            .map_err(|e| e.to_string())?;
        state.world.tame(horse, second).map_err(|e| e.to_string())?;
        state
            .world
            .mount(second, horse)
            .map_err(|e| e.to_string())?;
        state.handle_disconnect(session).await;
        for gone in [second, pack] {
            assert!(!state.world.contains(gone), "{gone} left with the guest");
        }
        assert_eq!(state.world.ridden_by(horse), None);
        assert!(
            state
                .world
                .mobiles_in_range(Facet::Felucca, at, 0)
                .contains(&horse),
            "the horse stays where the guest left it"
        );
        Ok(())
    }

    /// Reads `reader`'s next packet if one arrives within a short wait.
    async fn maybe_packet(reader: &mut GameReader) -> Result<Option<ServerPacket>, String> {
        match tokio::time::timeout(Duration::from_millis(150), reader.read_packet()).await {
            Ok(packet) => packet.map(Some),
            Err(_) => Ok(None),
        }
    }

    #[tokio::test]
    async fn walking_out_of_view_and_back_removes_and_shows_both() -> Result<(), String> {
        // With accounts, characters come from the creation screen and wear what it chose.
        let (dir, path) = temp_db("view")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut alice_reader, alice) = login_entry(
            shard.local_addr,
            "Alice",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        // Bob plays a client older than 7.0.33.1, which reads item hues only when flagged.
        let (mut bob_reader, bob) =
            login_entry(shard.local_addr, "Bob", "pw", ClientVersion::CV_70300).await?;
        assert!(
            alice.worn.iter().any(|&(_, _, hue)| hue != 0),
            "something worn has a hue: {:?}",
            alice.worn
        );
        let arrived = alice_reader.read_packet().await?;
        assert_eq!(incoming_items(&arrived, bob.serial), Some(bob.worn.clone()));
        assert_eq!(bob.others, vec![(alice.serial, alice.worn.clone())]);

        // Alice walks East until Bob is out of her view: each is removed from the other's.
        let mut sequence = 0u8;
        let mut steps = 0;
        loop {
            if steps > 40 {
                return Err("Bob never left Alice's view".to_string());
            }
            let ack = send_move(&mut alice_reader, Direction::East, sequence).await?;
            if !matches!(ack, ServerPacket::MoveAck { .. }) {
                return Err(format!("expected 0x22, got {ack:?}"));
            }
            sequence += 1;
            steps += 1;
            match maybe_packet(&mut alice_reader).await? {
                None => {}
                Some(ServerPacket::RemoveEntity { serial }) if serial == bob.serial => break,
                Some(other) => return Err(format!("unexpected packet for Alice: {other:?}")),
            }
        }
        loop {
            match bob_reader.read_packet().await? {
                ServerPacket::MobileMoving { serial, .. } if serial == alice.serial => {}
                ServerPacket::RemoveEntity { serial } if serial == alice.serial => break,
                other => return Err(format!("unexpected packet for Bob: {other:?}")),
            }
        }

        // Alice turns back West (no step, still out of view), then steps into view again.
        for _ in 0..2 {
            let ack = send_move(&mut alice_reader, Direction::West, sequence).await?;
            if !matches!(ack, ServerPacket::MoveAck { .. }) {
                return Err(format!("expected 0x22, got {ack:?}"));
            }
            sequence += 1;
        }
        let back = alice_reader.read_packet().await?;
        assert_eq!(incoming_items(&back, bob.serial), Some(bob.worn.clone()));
        let back = bob_reader.read_packet().await?;
        assert_eq!(
            incoming_items(&back, alice.serial),
            Some(alice.worn.clone())
        );

        shard.shutdown_and_wait().await;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// RFC-0021: items the configuration places are shown on entry in the layout each client
    /// reads, leave a player's view as it walks away and come back as it returns.
    #[tokio::test]
    async fn items_on_the_ground_are_shown_on_entry_and_follow_the_view() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.tick_interval = Duration::from_millis(5);
        let (facet, spawn) = cfg.spawn;
        cfg.item_types = vec![ItemType {
            item_type: "GoldCoin".to_string(),
            name: "gold coin".to_string(),
            graphic: 0x0EED,
            hue: 0,
            weight: 0,
        }];
        let near = Point3D::new(spawn.x + 1, spawn.y + 1, spawn.z);
        let far = Point3D::new(spawn.x + 2, spawn.y, spawn.z);
        cfg.items = vec![
            ItemPlacement {
                item_type: "GoldCoin".to_string(),
                facet,
                at: near,
                amount: 1,
                hue: None,
            },
            ItemPlacement {
                item_type: "GoldCoin".to_string(),
                facet,
                at: far,
                amount: 50,
                hue: Some(0x0035),
            },
        ];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut alice_reader, alice) = login_entry(
            shard.local_addr,
            "Alice",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let shown = |entry: &Entry| -> Vec<(Point3D, u16, u16, u16, WorldItemLayout)> {
            let mut shown: Vec<_> = entry
                .ground
                .iter()
                .map(|(item, layout)| (item.pos, item.graphic, item.amount, item.hue, *layout))
                .collect();
            shown.sort_by_key(|(pos, ..)| (pos.x, pos.y));
            shown
        };
        assert_eq!(
            shown(&alice),
            vec![
                (near, 0x0EED, 1, 0, WorldItemLayout::HighSeas),
                (far, 0x0EED, 50, 0x0035, WorldItemLayout::HighSeas),
            ]
        );
        assert!(
            alice
                .ground
                .iter()
                .all(|(item, _)| item.flags == GroundItem::MOVABLE),
            "ground items are shown as movable, so the client lets them be taken"
        );
        let serial_at = |entry: &Entry, pos: Point3D| {
            entry
                .ground
                .iter()
                .find(|(item, _)| item.pos == pos)
                .map(|(item, _)| item.serial)
        };
        let (near_serial, far_serial) = (serial_at(&alice, near), serial_at(&alice, far));

        // Alice walks East: the near coin leaves her view first, then the far pile.
        let mut sequence = 0u8;
        let mut removed = Vec::new();
        while removed.len() < 2 {
            if sequence > 40 {
                return Err(format!("items never left Alice's view: {removed:?}"));
            }
            let ack = send_move(&mut alice_reader, Direction::East, sequence).await?;
            if !matches!(ack, ServerPacket::MoveAck { .. }) {
                return Err(format!("expected 0x22, got {ack:?}"));
            }
            sequence += 1;
            while let Some(packet) = maybe_packet(&mut alice_reader).await? {
                match packet {
                    ServerPacket::RemoveEntity { serial } => removed.push(Some(serial)),
                    other => return Err(format!("unexpected packet for Alice: {other:?}")),
                }
            }
        }
        assert_eq!(removed, vec![near_serial, far_serial]);

        // A turn back West shows nothing; the first step back brings the far pile into view.
        for _ in 0..2 {
            let ack = send_move(&mut alice_reader, Direction::West, sequence).await?;
            if !matches!(ack, ServerPacket::MoveAck { .. }) {
                return Err(format!("expected 0x22, got {ack:?}"));
            }
            sequence += 1;
        }
        match alice_reader.read_packet().await? {
            ServerPacket::WorldItem { item, .. } => {
                assert_eq!((Some(item.serial), item.amount), (far_serial, 50));
            }
            other => return Err(format!("expected the pile again, got {other:?}")),
        }

        // A client older than 7.0.0.0 is sent the same items as `0x1A`.
        let (_bob_reader, bob) = login_entry(
            shard.local_addr,
            "Bob",
            "pw",
            ClientVersion::new(6, 0, 5, 0),
        )
        .await?;
        assert_eq!(
            shown(&bob),
            vec![
                (near, 0x0EED, 1, 0, WorldItemLayout::Legacy),
                (far, 0x0EED, 50, 0x0035, WorldItemLayout::Legacy),
            ]
        );

        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn legacy_client_version_uses_3byte_b9_and_old_a9_format() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let legacy = ClientVersion::new(6, 0, 5, 0);

        let (_reader, serial) = login_player(shard.local_addr, "LegacyHero", legacy).await?;
        assert!(serial.is_mobile());

        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn strict_auth_mode_rejects_unknown_auth_id() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.dev_accept_any_auth = false;
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let mut stream = TcpStream::connect(shard.local_addr)
            .await
            .map_err(|e| e.to_string())?;
        let fake_auth = 0x1234_5678u32;
        let mut init = fake_auth.to_be_bytes().to_vec();
        init.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id: fake_auth,
                username: "Intruder".to_string(),
                password: "bad".to_string(),
            })
            .map_err(|e| e.to_string())?,
        );
        stream.write_all(&init).await.map_err(|e| e.to_string())?;

        let mut reader = GameReader::new(stream, ver);
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::BadComm
            }
        );

        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn empty_username_is_rejected_on_account_login() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let mut stream = TcpStream::connect(shard.local_addr)
            .await
            .map_err(|e| e.to_string())?;
        let mut init = encode_client_packet(&ClientPacket::SeedExtended {
            seed: 0x0A00_0001,
            version: ver,
        })
        .map_err(|e| e.to_string())?;
        init.extend(
            encode_client_packet(&ClientPacket::AccountLogin {
                username: String::new(),
                password: String::new(),
                next_login_key: 0,
            })
            .map_err(|e| e.to_string())?,
        );
        stream.write_all(&init).await.map_err(|e| e.to_string())?;

        let (_raw, pkt) = read_raw_packet(&mut stream, ver).await?;
        assert_eq!(
            pkt,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::Invalid
            }
        );

        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn move_sequence_wraps_255_to_1_and_reject_resets_to_zero() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;

        let (mut reader, _serial) = login_player(shard.local_addr, "Runner", ver).await?;

        // Send 256 valid moves: seq 0, 1, ..., 255 -> next expected wraps to 1 (skipping 0!).
        let mut expected = MoveSequence::INITIAL;
        for step in 0..257u16 {
            let dir = if step % 2 == 0 {
                Direction::East
            } else {
                Direction::West
            };
            let pkt = encode_client_packet(&ClientPacket::MoveRequest {
                direction: dir,
                running: false,
                sequence: expected.raw(),
                fastwalk_key: 0,
            })
            .map_err(|e| e.to_string())?;
            reader
                .stream
                .write_all(&pkt)
                .await
                .map_err(|e| e.to_string())?;

            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::MoveAck {
                    sequence: expected.raw(),
                    notoriety: Notoriety::Innocent
                }
            );
            expected = expected.next();
        }
        // After step 255 (seq 255) and step 256 (wrapped seq 1), next expected is 2.
        assert_eq!(expected.raw(), 2);

        // Sending out-of-order seq 0 triggers MoveReject and resets expected sequence back to 0.
        let bad = encode_client_packet(&ClientPacket::MoveRequest {
            direction: Direction::North,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        reader
            .stream
            .write_all(&bad)
            .await
            .map_err(|e| e.to_string())?;
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::MoveReject { sequence: 0, .. }
        ));

        // Next move at seq 0 succeeds immediately.
        reader
            .stream
            .write_all(&bad)
            .await
            .map_err(|e| e.to_string())?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::MoveAck {
                sequence: 0,
                notoriety: Notoriety::Innocent
            }
        );

        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn resync_request_redraws_the_player_and_restarts_the_sequence() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, serial) = login_player(shard.local_addr, "Lost", ver).await?;

        let step = |sequence| {
            encode_client_packet(&ClientPacket::MoveRequest {
                direction: Direction::East,
                running: false,
                sequence,
                fastwalk_key: 0,
            })
        };
        for sequence in [0, 1] {
            let pkt = step(sequence).map_err(|e| e.to_string())?;
            reader
                .stream
                .write_all(&pkt)
                .await
                .map_err(|e| e.to_string())?;
            assert!(matches!(
                reader.read_packet().await?,
                ServerPacket::MoveAck { sequence: s, .. } if s == sequence
            ));
        }

        // ClassicUO's 0x22: the client stops walking until it hears where it stands.
        reader
            .stream
            .write_all(&[0x22, 0x00, 0x00])
            .await
            .map_err(|e| e.to_string())?;
        match reader.read_packet().await? {
            ServerPacket::DrawGamePlayer { serial: s, pos, .. } => {
                assert_eq!(s, serial);
                // The first request turns the player east, the second steps.
                assert_eq!(
                    pos.x,
                    DEFAULT_SPAWN_POS.x + 1,
                    "0x20 carries where it stands now"
                );
            }
            other => return Err(format!("expected 0x20, got {other:?}")),
        }

        // Both sides start again at 0.
        let pkt = step(0).map_err(|e| e.to_string())?;
        reader
            .stream
            .write_all(&pkt)
            .await
            .map_err(|e| e.to_string())?;
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::MoveAck { sequence: 0, .. }
        ));

        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[test]
    fn auth_id_generator_avoids_reserved_sentinels() {
        assert!(!is_valid_auth_id(0x0000_0000));
        assert!(!is_valid_auth_id(0xFFFF_FFFF));
        assert!(!is_valid_auth_id(0xEF00_0001));
        assert!(!is_valid_auth_id(0xEFFF_FFFF));
        assert!(is_valid_auth_id(0x1234_5678));

        let (tx, _rx) = mpsc::channel(1);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world: EcsrWorld::new(),
                tick: 0,
            },
        );
        for _ in 0..10_000 {
            let id = state.next_auth_id();
            assert!(is_valid_auth_id(id));
            let issued = state.pending_auth.insert(
                id,
                PendingAuth {
                    username: String::new(),
                    client_version: ClientVersion::DEFAULT_CLASSIC_UO,
                    account: None,
                    digest: None,
                    issued: Instant::now(),
                },
            );
            assert!(issued.is_none(), "auth_id 0x{id:08X} handed out twice");
        }
    }

    /// A synthetic 64x64 Felucca facet: flat grass at Z 0, land tile 1 impassable at (11, 10).
    fn tiny_terrain() -> Result<Arc<ClientData>, String> {
        tiny_terrain_with(&[])
    }

    /// [`tiny_terrain`] with static tiles `(id < 32, flags, quality)` set in its tile data.
    fn tiny_terrain_with(statics: &[(usize, u64, u8)]) -> Result<Arc<ClientData>, String> {
        const W: usize = 64;
        const H: usize = 64;
        // tiledata.mul, 7.0.9.0+ layout: 512 land groups of 32 x 30 bytes, one item group.
        let mut tiledata = Vec::new();
        for group in 0..512 {
            tiledata.extend_from_slice(&[0; 4]);
            for tile in 0..32 {
                let flags: u64 = if group == 0 && tile == 1 { 0x40 } else { 0 };
                tiledata.extend_from_slice(&flags.to_le_bytes());
                tiledata.extend_from_slice(&[0; 22]);
            }
        }
        tiledata.extend_from_slice(&[0; 4]);
        let first_static = tiledata.len();
        tiledata.extend_from_slice(&[0; 32 * 41]);
        for &(id, flags, quality) in statics {
            let at = first_static + id * 41;
            tiledata[at..at + 8].copy_from_slice(&flags.to_le_bytes());
            tiledata[at + 9] = quality;
        }
        // map0.mul: column-major 196-byte blocks.
        let mut map = Vec::new();
        for bx in 0..W / 8 {
            for by in 0..H / 8 {
                map.extend_from_slice(&[0; 4]);
                for cy in 0..8 {
                    for cx in 0..8 {
                        let (x, y) = (bx * 8 + cx, by * 8 + cy);
                        let id: u16 = if (x, y) == (11, 10) { 1 } else { 3 };
                        map.extend_from_slice(&id.to_le_bytes());
                        map.push(0);
                    }
                }
            }
        }
        let mut staidx = Vec::new();
        for _ in 0..(W / 8) * (H / 8) {
            staidx.extend_from_slice(&u32::MAX.to_le_bytes());
            staidx.extend_from_slice(&[0; 8]);
        }
        let images = FacetImages {
            facet: Facet::Felucca,
            width: W as u16,
            height: H as u16,
            map,
            staidx,
            statics: Vec::new(),
        };
        ClientData::from_memory(&tiledata, vec![images])
            .map(Arc::new)
            .map_err(|e| e.to_string())
    }

    async fn send_move(
        reader: &mut GameReader,
        direction: Direction,
        sequence: u8,
    ) -> Result<ServerPacket, String> {
        let pkt = encode_client_packet(&ClientPacket::MoveRequest {
            direction,
            running: false,
            sequence,
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        reader
            .stream
            .write_all(&pkt)
            .await
            .map_err(|e| e.to_string())?;
        reader.read_packet().await
    }

    #[tokio::test]
    async fn terrain_blocks_impassable_steps_but_allows_turns() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.terrain = Some(tiny_terrain()?);
        cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, serial) = login_player(shard.local_addr, "Walker", ver).await?;

        // Turning east is always accepted (no translation, no terrain check).
        assert!(matches!(
            send_move(&mut reader, Direction::East, 0).await?,
            ServerPacket::MoveAck { sequence: 0, .. }
        ));
        // Stepping east into the impassable tile is rejected at the spawn (Z snapped to 0).
        match send_move(&mut reader, Direction::East, 1).await? {
            ServerPacket::MoveReject {
                sequence: 1, pos, ..
            } => {
                assert_eq!(pos, Point3D::new(10, 10, 0), "spawn Z snapped to terrain");
            }
            other => return Err(format!("expected 0x21, got {other:?}")),
        }
        // After the reject the client restarts at sequence 0: turn south, then step south.
        assert!(matches!(
            send_move(&mut reader, Direction::South, 0).await?,
            ServerPacket::MoveAck { sequence: 0, .. }
        ));
        assert!(matches!(
            send_move(&mut reader, Direction::South, 1).await?,
            ServerPacket::MoveAck { sequence: 1, .. }
        ));
        let _ = serial;
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// RFC-0019: a rule whose home tile has no place to stand spawns nothing, and the others
    /// are unaffected.
    #[test]
    fn a_creature_home_with_no_place_to_stand_spawns_nothing() -> Result<(), String> {
        let terrain = tiny_terrain()?;
        let rule = |x, y| CreatureSpawn {
            name: "a rabbit".to_string(),
            body: 0x00CD,
            hue: 0,
            temper: Temper::Calm,
            facet: Facet::Felucca,
            home: Point3D::new(x, y, 0),
            range: 2,
            count: 2,
            loot: Vec::new(),
            stats: None,
            poison: None,
        };
        let world = EcsrWorld::new();
        let (commands, more) =
            creatures::spawn_commands(&world, Some(&terrain), &[rule(11, 10), rule(20, 20)], 0);
        assert!(!more);
        assert_eq!(commands.len(), 2, "only the standable home spawns");
        for command in commands {
            let GameCommand::SpawnCreature { home, .. } = command else {
                return Err(format!("unexpected {command:?}"));
            };
            assert_eq!((home.x, home.y), (20, 20));
        }
        Ok(())
    }

    /// RFC-0019: creatures from the spawn rules are shown on entry and walk around their home
    /// on terrain, never onto an impassable tile.
    #[tokio::test]
    async fn creatures_appear_in_view_and_wander_around_the_blocked_tile() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.terrain = Some(tiny_terrain()?);
        cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
        cfg.tick_interval = Duration::from_millis(5);
        cfg.creatures = vec![CreatureSpawn {
            name: "a rabbit".to_string(),
            body: 0x00CD,
            hue: 0,
            temper: Temper::Calm,
            facet: Facet::Felucca,
            home: Point3D::new(12, 11, 0),
            range: 3,
            count: 3,
            loot: Vec::new(),
            stats: None,
            poison: None,
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entered) = login_entry(
            shard.local_addr,
            "Watcher",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let rabbits: BTreeSet<Serial> = entered.others.iter().map(|(serial, _)| *serial).collect();
        assert_eq!(rabbits.len(), 3, "the rabbits are in view on entry");

        let mut steps = 0;
        let mut moved = BTreeSet::new();
        while steps < 40 {
            match reader.read_packet().await? {
                ServerPacket::MobileMoving {
                    serial, body, pos, ..
                } => {
                    assert!(rabbits.contains(&serial), "only rabbits move: {serial}");
                    assert_eq!(body, 0x00CD);
                    assert_ne!(
                        (pos.x, pos.y),
                        (11, 10),
                        "{serial} stood on the blocked tile"
                    );
                    // Goals are within range 3; a shortest path between two of them may cut
                    // a tile or two past it.
                    assert!(
                        pos.chebyshev_distance(Point3D::new(12, 11, 0)) <= 5,
                        "{serial} wandered off to {pos:?}"
                    );
                    assert_eq!(pos.z, 0, "flat grass at Z 0");
                    moved.insert(serial);
                    steps += 1;
                }
                other => return Err(format!("unexpected packet: {other:?}")),
            }
        }
        assert!(moved.len() > 1, "more than one rabbit walked: {moved:?}");
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// RFC-0020: timid rabbits next to where a player enters run away from them, at a run,
    /// and the player sees them go.
    #[tokio::test]
    async fn timid_creatures_run_from_a_player_who_enters_near_them() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.terrain = Some(tiny_terrain()?);
        cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
        cfg.tick_interval = Duration::from_millis(5);
        cfg.creatures = vec![CreatureSpawn {
            name: "a rabbit".to_string(),
            body: 0x00CD,
            hue: 0,
            temper: Temper::Timid,
            facet: Facet::Felucca,
            home: Point3D::new(12, 12, 0),
            range: 1,
            count: 3,
            loot: Vec::new(),
            stats: None,
            poison: None,
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entered) = login_entry(
            shard.local_addr,
            "Watcher",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let me = Point3D::new(10, 10, 0);
        let rabbits: BTreeSet<Serial> = entered.others.iter().map(|(serial, _)| *serial).collect();
        assert_eq!(rabbits.len(), 3, "the rabbits are in view on entry");

        // Every rabbit runs until it is out of reach; the walk home comes only after a rest.
        let mut away = BTreeSet::new();
        let fled = tokio::time::timeout(Duration::from_secs(10), async {
            while away.len() < 3 {
                match reader.read_packet().await? {
                    ServerPacket::MobileMoving {
                        serial,
                        pos,
                        running,
                        ..
                    } => {
                        assert!(rabbits.contains(&serial), "only rabbits move: {serial}");
                        if !away.contains(&serial) {
                            assert!(running, "{serial} ran");
                        }
                        if pos.chebyshev_distance(me) > creatures::FLEE_RANGE {
                            away.insert(serial);
                        }
                    }
                    ServerPacket::RemoveEntity { serial } => {
                        assert!(rabbits.contains(&serial), "{serial} left view");
                        away.insert(serial);
                    }
                    other => return Err(format!("unexpected packet: {other:?}")),
                }
            }
            Ok::<(), String>(())
        })
        .await;
        fled.map_err(|_| "the rabbits never got away".to_string())??;
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn an_aggressive_creature_attacks_a_player_who_enters_near_it() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.tick_interval = Duration::from_millis(5);
        let (facet, spawn) = cfg.spawn;
        cfg.creatures = vec![CreatureSpawn {
            name: "a skeleton".to_string(),
            body: 50,
            hue: 0,
            temper: Temper::Aggressive,
            facet,
            home: Point3D::new(spawn.x + 4, spawn.y, spawn.z),
            range: 1,
            count: 1,
            loot: Vec::new(),
            stats: None,
            poison: None,
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entered) = login_entry(
            shard.local_addr,
            "Prey",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let [(skeleton, _)] = entered.others[..] else {
            return Err(format!("one skeleton in view: {:?}", entered.others));
        };

        // It closes in and swings until a blow lands on the player.
        let struck = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let ServerPacket::Damage { serial, .. } = reader.read_packet().await?
                    && serial == entered.serial
                {
                    return Ok::<(), String>(());
                }
            }
        })
        .await;
        struck.map_err(|_| format!("{skeleton} never struck the player"))??;
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// RFC-0029 §6: a creature whose rule names a poison poisons the player it strikes, and the
    /// player's bar turns green (value 2: regular poison is level 1).
    #[tokio::test]
    async fn a_venomous_creature_poisons_the_player_it_strikes() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.tick_interval = Duration::from_millis(5);
        let (facet, spawn) = cfg.spawn;
        cfg.creatures = vec![CreatureSpawn {
            name: "a giant spider".to_string(),
            body: 28,
            hue: 0,
            temper: Temper::Aggressive,
            facet,
            home: Point3D::new(spawn.x + 2, spawn.y, spawn.z),
            range: 1,
            count: 1,
            loot: Vec::new(),
            stats: None,
            poison: Some(1),
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entered) = login_entry(
            shard.local_addr,
            "Prey",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let poisoned = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let ServerPacket::Healthbar {
                    serial,
                    color,
                    value,
                } = reader.read_packet().await?
                    && serial == entered.serial
                    && color == HEALTHBAR_POISON
                    && value == 2
                {
                    return Ok::<(), String>(());
                }
            }
        })
        .await;
        poisoned.map_err(|_| "the spider never poisoned the player".to_string())??;
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// Reads `reader` until a system message with `text` arrives.
    async fn system_text(reader: &mut GameReader, text: &str) -> Result<(), String> {
        let found = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let ServerPacket::UnicodeMessage {
                    serial, text: got, ..
                } = reader.read_packet().await?
                    && serial == Serial::MINUS_ONE
                    && got == text
                {
                    return Ok::<(), String>(());
                }
            }
        })
        .await;
        found.map_err(|_| format!("no \"{text}\""))?
    }

    /// RFC-0027: attacking an innocent in Britain makes the attacker a criminal, gray to the
    /// victim; the victim shouts "guards", a guard appears on the attacker and kills it with
    /// one blow, then leaves.
    #[tokio::test]
    async fn guards_called_on_a_criminal_in_town_kill_it_and_leave() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.tick_interval = Duration::from_millis(5);
        cfg.guarded = GuardedArea::britain();
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut thief, thief_entry) = login_entry(shard.local_addr, "Thief", "pw", ver).await?;
        let (mut victim, victim_entry) = login_entry(shard.local_addr, "Victim", "pw", ver).await?;
        assert!(
            victim_entry
                .others
                .iter()
                .any(|(serial, _)| *serial == thief_entry.serial),
            "the victim sees the thief"
        );

        send(&mut thief, &ClientPacket::WarModeRequest { war_mode: true }).await?;
        send(
            &mut thief,
            &ClientPacket::AttackRequest {
                serial: victim_entry.serial,
            },
        )
        .await?;
        system_text(&mut thief, "You've committed a criminal act!!").await?;
        system_text(&mut thief, "Guards can now be called on you!").await?;

        // The victim sees the thief turn gray.
        let gray = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let ServerPacket::MobileMoving {
                    serial, notoriety, ..
                } = victim.read_packet().await?
                    && serial == thief_entry.serial
                    && notoriety == Notoriety::Criminal
                {
                    return Ok::<(), String>(());
                }
            }
        })
        .await;
        gray.map_err(|_| "the thief never turned gray".to_string())??;

        send(
            &mut victim,
            &ClientPacket::UnicodeSpeechRequest {
                speech_type: 0,
                hue: 0x03B2,
                font: 3,
                lang: "ENU".to_string(),
                keywords: vec![law::GUARDS_KEYWORD],
                text: "Guards!".to_string(),
            },
        )
        .await?;

        // A guard in plate appears and the thief falls; then the guard leaves.
        let mut guard = None;
        let watched = tokio::time::timeout(Duration::from_secs(20), async {
            let mut thief_fell = false;
            loop {
                match victim.read_packet().await? {
                    ServerPacket::MobileIncoming {
                        serial,
                        body,
                        items,
                        ..
                    } if serial != thief_entry.serial && guard.is_none() => {
                        assert_eq!(body, 0x0190, "a guard is a man");
                        assert!(
                            items.iter().any(|item| item.graphic == 0x143E),
                            "with a halberd"
                        );
                        guard = Some(serial);
                    }
                    ServerPacket::DeathAnimation { killed, .. } if killed == thief_entry.serial => {
                        assert!(guard.is_some(), "the guard came first");
                        thief_fell = true;
                    }
                    ServerPacket::RemoveEntity { serial } if Some(serial) == guard => {
                        assert!(thief_fell, "the guard leaves after its work");
                        return Ok::<(), String>(());
                    }
                    _ => {}
                }
            }
        })
        .await;
        watched.map_err(|_| format!("the guard never finished: {guard:?}"))??;
        system_text(&mut thief, "Guards can no longer be called on you.").await?;
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_slain_creature_leaves_its_loot_in_a_corpse_that_opens() -> Result<(), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.tick_interval = Duration::from_millis(5);
        let (facet, spawn) = cfg.spawn;
        cfg.creatures = vec![CreatureSpawn {
            name: "a rabbit".to_string(),
            body: 205,
            hue: 0,
            temper: Temper::Calm,
            facet,
            home: Point3D::new(spawn.x + 1, spawn.y, spawn.z),
            range: 0,
            count: 1,
            loot: vec![Loot {
                item_type: GOLD.to_string(),
                chance: 100,
                min: 7,
                max: 7,
            }],
            stats: None,
            poison: None,
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, hunter) = login_entry(shard.local_addr, "Hunter", "pw", ver).await?;
        let [(rabbit, _)] = hunter.others[..] else {
            return Err(format!("one rabbit in view: {:?}", hunter.others));
        };
        send(
            &mut reader,
            &ClientPacket::WarModeRequest { war_mode: true },
        )
        .await?;
        send(&mut reader, &ClientPacket::AttackRequest { serial: rabbit }).await?;

        // Blows land until the rabbit falls and leaves a corpse.
        let fell = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let ServerPacket::DeathAnimation { killed, corpse } =
                    reader.read_packet().await?
                    && killed == rabbit
                {
                    return Ok::<Serial, String>(corpse);
                }
            }
        })
        .await;
        let corpse = fell.map_err(|_| format!("{rabbit} never fell"))??;

        // Opened, the corpse shows the gold it was filled with.
        send(
            &mut reader,
            &ClientPacket::DoubleClick {
                serial: corpse,
                paperdoll: false,
            },
        )
        .await?;
        let contents = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let ServerPacket::ContainerContents { items, .. } = reader.read_packet().await? {
                    return Ok::<Vec<ContainedItem>, String>(items);
                }
            }
        })
        .await;
        let contents = contents.map_err(|_| "the corpse never opened".to_string())??;
        let [coins] = contents[..] else {
            return Err(format!("one stack of gold in the corpse: {contents:?}"));
        };
        assert_eq!(
            (coins.graphic, coins.amount, coins.container),
            (0x0EED, 7, corpse)
        );
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn world_is_loaded_and_saved_with_offline_characters() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-db-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        let _ = std::fs::remove_file(&path);

        // Seed the database with a world holding one ground item.
        let mut seed = EcsrWorld::new();
        let lantern = seed
            .spawn_item("Lantern", None, Some(0x0A25))
            .map_err(|e| e.to_string())?;
        seed.place_item_on_ground(lantern, Facet::Felucca, Point3D::new(1496, 1629, 10))
            .map_err(|e| e.to_string())?;
        WorldDb::open(&path)
            .and_then(|mut db| db.save_world(&seed.snapshot()))
            .map_err(|e| e.to_string())?;

        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path.clone());
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (_reader, player) = login_player(shard.local_addr, "Keeper", ver).await?;
        shard.shutdown_and_wait().await;

        let saved = WorldDb::open(&path)
            .and_then(|db| db.load_world())
            .map_err(|e| e.to_string())?
            .ok_or("a world must have been saved")?;
        let serials: Vec<Serial> = saved.entities.iter().map(|e| e.serial).collect();
        assert!(serials.contains(&lantern), "loaded world was saved back");
        let keeper = saved
            .entities
            .iter()
            .find(|e| e.serial == player)
            .ok_or("the account's character is saved")?;
        assert!(
            keeper.components.iter().any(|c| matches!(
                c,
                SnapshotComponent::PlayerCharacter(PlayerCharacter { online: false, .. })
            )),
            "it was saved logged out: {:?}",
            keeper.components
        );
        assert!(
            saved.cursors.next_mobile > player.raw(),
            "serial cursors advance"
        );

        let bad = ShardConfig {
            db_path: Some(dir.join("missing-dir").join("x").join("world.db")),
            ..ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        };
        assert!(
            spawn_shard(bad).await.is_err(),
            "a bad --db-path fails at boot"
        );
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[tokio::test]
    async fn wire_lift_0x07_and_drop_0x08_update_ground_items_for_observers() -> Result<(), String>
    {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let (facet, spawn) = cfg.spawn;
        cfg.item_types = vec![ItemType {
            item_type: "TestDeed".to_string(),
            name: "deed".to_string(),
            graphic: 0x14EF,
            hue: 0,
            weight: 1,
        }];
        let start_pos = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
        let drop_pos = Point3D::new(spawn.x + 2, spawn.y + 1, spawn.z);
        cfg.items = vec![ItemPlacement {
            item_type: "TestDeed".to_string(),
            facet,
            at: start_pos,
            amount: 1,
            hue: None,
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut alice_reader, alice) = login_entry(
            shard.local_addr,
            "Alice",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let (mut bob_reader, _bob) = login_entry(
            shard.local_addr,
            "Bob",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        // Drain Bob's initial `0x78` / `0x1D` or Alice arrival packets.
        while maybe_packet(&mut bob_reader).await?.is_some() {}
        while maybe_packet(&mut alice_reader).await?.is_some() {}

        let item_serial = alice
            .ground
            .iter()
            .find(|(g, _)| g.pos == start_pos)
            .map(|(g, _)| g.serial)
            .ok_or("deed on the ground at entry")?;

        // Alice lifts the deed via `0x07` (7 bytes).
        let mut lift = vec![0x07u8];
        lift.extend_from_slice(&item_serial.raw().to_be_bytes());
        lift.extend_from_slice(&1u16.to_be_bytes());
        alice_reader
            .stream
            .write_all(&lift)
            .await
            .map_err(|e| e.to_string())?;

        match bob_reader.read_packet().await? {
            ServerPacket::RemoveEntity { serial } => assert_eq!(serial, item_serial),
            other => return Err(format!("expected 0x1D removal on lift, got {other:?}")),
        }

        // Alice drops the deed at `drop_pos` via modern `0x08` (15 bytes with grid index).
        let mut drop_pkt = vec![0x08u8];
        drop_pkt.extend_from_slice(&item_serial.raw().to_be_bytes());
        drop_pkt.extend_from_slice(&drop_pos.x.to_be_bytes());
        drop_pkt.extend_from_slice(&drop_pos.y.to_be_bytes());
        drop_pkt.push(drop_pos.z as u8);
        drop_pkt.push(0); // grid index >= 6.0.1.7
        drop_pkt.extend_from_slice(&Serial::MINUS_ONE.raw().to_be_bytes());
        alice_reader
            .stream
            .write_all(&drop_pkt)
            .await
            .map_err(|e| e.to_string())?;

        match bob_reader.read_packet().await? {
            ServerPacket::WorldItem { item, .. } => {
                assert_eq!(item.serial, item_serial);
                assert_eq!(item.pos, drop_pos);
            }
            other => return Err(format!("expected 0xF3 WorldItem on drop, got {other:?}")),
        }

        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// A shard with a deed at each of `spots` (offsets from spawn), Alice logged in first and Bob
    /// second. Returns the deeds' serials in `spots` order, and Bob's serial with what Bob wears,
    /// as Alice saw it on arrival.
    async fn reach_shard(
        spots: &[(u16, u16)],
        db_path: Option<std::path::PathBuf>,
    ) -> Result<(ShardHandle, GameReader, GameReader, Vec<Serial>, BobWears), String> {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = db_path;
        let (facet, spawn) = cfg.spawn;
        cfg.item_types = vec![ItemType {
            item_type: "TestDeed".to_string(),
            name: "deed".to_string(),
            graphic: 0x14EF,
            hue: 0,
            weight: 1,
        }];
        let positions: Vec<Point3D> = spots
            .iter()
            .map(|(dx, dy)| Point3D::new(spawn.x + dx, spawn.y + dy, spawn.z))
            .collect();
        cfg.items = positions
            .iter()
            .map(|at| ItemPlacement {
                item_type: "TestDeed".to_string(),
                facet,
                at: *at,
                amount: 1,
                hue: None,
            })
            .collect();
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut alice_reader, alice) = login_entry(
            shard.local_addr,
            "Alice",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let (mut bob_reader, bob) = login_entry(
            shard.local_addr,
            "Bob",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        let mut bob_worn = (bob.serial, Vec::new());
        while let Some(packet) = maybe_packet(&mut alice_reader).await? {
            if let ServerPacket::MobileIncoming { serial, items, .. } = packet
                && serial == bob.serial
            {
                bob_worn.1 = items.iter().map(|item| (item.serial, item.layer)).collect();
            }
        }
        while maybe_packet(&mut bob_reader).await?.is_some() {}
        let deeds = positions
            .iter()
            .map(|at| {
                alice
                    .ground
                    .iter()
                    .find(|(g, _)| g.pos == *at)
                    .map(|(g, _)| g.serial)
                    .ok_or_else(|| format!("deed at {at:?} on the ground at entry"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((shard, alice_reader, bob_reader, deeds, bob_worn))
    }

    /// Bob's serial, and what Bob wears with its layer.
    type BobWears = (Serial, Vec<(Serial, Layer)>);

    fn worn_on(wears: &BobWears, layer: Layer) -> Result<Serial, String> {
        wears
            .1
            .iter()
            .find(|(_, on)| *on == layer)
            .map(|(serial, _)| *serial)
            .ok_or_else(|| format!("Bob wears something on {layer:?}: {wears:?}"))
    }

    /// `0x13` as ClassicUO sends it when the held item is dropped on a paperdoll.
    async fn send_equip(
        reader: &mut GameReader,
        item: Serial,
        layer: Layer,
        wearer: Serial,
    ) -> Result<(), String> {
        let mut equip = vec![0x13u8];
        equip.extend_from_slice(&item.raw().to_be_bytes());
        equip.push(layer.to_wire());
        equip.extend_from_slice(&wearer.raw().to_be_bytes());
        reader
            .stream
            .write_all(&equip)
            .await
            .map_err(|e| e.to_string())
    }

    /// `0x07` as ClassicUO sends it.
    async fn send_lift(reader: &mut GameReader, item: Serial) -> Result<(), String> {
        let mut lift = vec![0x07u8];
        lift.extend_from_slice(&item.raw().to_be_bytes());
        lift.extend_from_slice(&1u16.to_be_bytes());
        reader
            .stream
            .write_all(&lift)
            .await
            .map_err(|e| e.to_string())
    }

    /// `0x08` to the ground, with the grid byte of clients `>= 6.0.1.7`.
    async fn send_ground_drop(
        reader: &mut GameReader,
        item: Serial,
        at: Point3D,
    ) -> Result<(), String> {
        let mut drop_pkt = vec![0x08u8];
        drop_pkt.extend_from_slice(&item.raw().to_be_bytes());
        drop_pkt.extend_from_slice(&at.x.to_be_bytes());
        drop_pkt.extend_from_slice(&at.y.to_be_bytes());
        drop_pkt.push(at.z as u8);
        drop_pkt.push(0);
        drop_pkt.extend_from_slice(&Serial::MINUS_ONE.raw().to_be_bytes());
        reader
            .stream
            .write_all(&drop_pkt)
            .await
            .map_err(|e| e.to_string())
    }

    /// Every packet that arrives before the line goes quiet.
    async fn drain(reader: &mut GameReader) -> Result<Vec<ServerPacket>, String> {
        let mut packets = Vec::new();
        while let Some(packet) = maybe_packet(reader).await? {
            packets.push(packet);
        }
        Ok(packets)
    }

    /// Reads `reader` until a packet that `awaited` matches arrives (5 s at most), then drains
    /// what follows, so a slow tick on a busy machine is not taken for silence.
    async fn drain_through(
        reader: &mut GameReader,
        awaited: impl Fn(&ServerPacket) -> bool,
    ) -> Result<Vec<ServerPacket>, String> {
        let mut packets = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let packet = reader.read_packet().await?;
                let found = awaited(&packet);
                packets.push(packet);
                if found {
                    return Ok::<(), String>(());
                }
            }
        })
        .await
        .map_err(|_| format!("the awaited packet never came: {packets:?}"))??;
        packets.extend(drain(reader).await?);
        Ok(packets)
    }

    fn lift_rejects(packets: &[ServerPacket]) -> Vec<LiftRejectReason> {
        packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::LiftReject { reason } => Some(*reason),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn lifting_beyond_reach_is_refused_and_the_item_stays_put() -> Result<(), String> {
        let (shard, mut alice, mut bob, deeds, _) = reach_shard(&[(5, 0)], None).await?;

        send_lift(&mut alice, deeds[0]).await?;

        let to_alice = drain(&mut alice).await?;
        assert_eq!(lift_rejects(&to_alice), vec![LiftRejectReason::OutOfRange]);
        let to_bob = drain(&mut bob).await?;
        assert!(
            !to_bob
                .iter()
                .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == deeds[0])),
            "the deed must not vanish for Bob: {to_bob:?}"
        );
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_drop_beyond_reach_puts_the_item_back_and_frees_the_cursor() -> Result<(), String> {
        let (shard, mut alice, mut bob, deeds, _) = reach_shard(&[(1, 0)], None).await?;
        let (_, spawn) = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0))).spawn;
        let origin = Point3D::new(spawn.x + 1, spawn.y, spawn.z);

        send_lift(&mut alice, deeds[0]).await?;
        drain(&mut alice).await?;
        drain(&mut bob).await?;

        send_ground_drop(
            &mut alice,
            deeds[0],
            Point3D::new(spawn.x + 6, spawn.y, spawn.z),
        )
        .await?;
        let to_alice = drain(&mut alice).await?;
        assert_eq!(lift_rejects(&to_alice), vec![LiftRejectReason::OutOfRange]);
        for (who, packets) in [("Alice", &to_alice), ("Bob", &drain(&mut bob).await?)] {
            assert!(
                packets.iter().any(|p| matches!(
                    p,
                    ServerPacket::WorldItem { item, .. } if item.serial == deeds[0] && item.pos == origin
                )),
                "{who} sees the deed back where it was lifted: {packets:?}"
            );
        }

        // The cursor is free again: a second lift is accepted, not refused as "already holding".
        send_lift(&mut alice, deeds[0]).await?;
        assert!(lift_rejects(&drain(&mut alice).await?).is_empty());
        assert!(
            drain(&mut bob)
                .await?
                .iter()
                .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == deeds[0]))
        );
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_drop_within_reach_is_acknowledged_with_0x29() -> Result<(), String> {
        let (shard, mut alice, _bob, deeds, _) = reach_shard(&[(1, 0)], None).await?;
        let (_, spawn) = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0))).spawn;

        send_lift(&mut alice, deeds[0]).await?;
        drain(&mut alice).await?;
        send_ground_drop(
            &mut alice,
            deeds[0],
            Point3D::new(spawn.x, spawn.y + 2, spawn.z),
        )
        .await?;
        let to_alice = drain(&mut alice).await?;
        assert!(lift_rejects(&to_alice).is_empty(), "{to_alice:?}");
        assert!(
            to_alice.iter().any(|p| matches!(p, ServerPacket::DropAck)),
            "ClassicUO waits for 0x29 after a drop: {to_alice:?}"
        );
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// The agent's `dropground` names container `0` for the ground, which RunUO also takes.
    #[tokio::test]
    async fn a_drop_on_serial_zero_lands_on_the_ground() -> Result<(), String> {
        let (shard, mut alice, mut bob, deeds, _) = reach_shard(&[(1, 0)], None).await?;
        let (_, spawn) = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0))).spawn;
        let to = Point3D::new(spawn.x, spawn.y + 1, spawn.z);

        send_lift(&mut alice, deeds[0]).await?;
        drain(&mut alice).await?;
        drain(&mut bob).await?;
        let mut drop_pkt = vec![0x08u8];
        drop_pkt.extend_from_slice(&deeds[0].raw().to_be_bytes());
        drop_pkt.extend_from_slice(&to.x.to_be_bytes());
        drop_pkt.extend_from_slice(&to.y.to_be_bytes());
        drop_pkt.push(to.z as u8);
        drop_pkt.push(0);
        drop_pkt.extend_from_slice(&0u32.to_be_bytes());
        alice
            .stream
            .write_all(&drop_pkt)
            .await
            .map_err(|e| e.to_string())?;

        let to_alice = drain(&mut alice).await?;
        assert!(lift_rejects(&to_alice).is_empty(), "{to_alice:?}");
        assert!(to_alice.iter().any(|p| matches!(p, ServerPacket::DropAck)));
        let to_bob = drain(&mut bob).await?;
        assert!(
            to_bob.iter().any(|p| matches!(
                p,
                ServerPacket::WorldItem { item, .. } if item.serial == deeds[0] && item.pos == to
            )),
            "Bob sees the deed where it was dropped: {to_bob:?}"
        );
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_second_lift_while_holding_is_refused() -> Result<(), String> {
        let (shard, mut alice, _bob, deeds, _) = reach_shard(&[(1, 0), (0, 1)], None).await?;

        send_lift(&mut alice, deeds[0]).await?;
        assert!(lift_rejects(&drain(&mut alice).await?).is_empty());
        send_lift(&mut alice, deeds[1]).await?;
        assert_eq!(
            lift_rejects(&drain(&mut alice).await?),
            vec![LiftRejectReason::AlreadyHolding]
        );
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn another_players_clothes_cannot_be_lifted() -> Result<(), String> {
        // With accounts, characters come from the creation screen dressed.
        let (dir, path) = temp_db("clothes")?;
        let (shard, mut alice, mut bob, _, bob_worn) = reach_shard(&[], Some(path)).await?;
        let shirt = worn_on(&bob_worn, Layer::Shirt)?;

        send_lift(&mut alice, shirt).await?;

        assert_eq!(
            lift_rejects(&drain(&mut alice).await?),
            vec![LiftRejectReason::NotYours]
        );
        let to_bob = drain(&mut bob).await?;
        assert!(
            !to_bob
                .iter()
                .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == shirt)),
            "Bob keeps his clothes: {to_bob:?}"
        );
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[tokio::test]
    async fn a_lifted_shirt_is_worn_again_with_0x13() -> Result<(), String> {
        let (dir, path) = temp_db("wear")?;
        let (shard, mut alice, mut bob, _, bob_wears) = reach_shard(&[], Some(path)).await?;
        let shirt = worn_on(&bob_wears, Layer::Shirt)?;

        send_lift(&mut bob, shirt).await?;
        assert!(lift_rejects(&drain(&mut bob).await?).is_empty());
        // Alice hears of it on the next tick, which a busy CI runner can run late.
        let came_off = |p: &ServerPacket| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == shirt);
        assert!(
            drain_through(&mut alice, came_off)
                .await?
                .iter()
                .any(came_off),
            "Alice sees the shirt come off"
        );

        send_equip(&mut bob, shirt, Layer::Shirt, bob_wears.0).await?;
        // A busy CI runner can tick late; an empty drain was taken for "no 0x29".
        let to_bob = drain_through(&mut bob, |p| matches!(p, ServerPacket::DropAck)).await?;
        assert!(lift_rejects(&to_bob).is_empty(), "{to_bob:?}");
        assert!(
            to_bob.iter().any(|p| matches!(p, ServerPacket::DropAck)),
            "ClassicUO lets go of the item on 0x29: {to_bob:?}"
        );
        assert!(
            to_bob.iter().any(
                |p| matches!(p, ServerPacket::MobileStatus { serial, .. } if *serial == bob_wears.0)
            ),
            "Bob's status bar is refreshed for the armor he now wears: {to_bob:?}"
        );
        let worn_again = |p: &ServerPacket| {
            matches!(
                p,
                ServerPacket::WornItem { serial, layer: Layer::Shirt, mobile, .. }
                    if *serial == shirt && *mobile == bob_wears.0
            )
        };
        let to_alice = drain_through(&mut alice, worn_again).await?;
        for (who, packets) in [("Bob", &to_bob), ("Alice", &to_alice)] {
            assert!(
                packets.iter().any(|p| matches!(
                    p,
                    ServerPacket::WornItem { serial, layer: Layer::Shirt, mobile, .. }
                        if *serial == shirt && *mobile == bob_wears.0
                )),
                "{who} sees the shirt worn again: {packets:?}"
            );
        }
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[tokio::test]
    async fn a_refused_equip_puts_the_item_back_on() -> Result<(), String> {
        let (dir, path) = temp_db("wear-refused")?;
        let (shard, mut alice, mut bob, _, bob_wears) = reach_shard(&[], Some(path)).await?;
        let shirt = worn_on(&bob_wears, Layer::Shirt)?;

        // The pants layer is taken, a shirt is no hair, and Alice is not Bob's to dress.
        for (layer, wearer, reason) in [
            (Layer::Pants, bob_wears.0, LiftRejectReason::CannotLift),
            (Layer::Hair, bob_wears.0, LiftRejectReason::CannotLift),
            (
                Layer::Shirt,
                Serial::new(0x4000_0000),
                LiftRejectReason::NotYours,
            ),
        ] {
            send_lift(&mut bob, shirt).await?;
            assert!(lift_rejects(&drain(&mut bob).await?).is_empty());
            drain(&mut alice).await?;

            send_equip(&mut bob, shirt, layer, wearer).await?;
            let to_bob =
                drain_through(&mut bob, |p| matches!(p, ServerPacket::LiftReject { .. })).await?;
            assert_eq!(lift_rejects(&to_bob), vec![reason], "{layer:?}");
            drain_through(&mut alice, |p| {
                matches!(
                    p,
                    ServerPacket::WornItem { serial, layer: Layer::Shirt, .. } if *serial == shirt
                )
            })
            .await
            .map_err(|e| format!("Alice sees the shirt back on Bob after {layer:?}: {e}"))?;
        }
        shard.shutdown_and_wait().await;
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// With tile data loaded, the item must be wearable on the layer the client names.
    #[tokio::test]
    async fn tile_data_decides_what_can_be_worn_where() -> Result<(), String> {
        const SHIRT_TILE: u16 = 5;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.terrain = Some(tiny_terrain_with(&[(
            usize::from(SHIRT_TILE),
            TileFlags::WEARABLE.bits(),
            Layer::Shirt.to_wire(),
        )])?);
        cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
        cfg.item_types = vec![
            ItemType {
                item_type: "TestShirt".to_string(),
                name: "shirt".to_string(),
                graphic: SHIRT_TILE,
                hue: 0,
                weight: 1,
            },
            ItemType {
                item_type: "TestDeed".to_string(),
                name: "deed".to_string(),
                graphic: 0x14EF,
                hue: 0,
                weight: 1,
            },
        ];
        let (shirt_at, deed_at) = (Point3D::new(10, 11, 0), Point3D::new(9, 10, 0));
        cfg.items = [("TestShirt", shirt_at), ("TestDeed", deed_at)]
            .into_iter()
            .map(|(item_type, at)| ItemPlacement {
                item_type: item_type.to_string(),
                facet: Facet::Felucca,
                at,
                amount: 1,
                hue: None,
            })
            .collect();
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, entry) = login_entry(
            shard.local_addr,
            "Tailor",
            "pw",
            ClientVersion::DEFAULT_CLASSIC_UO,
        )
        .await?;
        drain(&mut reader).await?;
        let on_ground = |at: Point3D| {
            entry
                .ground
                .iter()
                .find(|(g, _)| g.pos == at)
                .map(|(g, _)| g.serial)
                .ok_or_else(|| format!("an item at {at:?} on the ground at entry"))
        };
        let (shirt, deed) = (on_ground(shirt_at)?, on_ground(deed_at)?);

        for (item, layer, refused) in [
            (shirt, Layer::Helm, true),
            (deed, Layer::Shirt, true),
            (shirt, Layer::Shirt, false),
        ] {
            send_lift(&mut reader, item).await?;
            assert!(lift_rejects(&drain(&mut reader).await?).is_empty());
            send_equip(&mut reader, item, layer, entry.serial).await?;
            let packets = drain_through(&mut reader, |p| {
                matches!(p, ServerPacket::DropAck | ServerPacket::LiftReject { .. })
            })
            .await?;
            let worn = packets
                .iter()
                .any(|p| matches!(p, ServerPacket::WornItem { serial, .. } if *serial == item));
            if refused {
                assert_eq!(lift_rejects(&packets), vec![LiftRejectReason::CannotLift]);
                assert!(!worn, "{item:?} on {layer:?}: {packets:?}");
            } else {
                assert!(lift_rejects(&packets).is_empty(), "{packets:?}");
                assert!(worn, "the shirt is worn: {packets:?}");
            }
        }
        shard.shutdown_and_wait().await;
        Ok(())
    }

    /// Lifts `item` with a `0x07` and drops it with an `0x08` on `target` at `(x, y)`.
    async fn lift_and_drop(
        reader: &mut GameReader,
        ver: ClientVersion,
        item: Serial,
        target: Serial,
        spot: (u16, u16),
    ) -> Result<(), String> {
        lift_part_and_drop(reader, ver, item, 1, target, spot).await
    }

    /// `0x07` for `amount` units of `item`, then `0x08` onto `target` at `(x, y)`.
    async fn lift_part_and_drop(
        reader: &mut GameReader,
        ver: ClientVersion,
        item: Serial,
        amount: u16,
        target: Serial,
        (x, y): (u16, u16),
    ) -> Result<(), String> {
        let mut bytes = vec![0x07u8];
        bytes.extend_from_slice(&item.raw().to_be_bytes());
        bytes.extend_from_slice(&amount.to_be_bytes());
        bytes.push(0x08);
        bytes.extend_from_slice(&item.raw().to_be_bytes());
        bytes.extend_from_slice(&x.to_be_bytes());
        bytes.extend_from_slice(&y.to_be_bytes());
        bytes.push(0);
        if ver.container_grid_lines() {
            bytes.push(0);
        }
        bytes.extend_from_slice(&target.raw().to_be_bytes());
        reader
            .stream
            .write_all(&bytes)
            .await
            .map_err(|e| e.to_string())
    }

    /// The `0x25` a drop into a container sends, skipping the `0x1D` a lift off the ground
    /// sends and the `0x11` a change in carried weight sends, and reading up to the `0x29` that
    /// acknowledges the drop.
    async fn next_container_item(reader: &mut GameReader) -> Result<ContainedItem, String> {
        let mut shown = None;
        loop {
            match reader.read_packet().await? {
                ServerPacket::ContainerItem { item, .. } => shown = Some(item),
                ServerPacket::RemoveEntity { .. } | ServerPacket::MobileStatus { .. } => {}
                ServerPacket::DropAck => return shown.ok_or("0x29 before any 0x25".to_string()),
                other => return Err(format!("expected 0x25 and 0x29, got {other:?}")),
            }
        }
    }

    /// RFC-0025 §1: lifting part of a gold pile leaves the rest on the ground under a new
    /// serial, and gold dropped on the player joins the gold already in its backpack.
    #[tokio::test]
    async fn gold_splits_on_a_partial_lift_and_joins_the_gold_in_the_backpack() -> Result<(), String>
    {
        let (dir, path) = temp_db("gold-stacks")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let (facet, spawn) = cfg.spawn;
        cfg.item_types = vec![ItemType {
            item_type: "GoldCoin".to_string(),
            name: "gold coin".to_string(),
            graphic: 0x0EED,
            hue: 0,
            weight: 0,
        }];
        let at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
        cfg.items = vec![ItemPlacement {
            item_type: "GoldCoin".to_string(),
            facet,
            at,
            amount: 50,
            hue: None,
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let pack = ann.backpack.ok_or("a new character wears a backpack")?;
        let pile = ann
            .ground
            .iter()
            .find(|(item, _)| item.pos == at)
            .map(|(item, _)| item.serial)
            .ok_or("the gold lies at the player's feet")?;
        while maybe_packet(&mut reader).await?.is_some() {}
        send(
            &mut reader,
            &ClientPacket::DoubleClick {
                serial: pack,
                paperdoll: false,
            },
        )
        .await?;
        drain(&mut reader).await?;

        // 20 of 50 go to the cursor and then the backpack; 30 stay on the ground.
        lift_part_and_drop(&mut reader, ver, pile, 20, ann.serial, (0xFFFF, 0xFFFF)).await?;
        let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
        let rest = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::WorldItem { item, .. } if item.pos == at => Some(*item),
                _ => None,
            })
            .ok_or_else(|| format!("the rest is shown on the ground: {packets:?}"))?;
        assert_ne!(
            rest.serial, pile,
            "the cursor keeps the serial it asked for"
        );
        assert_eq!(rest.amount, 30);
        let in_pack = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::ContainerItem { item, .. } => Some(*item),
                _ => None,
            })
            .ok_or_else(|| format!("the gold is shown in the backpack: {packets:?}"))?;
        assert_eq!(
            (in_pack.serial, in_pack.amount, in_pack.container),
            (pile, 20, pack)
        );
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 20
            )),
            "the status bar counts the 20 coins: {packets:?}"
        );

        // 5 more, dropped on the player, join those 20 instead of lying beside them. The 5 keep
        // the serial of the 30 they were lifted from; the 25 left get a new one.
        lift_part_and_drop(
            &mut reader,
            ver,
            rest.serial,
            5,
            ann.serial,
            (0xFFFF, 0xFFFF),
        )
        .await?;
        let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::WorldItem { item, .. } if item.pos == at && item.amount == 25
            )),
            "25 stay on the ground: {packets:?}"
        );
        let joined = packets
            .iter()
            .filter_map(|p| match p {
                ServerPacket::ContainerItem { item, .. } => Some(*item),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            joined
                .iter()
                .map(|i| (i.serial, i.amount))
                .collect::<Vec<_>>(),
            vec![(pile, 25)]
        );
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::RemoveEntity { serial } if *serial == rest.serial
            )),
            "the 5 coins that joined are gone: {packets:?}"
        );
        assert!(lift_rejects(&packets).is_empty(), "{packets:?}");
        shard.shutdown_and_wait().await;
        drop(dir);
        Ok(())
    }

    /// What a player carries shows on its status bar; carrying more than its strength allows
    /// makes each step cost stamina, and a backpack takes at most 550 stones (RFC-0025 §2).
    #[tokio::test]
    async fn weight_shows_tires_walkers_and_fills_backpacks() -> Result<(), String> {
        let (dir, path) = temp_db("weight")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let (facet, spawn) = cfg.spawn;
        let heavy = |item_type: &str, graphic, weight| ItemType {
            item_type: item_type.to_string(),
            name: item_type.to_lowercase(),
            graphic,
            hue: 0,
            weight,
        };
        cfg.item_types = vec![heavy("Anvil", 0x0FAF, 200), heavy("Boulder", 0x1363, 400)];
        let anvil_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
        let boulder_at = Point3D::new(spawn.x, spawn.y + 1, spawn.z);
        let place = |item_type: &str, at| ItemPlacement {
            item_type: item_type.to_string(),
            facet,
            at,
            amount: 1,
            hue: None,
        };
        cfg.items = vec![place("Anvil", anvil_at), place("Boulder", boulder_at)];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let on_ground = |at| {
            ann.ground
                .iter()
                .find(|(item, _)| item.pos == at)
                .map(|(item, _)| item.serial)
        };
        let anvil = on_ground(anvil_at).ok_or("the anvil lies by the player")?;
        let boulder = on_ground(boulder_at).ok_or("the boulder lies by the player")?;
        while maybe_packet(&mut reader).await?.is_some() {}

        // The anvil goes in the backpack, and the status bar weighs it.
        lift_part_and_drop(&mut reader, ver, anvil, 1, ann.serial, (0xFFFF, 0xFFFF)).await?;
        let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
        let details = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::MobileStatus {
                    details: Some(d), ..
                } => Some(*d),
                _ => None,
            })
            .ok_or_else(|| format!("the status bar is sent again: {packets:?}"))?;
        assert!(details.weight >= 14 + 200, "{details:?}");
        assert!(details.weight > details.weight_max + 4, "{details:?}");

        // Two steps east: whichever is a step and not a turn costs stamina.
        for sequence in 0..2 {
            send(
                &mut reader,
                &ClientPacket::MoveRequest {
                    direction: Direction::East,
                    running: false,
                    sequence,
                    fastwalk_key: 0,
                },
            )
            .await?;
        }
        let packets = drain(&mut reader).await?;
        let stamina = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::UpdateStamina { stam, stam_max, .. } => Some((*stam, *stam_max)),
                _ => None,
            })
            .ok_or_else(|| format!("an overloaded step costs stamina: {packets:?}"))?;
        assert!(stamina.0 < stamina.1, "{stamina:?}");

        // 200 and 400 stones are more than a backpack holds: the boulder goes back to the ground.
        lift_part_and_drop(&mut reader, ver, boulder, 1, ann.serial, (0xFFFF, 0xFFFF)).await?;
        let packets = drain(&mut reader).await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::UnicodeMessage { text, .. } if text == CONTAINER_TOO_HEAVY
            )),
            "{packets:?}"
        );
        assert!(
            !packets.iter().any(|p| matches!(
                p,
                ServerPacket::ContainerItem { item, .. } if item.serial == boulder
            )),
            "{packets:?}"
        );
        shard.shutdown_and_wait().await;
        drop(dir);
        Ok(())
    }

    /// Says `text` as the player.
    async fn say(reader: &mut GameReader, text: &str) -> Result<(), String> {
        send(
            reader,
            &ClientPacket::UnicodeSpeechRequest {
                speech_type: 0,
                hue: 0x03B2,
                font: 3,
                lang: "ENU".to_string(),
                keywords: Vec::new(),
                text: text.to_string(),
            },
        )
        .await
    }

    /// A banker stands at its post dressed, cannot be attacked, opens the bank box of a player
    /// who says "bank" near it and tells the gold in it on "balance"; the box closes, and its
    /// gold is out of reach, once the player walks away (RFC-0025 §3, RFC-0026).
    /// The box of the window a `0x6F` opened for its reader, and the partner's box.
    fn trade_boxes(packets: &[ServerPacket]) -> Option<(Serial, Serial)> {
        packets.iter().find_map(|p| match p {
            ServerPacket::TradeOpen { mine, theirs, .. } => Some((*mine, *theirs)),
            _ => None,
        })
    }

    /// RFC-0030 §1: gold dropped on another player opens a secure trade; what each puts in
    /// its box shows in both windows, clears both accept boxes, and changes hands only once
    /// both accepted. A cancelled trade leaves an offer in its owner's backpack.
    #[tokio::test]
    async fn two_players_swap_gold_through_a_secure_trade() -> Result<(), String> {
        let (dir, path) = temp_db("trade")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let (facet, spawn) = cfg.spawn;
        cfg.item_types = vec![gold_coin()];
        let pile = |x, amount| ItemPlacement {
            item_type: GOLD.to_string(),
            facet,
            at: Point3D::new(x, spawn.y, spawn.z),
            amount,
            hue: None,
        };
        cfg.items = vec![pile(spawn.x + 1, 30), pile(spawn.x - 1, 20)];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        // Bob first: a client learns its own backpack before anyone else is in view.
        let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
        let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let pile_at = |entry: &Entry, x| {
            entry
                .ground
                .iter()
                .find(|(item, _)| item.pos.x == x)
                .map(|(item, _)| item.serial)
                .ok_or("a pile lies beside the spawn")
        };
        let thirty = pile_at(&ann_entry, spawn.x + 1)?;
        let twenty = pile_at(&bob_entry, spawn.x - 1)?;
        let bob_pack = bob_entry
            .backpack
            .ok_or_else(|| format!("Bob wears a backpack: {:?}", bob_entry.worn))?;
        while maybe_packet(&mut ann).await?.is_some() {}
        while maybe_packet(&mut bob).await?.is_some() {}

        // Ann drops her thirty coins on Bob: a trade opens for both, with her offer in it.
        lift_part_and_drop(&mut ann, ver, thirty, 30, bob_entry.serial, (30, 30)).await?;
        let packets = drain_through(&mut ann, |p| matches!(p, ServerPacket::DropAck)).await?;
        let (ann_box, bob_box) =
            trade_boxes(&packets).ok_or_else(|| format!("Ann's window opens: {packets:?}"))?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::ContainerItem { item, .. }
                    if item.serial == thirty && item.container == ann_box && item.amount == 30
            )),
            "the gold lies in Ann's box: {packets:?}"
        );
        let packets = drain_through(
            &mut bob,
            |p| matches!(p, ServerPacket::ContainerItem { item, .. } if item.serial == thirty),
        )
        .await?;
        assert_eq!(
            trade_boxes(&packets),
            Some((bob_box, ann_box)),
            "{packets:?}"
        );
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::TradeOpen { partner, name, .. }
                    if *partner == ann_entry.serial && name == "Ann"
            )),
            "{packets:?}"
        );

        // Bob cannot take Ann's gold out of her box.
        lift_part_and_drop(&mut bob, ver, thirty, 30, bob_pack, (50, 50)).await?;
        let packets =
            drain_through(&mut bob, |p| matches!(p, ServerPacket::LiftReject { .. })).await?;
        assert_eq!(lift_rejects(&packets), vec![LiftRejectReason::NotYours]);

        // Ann accepts; Bob's offer clears her box before he accepts too.
        let accept = |container, yes| ClientPacket::SecureTrade {
            container,
            action: TradeAction::Accept(yes),
        };
        send(&mut ann, &accept(ann_box, true)).await?;
        let packets = drain_through(&mut bob, |p| {
            matches!(
                p,
                ServerPacket::TradeChecks {
                    mine: false,
                    theirs: true,
                    ..
                }
            )
        })
        .await?;
        assert!(!packets.is_empty());
        lift_part_and_drop(&mut bob, ver, twenty, 20, bob_box, (10, 10)).await?;
        let packets = drain_through(&mut ann, |p| {
            matches!(
                p,
                ServerPacket::TradeChecks {
                    mine: false,
                    theirs: false,
                    ..
                }
            )
        })
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::ContainerItem { item, .. }
                    if item.serial == twenty && item.container == bob_box && item.amount == 20
            )),
            "Ann sees Bob's offer in his box: {packets:?}"
        );
        while maybe_packet(&mut bob).await?.is_some() {}
        send(&mut ann, &accept(ann_box, true)).await?;
        send(&mut bob, &accept(bob_box, true)).await?;
        let packets = drain_through(
            &mut ann,
            |p| matches!(p, ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 20),
        )
        .await?;
        assert!(
            packets.iter().any(
                |p| matches!(p, ServerPacket::TradeClose { container } if *container == ann_box)
            ),
            "the window closes: {packets:?}"
        );
        let packets = drain_through(
            &mut bob,
            |p| matches!(p, ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 30),
        )
        .await?;
        assert!(
            packets
                .iter()
                .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == ann_box)),
            "{packets:?}"
        );

        // A second trade, cancelled: Bob's thirty coins stay in his backpack.
        lift_part_and_drop(&mut bob, ver, thirty, 30, ann_entry.serial, (0, 0)).await?;
        let packets = drain_through(&mut bob, |p| matches!(p, ServerPacket::DropAck)).await?;
        let (bob_box, _) = trade_boxes(&packets).ok_or_else(|| format!("{packets:?}"))?;
        send(
            &mut bob,
            &ClientPacket::DoubleClick {
                serial: bob_pack,
                paperdoll: false,
            },
        )
        .await?;
        let packets = drain_through(&mut bob, |p| {
            matches!(p, ServerPacket::ContainerContents { .. })
        })
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::ContainerContents { items, .. }
                    if items.iter().all(|item| item.serial != thirty)
            )),
            "an offer is not shown in the backpack: {packets:?}"
        );
        send(
            &mut bob,
            &ClientPacket::SecureTrade {
                container: bob_box,
                action: TradeAction::Cancel,
            },
        )
        .await?;
        let packets = drain_through(&mut bob, |p| {
            matches!(p, ServerPacket::ContainerItem { item, .. }
                if item.serial == thirty && item.container == bob_pack)
        })
        .await?;
        assert!(
            packets.iter().any(
                |p| matches!(p, ServerPacket::TradeClose { container } if *container == bob_box)
            ),
            "{packets:?}"
        );
        drain_through(
            &mut ann,
            |p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == bob_box),
        )
        .await?;
        shard.shutdown_and_wait().await;
        drop(dir);
        Ok(())
    }

    /// Whether `packets` hold the system line `text`.
    fn said(packets: &[ServerPacket], text: &str) -> bool {
        packets.iter().any(
            |p| matches!(p, ServerPacket::UnicodeMessage { name, text: t, .. } if name == "System" && t == text),
        )
    }

    /// RFC-0030 §3: a player invites another with the party gump's target cursor; the invited
    /// one accepts, both get the member list and each other's real hits, talk on the party
    /// line, and the party disbands when one of the two leaves.
    #[tokio::test]
    async fn two_players_form_a_party_talk_and_disband() -> Result<(), String> {
        let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
        let (ann_serial, bob_serial) = (ann_entry.serial, bob_entry.serial);
        while maybe_packet(&mut ann).await?.is_some() {}
        while maybe_packet(&mut bob).await?.is_some() {}

        // Ann asks to add a member and picks Bob; Bob is invited.
        send(&mut ann, &ClientPacket::Party(PartyRequest::Add)).await?;
        let packets =
            drain_through(&mut ann, |p| matches!(p, ServerPacket::TargetCursor { .. })).await?;
        assert!(said(&packets, "Who would you like to add to your party?"));
        let cursor = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
                _ => None,
            })
            .ok_or("a target cursor")?;
        send(
            &mut ann,
            &ClientPacket::TargetResponse {
                cursor_type: uo_protocol::TARGET_OBJECT,
                cursor,
                flags: 0,
                serial: bob_serial,
                x: 0,
                y: 0,
                z: 0,
                graphic: 0,
            },
        )
        .await?;
        let packets = drain_through(&mut ann, |p| {
            matches!(p, ServerPacket::UnicodeMessage { text, .. }
                if text == "You have invited them to join the party.")
        })
        .await?;
        assert!(!packets.is_empty());
        let packets = drain_through(
            &mut bob,
            |p| matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("/accept")),
        )
        .await?;
        assert!(
            packets.iter().any(
                |p| matches!(p, ServerPacket::PartyInvite { leader } if *leader == ann_serial)
            ),
            "{packets:?}"
        );

        // Bob accepts: both learn the list, Ann first, and each other's real hits.
        send(
            &mut bob,
            &ClientPacket::Party(PartyRequest::Accept(ann_serial)),
        )
        .await?;
        let members = vec![ann_serial, bob_serial];
        for (client, other) in [(&mut ann, bob_serial), (&mut bob, ann_serial)] {
            let packets = drain_through(client, |p| {
                matches!(p, ServerPacket::MobileStatus { serial, details: None, .. }
                    if *serial == other)
            })
            .await?;
            assert!(
                packets.iter().any(
                    |p| matches!(p, ServerPacket::PartyMembers { members: m } if *m == members)
                ),
                "{packets:?}"
            );
            assert!(
                packets.iter().any(|p| matches!(p,
                    ServerPacket::MobileStatus { serial, hits, hits_max, .. }
                        if *serial == other && *hits == *hits_max && *hits_max > 25)),
                "a party member's bar shows real hits: {packets:?}"
            );
        }

        // Ann speaks on the party line; Bob hears it.
        send(
            &mut ann,
            &ClientPacket::Party(PartyRequest::Say("  to the dungeon  ".to_string())),
        )
        .await?;
        let packets = drain_through(&mut bob, |p| {
            matches!(p, ServerPacket::PartyText { from, text, private: false }
                if *from == ann_serial && text == "to the dungeon")
        })
        .await?;
        assert!(!packets.is_empty());

        // Bob leaves: a party of one disbands.
        send(
            &mut bob,
            &ClientPacket::Party(PartyRequest::Remove(bob_serial)),
        )
        .await?;
        let packets = drain_through(
            &mut ann,
            |p| matches!(p, ServerPacket::PartyRemoved { members, .. } if members.is_empty()),
        )
        .await?;
        assert!(
            said(&packets, "The last person has left the party..."),
            "{packets:?}"
        );
        send(
            &mut ann,
            &ClientPacket::Party(PartyRequest::Say("anyone?".to_string())),
        )
        .await?;
        let packets = drain_through(&mut ann, |p| {
            matches!(p, ServerPacket::UnicodeMessage { text, .. } if text == "You are not in a party.")
        })
        .await?;
        assert!(!packets.is_empty());
        shard.shutdown_and_wait().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_banker_keeps_the_gold_of_a_player_in_its_bank_box() -> Result<(), String> {
        let (dir, path) = temp_db("bank")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let (facet, spawn) = cfg.spawn;
        cfg.item_types = vec![gold_coin()];
        let gold_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
        cfg.items = vec![ItemPlacement {
            item_type: GOLD.to_string(),
            facet,
            at: gold_at,
            amount: 30,
            hue: None,
        }];
        cfg.npcs = vec![NpcSpawn {
            name: "Ada the banker".to_string(),
            role: Some(NpcRole::Banker),
            body: 0x0191,
            hue: 0x83EA,
            facet,
            home: Point3D::new(spawn.x - 2, spawn.y, spawn.z),
            range: 0,
            outfit: default_outfit(0x0191),
            sells: Vec::new(),
            buys: Vec::new(),
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let (banker, banker_worn) = ann
            .others
            .first()
            .cloned()
            .ok_or("the banker stands by the spawn")?;
        assert!(
            banker_worn
                .iter()
                .any(|&(layer, _, _)| layer == Layer::Shirt),
            "the banker wears its clothes: {banker_worn:?}"
        );
        let pile = ann
            .ground
            .iter()
            .find(|(item, _)| item.pos == gold_at)
            .map(|(item, _)| item.serial)
            .ok_or("the gold lies at the player's feet")?;
        while maybe_packet(&mut reader).await?.is_some() {}

        send(&mut reader, &ClientPacket::AttackRequest { serial: banker }).await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::ChangeCombatant { .. })
        })
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::ChangeCombatant { combatant } if *combatant == Serial::ZERO
            )),
            "a banker cannot be attacked: {packets:?}"
        );

        say(&mut reader, "Bank, please").await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::OpenContainer { .. })
        })
        .await?;
        let bank = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::WornItem { serial, layer, .. } if *layer == Layer::Bank => {
                    Some(*serial)
                }
                _ => None,
            })
            .ok_or_else(|| format!("the bank box is shown to its owner: {packets:?}"))?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::OpenContainer { serial, gump, .. } if *serial == bank && *gump == 0x4A
            )),
            "{packets:?}"
        );

        lift_part_and_drop(&mut reader, ver, pile, 30, bank, (0xFFFF, 0xFFFF)).await?;
        let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::ContainerItem { item, .. } if item.container == bank && item.amount == 30
            )),
            "the gold goes in the bank box: {packets:?}"
        );
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 0
            )),
            "gold in the bank is not carried: {packets:?}"
        );

        say(&mut reader, "balance").await?;
        let packets = drain_through(
            &mut reader,
            |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == banker),
        )
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::UnicodeMessage { serial, text, .. }
                    if *serial == banker && text == "Thy current bank balance is 30 gold."
            )),
            "{packets:?}"
        );

        // 14 steps east take the player more than 12 tiles from the banker.
        for sequence in 0..15 {
            send(
                &mut reader,
                &ClientPacket::MoveRequest {
                    direction: Direction::East,
                    running: false,
                    sequence,
                    fastwalk_key: 0,
                },
            )
            .await?;
        }
        let packets = drain_through(
            &mut reader,
            |p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == bank),
        )
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::RemoveEntity { serial } if *serial == bank
            )),
            "the bank box closes: {packets:?}"
        );
        let mut lift = vec![0x07u8];
        lift.extend_from_slice(&pile.raw().to_be_bytes());
        lift.extend_from_slice(&30u16.to_be_bytes());
        reader
            .stream
            .write_all(&lift)
            .await
            .map_err(|e| e.to_string())?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::LiftReject { .. })
        })
        .await?;
        assert!(!lift_rejects(&packets).is_empty(), "{packets:?}");
        shard.shutdown_and_wait().await;
        drop(dir);
        Ok(())
    }

    /// The `0x3B` order a buy gump sends: `(display serial, units)` pairs.
    async fn order(
        reader: &mut GameReader,
        vendor: Serial,
        wares: &[(Serial, u16)],
    ) -> Result<(), String> {
        let len = u16::try_from(8 + 7 * wares.len()).map_err(|e| e.to_string())?;
        let mut bytes = vec![0x3Bu8];
        bytes.extend_from_slice(&len.to_be_bytes());
        bytes.extend_from_slice(&vendor.raw().to_be_bytes());
        bytes.push(0x02);
        for (serial, amount) in wares {
            bytes.push(0x1A);
            bytes.extend_from_slice(&serial.raw().to_be_bytes());
            bytes.extend_from_slice(&amount.to_be_bytes());
        }
        reader
            .stream
            .write_all(&bytes)
            .await
            .map_err(|e| e.to_string())
    }

    /// The `0x9F` sale a sell gump sends: `(item serial, units)` pairs.
    async fn sell(
        reader: &mut GameReader,
        vendor: Serial,
        items: &[(Serial, u16)],
    ) -> Result<(), String> {
        let count = u16::try_from(items.len()).map_err(|e| e.to_string())?;
        let len = u16::try_from(9 + 6 * items.len()).map_err(|e| e.to_string())?;
        let mut bytes = vec![0x9Fu8];
        bytes.extend_from_slice(&len.to_be_bytes());
        bytes.extend_from_slice(&vendor.raw().to_be_bytes());
        bytes.extend_from_slice(&count.to_be_bytes());
        for (serial, amount) in items {
            bytes.extend_from_slice(&serial.raw().to_be_bytes());
            bytes.extend_from_slice(&amount.to_be_bytes());
        }
        reader
            .stream
            .write_all(&bytes)
            .await
            .map_err(|e| e.to_string())
    }

    /// A vendor shows its wares on "buy", sells what it has for the gold in the backpack, cuts
    /// an order to its stock, and refuses an order the player cannot pay for or carry.
    #[tokio::test]
    async fn a_vendor_sells_its_stock_for_gold_from_the_backpack() -> Result<(), String> {
        let (dir, path) = temp_db("vendor")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let (facet, spawn) = cfg.spawn;
        let item_type = |item_type: &str, name: &str, graphic, weight| ItemType {
            item_type: item_type.to_string(),
            name: name.to_string(),
            graphic,
            hue: 0,
            weight,
        };
        cfg.item_types = vec![
            gold_coin(),
            item_type("Torch", "torch", 0x0F6B, 1),
            item_type("Boulder", "boulder", 0x1363, 400),
        ];
        let gold_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
        cfg.items = vec![ItemPlacement {
            item_type: GOLD.to_string(),
            facet,
            at: gold_at,
            amount: 30,
            hue: None,
        }];
        let ware = |item_type: &str, price, stock| Ware {
            item_type: item_type.to_string(),
            price,
            stock,
        };
        cfg.npcs = vec![NpcSpawn {
            name: "Bram the provisioner".to_string(),
            role: Some(NpcRole::Vendor),
            body: 0x0190,
            hue: 0x83EA,
            facet,
            home: Point3D::new(spawn.x - 2, spawn.y, spawn.z),
            range: 0,
            outfit: default_outfit(0x0190),
            sells: vec![ware("Torch", 8, 3), ware("Boulder", 1, 5)],
            buys: vec![Purchase {
                item_type: "Torch".to_string(),
                price: 4,
            }],
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let (vendor, _) = ann
            .others
            .first()
            .cloned()
            .ok_or("the vendor stands by the spawn")?;
        let pack = ann.backpack.ok_or("a new character wears a backpack")?;
        let pile = ann
            .ground
            .iter()
            .find(|(item, _)| item.pos == gold_at)
            .map(|(item, _)| item.serial)
            .ok_or("the gold lies at the player's feet")?;
        while maybe_packet(&mut reader).await?.is_some() {}

        say(&mut reader, "I'd like to buy").await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::OpenContainer { .. })
        })
        .await?;
        let shop_layers: Vec<(Layer, Serial)> = packets
            .iter()
            .filter_map(|p| match p {
                ServerPacket::WornItem {
                    serial,
                    layer,
                    mobile,
                    ..
                } if *mobile == vendor => Some((*layer, *serial)),
                _ => None,
            })
            .collect();
        assert_eq!(
            shop_layers.iter().map(|&(l, _)| l).collect::<Vec<_>>(),
            [Layer::ShopBuy, Layer::ShopResale, Layer::ShopSell],
            "ClassicUO needs all three shop containers: {packets:?}"
        );
        let shop = shop_layers[0].1;
        let shown: Vec<ContainedItem> = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::ContainerContents { items, .. } => Some(items.clone()),
                _ => None,
            })
            .ok_or_else(|| format!("the wares are shown: {packets:?}"))?;
        assert_eq!(
            shown
                .iter()
                .map(|i| (i.graphic, i.amount, i.container))
                .collect::<Vec<_>>(),
            [(0x1363, 5, shop), (0x0F6B, 3, shop)],
            "the last ware first, with its stock"
        );
        let (torches, boulders) = (shown[1].serial, shown[0].serial);
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::VendorBuyList { container, wares }
                    if *container == shop
                        && wares.iter().map(|w| (w.price, w.name.as_str())).eq([(8, "torch"), (1, "boulder")])
            )),
            "{packets:?}"
        );
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::OpenContainer { serial, gump, .. } if *serial == vendor && *gump == 0x30
            )),
            "{packets:?}"
        );

        order(&mut reader, vendor, &[(torches, 2)]).await?;
        let packets = drain_through(
            &mut reader,
            |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
        )
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::UnicodeMessage { text, .. } if text.contains("canst not afford")
            )),
            "no gold, no torches: {packets:?}"
        );
        assert!(
            !packets
                .iter()
                .any(|p| matches!(p, ServerPacket::EndVendorBuy { .. }))
        );

        lift_part_and_drop(&mut reader, ver, pile, 30, ann.serial, (0xFFFF, 0xFFFF)).await?;
        drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
        order(&mut reader, vendor, &[(torches, 5)]).await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::EndVendorBuy { .. })
        })
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::UnicodeMessage { text, .. }
                    if text == "The total of thy purchase is 24 gold. My thanks for the patronage."
            )),
            "five torches asked, the three it has sold: {packets:?}"
        );
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 6
            )),
            "{packets:?}"
        );
        assert!(
            packets
                .iter()
                .any(|p| matches!(p, ServerPacket::EndVendorBuy { vendor: v } if *v == vendor))
        );

        send(
            &mut reader,
            &ClientPacket::DoubleClick {
                serial: pack,
                paperdoll: false,
            },
        )
        .await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::ContainerContents { .. })
        })
        .await?;
        let inside: Vec<(u16, u16)> = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::ContainerContents { items, .. } => {
                    Some(items.iter().map(|i| (i.graphic, i.amount)).collect())
                }
                _ => None,
            })
            .ok_or_else(|| format!("the backpack opens: {packets:?}"))?;
        assert_eq!(
            inside.iter().filter(|&&(g, _)| g == 0x0F6B).count(),
            3,
            "{inside:?}"
        );
        assert!(inside.contains(&(0x0EED, 6)), "{inside:?}");

        say(&mut reader, "buy").await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::OpenContainer { .. })
        })
        .await?;
        let shown = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::ContainerContents { items, .. } => {
                    Some(items.iter().map(|i| i.serial).collect::<Vec<_>>())
                }
                _ => None,
            })
            .ok_or_else(|| format!("{packets:?}"))?;
        assert_eq!(shown, [boulders], "the torches are sold out");

        order(&mut reader, vendor, &[(boulders, 2)]).await?;
        let packets = drain_through(
            &mut reader,
            |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
        )
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::UnicodeMessage { text, .. } if text == "Thy backpack cannot hold all that."
            )),
            "800 stones do not fit a backpack: {packets:?}"
        );

        // RFC-0026 §6: Bram buys torches back at 4 gold each.
        say(&mut reader, "sell").await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::VendorSellList { .. })
        })
        .await?;
        let offers = packets
            .iter()
            .find_map(|p| match p {
                ServerPacket::VendorSellList { vendor: v, offers } if *v == vendor => {
                    Some(offers.clone())
                }
                _ => None,
            })
            .ok_or_else(|| format!("the sell gump opens: {packets:?}"))?;
        assert_eq!(
            offers
                .iter()
                .map(|o| (o.graphic, o.amount, o.price, o.name.as_str()))
                .collect::<Vec<_>>(),
            [(0x0F6B, 1, 4, "torch"); 3],
            "the three torches, and not the gold: {offers:?}"
        );
        let left = offers[2].serial;
        sell(
            &mut reader,
            vendor,
            &[
                (offers[0].serial, 1),
                (offers[0].serial, 1),
                (offers[1].serial, 9),
                (pile, 6),
            ],
        )
        .await?;
        let packets = drain_through(
            &mut reader,
            |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
        )
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::UnicodeMessage { text, .. }
                    if text == "Thank you! I bought 2 items. Here is your 8 gold."
            )),
            "each torch once, one unit each, and never the gold: {packets:?}"
        );
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 14
            )),
            "{packets:?}"
        );
        say(&mut reader, "sell").await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::VendorSellList { .. })
        })
        .await?;
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::VendorSellList { offers, .. }
                    if offers.len() == 1 && offers[0].serial == left
            )),
            "one torch is left: {packets:?}"
        );
        shard.shutdown_and_wait().await;
        drop(dir);
        Ok(())
    }

    /// A new character wears a backpack; double-clicking it opens it (`0x24` and `0x3C`), and
    /// an item dropped in it, at a spot or on the player, shows up there (`0x25`) and stays.
    #[tokio::test]
    async fn a_backpack_opens_and_takes_items() -> Result<(), String> {
        let (dir, path) = temp_db("backpack")?;
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = Some(path);
        let (facet, spawn) = cfg.spawn;
        cfg.item_types = vec![ItemType {
            item_type: "TestDeed".to_string(),
            name: "deed".to_string(),
            graphic: 0x14EF,
            hue: 0,
            weight: 1,
        }];
        let at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
        cfg.items = vec![ItemPlacement {
            item_type: "TestDeed".to_string(),
            facet,
            at,
            amount: 1,
            hue: None,
        }];
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
        let pack = ann.backpack.ok_or("a new character wears a backpack")?;
        assert!(ann.worn.contains(&(Layer::Backpack, 0x0E75, 0)));
        let deed = ann
            .ground
            .iter()
            .find(|(item, _)| item.pos == at)
            .map(|(item, _)| item.serial)
            .ok_or("the deed lies at the player's feet")?;
        while maybe_packet(&mut reader).await?.is_some() {}

        let open = ClientPacket::DoubleClick {
            serial: pack,
            paperdoll: false,
        };
        send(&mut reader, &open).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::OpenContainer {
                serial: pack,
                gump: 0x3C,
                high_seas: ver.high_seas(),
            }
        );
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::ContainerContents {
                items: Vec::new(),
                grid: ver.container_grid_lines(),
            }
        );

        // Dropped at a spot in the open backpack, the deed is drawn where it was put.
        lift_and_drop(&mut reader, ver, deed, pack, (60, 80)).await?;
        let shown = ContainedItem {
            serial: deed,
            graphic: 0x14EF,
            amount: 1,
            x: 60,
            y: 80,
            grid_index: 0,
            container: pack,
            hue: 0,
        };
        assert_eq!(next_container_item(&mut reader).await?, shown);

        // Dropped off the gump, it is moved back inside it.
        lift_and_drop(&mut reader, ver, deed, pack, (500, 0)).await?;
        let clamped = next_container_item(&mut reader).await?;
        assert_eq!((clamped.x, clamped.y), (186, 65));

        // Dropped on the player, it goes in the backpack too, and the backpack lists it.
        lift_and_drop(&mut reader, ver, deed, ann.serial, (0, 0)).await?;
        let on_player = next_container_item(&mut reader).await?;
        assert_eq!(on_player.container, pack);
        send(&mut reader, &open).await?;
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::OpenContainer { serial, .. } if serial == pack
        ));
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::ContainerContents {
                items: vec![on_player],
                grid: ver.container_grid_lines(),
            }
        );

        // A deed is no container: it does not open.
        let poke = ClientPacket::DoubleClick {
            serial: deed,
            paperdoll: false,
        };
        send(&mut reader, &poke).await?;
        assert_eq!(maybe_packet(&mut reader).await?, None);
        drop(reader);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// A character made before backpacks were part of the starting outfit gets one, through
    /// the op-log, the next time it logs in; one that has a backpack gets no second one.
    #[tokio::test]
    async fn an_old_character_gets_a_backpack_at_login() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, _rx) = mpsc::channel(256);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let old = state
            .apply_command(GameCommand::CreateCharacter {
                account: 7,
                slot: 0,
                name: "Old".to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("a character")?;
        let packs = |state: &ShardState| -> Vec<Serial> {
            state
                .world
                .worn_items(old)
                .unwrap_or_default()
                .into_iter()
                .filter(|worn| worn.layer == Layer::Backpack)
                .map(|worn| worn.serial)
                .collect()
        };
        assert!(packs(&state).is_empty());

        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        state
            .handle_login_character(session, "Old".to_string(), 0)
            .await;
        let first = packs(&state);
        assert_eq!(first.len(), 1, "one backpack after the login");
        state.handle_disconnect(session).await;
        state.sessions.entry(session).or_default().account = Some(7);
        state
            .handle_login_character(session, "Old".to_string(), 0)
            .await;
        assert_eq!(
            packs(&state),
            first,
            "a second login keeps the same backpack"
        );
        state.run_tick(0.05).await;

        let db = state.db.as_ref().ok_or("a database")?;
        let given: Vec<CommandRecord> = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|logged| logged.record)
            .filter(|record| matches!(record.command, GameCommand::GiveWornItem { .. }))
            .collect();
        assert_eq!(
            given,
            [CommandRecord {
                command: GameCommand::GiveWornItem {
                    mobile: old,
                    layer: Layer::Backpack,
                    graphic: 0x0E75,
                    hue: 0,
                },
                result: Ok(()),
            }]
        );
        Ok(())
    }

    /// Basic parity front 8: a new healer finds bandages in its pack. Double-clicking them asks
    /// for a target (`0x6C`, beneficial); picking itself while unhurt is refused, Escape closes
    /// the cursor and so does the timeout. Picking itself while hurt uses one bandage up, and
    /// when the work is done the bandage heals through a logged `Restore`.
    #[tokio::test]
    async fn a_healer_bandages_itself_through_the_target_cursor() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        let mut request = creation("Medic");
        request.skills = vec![(17, 50), (1, 50), (2, 0), (3, 0)];
        state.handle_create_character(session, request).await;
        let medic = *state
            .session_to_serial
            .get(&session)
            .ok_or("the healer is in the world")?;
        let pack = state
            .world
            .worn_items(medic)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|worn| worn.layer == Layer::Backpack)
            .map(|worn| worn.serial)
            .ok_or("a backpack")?;
        let bandage = state
            .world
            .items_in_container(pack)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|&item| state.world.item_graphic(item) == Ok(0x0E21))
            .ok_or("a healer starts with bandages")?;
        assert_eq!(state.world.amount_of(bandage), Ok(uses::STARTER_BANDAGES));
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let cursor_of = |packets: &[ServerPacket]| {
            packets.iter().find_map(|packet| match packet {
                ServerPacket::TargetCursor {
                    ground,
                    cursor,
                    flags,
                } => Some((*ground, *cursor, *flags)),
                _ => None,
            })
        };
        let pick = |cursor: u32, serial: Serial| ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor,
            flags: 2,
            serial,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        };
        sent(&mut rx);

        // Unhurt, the healer is told there is nothing to heal; no bandage is used.
        state.handle_double_click(session, bandage, false).await;
        let (ground, cursor, flags) = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
        assert_eq!(
            (ground, flags),
            (false, uo_protocol::TargetFlags::Beneficial)
        );
        state
            .handle_target_response(session, pick(cursor, medic))
            .await;
        assert!(state.bandaging.is_idle());
        assert_eq!(state.world.amount_of(bandage), Ok(uses::STARTER_BANDAGES));

        // Escape closes the cursor; a pick that comes after it does nothing.
        state.handle_double_click(session, bandage, false).await;
        let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a second cursor")?;
        let escape = ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor,
            flags: uo_protocol::TARGET_OBJECT,
            serial: Serial::ZERO,
            x: 0xFFFF,
            y: 0xFFFF,
            z: 0,
            graphic: 0,
        };
        state.handle_target_response(session, escape).await;
        assert!(!state.targets.contains_key(&session));

        // A cursor left open is cancelled by the shard when it times out.
        state.handle_double_click(session, bandage, false).await;
        let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a third cursor")?;
        for _ in 0..=targeting::TARGET_TIMEOUT_TICKS {
            state.run_tick(0.05).await;
        }
        assert_eq!(
            cursor_of(&sent(&mut rx)),
            Some((false, cursor, uo_protocol::TargetFlags::Cancel))
        );
        assert!(!state.targets.contains_key(&session));

        // Hurt, the healer bandages itself: one bandage is used up at once.
        let mut vitals = state.world.vitals_of(medic).map_err(|e| e.to_string())?;
        vitals.hits = 1;
        state
            .world
            .set_vitals(medic, vitals)
            .map_err(|e| e.to_string())?;
        state.handle_double_click(session, bandage, false).await;
        let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a fourth cursor")?;
        state
            .handle_target_response(session, pick(cursor, medic))
            .await;
        assert_eq!(
            state.world.amount_of(bandage),
            Ok(uses::STARTER_BANDAGES - 1)
        );
        assert!(!state.bandaging.is_idle());
        let dex = state
            .world
            .stats_of(medic)
            .map_err(|e| e.to_string())?
            .map_or(0, |stats| stats.dex_val);
        for _ in 0..=healing::delay_ticks(true, dex) {
            state.run_tick(0.05).await;
        }
        assert!(state.bandaging.is_idle(), "the bandage is done");
        let db = state.db.as_ref().ok_or("a database")?;
        let restored = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|logged| {
                matches!(
                    logged.record.command,
                    GameCommand::Restore { patient, .. } if patient == medic
                )
            })
            .count();
        let texts: Vec<String> = sent(&mut rx)
            .into_iter()
            .filter_map(|packet| match packet {
                ServerPacket::UnicodeMessage { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| text.contains("bandages")),
            "the healer hears how it went: {texts:?}"
        );
        assert!(
            restored >= 1 || texts.iter().any(|text| text.contains("barely help")),
            "a success heals through Restore"
        );
        Ok(())
    }

    /// Basic parity front 15 (RFC-0028 §1–2): a new miner and lumberjack finds a pickaxe and
    /// a hatchet in its pack. The pickaxe asks where to dig (`0x6C`, ground allowed); grass is
    /// refused, a cave floor within two tiles starts a swing, and when the work is done the
    /// Mining check either fails or puts iron ore in the backpack through a logged `Gather`.
    /// The hatchet works only from the hands, on a tree.
    #[tokio::test]
    async fn a_miner_digs_ore_and_a_lumberjack_chops_logs_into_the_backpack() -> Result<(), String>
    {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        let mut request = creation("Digger");
        request.skills = vec![
            (harvest::MINING, 50),
            (harvest::LUMBERJACKING, 50),
            (2, 0),
            (3, 0),
        ];
        state.handle_create_character(session, request).await;
        let digger = *state
            .session_to_serial
            .get(&session)
            .ok_or("the digger is in the world")?;
        let pack = state.worn_backpack(digger).ok_or("a backpack")?;
        let find = |state: &ShardState, graphic: u16| {
            state
                .world
                .items_in_container(pack)
                .unwrap_or_default()
                .into_iter()
                .find(|&item| state.world.item_graphic(item) == Ok(graphic))
        };
        let pickaxe = find(&state, 0x0E86).ok_or("a miner starts with a pickaxe")?;
        let hatchet = find(&state, 0x0F44).ok_or("a lumberjack starts with a hatchet")?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let said = |packets: &[ServerPacket]| -> Vec<String> {
            packets
                .iter()
                .filter_map(|packet| match packet {
                    ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let cursor_of = |packets: &[ServerPacket]| {
            packets.iter().find_map(|packet| match packet {
                ServerPacket::TargetCursor {
                    ground,
                    cursor,
                    flags,
                } => Some((*ground, *cursor, *flags)),
                _ => None,
            })
        };
        let me = state
            .world
            .mobile_snapshot(digger)
            .map_err(|e| e.to_string())?;
        let spot = |cursor: u32, dx: u16, graphic: u16| ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_GROUND,
            cursor,
            flags: 0,
            serial: Serial::ZERO,
            x: me.pos.x + dx,
            y: me.pos.y,
            z: me.pos.z,
            graphic,
        };
        sent(&mut rx);

        // Grass gives no ore; a cave floor three tiles off is too far.
        state.handle_double_click(session, pickaxe, false).await;
        let packets = sent(&mut rx);
        let (ground, cursor, flags) = cursor_of(&packets).ok_or("a target cursor")?;
        assert_eq!((ground, flags), (true, uo_protocol::TargetFlags::Neutral));
        assert!(said(&packets).contains(&"Where do you wish to dig?".to_string()));
        state
            .handle_target_response(session, spot(cursor, 1, 0x0004))
            .await;
        assert!(said(&sent(&mut rx)).contains(&"You can't mine there.".to_string()));
        state.handle_double_click(session, pickaxe, false).await;
        let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a second cursor")?;
        state
            .handle_target_response(session, spot(cursor, 3, 0x053B))
            .await;
        assert!(said(&sent(&mut rx)).contains(&"That is too far away.".to_string()));
        assert!(state.harvesting.is_idle());

        // A cave floor next to the miner: each swing either fails or gives one ore.
        let mut ore = None;
        for _ in 0..30 {
            state.handle_double_click(session, pickaxe, false).await;
            let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a digging cursor")?;
            state
                .handle_target_response(session, spot(cursor, 1, 0x053B))
                .await;
            assert!(!state.harvesting.is_idle(), "the swing started");
            for _ in 0..=harvest::HARVEST_DELAY_TICKS {
                state.run_tick(0.05).await;
            }
            assert!(state.harvesting.is_idle(), "the swing is done");
            let text = said(&sent(&mut rx));
            ore = find(&state, harvest::MINING_DEFINITION.graphic);
            if ore.is_some() {
                assert!(text.contains(&harvest::MINING_DEFINITION.success.to_string()));
                break;
            }
            assert!(text.contains(&harvest::MINING_DEFINITION.fail.to_string()));
        }
        let ore = ore.ok_or("thirty swings at 50.0 Mining dig some ore")?;
        assert_eq!(state.world.amount_of(ore), Ok(1));
        let db = state.db.as_ref().ok_or("a database")?;
        let gathered: Vec<GameCommand> = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|logged| logged.record.command)
            .filter(|command| matches!(command, GameCommand::Gather { .. }))
            .collect();
        assert_eq!(
            gathered,
            [GameCommand::Gather {
                mobile: digger,
                item_type: "IronOre".to_string(),
                amount: 1,
                into: pack,
                joins: None,
                at: match gathered.first() {
                    Some(GameCommand::Gather { at, .. }) => *at,
                    _ => Point3D::new(0, 0, 0),
                },
            }]
        );

        // The hatchet chops only from the hands, and only trees.
        state.handle_double_click(session, hatchet, false).await;
        let packets = sent(&mut rx);
        assert!(cursor_of(&packets).is_none());
        assert!(said(&packets).contains(&harvest::AXE_NOT_EQUIPPED.to_string()));
        state
            .apply_command(GameCommand::LiftItem {
                mobile: digger,
                item: hatchet,
                amount: None,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::EquipItem {
                mobile: digger,
                item: hatchet,
                wearer: digger,
                layer: Layer::TwoHanded,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.handle_double_click(session, hatchet, false).await;
        let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a chopping cursor")?;
        state
            .handle_target_response(session, spot(cursor, 1, 0x053B))
            .await;
        assert!(said(&sent(&mut rx)).contains(&"You can't use an axe on that.".to_string()));
        let mut logs = None;
        for _ in 0..30 {
            state.handle_double_click(session, hatchet, false).await;
            let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a chopping cursor")?;
            state
                .handle_target_response(session, spot(cursor, 1, 0x0CCA))
                .await;
            for _ in 0..=harvest::HARVEST_DELAY_TICKS {
                state.run_tick(0.05).await;
            }
            logs = find(&state, harvest::LUMBERJACKING_DEFINITION.graphic);
            if logs.is_some() {
                break;
            }
        }
        let logs = logs.ok_or("thirty swings at 50.0 Lumberjacking chop some logs")?;
        assert_eq!(state.world.amount_of(logs), Ok(10));
        Ok(())
    }

    /// RFC-0029 §7: a bandage on a poisoned patient cures instead of healing. Below 60 Healing
    /// and Anatomy it never cures; at 100 it always cures greater poison, through a logged
    /// `CurePoison` whose actor is the healer. A poisoned patient may be bandaged unhurt.
    #[tokio::test]
    async fn a_bandage_cures_poison_with_enough_healing_and_anatomy() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        let mut request = creation("Medic");
        request.skills = vec![(17, 50), (1, 50), (2, 0), (3, 0)];
        state.handle_create_character(session, request).await;
        let medic = *state
            .session_to_serial
            .get(&session)
            .ok_or("the healer is in the world")?;
        let pack = state
            .world
            .worn_items(medic)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|worn| worn.layer == Layer::Backpack)
            .map(|worn| worn.serial)
            .ok_or("a backpack")?;
        let bandage = state
            .world
            .items_in_container(pack)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|&item| state.world.item_graphic(item) == Ok(0x0E21))
            .ok_or("a healer starts with bandages")?;
        let texts = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut texts = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet: ServerPacket::UnicodeMessage { text, .. },
                } = command
                    && to == session
                {
                    texts.push(text);
                }
            }
            texts
        };
        let dex = state
            .world
            .stats_of(medic)
            .map_err(|e| e.to_string())?
            .map_or(0, |stats| stats.dex_val);
        // Bandages itself through the cursor and waits until the work is done.
        let bandage_self = async |state: &mut ShardState, rx: &mut mpsc::Receiver<NetCommand>| {
            state.handle_double_click(session, bandage, false).await;
            let mut cursor = None;
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    packet: ServerPacket::TargetCursor { cursor: id, .. },
                    ..
                } = command
                {
                    cursor = Some(id);
                }
            }
            let cursor = cursor.ok_or("a target cursor")?;
            state
                .handle_target_response(
                    session,
                    ClientPacket::TargetResponse {
                        cursor_type: uo_protocol::TARGET_OBJECT,
                        cursor,
                        flags: 2,
                        serial: medic,
                        x: 0,
                        y: 0,
                        z: 0,
                        graphic: 0,
                    },
                )
                .await;
            for _ in 0..=healing::delay_ticks(true, dex) {
                state.run_tick(0.05).await;
            }
            Ok::<(), String>(())
        };

        // 5.0 Healing never cures; the poison stays.
        assert!(state.poison_mobile(medic, medic, 1).await);
        texts(&mut rx);
        bandage_self(&mut state, &mut rx).await?;
        let heard = texts(&mut rx);
        assert!(
            heard
                .iter()
                .any(|text| text == "You have failed to cure your target!"),
            "{heard:?}"
        );
        assert_eq!(state.world.poison_of(medic), Some(1));

        // 100.0 Healing and Anatomy always cure greater poison, which takes over the regular
        // one and starts its clock afresh.
        let mut skills = state.world.skills_of(medic).map_err(|e| e.to_string())?;
        skills.0[usize::from(healing::HEALING)].base = 1000;
        skills.0[usize::from(healing::ANATOMY)].base = 1000;
        state
            .world
            .set_skills(medic, skills)
            .map_err(|e| e.to_string())?;
        assert!(state.poison_mobile(medic, medic, 2).await);
        bandage_self(&mut state, &mut rx).await?;
        let heard = texts(&mut rx);
        assert!(
            heard
                .iter()
                .any(|text| text == "You have been cured of all poisons."),
            "{heard:?}"
        );
        assert_eq!(state.world.poison_of(medic), None);
        let db = state.db.as_ref().ok_or("a database")?;
        let cures = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|logged| {
                matches!(
                    logged.record.command,
                    GameCommand::CurePoison { actor, mobile } if actor == medic && mobile == medic
                )
            })
            .count();
        assert_eq!(cures, 1, "one bandage cured, through the log");
        Ok(())
    }

    /// A carpenter's saw opens the craft menu (`0xDD`); picking a category shows its items,
    /// and picking one it has the skill and the logs for uses the logs up after the craft's
    /// time and puts the item in the backpack through a logged `Craft`, then shows the menu
    /// again with what happened. Make last repeats it; too little skill or wood only says so.
    #[tokio::test]
    async fn a_carpenter_makes_a_stool_from_logs_through_the_craft_menu() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        let mut request = creation("Jo");
        request.skills = vec![(crafting::CARPENTRY, 50), (1, 50), (2, 0), (3, 0)];
        state.handle_create_character(session, request).await;
        let jo = *state
            .session_to_serial
            .get(&session)
            .ok_or("the carpenter is in the world")?;
        let pack = state.worn_backpack(jo).ok_or("a backpack")?;
        let find = |state: &ShardState, graphic: u16| {
            state
                .world
                .items_in_container(pack)
                .unwrap_or_default()
                .into_iter()
                .find(|&item| state.world.item_graphic(item) == Ok(graphic))
        };
        let saw = find(&state, 0x1034).ok_or("a carpenter starts with a saw")?;
        assert!(state.ensure_builtin_type("Log"));
        let logs = state
            .apply_command(GameCommand::Gather {
                mobile: jo,
                item_type: "Log".to_string(),
                amount: 20,
                into: pack,
                joins: None,
                at: Point3D::new(60, 80, 0),
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("a log pile")?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let menu_of = |packets: &[ServerPacket]| {
            packets.iter().find_map(|packet| match packet {
                ServerPacket::CompressedGump {
                    serial,
                    gump_id: crafting::CRAFT_GUMP,
                    layout,
                    ..
                } if *serial == jo => Some(layout.clone()),
                _ => None,
            })
        };
        let press = |button: u32| ClientPacket::GumpResponse {
            serial: jo,
            gump_id: crafting::CRAFT_GUMP,
            button,
            switches: Vec::new(),
            texts: Vec::new(),
        };
        let notice =
            |cliloc: u32| format!("{{ xmfhtmlgumpcolor 170 295 350 40 {cliloc} 0 0 32767 }}");
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        sent(&mut rx);

        // The saw opens the menu on its first category; furniture lists the stool second.
        state.handle_double_click(session, saw, false).await;
        let layout = menu_of(&sent(&mut rx)).ok_or("the craft menu")?;
        assert!(layout.contains("1027857"), "barrel staves, under Other");
        state.handle_packet(session, version, press(8)).await;
        let layout = menu_of(&sent(&mut rx)).ok_or("the furniture")?;
        assert!(layout.contains("{ xmfhtmlgumpcolor 255 83 220 18 1022602 0 0 32767 }"));

        // A stool (11.0 to 36.0) is sure at 50.0 Carpentry: nine logs make one.
        state.handle_packet(session, version, press(9)).await;
        assert!(
            menu_of(&sent(&mut rx)).is_none(),
            "the menu waits for the craft"
        );
        assert!(!state.crafting.is_idle());
        for _ in 0..=crafting::CRAFT_DELAY_TICKS {
            state.run_tick(0.05).await;
        }
        let layout = menu_of(&sent(&mut rx)).ok_or("the menu again")?;
        assert!(layout.contains(&notice(1_044_154)), "you create the item");
        let stool = find(&state, 0x0A2A).ok_or("a stool in the pack")?;
        assert_eq!(state.world.amount_of(logs), Ok(11));

        // A large table needs 84.2; make last makes a second stool; then the wood runs short.
        state.handle_packet(session, version, press(58)).await;
        let layout = menu_of(&sent(&mut rx)).ok_or("the menu with a notice")?;
        assert!(layout.contains(&notice(1_044_153)), "not the skill");
        state.handle_packet(session, version, press(21)).await;
        for _ in 0..=crafting::CRAFT_DELAY_TICKS {
            state.run_tick(0.05).await;
        }
        let layout = menu_of(&sent(&mut rx)).ok_or("the menu after the second stool")?;
        assert!(layout.contains(&notice(1_044_154)));
        assert_eq!(state.world.amount_of(logs), Ok(2));
        state.handle_packet(session, version, press(21)).await;
        let layout = menu_of(&sent(&mut rx)).ok_or("the menu with no wood")?;
        assert!(layout.contains(&notice(1_044_351)), "not the wood");

        // Exit closes the menu; an answer to it then makes nothing.
        state.handle_packet(session, version, press(0)).await;
        state.handle_packet(session, version, press(21)).await;
        assert!(state.crafting.is_idle());
        assert!(menu_of(&sent(&mut rx)).is_none());

        let db = state.db.as_ref().ok_or("a database")?;
        let crafts: Vec<GameCommand> = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|logged| logged.record.command)
            .filter(|command| matches!(command, GameCommand::Craft { .. }))
            .collect();
        assert_eq!(crafts.len(), 2, "two stools, two logged crafts");
        assert!(matches!(
            &crafts[0],
            GameCommand::Craft { mobile, used, made: Some(made) }
                if *mobile == jo && used.len() == 1 && used[0].amount == 9
                    && made.item_type == "Stool" && made.into == pack
        ));
        assert!(state.world.contains(stool));
        Ok(())
    }

    /// Basic parity front 15, RFC-0028 §5: a smith's hammer opens the blacksmithy menu only by an
    /// anvil and a forge; a dagger, sure at 50.0 Blacksmithy, uses three ingots after the craft's
    /// time and lands in the backpack through a logged `Craft`.
    #[tokio::test]
    async fn a_smith_makes_a_dagger_from_ingots_at_an_anvil_and_a_forge() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        let mut request = creation("Jo");
        request.skills = vec![(blacksmithy::BLACKSMITH, 50), (1, 50), (2, 0), (3, 0)];
        state.handle_create_character(session, request).await;
        let jo = *state
            .session_to_serial
            .get(&session)
            .ok_or("the smith is in the world")?;
        let pack = state.worn_backpack(jo).ok_or("a backpack")?;
        let me = state.world.mobile_snapshot(jo).map_err(|e| e.to_string())?;
        let find = |state: &ShardState, graphic: u16| {
            state
                .world
                .items_in_container(pack)
                .unwrap_or_default()
                .into_iter()
                .find(|&item| state.world.item_graphic(item) == Ok(graphic))
        };
        let hammer =
            find(&state, blacksmithy::HAMMER_GRAPHIC).ok_or("a smith starts with a hammer")?;
        assert!(state.ensure_builtin_type(smelting::INGOT));
        let ingots = state
            .apply_command(GameCommand::Gather {
                mobile: jo,
                item_type: smelting::INGOT.to_string(),
                amount: 5,
                into: pack,
                joins: None,
                at: Point3D::new(60, 80, 0),
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("ingots")?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let said = |packets: &[ServerPacket]| -> Vec<String> {
            packets
                .iter()
                .filter_map(|packet| match packet {
                    ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let menu_of = |packets: &[ServerPacket]| {
            packets.iter().find_map(|packet| match packet {
                ServerPacket::CompressedGump {
                    serial,
                    gump_id: crafting::CRAFT_GUMP,
                    layout,
                    ..
                } if *serial == jo => Some(layout.clone()),
                _ => None,
            })
        };
        let press = |button: u32| ClientPacket::GumpResponse {
            serial: jo,
            gump_id: crafting::CRAFT_GUMP,
            button,
            switches: Vec::new(),
            texts: Vec::new(),
        };
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        sent(&mut rx);

        // Away from an anvil and a forge the hammer only says so.
        state.handle_double_click(session, hammer, false).await;
        let packets = sent(&mut rx);
        assert!(menu_of(&packets).is_none());
        assert!(said(&packets).contains(&blacksmithy::NOT_NEAR.to_string()));

        for (item_type, graphic, dx) in [("Anvil", 0x0FAF, 1), ("Forge", 0x0FB1, 2)] {
            state
                .apply_command(GameCommand::DefineItemType {
                    item_type: item_type.to_string(),
                    name: item_type.to_lowercase(),
                    graphic,
                    hue: 0,
                    weight: 255,
                })
                .map_err(|e| format!("{e:?}"))?;
            state
                .apply_command(GameCommand::SpawnItem {
                    item_type: item_type.to_string(),
                    facet: me.facet,
                    at: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
                    amount: 1,
                    hue: None,
                })
                .map_err(|e| format!("{e:?}"))?;
        }

        // By them it opens on ringmail; bladed is the sixth category, the dagger its third.
        state.handle_double_click(session, hammer, false).await;
        let layout = menu_of(&sent(&mut rx)).ok_or("the blacksmithy menu")?;
        assert!(layout.contains("1044002"), "the blacksmithy title");
        state.handle_packet(session, version, press(36)).await;
        let layout = menu_of(&sent(&mut rx)).ok_or("the bladed weapons")?;
        assert!(layout.contains("1023921"), "the dagger");
        state.handle_packet(session, version, press(16)).await;
        for _ in 0..=crafting::CRAFT_DELAY_TICKS {
            state.run_tick(0.05).await;
        }
        let layout = menu_of(&sent(&mut rx)).ok_or("the menu again")?;
        assert!(layout.contains("1044154"), "you create the item");
        let dagger = find(&state, 0x0F52).ok_or("a dagger in the pack")?;
        assert!(weapons::weapon_of(0x0F52).is_some());
        assert_eq!(state.world.amount_of(ingots), Ok(2));

        let db = state.db.as_ref().ok_or("a database")?;
        let crafts: Vec<GameCommand> = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|logged| logged.record.command)
            .filter(|command| matches!(command, GameCommand::Craft { .. }))
            .collect();
        assert!(matches!(
            crafts.as_slice(),
            [GameCommand::Craft { mobile, used, made: Some(made) }]
                if *mobile == jo && used.len() == 1 && used[0].amount == 3
                    && made.item_type == "Dagger"
        ));
        assert!(state.world.contains(dagger));
        Ok(())
    }

    /// Basic parity front 15, RFC-0028 §4: ore double-clicked asks for a forge; a forge out of
    /// reach only says so; at a forge in reach a sure Mining check turns each large ore into two
    /// ingots in the backpack through a logged `Craft`.
    #[tokio::test]
    async fn a_miner_smelts_ore_into_ingots_at_a_forge() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        let mut request = creation("Jo");
        request.skills = vec![(harvest::MINING, 50), (1, 50), (2, 0), (3, 0)];
        state.handle_create_character(session, request).await;
        let jo = *state
            .session_to_serial
            .get(&session)
            .ok_or("the miner is in the world")?;
        let mut skills = state.world.skills_of(jo).map_err(|e| e.to_string())?;
        if let Some(mining) = skills.0.get_mut(usize::from(harvest::MINING)) {
            mining.base = 800;
        }
        state
            .world
            .set_skills(jo, skills)
            .map_err(|e| e.to_string())?;
        let pack = state.worn_backpack(jo).ok_or("a backpack")?;
        let me = state.world.mobile_snapshot(jo).map_err(|e| e.to_string())?;
        assert!(state.ensure_builtin_type("IronOre"));
        let ore = state
            .apply_command(GameCommand::Gather {
                mobile: jo,
                item_type: "IronOre".to_string(),
                amount: 5,
                into: pack,
                joins: None,
                at: Point3D::new(60, 80, 0),
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("an ore pile")?;
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: "Forge".to_string(),
                name: "forge".to_string(),
                graphic: 0x0FB1,
                hue: 0,
                weight: 255,
            })
            .map_err(|e| format!("{e:?}"))?;
        let forge_at = |dx: u16| Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z);
        let forge = |state: &mut ShardState, dx: u16| {
            state
                .apply_command(GameCommand::SpawnItem {
                    item_type: "Forge".to_string(),
                    facet: me.facet,
                    at: forge_at(dx),
                    amount: 1,
                    hue: None,
                })
                .map_err(|e| format!("{e:?}"))?
                .ok_or_else(|| "a forge".to_string())
        };
        let far = forge(&mut state, 3)?;
        let near = forge(&mut state, 2)?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let said = |packets: &[ServerPacket]| -> Vec<String> {
            packets
                .iter()
                .filter_map(|packet| match packet {
                    ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let cursor_of = |packets: &[ServerPacket]| {
            packets.iter().find_map(|packet| match packet {
                ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
                _ => None,
            })
        };
        let pick = |cursor: u32, serial: Serial| ClientPacket::TargetResponse {
            cursor_type: 0,
            cursor,
            flags: 0,
            serial,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        };
        sent(&mut rx);

        // A forge three tiles off is too far, and the ore stays.
        state.handle_double_click(session, ore, false).await;
        let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
        state
            .handle_target_response(session, pick(cursor, far))
            .await;
        assert!(said(&sent(&mut rx)).contains(&"That is too far away.".to_string()));
        assert_eq!(state.world.amount_of(ore), Ok(5));

        // At 80.0 Mining iron never fails: five large ore make ten ingots.
        state.handle_double_click(session, ore, false).await;
        let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
        state
            .handle_target_response(session, pick(cursor, near))
            .await;
        let packets = sent(&mut rx);
        assert!(
            said(&packets)
                .iter()
                .any(|text| text.starts_with("You smelt the ore"))
        );
        assert!(!state.world.contains(ore));
        let ingots = state
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .find(|&item| state.world.item_graphic(item) == Ok(smelting::INGOT_GRAPHIC))
            .ok_or("ingots in the pack")?;
        assert_eq!(state.world.amount_of(ingots), Ok(10));

        state.run_tick(0.05).await;
        let db = state.db.as_ref().ok_or("a database")?;
        let crafts: Vec<GameCommand> = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|logged| logged.record.command)
            .filter(|command| matches!(command, GameCommand::Craft { .. }))
            .collect();
        assert!(matches!(
            crafts.as_slice(),
            [GameCommand::Craft { mobile, used, made: Some(made) }]
                if *mobile == jo && used.len() == 1 && used[0].amount == 5
                    && made.item_type == smelting::INGOT && made.amount == 10
        ));
        Ok(())
    }

    /// Basic parity front 8: a heal potion heals and keeps the next one waiting 10 seconds, a
    /// refresh potion gives stamina back, food fills a hungry player and is refused when it is
    /// full, and a player online grows hungrier every 5 minutes.
    #[tokio::test]
    async fn a_hider_vanishes_and_shows_itself_again() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let (hider_session, watcher_session) = (SessionId(9), SessionId(10));
        state.sessions.entry(hider_session).or_default().account = Some(7);
        state.sessions.entry(watcher_session).or_default().account = Some(8);
        state
            .handle_create_character(hider_session, creation("Shade"))
            .await;
        state
            .handle_create_character(watcher_session, creation("Lookout"))
            .await;
        let hider = *state
            .session_to_serial
            .get(&hider_session)
            .ok_or("the hider is in the world")?;
        let watcher = *state
            .session_to_serial
            .get(&watcher_session)
            .ok_or("the watcher is in the world")?;
        let mut skills = state.world.skills_of(hider).map_err(|e| e.to_string())?;
        skills.0[usize::from(hiding::HIDING)].base = 1000;
        state
            .world
            .set_skills(hider, skills)
            .map_err(|e| e.to_string())?;
        let drain = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut sent = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send { session, packet } = command {
                    sent.push((session, packet));
                }
            }
            sent
        };
        let said = |sent: &[(SessionId, ServerPacket)], text: &str| {
            sent.iter().any(|(session, packet)| {
                *session == hider_session
                    && matches!(packet, ServerPacket::UnicodeMessage { text: t, .. } if t == text)
            })
        };
        drain(&mut rx);

        // A grandmaster hides: drawn gray to itself, gone for the watcher.
        let use_hiding = ClientPacket::TextCommand {
            kind: uo_protocol::TEXT_COMMAND_USE_SKILL,
            text: "21 0".to_string(),
        };
        let skill = use_hiding.used_skill().ok_or("0x12 names a skill")?;
        state.handle_use_skill(hider_session, skill).await;
        assert!(state.world.hidden(hider).is_some());
        let sent = drain(&mut rx);
        assert!(said(&sent, "You have hidden yourself well."));
        assert!(
            sent.iter()
                .any(|(session, packet)| *session == hider_session
                    && matches!(packet, ServerPacket::DrawGamePlayer { flags, .. }
                if flags & MobileFlags::HIDDEN.to_wire() != 0))
        );
        assert!(
            sent.iter()
                .any(|(session, packet)| *session == watcher_session
                    && *packet == ServerPacket::RemoveEntity { serial: hider })
        );
        let seen = state
            .world
            .mobile_snapshot(hider)
            .map_err(|e| e.to_string())?;
        assert!(!state.sees(watcher, &seen));
        assert!(state.sees(hider, &seen));

        // Skills wait ten seconds between uses; only Hiding is usable yet.
        state.handle_use_skill(hider_session, skill).await;
        assert!(said(
            &drain(&mut rx),
            "You must wait to perform another action."
        ));
        state.tick += hiding::SKILL_DELAY_TICKS;
        state.handle_use_skill(hider_session, 1).await;
        assert!(said(&drain(&mut rx), "That skill cannot be used directly."));

        // A step shows the hider again, to the watcher too.
        state
            .handle_move_request(hider_session, Direction::North, false, 0)
            .await;
        assert!(state.world.hidden(hider).is_none());
        assert!(drain(&mut rx).iter().any(|(session, packet)| *session
            == watcher_session
            && matches!(packet, ServerPacket::MobileIncoming { serial, .. } if *serial == hider)));

        // Nobody hides from someone fighting them close by.
        state.tick += hiding::SKILL_DELAY_TICKS;
        state
            .apply_command(GameCommand::Attack {
                mobile: watcher,
                target: Some(hider),
            })
            .map_err(|e| format!("{e:?}"))?;
        state.handle_use_skill(hider_session, skill).await;
        assert!(state.world.hidden(hider).is_none());
        assert!(said(&drain(&mut rx), "You can't seem to hide right now."));

        // Out of the fight it hides again, and war mode shows it.
        state
            .apply_command(GameCommand::Attack {
                mobile: watcher,
                target: None,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.tick += hiding::SKILL_DELAY_TICKS;
        state.handle_use_skill(hider_session, skill).await;
        assert!(state.world.hidden(hider).is_some());
        state.handle_war_mode(hider_session, true).await;
        assert!(state.world.hidden(hider).is_none());
        Ok(())
    }

    #[tokio::test]
    async fn potions_and_food_fill_what_they_should() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        state
            .handle_create_character(session, creation("Diner"))
            .await;
        let diner = *state
            .session_to_serial
            .get(&session)
            .ok_or("the diner is in the world")?;
        let pack = state
            .world
            .worn_items(diner)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|worn| worn.layer == Layer::Backpack)
            .map(|worn| worn.serial)
            .ok_or("a backpack")?;
        let give = |state: &mut ShardState, item_type: &str, graphic: u16, amount: u16| {
            state
                .apply_command(GameCommand::DefineItemType {
                    item_type: item_type.to_string(),
                    name: item_type.to_lowercase(),
                    graphic,
                    hue: 0,
                    weight: 1,
                })
                .map_err(|e| format!("{e:?}"))?;
            state
                .apply_command(GameCommand::SpawnItemIn {
                    item_type: item_type.to_string(),
                    container: pack,
                    at: Point3D::new(50, 50, 0),
                    amount,
                    hue: None,
                })
                .map_err(|e| format!("{e:?}"))?
                .ok_or_else(|| "an item".to_string())
        };
        let heal = give(&mut state, "HealPotion", 0x0F0C, 2)?;
        let refresh = give(&mut state, "RefreshPotion", 0x0F0B, 1)?;
        let apple = give(&mut state, "Apple", 0x09D0, 2)?;
        let told = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut texts = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    packet: ServerPacket::UnicodeMessage { text, .. },
                    ..
                } = command
                {
                    texts.push(text);
                }
            }
            texts
        };
        told(&mut rx);

        // At full health the potion stays in its bottle.
        state.handle_double_click(session, heal, false).await;
        assert_eq!(state.world.amount_of(heal), Ok(2));
        assert!(
            told(&mut rx)
                .iter()
                .any(|t| t.contains("already at full health"))
        );

        // Hurt and tired, the diner drinks one heal potion; the second has to wait.
        let mut vitals = state.world.vitals_of(diner).map_err(|e| e.to_string())?;
        vitals.hits = 1;
        vitals.stam = 1;
        state
            .world
            .set_vitals(diner, vitals)
            .map_err(|e| e.to_string())?;
        state.handle_double_click(session, heal, false).await;
        assert_eq!(state.world.amount_of(heal), Ok(1));
        let hits = state
            .world
            .vitals_of(diner)
            .map_err(|e| e.to_string())?
            .hits;
        assert!(
            (7..=21).contains(&hits),
            "a heal potion heals 6 to 20: {hits}"
        );
        state.handle_double_click(session, heal, false).await;
        assert_eq!(state.world.amount_of(heal), Ok(1));
        assert!(
            told(&mut rx)
                .iter()
                .any(|t| t.contains("must wait 10 seconds"))
        );

        // A refresh potion gives back a quarter of the stamina pool; the bottle is gone.
        state.handle_double_click(session, refresh, false).await;
        assert!(!state.world.contains(refresh));
        let after = state.world.vitals_of(diner).map_err(|e| e.to_string())?;
        assert_eq!(after.stam, 1 + food::refresh_stamina(after.stam_max));

        // Full, the diner cannot eat; hungry, an apple fills one step and gives stamina.
        state.handle_double_click(session, apple, false).await;
        assert_eq!(state.world.amount_of(apple), Ok(2));
        assert!(told(&mut rx).iter().any(|t| t.contains("too full")));
        state
            .world
            .set_hunger(diner, 5)
            .map_err(|e| e.to_string())?;
        let stam = state
            .world
            .vitals_of(diner)
            .map_err(|e| e.to_string())?
            .stam;
        state.handle_double_click(session, apple, false).await;
        assert_eq!(state.world.amount_of(apple), Ok(1));
        assert_eq!(state.world.hunger_of(diner), Ok(6));
        let fed = state
            .world
            .vitals_of(diner)
            .map_err(|e| e.to_string())?
            .stam;
        assert!((stam + 6..=stam + 8).contains(&fed), "{stam} -> {fed}");
        assert!(
            told(&mut rx)
                .iter()
                .any(|t| t.contains("begin to feel more satiated"))
        );

        // Five minutes later the diner is one step hungrier.
        while state.tick <= food::HUNGER_DECAY_TICKS {
            state.run_tick(0.05).await;
        }
        assert_eq!(state.world.hunger_of(diner), Ok(5));
        Ok(())
    }

    /// RFC-0029: a poison potion poisons whoever drinks it, the poison bites in pulses shown
    /// like blows and over the victim's head, a strong enough cure potion ends it, a cure with
    /// nothing to cure keeps its bottle, and a poison left alone wears off. Every step is in the
    /// op-log.
    #[tokio::test]
    async fn poison_bites_in_pulses_until_cured_or_worn_off() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        state
            .handle_create_character(session, creation("Taster"))
            .await;
        let taster = *state
            .session_to_serial
            .get(&session)
            .ok_or("the taster is in the world")?;
        let mut vitals = state.world.vitals_of(taster).map_err(|e| e.to_string())?;
        vitals.hits_max = 200;
        vitals.hits = 200;
        state
            .world
            .set_vitals(taster, vitals)
            .map_err(|e| e.to_string())?;
        let pack = state
            .world
            .worn_items(taster)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|worn| worn.layer == Layer::Backpack)
            .map(|worn| worn.serial)
            .ok_or("a backpack")?;
        let give = |state: &mut ShardState, item_type: &str, name: &str, graphic: u16| {
            state
                .apply_command(GameCommand::DefineItemType {
                    item_type: item_type.to_string(),
                    name: name.to_string(),
                    graphic,
                    hue: 0,
                    weight: 1,
                })
                .map_err(|e| format!("{e:?}"))?;
            state
                .apply_command(GameCommand::SpawnItemIn {
                    item_type: item_type.to_string(),
                    container: pack,
                    at: Point3D::new(50, 50, 0),
                    amount: 1,
                    hue: None,
                })
                .map_err(|e| format!("{e:?}"))?
                .ok_or_else(|| "an item".to_string())
        };
        let poison = give(&mut state, "PoisonPotion", "poison potion", 0x0F0A)?;
        let lesser = give(
            &mut state,
            "LesserPoisonPotion",
            "lesser poison potion",
            0x0F0A,
        )?;
        let cure = give(
            &mut state,
            "GreaterCurePotion",
            "greater cure potion",
            0x0F07,
        )?;
        let spare = give(&mut state, "LesserCurePotion", "lesser cure potion", 0x0F07)?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let texts = |packets: &[ServerPacket]| -> Vec<String> {
            packets
                .iter()
                .filter_map(|packet| match packet {
                    ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let bar = |packets: &[ServerPacket]| {
            packets.iter().rev().find_map(|packet| match packet {
                ServerPacket::Healthbar {
                    serial,
                    color: HEALTHBAR_POISON,
                    value,
                } if *serial == taster => Some(*value),
                _ => None,
            })
        };
        sent(&mut rx);

        // Nothing to cure: the bottle stays.
        state.handle_double_click(session, spare, false).await;
        assert!(state.world.contains(spare));
        assert!(
            texts(&sent(&mut rx))
                .iter()
                .any(|t| t == "You are not poisoned.")
        );

        // The regular poison takes: felt over the head, a green bar at level 1 plus one.
        state.handle_double_click(session, poison, false).await;
        assert!(!state.world.contains(poison), "the bottle is used");
        assert_eq!(state.world.poison_of(taster), Some(1));
        let packets = sent(&mut rx);
        assert!(
            texts(&packets)
                .iter()
                .any(|t| t == "* You feel disoriented and nauseous! *")
        );
        assert_eq!(bar(&packets), Some(2));

        // Three pulses, each shown as damage.
        for _ in 0..poison::DELAY + 2 * poison::strength(1).interval + 1 {
            state.run_tick(0.05).await;
        }
        let packets = sent(&mut rx);
        let pulses = packets
            .iter()
            .filter(
                |packet| matches!(packet, ServerPacket::Damage { serial, .. } if *serial == taster),
            )
            .count();
        assert_eq!(pulses, 3, "a pulse at 3.5 s, then every 3 s");
        let hits = state
            .world
            .vitals_of(taster)
            .map_err(|e| e.to_string())?
            .hits;
        assert!(hits <= 200 - 3 * 5, "each pulse takes at least 5: {hits}");

        // A greater cure always beats a regular poison.
        state.handle_double_click(session, cure, false).await;
        assert_eq!(state.world.poison_of(taster), None);
        let packets = sent(&mut rx);
        assert!(
            texts(&packets)
                .iter()
                .any(|t| t == "You feel cured of poison!")
        );
        assert_eq!(bar(&packets), Some(0), "the bar is green no more");

        // A lesser poison left alone wears off after ten pulses.
        state.handle_double_click(session, lesser, false).await;
        assert_eq!(state.world.poison_of(taster), Some(0));
        for _ in 0..=poison::DELAY + 10 * poison::strength(0).interval {
            state.run_tick(0.05).await;
        }
        assert_eq!(state.world.poison_of(taster), None);
        let packets = sent(&mut rx);
        assert!(
            texts(&packets)
                .iter()
                .any(|t| t == "The poison seems to have worn off.")
        );
        assert_eq!(bar(&packets), Some(0));

        let db = state.db.as_ref().ok_or("a database")?;
        let logged: Vec<GameCommand> = db
            .commands_after(0)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|logged| logged.record.command)
            .collect();
        let count = |kind: fn(&GameCommand) -> bool| logged.iter().filter(|c| kind(c)).count();
        assert_eq!(count(|c| matches!(c, GameCommand::Poison { .. })), 2);
        assert_eq!(count(|c| matches!(c, GameCommand::PoisonDamage { .. })), 13);
        assert_eq!(count(|c| matches!(c, GameCommand::CurePoison { .. })), 2);
        Ok(())
    }

    /// RFC-0023 §11: a creature is born with what its rule says it is made of, and a rule that
    /// cannot be is refused before anything appears.
    #[test]
    fn a_creature_is_born_with_its_rule_stats() -> Result<(), String> {
        let (tx, _rx) = mpsc::channel(1);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world: EcsrWorld::new(),
                tick: 0,
            },
        );
        let at = Point3D::new(100, 100, 0);
        let cat = CreatureStats {
            hits: 6,
            stats: Stats {
                str_val: 9,
                dex_val: 35,
                int_val: 5,
            },
            damage: DamageRange { min: 1, max: 1 },
            skills: vec![(27, 40), (43, 50)],
        };
        let spawn = |stats| GameCommand::SpawnCreature {
            name: "a cat".to_string(),
            body: 0x00C9,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 4,
            temper: Temper::Calm,
            stats,
        };
        let serial = state
            .apply_command(spawn(Some(cat.clone())))
            .map_err(|e| format!("{e:?}"))?
            .ok_or("the cat's serial")?;
        let vitals = state.world.vitals_of(serial).map_err(|e| e.to_string())?;
        assert_eq!(
            (vitals.hits, vitals.hits_max, vitals.stam, vitals.stam_max),
            (6, 6, 35, 35)
        );
        assert_eq!((vitals.mana, vitals.mana_max), (5, 5));
        assert_eq!(
            state.world.stats_of(serial).map_err(|e| e.to_string())?,
            Some(cat.stats)
        );
        let skills = state.world.skills_of(serial).map_err(|e| e.to_string())?;
        assert_eq!(skills.get(43).map(|value| value.base), Some(50));
        assert_eq!(skills.get(27).map(|value| value.base), Some(40));
        assert_eq!(
            state
                .world
                .creature(serial)
                .and_then(|creature| creature.damage),
            Some(cat.damage)
        );

        let before = state.world.creatures().len();
        for bad in [
            CreatureStats {
                hits: 0,
                ..cat.clone()
            },
            CreatureStats {
                damage: DamageRange { min: 3, max: 2 },
                ..cat.clone()
            },
            CreatureStats {
                skills: vec![(200, 1)],
                ..cat.clone()
            },
        ] {
            assert_eq!(
                state.apply_command(spawn(Some(bad))),
                Err(CommandRejection::Failed)
            );
        }
        assert_eq!(state.world.creatures().len(), before, "nothing appeared");
        Ok(())
    }

    #[tokio::test]
    async fn a_master_mounts_its_horse_by_double_click_and_gets_off_again() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        state
            .handle_create_character(session, creation("Rider"))
            .await;
        let rider = *state
            .session_to_serial
            .get(&session)
            .ok_or("the rider is in the world")?;
        let me = state
            .world
            .mobile_snapshot(rider)
            .map_err(|e| e.to_string())?;
        let spawn = |name: &str, body: u16, dx: u16| GameCommand::SpawnCreature {
            name: name.to_string(),
            body,
            hue: 0,
            facet: me.facet,
            at: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            home: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            range: 4,
            temper: Temper::Calm,
            stats: None,
        };
        let horse = state
            .apply_command(spawn("a horse", 0x00C8, 3))
            .map_err(|e| format!("{e:?}"))?
            .ok_or("the horse's serial")?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let said = |packets: &[ServerPacket], text: &str| {
            packets.iter().any(
                |packet| matches!(packet, ServerPacket::UnicodeMessage { text: t, .. } if t == text),
            )
        };
        sent(&mut rx);

        // Someone else's horse, then one too far away.
        state.handle_double_click(session, horse, false).await;
        assert!(said(&sent(&mut rx), "You don't own that mount."));
        state
            .apply_command(GameCommand::Tame {
                tamer: rider,
                creature: horse,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::OrderPet {
                master: rider,
                pet: horse,
                order: uo_ecsr::PetOrder::Stay,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.handle_double_click(session, horse, false).await;
        assert!(said(&sent(&mut rx), "That is too far away."));

        // Next to it, the rider mounts: the horse leaves view and the rider wears it.
        state
            .apply_command(GameCommand::Teleport {
                mobile: rider,
                facet: me.facet,
                to: Point3D::new(me.pos.x + 2, me.pos.y, me.pos.z),
            })
            .map_err(|e| format!("{e:?}"))?;
        sent(&mut rx);
        state.handle_double_click(session, horse, false).await;
        let packets = sent(&mut rx);
        assert_eq!(state.world.ridden_by(horse), Some(rider));
        assert!(packets.contains(&ServerPacket::RemoveEntity { serial: horse }));
        assert!(packets.iter().any(|packet| matches!(
            packet,
            ServerPacket::WornItem { graphic: 0x3E9F, layer, mobile, .. }
                if *layer == Layer::Mount && *mobile == rider
        )));
        assert!(
            state
                .pending
                .iter()
                .filter_map(|entry| entry.command.as_ref())
                .any(|record| record.command
                    == GameCommand::Mount {
                        rider,
                        mount: horse
                    }),
            "mounting is logged"
        );
        let item = state.mount_item_of(rider).ok_or("the mount item")?;

        // Speech does not reach a ridden mount.
        state
            .handle_unicode_speech(
                session,
                0,
                0x34,
                3,
                "ENU".to_string(),
                "all come".to_string(),
            )
            .await;
        assert_eq!(state.world.pet_order(horse), Some(uo_ecsr::PetOrder::Stay));

        // Double-clicking oneself gets off, where the rider stands.
        sent(&mut rx);
        state.handle_double_click(session, rider, false).await;
        let packets = sent(&mut rx);
        assert_eq!(state.world.ridden_by(horse), None);
        assert!(packets.contains(&ServerPacket::RemoveEntity { serial: item }));
        let now = state
            .world
            .mobile_snapshot(rider)
            .map_err(|e| e.to_string())?;
        assert_eq!(
            state
                .world
                .mobile_snapshot(horse)
                .map_err(|e| e.to_string())?
                .pos,
            now.pos
        );
        // Not riding, it opens the paperdoll as before.
        state.handle_double_click(session, rider, false).await;
        assert!(
            sent(&mut rx)
                .iter()
                .any(|packet| matches!(packet, ServerPacket::OpenPaperdoll { .. }))
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_tamer_tames_a_horse_that_then_follows_it() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let (tx, mut rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig::default(),
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = SessionId(9);
        state.sessions.entry(session).or_default().account = Some(7);
        state
            .handle_create_character(session, creation("Tamer"))
            .await;
        let tamer = *state
            .session_to_serial
            .get(&session)
            .ok_or("the tamer is in the world")?;
        let me = state
            .world
            .mobile_snapshot(tamer)
            .map_err(|e| e.to_string())?;
        let mut skills = state.world.skills_of(tamer).map_err(|e| e.to_string())?;
        skills.0[usize::from(taming::ANIMAL_TAMING)].base = 1000;
        state
            .world
            .set_skills(tamer, skills)
            .map_err(|e| e.to_string())?;
        let spawn = |name: &str, body: u16, dx: u16| GameCommand::SpawnCreature {
            name: name.to_string(),
            body,
            hue: 0,
            facet: me.facet,
            at: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            home: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            range: 4,
            temper: Temper::Calm,
            stats: None,
        };
        let horse = state
            .apply_command(spawn("a horse", 0x00C8, 1))
            .map_err(|e| format!("{e:?}"))?
            .ok_or("the horse's serial")?;
        let daemon = state
            .apply_command(spawn("a daemon", 0x0009, 2))
            .map_err(|e| format!("{e:?}"))?
            .ok_or("the daemon's serial")?;
        let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
            let mut packets = Vec::new();
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    session: to,
                    packet,
                } = command
                    && to == session
                {
                    packets.push(packet);
                }
            }
            packets
        };
        let said = |packets: &[ServerPacket], text: &str| {
            packets.iter().any(
                |packet| matches!(packet, ServerPacket::UnicodeMessage { text: t, .. } if t == text),
            )
        };
        let cursor_of = |packets: &[ServerPacket]| {
            packets.iter().find_map(|packet| match packet {
                ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
                _ => None,
            })
        };
        let pick = |cursor: u32, serial: Serial| ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor,
            flags: 0,
            serial,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        };
        sent(&mut rx);

        // A daemon cannot be tamed.
        state
            .handle_use_skill(session, u16::from(taming::ANIMAL_TAMING))
            .await;
        let packets = sent(&mut rx);
        assert!(said(&packets, "Tame which animal?"));
        let cursor = cursor_of(&packets).ok_or("a target cursor")?;
        state
            .handle_target_response(session, pick(cursor, daemon))
            .await;
        assert!(said(&sent(&mut rx), "You can't tame that!"));

        // The horse is tamed after a few rounds of coaxing.
        state.tick += hiding::SKILL_DELAY_TICKS;
        state
            .handle_use_skill(session, u16::from(taming::ANIMAL_TAMING))
            .await;
        let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
        state
            .handle_target_response(session, pick(cursor, horse))
            .await;
        assert!(said(&sent(&mut rx), "You start to tame the creature."));
        let mut tamed = false;
        for _ in 0..(taming::ROUND_TICKS * u64::from(taming::MAX_ROUNDS)) {
            state.tick += 1;
            state.run_taming().await;
            if said(&sent(&mut rx), "It seems to accept you as master.") {
                tamed = true;
                break;
            }
        }
        assert!(tamed, "a grandmaster always tames a horse");
        assert_eq!(state.world.controlled_by(horse), Some(tamer));
        assert_eq!(
            state.world.pet_order(horse),
            Some(uo_ecsr::PetOrder::Follow(tamer))
        );
        assert!(
            state
                .pending
                .iter()
                .filter_map(|entry| entry.command.as_ref())
                .any(|record| record.command
                    == GameCommand::Tame {
                        tamer,
                        creature: horse
                    }),
            "taming is logged"
        );

        // A tamed animal cannot be tamed again.
        state.tick += hiding::SKILL_DELAY_TICKS;
        state
            .handle_use_skill(session, u16::from(taming::ANIMAL_TAMING))
            .await;
        let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
        state
            .handle_target_response(session, pick(cursor, horse))
            .await;
        assert!(said(&sent(&mut rx), "That animal looks tame already."));

        // The horse follows its master once it falls behind.
        for _ in 0..3 {
            state
                .apply_command(GameCommand::Move {
                    mobile: tamer,
                    direction: Direction::West,
                    running: false,
                })
                .map_err(|e| format!("{e:?}"))?;
        }
        let before = state
            .world
            .mobile_snapshot(horse)
            .map_err(|e| e.to_string())?
            .pos;
        for _ in 0..(creatures::STEP_PERIOD * 4) {
            state.tick += 1;
            state.run_creatures().await;
        }
        let after = state
            .world
            .mobile_snapshot(horse)
            .map_err(|e| e.to_string())?
            .pos;
        let master = state
            .world
            .mobile_snapshot(tamer)
            .map_err(|e| e.to_string())?
            .pos;
        assert!(after.x < before.x, "the horse walked west");
        assert!(after.chebyshev_distance(master) <= pets::FOLLOW_DISTANCE);

        // Orders by speech: by name (without its article) or to all.
        let say = |text: &str| text.to_string();
        state
            .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("Horse stay"))
            .await;
        assert_eq!(state.world.pet_order(horse), Some(uo_ecsr::PetOrder::Stay));
        state
            .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all guard"))
            .await;
        assert_eq!(state.world.pet_order(horse), Some(uo_ecsr::PetOrder::Guard));

        // A guarding horse turns on whoever fights its master.
        state
            .apply_command(GameCommand::Attack {
                mobile: daemon,
                target: Some(tamer),
            })
            .map_err(|e| format!("{e:?}"))?;
        state.tick += 1;
        state.run_creatures().await;
        assert_eq!(state.world.combatant(horse), Some(daemon));
        state
            .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all stop"))
            .await;
        assert_eq!(state.world.combatant(horse), None, "stop ends the fight");

        // `kill` asks whom, then sends the horse.
        sent(&mut rx);
        state
            .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all kill"))
            .await;
        let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
        state
            .handle_target_response(session, pick(cursor, daemon))
            .await;
        assert_eq!(state.world.combatant(horse), Some(daemon));
        assert_eq!(
            state.world.pet_order(horse),
            Some(uo_ecsr::PetOrder::Attack(daemon))
        );

        // Only a pet spoken to by name can be released.
        state
            .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all release"))
            .await;
        assert_eq!(state.world.controlled_by(horse), Some(tamer));
        state
            .handle_unicode_speech(
                session,
                0,
                0x34,
                3,
                "ENU".to_string(),
                say("a horse release"),
            )
            .await;
        assert_eq!(state.world.controlled_by(horse), None);
        assert_eq!(state.world.combatant(horse), None);
        Ok(())
    }
}
