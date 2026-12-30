//! One simulated player (RFC-0022 §3): logs in, walks to its home, then wanders, pings and
//! talks while timing every answer the shard gives it.

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, watch};
use tokio::time::{Interval, MissedTickBehavior, interval_at, sleep};
use uo_protocol::{
    CharacterCreation, ClientPacket, LIVE_HASHES, LiveMap, MapHashes, ServerPacket,
    decode_server_packet,
};
use uo_smoke::WireClient;
use uo_types::{ClientVersion, Direction, Facet, Point3D, Serial};
use uo_world::Histogram;

use crate::hunt::{Hunt, in_reach};
use crate::scenario::{HuntSection, LoadSection, PortalSection};

/// Most moves a bot leaves unanswered before it waits instead of sending another, as a
/// client's fast-walk queue does.
pub const MAX_PENDING_MOVES: usize = 4;
/// Milliseconds between moves while a bot travels to its home, before measuring starts.
pub const TRAVEL_INTERVAL_MS: u64 = 100;
/// How long a bot keeps retrying a refused login before giving up.
const LOGIN_RETRY_LIMIT: u32 = 50;
/// Moves a hunting bot makes some other way after a refused step, to get round a wall.
const ASIDE: u8 = 3;
/// Longest silence from the shard a bot accepts once in the world.
const IDLE_READ_TIMEOUT: Duration = Duration::from_secs(600);

/// The first bytes of a map change: `0xBF`, its length (6) and subcommand 8.
const MAP_CHANGE_HEAD: [u8; 5] = [0xBF, 0x00, 0x06, 0x00, 0x08];
/// The facet the bots' characters are born on, where the plaza is.
const PLAZA_FACET: Facet = Facet::Felucca;

/// What the run is doing; every bot follows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Logging in and travelling home; nothing is recorded.
    Warmup,
    /// Every bot is home: those that hunt go down to the first floor. Still nothing is recorded.
    Descend,
    /// The measured window.
    Measure,
    /// Log out.
    Stop,
}

/// What a bot tells the runner on its way to steady state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotEvent {
    /// The bot is in the world after `login` (from its first connect to `0x55`).
    Entered {
        /// The bot.
        index: u32,
        /// Time from the first connect to `0x55` LoginComplete, retries included.
        login: Duration,
    },
    /// The bot stands at its home and starts its steady-state behaviour.
    Home {
        /// The bot.
        index: u32,
    },
    /// The bot went down to the floor it hunts on.
    Hunting {
        /// The bot.
        index: u32,
    },
    /// The bot stopped early.
    Failed {
        /// The bot.
        index: u32,
        /// Why.
        error: String,
    },
}

/// Everything one bot needs to know.
#[derive(Debug, Clone)]
pub struct BotPlan {
    /// Index among the run's bots, from 0.
    pub index: u32,
    /// The shard's login address.
    pub server: SocketAddr,
    /// Local address to connect from, so each bot looks like its own host.
    pub local_ip: Option<IpAddr>,
    /// The tile the bot wanders around.
    pub home: (u16, u16),
    /// When set, `home` is computed relative to the tile the bot spawns on (used on Rafdonia,
    /// whose plaza is not at `DEFAULT_SPAWN_POS`).
    pub home_offset: Option<(i32, i32)>,
    /// What the bot does.
    pub load: LoadSection,
    /// The Labyrinth's portals, when the scenario has the bots go through them.
    pub portals: Option<PortalSection>,
    /// The hunt the bots go on, when the scenario has one.
    pub hunt: Option<HuntSection>,
    /// How long the bot waits for each packet of its login.
    pub login_patience: Duration,
}

impl BotPlan {
    /// The account the bot logs in with; the shard creates it on first login.
    #[must_use]
    pub fn username(&self) -> String {
        format!("bench{}", self.index)
    }
}

/// What one bot (or, merged, every bot) saw during the measured window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BotStats {
    /// Bots counted in these stats.
    pub bots: u32,
    /// Login times, in microseconds (recorded at login, not only in the window).
    pub login_us: Histogram,
    /// Move request to `0x22`/`0x21` answer, in microseconds.
    pub move_rtt_us: Histogram,
    /// `0x73` ping to its echo, in microseconds.
    pub ping_rtt_us: Histogram,
    /// `0xAD` speech to the shard's `0xAE` echo of it, in microseconds.
    pub speech_rtt_us: Histogram,
    /// Moves sent.
    pub moves_sent: u64,
    /// Moves the shard accepted with `0x22` during the measured window.
    pub moves_accepted: u64,
    /// Moves the shard refused with `0x21`.
    pub move_rejects: u64,
    /// Moves not sent because [`MAX_PENDING_MOVES`] were unanswered.
    pub move_stalls: u64,
    /// Bytes received on the wire (Huffman-compressed).
    pub rx_bytes: u64,
    /// Packets received, by packet id.
    pub rx_packets: BTreeMap<u8, u64>,
    /// Bots that lost their connection during the window.
    pub disconnects: u64,
    /// Times a bot stepped onto the open Blue portal and arrived on the Labyrinth's first floor.
    pub blue_crossings: u64,
    /// The same through the Red portal.
    pub red_crossings: u64,
    /// The step onto a portal to the arrival (`0x20` after the map change), in microseconds.
    pub crossing_us: Histogram,
    /// Times a bot was sent back from the first floor to the plaza.
    pub expulsions: u64,
    /// Hunting bots that were on the first floor from the window's start to its end.
    pub hunters: u32,
}

