//! A shard without sockets, for tests, replays and tools that drive it tick by tick.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};

use tokio::sync::mpsc;
use uo_db::WorldDb;
use uo_ecsr::{CommandRejection, EcsrWorld, GameCommand, WorldSnapshot};
use uo_net::NetCommand;
use uo_types::Serial;

use crate::boot::{compact, invalid_data, open_db, open_world};
use crate::config::ShardConfig;
use crate::minds::{
    BudgetMetrics, CalibratedChoiceProvider, MindBudgetConfig, RulesProvider, WakeMetrics,
};
use crate::state::{ActiveMindProvider, Persistence, ShardState, without_session_mobiles};

/// Deterministic headless shard driver exposing the real `ShardState` simulation and op-log
/// persistence loop without binding a TCP listener (used for tests and offline simulations).
pub struct HeadlessShard {
    pub(crate) state: ShardState,
    pub(crate) commands_rx: mpsc::Receiver<NetCommand>,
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
        let (floor, world, tick) = open_world(&config, db.as_mut(), recovery.as_ref())?;
        if let (Some(db), Some(retention)) = (db.as_mut(), config.history_retention) {
            compact(db, &retention);
        }
        let (tx, rx) = mpsc::channel(256);
        let state = ShardState::on(
            floor,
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

    /// Detonates a blast at `center` on `facet`, damaging walls within `radius` and scheduling
    /// top-down structural collapse for unsupported upper walls (RFC-0067 §7).
    pub async fn detonate_bomb(
        &mut self,
        facet: uo_types::Facet,
        center: uo_types::Point3D,
        radius: u16,
        base_damage: u32,
    ) -> crate::BlastReport {
        let coming_down = self.state.walls_coming_down();
        let mut report = self.state.detonate_bomb(facet, center, radius, base_damage);
        self.state.deliver_events().await;
        report.collapses_scheduled = self.state.walls_coming_down() - coming_down;
        report
    }

    /// Registers a `data/places/` building asleep as static map data with zero Flecs entities
    /// (RFC-0067 §7).
    ///
    /// # Errors
    /// Returns a message if `place_id` is unknown, invalid, or leaves the map.
    pub fn register_sleeping_building(
        &mut self,
        place_id: &str,
        facet: uo_types::Facet,
        origin: uo_types::Point3D,
        rotation: u8,
    ) -> Result<usize, String> {
        self.state
            .register_sleeping_building(place_id, facet, origin, rotation)
    }

    /// Injects smoke/heat at `at` on `facet`, waking a sleeping building only if covered
    /// (RFC-0067 §7).
    ///
    /// # Errors
    /// Returns a message if compiling or raising the sleeping building fails.
    pub fn inject_fire_at(
        &mut self,
        facet: uo_types::Facet,
        at: uo_types::Point3D,
        smoke_delta: u32,
        heat_delta_milli_c: i32,
    ) -> Result<Option<Serial>, String> {
        self.state
            .inject_fire_at(facet, at, smoke_delta, heat_delta_milli_c)
    }

    /// Snapshot of currently active ephemeral open-air plumes (Emenda 1 §3).
    #[must_use]
    pub fn outdoor_plumes(&self) -> Vec<crate::OutdoorPlume> {
        self.state.outdoor_plumes.values().copied().collect()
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

    /// Starts the broker of [`ShardConfig::minds`] on the runtime of the caller, as the live
    /// shard does as it boots. Without it, the townsfolk who think go by the rules.
    ///
    /// # Panics
    /// Outside a tokio runtime.
    pub fn connect_minds(&mut self) {
        let config = &self.state.config;
        let broker = config.minds.broker(config.tick_interval);
        self.state.thinkers.connect(broker.map(uo_mind::spawn));
    }

    /// What the shard measured since it was opened.
    #[must_use]
    pub fn metrics(&mut self) -> crate::ShardMetrics {
        self.state.metrics_snapshot()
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
    /// `run_minds`, `world.progress`, `run_planned`, `tick += 1`, `flush_tick`).
    pub async fn step_tick(&mut self, dt_secs: f32) {
        while self.commands_rx.try_recv().is_ok() {}
        self.state.run_tick(dt_secs).await;
    }

    /// Runs one deterministic structure maintenance and atmosphere step (RFC-0065 §4). Whoever is
    /// in there is hurt by [`Self::step_tick`] alone.
    pub fn run_structures(&mut self) {
        self.state.run_structures();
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

    /// Quantitative wake queue metrics from [`crate::MindScheduler`].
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
