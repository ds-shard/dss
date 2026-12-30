//! Taming, pets and mounts.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

#[tokio::test]
async fn a_master_mounts_its_horse_by_double_click_and_gets_off_again() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        all_in_sight(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let session = SessionId(9);
    state.sessions.entry(session).or_default().account = Some(7);
    state
        .handle_create_character(session, creation("Rider"))
        .await;
    let rider = *state
        .session_to_serial
        .get(&session)
        .ok_or("the rider is in the world")?;
    let me = state
        .world
        .mobile_snapshot(rider)
        .map_err(|e| e.to_string())?;
    let spawn = |name: &str, body: u16, dx: u16| {
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: name.to_string(),
            key: Some(key_of(name)),
            body,
            hue: 0,
            facet: me.facet,
            at: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            home: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            range: 4,
            temper: Temper::Calm,
            stats: None,
        })
    };
    let horse = state
        .apply_command(spawn("a horse", 0x00C8, 3))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("the horse's serial")?;
    let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut packets = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send {
                session: to,
                packet,
            } = command
                && to == session
            {
                packets.push(packet);
            }
        }
        packets
    };
    let said = |packets: &[ServerPacket], text: &str| {
        packets.iter().any(
            |packet| matches!(packet, ServerPacket::UnicodeMessage { text: t, .. } if t == text),
        )
    };
    sent(&mut rx);

    // Someone else's horse, then one too far away.
    state.handle_double_click(session, horse, false).await;
    assert!(said(&sent(&mut rx), "Essa montaria não é sua."));
    state
        .apply_command(GameCommand::Creature(CreatureCmd::Tame {
            tamer: rider,
            creature: horse,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state
        .apply_command(GameCommand::Creature(CreatureCmd::OrderPet {
            master: rider,
            pet: horse,
            order: uo_ecsr::PetOrder::Stay,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.handle_double_click(session, horse, false).await;
    assert!(said(&sent(&mut rx), "Isso está longe demais."));

    // Next to it, the rider mounts: the horse leaves view and the rider wears it.
    state
        .apply_command(GameCommand::Teleport {
            mobile: rider,
            facet: me.facet,
            to: Point3D::new(me.pos.x + 2, me.pos.y, me.pos.z),
        })
        .map_err(|e| format!("{e:?}"))?;
    sent(&mut rx);
    state.handle_double_click(session, horse, false).await;
    let packets = sent(&mut rx);
    assert_eq!(state.world.ridden_by(horse), Some(rider));
    assert!(packets.contains(&ServerPacket::RemoveEntity { serial: horse }));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        ServerPacket::WornItem { graphic: 0x3E9F, layer, mobile, .. }
            if *layer == Layer::Mount && *mobile == rider
    )));
    assert!(
        state
            .pending
            .iter()
            .filter_map(|entry| entry.command.as_ref())
            .any(|record| record.command
                == GameCommand::Creature(CreatureCmd::Mount {
                    rider,
                    mount: horse
                })),
        "mounting is logged"
    );
    let item = state.mount_item_of(rider).ok_or("the mount item")?;

    // Speech does not reach a ridden mount.
    state
        .handle_unicode_speech(
            session,
            0,
            0x34,
            3,
            "ENU".to_string(),
            "all come".to_string(),
        )
        .await;
    assert_eq!(state.world.pet_order(horse), Some(uo_ecsr::PetOrder::Stay));

    // Double-clicking oneself gets off, where the rider stands.
    sent(&mut rx);
    state.handle_double_click(session, rider, false).await;
    let packets = sent(&mut rx);
    assert_eq!(state.world.ridden_by(horse), None);
    assert!(packets.contains(&ServerPacket::RemoveEntity { serial: item }));
    let now = state
        .world
        .mobile_snapshot(rider)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        state
            .world
            .mobile_snapshot(horse)
            .map_err(|e| e.to_string())?
            .pos,
        now.pos
    );
    // Not riding, it opens the paperdoll as before.
    state.handle_double_click(session, rider, false).await;
    assert!(
        sent(&mut rx)
            .iter()
            .any(|packet| matches!(packet, ServerPacket::OpenPaperdoll { .. }))
    );
    Ok(())
}

#[tokio::test]
async fn a_tamer_tames_a_horse_that_then_follows_it() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let session = SessionId(9);
    state.sessions.entry(session).or_default().account = Some(7);
    state
        .handle_create_character(session, creation("Tamer"))
        .await;
    let tamer = *state
        .session_to_serial
        .get(&session)
        .ok_or("the tamer is in the world")?;
    let me = state
        .world
        .mobile_snapshot(tamer)
        .map_err(|e| e.to_string())?;
    let mut skills = state.world.skills_of(tamer).map_err(|e| e.to_string())?;
    skills.set_base(crate::taming::ANIMAL_TAMING, 1000);
    state
        .world
        .set_skills(tamer, skills)
        .map_err(|e| e.to_string())?;
    let spawn = |name: &str, body: u16, dx: u16| {
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: name.to_string(),
            key: Some(key_of(name)),
            body,
            hue: 0,
            facet: me.facet,
            at: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            home: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
            range: 4,
            temper: Temper::Calm,
            stats: None,
        })
    };
    let horse = state
        .apply_command(spawn("a horse", 0x00C8, 1))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("the horse's serial")?;
    let daemon = state
        .apply_command(spawn("a daemon", 0x0009, 2))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("the daemon's serial")?;
    let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut packets = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send {
                session: to,
                packet,
            } = command
                && to == session
            {
                packets.push(packet);
            }
        }
        packets
    };
    let said = |packets: &[ServerPacket], text: &str| {
        packets.iter().any(
            |packet| matches!(packet, ServerPacket::UnicodeMessage { text: t, .. } if t == text),
        )
    };
    let cursor_of = |packets: &[ServerPacket]| {
        packets.iter().find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        })
    };
    let pick = |cursor: u32, serial: Serial| ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor,
        flags: 0,
        serial,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };
    sent(&mut rx);

    // A daemon cannot be tamed.
    state
        .handle_use_skill(session, u16::from(classic(crate::taming::ANIMAL_TAMING)))
        .await;
    let packets = sent(&mut rx);
    assert!(said(&packets, "Domar qual animal?"));
    let cursor = cursor_of(&packets).ok_or("a target cursor")?;
    state
        .handle_target_response(session, pick(cursor, daemon))
        .await;
    assert!(said(&sent(&mut rx), "Não dá para domar isso!"));

    // The horse is tamed after a few rounds of coaxing.
    state.tick += crate::hiding::SKILL_DELAY_TICKS;
    state
        .handle_use_skill(session, u16::from(classic(crate::taming::ANIMAL_TAMING)))
        .await;
    let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(session, pick(cursor, horse))
        .await;
    assert!(said(&sent(&mut rx), "Você começa a domar a criatura."));
    let mut tamed = false;
    for _ in 0..(crate::taming::ROUND_TICKS * u64::from(crate::taming::MAX_ROUNDS)) {
        state.tick += 1;
        state.run_taming().await;
        if said(&sent(&mut rx), "Parece que o animal agora é seu.") {
            tamed = true;
            break;
        }
    }
    assert!(tamed, "a grandmaster always tames a horse");
    assert_eq!(state.world.controlled_by(horse), Some(tamer));
    assert_eq!(
        state.world.pet_order(horse),
        Some(uo_ecsr::PetOrder::Follow(tamer))
    );
    assert!(
        state
            .pending
            .iter()
            .filter_map(|entry| entry.command.as_ref())
            .any(|record| record.command
                == GameCommand::Creature(CreatureCmd::Tame {
                    tamer,
                    creature: horse
                })),
        "taming is logged"
    );

    // A tamed animal cannot be tamed again.
    state.tick += crate::hiding::SKILL_DELAY_TICKS;
    state
        .handle_use_skill(session, u16::from(classic(crate::taming::ANIMAL_TAMING)))
        .await;
    let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(session, pick(cursor, horse))
        .await;
    assert!(said(&sent(&mut rx), "Esse animal já parece manso."));

    // The horse follows its master once it falls behind.
    for _ in 0..3 {
        state
            .apply_command(GameCommand::Move {
                mobile: tamer,
                direction: Direction::West,
                running: false,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    let before = state
        .world
        .mobile_snapshot(horse)
        .map_err(|e| e.to_string())?
        .pos;
    for _ in 0..(crate::creatures::STEP_PERIOD * 4) {
        state.tick += 1;
        state.run_creatures().await;
    }
    let after = state
        .world
        .mobile_snapshot(horse)
        .map_err(|e| e.to_string())?
        .pos;
    let master = state
        .world
        .mobile_snapshot(tamer)
        .map_err(|e| e.to_string())?
        .pos;
    assert!(after.x < before.x, "the horse walked west");
    assert!(after.chebyshev_distance(master) <= crate::pets::FOLLOW_DISTANCE);

    // Orders by speech: by name (without its article) or to all.
    let say = |text: &str| text.to_string();
    state
        .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("Horse stay"))
        .await;
    assert_eq!(state.world.pet_order(horse), Some(uo_ecsr::PetOrder::Stay));
    state
        .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all guard"))
        .await;
    assert_eq!(state.world.pet_order(horse), Some(uo_ecsr::PetOrder::Guard));

    // A guarding horse turns on whoever fights its master.
    state
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: daemon,
            target: Some(tamer),
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.tick += 1;
    state.run_creatures().await;
    assert_eq!(state.world.combatant(horse), Some(daemon));
    state
        .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all stop"))
        .await;
    assert_eq!(state.world.combatant(horse), None, "stop ends the fight");

    // `kill` asks whom, then sends the horse.
    sent(&mut rx);
    state
        .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all kill"))
        .await;
    let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(session, pick(cursor, daemon))
        .await;
    assert_eq!(state.world.combatant(horse), Some(daemon));
    assert_eq!(
        state.world.pet_order(horse),
        Some(uo_ecsr::PetOrder::Attack(daemon))
    );

    // Only a pet spoken to by name can be released.
    state
        .handle_unicode_speech(session, 0, 0x34, 3, "ENU".to_string(), say("all release"))
        .await;
    assert_eq!(state.world.controlled_by(horse), Some(tamer));
    state
        .handle_unicode_speech(
            session,
            0,
            0x34,
            3,
            "ENU".to_string(),
            say("a horse release"),
        )
        .await;
    assert_eq!(state.world.controlled_by(horse), None);
    assert_eq!(state.world.combatant(horse), None);
    Ok(())
}

#[tokio::test]
async fn a_new_account_character_gets_a_tamed_mountable_horse_without_duplicates()
-> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        all_in_sight(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let session = SessionId(11);
    state.sessions.entry(session).or_default().account = Some(42);
    state
        .handle_create_character(session, creation("Novice"))
        .await;
    let player = *state
        .session_to_serial
        .get(&session)
        .ok_or("the new player is in the world")?;
    let me = state
        .world
        .mobile_snapshot(player)
        .map_err(|e| e.to_string())?;

    let pets = state.world.followers_of(player);
    assert_eq!(pets.len(), 1, "exactly one starter pet");
    let horse = pets[0];
    let horse_snap = state
        .world
        .mobile_snapshot(horse)
        .map_err(|e| e.to_string())?;
    assert_eq!(horse_snap.body, 0x00C8);
    assert_eq!(uo_ecsr::mount_item(horse_snap.body), Some(0x3E9F));
    assert_eq!(horse_snap.facet, me.facet);
    assert_eq!(horse_snap.pos, me.pos);
    assert_eq!(state.world.controlled_by(horse), Some(player));
    assert_eq!(
        state.world.pet_order(horse),
        Some(uo_ecsr::PetOrder::Follow(player))
    );

    // Mount and dismount work immediately.
    assert!(state.try_mount(session, player, horse).await);
    assert_eq!(state.world.ridden_by(horse), Some(player));
    assert!(state.try_dismount(player).await);
    assert_eq!(state.world.ridden_by(horse), None);

    // Reconnecting must not duplicate the starter horse.
    state.handle_disconnect(session).await;
    state.sessions.entry(session).or_default().account = Some(42);
    state
        .handle_login_character(session, "Novice".to_string(), 0)
        .await;
    assert_eq!(
        state.world.followers_of(player),
        vec![horse],
        "reconnect keeps the single starter horse"
    );

    // Saving and replaying the op-log keeps the same starter horse without duplicates.
    assert!(state.save_world());
    let source = state
        .db
        .as_ref()
        .ok_or("database")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("replay checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, replayed) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(
        replayed.followers_of(player),
        vec![horse],
        "replay preserves the single starter horse"
    );
    Ok(())
}

#[tokio::test]
async fn a_guest_entering_the_world_gets_a_tamed_mountable_horse() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        all_in_sight(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world,
            tick,
        },
    );
    let session = SessionId(12);
    state
        .handle_login_character(session, "GuestRider".to_string(), 0)
        .await;
    let guest = *state
        .session_to_serial
        .get(&session)
        .ok_or("the guest is in the world")?;
    let me = state
        .world
        .mobile_snapshot(guest)
        .map_err(|e| e.to_string())?;
    let pets = state.world.followers_of(guest);
    assert_eq!(pets.len(), 1, "guest gets one starter horse");
    let horse = pets[0];
    let horse_snap = state
        .world
        .mobile_snapshot(horse)
        .map_err(|e| e.to_string())?;
    assert_eq!(horse_snap.body, 0x00C8);
    assert_eq!(uo_ecsr::mount_item(horse_snap.body), Some(0x3E9F));
    assert_eq!(horse_snap.facet, me.facet);
    assert_eq!(horse_snap.pos, me.pos);
    assert_eq!(state.world.controlled_by(horse), Some(guest));
    assert!(state.try_mount(session, guest, horse).await);
    assert_eq!(state.world.ridden_by(horse), Some(guest));
    Ok(())
}
