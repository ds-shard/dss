//! Re-running the logged commands to check that they cause the logged facts again (RFC-0008
//! invariant 2).
//!
//! A replay starts from the newest checkpoint and walks every op logged after it, in order:
//!
//! * A command is executed again with the same rules the shard used ([`command::execute`]), and
//!   its outcome and the facts it caused (filtered like the shard filters them) must equal the
//!   logged outcome and the logged facts whose `cause` is that command.
//! * A fact no command caused is applied as logged. Nothing in `progress` changes the world
//!   yet, so such facts come from code outside the command executor and are inputs here.
//! * A command whose actor had a serial before the checkpoint but is not in its world, and
//!   whose logged outcome is not `failed`, was sent by a player who was online when the
//!   checkpoint was saved: checkpoints leave session mobiles out, so it cannot be executed. Its
//!   logged facts are applied instead and it is counted as skipped. Any other command about a
//!   missing mobile is executed and must fail as logged.
//!
//! [`replay_op_log_from`] starts instead from the checkpoint at or before a chosen tick, so a
//! test shard can replay its whole run from the checkpoint it saved at boot, and then also
//! checks that the replayed world equals the newest saved one (RFC-0008 invariant 1).
//!
//! The replay stops at the first difference and reports it. It reads the database through a
//! read-only handle, so it can run beside a live shard, and it never writes.

use std::fmt;
use std::io;
use std::sync::Arc;

use uo_data::ClientData;
use uo_db::{HistoryReplay, LoggedCommand, LoggedFact, LoggedOp, ReplaySource, WorldDb};
use uo_ecsr::{CommandRejection, EcsrWorld, Fact, GameCommand, LabyrinthCmd, WorldSnapshot};
use uo_types::Serial;

use crate::breaches::{self, Holes};
use crate::command::{self, CommandRules};
use crate::floor1;
use crate::{boot::invalid_data, config::ShardConfig, state::SessionMobiles};

/// What a command replay found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayReport {
    /// Tick of the checkpoint the replay started from.
    pub checkpoint_tick: u64,
    /// Commands executed again and checked.
    pub commands: usize,
    /// Logged facts those commands caused again.
    pub facts: usize,
    /// Facts no command caused, applied as logged.
    pub inputs: usize,
    /// Commands of players who were online at the checkpoint, applied through their logged
    /// facts instead of being executed.
    pub skipped: usize,
    /// The first op where the replay differs from the log, or `None` when it reproduced every
    /// op after the checkpoint.
    pub divergence: Option<Divergence>,
}

impl ReplayReport {
    const fn starting_at(checkpoint_tick: u64) -> Self {
        Self {
            checkpoint_tick,
            commands: 0,
            facts: 0,
            inputs: 0,
            skipped: 0,
            divergence: None,
        }
    }
}

impl fmt::Display for ReplayReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "replayed from the checkpoint at tick {}: {} commands caused {} logged facts again; \
             {} uncaused facts applied; {} commands of players online at the checkpoint skipped",
            self.checkpoint_tick, self.commands, self.facts, self.inputs, self.skipped
        )?;
        match &self.divergence {
            None => write!(f, "\nthe op-log is reproduced"),
            Some(divergence) => write!(f, "\n{divergence}"),
        }
    }
}

/// Where and how a replay differs from the op-log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Divergence {
    /// The op where the difference shows: the command whose outcome differs, the logged fact
    /// that was not caused again, or the command that caused a fact the log does not have.
    pub op_id: u64,
    /// The tick of that op.
    pub tick: u64,
    /// What differs.
    pub reason: String,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "diverged at op {} (tick {}): {}",
            self.op_id, self.tick, self.reason
        )
    }
}

/// Replays the commands logged in the database at `config.db_path` since its newest
/// checkpoint, with the terrain and spawn point of `config`, and reports whether they cause
/// the logged facts again (RFC-0008 invariant 2). Only a replay on the build that wrote the
/// log is expected to match.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] when `config.db_path` is `None`, and
/// [`io::ErrorKind::InvalidData`] when the database cannot be opened read-only, holds no
/// checkpoint, or its checkpoint world cannot be restored. A replay that differs from the log
/// is not an error: it is reported in [`ReplayReport::divergence`].
pub fn replay_op_log(config: &ShardConfig) -> io::Result<ReplayReport> {
    let (db, path) = open_for_replay(config)?;
    let source = db
        .load_replay()
        .map_err(|e| invalid_data(format!("load {}: {e}", path.display())))?
        .ok_or_else(|| {
            invalid_data(format!(
                "{} has no checkpoint to replay from",
                path.display()
            ))
        })?;
    let rules = CommandRules {
        terrain: config.terrain.as_deref(),
        spawn: config.spawn,
        tick: 0,
        content: &config.content,
    };
    replay(&source, rules)
        .map(|(report, _world)| report)
        .map_err(|e| invalid_data(format!("replay {}: {e}", path.display())))
}

/// Replays the commands logged in the database at `config.db_path` since tick `tick`: from the
/// newest checkpoint at or before it that keeps its world, through the last op logged. When
/// they cause the logged facts again (RFC-0008 invariant 2), the world the replay ends with
/// must also equal the newest saved world (invariant 1); a difference is reported as a
/// divergence at the newest checkpoint. A test shard boots on a fresh database, saves its boot
/// checkpoint at tick 0, and checks its whole run with `tick` 0.
///
/// The replay never crosses a fork or a restart of the shard: players online before a restart
/// are gone from the world it boots into without a logged `LogOut`, so a replay across one
/// diverges there.
///
/// # Errors
///
/// As [`replay_op_log`], and [`io::ErrorKind::InvalidData`] when no kept checkpoint at or
/// before `tick` is on the active branch, `tick` was compacted away, or the log lost ticks
/// after that checkpoint.
pub fn replay_op_log_from(config: &ShardConfig, tick: u64) -> io::Result<ReplayReport> {
    let (db, path) = open_for_replay(config)?;
    let history = db
        .load_replay_from(tick)
        .map_err(|e| invalid_data(format!("load {}: {e}", path.display())))?;
    let rules = CommandRules {
        terrain: config.terrain.as_deref(),
        spawn: config.spawn,
        tick: 0,
        content: &config.content,
    };
    replay_history(&history, rules)
        .map_err(|e| invalid_data(format!("replay {}: {e}", path.display())))
}

fn open_for_replay(config: &ShardConfig) -> io::Result<(WorldDb, &std::path::Path)> {
    let path = config.db_path.as_deref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "a command replay needs a database path",
        )
    })?;
    let db = WorldDb::open_read_only(path)
        .map_err(|e| invalid_data(format!("open {}: {e}", path.display())))?;
    Ok((db, path))
}

/// Replays `history` and compares the replayed world with the newest saved world at the point
/// of the log that world contains (its checkpoint's `last_op_id`); the ops logged after that
/// save are still replayed and checked.
pub(crate) fn replay_history(
    history: &HistoryReplay,
    rules: CommandRules<'_>,
) -> Result<ReplayReport, String> {
    let check = SavedWorldCheck {
        last_op_id: history.newest.last_op_id,
        tick: history.newest.tick,
        world: &history.newest_world,
    };
    replay_checking(&history.source, rules, Some(check)).map(|(report, _world)| report)
}

