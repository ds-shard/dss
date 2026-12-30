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
        all_in_sight(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );
    (state, rx)
}

pub(super) fn drain_sent(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<(SessionId, ServerPacket)> {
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
        .apply_command(GameCommand::Combat(CombatCmd::KnockoutMobile {
            mobile: victim,
            attacker: Some(caster),
            wake_tick: 1_000,
        }))
        .expect("knockout");
    shard
        .apply_command(GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: caster,
            war_mode: true,
        }))
        .expect("war mode");
    shard
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: caster,
            target: Some(victim),
        }))
        .expect("attack downed");

    // Begin execution cast.
    shard.run_executions().await;
    let start_packets = drain_sent(&mut rx);
    assert!(
        start_packets.iter().any(|(s, p)| *s == caster_sess
            && matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("começa a executar"))),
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
            && matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("terminar a execução"))),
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
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "Brute".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: Point3D::new(120, 120, 0),
            home: Point3D::new(120, 120, 0),
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("actor")?;
    let target = shard
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "Target".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: Point3D::new(121, 120, 0),
            home: Point3D::new(121, 120, 0),
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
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
        content: crate::Content::test_embedded(),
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

pub(super) fn terrain_test_state() -> (ShardState, mpsc::Receiver<NetCommand>) {
    let terrain = tiny_terrain().expect("tiny terrain");
    let (world, tick) = build_world(None, None, None).expect("build world");
    let (tx, rx) = mpsc::channel(256);
    let config = ShardConfig {
        terrain: Some(terrain),
        ..all_in_sight()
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
        content: crate::Content::test_embedded(),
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

pub(super) fn speech_packet(text: &str) -> ClientPacket {
    ClientPacket::UnicodeSpeechRequest {
        speech_type: 0x00,
        hue: 0x0035,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: text.to_string(),
    }
}

pub(super) fn target_object_packet(cursor: u32, serial: Serial) -> ClientPacket {
    ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor,
        flags: 0,
        serial,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    }
}

pub(super) fn target_ground_packet(cursor: u32, pos: Point3D) -> ClientPacket {
    ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_GROUND,
        cursor,
        flags: 0,
        serial: Serial::ZERO,
        x: pos.x,
        y: pos.y,
        z: pos.z,
        graphic: 0,
    }
}

pub(super) fn last_cursor(packets: &[(SessionId, ServerPacket)], session: SessionId) -> u32 {
    packets
        .iter()
        .rev()
        .find_map(|(s, p)| {
            (*s == session).then_some(p).and_then(|p| match p {
                ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
                _ => None,
            })
        })
        .expect("expected 0x6C TargetCursor")
}

fn packets_for(packets: &[(SessionId, ServerPacket)], session: SessionId) -> Vec<&ServerPacket> {
    packets
        .iter()
        .filter(|(s, _)| *s == session)
        .map(|(_, p)| p)
        .collect()
}

pub(super) fn bind_player(
    shard: &mut ShardState,
    session: SessionId,
    name: &str,
    pos: Point3D,
) -> Serial {
    let serial = shard
        .world
        .spawn_mobile(name, Some("Human"), Facet::Felucca, pos, None)
        .expect("spawn player");
    shard.session_to_serial.insert(session, serial);
    shard.serial_to_session.insert(serial, session);
    shard.sessions.entry(session).or_default();
    serial
}

#[test]
fn parse_speech_and_direction_handle_physical_verbs() {
    use crate::physical_verbs::{SpokenVerb, parse_speech};

    assert_eq!(parse_speech("throw"), Some(SpokenVerb::Throw));
    assert_eq!(parse_speech("  ThRoW  "), Some(SpokenVerb::Throw));
    assert_eq!(parse_speech("throw a party"), None);

    assert_eq!(
        parse_speech("shove"),
        Some(SpokenVerb::Shove { direction: None })
    );
    assert_eq!(
        parse_speech("SHOVE east"),
        Some(SpokenVerb::Shove {
            direction: Some(Direction::East)
        })
    );
    assert_eq!(
        parse_speech("shove nw"),
        Some(SpokenVerb::Shove {
            direction: Some(Direction::Up)
        })
    );
    assert_eq!(parse_speech("shove sideways"), None);

    assert_eq!(parse_speech("scrutinize"), Some(SpokenVerb::Scrutinize));
    assert_eq!(parse_speech("scrutinize room"), None);

    assert_eq!(parse_speech("Leap"), Some(SpokenVerb::Leap));
    assert_eq!(parse_speech("leap of faith"), None);
    assert_eq!(parse_speech("taunt"), Some(SpokenVerb::Taunt));
}

