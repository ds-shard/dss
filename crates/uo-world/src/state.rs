//! The shard's state: sessions, pending logins, persistence and the [`ShardState`] that
//! every system extends with its own `impl ShardState` block in its own module.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::warn;
use uo_data::ClientData;
use uo_db::{LogEntry, WorldDb};
use uo_ecsr::{CommandRejection, EcsrWorld, Fact, GameCommand, RelationTarget, WorldSnapshot};
use uo_net::{NetCommand, NetEvent, SessionId};
use uo_types::{Capabilities, ClientVersion, Facet, MoveSequence, Serial};

use crate::accounts::{PasswordCheck, PasswordDigest};
use crate::bearings::Intrusions;
use crate::breaches::Breaches;
use crate::config::ShardConfig;
use crate::content::Content;
use crate::creatures::{Wander, is_awake, places_of};
use crate::field_of_view::Lines;
use crate::floor1::KeptFloor;
use crate::fragment::{Reading, Readings};
use crate::login_guard::LoginGuard;
use crate::metrics::{LifeMetrics, ShardMetrics};
use crate::minds::thinkers::Thinkers;
use crate::minds::{
    CalibratedChoiceProvider, MindBudgetConfig, MindDecision, MindProvider, MindScheduler,
    ObservationDigest, RulesProvider,
};
use crate::pace::Pace;
use crate::routines::Routines;
use crate::speech::Breath;
use crate::windows::{Shown, Window};
use crate::{
    combat, crafting, essences, filling, food, gains, guards, harvest, healing, knockout, law,
    live_map, party, pets, poison, regen, taming, targeting, threat, trade, vendors, weather,
};

/// How long a relay `auth_id` handed out by `0xA0` may be used for the `0x91` game login.
pub(crate) const AUTH_ID_TTL: Duration = Duration::from_secs(30);

/// Player mobiles that live only as long as their session. They are never persisted (see
/// `without_session_mobiles`), so their facts stay out of the op-log; their commands do not.
/// The shard and the command replay filter facts with the same rules.
#[derive(Debug, Default)]
pub(crate) struct SessionMobiles(pub(crate) BTreeSet<Serial>);

impl SessionMobiles {
    pub(crate) fn insert(&mut self, serial: Serial) {
        self.0.insert(serial);
    }

    pub(crate) fn contains(&self, serial: &Serial) -> bool {
        self.0.contains(serial)
    }

    /// Starts tracking the mobile that an applied [`GameCommand::EnterWorld`] created.
    pub(crate) fn note(
        &mut self,
        command: &GameCommand,
        outcome: Result<Option<Serial>, CommandRejection>,
    ) {
        if let (GameCommand::EnterWorld { .. }, Ok(Some(serial))) = (command, outcome) {
            self.insert(serial);
        }
    }