impl BotStats {
    /// Adds `other` into `self`.
    pub fn merge(&mut self, other: &Self) {
        self.bots += other.bots;
        self.login_us.merge(&other.login_us);
        self.move_rtt_us.merge(&other.move_rtt_us);
        self.ping_rtt_us.merge(&other.ping_rtt_us);
        self.speech_rtt_us.merge(&other.speech_rtt_us);
        self.moves_sent += other.moves_sent;
        self.moves_accepted += other.moves_accepted;
        self.move_rejects += other.move_rejects;
        self.move_stalls += other.move_stalls;
        self.rx_bytes += other.rx_bytes;
        for (id, n) in &other.rx_packets {
            *self.rx_packets.entry(*id).or_insert(0) += n;
        }
        self.disconnects += other.disconnects;
        self.blue_crossings += other.blue_crossings;
        self.red_crossings += other.red_crossings;
        self.crossing_us.merge(&other.crossing_us);
        self.expulsions += other.expulsions;
        self.hunters += other.hunters;
    }

    /// All packets received.
    #[must_use]
    pub fn rx_packet_total(&self) -> u64 {
        self.rx_packets.values().sum()
    }
}

/// How a bot's run ended.
#[derive(Debug, Clone, Default)]
pub struct BotOutcome {
    /// Whether the bot reached the world.
    pub entered: bool,
    /// What it saw during the measured window.
    pub stats: BotStats,
    /// Why it stopped early, if it did.
    pub error: Option<String>,
}

/// Drives one bot until the phase reaches [`Phase::Stop`].
pub async fn run_bot(
    plan: BotPlan,
    mut phase: watch::Receiver<Phase>,
    events: mpsc::UnboundedSender<BotEvent>,
) -> BotOutcome {
    let index = plan.index;
    let started = Instant::now();
    let mut outcome = BotOutcome::default();
    let login = tokio::select! {
        r = login_with_retries(&plan) => r,
        () = wait_for_stop(&mut phase) => Err("stopped before entering the world".to_string()),
    };
    let entered = match login {
        Ok(entered) => entered,
        Err(error) => {
            let _ = events.send(BotEvent::Failed {
                index,
                error: error.clone(),
            });
            outcome.error = Some(error);
            return outcome;
        }
    };
    let login = started.elapsed();
    outcome.entered = true;
    outcome.stats.bots = 1;
    outcome.stats.login_us.record_duration(login);
    let _ = events.send(BotEvent::Entered { index, login });

    let mut bot = Bot::new(&plan, entered);
    if let Err(error) = bot.play(&mut phase, &events).await {
        if *phase.borrow() == Phase::Measure {
            bot.stats.disconnects += 1;
        }
        let _ = events.send(BotEvent::Failed {
            index,
            error: error.clone(),
        });
        outcome.error = Some(error);
    }
    bot.finish();
    outcome.stats.merge(&bot.stats);
    outcome.stats.bots = 1;
    outcome
}

async fn wait_for_stop(phase: &mut watch::Receiver<Phase>) {
    let _ = phase.wait_for(|p| *p == Phase::Stop).await;
}

/// The connection and state a bot has once in the world.
#[derive(Debug)]
struct Entered {
    client: WireClient,
    serial: Serial,
    pos: Point3D,
    facing: Direction,
}

async fn login_with_retries(plan: &BotPlan) -> Result<Entered, String> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match login(plan).await {
            Ok(entered) => return Ok(entered),
            Err(Login::Refused(why)) if attempt < LOGIN_RETRY_LIMIT => {
                // Busy password checks are refused, not queued (login_guard); back off.
                let wait = 50 * u64::from(attempt.min(20)) + u64::from(plan.index % 50);
                let _ = why;
                sleep(Duration::from_millis(wait)).await;
            }
            Err(Login::Refused(why) | Login::Failed(why)) => {
                return Err(format!("login failed after {attempt} attempts: {why}"));
            }
        }
    }
}

#[derive(Debug)]
enum Login {
    /// The shard refused this attempt; another may pass.
    Refused(String),
    /// Something is wrong that retrying will not fix.
    Failed(String),
}

