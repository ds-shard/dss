//! The world as it was at a past tick (RFC-0008 phase 4).
//!
//! Every checkpoint keeps a copy of the world it saved, so the world at the end of any tick
//! after the oldest copy is that copy plus the facts logged since, up to and including the
//! tick. Facts are applied with no game code, so a past world can be rebuilt by any build that
//! reads the log, not only the one that wrote it. Like the shard's checkpoints, a past world
//! leaves out the players who were online at that tick.
//!
//! [`world_at_tick`] is the read side of rewind: it opens the database read-only and never
//! writes, so it can run beside a live shard. The write side runs when the shard boots
//! ([`TimelineStart`]): rewinding forks a new timeline branch at the tick, from the world rebuilt
//! there, and the shard goes on from it. Nothing is erased, so the shard can be booted on the
//! old branch again later. Only the shard process writes the database, so a rewind needs the
//! shard to restart.

use std::fmt;
use std::io;
use std::path::Path;

use tracing::info;
use uo_db::{Branch, DbError, PastWorld, WorldDb};
use uo_ecsr::{EcsrWorld, WorldSnapshot};

use crate::{boot::invalid_data, config::ShardConfig};

/// A world rebuilt at a past tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldAtTick {
    /// The tick the world was rebuilt at: the end of that tick.
    pub tick: u64,
    /// Tick of the checkpoint the rebuild started from.
    pub checkpoint_tick: u64,
    /// Facts applied on top of that checkpoint's world.
    pub facts: usize,
    /// The rebuilt world.
    pub world: WorldSnapshot,
}

impl fmt::Display for WorldAtTick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mobiles = self.world.entities.iter().filter(|e| e.mobile).count();
        let items = self.world.entities.iter().filter(|e| e.item).count();
        write!(
            f,
            "world at tick {}, rebuilt from the checkpoint at tick {} and {} facts: \
             {mobiles} mobiles, {items} items, {} relations, {} factions",
            self.tick,
            self.checkpoint_tick,
            self.facts,
            self.world.relations.len(),
            self.world.factions.len()
        )
    }
}

/// Rebuilds the world kept in the database at `config.db_path` as it was at the end of tick
/// `tick`.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] when `config.db_path` is `None` or the history does not
/// reach `tick` (it is after the newest tick recorded, or before the oldest checkpoint that
/// keeps its world), and [`io::ErrorKind::InvalidData`] when the database cannot be opened
/// read-only or its history cannot be read or applied.
pub fn world_at_tick(config: &ShardConfig, tick: u64) -> io::Result<WorldAtTick> {
    let path = config.db_path.as_deref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "rebuilding a past world needs a database path",
        )
    })?;
    let db = WorldDb::open_read_only(path)
        .map_err(|e| invalid_data(format!("open {}: {e}", path.display())))?;
    let past = db.load_at_tick(tick).map_err(|e| match e {
        DbError::OutOfHistory(_) => io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{}: {e}", path.display()),
        ),
        other => invalid_data(format!("load {}: {other}", path.display())),
    })?;
    let world = rebuild(&past).map_err(|e| invalid_data(format!("{}: {e}", path.display())))?;
    Ok(WorldAtTick {
        tick,
        checkpoint_tick: past.checkpoint.tick,
        facts: past.facts.len(),
        world: world.snapshot(),
    })
}

/// Where the shard's timeline starts when it boots (RFC-0008 phase 4b).
///
/// The default boots on the branch the database was last moved to, from its newest checkpoint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimelineStart {
    /// Move to this branch first. Its newest checkpoint becomes the saved world.
    pub branch: Option<u64>,
    /// Then fork a new branch at the end of this tick of the branch's history and boot on it,
    /// from the world as it was at that tick.
    pub rewind_to: Option<u64>,
}

/// Every timeline branch of the database at `config.db_path`, oldest first. Opens it
/// read-only.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] when `config.db_path` is `None`, and
/// [`io::ErrorKind::InvalidData`] when the database cannot be opened or read.
pub fn branches(config: &ShardConfig) -> io::Result<Vec<Branch>> {
    let path = config.db_path.as_deref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "listing timeline branches needs a database path",
        )
    })?;
    let db = WorldDb::open_read_only(path)
        .map_err(|e| invalid_data(format!("open {}: {e}", path.display())))?;
    db.branches()
        .map_err(|e| invalid_data(format!("read {}: {e}", path.display())))
}

