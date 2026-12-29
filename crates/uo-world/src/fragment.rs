//! The fragment stone that reads the past (RFC-0033 §3.2, Phase 2 forensics).
//!
//! Double-clicking a fragment stone the player carries spends one of its charges (a logged
//! `InspectFragmentStone`) and reads the op-log of the ticks it reaches back to around where
//! the player stands: who attacked, struck, executed or revived whom, who fell, died or got
//! up, who cast an essence, shoved or threw, who went into hiding, tamed, absorbed an essence
//! or went through a portal, and who picked up or put down what out of its own pack.
//!
//! A stretch of the log holds every step of everyone, so it is never read on the shard loop:
//! once the tick that spent the charge is logged, [`Past::read`] goes over it on tokio's
//! blocking pool through a read-only connection, and the acts it found come back as a
//! [`Reading`] that a later tick shows. At most [`AT_ONCE`] run at a time, for that pool also
//! checks passwords. The reading goes to that player alone and is no part of the world, so a
//! replay spends the charge again and shows nothing. One that nobody gets to see (the log
//! cannot be read, the player left, the shard stops) gives its charge back.
//!
//! Where someone stood when it acted, facet included, comes from the position facts in the
//! stretch read: the last one before the act, else the step that came first after it, else,
//! when it never moved, where it stands now. If a portal, an expulsion or the like moved it
//! first, the log does not say where it was, and only the others involved place the act. The
//! same goes for guests, whose facts are not logged ([`crate::state::SessionMobiles`]). Whether
//! others could see into a container is judged by where it was then, not by where it is now.
//! The live world answers only for what the log leaves out because it did not move, and not for
//! what moved after the log was read ([`Readings::watch`]).
//!
//! The numbers are provisional (RFC-0033 §3.3): an explorer gets one stone when enlisted, with
//! [`STARTER_CHARGES`] readings of [`LOOKBACK_TICKS`] each, covering [`RADIUS`] tiles.

mod past;

use std::collections::{BTreeMap, VecDeque};

use tokio::sync::mpsc;
use tracing::warn;
use uo_db::{CommandRecord, LogEntry};
use uo_ecsr::{Fact, GameCommand, ItemRoot, RelationKind, SnapshotComponent};
use uo_net::SessionId;
use uo_types::{Facet, Point3D, Serial};

use crate::containers::{self, ContainerGump};
use crate::interactions::{UseTarget, UseTargetHandler};
use crate::items::ItemType;
use crate::state::ShardState;
use past::{Act, Home, Verb};
pub(crate) use past::{Past, Spot};

/// Item type of a fragment stone.
pub(crate) const FRAGMENT_STONE: &str = "FragmentStone";
/// Readings a new stone holds (provisional).
pub(crate) const STARTER_CHARGES: u8 = 3;
/// How far back a reading reaches: five minutes at 20 ticks a second (provisional).
pub(crate) const LOOKBACK_TICKS: u64 = 6_000;
/// Tiles around the reader a reading covers (provisional).
pub(crate) const RADIUS: u16 = 6;
/// Readings that run at the same time at most; the others wait their turn.
const AT_ONCE: usize = 2;
/// Lines a reading shows at most: the newest.
const MAX_LINES: usize = 8;
/// Containers in containers looked through at most.
const MAX_DEPTH: usize = 128;
/// Ticks in a minute, for how long ago something happened.
const TICKS_PER_MINUTE: u64 = 1_200;

/// The built-in type of fragment stones.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    (item_type == FRAGMENT_STONE).then(|| ItemType {
        item_type: FRAGMENT_STONE.to_string(),
        name: "fragment stone".to_string(),
        graphic: 0x1F1C,
        hue: 0x0480,
        weight: 1,
    })
}

/// A reading a player asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Request {
    session: SessionId,
    stone: Serial,
    spot: Spot,
    /// The tick it was asked in.
    now: u64,
    /// The first tick it reaches back to.
    since: u64,
}

/// A reading of the op-log that finished off the loop.
#[derive(Debug)]
pub(crate) struct Reading {
    request: Request,
    /// What it found, or why the log could not be read.
    past: Result<Past, String>,
}

/// The readings under way. Not world state: never saved or logged.
#[derive(Debug)]
pub(crate) struct Readings {
    /// Asked for in the running tick, whose ops are not in the log yet, or waiting their turn;
    /// oldest first.
    asked: VecDeque<Request>,
    /// Being read off the loop.
    running: Vec<Request>,
    /// The last tick each item was moved in, and each mobile by anything but its own steps, while
    /// there were readings to show.
    moved: BTreeMap<Serial, u64>,
    done_tx: mpsc::UnboundedSender<Reading>,
    /// Finished ones; the shard loop receives them.
    pub(crate) done_rx: mpsc::UnboundedReceiver<Reading>,
}