impl From<String> for Login {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

/// The packets that show a hunting bot the creatures around it; no other bot decodes them.
const SIGHTS: [u8; 3] = [0x1D, 0x77, 0x78];

/// The next frame and its decoded packet, decoding only the packets the bot reads: those every
/// bot does, and those of `besides`.
async fn next_frame(
    client: &mut WireClient,
    besides: &[u8],
) -> Result<(u8, Option<ServerPacket>), String> {
    let frame = client.next_raw_frame().await?;
    let id = frame.first().copied().unwrap_or(0);
    let wanted = matches!(
        id,
        0x1B | 0x20
            | 0x21
            | 0x22
            | 0x3F
            | 0x53
            | 0x55
            | 0x73
            | 0x82
            | 0x8C
            | 0xA8
            | 0xA9
            | 0xAE
            | 0xBD
    ) || besides.contains(&id)
        || frame.starts_with(&MAP_CHANGE_HEAD);
    if !wanted {
        return Ok((id, None));
    }
    let pkt = decode_server_packet(&frame, client.version())
        .map_err(|e| format!("failed to decode server packet 0x{id:02X}: {e}"))?;
    if matches!(pkt, ServerPacket::ClientVersionRequest) {
        let version = client.version().to_string();
        client
            .send_packet(&ClientPacket::ClientVersionReport { version })
            .await?;
    }
    Ok((id, Some(pkt)))
}

async fn login(plan: &BotPlan) -> Result<Entered, Login> {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let username = plan.username();
    let password = username.clone();
    let seed = match plan.local_ip {
        Some(IpAddr::V4(ip)) => u32::from(ip),
        _ => u32::from(Ipv4Addr::LOCALHOST),
    };

    let mut client = WireClient::connect_from(plan.server, plan.local_ip, version).await?;
    client.set_read_timeout(plan.login_patience);
    client
        .send_packet(&ClientPacket::SeedExtended { seed, version })
        .await?;
    client
        .send_packet(&ClientPacket::AccountLogin {
            username: username.clone(),
            password: password.clone(),
            next_login_key: 0,
        })
        .await?;
    loop {
        match next_frame(&mut client, &[]).await? {
            (_, Some(ServerPacket::ServerList { .. })) => break,
            (_, Some(ServerPacket::AccountLoginRejected { reason })) => {
                return Err(Login::Refused(format!("0x82 {reason:?} at 0x80")));
            }
            _ => {}
        }
    }
    client
        .send_packet(&ClientPacket::SelectServer { shard_index: 0 })
        .await?;
    let (address, port, auth_id) = loop {
        match next_frame(&mut client, &[]).await? {
            (
                _,
                Some(ServerPacket::PlayServerRelay {
                    address,
                    port,
                    auth_id,
                }),
            ) => break (address, port, auth_id),
            (_, Some(ServerPacket::AccountLoginRejected { reason })) => {
                return Err(Login::Refused(format!("0x82 {reason:?} at 0xA0")));
            }
            _ => {}
        }
    };
    client.shutdown().await;

    let mut client =
        WireClient::connect_from(SocketAddr::from((address, port)), plan.local_ip, version).await?;
    client.set_read_timeout(plan.login_patience);
    let hello = uo_protocol::encode_client_packet(&ClientPacket::GameServerLogin {
        auth_id,
        username,
        password,
    })
    .map_err(|e| format!("failed to encode 0x91: {e}"))?;
    let mut bytes = auth_id.to_be_bytes().to_vec();
    bytes.extend_from_slice(&hello);
    client.write_raw(&bytes).await?;
    client.enable_huffman();

    let existing = loop {
        match next_frame(&mut client, &[]).await? {
            (_, Some(ServerPacket::CharacterList { characters, .. })) => {
                break characters
                    .iter()
                    .zip(0u32..)
                    .find(|(c, _)| !c.name.is_empty())
                    .map(|(c, slot)| (c.name.clone(), slot));
            }
            (_, Some(ServerPacket::AccountLoginRejected { reason })) => {
                return Err(Login::Refused(format!("0x82 {reason:?} at 0x91")));
            }
            _ => {}
        }
    };
    match existing {
        Some((name, slot)) => {
            client
                .send_packet(&ClientPacket::LoginCharacter {
                    name,
                    client_flags: 0x0000_001F,
                    slot,
                    client_ip: seed,
                })
                .await?;
        }
        None => {
            client
                .send_packet(&ClientPacket::CreateCharacter(bot_character(
                    plan.index,
                    seed,
                    plan.hunt.is_some(),
                )))
                .await?;
        }
    }
    let mut confirm = None;
    loop {
        match next_frame(&mut client, &[]).await? {
            (
                _,
                Some(ServerPacket::LoginConfirm {
                    serial,
                    pos,
                    direction,
                    ..
                }),
            ) => confirm = Some((serial, pos, direction)),
            (_, Some(ServerPacket::LoginComplete)) => break,
            (_, Some(ServerPacket::PopupMessage { popup })) => {
                return Err(Login::Failed(format!(
                    "the shard refused the character: {popup:?}"
                )));
            }
            _ => {}
        }
    }
    let (serial, pos, facing) =
        confirm.ok_or_else(|| "0x55 LoginComplete came before 0x1B LoginConfirm".to_string())?;
    client.set_read_timeout(IDLE_READ_TIMEOUT);
    Ok(Entered {
        client,
        serial,
        pos,
        facing,
    })
}

/// The character a bot makes: a swordsman, armed by the shard, if it is to `fight`.
fn bot_character(index: u32, client_ip: u32, fight: bool) -> CharacterCreation {
    // Swordsmanship, Tactics and Healing, by the numbers the creation screen has for them.
    let (strength, dexterity, skills) = if fight {
        (60, 20, vec![(40, 50), (27, 40), (17, 30), (0, 0)])
    } else {
        (45, 35, vec![(1, 50), (2, 50), (3, 0), (4, 0)])
    };
    CharacterCreation {
        name: character_name(index),
        client_flags: 0x0000_001F,
        strength,
        dexterity,
        intelligence: 10,
        skills,
        skin_hue: 1020,
        hair_graphic: 0x203B,
        hair_hue: 1120,
        client_ip,
        ..CharacterCreation::default()
    }
}

/// A name the shard accepts (letters only): `Bench` and the index in base-26 letters.
fn character_name(index: u32) -> String {
    let mut letters = Vec::new();
    let mut n = index;
    loop {
        letters.push(b'a' + u8::try_from(n % 26).unwrap_or(0));
        n /= 26;
        if n == 0 {
            break;
        }
    }
    letters.reverse();
    if let Some(first) = letters.first_mut() {
        first.make_ascii_uppercase();
    }
    format!("Bench {}", String::from_utf8_lossy(&letters))
}

/// Small deterministic generator, so two runs of a scenario make the same choices.
#[derive(Debug, Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u32) -> Self {
        Self(u64::from(seed).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A value in `-range..=range`.
    fn offset(&mut self, range: u16) -> i32 {
        let span = u64::from(range) * 2 + 1;
        i32::try_from(self.next() % span).unwrap_or(0) - i32::from(range)
    }
}

/// The direction of one step from `from` toward `to`, or `None` when already there.
fn step_toward(from: (u16, u16), to: (u16, u16)) -> Option<Direction> {
    let dx = i32::from(to.0) - i32::from(from.0);
    let dy = i32::from(to.1) - i32::from(from.1);
    Some(match (dx.signum(), dy.signum()) {
        (0, 0) => return None,
        (0, -1) => Direction::North,
        (1, -1) => Direction::Right,
        (1, 0) => Direction::East,
        (1, 1) => Direction::Down,
        (0, 1) => Direction::South,
        (-1, 1) => Direction::Left,
        (-1, 0) => Direction::West,
        _ => Direction::Up,
    })
}

/// [`step_toward`], going clockwise round the tile to keep off.
fn step_round(from: (u16, u16), to: (u16, u16), kept_off: Option<(u16, u16)>) -> Option<Direction> {
    let toward = step_toward(from, to)?;
    if kept_off == Some(step(from, toward)) {
        let (aside, _) = Direction::from_wire((toward.to_wire(false) + 1) & 0x07);
        return Some(aside);
    }
    Some(toward)
}

/// The tile one step from `from` toward `direction`.
fn step(from: (u16, u16), direction: Direction) -> (u16, u16) {
    let (dx, dy) = direction.delta();
    (add(from.0, i32::from(dx)), add(from.1, i32::from(dy)))
}

/// `tile`, or the one south of it when it is the tile to keep off.
fn beside(tile: (u16, u16), kept_off: Option<(u16, u16)>) -> (u16, u16) {
    if kept_off == Some(tile) {
        (tile.0, add(tile.1, 1))
    } else {
        tile
    }
}

fn add(coord: u16, delta: i32) -> u16 {
    u16::try_from((i32::from(coord) + delta).max(0)).unwrap_or(u16::MAX)
}

/// The bot once in the world.
#[derive(Debug)]
struct Bot {
    index: u32,
    load: LoadSection,
    client: WireClient,
    serial: Serial,
    pos: (u16, u16),
    facing: Direction,
    home: (u16, u16),
    /// The tile it wanders around: its home, or where it arrived on the first floor.
    around: (u16, u16),
    target: (u16, u16),
    at_home: bool,
    portals: Option<PortalSection>,
    hunting: Option<HuntSection>,
    hunt: Hunt,
    /// Whether the hunting bots were told to go down.
    descends: bool,
    /// Whether the bot has told the runner it is hunting on the floor.
    hunted: bool,
    /// Whether it stands on the first floor with its sword still sheathed.
    sheathed: bool,
    /// Steps still to take out of the way of what stopped it, and where to.
    aside: (u8, Direction),
    /// Whether the next errand on the plaza is to the bot's portal, or a stroll.
    portal_next: bool,
    /// The map the bot is on, and the one a map change just announced: the `0x20` that follows
    /// says where on it.
    facet: Facet,
    announced: Option<Facet>,
    /// The last step the shard accepted: when it was sent and the tile it led to.
    stepped: Option<(Instant, (u16, u16))>,
    rng: Rng,
    seq: u8,
    /// Moves not answered yet, by sequence: when each was sent and the tile it leads to.
    pending_moves: [Option<(Instant, (u16, u16))>; 256],
    pending_pings: [Option<Instant>; 256],
    ping_seq: u8,
    speech: VecDeque<(String, Instant)>,
    speech_n: u64,
    measuring: bool,
    /// When the window opened: replies to requests sent before it are not timed.
    measure_from: Option<Instant>,
    rx_bytes_at_start: u64,
    stats: BotStats,
}

impl Bot {
    fn new(plan: &BotPlan, entered: Entered) -> Self {
        let pos = (entered.pos.x, entered.pos.y);
        let home = match (plan.hunt, plan.home_offset) {
            // It waits where it is born.
            (Some(_), _) => pos,
            (None, Some((dx, dy))) => beside(
                (add(pos.0, dx), add(pos.1, dy)),
                plan.portals.map(|p| p.other(plan.index)),
            ),
            (None, None) => beside(plan.home, plan.portals.map(|p| p.other(plan.index))),
        };
        Self {
            index: plan.index,
            load: plan.load,
            client: entered.client,
            serial: entered.serial,
            pos,
            facing: entered.facing,
            home,
            around: home,
            target: home,
            at_home: false,
            portals: plan.portals,
            hunting: plan.hunt,
            hunt: Hunt::default(),
            descends: false,
            hunted: false,
            sheathed: true,
            aside: (0, Direction::North),
            portal_next: true,
            facet: PLAZA_FACET,
            announced: None,
            stepped: None,
            rng: Rng::new(plan.index),
            seq: 0,
            pending_moves: [None; 256],
            pending_pings: [None; 256],
            ping_seq: 0,
            speech: VecDeque::new(),
            speech_n: 0,
            measuring: false,
            measure_from: None,
            rx_bytes_at_start: 0,
            stats: BotStats::default(),
        }
    }

