//! Seeded crashes in the middle of a write (RFC-0049, phase 1): whatever a crash leaves of a tick
//! or of a world checkpoint, the shard boots from it into a world that existed.
//!
//! A game plays the random commands of `equivalence.rs` on a database file. Around each write (a
//! tick's batch, a checkpoint) the simulator keeps the files as they were, and then builds what a
//! crash at a drawn byte would have left: the new part of the WAL cut there, sometimes with junk
//! after it or with a bit of it wrong. It boots each image as the shard boots and holds it to
//! §3 of the RFC. Now and then the game goes on from an image, so a crash also lands on a
//! database that crashed before.
//!
//! One seed decides the commands, the moment and the byte. A failure names the seed and the
//! command that plays it again:
//!
//! ```text
//! UO_CRASH_SEED=8841 cargo test -p uo-world crash_simulation -- --nocapture
//! ```
//!
//! A seed that failed joins [`SEEDS`], with the ticks it takes to fail, in the change that mends
//! what it found.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use uo_db::{DbError, LogEntry, LoggedOp, ReplaySource, WorldDb};
use uo_ecsr::{
    RelationKind, RelationTarget, SnapshotComponent, SnapshotEntity, SnapshotRelation,
    WorldSnapshot,
};
use uo_types::Serial;

use crate::boot::{build_world, open_db};
use crate::equivalence::{Cast, Rng, act, everyone_leaves, rules, saved_view, shard};
use crate::history::TimelineStart;
use crate::state::{ShardState, without_session_mobiles};
use crate::{history, replay};

/// The games of the gate: a seed, and how many ticks of its game it plays, short enough for the
/// gate's five seconds. The game of a seed starts the same however long it is.
const SEEDS: [(u64, u64); 2] = [(17, 10), (40, 10)];
/// What the night plays.
const CRASHES_A_NIGHT: usize = 10_000;
/// Ticks in a whole game.
const TICKS: u64 = 40;
/// Crashes tried in each write.
const CRASHES_A_WRITE: u64 = 2;
/// Ticks lived after a crash.
const TICKS_AFTER: u64 = 4;
/// Past ticks rebuilt after a crash, drawn from the whole game, besides the newest.
const PAST_TICKS: u64 = 1;

/// What a WAL starts with, in bytes.
const WAL_HEADER: usize = 32;
/// One page in the WAL and the header in front of it, in bytes.
const WAL_FRAME: usize = 24 + 4_096;

/// The end of one tick.
#[derive(Debug, Clone, PartialEq)]
struct Moment {
    /// The world the shard would have saved.
    world: WorldSnapshot,
    /// The guests that world leaves out. A replay of the commands brings them in again.
    guests: BTreeSet<Serial>,
    /// What those guests wore and held. The saved world keeps these items without a place, so a
    /// crash leaves them in none. Nobody plays as a guest on a shard with a database, except in
    /// this game.
    of_guests: BTreeSet<Serial>,
}

/// Every tick a shard lived.
type Timeline = BTreeMap<u64, Moment>;

/// The write a crash falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    Tick,
    Checkpoint,
}

/// What the end of the write looks like on the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// It stops there.
    Cut,
    /// Junk where the rest should be.
    Junk,
    /// One bit of what was written is wrong, at this byte.
    Flipped(usize),
}

/// One crash, and what the shard found when it came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Crash {
    write: Write,
    /// The tick being written.
    tick: u64,
    /// How many of the write's bytes reached the disk.
    reached: usize,
    of: usize,
    end: End,
    /// The tick it came back at.
    back_at: u64,
}

impl Crash {
    /// Whether the write had ended, so nothing of it may be lost.
    const fn whole(&self) -> bool {
        self.reached == self.of && matches!(self.end, End::Cut)
    }
}

/// A defect put there on purpose, for the simulator to find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Planted {
    Nothing,
    /// Each tick is logged in two transactions.
    TickInTwo,
    /// Each checkpoint is saved first with the world of the tick before, then with its own.
    CheckpointInTwo,
    /// The replay misses the first command that changed the world.
    DeafReplay,
}

/// The database's files, as they lie on the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Disk {
    main: Vec<u8>,
    wal: Vec<u8>,
}