#[test]
fn physical_verbs_are_said_in_portuguese() {
    use crate::physical_verbs::{SpokenVerb, parse_direction, parse_speech};

    for (said, verb) in [
        ("Arremessar", SpokenVerb::Throw),
        ("empurrar", SpokenVerb::Shove { direction: None }),
        ("examinar", SpokenVerb::Scrutinize),
        ("SALTAR", SpokenVerb::Leap),
        ("provocar", SpokenVerb::Taunt),
        ("agarrar", SpokenVerb::Grapple),
        ("soltar", SpokenVerb::LetGo),
    ] {
        assert_eq!(parse_speech(said), Some(verb), "{said}");
    }
    assert_eq!(parse_speech("soltar os cachorros"), None);
    for (said, direction) in [
        ("norte", Direction::North),
        ("nordeste", Direction::Right),
        ("leste", Direction::East),
        ("sudeste", Direction::Down),
        ("sul", Direction::South),
        ("sudoeste", Direction::Left),
        ("oeste", Direction::West),
        ("noroeste", Direction::Up),
    ] {
        assert_eq!(parse_direction(said), Some(direction), "{said}");
        assert_eq!(
            parse_speech(&format!("empurrar {said}")),
            Some(SpokenVerb::Shove {
                direction: Some(direction)
            }),
            "{said}"
        );
    }
}

#[tokio::test]
async fn wire_throw_ground_item_sends_remove_and_world_item_and_logs_command() {
    let db = WorldDb::open_in_memory().expect("db");
    let (mut shard, mut rx) = test_state(Some(db));
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let origin = Point3D::new(100, 100, 0);
    let dest = Point3D::new(103, 100, 0);

    let thrower_sess = SessionId(1);
    let viewer_sess = SessionId(2);
    let thrower = bind_player(&mut shard, thrower_sess, "Thrower", origin);
    let _viewer = bind_player(&mut shard, viewer_sess, "Viewer", Point3D::new(102, 102, 0));
    let chest = shard
        .world
        .spawn_ground_item("oak_chest", Facet::Felucca, origin, 1, None)
        .expect("chest");

    // Step 1: player says "throw".
    shard
        .handle_packet(thrower_sess, ver, speech_packet("throw"))
        .await;
    let step1 = drain_sent(&mut rx);
    let c1 = last_cursor(&step1, thrower_sess);

    // Step 2: player targets the ground item.
    shard
        .handle_packet(thrower_sess, ver, target_object_packet(c1, chest))
        .await;
    let step2 = drain_sent(&mut rx);
    let c2 = last_cursor(&step2, thrower_sess);
    assert!(
        step2.iter().any(|(s, p)| *s == thrower_sess
            && matches!(p, ServerPacket::TargetCursor { ground: true, .. })),
        "second throw cursor must allow ground targeting: {step2:?}"
    );

    // Step 3: player targets the landing tile.
    shard
        .handle_packet(thrower_sess, ver, target_ground_packet(c2, dest))
        .await;
    let step3 = drain_sent(&mut rx);

    assert_eq!(shard.world.ground_item(chest).expect("landed").pos, dest);
    for sess in [thrower_sess, viewer_sess] {
        let pkts = packets_for(&step3, sess);
        assert!(
            pkts.contains(&&ServerPacket::RemoveEntity { serial: chest }),
            "session {sess:?} must receive 0x1D RemoveEntity: {pkts:?}"
        );
        assert!(
            pkts.iter().any(|p| matches!(
                p,
                ServerPacket::WorldItem {
                    item,
                    layout: WorldItemLayout::HighSeas,
                } if item.serial == chest && item.pos == dest
            )),
            "session {sess:?} must receive 0xF3 WorldItem at dest: {pkts:?}"
        );
    }
    assert!(
        shard
            .pending
            .iter()
            .filter_map(|e| e.command.as_ref())
            .any(|r| {
                r.command
                    == GameCommand::PerformAction {
                        actor: thrower,
                        action: PhysicalAction::Throw {
                            target: chest,
                            dest,
                        },
                    }
            }),
        "wire throw must record GameCommand::PerformAction in pending op-log"
    );
}

