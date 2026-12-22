#![allow(clippy::expect_used)]
//! Tests for universal physical verbs Phase A: `Throw`, `Shove`, and `Scrutinize` (RFC-0041 §3).

use uo_ecsr::PhysicalAction;

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

fn test_state(db: Option<WorldDb>) -> (ShardState, mpsc::Receiver<NetCommand>) {
    let mut db = db;
    let (world, tick) = build_world(db.as_mut(), None, None).expect("build world");
    let (tx, rx) = mpsc::channel(256);
    let state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );
    (state, rx)
}

fn drain_sent(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<(SessionId, ServerPacket)> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let NetCommand::Send { session, packet } = cmd {
            out.push((session, packet));
        }
    }
    out
}

#[tokio::test]
async fn throw_item_moves_and_triggers_kinetic_stimulus() {
    let (mut shard, _rx) = test_state(None);
    let origin = Point3D::new(100, 100, 0);
    let dest = Point3D::new(103, 100, 0);
    let actor = shard
        .world
        .spawn_mobile("Thrower", Some("Human"), Facet::Felucca, origin, None)
        .expect("actor");
    let flask = shard
        .world
        .spawn_ground_item("oil_flask", Facet::Felucca, origin, 1, None)
        .expect("flask");
    let before_integrity = shard
        .world
        .material_state(flask)
        .expect("state")
        .expect("has state")
        .integrity;

    shard
        .perform_action(
            actor,
            PhysicalAction::Throw {
                target: flask,
                dest,
            },
        )
        .await
        .expect("throw oil flask");

    // The brittle oil_flask (max_integrity 25, brittleness 850) shatters on kinetic impact
    // or loses significant integrity depending on intensity.
    if shard.world.contains(flask) {
        let after = shard
            .world
            .material_state(flask)
            .expect("state")
            .expect("has state")
            .integrity;
        assert!(
            after < before_integrity,
            "kinetic impact must damage oil_flask: before={before_integrity} after={after}"
        );
        let root = shard.world.ground_item(flask).expect("ground item");
        assert_eq!(root.pos, dest);
    } else {
        // Shattered flask must leave a terrain mark at `dest`.
        assert!(
            !shard.world.marks_at(Facet::Felucca, dest).is_empty(),
            "shattered flask must leave a forensic terrain mark at landing tile"
        );
    }
}

#[tokio::test]
async fn throw_light_mobile_succeeds_for_giant_and_rejects_heavy_or_weak() {
    let (mut shard, _rx) = test_state(None);
    let origin = Point3D::new(100, 100, 0);
    let dest = Point3D::new(104, 100, 0);

    let giant = shard
        .world
        .spawn_mobile("Giant", Some("Human"), Facet::Felucca, origin, None)
        .expect("giant");
    let normal = shard
        .world
        .spawn_mobile("Normal", Some("Human"), Facet::Felucca, origin, None)
        .expect("normal");
    let goblin = shard
        .world
        .spawn_mobile("Goblin", Some("Human"), Facet::Felucca, origin, None)
        .expect("goblin");
    let human_target = shard
        .world
        .spawn_mobile("HeavyHuman", Some("Human"), Facet::Felucca, origin, None)
        .expect("heavy human");

    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: giant,
            scale_pct: 180,
        })
        .expect("set giant");
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: goblin,
            scale_pct: 70,
        })
        .expect("set goblin");

    // Normal human (str 60, scale 100 -> capacity 60) cannot throw goblin (weight 68).
    assert!(
        shard
            .perform_action(
                normal,
                PhysicalAction::Throw {
                    target: goblin,
                    dest,
                },
            )
            .await
            .is_err()
    );

    // Giant (str 60, scale 180 -> capacity 108) cannot throw normal human (weight 140).
    assert!(
        shard
            .perform_action(
                giant,
                PhysicalAction::Throw {
                    target: human_target,
                    dest,
                },
            )
            .await
            .is_err()
    );

    // Giant throws goblin (weight 68 <= capacity 108).
    shard
        .perform_action(
            giant,
            PhysicalAction::Throw {
                target: goblin,
                dest,
            },
        )
        .await
        .expect("giant throws goblin");
    assert_eq!(shard.world.mobile_snapshot(goblin).expect("snap").pos, dest);
}