    /// `facts` without those about session mobiles, which is what the op-log keeps. A session
    /// mobile's spawn is kept as a [`Fact::ReserveSerial`], so a world rebuilt from the log
    /// never hands its serial out again; its despawn ends its tracking.
    pub(crate) fn loggable(&mut self, facts: Vec<Fact>) -> Vec<Fact> {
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

#[derive(Debug, Clone)]
pub(crate) struct SessionState {
    pub(crate) username: String,
    pub(crate) client_version: ClientVersion,
    pub(crate) authenticated: bool,
    /// The logged-in account, with a database (RFC-0012); `None` for a guest.
    pub(crate) account: Option<u64>,
    /// Whether a password check for this session is running off the loop.
    pub(crate) checking_password: bool,
    /// The client's address, for the login limits.
    pub(crate) peer: Option<IpAddr>,
    /// Digest of the password the `0x80` login checked, handed on to the `0x91` (RFC-0012).
    pub(crate) login_digest: Option<PasswordDigest>,
    /// Character creations and deletions this connection had refused (RFC-0013 §5).
    pub(crate) refused_character_requests: u8,
    /// Wire movement sequence tracker (`255 -> 1` wrap; resets to `0` on `0x20` or `0x21`).
    pub(crate) expected_move_seq: MoveSequence,
    /// The steps its player may take, and those that wait for their tick (`pace.rs`).
    pub(crate) pace: Pace,
    /// Containers this client opened (`0x24`), which get `0x25` and `0x1D` as items move.
    pub(crate) open_containers: BTreeSet<Serial>,
    /// The banker this player asked for its bank box, while the box is open (RFC-0025 §3).
    pub(crate) bank_with: Option<Serial>,
    /// Capability bits the client announced after `0x91`; the first announcement counts.
    pub(crate) announced_capabilities: Option<Capabilities>,
    /// Capability bits the server answered with and uses on this session (RFC-0017 §3).
    pub(crate) capabilities: Capabilities,
    /// Whether the capability answer went out (once per connection).
    pub(crate) capabilities_answered: bool,
    /// The global light level this client was last sent (`0x4F`), once in the world.
    pub(crate) light: Option<u8>,
    /// The personal light level this client was last sent (`0x4E`).
    pub(crate) personal_light: u8,
    /// What breath its player has left to speak with (`speech.rs`).
    pub(crate) breath: Breath,
    /// Those in view this client was last told to draw as shapes (`senses.rs`).
    pub(crate) shapes: BTreeSet<Serial>,
    /// Those in view this client has on the screen, while the shard hides whom its player does
    /// not see (`field_of_view.rs`); empty otherwise.
    pub(crate) in_sight: BTreeSet<Serial>,
    /// Whether this client's player stood in the miasma's grey at its last light (RFC-0033 §1).
    pub(crate) grey: bool,
    /// The weather this client was last sent (`0x65`), `None` when it stands under no storm.
    pub(crate) weather: Option<weather::Weather>,
    /// Whether this client's player was told it is too big for the narrow passage before it, and
    /// has not stepped or turned since.
    pub(crate) told_too_big: bool,
    /// The windows of the shard's this client has open, as it was last told (RFC-0010 §2).
    pub(crate) windows: BTreeMap<Window, Shown>,
    /// The things whose tooltip this client asked for last, the newest at the end, each with the
    /// version it was sent (RFC-0010 §3).
    pub(crate) tooltips: Vec<(Serial, u32)>,
    /// BIM-lite buildings currently streamed to this session over `0xBF 0x4E5B` (RFC-0065 §5).
    pub(crate) known_bim_structures: BTreeSet<Serial>,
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
            pace: Pace::default(),
            open_containers: BTreeSet::new(),
            bank_with: None,
            announced_capabilities: None,
            capabilities: Capabilities::NONE,
            capabilities_answered: false,
            light: None,
            personal_light: 0,
            breath: Breath::default(),
            shapes: BTreeSet::new(),
            in_sight: BTreeSet::new(),
            grey: false,
            weather: None,
            told_too_big: false,
            windows: BTreeMap::new(),
            tooltips: Vec::new(),
            known_bim_structures: BTreeSet::new(),
        }
    }
}