#[tokio::test]
async fn wire_throw_worn_and_contained_items_send_remove_entity_and_land_item() {
    let (mut shard, mut rx) = test_state(None);
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let origin = Point3D::new(100, 100, 0);
    let dest = Point3D::new(102, 100, 0);

    let thrower_sess = SessionId(1);
    let viewer_sess = SessionId(2);
    let thrower = bind_player(&mut shard, thrower_sess, "Thrower", origin);
    let _viewer = bind_player(&mut shard, viewer_sess, "Viewer", Point3D::new(101, 101, 0));

    // Worn item on OneHanded layer.
    let sword = shard
        .world
        .spawn_worn(thrower, "Sword", Layer::OneHanded, 0x13B9, 0)
        .expect("sword");

    shard
        .handle_packet(thrower_sess, ver, speech_packet("throw"))
        .await;
    let c1 = last_cursor(&drain_sent(&mut rx), thrower_sess);
    shard
        .handle_packet(thrower_sess, ver, target_object_packet(c1, sword))
        .await;
    let c2 = last_cursor(&drain_sent(&mut rx), thrower_sess);
    shard
        .handle_packet(thrower_sess, ver, target_ground_packet(c2, dest))
        .await;
    let worn_pkts = drain_sent(&mut rx);

    assert_eq!(
        shard.world.ground_item(sword).expect("sword landed").pos,
        dest
    );
    for sess in [thrower_sess, viewer_sess] {
        let pkts = packets_for(&worn_pkts, sess);
        assert!(
            pkts.contains(&&ServerPacket::RemoveEntity { serial: sword }),
            "session {sess:?} must receive 0x1D for thrown worn item: {pkts:?}"
        );
        assert!(
            pkts.iter().any(|p| matches!(
                p,
                ServerPacket::WorldItem {
                    item,
                    layout: WorldItemLayout::HighSeas,
                } if item.serial == sword && item.pos == dest
            )),
            "session {sess:?} must receive 0xF3 for landed worn item: {pkts:?}"
        );
    }
    assert!(
        packets_for(&worn_pkts, thrower_sess)
            .iter()
            .any(|p| matches!(p, ServerPacket::MobileStatus { .. })),
        "actor must receive 0x11 MobileStatus after throwing worn item: {worn_pkts:?}"
    );

    // Contained item inside actor's open backpack.
    let pack = shard
        .world
        .spawn_worn(thrower, "Backpack", Layer::Backpack, 0x0E75, 0)
        .expect("pack");
    let pouch_item = shard
        .world
        .spawn_item("PouchGem", None, Some(0x0F15))
        .expect("gem");
    shard
        .world
        .put_in_container(pouch_item, pack)
        .expect("put in pack");
    shard
        .sessions
        .entry(thrower_sess)
        .or_default()
        .open_containers
        .insert(pack);
    shard
        .sessions
        .entry(viewer_sess)
        .or_default()
        .open_containers
        .insert(pack);

    let dest2 = Point3D::new(100, 102, 0);
    shard
        .handle_packet(thrower_sess, ver, speech_packet("throw"))
        .await;
    let c3 = last_cursor(&drain_sent(&mut rx), thrower_sess);
    shard
        .handle_packet(thrower_sess, ver, target_object_packet(c3, pouch_item))
        .await;
    let c4 = last_cursor(&drain_sent(&mut rx), thrower_sess);
    shard
        .handle_packet(thrower_sess, ver, target_ground_packet(c4, dest2))
        .await;
    let pack_pkts = drain_sent(&mut rx);

    assert_eq!(
        shard.world.ground_item(pouch_item).expect("gem landed").pos,
        dest2
    );
    for sess in [thrower_sess, viewer_sess] {
        let pkts = packets_for(&pack_pkts, sess);
        assert!(
            pkts.contains(&&ServerPacket::RemoveEntity { serial: pouch_item }),
            "session {sess:?} must receive 0x1D for thrown container item: {pkts:?}"
        );
        assert!(
            pkts.iter().any(|p| matches!(
                p,
                ServerPacket::WorldItem {
                    item,
                    layout: WorldItemLayout::HighSeas,
                } if item.serial == pouch_item && item.pos == dest2
            )),
            "session {sess:?} must receive 0xF3 for landed container item: {pkts:?}"
        );
    }
}