/// A saved world the replay must have rebuilt once it has applied every op up to
/// `last_op_id`.
struct SavedWorldCheck<'a> {
    last_op_id: u64,
    tick: u64,
    world: &'a WorldSnapshot,
}

impl SavedWorldCheck<'_> {
    fn compare(&self, replayed: &EcsrWorld) -> Result<(), Divergence> {
        match world_difference(&replayed.snapshot(), self.world) {
            None => Ok(()),
            Some(reason) => Err(Divergence {
                op_id: self.last_op_id,
                tick: self.tick,
                reason: format!("the replayed world differs from the newest saved world: {reason}"),
            }),
        }
    }
}

/// The first difference between the world a replay rebuilt and the world the shard saved, or
/// `None` when they are equal.
fn world_difference(replayed: &WorldSnapshot, saved: &WorldSnapshot) -> Option<String> {
    if replayed == saved {
        return None;
    }
    if replayed.cursors != saved.cursors {
        return Some(format!(
            "serial cursors {:?} replayed, {:?} saved",
            replayed.cursors, saved.cursors
        ));
    }
    let serials = |world: &WorldSnapshot| -> Vec<Serial> {
        world.entities.iter().map(|entity| entity.serial).collect()
    };
    let (ours, theirs) = (serials(replayed), serials(saved));
    if let Some(serial) = ours.iter().find(|serial| !theirs.contains(serial)) {
        return Some(format!("{serial} exists only in the replayed world"));
    }
    if let Some(serial) = theirs.iter().find(|serial| !ours.contains(serial)) {
        return Some(format!("{serial} exists only in the saved world"));
    }
    if let Some((entity, _)) = replayed
        .entities
        .iter()
        .zip(&saved.entities)
        .find(|(a, b)| a != b)
    {
        return Some(format!("{} differs", entity.serial));
    }
    if replayed.relations != saved.relations {
        return Some("the relations differ".to_string());
    }
    Some("the prefabs or factions differ".to_string())
}

/// Replays `source` and returns the report with the world the replay ended with.
///
/// # Errors
///
/// A message when the checkpoint world cannot be restored.
pub(crate) fn replay(
    source: &ReplaySource,
    rules: CommandRules<'_>,
) -> Result<(ReplayReport, EcsrWorld), String> {
    replay_checking(source, rules, None)
}

/// As [`replay`], also comparing the replayed world with `saved` once every op it contains has
/// been applied; a difference is the replay's divergence.
fn replay_checking(
    source: &ReplaySource,
    rules: CommandRules<'_>,
    mut saved: Option<SavedWorldCheck<'_>>,
) -> Result<(ReplayReport, EcsrWorld), String> {
    let mut world = EcsrWorld::from_snapshot(&source.snapshot)
        .map_err(|e| format!("restore checkpoint {}: {e}", source.checkpoint.id))?;
    world.set_fact_recording(true);
    let mut replay = Replay {
        land: None,
        floor: None,
        holes: breaches::holes(&world),
        world,
        checkpoint: &source.snapshot,
        rules,
        session_mobiles: SessionMobiles::default(),
        report: ReplayReport::starting_at(source.checkpoint.tick),
    };
    replay.dig().map_err(|e| e.to_string())?;
    let mut ops = source.ops.iter().peekable();
    while let Some(op) = ops.next() {
        if let Some(check) = saved.take_if(|check| op.id() > check.last_op_id)
            && let Err(divergence) = check.compare(&replay.world)
        {
            replay.report.divergence = Some(divergence);
            break;
        }
        let outcome = match op {
            LoggedOp::Fact(logged) => replay.input(logged),
            LoggedOp::Command(command) => {
                let mut caused = Vec::new();
                while let Some(LoggedOp::Fact(fact)) = ops.peek()
                    && fact.cause == Some(command.id)
                {
                    caused.push(fact);
                    ops.next();
                }
                replay.command(command, &caused)
            }
        };
        if let Err(divergence) = outcome {
            replay.report.divergence = Some(divergence);
            break;
        }
    }
    if replay.report.divergence.is_none()
        && let Some(check) = saved
        && let Err(divergence) = check.compare(&replay.world)
    {
        replay.report.divergence = Some(divergence);
    }
    Ok((replay.report, replay.world))
}

struct Replay<'a> {
    /// The land once it is no longer the one in `rules`: each cycle has a first floor of its own,
    /// and walls of the city come down.
    land: Option<Arc<ClientData>>,
    /// The land with the first floor of the last cycle and every wall standing, when that is not
    /// the one in `rules`.
    floor: Option<Arc<ClientData>>,
    /// Where walls of the city are down.
    holes: Holes,
    world: EcsrWorld,
    checkpoint: &'a WorldSnapshot,
    rules: CommandRules<'a>,
    session_mobiles: SessionMobiles,
    report: ReplayReport,
}

impl Replay<'_> {
    /// The first floor of the last cycle, and the walls that are down.
    fn dig(&mut self) -> io::Result<()> {
        self.floor = floor1::land_of(&self.world, &self.rules.content.plans, self.rules.terrain)?;
        self.open_walls()
    }

    /// Takes the walls that are down out of the land.
    fn open_walls(&mut self) -> io::Result<()> {
        let opened = self.floor.as_deref().or(self.rules.terrain);
        let holed = opened.map(|land| breaches::with_holes(land, &self.holes));
        let holed = holed.transpose().map_err(io::Error::other)?.flatten();
        self.land = holed.map(Arc::new).or_else(|| self.floor.clone());
        Ok(())
    }

    /// Applies a fact that no command caused.
    fn input(&mut self, logged: &LoggedFact) -> Result<(), Divergence> {
        if let Some(cause) = logged.cause {
            return Err(diverged_at_fact(
                logged,
                format!(
                    "the fact names op {cause} as its cause, which is not the command before it"
                ),
            ));
        }
        self.apply(logged)?;
        self.report.inputs += 1;
        Ok(())
    }

    /// Executes a logged command again and compares its outcome and facts with the log.
    fn command(
        &mut self,
        logged: &LoggedCommand,
        caused: &[&LoggedFact],
    ) -> Result<(), Divergence> {
        let record = &logged.record;
        let online_at_checkpoint = record
            .command
            .actor()
            .is_some_and(|actor| !self.world.contains(actor) && self.left_out_of_checkpoint(actor));
        if online_at_checkpoint && record.result != Err(CommandRejection::Failed) {
            for fact in caused {
                self.apply(fact)?;
            }
            self.report.skipped += 1;
            return Ok(());
        }

        let cmd_rules = CommandRules {
            terrain: self.land.as_deref().or(self.rules.terrain),
            tick: logged.tick,
            ..self.rules
        };
        let hole = breaches::hole_of(&self.world, &record.command);
        let outcome = command::execute(&mut self.world, cmd_rules, &record.command);
        self.session_mobiles.note(&record.command, outcome);
        let replayed = self.session_mobiles.loggable(self.world.drain_facts());
        let result = outcome.map(|_| ());
        if result != record.result {
            return Err(diverged_at_command(
                logged,
                format!(
                    "{:?} was logged as {} but replays as {}",
                    record.command,
                    describe(record.result),
                    describe(result)
                ),
            ));
        }
        compare_facts(logged, caused, &replayed)?;
        if matches!(
            record.command,
            GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle { .. })
        ) && result.is_ok()
        {
            self.dig()
                .map_err(|err| diverged_at_command(logged, err.to_string()))?;
        }
        if let (Some((place, open)), true) = (hole, result.is_ok()) {
            if open {
                self.holes.insert(place);
            } else {
                self.holes.remove(&place);
            }
            self.open_walls()
                .map_err(|err| diverged_at_command(logged, err.to_string()))?;
        }
        self.report.commands += 1;
        self.report.facts += caused.len();
        Ok(())
    }

    /// Whether `serial` was handed out before the checkpoint but is not in its world: a mobile
    /// that was online then, or one already gone.
    fn left_out_of_checkpoint(&self, serial: Serial) -> bool {
        serial.is_mobile()
            && serial.raw() < self.checkpoint.cursors.next_mobile
            && self
                .checkpoint
                .entities
                .binary_search_by_key(&serial, |entity| entity.serial)
                .is_err()
    }

    fn apply(&mut self, logged: &LoggedFact) -> Result<(), Divergence> {
        self.world.apply_fact(&logged.fact).map_err(|e| {
            diverged_at_fact(logged, format!("the logged fact no longer applies: {e}"))
        })
    }
}