    fn timer(&mut self, period_ms: u64) -> Option<Interval> {
        if period_ms == 0 {
            return None;
        }
        let period = Duration::from_millis(period_ms);
        let jitter = Duration::from_millis(self.rng.next() % period_ms);
        let mut timer = interval_at(tokio::time::Instant::now() + jitter, period);
        timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Some(timer)
    }

    async fn play(
        &mut self,
        phase: &mut watch::Receiver<Phase>,
        events: &mpsc::UnboundedSender<BotEvent>,
    ) -> Result<(), String> {
        let mut travel = self.timer(TRAVEL_INTERVAL_MS);
        let mut moves = None;
        let mut pings = self.timer(self.load.ping_interval_ms);
        let mut talk = self.timer(self.load.speech_interval_ms);
        if self.at_home_now() {
            self.reach_home(events);
            travel = None;
            moves = self.timer(self.load.move_interval_ms);
        }
        let besides: &[u8] = if self.hunting.is_some() { &SIGHTS } else { &[] };
        loop {
            tokio::select! {
                frame = next_frame(&mut self.client, besides) => {
                    let (id, pkt) = frame?;
                    if let Some(ServerPacket::LiveMap(LiveMap::AskHashes { facet, block })) = pkt {
                        self.tell_hashes(facet, block).await?;
                    }
                    self.on_packet(id, pkt);
                    if self.is_hunting() && !self.hunted {
                        self.hunted = true;
                        let _ = events.send(BotEvent::Hunting { index: self.index });
                    }
                    // Its way home led over an open portal: it is part of the crowd already.
                    if travel.is_some() && self.facet != PLAZA_FACET {
                        self.reach_home(events);
                        travel = None;
                        moves = self.timer(self.load.move_interval_ms);
                    }
                }
                _ = tick(&mut travel) => {
                    self.send_move().await?;
                    if self.at_home_now() {
                        self.reach_home(events);
                        travel = None;
                        moves = self.timer(self.load.move_interval_ms);
                    }
                }
                _ = tick(&mut moves) => self.send_move().await?,
                _ = tick(&mut pings) => self.send_ping().await?,
                _ = tick(&mut talk) => self.send_speech().await?,
                changed = phase.changed() => {
                    let now = if changed.is_ok() { *phase.borrow_and_update() } else { Phase::Stop };
                    match now {
                        Phase::Warmup => {}
                        Phase::Descend => self.descends = true,
                        Phase::Measure => self.start_measuring(),
                        Phase::Stop => return Ok(()),
                    }
                }
            }
        }
    }