impl Disk {
    fn read(path: &Path) -> io::Result<Self> {
        Ok(Self {
            main: fs::read(path)?,
            wal: fs::read(beside(path, "-wal"))?,
        })
    }

    fn lay(&self, path: &Path) -> io::Result<()> {
        fs::write(path, &self.main)?;
        fs::write(beside(path, "-wal"), &self.wal)
    }

    /// Which bytes of the WAL the write that made `after` wrote. SQLite writes after the last
    /// frame it wrote, or from the start again once the main file holds all of them, and then
    /// over what is left of the older ones. So the write is in the middle of the file as often as
    /// at its end. It is whole frames, whichever of their bytes happen to be the old ones: SQLite
    /// draws some of them, and a seed must crash at the same place every time.
    fn written(&self, after: &Self) -> std::ops::Range<usize> {
        let same = |(old, new): &(&u8, &u8)| old == new;
        let start = self.wal.iter().zip(&after.wal).take_while(same).count();
        let left = if self.wal.len() == after.wal.len() {
            let ends = self.wal.iter().rev().zip(after.wal.iter().rev());
            ends.take_while(same).count()
        } else {
            0
        };
        let end = after.wal.len() - left;
        if start >= end {
            return start..start;
        }
        let into = start.saturating_sub(WAL_HEADER) % WAL_FRAME;
        let first = if start < WAL_HEADER { 0 } else { start - into };
        let over = end.saturating_sub(WAL_HEADER).next_multiple_of(WAL_FRAME);
        first..(WAL_HEADER + over).min(after.wal.len())
    }

    /// What a crash leaves of the write from `self` to `after`: its first bytes, up to `reached`
    /// of `written`, over what lay there. The main file is the old one, because SQLite moves
    /// nothing to it before the write has ended.
    fn crashed(
        &self,
        after: &Self,
        written: &std::ops::Range<usize>,
        reached: usize,
        end: End,
        rng: &mut Rng,
    ) -> Self {
        let cut = written.start + reached;
        let mut wal = after.wal.get(..cut).unwrap_or(&after.wal).to_vec();
        match end {
            End::Cut => {}
            End::Junk => wal.extend((cut..written.end).map(|_| low_byte(rng.below(256)))),
            End::Flipped(byte) => {
                if let Some(wrong) = wal.get_mut(written.start + byte) {
                    *wrong ^= 1 << rng.below(8);
                }
            }
        }
        wal.extend_from_slice(self.wal.get(wal.len()..).unwrap_or_default());
        Self {
            main: self.main.clone(),
            wal,
        }
    }
}

fn low_byte(n: u64) -> u8 {
    u8::try_from(n & 0xFF).unwrap_or(0)
}

/// A file SQLite or the shard keeps beside the database at `path`.
fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ending);
    PathBuf::from(name)
}

fn text(err: impl Display) -> String {
    err.to_string()
}

/// A number below `n`, as an index.
fn index(rng: &mut Rng, n: usize) -> usize {
    let below = rng.below(u64::try_from(n).unwrap_or(u64::MAX).max(1));
    usize::try_from(below).unwrap_or(0)
}

/// A directory of its own under the system's temporary one, gone when it is dropped.
struct Dir {
    path: PathBuf,
    files: usize,
}