#[tokio::test]
async fn wire_throw_mobile_player_resyncs_with_0x20_and_resets_move_seq() {
    let (mut shard, mut rx) = test_state(None);
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let origin = Point3D::new(100, 100, 0);
    let dest = Point3D::new(104, 100, 0);

    let giant_sess = SessionId(1);
    let goblin_sess = SessionId(2);
    let viewer_sess = SessionId(3);
    let giant = bind_player(&mut shard, giant_sess, "Giant", origin);
    let goblin = bind_player(&mut shard, goblin_sess, "Goblin", origin);
    let _viewer = bind_player(&mut shard, viewer_sess, "Viewer", Point3D::new(102, 102, 0));

    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: giant,
            scale_pct: 180,
        })
        .expect("giant scale");
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: goblin,
            scale_pct: 70,
        })
        .expect("goblin scale");
    shard
        .sessions
        .entry(goblin_sess)
        .or_default()
        .expected_move_seq = MoveSequence::new(7);

    shard
        .handle_packet(giant_sess, ver, speech_packet("throw"))
        .await;
    let c1 = last_cursor(&drain_sent(&mut rx), giant_sess);
    shard
        .handle_packet(giant_sess, ver, target_object_packet(c1, goblin))
        .await;
    let c2 = last_cursor(&drain_sent(&mut rx), giant_sess);
    shard
        .handle_packet(giant_sess, ver, target_ground_packet(c2, dest))
        .await;
    let pkts = drain_sent(&mut rx);

    assert_eq!(shard.world.mobile_snapshot(goblin).expect("snap").pos, dest);
    assert!(
        packets_for(&pkts, goblin_sess).iter().any(|p| matches!(
            p,
            ServerPacket::DrawGamePlayer { serial, pos, .. } if *serial == goblin && *pos == dest
        )),
        "thrown player must receive 0x20 DrawGamePlayer at dest: {pkts:?}"
    );
    assert_eq!(
        shard.sessions[&goblin_sess].expected_move_seq,
        MoveSequence::INITIAL
    );
    assert!(
        packets_for(&pkts, viewer_sess).iter().any(|p| matches!(
            p,
            ServerPacket::MobileMoving { serial, pos, .. } if *serial == goblin && *pos == dest
        )),
        "viewer must receive 0x77 MobileMoving: {pkts:?}"
    );

    // Confirm move sequence 0 is accepted after resync.
    shard
        .handle_packet(
            goblin_sess,
            ver,
            ClientPacket::MoveRequest {
                direction: Direction::East,
                running: false,
                sequence: 0,
                fastwalk_key: 0,
            },
        )
        .await;
    let move_pkts = drain_sent(&mut rx);
    assert!(
        packets_for(&move_pkts, goblin_sess)
            .iter()
            .any(|p| matches!(p, ServerPacket::MoveAck { sequence: 0, .. })),
        "thrown player's post-0x20 move seq 0 must be accepted: {move_pkts:?}"
    );
}