/// Moves `db` to the timeline `start` asks for, before the shard recovers from it.
pub(crate) fn start_timeline(
    db: &mut WorldDb,
    start: TimelineStart,
    path: &Path,
) -> io::Result<()> {
    let at = |e: DbError| match e {
        DbError::OutOfHistory(_) | DbError::NoSuchBranch(_) => io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{}: {e}", path.display()),
        ),
        other => invalid_data(format!("{}: {other}", path.display())),
    };
    let Some(tick) = start.rewind_to else {
        if let Some(branch) = start.branch {
            db.switch_branch(branch).map_err(at)?;
            info!(branch, "booting on timeline branch");
        }
        return Ok(());
    };
    // Rewinding forks from `--branch` (or the active branch) without switching to it first,
    // so a rewind that fails leaves the active branch and the saved world untouched.
    let from = match start.branch {
        Some(branch) => branch,
        None => db.active_branch().map_err(at)?,
    };
    let past = db.load_at_tick_on_branch(from, tick).map_err(at)?;
    let world = rebuild(&past).map_err(|e| invalid_data(format!("{}: {e}", path.display())))?;
    let branch = db
        .fork_branch_at(from, tick, &world.snapshot())
        .map_err(at)?;
    info!(
        tick,
        branch = branch.id,
        parent = branch.fork.map(|fork| fork.parent),
        "rewound: forked a new timeline branch"
    );
    Ok(())
}