#[cfg(test)]
impl Readings {
    /// Whether one was asked for in the running tick, and so will finish.
    pub(crate) fn asked(&self) -> bool {
        !self.asked.is_empty()
    }

    /// How many are being read off the loop.
    pub(crate) fn running(&self) -> usize {
        self.running.len()
    }
}

impl Default for Readings {
    fn default() -> Self {
        let (done_tx, done_rx) = mpsc::unbounded_channel();
        Self {
            asked: VecDeque::new(),
            running: Vec::new(),
            moved: BTreeMap::new(),
            done_tx,
            done_rx,
        }
    }
}

impl Readings {
    /// Notes what `entries`, the ops of `tick`, moved while there are readings to show: the log
    /// may have been read before that. A few steps in that time leave a mobile where it was, as
    /// far as a reading can tell.
    pub(crate) fn watch(&mut self, tick: u64, entries: &[LogEntry]) {
        if self.asked.is_empty() && self.running.is_empty() {
            self.moved.clear();
            return;
        }
        for entry in entries {
            let walker = match &entry.command {
                Some(CommandRecord {
                    command: GameCommand::Move { mobile, .. },
                    ..
                }) => Some(*mobile),
                _ => None,
            };
            let moved = entry.facts.iter().filter_map(moved_by);
            for serial in moved.filter(|&serial| Some(serial) != walker) {
                self.moved.insert(serial, tick);
            }
        }
    }

    /// Whether `serial` was moved after tick `through`.
    fn moved_since(&self, serial: Serial, through: u64) -> bool {
        self.moved.get(&serial).is_some_and(|&tick| tick > through)
    }
}

/// Whom or what `fact` moves.
const fn moved_by(fact: &Fact) -> Option<Serial> {
    match fact {
        Fact::SetComponent {
            serial,
            component: SnapshotComponent::Position(_),
        } => Some(*serial),
        Fact::AddRelation(relation) | Fact::RemoveRelation(relation)
            if matches!(
                relation.kind,
                RelationKind::InFacet
                    | RelationKind::ContainedIn
                    | RelationKind::EquippedBy
                    | RelationKind::HeldBy
            ) =>
        {
            Some(relation.subject)
        }
        _ => None,
    }
}

/// One line of a reading, before runs are joined.
struct Seen {
    tick: u64,
    line: String,
}

/// A fragment stone, by what it is: the living read it.
pub(crate) struct ReadFragmentStone;

impl UseTargetHandler for ReadFragmentStone {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        if shard.world.fragment_stone(it.target).is_none() {
            return false;
        }
        if shard.world.dead(it.own).is_some() {
            shard
                .tell(it.session, "You cannot do that while you are dead.")
                .await;
        } else if !shard.refuse_the_fallen(it.session).await {
            shard
                .read_fragment_stone(it.session, it.own, it.target)
                .await;
        }
        true
    }
}