    fn at_home_now(&self) -> bool {
        self.pos == self.home
    }

    fn reach_home(&mut self, events: &mpsc::UnboundedSender<BotEvent>) {
        if !self.at_home {
            self.at_home = true;
            let _ = events.send(BotEvent::Home { index: self.index });
        }
    }

    fn start_measuring(&mut self) {
        self.measuring = true;
        self.measure_from = Some(Instant::now());
        self.rx_bytes_at_start = self.client.wire_bytes_received();
        self.stats.hunters = u32::from(self.is_hunting());
    }

    /// Whether the bot stands on the first floor to hunt.
    fn is_hunting(&self) -> bool {
        self.hunting.is_some() && self.facet != PLAZA_FACET
    }

    fn finish(&mut self) {
        if !self.is_hunting() {
            self.stats.hunters = 0;
        }
        if self.measuring {
            self.stats.rx_bytes = self
                .client
                .wire_bytes_received()
                .saturating_sub(self.rx_bytes_at_start);
        }
    }

    /// Whether a reply to a request sent at `sent` belongs to the window: sent inside it.
    fn timed(&self, sent: Instant) -> bool {
        self.measure_from.is_some_and(|from| sent >= from)
    }

    fn on_packet(&mut self, id: u8, pkt: Option<ServerPacket>) {
        let now = Instant::now();
        if self.measuring {
            *self.stats.rx_packets.entry(id).or_insert(0) += 1;
        }
        match pkt {
            Some(ServerPacket::MoveAck { sequence, .. }) => {
                if let Some((sent, to)) = self.pending_moves[usize::from(sequence)].take() {
                    self.stepped = Some((sent, to));
                    self.hunt.stepped();
                    if self.timed(sent) {
                        self.stats.moves_accepted += 1;
                        self.stats.move_rtt_us.record_duration(now - sent);
                    }
                }
            }
            Some(ServerPacket::MapChange { facet }) => {
                self.announced = Some(facet);
                self.hunt.arrive();
            }
            Some(
                ServerPacket::MobileIncoming {
                    serial, body, pos, ..
                }
                | ServerPacket::MobileMoving {
                    serial, body, pos, ..
                },
            ) => self.hunt.see(serial, body, (pos.x, pos.y)),
            Some(ServerPacket::RemoveEntity { serial }) => self.hunt.lose(serial),
            Some(ServerPacket::DrawGamePlayer {
                serial,
                pos,
                direction,
                ..
            }) if serial == self.serial => {
                // The shard put the bot somewhere: the sequence starts again on both sides.
                self.pending_moves = [None; 256];
                self.seq = 0;
                self.pos = (pos.x, pos.y);
                self.facing = direction;
                if let Some(facet) = self.announced.take()
                    && facet != self.facet
                {
                    self.arrive_on(facet, now);
                }
            }
            Some(ServerPacket::MoveReject {
                sequence,
                pos,
                direction,
            }) => {
                if let Some((sent, _)) = self.pending_moves[usize::from(sequence)].take()
                    && self.timed(sent)
                {
                    self.stats.move_rtt_us.record_duration(now - sent);
                    self.stats.move_rejects += 1;
                }
                // A reject resets the sequence and every move still in flight.
                self.pending_moves = [None; 256];
                self.seq = 0;
                self.pos = (pos.x, pos.y);
                self.facing = direction;
                if self.is_hunting() {
                    self.hunt.step_refused(now);
                }
                let aside = u8::try_from(self.rng.next() % 8).unwrap_or(0);
                self.aside = (ASIDE, Direction::from_wire(aside).0);
                if !self.is_hunting() && self.hunting.is_none() && self.portals.is_none() {
                    self.target = self.next_target();
                }
            }
            Some(ServerPacket::PingAck { sequence }) => {
                if let Some(sent) = self.pending_pings[usize::from(sequence)].take()
                    && self.timed(sent)
                {
                    self.stats.ping_rtt_us.record_duration(now - sent);
                }
            }
            Some(ServerPacket::UnicodeMessage { serial, text, .. }) if serial == self.serial => {
                if let Some(at) = self.speech.iter().position(|(said, _)| text.contains(said))
                    && let Some((_, sent)) = self.speech.remove(at)
                    && self.timed(sent)
                {
                    self.stats.speech_rtt_us.record_duration(now - sent);
                }
            }
            _ => {}
        }
    }