impl SessionState {
    /// How dark it is for this client's player, by the lights it was last sent, once in the
    /// world ([`crate::sky::darkness`]).
    pub(crate) fn darkness(&self) -> Option<u8> {
        self.light
            .map(|global| crate::sky::darkness(global, self.personal_light))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PendingAuth {
    pub(crate) username: String,
    pub(crate) client_version: ClientVersion,
    /// The account whose password the `0x80` login checked, with a database.
    pub(crate) account: Option<u64>,
    /// Digest of that password: the `0x91` must carry the same one.
    pub(crate) digest: Option<PasswordDigest>,
    /// When the relay was handed out; it is good for [`AUTH_ID_TTL`].
    pub(crate) issued: Instant,
}

/// Something the shard loop applies between ticks, in arrival order.
#[derive(Debug)]
pub(crate) enum ShardEvent {
    /// A connection, packet or disconnection from `uo-net`.
    Net(NetEvent),
    /// A password check that finished off the loop.
    Password(PasswordCheck),
    /// A fragment stone's reading of the op-log that finished off the loop.
    Reading(Box<Reading>),
}

/// What the shard loop starts from: the database (if any), the world built on the shard
/// thread, and the tick that world is at.
pub(crate) struct Persistence {
    pub(crate) db: Option<WorldDb>,
    pub(crate) world: EcsrWorld,
    pub(crate) tick: u64,
}

pub(crate) struct ShardState {
    pub(crate) config: ShardConfig,
    pub(crate) local_addr: SocketAddr,
    pub(crate) advertise_ip: Ipv4Addr,
    pub(crate) world: EcsrWorld,
    pub(crate) db: Option<WorldDb>,
    pub(crate) sessions: BTreeMap<SessionId, SessionState>,
    pub(crate) pending_auth: BTreeMap<u32, PendingAuth>,
    pub(crate) session_to_serial: BTreeMap<SessionId, Serial>,
    pub(crate) serial_to_session: BTreeMap<Serial, SessionId>,
    pub(crate) commands_tx: mpsc::Sender<NetCommand>,
    /// Simulation clock: ticks completed since the world was created (RFC-0008 §1). Facts
    /// are logged with the number of the tick they happened in.
    pub(crate) tick: u64,
    /// The time that went by since the shard started, in ticks: those that ran and those skipped
    /// after a stall. What a client counts by itself is counted by this, not by [`Self::tick`].
    pub(crate) elapsed: u64,
    /// Player mobiles spawned for a session, whose facts are not logged.
    pub(crate) session_mobiles: SessionMobiles,
    /// The first tick whose batch could be neither appended nor covered by a checkpoint. While
    /// set, nothing is appended until a checkpoint is written again, and that checkpoint marks
    /// the ticks from this one on as lost from the history.
    pub(crate) lost_since: Option<u64>,
    /// The running tick's op-log batch: each applied command with the facts it caused, and the
    /// facts no command caused. Written at the end of the tick; empty without a database.
    pub(crate) pending: Vec<LogEntry>,
    /// Events received since the last tick, in arrival order, each with its arrival `seq`.
    pub(crate) inbox: VecDeque<(u64, ShardEvent)>,
    pub(crate) next_seq: u64,
    /// Accounts with a character in the world, and the game session playing it. One session
    /// per account (RFC-0012).
    pub(crate) online_accounts: BTreeMap<u64, SessionId>,
    /// Where finished password checks are sent; the loop owns the receiver.
    pub(crate) checks_tx: mpsc::UnboundedSender<PasswordCheck>,
    pub(crate) checks_rx: mpsc::UnboundedReceiver<PasswordCheck>,
    /// The fragment stones being read (RFC-0033 §3.2).
    pub(crate) readings: Readings,
    /// Limits on password checks and account creation (RFC-0012).
    pub(crate) login_guard: LoginGuard,
    /// Where each creature is walking to (RFC-0019). Not world state: never saved or logged.
    pub(crate) wander: Wander,
    /// When each fighter swings next (RFC-0023). Not world state: never saved or logged.
    pub(crate) combat: combat::Combat,
    /// What creatures make of whoever they fight (RFC-0051): never saved.
    pub(crate) threats: threat::Threats,
    /// The regeneration planner (RFC-0023 §10): never saved.
    pub(crate) regen: regen::Regen,
    /// The poison planner (RFC-0029): never saved.
    pub(crate) poisons: poison::Poisons,
    pub(crate) holds: crate::grapple::Holds,
    /// Bandages being applied (basic parity front 8): never saved.
    pub(crate) bandaging: healing::Bandaging,
    /// Tamings under way (RFC-0032): never saved.
    pub(crate) taming: taming::Taming,
    /// When each pet steps next (RFC-0032): never saved.
    pub(crate) pets: pets::Pets,
    /// Harvest banks and harvests under way (RFC-0028 §1): never saved.
    pub(crate) harvesting: harvest::Harvesting,
    /// Craft menus open and crafts under way (RFC-0028 §3): never saved.
    pub(crate) crafting: crafting::Crafting,
    /// The views of the ground still being sent (RFC-0021 §5): never saved.
    pub(crate) filling: filling::Filling,
    /// The land each client is being kept up to date with (RFC-0009 §8): never saved.
    pub(crate) live_land: live_map::LiveLand,
    /// The land the shard opened. [`ShardConfig::terrain`] is the one it stands on, whose first
    /// floor each cycle digs anew (`floor1::land_of`).
    pub(crate) opened_land: Option<Arc<ClientData>>,
    /// The content every rule of the Labyrinth's floors reads its places from: the one the last
    /// cycle opened with (RFC-0055, decision 4). What follows the build's instead (stats, loot,
    /// skills) is in [`ShardConfig::content`].
    pub(crate) floor_content: Arc<Content>,
    /// Why the next cycle does not open, while its plan cannot be saved.
    pub(crate) unbound: Option<crate::portals::Unbound>,
    /// The target cursor each session has out (basic parity front 8): never saved.
    pub(crate) targets: BTreeMap<SessionId, targeting::Pending>,
    /// Id of the last target cursor sent.
    pub(crate) next_cursor: u32,
    /// The tick each mobile may drink a heal potion again (basic parity front 8): never saved.
    pub(crate) potion_ready: BTreeMap<Serial, u64>,
    /// The tick each mobile may use a skill again (basic parity front 8): never saved.
    pub(crate) skill_ready: BTreeMap<Serial, u64>,
    /// The tick the players online next grow hungrier (basic parity front 8).
    pub(crate) next_hunger_decay: u64,
    /// When each stat last rolled to gain (RFC-0015 §5). Not world state: never saved or logged.
    pub(crate) stat_gains: gains::StatGains,
    /// Crimes, attacks and guard calls (RFC-0027). Not world state: never saved or logged.
    pub(crate) law: law::Law,
    /// The guards on duty and when each leaves (RFC-0027). Never saved.
    pub(crate) guards: guards::Guards,
    /// The secure trades open between players (RFC-0030 §1): never saved.
    pub(crate) trades: trade::Trades,
    /// Parties and invitations out (RFC-0030 §3): session state, never saved.
    pub(crate) parties: party::Parties,
    /// Executions being cast over downed explorers (RFC-0033 §6.1): planner state, never
    /// saved.
    pub(crate) executions: knockout::Executions,
    /// Essence active cast wind-ups and cooldowns (RFC-0033 §3.1): planner state, never saved.
    pub(crate) essence_casts: essences::EssenceCasts,
    /// What each vendor has left, by its place in `config.npcs` (RFC-0026 §4): never saved.
    pub(crate) vendor_stock: BTreeMap<usize, vendors::Stock>,
    /// The tick at which the spawner next tops the creature rules up.
    pub(crate) next_spawn_check: u64,
    /// The tick at which the shard next defines its item types and fills its placements.
    pub(crate) next_item_check: u64,
    /// When each door that stands open is due to shut (`doors.rs`); `None` until the shard hung
    /// them. Never saved: a door found open then is due anew.
    pub(crate) open_doors: Option<BTreeMap<Serial, u64>>,
    /// Whether configured BIM-lite structures have been raised on this shard boot.
    pub(crate) structures_booted: bool,
    /// What subsystems did this tick that others have yet to hear of (`events.rs`).
    pub(crate) domain_events: crate::events::DomainEvents,
    /// Queued top-down structural collapses awaiting their warning delay (RFC-0067 §7).
    pub(crate) pending_collapses: Vec<crate::collapse::PendingCollapse>,
    /// Buildings sleeping as static map data until fire/smoke wakes them (RFC-0067 §7).
    pub(crate) sleeping_buildings: Vec<crate::wake_sleep::SleepingBuilding>,
    /// Currently awake buildings mapped to their sleeping registry entry.
    pub(crate) woken_buildings: BTreeMap<Serial, crate::wake_sleep::WokenBuilding>,
    /// Ephemeral open-air smoke/heat sinks vented from open/breached exterior walls (Emenda 1 §3).
    pub(crate) outdoor_plumes: BTreeMap<(Facet, u16, u16, i8), crate::wake_sleep::OutdoorPlume>,
    /// Last tick each mobile received a fire/smoke warning message (RFC-0067 Cycle 22).
    pub(crate) fire_warned_at: BTreeMap<Serial, u64>,
    /// The houses of the city that burn or did (`city_fire.rs`); `None` until the shard looked
    /// which stand in the world.
    pub(crate) burnt_houses: Option<crate::city_fire::BurntHouses>,
    /// The walls of the city that were struck (`breaches.rs`); `None` until they are looked for.
    pub(crate) breaches: Option<Breaches>,
    /// Strangers who were told to leave a private room (`bearings.rs`).
    pub(crate) intrusions: Intrusions,
    /// The tick at which the shard next fills the tester's box.
    pub(crate) next_tester_box_check: u64,
    /// The tick at which the shard next looks at every player's light (RFC-0024 §2).
    pub(crate) next_light_check: u64,
    /// The players who are still to look again at whoever is in view, since the last such check
    /// (`sky.rs`).
    pub(crate) to_look: VecDeque<SessionId>,
    /// The lines of sight of the move being shown (`field_of_view.rs`).
    pub(crate) lines: Lines,
    /// The tick at which the shard next looks at every player's weather (RFC-0024 §3).
    pub(crate) next_weather_check: u64,
    /// What the shard measures about itself (RFC-0022). Write-only: the simulation never
    /// reads it.
    pub(crate) metrics: ShardMetrics,
    /// Pure fact-driven wake queue and protagonist homeostasis scheduler (RFC-0018).
    pub(crate) mind_scheduler: MindScheduler,
    /// Model-agnostic decision provider (RFC-0018 §4).
    pub(crate) mind_provider: ActiveMindProvider,
    /// The townsfolk who think, and what they are thinking about: never saved.
    pub(crate) thinkers: Thinkers,
    /// What the townsfolk are at, by the hour (`routines.rs`).
    pub(crate) routines: Routines,
    /// Maximum coalesced mind dispatches served per tick.
    pub(crate) mind_dispatch_per_tick: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum ActiveMindProvider {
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
    /// [`Self::on`] the floor `persistence` leaves it, for tests, which report no boot.
    #[cfg(test)]
    pub(crate) fn new(
        config: ShardConfig,
        local_addr: SocketAddr,
        advertise_ip: Ipv4Addr,
        commands_tx: mpsc::Sender<NetCommand>,
        persistence: Persistence,
    ) -> Self {
        let Persistence { db, world, .. } = &persistence;
        let kept = crate::boot::floor_of_the_cycle(&config, world, db.as_ref())
            .unwrap_or_else(|err| panic!("{err}"));
        Self::on(
            kept,
            config,
            local_addr,
            advertise_ip,
            commands_tx,
            persistence,
        )
    }

    /// The shard with the first floor `kept` from the running cycle
    /// ([`crate::boot::floor_of_the_cycle`]), or the one in `config`.
    pub(crate) fn on(
        kept: KeptFloor,
        mut config: ShardConfig,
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
        let opened_land = config.terrain.clone();
        let floor_content = kept.content.unwrap_or_else(|| Arc::clone(&config.content));
        if let Some(land) = kept.land {
            if !config.live_map {
                warn!(
                    "the first floor keeps the running cycle's shape, which clients that are \
                     sent no land have otherwise, until the next cycle"
                );
            }
            config.terrain = Some(land);
        }
        if config.explorers {
            // The Labyrinth's floors have their creatures (RFC-0033 §7, provisional), which
            // rise with each cycle (RFC-0043 §5).
            let rules = crate::floor1::rules_of_the_floors(&floor_content);
            config.creatures.extend(rules);
        }
        for area in &config.guarded {
            if law::is_labyrinth_facet(&world, area.facet) {
                warn!(
                    area = %area.name,
                    facet = ?area.facet,
                    "a guarded area on a Labyrinth floor: no guard answers there (RFC-0033)"
                );
            }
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
            elapsed: 0,
            session_mobiles: SessionMobiles::default(),
            lost_since: None,
            pending: Vec::new(),
            inbox: VecDeque::new(),
            next_seq: 0,
            online_accounts: BTreeMap::new(),
            checks_tx,
            checks_rx,
            readings: Readings::default(),
            login_guard: LoginGuard::default(),
            wander: Wander::default(),
            combat: combat::Combat::default(),
            threats: threat::Threats::default(),
            regen: regen::Regen::default(),
            poisons: poison::Poisons::default(),
            holds: crate::grapple::Holds::default(),
            bandaging: healing::Bandaging::default(),
            taming: taming::Taming::default(),
            pets: pets::Pets::default(),
            harvesting: harvest::Harvesting::default(),
            crafting: crafting::Crafting::default(),
            filling: filling::Filling::default(),
            live_land: live_map::LiveLand::default(),
            opened_land,
            floor_content,
            unbound: None,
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
            executions: knockout::Executions::default(),
            essence_casts: essences::EssenceCasts::default(),
            vendor_stock: BTreeMap::new(),
            next_spawn_check: 0,
            next_item_check: 0,
            open_doors: None,
            structures_booted: false,
            domain_events: crate::events::DomainEvents::default(),
            pending_collapses: Vec::new(),
            sleeping_buildings: Vec::new(),
            woken_buildings: BTreeMap::new(),
            outdoor_plumes: BTreeMap::new(),
            fire_warned_at: BTreeMap::new(),
            burnt_houses: None,
            breaches: None,
            intrusions: Intrusions::default(),
            next_tester_box_check: 0,
            next_light_check: 0,
            to_look: VecDeque::new(),
            lines: Lines::default(),
            next_weather_check: 0,
            metrics,
            mind_scheduler: MindScheduler::new(),
            mind_provider: ActiveMindProvider::Calibrated(CalibratedChoiceProvider::new(
                0x0018_2026,
                MindBudgetConfig::default(),
            )),
            thinkers: Thinkers::default(),
            routines: Routines::default(),
            mind_dispatch_per_tick: 16,
        }
    }

    /// A snapshot of the metrics with the gauges set from the world as it is now.
    pub(crate) fn metrics_snapshot(&mut self) -> ShardMetrics {
        let life = self.life();
        self.metrics.set_gauges(
            self.tick,
            self.sessions.len(),
            self.serial_to_session.len(),
            self.world.census(),
            life,
        );
        self.metrics.clone()
    }

    /// Who is up and fighting now.
    fn life(&self) -> LifeMetrics {
        let world = &self.world;
        let players = &self.serial_to_session;
        let places = places_of(world, players);
        let mut life = LifeMetrics::default();
        for (creature, _) in world.creatures() {
            let at = world.mobile_snapshot(creature);
            let awake = at.is_ok_and(|at| is_awake(&places, at.facet, at.pos));
            life.creatures_awake += u64::from(awake);
        }
        for (fighter, _) in world.combatants() {
            life.creatures_fighting += u64::from(world.creature(fighter).is_some());
            let up = players.contains_key(&fighter) && world.downed(fighter).is_none();
            life.players_fighting += u64::from(up);
        }
        let down = world.downed_mobiles().into_iter();
        life.players_down = down.map(|one| u64::from(players.contains_key(&one))).sum();
        life
    }
}

/// Whether `fact` concerns one of `mobiles` (as its subject or as a relation's target).
pub(crate) fn touches_any(fact: &Fact, mobiles: &BTreeSet<Serial>) -> bool {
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

/// Removes online players (and every relation touching them) from a snapshot.
///
/// Until characters are bound to accounts by an ECSR relation, a player mobile only lives as
/// long as its session, so persisting it would leave unowned bodies behind on reload.
pub(crate) fn without_session_mobiles(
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