#[tokio::test]
async fn wire_shove_player_interrupts_execution_resyncs_0x20_and_resets_move_seq() {
    let (mut shard, mut rx) = test_state(None);
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let shover_sess = SessionId(1);
    let caster_sess = SessionId(2);
    let viewer_sess = SessionId(3);
    let _shover = bind_player(&mut shard, shover_sess, "Shover", Point3D::new(100, 100, 0));
    let caster = bind_player(
        &mut shard,
        caster_sess,
        "Executioner",
        Point3D::new(101, 100, 0),
    );
    let _viewer = bind_player(&mut shard, viewer_sess, "Viewer", Point3D::new(101, 103, 0));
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

    shard
        .apply_command(GameCommand::EnlistExplorer { mobile: victim })
        .expect("enlist");
    shard
        .apply_command(GameCommand::Combat(CombatCmd::KnockoutMobile {
            mobile: victim,
            attacker: Some(caster),
            wake_tick: 1_000,
        }))
        .expect("ko");
    shard
        .apply_command(GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: caster,
            war_mode: true,
        }))
        .expect("war");
    shard
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: caster,
            target: Some(victim),
        }))
        .expect("attack");
    shard.run_executions().await;
    let _ = drain_sent(&mut rx);

    shard
        .sessions
        .entry(caster_sess)
        .or_default()
        .expected_move_seq = MoveSequence::new(5);

    // Invoke plain "shove" (direction inferred away from shover -> East).
    shard
        .handle_packet(shover_sess, ver, speech_packet("shove"))
        .await;
    let c1 = last_cursor(&drain_sent(&mut rx), shover_sess);
    shard
        .handle_packet(shover_sess, ver, target_object_packet(c1, caster))
        .await;
    let pkts = drain_sent(&mut rx);

    let expected_pos = Point3D::new(102, 100, 0);
    assert_eq!(
        shard.world.mobile_snapshot(caster).expect("snap").pos,
        expected_pos
    );
    assert!(
        packets_for(&pkts, caster_sess).iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text.contains("terminar a execução")
        )),
        "shoved caster must be interrupted: {pkts:?}"
    );
    assert!(
        packets_for(&pkts, caster_sess).iter().any(|p| matches!(
            p,
            ServerPacket::DrawGamePlayer { serial, pos, .. }
                if *serial == caster && *pos == expected_pos
        )),
        "shoved player must receive 0x20 DrawGamePlayer at new pos: {pkts:?}"
    );
    assert_eq!(
        shard.sessions[&caster_sess].expected_move_seq,
        MoveSequence::INITIAL
    );
    assert!(
        packets_for(&pkts, viewer_sess).iter().any(|p| matches!(
            p,
            ServerPacket::MobileMoving { serial, pos, .. }
                if *serial == caster && *pos == expected_pos
        )),
        "viewer must receive 0x77 MobileMoving for shoved player: {pkts:?}"
    );

    // Verify move sequence 0 is accepted after the 0x20 resync.
    shard
        .handle_packet(
            caster_sess,
            ver,
            ClientPacket::MoveRequest {
                direction: Direction::East,
                running: false,
                sequence: 0,
                fastwalk_key: 0,
            },
        )
        .await;
    let move_pkts = drain_sent(&mut rx);
    assert!(
        packets_for(&move_pkts, caster_sess)
            .iter()
            .any(|p| matches!(p, ServerPacket::MoveAck { sequence: 0, .. })),
        "shoved player's post-0x20 move seq 0 must be accepted: {move_pkts:?}"
    );

    // Also verify stale sequence 5 is rejected after a shove resync.
    shard
        .sessions
        .entry(caster_sess)
        .or_default()
        .expected_move_seq = MoveSequence::new(5);
    shard
        .handle_packet(shover_sess, ver, speech_packet("shove south"))
        .await;
    let c2 = last_cursor(&drain_sent(&mut rx), shover_sess);
    // Move caster back adjacent so explicit "shove south" lands.
    shard
        .world
        .set_mobile_position(caster, Facet::Felucca, Point3D::new(101, 100, 0))
        .expect("reposition");
    shard
        .handle_packet(shover_sess, ver, target_object_packet(c2, caster))
        .await;
    let _ = drain_sent(&mut rx);
    assert_eq!(
        shard.world.mobile_snapshot(caster).expect("snap").pos,
        Point3D::new(101, 101, 0)
    );
    shard
        .handle_packet(
            caster_sess,
            ver,
            ClientPacket::MoveRequest {
                direction: Direction::East,
                running: false,
                sequence: 5,
                fastwalk_key: 0,
            },
        )
        .await;
    let reject_pkts = drain_sent(&mut rx);
    assert!(
        packets_for(&reject_pkts, caster_sess)
            .iter()
            .any(|p| matches!(p, ServerPacket::MoveReject { sequence: 5, .. })),
        "stale pre-shove move seq 5 must be rejected after 0x20 resync: {reject_pkts:?}"
    );
}