impl Dir {
    fn new() -> io::Result<Self> {
        static GAMES: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "uo-world-crash-{}-{}",
            std::process::id(),
            GAMES.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)?;
        Ok(Self { path, files: 0 })
    }

    /// Where a database that does not exist yet goes.
    fn next(&mut self) -> PathBuf {
        self.files += 1;
        self.path.join(format!("world-{}.db", self.files))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn remove(path: &Path) {
    for ending in ["", "-wal", "-shm", ".lock"] {
        let _ = fs::remove_file(beside(path, ending));
    }
}

/// A shard booted from the database at `path` as `spawn_shard` boots it, and the world it found.
/// Whoever a crash left online is logged out in its first tick.
fn boot(path: &Path) -> Result<(ShardState, WorldSnapshot), String> {
    let (mut db, recovery) = open_db(Some(path), TimelineStart::default()).map_err(text)?;
    let (world, tick) = build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(text)?;
    let found = world.snapshot();
    let mut state = shard(db.ok_or("a database")?, world, tick);
    state.log_out_characters();
    Ok((state, found))
}

fn open(state: &ShardState) -> Result<&WorldDb, String> {
    state.db.as_ref().ok_or_else(|| "a database".to_string())
}

/// A shard, everyone who ever was on it and what it lived.
struct Life {
    state: ShardState,
    cast: Cast,
    timeline: Timeline,
    /// The tick of its boot checkpoint: as far back as its commands replay, since a replay never
    /// crosses a restart.
    born: u64,
    /// Items of the guests that earlier crashes took away ([`Moment::of_guests`]).
    strays: BTreeSet<Serial>,
    path: PathBuf,
}

impl Life {
    /// One tick of up to four random actions.
    async fn tick(&mut self, rng: &mut Rng) {
        for _ in 0..rng.below(5) {
            act(&mut self.state, rng, &mut self.cast).await;
        }
        self.state.run_tick(0.05).await;
        self.remember();
    }

    fn remember(&mut self) {
        let guests: BTreeSet<Serial> = self.state.serial_to_session.keys().copied().collect();
        let live = self.state.world.snapshot().relations.into_iter();
        let of_guests = live
            .filter(|it| {
                is_place(it.kind)
                    && matches!(it.target, RelationTarget::Entity(who) if guests.contains(&who))
            })
            .map(|it| it.subject)
            .collect();
        let now = Moment {
            world: saved_view(&self.state),
            guests,
            of_guests,
        };
        self.timeline.insert(self.state.tick, now);
    }

    fn at(&self, tick: u64) -> Result<&Moment, String> {
        self.timeline
            .get(&tick)
            .ok_or_else(|| format!("nobody lived tick {tick}"))
    }

    fn world_at(&self, tick: u64) -> Result<&WorldSnapshot, String> {
        Ok(&self.at(tick)?.world)
    }
}

/// Whether a relation says where something is.
const fn is_place(kind: RelationKind) -> bool {
    matches!(
        kind,
        RelationKind::InFacet
            | RelationKind::ContainedIn
            | RelationKind::EquippedBy
            | RelationKind::HeldBy
    )
}

/// §3.3: every item is in one place, except the `strays` of guests, which are in none, and every
/// account's character exists once.
fn nothing_twice(world: &WorldSnapshot, strays: &BTreeSet<Serial>) -> Result<(), String> {
    let mut places: BTreeMap<Serial, usize> = BTreeMap::new();
    for relation in &world.relations {
        if is_place(relation.kind) {
            *places.entry(relation.subject).or_default() += 1;
        }
    }
    let mut serials = BTreeSet::new();
    let mut slots = BTreeMap::new();
    for entity in &world.entities {
        let serial = entity.serial;
        if !serials.insert(serial) {
            return Err(format!("{serial} exists twice"));
        }
        let places = places.get(&serial).copied().unwrap_or(0);
        let stray = places == 0 && strays.contains(&serial);
        if entity.item && places != 1 && !stray {
            return Err(format!("item {serial} is in {places} places"));
        }
        for component in &entity.components {
            if let SnapshotComponent::PlayerCharacter(player) = component
                && let Some(twin) = slots.insert((player.account, player.slot), serial)
            {
                return Err(format!(
                    "{twin} and {serial} are both character {} of account {}",
                    player.slot, player.account
                ));
            }
        }
    }
    Ok(())
}

/// §3.5: each of `ticks` is rebuilt as it was, and one that never came is refused. This phase
/// loses no tick and deletes no history, so a lived tick may not be out of it either.
fn honest_past(
    db: &WorldDb,
    timeline: &Timeline,
    ticks: impl IntoIterator<Item = u64>,
    newest: u64,
) -> Result<(), String> {
    for tick in ticks {
        let past = db
            .load_at_tick(tick)
            .map_err(|e| format!("tick {tick} is lost: {e}"))?;
        let rebuilt = history::rebuild(&past)?.snapshot();
        if Some(&rebuilt) != timeline.get(&tick).map(|then| &then.world) {
            return Err(format!("tick {tick} is rebuilt as a world it was not"));
        }
    }
    match db.load_at_tick(newest + 1) {
        Err(DbError::OutOfHistory(_)) => Ok(()),
        Err(err) => Err(format!("a tick that never came fails with: {err}")),
        Ok(_) => Err("a tick that never came is rebuilt".to_string()),
    }
}

/// §3.4: the commands of `source`, run again, cause what they caused and end in the world of
/// `then`.
fn replays(
    state: &ShardState,
    mut source: ReplaySource,
    then: &Moment,
    planted: Planted,
) -> Result<(), String> {
    if planted == Planted::DeafReplay {
        deafen(&mut source);
    }
    let from = source.checkpoint.tick;
    let (report, world) = replay::replay(&source, rules(&state.config))?;
    if report.divergence.is_some() {
        return Err(format!("the replay from tick {from}: {report}"));
    }
    if without_session_mobiles(world.snapshot(), &then.guests) != then.world {
        return Err(format!("the replay from tick {from} ends in another world"));
    }
    Ok(())
}

/// §3.4: what `life` lived since its boot replays, and a second restart finds it.
fn goes_on(life: &Life, planted: Planted) -> Result<(), String> {
    let db = open(&life.state)?;
    let now = life.at(life.state.tick)?;
    let source = db.load_replay_from(life.born).map_err(text)?.source;
    replays(&life.state, source, now, planted)?;
    let recovery = db.load_recovery().map_err(text)?.ok_or("a checkpoint")?;
    let (world, _) = build_world(None, Some(&recovery), None).map_err(text)?;
    if world.snapshot() != now.world {
        return Err("a second restart finds another world".to_string());
    }
    Ok(())
}

/// [`Planted::DeafReplay`].
fn deafen(source: &mut ReplaySource) {
    let missed = source.ops.iter().find_map(|op| match op {
        LoggedOp::Fact(fact) => fact.cause,
        LoggedOp::Command(_) => None,
    });
    if let Some(missed) = missed {
        source.ops.retain(|op| match op {
            LoggedOp::Command(command) => command.id != missed,
            LoggedOp::Fact(fact) => fact.cause != Some(missed),
        });
    }
}

/// A game and its crashes.
struct Game {
    rng: Rng,
    planted: Planted,
    life: Life,
    /// The files as they were after the last write.
    disk: Disk,
    dir: Dir,
    crashes: Vec<Crash>,
}

impl Game {
    fn new(seed: u64, planted: Planted) -> Result<Self, String> {
        let mut dir = Dir::new().map_err(text)?;
        let path = dir.next();
        let (state, found) = boot(&path)?;
        Ok(Self {
            rng: Rng::seeded(seed),
            planted,
            disk: Disk::read(&path).map_err(text)?,
            life: Life {
                timeline: BTreeMap::from([(
                    state.tick,
                    Moment {
                        world: found,
                        guests: BTreeSet::new(),
                        of_guests: BTreeSet::new(),
                    },
                )]),
                born: state.tick,
                strays: BTreeSet::new(),
                state,
                cast: Cast::default(),
                path,
            },
            dir,
            crashes: Vec::new(),
        })
    }

    async fn play(&mut self, ticks: u64) -> Result<(), String> {
        for _ in 0..ticks {
            self.life.tick(&mut self.rng).await;
            self.crash_in(Write::Tick).await?;
            if self.rng.below(4) == 0 {
                if !self.life.state.save_world() {
                    return Err("a checkpoint was not saved".to_string());
                }
                self.crash_in(Write::Checkpoint).await?;
            }
        }
        Ok(())
    }

    /// Crashes the shard at a few points of the write that just ended. A tick that logged nothing
    /// wrote nothing, and has none.
    async fn crash_in(&mut self, write: Write) -> Result<(), String> {
        let tick = self.life.state.tick;
        let mut after = Disk::read(&self.life.path).map_err(text)?;
        let before = std::mem::replace(&mut self.disk, after.clone());
        if let Some(broken) = self.plant(write, &before)? {
            after = broken;
        }
        let written = before.written(&after);
        let of = written.len();
        if of == 0 {
            return Ok(());
        }
        let goes_on = self.rng.below(10) == 0;
        for turn in 1..=CRASHES_A_WRITE {
            // One in eight falls just after the write.
            let reached = match self.rng.below(8) {
                0 => of,
                _ => index(&mut self.rng, of),
            };
            let end = match self.rng.below(3) {
                1 if reached < of => End::Junk,
                2 if reached > 0 => End::Flipped(index(&mut self.rng, reached)),
                _ => End::Cut,
            };
            let mut crash = Crash {
                write,
                tick,
                reached,
                of,
                end,
                back_at: tick,
            };
            let image = before.crashed(&after, &written, reached, end, &mut self.rng);
            let life = self
                .come_back(&image, &mut crash)
                .await
                .map_err(|why| format!("{why}\nafter {crash:?}"))?;
            self.crashes.push(crash);
            if goes_on && turn == CRASHES_A_WRITE {
                let old = std::mem::replace(&mut self.life, life);
                drop(old.state);
                remove(&old.path);
                self.disk = Disk::read(&self.life.path).map_err(text)?;
            } else {
                drop(life.state);
                remove(&life.path);
            }
        }
        Ok(())
    }

    /// Boots the shard on what `crash` left, holds it to §3 and plays on for a few ticks.
    async fn come_back(&mut self, image: &Disk, crash: &mut Crash) -> Result<Life, String> {
        let path = self.dir.next();
        image.lay(&path).map_err(text)?;
        let (state, found) = boot(&path).map_err(|e| format!("the shard does not boot: {e}"))?;
        crash.back_at = state.tick;
        self.is_a_world_that_was(&found, crash)?;
        let of_guests = &self.life.at(state.tick)?.of_guests;
        let strays = self.life.strays.union(of_guests).copied().collect();
        nothing_twice(&found, &strays)?;

        let back_at = state.tick;
        let lived: Vec<u64> = self
            .life
            .timeline
            .range(..=back_at)
            .map(|(t, _)| *t)
            .collect();
        let mut ticks = BTreeSet::from([back_at]);
        for _ in 0..PAST_TICKS {
            ticks.extend(lived.get(index(&mut self.rng, lived.len())));
        }
        let db = open(&state)?;
        honest_past(db, &self.life.timeline, ticks, back_at)?;
        // The whole life the crash ended, as `--replay-from 0` replays a test shard's run.
        let whole = db.load_replay_from(self.life.born).map_err(text)?.source;
        replays(&state, whole, self.life.at(back_at)?, self.planted)?;

        let mut timeline = self.life.timeline.clone();
        timeline.split_off(&(back_at + 1));
        let mut cast = self.life.cast.clone();
        // Guests never survive a restart.
        cast.guests.clear();
        let mut life = Life {
            state,
            cast,
            timeline,
            born: back_at,
            strays,
            path,
        };
        for _ in 0..TICKS_AFTER {
            life.tick(&mut self.rng).await;
        }
        everyone_leaves(&mut life.state, &mut life.cast).await;
        life.remember();
        goes_on(&life, self.planted).map_err(|why| format!("life does not go on: {why}"))?;
        Ok(life)
    }

    /// §3.2: `found` is the world of the last tick whose write ended, or of the one being written.
    fn is_a_world_that_was(&self, found: &WorldSnapshot, crash: &Crash) -> Result<(), String> {
        let Crash { tick, back_at, .. } = *crash;
        if back_at > tick {
            return Err(format!(
                "the shard is back at tick {back_at}, in the future"
            ));
        }
        if crash.whole() && back_at != tick {
            return Err(format!(
                "tick {tick} was written, and the shard is back at {back_at}"
            ));
        }
        if found != self.life.world_at(back_at)? {
            return Err(format!("the world at tick {back_at} never existed"));
        }
        // A tick that logged nothing is not in the log, so the shard may be back some ticks
        // before the newest one written, but in the same world.
        let newest = match crash.write {
            Write::Tick if back_at < tick => tick - 1,
            _ => tick,
        };
        if found != self.life.world_at(newest)? {
            return Err(format!(
                "the shard is back at tick {back_at} and lost up to {newest}"
            ));
        }
        Ok(())
    }

    /// The files as the planted defect leaves them after `write`, if it is about it.
    fn plant(&mut self, write: Write, before: &Disk) -> Result<Option<Disk>, String> {
        let tick = self.life.state.tick;
        match (self.planted, write) {
            (Planted::TickInTwo, Write::Tick) => {
                let path = self.dir.next();
                before.lay(&path).map_err(text)?;
                let mut db = WorldDb::open(&path).map_err(text)?;
                let source = db.load_replay().map_err(text)?.ok_or("a checkpoint")?;
                let last = source.ops.last().map(LoggedOp::id);
                let last = last.unwrap_or(source.checkpoint.last_op_id);
                let entries = batch(open(&self.life.state)?.ops_after(last).map_err(text)?);
                let (first, second) = entries.split_at(entries.len() / 2);
                db.append_tick(tick, first).map_err(text)?;
                db.append_tick(tick, second).map_err(text)?;
                Disk::read(&path).map(Some).map_err(text)
            }
            (Planted::CheckpointInTwo, Write::Checkpoint) => {
                let path = self.dir.next();
                before.lay(&path).map_err(text)?;
                let mut db = WorldDb::open(&path).map_err(text)?;
                for world in [tick - 1, tick] {
                    db.save_checkpoint(self.life.world_at(world)?, tick)
                        .map_err(text)?;
                }
                Disk::read(&path).map(Some).map_err(text)
            }
            _ => Ok(None),
        }
    }
}

/// `ops` as the batch the shard handed to the op-log.
fn batch(ops: Vec<LoggedOp>) -> Vec<LogEntry> {
    let mut entries: Vec<LogEntry> = Vec::new();
    for op in ops {
        match (op, entries.last_mut()) {
            (LoggedOp::Fact(fact), Some(entry)) if fact.cause.is_some() => {
                entry.facts.push(fact.fact);
            }
            (LoggedOp::Fact(fact), _) => entries.push(LogEntry {
                command: None,
                facts: vec![fact.fact],
            }),
            (LoggedOp::Command(command), _) => entries.push(LogEntry {
                command: Some(command.record),
                facts: Vec::new(),
            }),
        }
    }
    entries
}

/// Plays the first `ticks` of the game of `seed` and returns its crashes, or what one of them
/// broke.
async fn simulate(seed: u64, ticks: u64, planted: Planted) -> Result<Vec<Crash>, String> {
    let again = format!("UO_CRASH_SEED={seed} cargo test -p uo-world crash_simulation");
    // Said first too, for a game that panics.
    println!("{again} -- --nocapture");
    let mut game = Box::new(Game::new(seed, planted)?);
    match Box::pin(game.play(ticks)).await {
        Ok(()) => Ok(game.crashes),
        Err(why) => Err(format!("seed {seed}: {why}\n{again} -- --nocapture")),
    }
}

/// How many of `crashes` in `write` came back with it, and how many without it.
fn kept_and_lost(crashes: &[Crash], write: Write) -> (usize, usize) {
    let of_write = crashes.iter().filter(|crash| crash.write == write);
    let kept = of_write.clone().filter(|crash| crash.whole()).count();
    (kept, of_write.count() - kept)
}

#[tokio::test]
async fn every_crash_leaves_a_world_that_was() -> Result<(), String> {
    if let Ok(seed) = std::env::var("UO_CRASH_SEED") {
        let seed = seed
            .parse::<u64>()
            .map_err(|e| format!("UO_CRASH_SEED: {e}"))?;
        for crash in simulate(seed, TICKS, Planted::Nothing).await? {
            println!("{crash:?}");
        }
        return Ok(());
    }
    let mut crashes = Vec::new();
    for (seed, ticks) in SEEDS {
        crashes.extend(simulate(seed, ticks, Planted::Nothing).await?);
    }
    for write in [Write::Tick, Write::Checkpoint] {
        let (kept, lost) = kept_and_lost(&crashes, write);
        assert!(kept > 0 && lost > 0, "{write:?}: {kept} kept, {lost} lost");
    }
    Ok(())
}

/// The night's games: seeds nobody played before, which follow from the date.
#[tokio::test]
#[ignore = "ten thousand crashes; nightly.yml runs them"]
async fn ten_thousand_crashes_leave_worlds_that_were() -> Result<(), String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(text)?;
    let first = now.as_secs() / 86_400 * 1_000;
    let mut crashes = Vec::new();
    for seed in first.. {
        if crashes.len() >= CRASHES_A_NIGHT {
            break;
        }
        crashes.extend(simulate(seed, TICKS, Planted::Nothing).await?);
    }
    for write in [Write::Tick, Write::Checkpoint] {
        let (kept, lost) = kept_and_lost(&crashes, write);
        println!("{write:?}: {kept} crashes after the write, {lost} in the middle of it");
    }
    Ok(())
}