    /// The bot stands on another map: it went down through the portal it last stepped onto, or
    /// the first floor sent it back.
    fn arrive_on(&mut self, facet: Facet, now: Instant) {
        let left = std::mem::replace(&mut self.facet, facet);
        self.target = self.pos;
        if facet == PLAZA_FACET {
            self.around = self.home;
            self.portal_next = true;
            self.stats.expulsions += u64::from(self.measuring);
            return;
        }
        self.around = self.pos;
        let (Some(portals), Some((sent, to))) = (self.portals, self.stepped) else {
            return;
        };
        if left != PLAZA_FACET || !self.measuring {
            return;
        }
        if to == portals.blue {
            self.stats.blue_crossings += 1;
        } else if to == portals.red {
            self.stats.red_crossings += 1;
        } else {
            return;
        }
        if self.timed(sent) {
            self.stats.crossing_us.record_duration(now - sent);
        }
    }

    /// Where the bot goes next: on the plaza, by turns to its portal and to a tile around its
    /// home; anywhere else, to a tile around where it arrived.
    fn next_target(&mut self) -> (u16, u16) {
        if let Some(portals) = self.portals
            && self.facet == PLAZA_FACET
        {
            let to_portal = self.portal_next;
            self.portal_next = !to_portal;
            if to_portal {
                return portals.own(self.index);
            }
        }
        let wander = self.load.wander;
        let stroll = (
            add(self.around.0, self.rng.offset(wander)),
            add(self.around.1, self.rng.offset(wander)),
        );
        beside(stroll, self.kept_off())
    }

