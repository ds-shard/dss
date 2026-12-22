#![allow(clippy::expect_used)]
//! Tests for `BodyScale` capability-gated wire sync, melee reach, narrow passages and replay
//! (RFC-0041 §1).

use uo_ecsr::NarrowPassage;
use uo_types::{BODY_SCALE_MAX, BODY_SCALE_MIN};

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
async fn body_scale_0xbf_4e55_is_strictly_capability_gated() {
    let (mut shard, mut rx) = test_state(None);
    let capable = SessionId(1);
    let vanilla = SessionId(2);
    let giant = shard
        .world
        .spawn_mobile(
            "Giant",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(100, 100, 0),
            None,
        )
        .expect("spawn giant");
    let watcher = shard
        .world
        .spawn_mobile(
            "Vanilla",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(101, 100, 0),
            None,
        )
        .expect("spawn vanilla");

    shard.session_to_serial.insert(capable, giant);
    shard.serial_to_session.insert(giant, capable);
    shard.session_to_serial.insert(vanilla, watcher);
    shard.serial_to_session.insert(watcher, vanilla);
    shard.sessions.entry(capable).or_default().capabilities = Capabilities::BODY_SCALE;
    shard.sessions.entry(vanilla).or_default().capabilities = Capabilities::NONE;

    // Changing scale emits 0xBF 0x4E55 ONLY to `capable`.
    shard.set_body_scale(giant, 160).await.expect("set giant");
    assert_eq!(
        drain_sent(&mut rx),
        vec![(
            capable,
            ServerPacket::BodyScale {
                serial: giant,
                scale_pct: 160,
            }
        )]
    );

    // Entering view sends 0xBF 0x4E55 for a non-default mobile ONLY to `capable`.
    shard.send_mobile_incoming(capable, giant).await;
    shard.send_mobile_incoming(vanilla, giant).await;
    let view_packets = drain_sent(&mut rx);
    assert!(
        view_packets.iter().any(|(s, p)| *s == capable
            && *p
                == ServerPacket::BodyScale {
                    serial: giant,
                    scale_pct: 160,
                }),
        "capable session must receive BodyScale on mobile incoming"
    );
    assert!(
        !view_packets
            .iter()
            .any(|(s, p)| *s == vanilla && matches!(p, ServerPacket::BodyScale { .. })),
        "vanilla session must never receive BodyScale"
    );

    // Resetting back to 100 still notifies capable sessions and never vanilla.
    shard.set_body_scale(giant, 100).await.expect("reset scale");
    assert_eq!(
        drain_sent(&mut rx),
        vec![(
            capable,
            ServerPacket::BodyScale {
                serial: giant,
                scale_pct: 100,
            }
        )]
    );
}

#[tokio::test]
async fn giant_has_melee_reach_2_and_normal_has_reach_1() {
    let (mut shard, _rx) = test_state(None);
    let attacker = shard
        .world
        .spawn_mobile(
            "Titan",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(100, 100, 0),
            None,
        )
        .expect("spawn attacker");
    let victim = shard
        .world
        .spawn_mobile(
            "Dummy",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(102, 100, 0),
            None,
        )
        .expect("spawn victim");

    // Distance 2: normal (100%) and threshold edge (135%) are out of reach.
    assert!(matches!(
        shard.apply_command(GameCommand::Strike {
            attacker,
            defender: victim,
            damage: 5,
        }),
        Err(CommandRejection::Failed)
    ));

    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: attacker,
            scale_pct: 135,
        })
        .expect("set 135");
    assert!(matches!(
        shard.apply_command(GameCommand::Strike {
            attacker,
            defender: victim,
            damage: 5,
        }),
        Err(CommandRejection::Failed)
    ));

    // Strictly above 135% grants reach 2.
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: attacker,
            scale_pct: 136,
        })
        .expect("set 136");
    shard
        .apply_command(GameCommand::Strike {
            attacker,
            defender: victim,
            damage: 5,
        })
        .expect("giant hits at distance 2");
}

#[tokio::test]
async fn narrow_passage_blocks_giant_and_allows_normal_and_tiny() {
    let (mut shard, mut rx) = test_state(None);
    let s1 = SessionId(1);
    let start = Point3D::new(100, 100, 0);
    let player = shard
        .world
        .spawn_mobile("Walker", Some("Human"), Facet::Felucca, start, None)
        .expect("spawn walker");
    shard.session_to_serial.insert(s1, player);
    shard.serial_to_session.insert(player, s1);
    shard
        .world
        .mark_narrow_passage(Facet::Felucca, NarrowPassage::rect(101, 100, 102, 100))
        .expect("mark narrow passage");

    // Face east.
    shard
        .handle_move_request(s1, Direction::East, false, 0)
        .await;
    let _ = drain_sent(&mut rx);

    // Giant (140%) gets MoveReject stepping into the narrow passage.
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: player,
            scale_pct: 140,
        })
        .expect("set giant");
    shard
        .handle_move_request(s1, Direction::East, false, 1)
        .await;
    let packets = drain_sent(&mut rx);
    assert!(
        packets
            .iter()
            .any(|(_, p)| matches!(p, ServerPacket::MoveReject { .. })),
        "giant stepping into narrow passage must be rejected: {packets:?}"
    );
    assert_eq!(
        shard.world.mobile_snapshot(player).expect("snap").pos,
        start
    );

    // Normal (100%) passes into tile 101.
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: player,
            scale_pct: 100,
        })
        .expect("set normal");
    shard
        .handle_move_request(s1, Direction::East, false, 0)
        .await;
    let packets = drain_sent(&mut rx);
    assert!(
        packets
            .iter()
            .any(|(_, p)| matches!(p, ServerPacket::MoveAck { .. })),
        "normal mobile must pass narrow passage: {packets:?}"
    );
    assert_eq!(
        shard.world.mobile_snapshot(player).expect("snap").pos,
        Point3D::new(101, 100, 0)
    );

    // Tiny (70%) passes into tile 102.
    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: player,
            scale_pct: 70,
        })
        .expect("set tiny");
    shard
        .handle_move_request(s1, Direction::East, false, 1)
        .await;
    assert_eq!(
        shard.world.mobile_snapshot(player).expect("snap").pos,
        Point3D::new(102, 100, 0)
    );
}

#[tokio::test]
async fn set_body_scale_clamps_and_replays_through_oplog() -> Result<(), String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (mut shard, _rx) = test_state(Some(db));

    let mobile = shard
        .apply_command(GameCommand::SpawnCreature {
            name: "Shifter".to_string(),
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
        .ok_or("mobile")?;
    shard.run_tick(0.05).await;

    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile,
            scale_pct: 10,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(shard.world.body_scale(mobile).pct(), BODY_SCALE_MIN);

    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile,
            scale_pct: 999,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(shard.world.body_scale(mobile).pct(), BODY_SCALE_MAX);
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
    assert_eq!(replayed.body_scale(mobile).pct(), BODY_SCALE_MAX);
    Ok(())
}