impl ShardState {
    /// Gives the new explorer `mobile` a fragment stone in its backpack (provisional, RFC-0033
    /// §3.3).
    pub(crate) fn give_fragment_stone(&mut self, mobile: Serial) {
        let Some(pack) = self.worn_backpack(mobile) else {
            return;
        };
        if !self.ensure_builtin_type(FRAGMENT_STONE) {
            warn!("the fragment stone type could not be defined");
            return;
        }
        let gump: Option<ContainerGump> = containers::gump_of(containers::BACKPACK);
        let at = gump.map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(mobile));
        let Ok(Some(stone)) = self.apply_command(GameCommand::SpawnItemIn {
            item_type: FRAGMENT_STONE.to_string(),
            container: pack,
            at,
            amount: 1,
            hue: None,
        }) else {
            return;
        };
        let _ = self.apply_command(GameCommand::ChargeFragmentStone {
            item: stone,
            charges: STARTER_CHARGES,
            lookback_ticks: LOOKBACK_TICKS,
        });
    }

    /// Double-click on a fragment stone: spends a charge and asks for what happened around the
    /// player in the ticks the stone reaches back to.
    pub(crate) async fn read_fragment_stone(
        &mut self,
        session: SessionId,
        own: Serial,
        stone: Serial,
    ) {
        let Some(fragment) = self.world.fragment_stone(stone) else {
            return;
        };
        if !matches!(self.world.item_root(stone), Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
        {
            self.tell(session, "You must carry the stone to read it.")
                .await;
            return;
        }
        if fragment.charges == 0 {
            self.tell(session, "The stone is spent.").await;
            return;
        }
        if self.config.db_path.is_none() {
            self.tell(session, "The stone stays dark.").await;
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let now = self.tick.saturating_add(1);
        let since = now.saturating_sub(fragment.lookback_ticks);
        let spent = self.apply_command(GameCommand::InspectFragmentStone {
            mobile: own,
            stone,
            target_tick: since,
            radius: RADIUS,
        });
        if spent.is_err() {
            self.tell(session, "You cannot read the stone now.").await;
            return;
        }
        self.readings.asked.push_back(Request {
            session,
            stone,
            spot: Spot {
                facet: me.facet,
                centre: me.pos,
                radius: RADIUS,
            },
            now,
            since,
        });
    }

    /// Starts the readings asked for up to the tick just logged, off the loop, as many as may
    /// run.
    pub(crate) fn start_readings(&mut self) {
        while self.readings.running.len() < AT_ONCE
            && let Some(path) = &self.config.db_path
            && let Some(request) = self.readings.asked.pop_front()
        {
            let path = path.clone();
            self.readings.running.push(request);
            let done = self.readings.done_tx.clone();
            tokio::task::spawn_blocking(move || {
                // A reading that never came back would keep its place for good.
                let read = || Past::read(&path, request.spot, request.since, request.now);
                let past = std::panic::catch_unwind(read)
                    .map_err(|_| "the reading panicked".to_string())
                    .and_then(|past| past.map_err(|err| err.to_string()));
                // The loop may have shut down meanwhile; the reading is then moot.
                let _ = done.send(Reading { request, past });
            });
        }
    }

    /// Gives back the charges of the readings that have not been shown, as the shard stops, and
    /// returns how many.
    pub(crate) fn give_back_readings(&mut self) -> usize {
        let mut unseen = std::mem::take(&mut self.readings.running);
        unseen.extend(std::mem::take(&mut self.readings.asked));
        for request in &unseen {
            self.give_back(request.stone);
        }
        unseen.len()
    }

    /// Puts back the charge that a reading nobody got to see took from `stone`.
    fn give_back(&mut self, stone: Serial) {
        if let Some(fragment) = self.world.fragment_stone(stone) {
            let _ = self.apply_command(GameCommand::ChargeFragmentStone {
                item: stone,
                charges: fragment.charges.saturating_add(1),
                lookback_ticks: fragment.lookback_ticks,
            });
        }
    }

    /// Shows a finished reading to the player who asked for it.
    pub(crate) async fn show_reading(&mut self, reading: Reading) {
        let Request {
            session,
            stone,
            spot,
            now,
            ..
        } = reading.request;
        // What this tick has moved so far is not in the log yet.
        self.collect_uncaused_facts();
        self.readings
            .watch(self.tick.saturating_add(1), &self.pending);
        let running = &mut self.readings.running;
        if let Some(index) = running.iter().position(|&r| r == reading.request) {
            running.swap_remove(index);
        }
        if !self.session_to_serial.contains_key(&session) {
            self.give_back(stone);
            return;
        }
        let past = match reading.past {
            Ok(past) => past,
            Err(err) => {
                warn!(%err, "a fragment stone could not read the op-log");
                self.give_back(stone);
                self.tell(session, "The stone stays dark.").await;
                return;
            }
        };
        let seen = self.seen(&past, spot);
        if seen.is_empty() {
            self.tell(session, "The stone shows nothing of note here.")
                .await;
            return;
        }
        self.tell(session, "The stone shows what happened here:")
            .await;
        for line in lines(&seen, now) {
            self.tell(session, line).await;
        }
    }

    /// The acts of `past` that happened in `spot`, as lines, oldest first.
    fn seen(&self, past: &Past, spot: Spot) -> Vec<Seen> {
        let mut stands = BTreeMap::new();
        let mut stand = |serial: Serial| {
            *stands
                .entry(serial)
                .or_insert_with(|| self.stands_at(past, serial))
        };
        let mut seen = Vec::new();
        for act in &past.acts {
            let here = act.here
                || act.unmoved.iter().any(|&serial| {
                    stand(serial).is_some_and(|(facet, pos)| spot.covers(facet, pos))
                })
                || act
                    .facetless
                    .iter()
                    .any(|&serial| stand(serial).is_some_and(|(facet, _)| facet == spot.facet));
            if !here
                || act
                    .within
                    .is_some_and(|within| !self.in_open(past, within, act))
            {
                continue;
            }
            seen.push(Seen {
                tick: act.tick,
                line: self.line(act, &past.names),
            });
        }
        seen
    }

    /// Where `serial` is, if it was not moved after `past` was read. A guest is nowhere: its
    /// moves are not in the log, so where it stands says nothing about where it was.
    fn stands_at(&self, past: &Past, serial: Serial) -> Option<(Facet, Point3D)> {
        let mut serial = serial;
        for _ in 0..MAX_DEPTH {
            if serial.is_mobile() {
                if self.session_mobiles.contains(&serial)
                    || self.readings.moved_since(serial, past.through)
                {
                    return None;
                }
                let me = self.world.mobile_snapshot(serial).ok()?;
                return Some((me.facet, me.pos));
            }
            serial = match self.home_now(past, serial)? {
                Home::In(outer) => outer,
                Home::On(mobile) => mobile,
                Home::Ground => {
                    let lies = self.world.ground_item(serial).ok()?;
                    return Some((lies.facet, lies.pos));
                }
            };
        }
        None
    }

    /// Whether `container` was somewhere others saw who did `act` reach into it: on the ground or
    /// on someone else. What moves about in one's own backpack or bank is nobody's business, and
    /// neither is what lay who knows where.
    fn in_open(&self, past: &Past, container: Serial, act: &Act) -> bool {
        let mut item = container;
        for _ in 0..MAX_DEPTH {
            match past
                .home(item, act.op)
                .or_else(|| self.home_now(past, item))
            {
                Some(Home::Ground) => return true,
                Some(Home::On(mobile)) => return mobile != act.who,
                Some(Home::In(outer)) => item = outer,
                None => return false,
            }
        }
        false
    }

    /// What `item` is in or on, if it was not moved after `past` was read.
    fn home_now(&self, past: &Past, item: Serial) -> Option<Home> {
        if self.readings.moved_since(item, past.through) {
            return None;
        }
        if let Ok(contained) = self.world.contained_item(item) {
            return Some(Home::In(contained.container));
        }
        match self.world.item_root(item).ok()? {
            ItemRoot::Ground { .. } => Some(Home::Ground),
            ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile } => Some(Home::On(mobile)),
            ItemRoot::Nowhere => None,
        }
    }

    /// `act` as a line; `names` has those the world no longer knows.
    pub(crate) fn line(&self, act: &Act, names: &BTreeMap<Serial, String>) -> String {
        let name = |serial: Serial| {
            names
                .get(&serial)
                .cloned()
                .or_else(|| self.world.entity_name(serial))
                .unwrap_or_else(|| {
                    if serial.is_mobile() {
                        "someone"
                    } else {
                        "something"
                    }
                    .to_string()
                })
        };
        let who = name(act.who);
        let whom = act.whom.map(name);
        let did = |verb: &str| {
            let whom = whom.as_deref().unwrap_or("someone");
            format!("{who} {verb} {whom}.")
        };
        match act.verb {
            Verb::Attacked => did("attacked"),
            Verb::Struck => did("struck"),
            Verb::Cast if whom.is_some() => did("cast an essence at"),
            Verb::Cast => format!("{who} cast an essence."),
            Verb::Shoved => did("shoved"),
            Verb::Threw => did("threw"),
            Verb::Taunted => did("taunted"),
            Verb::Grappled => did("grappled"),
            Verb::Fell if whom.is_some() => did("fell to"),
            Verb::Fell => format!("{who} fell."),
            Verb::Died if whom.is_some() => did("was killed by"),
            Verb::Died => format!("{who} died."),
            Verb::Executed => did("executed"),
            Verb::Revived => did("revived"),
            Verb::GotUp => format!("{who} got up."),
            Verb::Vanished => format!("{who} vanished from sight."),
            Verb::Tamed => did("tamed"),
            Verb::Absorbed => format!("{who} absorbed an essence."),
            Verb::TookPortal => format!("{who} stepped through a portal."),
            Verb::PickedUp => did("picked up"),
            Verb::PutDown => did("put down"),
        }
    }
}

/// The lines to show for `seen` at tick `now`: runs of the same line made one, newest last,
/// at most [`MAX_LINES`].
fn lines(seen: &[Seen], now: u64) -> Vec<String> {
    let mut runs: Vec<(&Seen, usize)> = Vec::new();
    for item in seen {
        match runs.last_mut() {
            Some((last, count)) if last.line == item.line => {
                *last = item;
                *count += 1;
            }
            _ => runs.push((item, 1)),
        }
    }
    let skip = runs.len().saturating_sub(MAX_LINES);
    runs.into_iter()
        .skip(skip)
        .map(|(item, count)| {
            let minutes = now.saturating_sub(item.tick) / TICKS_PER_MINUTE;
            let when = match minutes {
                0 => "moments ago".to_string(),
                1 => "a minute ago".to_string(),
                n => format!("{n} minutes ago"),
            };
            if count > 1 {
                format!("[{when}] {} ({count} times)", item.line)
            } else {
                format!("[{when}] {}", item.line)
            }
        })
        .collect()
}