#[tokio::test]
async fn shove_knocks_target_back_and_interrupts_execution_cast() {
    let (mut shard, mut rx) = test_state(None);
    let caster_sess = SessionId(1);
    let shover = shard
        .world
        .spawn_mobile(
            "Shover",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(100, 100, 0),
            None,
        )
        .expect("shover");
    let caster = shard
        .world
        .spawn_mobile(
            "Executioner",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(101, 100, 0),
            None,
        )
        .expect("caster");
    let victim = shard
        .world
        .spawn_mobile(
            "Downed",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(101, 101, 0),
            None,
        )
        .expect("victim");

    shard.session_to_serial.insert(caster_sess, caster);
    shard.serial_to_session.insert(caster, caster_sess);

    shard
        .apply_command(GameCommand::EnlistExplorer { mobile: victim })
        .expect("enlist");
    shard
        .apply_command(GameCommand::KnockoutMobile {
            mobile: victim,
            attacker: Some(caster),
            wake_tick: 1_000,
        })
        .expect("knockout");
    shard
        .apply_command(GameCommand::SetWarMode {
            mobile: caster,
            war_mode: true,
        })
        .expect("war mode");
    shard
        .apply_command(GameCommand::Attack {
            mobile: caster,
            target: Some(victim),
        })
        .expect("attack downed");

    // Begin execution cast.
    shard.run_executions().await;
    let start_packets = drain_sent(&mut rx);
    assert!(
        start_packets.iter().any(|(s, p)| *s == caster_sess
            && matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("begin to execute"))),
        "caster must begin execution: {start_packets:?}"
    );

    // Shove caster east: knocks back 1 tile and interrupts execution immediately.
    shard
        .perform_action(
            shover,
            PhysicalAction::Shove {
                target: caster,
                direction: Direction::East,
            },
        )
        .await
        .expect("shove caster");

    assert_eq!(
        shard.world.mobile_snapshot(caster).expect("snap").pos,
        Point3D::new(102, 100, 0)
    );
    let interrupt_packets = drain_sent(&mut rx);
    assert!(
        interrupt_packets.iter().any(|(s, p)| *s == caster_sess
            && matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("interrupted"))),
        "caster must hear execution interrupted: {interrupt_packets:?}"
    );
}

#[tokio::test]
async fn scrutinize_respects_range_and_sends_deterministic_readout() {
    let (mut shard, mut rx) = test_state(None);
    let scout_sess = SessionId(1);
    let scout = shard
        .world
        .spawn_mobile(
            "Scout",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(100, 100, 0),
            None,
        )
        .expect("scout");
    let target = shard
        .world
        .spawn_mobile(
            "Og",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(106, 100, 0),
            None,
        )
        .expect("target");
    let far = shard
        .world
        .spawn_mobile(
            "Far",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(120, 100, 0),
            None,
        )
        .expect("far");
    shard.session_to_serial.insert(scout_sess, scout);
    shard.serial_to_session.insert(scout, scout_sess);
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: target,
            scale_pct: 170,
        })
        .expect("set scale");

    shard
        .perform_action(scout, PhysicalAction::Scrutinize { target })
        .await
        .expect("scrutinize in range");
    let packets = drain_sent(&mut rx);
    assert!(
        packets.iter().any(|(s, p)| *s == scout_sess
            && matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("Og") && text.contains("170%"))),
        "expected deterministic scrutiny message: {packets:?}"
    );

    assert!(
        shard
            .perform_action(scout, PhysicalAction::Scrutinize { target: far })
            .await
            .is_err()
    );
}