/// Compares, in order, the facts a command caused in the log with those it caused again.
fn compare_facts(
    command: &LoggedCommand,
    logged: &[&LoggedFact],
    replayed: &[Fact],
) -> Result<(), Divergence> {
    for (index, replayed_fact) in replayed.iter().enumerate() {
        match logged.get(index) {
            Some(logged_fact) if logged_fact.fact == *replayed_fact => {}
            Some(logged_fact) => {
                return Err(diverged_at_fact(
                    logged_fact,
                    format!(
                        "op {} logged {:?} but replays {replayed_fact:?}",
                        command.id, logged_fact.fact
                    ),
                ));
            }
            None => {
                return Err(diverged_at_command(
                    command,
                    format!("replays an extra fact the log does not have: {replayed_fact:?}"),
                ));
            }
        }
    }
    match logged.get(replayed.len()) {
        Some(missing) => Err(diverged_at_fact(
            missing,
            format!(
                "op {} logged {:?} but no longer causes it",
                command.id, missing.fact
            ),
        )),
        None => Ok(()),
    }
}

fn describe(result: Result<(), CommandRejection>) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(rejection) => rejection.as_str(),
    }
}

fn diverged_at_command(command: &LoggedCommand, reason: String) -> Divergence {
    Divergence {
        op_id: command.id,
        tick: command.tick,
        reason,
    }
}