#[tokio::test]
async fn wire_scrutinize_reports_traits_without_leaking_hidden_or_ghosts() {
    let (mut shard, mut rx) = test_state(None);
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let scout_sess = SessionId(1);
    let rogue_sess = SessionId(2);
    let _scout = bind_player(&mut shard, scout_sess, "Scout", Point3D::new(100, 100, 0));
    let rogue = bind_player(&mut shard, rogue_sess, "Rogue", Point3D::new(102, 100, 0));
    let visible = shard
        .world
        .spawn_mobile(
            "Ogre",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(104, 100, 0),
            None,
        )
        .expect("ogre");
    let far = shard
        .world
        .spawn_mobile(
            "Distant",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(130, 100, 0),
            None,
        )
        .expect("far");
    let ghost = shard
        .world
        .spawn_mobile(
            "Wisp",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(103, 100, 0),
            None,
        )
        .expect("ghost");
    let rogue_cloak = shard
        .world
        .spawn_worn(rogue, "ShadowCloak", Layer::Cloak, 0x1515, 0)
        .expect("cloak");

    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: visible,
            scale_pct: 170,
        })
        .expect("scale");
    shard.world.hide(rogue, 5).expect("hide rogue");
    let _ = shard.world.kill(ghost).expect("kill ghost");

    async fn run_scrutinize(
        shard: &mut ShardState,
        rx: &mut mpsc::Receiver<NetCommand>,
        ver: ClientVersion,
        sess: SessionId,
        target: Serial,
    ) -> Vec<(SessionId, ServerPacket)> {
        shard
            .handle_packet(sess, ver, speech_packet("scrutinize"))
            .await;
        let cursor = last_cursor(&drain_sent(rx), sess);
        shard
            .handle_packet(sess, ver, target_object_packet(cursor, target))
            .await;
        drain_sent(rx)
    }

    // Visible target yields formatted 0xAE report.
    let vis_pkts = run_scrutinize(&mut shard, &mut rx, ver, scout_sess, visible).await;
    assert!(
        packets_for(&vis_pkts, scout_sess).iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. }
                if text.contains("Ogre") && text.contains("scale 170%")
        )),
        "visible scrutinize must report traits: {vis_pkts:?}"
    );

    // Hidden mobile, unmanifested ghost, item worn by hidden mobile, and out-of-range target
    // must all return the exact same non-leaking refusal message.
    let msg_of = |pkts: &[(SessionId, ServerPacket)], sess| {
        packets_for(pkts, sess)
            .into_iter()
            .filter_map(|p| match p {
                ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let far_msgs = msg_of(
        &run_scrutinize(&mut shard, &mut rx, ver, scout_sess, far).await,
        scout_sess,
    );
    let hidden_msgs = msg_of(
        &run_scrutinize(&mut shard, &mut rx, ver, scout_sess, rogue).await,
        scout_sess,
    );
    let ghost_msgs = msg_of(
        &run_scrutinize(&mut shard, &mut rx, ver, scout_sess, ghost).await,
        scout_sess,
    );
    let cloak_msgs = msg_of(
        &run_scrutinize(&mut shard, &mut rx, ver, scout_sess, rogue_cloak).await,
        scout_sess,
    );

    assert_eq!(far_msgs, vec!["You cannot see that.".to_string()]);
    assert_eq!(
        hidden_msgs, far_msgs,
        "hidden target leaked distinct output"
    );
    assert_eq!(ghost_msgs, far_msgs, "ghost target leaked distinct output");
    assert_eq!(
        cloak_msgs, far_msgs,
        "item worn by hidden mobile leaked distinct output"
    );

    // Self-scrutiny while hidden remains allowed.
    let self_pkts = run_scrutinize(&mut shard, &mut rx, ver, rogue_sess, rogue).await;
    assert!(
        packets_for(&self_pkts, rogue_sess).iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text.contains("state: hidden")
        )),
        "self-scrutiny while hidden must work: {self_pkts:?}"
    );
}

#[tokio::test]
async fn wire_shove_and_throw_reject_hidden_mobile_target() {
    let (mut shard, mut rx) = test_state(None);
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let actor_sess = SessionId(1);
    let rogue_sess = SessionId(2);
    let actor = bind_player(&mut shard, actor_sess, "Giant", Point3D::new(100, 100, 0));
    let rogue = bind_player(&mut shard, rogue_sess, "Rogue", Point3D::new(101, 100, 0));
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: actor,
            scale_pct: 180,
        })
        .expect("giant");
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: rogue,
            scale_pct: 70,
        })
        .expect("small");
    shard.world.hide(rogue, 5).expect("hide rogue");

    // Shove crafted 0x6C targeting hidden mobile must fail without moving or sending 0x20.
    shard
        .handle_packet(actor_sess, ver, speech_packet("shove east"))
        .await;
    let c1 = last_cursor(&drain_sent(&mut rx), actor_sess);
    shard
        .handle_packet(actor_sess, ver, target_object_packet(c1, rogue))
        .await;
    let shove_pkts = drain_sent(&mut rx);
    assert_eq!(
        shard.world.mobile_snapshot(rogue).expect("snap").pos,
        Point3D::new(101, 100, 0)
    );
    assert!(
        packets_for(&shove_pkts, rogue_sess).is_empty(),
        "hidden target must not receive packets from refused shove: {shove_pkts:?}"
    );

    // Throw crafted 0x6C targeting hidden mobile must stop at step 1 without opening dest cursor.
    shard
        .handle_packet(actor_sess, ver, speech_packet("throw"))
        .await;
    let c2 = last_cursor(&drain_sent(&mut rx), actor_sess);
    shard
        .handle_packet(actor_sess, ver, target_object_packet(c2, rogue))
        .await;
    let throw_pkts = drain_sent(&mut rx);
    assert!(
        !packets_for(&throw_pkts, actor_sess)
            .iter()
            .any(|p| matches!(p, ServerPacket::TargetCursor { .. })),
        "throw must not advance to destination cursor for hidden mobile: {throw_pkts:?}"
    );
}