/// Restores the checkpoint world of `past` and applies its facts in log order.
///
/// # Errors
///
/// Names the checkpoint whose world cannot be restored, or the op that cannot be applied.
pub(crate) fn rebuild(past: &PastWorld) -> Result<EcsrWorld, String> {
    let mut world = EcsrWorld::from_snapshot(&past.snapshot).map_err(|e| {
        format!(
            "restore the checkpoint at tick {}: {e}",
            past.checkpoint.tick
        )
    })?;
    for logged in &past.facts {
        world
            .apply_fact(&logged.fact)
            .map_err(|e| format!("apply op {} (tick {}): {e}", logged.id, logged.tick))?;
    }
    Ok(world)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::net::{Ipv4Addr, SocketAddr};

    use tokio::sync::mpsc;
    use uo_ecsr::GameCommand;
    use uo_net::SessionId;
    use uo_types::{Direction, Facet, Point3D, Serial};

    use super::*;
    use crate::{
        boot::build_world, boot::open_db, state::Persistence, state::ShardState,
        state::without_session_mobiles,
    };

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

    /// The world as the shard would save it now: without the players online.
    fn saved_view(state: &ShardState) -> WorldSnapshot {
        let online: BTreeSet<Serial> = state.serial_to_session.keys().copied().collect();
        without_session_mobiles(state.world.snapshot(), &online)
    }

    fn step(state: &mut ShardState, mobile: Serial, direction: Direction) -> Result<(), String> {
        state
            .apply_command(GameCommand::Move {
                mobile,
                direction,
                running: false,
            })
            .map(|_| ())
            .map_err(|e| format!("{e:?}"))
    }

    /// Five ticks of play with checkpoints after ticks 2 and 4, while players come and go.
    /// Returns the world the shard would have saved at the end of each tick, from tick 0.
    async fn play(state: &mut ShardState) -> Result<Vec<WorldSnapshot>, String> {
        let (ann, bob) = (SessionId(1), SessionId(2));
        let mut ticks = vec![saved_view(state)];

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
        ticks.push(saved_view(state));

        state
            .handle_login_character(ann, "Ann".to_string(), 0)
            .await;
        state
            .handle_move_request(ann, Direction::East, false, 0)
            .await;
        step(state, guard, Direction::West)?;
        state.run_tick(0.05).await;
        ticks.push(saved_view(state));
        if !state.save_world() {
            return Err("the checkpoint at tick 2 was not saved".to_string());
        }

        let lantern = state
            .world
            .spawn_item("Lantern", None, Some(0x0A25))
            .map_err(|e| e.to_string())?;
        state
            .world
            .place_item_on_ground(lantern, Facet::Felucca, Point3D::new(1496, 1629, 10))
            .map_err(|e| e.to_string())?;
        state.handle_disconnect(ann).await;
        state.run_tick(0.05).await;
        ticks.push(saved_view(state));

        step(state, guard, Direction::West)?;
        state
            .handle_login_character(bob, "Bob".to_string(), 0)
            .await;
        state.run_tick(0.05).await;
        ticks.push(saved_view(state));
        if !state.save_world() {
            return Err("the checkpoint at tick 4 was not saved".to_string());
        }

        state.handle_war_mode(bob, true).await;
        state.world.despawn(lantern).map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        ticks.push(saved_view(state));
        Ok(ticks)
    }

    /// The world rebuilt at every tick is the world the shard would have saved at that tick,
    /// whichever checkpoint the rebuild starts from.
    #[tokio::test]
    async fn the_world_at_every_tick_is_the_world_the_shard_had() -> Result<(), String> {
        let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
        let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
        let mut state = shard(db, world, tick);
        let ticks = play(&mut state).await?;
        let db = state.db.as_ref().ok_or("a database")?;

        let starts: Vec<u64> = db
            .kept_checkpoints()
            .map_err(|e| e.to_string())?
            .iter()
            .map(|checkpoint| checkpoint.tick)
            .collect();
        assert_eq!(starts, [0, 2, 4], "the boot checkpoint and two autosaves");

        for (tick, expected) in (0..).zip(&ticks) {
            let past = db.load_at_tick(tick).map_err(|e| e.to_string())?;
            let rebuilt = rebuild(&past)?.snapshot();
            assert_eq!(&rebuilt, expected, "tick {tick}");
        }

        // A checkpoint's world is also what the copy before it and the facts since rebuild.
        let kept = db.kept_checkpoints().map_err(|e| e.to_string())?;
        for pair in kept.windows(2) {
            let [earlier, later] = pair else { continue };
            let mut past = db.load_at_tick(later.tick).map_err(|e| e.to_string())?;
            past.snapshot = db
                .checkpoint_world(earlier.id)
                .map_err(|e| e.to_string())?
                .ok_or("a kept world")?;
            past.facts = db
                .facts_after(earlier.last_op_id)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|fact| fact.id <= later.last_op_id)
                .collect();
            let stored = db
                .checkpoint_world(later.id)
                .map_err(|e| e.to_string())?
                .ok_or("a kept world")?;
            assert_eq!(rebuild(&past)?.snapshot(), stored, "{later:?}");
        }
        Ok(())
    }

    /// The tool reads a database file beside the shard and changes nothing.
    #[tokio::test]
    async fn a_past_world_is_read_from_a_database_file() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        let _ = std::fs::remove_file(&path);

        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
        let mut state = shard(db.ok_or("a database")?, world, tick);
        let ticks = play(&mut state).await?;
        let config = ShardConfig {
            db_path: Some(path.clone()),
            ..ShardConfig::default()
        };
        let logged_ops = || -> Result<usize, String> {
            let reader = WorldDb::open_read_only(&path).map_err(|e| e.to_string())?;
            Ok(reader.ops_after(0).map_err(|e| e.to_string())?.len())
        };
        let before = logged_ops()?;

        let at_3 = world_at_tick(&config, 3).map_err(|e| e.to_string())?;
        assert_eq!((at_3.tick, at_3.checkpoint_tick), (3, 2));
        assert_eq!(Some(&at_3.world), ticks.get(3));
        assert!(at_3.facts > 0, "the lantern appeared after the checkpoint");
        let text = at_3.to_string();
        assert!(
            text.starts_with("world at tick 3, rebuilt from the checkpoint at tick 2"),
            "{text}"
        );
        assert!(text.contains("1 mobiles, 1 items"), "{text}");
        assert_eq!(logged_ops()?, before, "reading changed nothing");

        let too_late = world_at_tick(&config, 6).map(|_| ());
        assert_eq!(
            too_late.map_err(|e| e.kind()),
            Err(io::ErrorKind::InvalidInput)
        );
        let no_path = world_at_tick(&ShardConfig::default(), 0).map(|_| ());
        assert_eq!(
            no_path.map_err(|e| e.kind()),
            Err(io::ErrorKind::InvalidInput)
        );
        drop(state);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Boots the shard on the database at `path` the way `spawn_shard` does.
    fn boot(path: &Path, timeline: TimelineStart) -> Result<ShardState, String> {
        let (mut db, recovery) = open_db(Some(path), timeline).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(|e| e.to_string())?;
        Ok(shard(db.ok_or("a database")?, world, tick))
    }

    /// Rewinding boots the shard from the world it had at the tick, on a new branch that goes
    /// on from there, and the timeline it left can be booted again, whole.
    #[tokio::test]
    async fn a_rewound_shard_goes_on_from_the_past_and_keeps_the_old_timeline() -> Result<(), String>
    {
        let dir = std::env::temp_dir().join(format!("uo-world-rewind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("world.db");
        let _ = std::fs::remove_file(&path);
        let config = ShardConfig {
            db_path: Some(path.clone()),
            ..ShardConfig::default()
        };

        let mut state = boot(&path, TimelineStart::default())?;
        let main = play(&mut state).await?;
        drop(state);

        let mut state = boot(
            &path,
            TimelineStart {
                branch: None,
                rewind_to: Some(3),
            },
        )?;
        assert_eq!(state.tick, 3);
        assert_eq!(Some(&saved_view(&state)), main.get(3));
        let horse = state
            .world
            .spawn_mobile(
                "Horse",
                None,
                Facet::Felucca,
                Point3D::new(1490, 1629, 10),
                None,
            )
            .map_err(|e| e.to_string())?;
        state.run_tick(0.05).await;
        let rewound = saved_view(&state);
        assert!(rewound.entities.iter().any(|e| e.serial == horse));
        drop(state);

        let listed = branches(&config).map_err(|e| e.to_string())?;
        assert_eq!(
            listed
                .iter()
                .map(|b| (
                    b.id,
                    b.fork.map(|f| (f.parent, f.tick)),
                    b.head_tick,
                    b.active
                ))
                .collect::<Vec<_>>(),
            [(0, None, 5, false), (1, Some((0, 3)), 4, true)]
        );

        // Booting again stays on the new branch.
        let state = boot(&path, TimelineStart::default())?;
        assert_eq!((state.tick, saved_view(&state)), (4, rewound.clone()));
        drop(state);

        // The main timeline is still there, up to its last tick.
        let state = boot(
            &path,
            TimelineStart {
                branch: Some(0),
                rewind_to: None,
            },
        )?;
        assert_eq!(state.tick, 5);
        assert_eq!(Some(&saved_view(&state)), main.get(5));
        drop(state);

        // And a past tick of the other branch can be rebuilt from it.
        let mut on_one = config.clone();
        on_one.timeline.branch = Some(1);
        let state = boot(&path, on_one.timeline)?;
        drop(state);
        assert_eq!(
            world_at_tick(&config, 4).map_err(|e| e.to_string())?.world,
            rewound
        );

        // A timeline that cannot be reached fails the boot and moves nothing: branch 1 stays
        // active even when the switch to branch 0 is asked for with a rewind it cannot make.
        let before = branches(&config).map_err(|e| e.to_string())?;
        for timeline in [
            TimelineStart {
                branch: Some(9),
                rewind_to: None,
            },
            TimelineStart {
                branch: None,
                rewind_to: Some(99),
            },
            TimelineStart {
                branch: Some(0),
                rewind_to: Some(99),
            },
            TimelineStart {
                branch: Some(9),
                rewind_to: Some(1),
            },
        ] {
            let err = open_db(Some(&path), timeline).map(|_| ());
            assert_eq!(
                err.map_err(|e| e.kind()),
                Err(io::ErrorKind::InvalidInput),
                "{timeline:?}"
            );
            assert_eq!(
                branches(&config).map_err(|e| e.to_string())?,
                before,
                "{timeline:?}"
            );
        }

        // While a shard holds the database, a second one cannot boot (nor rewind) on it, and
        // the read-only listing still works.
        let state = boot(&path, TimelineStart::default())?;
        let busy = open_db(
            Some(&path),
            TimelineStart {
                branch: None,
                rewind_to: Some(1),
            },
        )
        .map(|_| ());
        assert_eq!(busy.map_err(|e| e.kind()), Err(io::ErrorKind::ResourceBusy));
        assert_eq!(branches(&config).map_err(|e| e.to_string())?, before);
        drop(state);
        let no_path = open_db(
            None,
            TimelineStart {
                branch: Some(0),
                rewind_to: None,
            },
        )
        .map(|_| ());
        assert_eq!(
            no_path.map_err(|e| e.kind()),
            Err(io::ErrorKind::InvalidInput)
        );
        assert_eq!(
            branches(&ShardConfig::default())
                .map(|_| ())
                .map_err(|e| e.kind()),
            Err(io::ErrorKind::InvalidInput)
        );
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }
}