/// Invariant 1 of the RFC: one seed crashes at the same bytes and comes back at the same ticks.
#[tokio::test]
async fn a_seed_crashes_the_same_way_twice() -> Result<(), String> {
    let first = simulate(7, 5, Planted::Nothing).await?;
    assert_eq!(first, simulate(7, 5, Planted::Nothing).await?);
    Ok(())
}

/// Invariant 3 of the RFC: the simulator accuses a defect put there on purpose.
#[tokio::test]
async fn a_planted_defect_is_found() -> Result<(), String> {
    for (planted, accused) in [
        (Planted::TickInTwo, "never existed"),
        (Planted::CheckpointInTwo, "never existed"),
        (Planted::DeafReplay, "the replay from tick"),
    ] {
        match simulate(1, TICKS, planted).await {
            Ok(crashes) => {
                return Err(format!("{planted:?} got past {} crashes", crashes.len()));
            }
            Err(why) => assert!(why.contains(accused), "{planted:?}: {why}"),
        }
    }
    Ok(())
}

/// Each check says no to what it is there for.
#[tokio::test]
async fn every_check_can_fail() -> Result<(), String> {
    let mut game = Game::new(3, Planted::Nothing)?;
    let mut rng = Rng::seeded(3);
    for _ in 0..20 {
        game.life.tick(&mut rng).await;
    }

    // 1: junk does not boot.
    let junk = Disk {
        main: vec![0xAA; 8_192],
        wal: Vec::new(),
    };
    let path = game.dir.next();
    junk.lay(&path).map_err(text)?;
    assert!(boot(&path).is_err(), "junk boots");

    // 3: an item in two places or in none, and a character twice.
    let tick = game.life.state.tick;
    let world = game.life.world_at(tick)?.clone();
    let strays = &game.life.at(tick)?.of_guests;
    nothing_twice(&world, strays)?;
    let is_item = |serial| {
        let mut items = world.entities.iter().filter(|entity| entity.item);
        items.any(|entity| entity.serial == serial)
    };
    let is_its = |it: &&SnapshotRelation| is_place(it.kind) && is_item(it.subject);
    let place = world.relations.iter().find(is_its);
    let place = place.ok_or("an item in its place")?.clone();
    let item = place.subject;
    let mut twice = world.clone();
    twice.relations.push(place);
    assert!(
        nothing_twice(&twice, strays).is_err(),
        "an item is in two places"
    );
    let mut nowhere = world.clone();
    nowhere.relations.retain(|it| it.subject != item);
    assert!(
        nothing_twice(&nowhere, strays).is_err(),
        "an item is nowhere"
    );
    let is_player = |it: &SnapshotComponent| matches!(it, SnapshotComponent::PlayerCharacter(_));
    let player = |it: &&SnapshotEntity| it.components.iter().any(is_player);
    let mut twin = world
        .entities
        .iter()
        .find(player)
        .ok_or("a character")?
        .clone();
    twin.serial = Serial::new(world.cursors.next_mobile);
    let mut twins = world.clone();
    twins.entities.push(twin);
    assert!(
        nothing_twice(&twins, strays).is_err(),
        "a character exists twice"
    );

    // 5: a checkpoint in the past with a world that was not there.
    let first = game.life.world_at(0)?.clone();
    let lived: Vec<u64> = game.life.timeline.keys().copied().collect();
    let db = game.life.state.db.as_mut().ok_or("a database")?;
    db.save_checkpoint(&first, tick).map_err(text)?;
    db.save_checkpoint(&world, tick + 1).map_err(text)?;
    let after = Moment {
        world,
        guests: BTreeSet::new(),
        of_guests: BTreeSet::new(),
    };
    game.life.timeline.insert(tick + 1, after);
    let db = open(&game.life.state)?;
    honest_past(db, &game.life.timeline, [0, tick - 1, tick + 1], tick + 1)?;
    let lie = honest_past(db, &game.life.timeline, lived, tick + 1);
    assert!(lie.is_err(), "a false past goes unseen");
    Ok(())
}