#[tokio::test]
async fn wire_throw_dest_rejects_hidden_ghost_hidden_worn_and_cross_facet_objects() {
    let (mut shard, mut rx) = test_state(None);
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let origin = Point3D::new(100, 100, 0);

    let actor_sess = SessionId(1);
    let rogue_sess = SessionId(2);
    let actor = bind_player(&mut shard, actor_sess, "Thrower", origin);
    let rogue = bind_player(&mut shard, rogue_sess, "Rogue", Point3D::new(102, 100, 0));
    let chest = shard
        .world
        .spawn_ground_item("oak_chest", Facet::Felucca, origin, 1, None)
        .expect("chest");
    let ghost = shard
        .world
        .spawn_mobile(
            "Ghost",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(103, 100, 0),
            None,
        )
        .expect("ghost");
    let trammel_target = shard
        .world
        .spawn_mobile(
            "FarFacet",
            Some("Human"),
            Facet::Trammel,
            Point3D::new(102, 100, 0),
            None,
        )
        .expect("trammel target");
    let rogue_cloak = shard
        .world
        .spawn_worn(rogue, "ShadowCloak", Layer::Cloak, 0x1515, 0)
        .expect("cloak");
    shard.world.hide(rogue, 5).expect("hide rogue");
    let _ = shard.world.kill(ghost).expect("kill ghost");

    for bad_dest in [rogue, ghost, rogue_cloak, trammel_target] {
        shard
            .handle_packet(actor_sess, ver, speech_packet("throw"))
            .await;
        let c1 = last_cursor(&drain_sent(&mut rx), actor_sess);
        shard
            .handle_packet(actor_sess, ver, target_object_packet(c1, chest))
            .await;
        let c2 = last_cursor(&drain_sent(&mut rx), actor_sess);
        shard
            .handle_packet(actor_sess, ver, target_object_packet(c2, bad_dest))
            .await;
        let pkts = drain_sent(&mut rx);
        let actor_pkts = packets_for(&pkts, actor_sess);
        assert!(
            actor_pkts.iter().any(|p| matches!(
                p,
                ServerPacket::UnicodeMessage { text, .. } if text == "You cannot throw that there."
            )),
            "dest {bad_dest} must return CANNOT_THROW: {actor_pkts:?}"
        );
        assert!(
            !actor_pkts
                .iter()
                .any(|p| matches!(p, ServerPacket::WorldItem { .. })),
            "dest {bad_dest} must not emit 0xF3 WorldItem: {actor_pkts:?}"
        );
        assert_eq!(
            shard.world.ground_item(chest).expect("chest unmoved").pos,
            origin,
            "chest must remain unmoved for rejected dest {bad_dest}"
        );
    }
    let _ = actor;
}