    /// The tile the bot never steps on: on the plaza, the portal that is not its own.
    fn kept_off(&self) -> Option<(u16, u16)> {
        let portals = self.portals.filter(|_| self.facet == PLAZA_FACET)?;
        Some(portals.other(self.index))
    }

    async fn send_move(&mut self) -> Result<(), String> {
        let pending = self.pending_moves.iter().filter(|p| p.is_some()).count();
        if pending >= MAX_PENDING_MOVES {
            if self.measuring {
                self.stats.move_stalls += 1;
            }
            return Ok(());
        }
        if let Some(hunting) = self.hunting {
            if !self.is_hunting() {
                if !self.descends {
                    return Ok(());
                }
                self.target = hunting.portal;
            } else if !self.go_for_a_foe().await? {
                return Ok(());
            }
        }
        let direction = match step_round(self.pos, self.target, self.kept_off()) {
            _ if self.aside.0 > 0 => {
                self.aside.0 -= 1;
                self.aside.1
            }
            Some(direction) => direction,
            None => {
                self.target = self.next_target();
                match step_round(self.pos, self.target, self.kept_off()) {
                    Some(direction) => direction,
                    None => return Ok(()),
                }
            }
        };
        let sequence = self.seq;
        self.client
            .send_packet(&ClientPacket::MoveRequest {
                direction,
                running: self.load.running,
                sequence,
                fastwalk_key: 0,
            })
            .await?;
        let sent = Instant::now();
        self.seq = if sequence == u8::MAX { 1 } else { sequence + 1 };
        if self.measuring {
            self.stats.moves_sent += 1;
        }
        // A move toward the way the bot faces is a step; any other only turns it.
        if direction == self.facing {
            self.pos = step(self.pos, direction);
        } else {
            self.facing = direction;
        }
        self.pending_moves[usize::from(sequence)] = Some((sent, self.pos));
        Ok(())
    }

    /// Has the bot draw its sword, and attack and head for the nearest creature it sees. Returns
    /// whether it moves now: not in reach of its foe, nor while it gets no further.
    async fn go_for_a_foe(&mut self) -> Result<bool, String> {
        let now = Instant::now();
        if std::mem::take(&mut self.sheathed) {
            let draw = ClientPacket::WarModeRequest { war_mode: true };
            self.client.send_packet(&draw).await?;
        }
        if let Some((serial, at)) = self.hunt.foe(self.pos) {
            if self.hunt.asks(now) {
                let attack = ClientPacket::AttackRequest { serial };
                self.client.send_packet(&attack).await?;
            }
            if in_reach(self.pos, at) {
                return Ok(false);
            }
            self.target = at;
        }
        Ok(!self.hunt.stands(now))
    }

    /// Answers a question about the land around the bot as a client that has other land there:
    /// each cycle digs the first floor anew, so every client that comes down is sent it.
    async fn tell_hashes(&mut self, facet: Facet, block: u32) -> Result<(), String> {
        let hashes = [0; LIVE_HASHES];
        let answer = ClientPacket::MapHashes(MapHashes {
            facet,
            block,
            hashes,
        });
        self.client.send_packet(&answer).await?;
        Ok(())
    }

    async fn send_ping(&mut self) -> Result<(), String> {
        self.ping_seq = self.ping_seq.wrapping_add(1);
        let sequence = self.ping_seq;
        self.client
            .send_packet(&ClientPacket::Ping { sequence })
            .await?;
        self.pending_pings[usize::from(sequence)] = Some(Instant::now());
        Ok(())
    }

