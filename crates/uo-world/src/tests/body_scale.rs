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

/// Makes `mobile` as big as `scale_pct` says and tells those who see it.
async fn resize(
    shard: &mut ShardState,
    mobile: Serial,
    scale_pct: u16,
) -> Result<(), CommandRejection> {
    shard.apply_command(GameCommand::SetBodyScale { mobile, scale_pct })?;
    shard.announce_body_scale(mobile).await;
    Ok(())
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
    resize(&mut shard, giant, 160).await.expect("set giant");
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
    resize(&mut shard, giant, 100).await.expect("reset scale");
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
        shard.apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker,
            defender: victim,
            damage: 5,
        })),
        Err(CommandRejection::Failed)
    ));

    shard
        .apply_command(GameCommand::SetBodyScale {
            mobile: attacker,
            scale_pct: 135,
        })
        .expect("set 135");
    assert!(matches!(
        shard.apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker,
            defender: victim,
            damage: 5,
        })),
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
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker,
            defender: victim,
            damage: 5,
        }))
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
    // It is told why, once, however long it keeps trying.
    let told = |packets: &[(SessionId, ServerPacket)]| {
        let why = |(_, packet): &&(SessionId, ServerPacket)| {
            format!("{packet:?}").contains(crate::movement::TOO_BIG_TO_PASS)
        };
        packets.iter().filter(why).count()
    };
    assert_eq!(told(&packets), 1, "{packets:?}");
    for _ in 0..3 {
        shard
            .handle_move_request(s1, Direction::East, false, 0)
            .await;
    }
    assert_eq!(told(&drain_sent(&mut rx)), 0);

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
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "Shifter".to_string(),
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
        content: crate::Content::test_embedded(),
    };
    let (report, replayed) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(replayed.body_scale(mobile).pct(), BODY_SCALE_MAX);
    Ok(())
}

/// Everything `session` was told of `mobile`'s size, in order.
fn sizes_told(sent: &[(SessionId, ServerPacket)], session: SessionId, mobile: Serial) -> Vec<u16> {
    sent.iter()
        .filter_map(|(to, packet)| match packet {
            ServerPacket::BodyScale { serial, scale_pct }
                if *to == session && *serial == mobile =>
            {
                Some(*scale_pct)
            }
            _ => None,
        })
        .collect()
}

fn said(sent: &[(SessionId, ServerPacket)], session: SessionId, words: &str) -> bool {
    sent.iter().any(|(to, packet)| {
        *to == session
            && matches!(packet, ServerPacket::UnicodeMessage { text, .. } if text == words)
    })
}

/// A character of `body` made for `session`, whose client draws sizes, comes into the world.
async fn enters(shard: &mut ShardState, session: SessionId, body: u16) -> Serial {
    shard.sessions.entry(session).or_default().capabilities = Capabilities::BODY_SCALE;
    let look = uo_ecsr::CharacterLook {
        body,
        ..crate::appearance::settle_look(&creation("Someone"))
    };
    let created = shard.apply_command(GameCommand::CreateCharacter {
        account: session.0,
        slot: 0,
        name: format!("Someone{}", session.0),
        look: Some(look),
    });
    let mobile = created.expect("created").expect("a mobile");
    shard
        .apply_command(GameCommand::LogIn { mobile })
        .expect("logged in");
    shard.enter_world(session, created, 0).await;
    mobile
}

#[tokio::test]
async fn a_race_gives_its_size_as_it_enters_the_world() {
    let (mut shard, mut rx) = test_state(None);
    for (session, body, scale) in [(1, 0x0190, 100), (2, 0x025D, 95), (3, 0x029B, 120)] {
        let session = SessionId(session);
        let mobile = enters(&mut shard, session, body).await;
        assert_eq!(shard.world.body_scale(mobile).pct(), scale, "{body:#x}");
        let told = sizes_told(&drain_sent(&mut rx), session, mobile);
        assert_eq!(told.last().copied().unwrap_or(100), scale, "{body:#x}");
    }
}

/// Ann absorbs a stone golem's essence and grows into a giant, then a gnome's and shrinks, and
/// is back to her own size without them. Everyone around sees it; only she reads it.
#[tokio::test]
async fn essences_make_their_holder_grow_and_shrink() {
    let db = WorldDb::open_in_memory().expect("a database");
    let (mut shard, mut rx) = test_state(Some(db));
    shard.config.explorers = true;
    let (session, other) = (SessionId(1), SessionId(2));
    let ann = enters(&mut shard, session, 0x0191).await;
    enters(&mut shard, other, 0x0190).await;
    shard
        .world
        .award_xp(ann, 1_000_000)
        .expect("soul enough for both");
    let (facet, at) = shard.config.spawn;
    drain_sent(&mut rx);

    let mut held = Vec::new();
    for (kind, scale, words) in [
        (
            "Essence_StoneGolem_Blue",
            140,
            "Você cresceu: seu tamanho agora é gigantesco.",
        ),
        (
            "Essence_Gnome_Yellow",
            110,
            "Você encolheu: seu tamanho agora é médio.",
        ),
    ] {
        let define = crate::Content::test_embedded()
            .catalog
            .essence(kind)
            .expect(kind)
            .define();
        shard.apply_command(define).expect("defined");
        let essence = shard
            .apply_command(GameCommand::SpawnEssenceDrop {
                prefab: kind.to_string(),
                facet,
                pos: at,
                expires_tick: 50_000,
            })
            .expect("an essence")
            .expect("its serial");
        shard.absorb(session, ann, essence).await;
        held.push(essence);
        assert_eq!(shard.world.body_scale(ann).pct(), scale, "{kind}");
        let sent = drain_sent(&mut rx);
        for viewer in [session, other] {
            assert_eq!(sizes_told(&sent, viewer, ann), [scale], "{kind}");
        }
        assert!(said(&sent, session, words), "{kind}");
        assert!(!said(&sent, other, words), "{kind}");
    }
    for (essence, scale) in held.into_iter().zip([70, 100]) {
        shard.world.remove_essence(ann, essence).expect("out");
        shard.change_size(ann).await;
        assert_eq!(shard.world.body_scale(ann).pct(), scale);
        let sent = drain_sent(&mut rx);
        assert_eq!(sizes_told(&sent, other, ann), [scale]);
    }
}

/// A giant strikes past the next tile, but not over the ridge that stands along x = 12.
#[tokio::test]
async fn a_long_arm_does_not_go_through_a_wall() {
    let (mut shard, _rx) = test_state(None);
    let terrain = ridge_terrain().expect("terrain");
    let mut fighters = Vec::new();
    for (name, x) in [("Titan", 11), ("Behind", 13), ("Beside", 9)] {
        let at = Point3D::new(x, 20, 0);
        let made = shard
            .world
            .spawn_mobile(name, Some("Human"), Facet::Felucca, at, None);
        fighters.push(made.expect("spawned"));
    }
    let &[titan, behind, beside] = fighters.as_slice() else {
        panic!("three of them");
    };
    shard.world.set_body_scale(titan, 180).expect("a giant");
    shard.world.set_war_mode(titan, true).expect("war");
    for (foe, reached) in [(behind, false), (beside, true)] {
        shard.world.set_combatant(titan, Some(foe)).expect("a foe");
        let mut combat = crate::combat::Combat::default();
        let actions = combat.due(
            crate::Content::test_embedded(),
            &shard.world,
            Some(&terrain),
            10,
            |_| false,
        );
        assert_eq!(!actions.is_empty(), reached, "{foe}");
    }
}