#[tokio::test]
async fn wire_throw_select_missing_vs_hidden_parity_and_toctou_hide() {
    let (mut shard, mut rx) = test_state(None);
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let origin = Point3D::new(100, 100, 0);
    let dest = Point3D::new(104, 100, 0);

    let giant_sess = SessionId(1);
    let rogue_sess = SessionId(2);
    let giant = bind_player(&mut shard, giant_sess, "Giant", origin);
    let rogue = bind_player(&mut shard, rogue_sess, "Rogue", origin);
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: giant,
            scale_pct: 180,
        })
        .expect("giant");
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: rogue,
            scale_pct: 70,
        })
        .expect("small");
    let rogue_cloak = shard
        .world
        .spawn_worn(rogue, "ShadowCloak", Layer::Cloak, 0x1515, 0)
        .expect("cloak");
    shard.world.hide(rogue, 5).expect("hide rogue");

    let missing_mobile = Serial::new(0x0000_9999);
    let msg_of = |pkts: &[(SessionId, ServerPacket)], sess| {
        packets_for(pkts, sess)
            .into_iter()
            .filter_map(|p| match p {
                ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    for probe in [missing_mobile, rogue, rogue_cloak] {
        shard
            .handle_packet(giant_sess, ver, speech_packet("throw"))
            .await;
        let c1 = last_cursor(&drain_sent(&mut rx), giant_sess);
        shard
            .handle_packet(giant_sess, ver, target_object_packet(c1, probe))
            .await;
        let pkts = drain_sent(&mut rx);
        assert!(
            !packets_for(&pkts, giant_sess)
                .iter()
                .any(|p| matches!(p, ServerPacket::TargetCursor { .. })),
            "step 1 must not advance for {probe}: {pkts:?}"
        );
        assert_eq!(
            msg_of(&pkts, giant_sess),
            vec!["You cannot throw that there.".to_string()],
            "step 1 refusal must match identically for {probe}"
        );
    }

    // TOCTOU: rogue is visible when step 1 selects it, then hides before step 2 lands.
    shard.world.reveal(rogue).expect("reveal rogue");
    shard
        .handle_packet(giant_sess, ver, speech_packet("throw"))
        .await;
    let c1 = last_cursor(&drain_sent(&mut rx), giant_sess);
    shard
        .handle_packet(giant_sess, ver, target_object_packet(c1, rogue))
        .await;
    let c2 = last_cursor(&drain_sent(&mut rx), giant_sess);

    shard.world.hide(rogue, 5).expect("hide between steps");
    shard
        .handle_packet(giant_sess, ver, target_ground_packet(c2, dest))
        .await;
    let toctou_pkts = drain_sent(&mut rx);
    assert_eq!(
        msg_of(&toctou_pkts, giant_sess),
        vec!["You cannot throw that there.".to_string()],
        "TOCTOU hide must reject step 2: {toctou_pkts:?}"
    );
    assert_eq!(
        shard.world.mobile_snapshot(rogue).expect("unmoved").pos,
        origin
    );
    assert!(
        packets_for(&toctou_pkts, rogue_sess).is_empty(),
        "hidden target must not receive 0x20 from rejected throw"
    );
}

#[tokio::test]
async fn wire_throw_held_item_sends_drop_ack_after_world_item_and_clears_worn_container() {
    let (mut shard, mut rx) = test_state(None);
    let modern_ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let legacy_ver = ClientVersion::new(6, 0, 1, 6);
    let origin = Point3D::new(100, 100, 0);
    let dest = Point3D::new(102, 100, 0);

    let thrower_sess = SessionId(1);
    let thrower = bind_player(&mut shard, thrower_sess, "Thrower", origin);
    shard
        .sessions
        .entry(thrower_sess)
        .or_default()
        .client_version = modern_ver;

    // Held item on modern client: 0xF3 WorldItem must precede 0x29 DropAck.
    let chest = shard
        .world
        .spawn_ground_item("oak_chest", Facet::Felucca, origin, 1, None)
        .expect("chest");
    shard.world.lift_item(thrower, chest).expect("lift");
    shard
        .perform_action(
            thrower,
            PhysicalAction::Throw {
                target: chest,
                dest,
            },
        )
        .await
        .expect("throw held chest");
    let pkts = drain_sent(&mut rx);
    let for_actor = packets_for(&pkts, thrower_sess);
    let f3_idx = for_actor
        .iter()
        .position(|p| matches!(p, ServerPacket::WorldItem { item, .. } if item.serial == chest))
        .expect("expected 0xF3 WorldItem");
    let ack_idx = for_actor
        .iter()
        .position(|p| matches!(p, ServerPacket::DropAck))
        .expect("expected 0x29 DropAck for 6.0.1.7+ client");
    assert!(
        f3_idx < ack_idx,
        "0xF3 WorldItem must be sent before 0x29 DropAck: {for_actor:?}"
    );

    // Held item on pre-6.0.1.7 client: 0x29 DropAck must be omitted.
    shard
        .sessions
        .entry(thrower_sess)
        .or_default()
        .client_version = legacy_ver;
    let chest2 = shard
        .world
        .spawn_ground_item("oak_chest", Facet::Felucca, origin, 1, None)
        .expect("chest2");
    shard.world.lift_item(thrower, chest2).expect("lift2");
    shard
        .perform_action(
            thrower,
            PhysicalAction::Throw {
                target: chest2,
                dest,
            },
        )
        .await
        .expect("throw held chest2");
    let legacy_pkts = drain_sent(&mut rx);
    assert!(
        !packets_for(&legacy_pkts, thrower_sess)
            .iter()
            .any(|p| matches!(p, ServerPacket::DropAck)),
        "pre-6.0.1.7 client must not receive 0x29 DropAck: {legacy_pkts:?}"
    );

    // Throwing a worn container clears it from open_containers.
    let pack = shard
        .world
        .spawn_worn(thrower, "Backpack", Layer::Backpack, 0x0E75, 0)
        .expect("pack");
    shard
        .sessions
        .entry(thrower_sess)
        .or_default()
        .open_containers
        .insert(pack);
    shard
        .perform_action(thrower, PhysicalAction::Throw { target: pack, dest })
        .await
        .expect("throw worn pack");
    let _ = drain_sent(&mut rx);
    assert!(
        !shard.sessions[&thrower_sess]
            .open_containers
            .contains(&pack),
        "thrown worn container must be removed from open_containers"
    );
}