    async fn send_speech(&mut self) -> Result<(), String> {
        self.speech_n += 1;
        let text = format!("bench {} says {}", self.index, self.speech_n);
        self.client
            .send_packet(&ClientPacket::UnicodeSpeechRequest {
                speech_type: 0x00,
                hue: 0x03B2,
                font: 0x0003,
                lang: "ENU".to_string(),
                keywords: Vec::new(),
                text: text.clone(),
            })
            .await?;
        if self.speech.len() >= 16 {
            self.speech.pop_front();
        }
        self.speech.push_back((text, Instant::now()));
        Ok(())
    }
}

/// Waits for the timer's next tick, or forever when there is no timer.
async fn tick(timer: &mut Option<Interval>) {
    match timer {
        Some(timer) => {
            timer.tick().await;
        }
        None => std::future::pending::<()>().await,
    }
}

/// Grid offset `(dx, dy)` for bot `index` of `bots`, spaced `spread` tiles apart.
#[must_use]
pub fn home_offset(index: u32, bots: u32, spread: u16) -> (i32, i32) {
    let mut side = 1u32;
    while side * side < bots {
        side += 1;
    }
    let half = i32::try_from(side / 2).unwrap_or(0);
    let col = i32::try_from(index % side).unwrap_or(0) - half;
    let row = i32::try_from(index / side).unwrap_or(0) - half;
    let spread = i32::from(spread);
    (col * spread, row * spread)
}

/// Where bot `index` of `bots` lives: a square grid `spread` tiles apart, centred on `spawn`.
#[must_use]
pub fn home_of(index: u32, bots: u32, spread: u16, spawn: (u16, u16)) -> (u16, u16) {
    let (dx, dy) = home_offset(index, bots, spread);
    (add(spawn.0, dx), add(spawn.1, dy))
}

/// The loopback address bot `index` connects from: `127.x.y.z`, skipping `127.0.0.0/24`'s
/// first address and every `.0`/`.255`, so each bot is its own host to the login guard.
#[must_use]
pub fn loopback_for(index: u32) -> IpAddr {
    let n = index + 2;
    let host = n % 254 + 1;
    let rest = n / 254;
    let [_, _, b, c] = rest.to_be_bytes();
    IpAddr::V4(Ipv4Addr::new(127, b, c, u8::try_from(host).unwrap_or(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homes_form_a_centred_grid() {
        let spawn = (1495, 1629);
        assert_eq!(home_of(0, 1, 40, spawn), spawn);
        assert_eq!(home_of(0, 100, 40, spawn), (1295, 1429));
        assert_eq!(home_of(99, 100, 40, spawn), (1655, 1789));
        assert_eq!(home_of(7, 100, 0, spawn), spawn);
    }

    #[test]
    fn character_names_are_letters_only() {
        assert_eq!(character_name(0), "Bench A");
        assert_eq!(character_name(27), "Bench Bb");
        assert!(
            (0..5_000)
                .map(character_name)
                .all(|n| n.chars().all(|c| c.is_ascii_alphabetic() || c == ' '))
        );
    }

    #[test]
    fn steps_point_at_the_target() {
        assert_eq!(step_toward((5, 5), (5, 5)), None);
        assert_eq!(step_toward((5, 5), (9, 5)), Some(Direction::East));
        assert_eq!(step_toward((5, 5), (1, 1)), Some(Direction::Up));
        assert_eq!(step_toward((5, 5), (5, 9)), Some(Direction::South));
        assert_eq!(step_toward((5, 5), (9, 1)), Some(Direction::Right));
    }

    #[test]
    fn a_bot_walks_round_the_other_portal_and_arrives() {
        let portal = (10, 10);
        let tiles = || (5..=15).flat_map(|x| (5..=15).map(move |y| (x, y)));
        for from in tiles().filter(|&tile| tile != portal) {
            for to in tiles() {
                let to = beside(to, Some(portal));
                let mut at = from;
                let mut steps = 0;
                while let Some(direction) = step_round(at, to, Some(portal)) {
                    at = step(at, direction);
                    steps += 1;
                    assert_ne!(at, portal, "from {from:?} to {to:?}");
                    assert!(steps < 20, "from {from:?} to {to:?} goes round for ever");
                }
                assert_eq!(at, to);
            }
        }
    }

    #[test]
    fn every_bot_gets_its_own_loopback_address() {
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..2_000 {
            let ip = loopback_for(i);
            let IpAddr::V4(v4) = ip else {
                panic!("not v4");
            };
            assert_eq!(v4.octets()[0], 127);
            assert_ne!(v4.octets()[3], 0);
            assert_ne!(v4.octets()[3], 255);
            assert_ne!(v4, Ipv4Addr::LOCALHOST);
            assert!(seen.insert(ip));
        }
    }

    #[test]
    fn the_rng_stays_in_range_and_repeats() {
        let mut a = Rng::new(3);
        let mut b = Rng::new(3);
        for _ in 0..1_000 {
            let x = a.offset(5);
            assert!((-5..=5).contains(&x));
            assert_eq!(x, b.offset(5));
        }
    }
}