#[tokio::test]
async fn perform_action_replays_deterministically_through_oplog() -> Result<(), String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (mut shard, _rx) = test_state(Some(db));

    let actor = shard
        .apply_command(GameCommand::SpawnCreature {
            name: "Brute".to_string(),
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: Point3D::new(120, 120, 0),
            home: Point3D::new(120, 120, 0),
            range: 0,
            temper: Temper::Calm,
            stats: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("actor")?;
    let target = shard
        .apply_command(GameCommand::SpawnCreature {
            name: "Target".to_string(),
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: Point3D::new(121, 120, 0),
            home: Point3D::new(121, 120, 0),
            range: 0,
            temper: Temper::Calm,
            stats: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("target")?;
    let flask = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "oak_chest".to_string(),
            facet: Facet::Felucca,
            at: Point3D::new(120, 120, 0),
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("chest")?;
    shard.run_tick(0.05).await;

    shard
        .perform_action(
            actor,
            PhysicalAction::Throw {
                target: flask,
                dest: Point3D::new(123, 120, 0),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    shard
        .perform_action(
            actor,
            PhysicalAction::Shove {
                target,
                direction: Direction::East,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    shard
        .perform_action(actor, PhysicalAction::Scrutinize { target })
        .await
        .map_err(|e| format!("{e:?}"))?;
    shard.run_tick(0.05).await;

    let source = shard
        .db
        .as_ref()
        .ok_or("db")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: shard.config.spawn,
        tick: 0,
    };
    let (report, replayed) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(
        replayed
            .mobile_snapshot(target)
            .map_err(|e| e.to_string())?
            .pos,
        Point3D::new(122, 120, 0)
    );
    assert_eq!(
        replayed.ground_item(flask).map_err(|e| e.to_string())?.pos,
        Point3D::new(123, 120, 0)
    );
    Ok(())
}

fn terrain_test_state() -> (ShardState, mpsc::Receiver<NetCommand>) {
    let terrain = tiny_terrain().expect("tiny terrain");
    let (world, tick) = build_world(None, None, None).expect("build world");
    let (tx, rx) = mpsc::channel(256);
    let config = ShardConfig {
        terrain: Some(terrain),
        ..ShardConfig::default()
    };
    let state = ShardState::new(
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
    (state, rx)
}

#[tokio::test]
async fn throw_clamps_before_wall_and_rejects_out_of_facet_with_terrain() {
    let (mut shard, _rx) = terrain_test_state();
    // `tiny_terrain()` has an impassable wall tile at (11, 10) in a 64x64 facet.
    let origin = Point3D::new(9, 10, 0);
    let actor = shard
        .world
        .spawn_mobile("Thrower", Some("Human"), Facet::Felucca, origin, None)
        .expect("actor");
    let chest = shard
        .world
        .spawn_ground_item("oak_chest", Facet::Felucca, origin, 1, None)
        .expect("chest");

    // Throwing straight across the wall at (11, 10) stops at (10, 10).
    shard
        .perform_action(
            actor,
            PhysicalAction::Throw {
                target: chest,
                dest: Point3D::new(12, 10, 0),
            },
        )
        .await
        .expect("throw clamps before wall");
    assert_eq!(
        shard.world.ground_item(chest).expect("ground").pos,
        Point3D::new(10, 10, 0)
    );

    // Out-of-bounds destination on the 64x64 terrain is rejected, not clamped.
    let chest2 = shard
        .world
        .spawn_ground_item("oak_chest", Facet::Felucca, origin, 1, None)
        .expect("chest2");
    assert_eq!(
        shard
            .perform_action(
                actor,
                PhysicalAction::Throw {
                    target: chest2,
                    dest: Point3D::new(100, 10, 0),
                },
            )
            .await,
        Err(CommandRejection::Failed)
    );
}

#[tokio::test]
async fn shove_validates_eligibility_before_terrain_and_emits_single_position_fact() {
    let (mut shard, _rx) = terrain_test_state();
    shard.world.set_fact_recording(true);
    // Target stands at (10, 10), directly west of the impassable wall at (11, 10).
    let target = shard
        .world
        .spawn_mobile(
            "WallTarget",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(10, 10, 0),
            None,
        )
        .expect("target");
    let far_actor = shard
        .world
        .spawn_mobile(
            "FarActor",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(20, 10, 0),
            None,
        )
        .expect("far actor");
    let close_actor = shard
        .world
        .spawn_mobile(
            "CloseActor",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(9, 10, 0),
            None,
        )
        .expect("close actor");
    let _ = shard.world.drain_facts();

    // Out-of-range actor must fail with `Failed`, not leak the wall as `Blocked`.
    assert_eq!(
        shard
            .perform_action(
                far_actor,
                PhysicalAction::Shove {
                    target,
                    direction: Direction::East,
                },
            )
            .await,
        Err(CommandRejection::Failed)
    );

    // Valid adjacent shove into the wall fails with `Blocked`.
    assert_eq!(
        shard
            .perform_action(
                close_actor,
                PhysicalAction::Shove {
                    target,
                    direction: Direction::East,
                },
            )
            .await,
        Err(CommandRejection::Blocked)
    );

    // Valid shove into open tile (10, 11) emits EXACTLY ONE Position fact.
    // Call `command::execute` directly because `ShardState::apply_command` drains facts into
    // `pending` (and drops them when no DB is attached).
    let _ = shard.world.drain_facts();
    let rules = CommandRules {
        terrain: shard.config.terrain.as_deref(),
        spawn: shard.config.spawn,
        tick: 1,
    };
    crate::command::execute(
        &mut shard.world,
        rules,
        &GameCommand::PerformAction {
            actor: close_actor,
            action: PhysicalAction::Shove {
                target,
                direction: Direction::South,
            },
        },
    )
    .expect("shove south");
    let facts = shard.world.drain_facts();
    let pos_facts = facts
        .iter()
        .filter(|f| {
            matches!(
                f,
                Fact::SetComponent {
                    serial,
                    component: uo_ecsr::SnapshotComponent::Position(_),
                } if *serial == target
            )
        })
        .count();
    assert_eq!(pos_facts, 1, "expected exactly 1 Position fact: {facts:?}");
}