fn diverged_at_fact(fact: &LoggedFact, reason: String) -> Divergence {
    Divergence {
        op_id: fact.id,
        tick: fact.tick,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};

    use tokio::sync::mpsc;
    use uo_ecsr::{CombatCmd, GameCommand, RuleKey};
    use uo_net::SessionId;
    use uo_types::{Direction, Facet, Layer, Point3D, Serial};

    use super::*;
    use crate::{
        TimelineStart, boot::build_world, boot::open_db, state::Persistence, state::ShardState,
        state::without_session_mobiles,
    };

    fn rules(config: &ShardConfig) -> CommandRules<'_> {
        CommandRules {
            terrain: config.terrain.as_deref(),
            spawn: config.spawn,
            tick: 0,
            content: &config.content,
        }
    }

    fn shard(db: WorldDb, world: EcsrWorld, tick: u64) -> ShardState {
        let (tx, _rx) = mpsc::channel(256);
        ShardState::new(
            ShardConfig {
                starter_horse: false,
                ..ShardConfig::default()
            },
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        )
    }

    /// Three ticks of play with a checkpoint after the first, while Ann is online:
    /// * tick 1: a guard appears, Ann logs in and steps east; then the checkpoint.
    /// * tick 2: Ann enters war mode, Bob logs in, steps east and turns north, the guard turns,
    ///   a lantern appears with no command, a command about a missing mobile fails, Ann leaves.
    /// * tick 3: Bob enters war mode and leaves, and the guard steps west.
    ///
    /// Returns the shard and the guard's serial.
    async fn play(state: &mut ShardState) -> Result<Serial, String> {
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
        let (ann, bob) = (SessionId(1), SessionId(2));
        state
            .handle_login_character(ann, "Ann".to_string(), 0)
            .await;
        state
            .handle_move_request(ann, Direction::East, false, 0)
            .await;
        state.run_tick(0.05).await;
        if !state.save_world() {
            return Err("the checkpoint was not saved".to_string());
        }

        state.handle_war_mode(ann, true).await;
        state
            .handle_login_character(bob, "Bob".to_string(), 0)
            .await;
        state
            .handle_move_request(bob, Direction::East, false, 0)
            .await;
        state
            .handle_move_request(bob, Direction::North, false, 1)
            .await;
        state
            .apply_command(GameCommand::Move {
                mobile: guard,
                direction: Direction::West,
                running: false,
            })
            .map_err(|e| format!("{e:?}"))?;
        let lantern = state
            .world
            .spawn_item("Lantern", None, Some(0x0A25))
            .map_err(|e| e.to_string())?;
        state
            .world
            .place_item_on_ground(lantern, Facet::Felucca, Point3D::new(1496, 1629, 10))
            .map_err(|e| e.to_string())?;
        let ghost = GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: Serial::new(0x0000_7777),
            war_mode: true,
        });
        if state.apply_command(ghost) != Err(CommandRejection::Failed) {
            return Err("a command about a missing mobile must fail".to_string());
        }
        state.handle_disconnect(ann).await;
        state.run_tick(0.05).await;

        state.handle_war_mode(bob, true).await;
        state.handle_disconnect(bob).await;
        state
            .apply_command(GameCommand::Move {
                mobile: guard,
                direction: Direction::West,
                running: false,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.run_tick(0.05).await;
        Ok(guard)
    }

    async fn played() -> Result<(ShardState, ReplaySource), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        play(&mut state).await?;
        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        Ok((state, source))
    }

    /// RFC-0008 invariant 2: on the same build, the commands logged after a checkpoint cause
    /// the logged facts again, and the replayed world ends where the shard's did.
    #[tokio::test]
    async fn replayed_commands_cause_the_logged_facts_again() -> Result<(), String> {
        let (state, source) = played().await?;
        assert_eq!(source.checkpoint.tick, 1);

        let (report, world) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(report.checkpoint_tick, 1);
        assert_eq!(
            report.skipped, 2,
            "Ann was online at the checkpoint: her war mode and her leaving are skipped"
        );
        assert_eq!(
            report.commands, 9,
            "Bob's five commands and his backpack, the guard's two and the failed one"
        );
        assert!(report.facts > 0, "the guard's turn and step caused facts");
        assert!(report.inputs > 0, "the lantern appeared with no command");

        let online = state.serial_to_session.keys().copied().collect();
        assert!(state.serial_to_session.is_empty(), "everyone left");
        assert_eq!(
            world.snapshot(),
            without_session_mobiles(state.world.snapshot(), &online),
            "the replay ends in the world the shard reached"
        );
        Ok(())
    }

    /// RFC-0019 and RFC-0020: creatures appear, walk and run from players through logged
    /// commands, so a replay of the log spawns them on the same tiles and moves them the same
    /// way.
    #[tokio::test]
    async fn creatures_spawn_and_walk_again_in_a_replay() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        state.config.creatures = vec![crate::CreatureSpawn {
            name: "a rabbit".to_string(),
            key: RuleKey::of("rabbit"),
            body: 0x00CD,
            hue: 0,
            temper: uo_ecsr::Temper::Timid,
            facet: Facet::Felucca,
            home: Point3D::new(1500, 1629, 10),
            range: 4,
            count: 3,
            loot: Vec::new(),
            stats: None,
            poison: None,
        }];
        // Nobody near: they appear, but stand still.
        state.run_tick(0.05).await;
        let rabbits = state.world.creatures();
        assert_eq!(rabbits.len(), 3);
        let stand: Vec<_> = rabbits
            .iter()
            .map(|(serial, _)| state.world.mobile_snapshot(*serial).map(|s| s.pos))
            .collect();
        for _ in 0..100 {
            state.run_tick(0.05).await;
        }
        let still: Vec<_> = rabbits
            .iter()
            .map(|(serial, _)| state.world.mobile_snapshot(*serial).map(|s| s.pos))
            .collect();
        assert_eq!(stand, still, "nobody to see them, nobody moves");

        // Ann comes near: they wake up and wander.
        state
            .handle_login_character(SessionId(1), "Ann".to_string(), 0)
            .await;
        for _ in 0..400 {
            state.run_tick(0.05).await;
        }
        let walked: Vec<_> = rabbits
            .iter()
            .map(|(serial, _)| state.world.mobile_snapshot(*serial).map(|s| s.pos))
            .collect();
        assert_ne!(walked, still, "with Ann near they walked");
        state.handle_disconnect(SessionId(1)).await;
        state.run_tick(0.05).await;

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let ran = source
            .ops
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    LoggedOp::Command(logged) if matches!(
                        logged.record.command,
                        GameCommand::Move { running: true, .. }
                    )
                )
            })
            .count();
        assert!(ran > 0, "the timid rabbits ran from Ann");
        let (report, world) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert!(report.commands > 10, "{report}");
        assert_eq!(
            world.snapshot(),
            state.world.snapshot(),
            "the replay ends with every rabbit where the shard left it"
        );
        Ok(())
    }

    /// RFC-0023: a fight, a death, a resurrection at an ankh and a corpse's decay are all
    /// logged commands (`Strike` carries its rolled damage), so a replay lands the same blows,
    /// kills the same character and ends in the same world without rolling.
    #[tokio::test]
    async fn a_death_and_a_resurrection_come_back_in_a_replay() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        let (facet, spawn) = state.config.spawn;
        for command in [
            GameCommand::DefineItemType {
                item_type: "ankh".to_string(),
                name: "an ankh".to_string(),
                graphic: 0x0003,
                hue: 0,
                weight: 255,
            },
            GameCommand::SpawnItem {
                item_type: "ankh".to_string(),
                facet,
                at: Point3D::new(spawn.x, spawn.y + 3, spawn.z),
                amount: 1,
                hue: None,
            },
        ] {
            state.apply_command(command).map_err(|e| format!("{e:?}"))?;
        }
        let (ann, bob) = (SessionId(1), SessionId(2));
        for (session, name) in [(ann, "Ann"), (bob, "Bob")] {
            state
                .handle_login_character(session, name.to_string(), 0)
                .await;
        }
        let hero = *state.session_to_serial.get(&ann).ok_or("Ann's character")?;
        let rival = *state.session_to_serial.get(&bob).ok_or("Bob's character")?;
        let living = state
            .world
            .mobile_snapshot(hero)
            .map_err(|e| e.to_string())?;
        // Bob fights Ann, who never fights back: players pick their own fights.
        state.handle_war_mode(bob, true).await;
        state.handle_attack_request(bob, hero).await;
        assert_eq!(state.world.combatant(rival), Some(hero));
        for _ in 0..20_000 {
            state.run_tick(0.05).await;
            if state.world.dead(hero).is_some() {
                break;
            }
        }
        let dead = state.world.dead(hero).ok_or("Bob killed Ann")?;
        assert_eq!((dead.body, dead.hue), (living.body, living.hue));
        let ghost = state
            .world
            .mobile_snapshot(hero)
            .map_err(|e| e.to_string())?;
        assert_eq!(ghost.body, uo_ecsr::ghost_body(living.body));
        assert!(!ghost.war_mode, "a ghost is at peace");
        assert_eq!(state.world.combatant(hero), None);
        assert_eq!(
            state.world.combatant(rival),
            None,
            "Bob stopped fighting her"
        );
        let corpse = *state.world.corpses().first().ok_or("her corpse")?;
        let lying = state.world.ground_item(corpse).map_err(|e| e.to_string())?;
        assert_eq!((lying.amount, lying.pos), (living.body, living.pos));
        let worn: Vec<_> = state
            .world
            .worn_items(hero)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|worn| worn.layer)
            .collect();
        assert!(worn.contains(&Layer::OuterTorso), "she wears a death robe");
        state.handle_war_mode(ann, true).await;
        state.handle_attack_request(ann, rival).await;
        assert_eq!(
            state.world.combatant(hero),
            None,
            "a ghost's attack is refused"
        );
        state.handle_attack_request(bob, hero).await;
        assert_eq!(
            state.world.combatant(rival),
            None,
            "a ghost cannot be attacked"
        );

        // Two tiles from the ankh she lives again, with a tenth of her hits.
        state
            .handle_move_request(ann, Direction::South, false, 0)
            .await;
        state
            .handle_move_request(ann, Direction::South, false, 1)
            .await;
        assert_eq!(state.world.dead(hero), None, "the ankh brought her back");
        let alive = state
            .world
            .mobile_snapshot(hero)
            .map_err(|e| e.to_string())?;
        assert_eq!((alive.body, alive.hue), (living.body, living.hue));
        let vitals = state.world.vitals_of(hero).map_err(|e| e.to_string())?;
        assert_eq!(vitals.hits, vitals.hits_max / 10);

        for _ in 0..=crate::combat::CORPSE_DECAY {
            state.run_tick(0.05).await;
        }
        assert!(state.world.corpses().is_empty(), "the corpse decayed");
        let healed = state.world.vitals_of(hero).map_err(|e| e.to_string())?;
        let regained = u64::from(healed.hits - vitals.hits);
        assert_eq!(
            regained,
            crate::combat::CORPSE_DECAY / crate::regen::HITS_PERIOD,
            "a hit every 11 s while the corpse decayed"
        );
        state.handle_disconnect(ann).await;
        state.handle_disconnect(bob).await;
        state.run_tick(0.05).await;

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let logged = |wanted: fn(&GameCommand) -> bool| {
            source
                .ops
                .iter()
                .filter(
                    |op| matches!(op, LoggedOp::Command(logged) if wanted(&logged.record.command)),
                )
                .count()
        };
        assert!(
            logged(|c| matches!(c, GameCommand::Combat(CombatCmd::Strike { .. }))) > 1,
            "Bob landed blows"
        );
        assert_eq!(
            logged(|c| matches!(c, GameCommand::Combat(CombatCmd::Resurrect { .. }))),
            1
        );
        assert_eq!(logged(|c| matches!(c, GameCommand::DecayCorpse { .. })), 1);
        assert!(
            logged(|c| matches!(c, GameCommand::Regenerate { hits: 1, .. }))
                >= usize::try_from(regained).map_err(|e| e.to_string())?,
            "each hit regained, during the fight too, is a logged command"
        );
        let (report, world) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(
            world.snapshot(),
            state.world.snapshot(),
            "the replay ends with the same hits, the same robe and no corpse"
        );
        Ok(())
    }

    /// RFC-0015 phase 2: the skills a fight raises are logged `GainSkill` commands that carry
    /// their rolls, so a replay raises the same skills by the same tenths without rolling.
    #[tokio::test]
    async fn skills_that_rise_in_a_fight_come_back_in_a_replay() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        let mut create = |account: u64, name: &str| {
            state
                .apply_command(GameCommand::CreateCharacter {
                    account,
                    slot: 0,
                    name: name.to_string(),
                    look: None,
                })
                .map_err(|e| format!("{e:?}"))?
                .ok_or_else(|| format!("{name}'s serial"))
        };
        let ann = create(1, "Ann")?;
        let bob = create(2, "Bob")?;
        for command in [
            GameCommand::LogIn { mobile: ann },
            GameCommand::LogIn { mobile: bob },
            GameCommand::Combat(CombatCmd::SetWarMode {
                mobile: bob,
                war_mode: true,
            }),
            GameCommand::Combat(CombatCmd::Attack {
                mobile: bob,
                target: Some(ann),
            }),
        ] {
            state.apply_command(command).map_err(|e| format!("{e:?}"))?;
        }
        // About twenty swings, too few to kill Ann.
        for _ in 0..600 {
            state.run_tick(0.05).await;
        }
        let base = |mobile: Serial, skill: u16| {
            state
                .world
                .skills_of(mobile)
                .ok()
                .map_or(0, |skills| skills.get(skill).base)
        };
        assert!(state.world.dead(ann).is_none(), "Ann is still standing");
        assert!(
            base(bob, crate::gains::WRESTLING) > 0,
            "Bob's Wrestling rose"
        );
        assert!(
            base(bob, crate::gains::TACTICS) > 0,
            "his blows taught Tactics"
        );
        assert_eq!(
            state
                .world
                .skills_of(ann)
                .map_err(|e| e.to_string())?
                .total(),
            0,
            "Ann never fought back"
        );
        for mobile in [ann, bob] {
            state
                .apply_command(GameCommand::LogOut { mobile })
                .map_err(|e| format!("{e:?}"))?;
        }
        state.run_tick(0.05).await;

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let gains = source
            .ops
            .iter()
            .filter(|op| {
                matches!(op, LoggedOp::Command(logged)
                    if matches!(logged.record.command, GameCommand::GainSkill { mobile, .. } if mobile == bob))
            })
            .count();
        assert!(gains > 1, "Bob's gains are logged: {gains}");
        let (report, world) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(
            world.snapshot(),
            state.world.snapshot(),
            "the replay ends with the same skills"
        );
        Ok(())
    }

    /// RFC-0015 phase 2: the player whose skill rises sees it at once, as a `0x3A` single
    /// update, and the last update of a skill is the value it has.
    #[tokio::test]
    async fn a_skill_that_rises_reaches_the_skill_window() -> Result<(), String> {
        let (tx, mut rx) = mpsc::channel(4_096);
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
        let (ann, bob) = (SessionId(1), SessionId(2));
        for (session, name) in [(ann, "Ann"), (bob, "Bob")] {
            state
                .handle_login_character(session, name.to_string(), 0)
                .await;
        }
        let hero = *state.session_to_serial.get(&ann).ok_or("Ann's mobile")?;
        let rival = *state.session_to_serial.get(&bob).ok_or("Bob's mobile")?;
        state.handle_war_mode(bob, true).await;
        state.handle_attack_request(bob, hero).await;
        let mut updates = Vec::new();
        for _ in 0..300 {
            state.run_tick(0.05).await;
            while let Ok(command) = rx.try_recv() {
                if let uo_net::NetCommand::Send {
                    session,
                    packet: uo_protocol::ServerPacket::SkillUpdate { skill },
                } = command
                {
                    updates.push((session, skill));
                }
            }
        }
        assert!(
            updates.iter().all(|(session, _)| *session == bob),
            "only Bob is told about Bob's skills"
        );
        let skills = state.world.skills_of(rival).map_err(|e| e.to_string())?;
        let last = updates
            .iter()
            .rev()
            .find(|(_, entry)| {
                Some(entry.id)
                    == uo_types::skill_ids::to_legacy(crate::gains::WRESTLING).map(u16::from)
            })
            .map(|(_, entry)| entry.base)
            .ok_or("a Wrestling update")?;
        assert_eq!(last, skills.get(crate::gains::WRESTLING).base);
        Ok(())
    }

    /// RFC-0015 §5: a stat that rises from use reaches its player's status gump, and only
    /// theirs.
    #[tokio::test]
    async fn a_stat_that_rises_reaches_the_status_gump() -> Result<(), String> {
        let (tx, mut rx) = mpsc::channel(4_096);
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
        let (ann, bob) = (SessionId(1), SessionId(2));
        for (session, name) in [(ann, "Ann"), (bob, "Bob")] {
            state
                .handle_login_character(session, name.to_string(), 0)
                .await;
        }
        let rival = *state.session_to_serial.get(&bob).ok_or("Bob's mobile")?;
        while rx.try_recv().is_ok() {}
        let before = state.world.stats_of(rival).map_err(|e| e.to_string())?;
        let hit = crate::gains::Difficulty::Direct {
            chance: 5_000,
            success: true,
        };
        let mut status = Vec::new();
        for _ in 0..2_000 {
            state.tick += 1;
            state.use_skill(rival, crate::gains::WRESTLING, hit).await;
            while let Ok(command) = rx.try_recv() {
                if let uo_net::NetCommand::Send {
                    session,
                    packet:
                        uo_protocol::ServerPacket::MobileStatus {
                            serial, details, ..
                        },
                } = command
                {
                    status.push((session, serial, details));
                }
            }
            if !status.is_empty() {
                break;
            }
        }
        let after = state.world.stats_of(rival).map_err(|e| e.to_string())?;
        assert_ne!(before, after, "Wrestling raised a stat");
        let [(session, serial, Some(details))] = status.as_slice() else {
            return Err(format!("one full status: {status:?}"));
        };
        assert_eq!((*session, *serial), (bob, rival), "only Bob, about Bob");
        let after = after.ok_or("Bob's own stats")?;
        assert_eq!(
            (details.strength, details.dexterity, details.intelligence),
            (after.str_val, after.dex_val, after.int_val)
        );
        Ok(())
    }

    /// RFC-0021: item types and the items placed on the ground come from logged commands, so
    /// a replay defines the same types and places the same items, and a type redefined after
    /// a restart reaches the items that share it.
    #[tokio::test]
    async fn item_types_and_ground_items_come_back_in_a_replay() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        let gold = crate::ItemType {
            item_type: "GoldCoin".to_string(),
            name: "gold coin".to_string(),
            graphic: 0x0EED,
            hue: 0,
            weight: 0,
        };
        state.config.item_types = vec![gold.clone()];
        state.config.items = vec![crate::ItemPlacement {
            item_type: "GoldCoin".to_string(),
            facet: Facet::Felucca,
            at: Point3D::new(1500, 1629, 10),
            amount: 50,
            hue: None,
        }];
        state.run_tick(0.05).await;
        let placed = state
            .world
            .items_in_range(Facet::Felucca, Point3D::new(1500, 1629, 10), 0);
        assert_eq!(placed.len(), 1);
        for _ in 0..400 {
            state.run_tick(0.05).await;
        }
        assert_eq!(
            state
                .world
                .items_in_range(Facet::Felucca, Point3D::new(1500, 1629, 10), 0),
            placed,
            "a filled placement places nothing more"
        );
        state.config.item_types = vec![crate::ItemType {
            graphic: 0x0EEE,
            ..gold
        }];
        state.next_item_check = 0;
        state.run_tick(0.05).await;
        let pile = state
            .world
            .ground_item(placed[0])
            .map_err(|e| e.to_string())?;
        assert_eq!((pile.graphic, pile.amount), (0x0EEE, 50));

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let (report, world) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(report.commands, 3, "{report}");
        assert_eq!(world.snapshot(), state.world.snapshot());
        Ok(())
    }

    /// RFC-0006 pillar B4: mirror spirit spawns, symmetric entanglement, perturbations, decay,
    /// and severing replay identically with zero divergence.
    #[tokio::test]
    async fn mirror_entanglement_commands_replay_without_divergence() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        let pos = Point3D::new(1495, 1629, 10);

        state
            .apply_command(GameCommand::DefineItemType {
                item_type: "ShrineObelisk".to_string(),
                name: "shrine obelisk".to_string(),
                graphic: 0x1183,
                hue: 0,
                weight: 100,
            })
            .map_err(|e| format!("{e:?}"))?;
        let obelisk = state
            .apply_command(GameCommand::SpawnItem {
                item_type: "ShrineObelisk".to_string(),
                facet: Facet::Felucca,
                at: pos,
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("obelisk serial")?;
        let wisp = state
            .apply_command(GameCommand::SpawnMirrorSpirit {
                name: "Obelisk Wisp".to_string(),
                body: 0x003A,
                material_facet: Facet::Felucca,
                mirror_facet: Facet::Malas,
                at: pos,
                phase_hue: 0x0480,
                anchor_strength: 1000,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("wisp serial")?;
        state
            .apply_command(GameCommand::EntangleEntities {
                a: obelisk,
                b: wisp,
            })
            .map_err(|e| format!("{e:?}"))?;
        // Self-entanglement is refused and still logged deterministically.
        assert_eq!(
            state.apply_command(GameCommand::EntangleEntities { a: wisp, b: wisp }),
            Err(CommandRejection::Failed)
        );
        state
            .apply_command(GameCommand::PerturbMirror {
                anchor: obelisk,
                intensity: 400,
                reason: "first tremor".to_string(),
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::StepMirrorPhase { decay: 100 })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::SeverEntanglement {
                a: obelisk,
                b: wisp,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.run_tick(0.05).await;

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let (report, world) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(report.commands, 8, "{report}");
        assert_eq!(world.snapshot(), state.world.snapshot());
        Ok(())
    }

    /// RFC-0018 Phase 0: dense social relations, nested collectives, crises, and aggregate
    /// recomputations execute through `GameCommand` and replay deterministically with zero
    /// divergence.
    #[tokio::test]
    async fn social_relations_collectives_and_crises_replay_deterministically() -> Result<(), String>
    {
        use uo_ecsr::{CollectiveRole, CrisisStage, RelationKind, SocialRelation};

        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);

        // Spawn two persistent mobiles and an item charter.
        let alice = state
            .apply_command(GameCommand::CreateCharacter {
                account: 10,
                slot: 0,
                name: "Alice".to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("alice serial")?;
        let bob = state
            .apply_command(GameCommand::CreateCharacter {
                account: 11,
                slot: 0,
                name: "Bob".to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("bob serial")?;
        let guild = state
            .apply_command(GameCommand::SpawnCollective {
                name: "MerchantsGuild".to_string(),
                kind: "guild".to_string(),
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("guild serial")?;
        let polity = state
            .apply_command(GameCommand::SpawnCollective {
                name: "BritainPolity".to_string(),
                kind: "polity".to_string(),
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("polity serial")?;
        let crisis = state
            .apply_command(GameCommand::SpawnCrisis {
                name: "GoblinIncursion".to_string(),
                facet: Some(Facet::Felucca),
                center: Point3D::new(1500, 1630, 10),
                radius: 24,
                intensity: 300,
                stage: CrisisStage::Seed,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("crisis serial")?;
        state.run_tick(0.05).await;

        let social_commands = [
            GameCommand::SetSocialRelation {
                subject: alice,
                target: bob,
                relation: SocialRelation::Knows,
            },
            GameCommand::SetSocialRelation {
                subject: alice,
                target: bob,
                relation: SocialRelation::Opinion(600),
            },
            GameCommand::SetSocialRelation {
                subject: bob,
                target: guild,
                relation: SocialRelation::Owes(450),
            },
            GameCommand::SetSocialRelation {
                subject: alice,
                target: bob,
                relation: SocialRelation::TradesWith,
            },
            GameCommand::SetSocialRelation {
                subject: alice,
                target: guild,
                relation: SocialRelation::CollectiveMember(CollectiveRole::Founder),
            },
            GameCommand::SetSocialRelation {
                subject: bob,
                target: guild,
                relation: SocialRelation::CollectiveMember(CollectiveRole::Member),
            },
            GameCommand::SetSocialRelation {
                subject: guild,
                target: polity,
                relation: SocialRelation::CollectiveMember(CollectiveRole::Agent),
            },
            GameCommand::SetSocialRelation {
                subject: guild,
                target: crisis,
                relation: SocialRelation::HostileTo,
            },
            GameCommand::SetCrisisStage {
                crisis,
                stage: CrisisStage::Peak,
                intensity: Some(800),
            },
            GameCommand::RecomputeCollectiveAggregates { collective: guild },
            GameCommand::RemoveSocialRelation {
                subject: alice,
                target: bob,
                kind: RelationKind::TradesWith,
            },
        ];
        for cmd in social_commands {
            state.apply_command(cmd).map_err(|e| format!("{e:?}"))?;
        }
        // Invalid recompute on non-collective is rejected and still logged cleanly.
        let invalid =
            state.apply_command(GameCommand::RecomputeCollectiveAggregates { collective: alice });
        assert_eq!(invalid, Err(CommandRejection::Failed));
        state.run_tick(0.05).await;

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let (report, replayed_world) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(report.commands, 17, "{report}");
        assert_eq!(replayed_world.snapshot(), state.world.snapshot());
        assert_eq!(
            replayed_world
                .collective(guild)
                .map_err(|e| e.to_string())?
                .map(|c| (c.member_count, c.wealth, c.threat)),
            Some((2, 450, 500))
        );
        assert!(replayed_world.flecs_table_count() < 600);
        Ok(())
    }

    #[tokio::test]
    async fn a_changed_fact_is_reported_where_the_replay_differs() -> Result<(), String> {
        let (state, mut source) = played().await?;
        let tampered = source
            .ops
            .iter_mut()
            .find_map(|op| match op {
                LoggedOp::Fact(fact) if fact.cause.is_some() => Some(fact),
                _ => None,
            })
            .ok_or("a caused fact")?;
        tampered.fact = Fact::DefineFaction {
            name: "Tampered".to_string(),
        };
        let tampered_id = tampered.id;

        let (report, _) = replay(&source, rules(&state.config))?;
        let divergence = report.divergence.ok_or("the change is found")?;
        assert_eq!(divergence.op_id, tampered_id);
        assert!(divergence.reason.contains("Tampered"), "{divergence}");
        Ok(())
    }

    #[tokio::test]
    async fn a_changed_outcome_is_reported_at_its_command() -> Result<(), String> {
        let (state, mut source) = played().await?;
        let failed = source
            .ops
            .iter_mut()
            .find_map(|op| match op {
                LoggedOp::Command(command)
                    if command.record.result == Err(CommandRejection::Failed) =>
                {
                    Some(command)
                }
                _ => None,
            })
            .ok_or("the failed command")?;
        failed.record.result = Err(CommandRejection::Blocked);
        let failed_id = failed.id;

        let (report, _) = replay(&source, rules(&state.config))?;
        let divergence = report.divergence.ok_or("the change is found")?;
        assert_eq!(divergence.op_id, failed_id);
        assert!(
            divergence
                .reason
                .contains("logged as blocked but replays as failed"),
            "{divergence}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_missing_or_extra_fact_is_reported() -> Result<(), String> {
        let (state, source) = played().await?;
        let cause = source
            .ops
            .iter()
            .find_map(|op| match op {
                LoggedOp::Fact(fact) => fact.cause,
                LoggedOp::Command(_) => None,
            })
            .ok_or("a caused fact")?;
        let last_caused = source
            .ops
            .iter()
            .rposition(|op| matches!(op, LoggedOp::Fact(fact) if fact.cause == Some(cause)))
            .ok_or("the command's last fact")?;

        // The log lost the command's last fact: the replay causes one more than it has.
        let mut missing = source.clone();
        missing.ops.remove(last_caused);
        let (report, _) = replay(&missing, rules(&state.config))?;
        let divergence = report.divergence.ok_or("the lost fact is found")?;
        assert_eq!(divergence.op_id, cause, "{divergence}");
        assert!(divergence.reason.contains("extra fact"), "{divergence}");

        // The log has one more fact for the command than it causes.
        let mut extra = source.clone();
        let LoggedOp::Fact(mut planted) = source.ops[last_caused].clone() else {
            return Err("not a fact".to_string());
        };
        planted.id = u64::MAX;
        extra.ops.insert(last_caused + 1, LoggedOp::Fact(planted));
        let (report, _) = replay(&extra, rules(&state.config))?;
        let divergence = report.divergence.ok_or("the planted fact is found")?;
        assert_eq!(divergence.op_id, u64::MAX, "{divergence}");
        assert!(
            divergence.reason.contains("no longer causes"),
            "{divergence}"
        );
        Ok(())
    }

    /// A test shard's whole run: the replay starts at the checkpoint saved at boot (tick 0),
    /// crosses the later checkpoints, re-runs every command, and ends in the world the shard
    /// saved last (RFC-0008 invariants 1 and 2). A saved world that differs is a divergence.
    #[tokio::test]
    async fn a_replay_from_boot_covers_the_whole_run() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-replay-boot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        let _ = std::fs::remove_file(&path);

        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
        let mut state = shard(db.ok_or("a database")?, world, tick);
        let guard = play(&mut state).await?;
        if !state.save_world() {
            return Err("the last checkpoint was not saved".to_string());
        }
        let config = ShardConfig {
            db_path: Some(path.clone()),
            ..ShardConfig::default()
        };

        let newest = replay_op_log(&config).map_err(|e| e.to_string())?;
        assert_eq!(
            (newest.checkpoint_tick, newest.commands),
            (3, 0),
            "the newest checkpoint is after every command"
        );
        // A running shard (or one that crashed) has commands logged after its newest save: the
        // saved world is compared where the log reaches it, and the later ops still replay.
        state
            .apply_command(GameCommand::Move {
                mobile: guard,
                direction: Direction::South,
                running: false,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.run_tick(0.05).await;
        let whole = replay_op_log_from(&config, 0).map_err(|e| e.to_string())?;
        assert_eq!(whole.divergence, None, "{whole}");
        assert_eq!(whole.checkpoint_tick, 0);
        assert_eq!(
            (whole.commands, whole.skipped),
            (15, 0),
            "the nine after the tick-1 checkpoint, Ann's two it skipped, her login, backpack and \
             step before it (nobody was online at boot), and the guard's step after the last save"
        );
        let mid = replay_op_log_from(&config, 2).map_err(|e| e.to_string())?;
        assert_eq!((mid.checkpoint_tick, &mid.divergence), (1, &None), "{mid}");

        let reader = WorldDb::open_read_only(&path).map_err(|e| e.to_string())?;
        let mut history = reader.load_replay_from(0).map_err(|e| e.to_string())?;
        history.newest_world.entities.pop();
        let report = replay_history(&history, rules(&config))?;
        let divergence = report
            .divergence
            .ok_or("a different saved world is found")?;
        assert_eq!(divergence.tick, history.newest.tick);
        assert!(
            divergence
                .reason
                .contains("exists only in the replayed world"),
            "{divergence}"
        );
        drop(reader);
        drop(state);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The replay tool reads a database file beside the shard without writing to it, and the
    /// boot checkpoint keeps every replay inside one run of the shard.
    #[tokio::test]
    async fn the_replay_tool_reads_a_database_file_and_changes_nothing() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-replay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        let _ = std::fs::remove_file(&path);

        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
        let mut state = shard(db.ok_or("a database")?, world, tick);
        play(&mut state).await?;
        let config = ShardConfig {
            db_path: Some(path.clone()),
            ..ShardConfig::default()
        };
        let logged_ops = || -> Result<usize, String> {
            let reader = WorldDb::open_read_only(&path).map_err(|e| e.to_string())?;
            Ok(reader.ops_after(0).map_err(|e| e.to_string())?.len())
        };
        let before = logged_ops()?;

        // The shard is still running: the replay is a sidecar reader.
        let report = replay_op_log(&config).map_err(|e| e.to_string())?;
        assert_eq!(report.divergence, None, "{report}");
        // As in `replayed_commands_cause_the_logged_facts_again`: Bob's backpack is the ninth.
        assert_eq!((report.commands, report.skipped), (9, 2));
        assert!(
            report.to_string().contains("the op-log is reproduced"),
            "{report}"
        );
        assert_eq!(logged_ops()?, before, "the replay logged nothing");
        drop(state);

        // A restart saves a checkpoint of the world it boots into, so the next replay starts
        // after the restart and has nothing before it to re-run.
        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
        drop(db);
        let report = replay_op_log(&config).map_err(|e| e.to_string())?;
        assert_eq!(
            (report.checkpoint_tick, report.commands, report.divergence),
            (3, 0, None)
        );

        let no_path = replay_op_log(&ShardConfig::default()).map(|_| ());
        assert_eq!(
            no_path.map_err(|e| e.kind()),
            Err(io::ErrorKind::InvalidInput)
        );
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[tokio::test]
    async fn physical_claims_and_item_agency_commands_replay_deterministically()
    -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);

        let guildmaster = state
            .apply_command(GameCommand::CreateCharacter {
                account: 1,
                slot: 0,
                name: "Guildmaster".to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("guildmaster serial")?;
        let debtor = state
            .apply_command(GameCommand::CreateCharacter {
                account: 2,
                slot: 0,
                name: "Debtor".to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("debtor serial")?;
        let bailiff = state
            .apply_command(GameCommand::CreateCharacter {
                account: 3,
                slot: 0,
                name: "Bailiff".to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("bailiff serial")?;
        for m in [guildmaster, debtor, bailiff] {
            state
                .apply_command(GameCommand::LogIn { mobile: m })
                .map_err(|e| format!("{e:?}"))?;
        }
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: "Strongbox".to_string(),
                name: "strongbox".to_string(),
                graphic: 0x0E42,
                hue: 0,
                weight: 10,
            })
            .map_err(|e| format!("{e:?}"))?;
        let strongbox = state
            .apply_command(GameCommand::SpawnItem {
                item_type: "Strongbox".to_string(),
                facet: Facet::Felucca,
                at: Point3D::new(1496, 1629, 10),
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("strongbox serial")?;
        let deed = state
            .apply_command(GameCommand::IssueDocument {
                issuer: guildmaster,
                prefab: Some("deed".to_string()),
                name: "Market Stall #3 Deed".to_string(),
                subject: debtor,
                beneficiary: guildmaster,
                obligation_amount: 500,
                claim_label: "Market Stall #3".to_string(),
                placement: uo_ecsr::DocumentPlacement::Container {
                    container: strongbox,
                },
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("deed serial")?;
        state
            .apply_command(GameCommand::SealDocument {
                issuer: guildmaster,
                document: deed,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::VerifyClaim {
                verifier: bailiff,
                document: deed,
                scrutiny_skill: 500,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::LiftItem {
                mobile: debtor,
                item: deed,
                amount: None,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::DropItem {
                mobile: debtor,
                item: deed,
                target: uo_ecsr::DropTarget::Ground {
                    facet: Facet::Felucca,
                    pos: Point3D::new(1497, 1629, 10),
                },
            })
            .map_err(|e| format!("{e:?}"))?;
        // A refused drop puts the item back where it was lifted.
        state
            .apply_command(GameCommand::LiftItem {
                mobile: debtor,
                item: deed,
                amount: None,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::ReturnHeldItem { mobile: debtor })
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            state.apply_command(GameCommand::ReturnHeldItem { mobile: debtor }),
            Err(CommandRejection::Failed)
        );
        state
            .apply_command(GameCommand::BreakSeal {
                actor: debtor,
                document: deed,
            })
            .map_err(|e| format!("{e:?}"))?;
        // Broken seal makes VerifyClaim fail causally and deterministically.
        assert_eq!(
            state.apply_command(GameCommand::VerifyClaim {
                verifier: bailiff,
                document: deed,
                scrutiny_skill: 200,
            }),
            Err(CommandRejection::Failed)
        );
        state
            .apply_command(GameCommand::DestroyDocument {
                actor: debtor,
                document: deed,
            })
            .map_err(|e| format!("{e:?}"))?;
        state.run_tick(0.05).await;

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let (report, replayed) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(replayed.snapshot(), state.world.snapshot());
        Ok(())
    }

    /// RFC-0025 §1: a stack split by a partial lift and joined again by a drop replays to the
    /// same world, with the remainder under the same serial.
    #[tokio::test]
    async fn split_and_joined_stacks_replay_without_divergence() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        let hero = state
            .apply_command(GameCommand::CreateCharacter {
                account: 1,
                slot: 0,
                name: "Hero".to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("hero serial")?;
        state
            .apply_command(GameCommand::LogIn { mobile: hero })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: "GoldCoin".to_string(),
                name: "gold coin".to_string(),
                graphic: 0x0EED,
                hue: 0,
                weight: 0,
            })
            .map_err(|e| format!("{e:?}"))?;
        let at = Point3D::new(1496, 1629, 10);
        let pile = state
            .apply_command(GameCommand::SpawnItem {
                item_type: "GoldCoin".to_string(),
                facet: Facet::Felucca,
                at,
                amount: 50,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("pile serial")?;
        let left = state
            .apply_command(GameCommand::LiftItem {
                mobile: hero,
                item: pile,
                amount: Some(20),
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("a partial lift leaves a remainder")?;
        assert_eq!(
            state.world.ground_item(left).map(|g| (g.pos, g.amount)),
            Ok((at, 30))
        );
        state
            .apply_command(GameCommand::DropItem {
                mobile: hero,
                item: pile,
                target: uo_ecsr::DropTarget::Stack { stack: left },
            })
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(state.world.ground_item(left).map(|g| g.amount), Ok(50));
        assert!(
            state.world.item_stack(pile).is_err(),
            "the joined item is gone"
        );
        state.run_tick(0.05).await;

        let source = state
            .db
            .as_ref()
            .ok_or("a database")?
            .load_replay()
            .map_err(|e| e.to_string())?
            .ok_or("a checkpoint")?;
        let (report, replayed) = replay(&source, rules(&state.config))?;
        assert_eq!(report.divergence, None, "{report}");
        assert_eq!(replayed.snapshot(), state.world.snapshot());
        Ok(())
    }
}
