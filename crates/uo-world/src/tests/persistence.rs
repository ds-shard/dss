//! The tick loop, the op-log and saving and loading the world.

use super::*;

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
    let (world, tick) = build_world(db.as_mut(), None, Some(&path)).map_err(|e| e.to_string())?;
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
    let ghost = GameCommand::Combat(CombatCmd::SetWarMode {
        mobile: Serial::new(0x0000_7777),
        war_mode: true,
    });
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
                graphic: crate::containers::BACKPACK,
                hue: 0,
            }),
            ok(GameCommand::Move {
                mobile: player,
                direction: Direction::East,
                running: false,
            }),
            ok(GameCommand::Combat(CombatCmd::SetWarMode {
                mobile: player,
                war_mode: true,
            })),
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
