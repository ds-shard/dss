//! Pack animals' packs (RFC-0033 §1): a tamed pack horse carries a pack its master opens,
//! fills and empties; nobody else reaches into it, and it holds at most 1,600 stones.

use super::*;

fn lift(item: Serial, amount: u16) -> Vec<u8> {
    let mut bytes = vec![0x07u8];
    bytes.extend_from_slice(&item.raw().to_be_bytes());
    bytes.extend_from_slice(&amount.to_be_bytes());
    bytes
}

fn drop_on(item: Serial, target: Serial) -> Vec<u8> {
    let mut bytes = vec![0x08u8];
    bytes.extend_from_slice(&item.raw().to_be_bytes());
    bytes.extend_from_slice(&0xFFFFu16.to_be_bytes());
    bytes.extend_from_slice(&0xFFFFu16.to_be_bytes());
    bytes.push(0);
    bytes.push(0);
    bytes.extend_from_slice(&target.raw().to_be_bytes());
    bytes
}

#[tokio::test]
async fn a_pack_horse_carries_its_masters_things_and_nobody_elses_hands() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
    let config = ShardConfig::default();
    let (facet, at) = config.spawn;
    let mut state = ShardState::new(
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
    let player = |state: &mut ShardState, name: &str, session: SessionId| {
        let serial = state
            .apply_command(GameCommand::CreateCharacter {
                account: 7,
                slot: 0,
                name: name.to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| format!("no {name}"))?;
        state.ensure_backpack(serial);
        state.sessions.entry(session).or_default();
        state.serial_to_session.insert(serial, session);
        state.session_to_serial.insert(session, serial);
        Ok::<Serial, String>(serial)
    };
    let (ann_session, bob_session) = (SessionId(9), SessionId(10));
    let ann = player(&mut state, "Ann", ann_session)?;
    let bob = player(&mut state, "Bob", bob_session)?;
    let horse = state
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a pack horse".to_string(),
            key: Some(RuleKey::of("pack_horse")),
            body: 0x0123,
            hue: 0,
            facet,
            at: Point3D::new(at.x + 1, at.y, at.z),
            home: Point3D::new(at.x + 1, at.y, at.z),
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a pack horse")?;
    state
        .apply_command(GameCommand::Creature(CreatureCmd::Tame {
            tamer: ann,
            creature: horse,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.run_tick(0.05).await;
    while rx.try_recv().is_ok() {}

    state.handle_double_click(ann_session, horse, false).await;
    let pack = state.pack_of(horse).ok_or("the horse has a pack")?;
    let mut opened = false;
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            session,
            packet: ServerPacket::OpenContainer { serial, .. },
        } = command
            && session == ann_session
        {
            opened |= serial == pack;
        }
    }
    assert!(opened, "Ann's double click opens the pack");

    let (ann_pack, _) = state.backpack_of(ann).ok_or("Ann's backpack")?;
    let sword = state
        .world
        .spawn_item("a broadsword", None, Some(0x0F5E))
        .map_err(|e| e.to_string())?;
    state
        .world
        .put_in_container(sword, ann_pack)
        .map_err(|e| e.to_string())?;
    state
        .handle_lift_request(ann_session, &lift(sword, 1))
        .await;
    state
        .handle_drop_request(ann_session, &drop_on(sword, horse))
        .await;
    let inside = |state: &ShardState| state.world.contained_item(sword).map(|c| c.container);
    assert_eq!(
        inside(&state),
        Ok(pack),
        "dropped on the horse, into its pack"
    );

    state
        .handle_lift_request(bob_session, &lift(sword, 1))
        .await;
    assert_eq!(state.world.held_item(bob), None, "Bob cannot reach in");
    assert_eq!(inside(&state), Ok(pack));

    state
        .handle_lift_request(ann_session, &lift(sword, 1))
        .await;
    assert_eq!(
        state.world.held_item(ann),
        Some(sword),
        "Ann takes it back out"
    );
    state
        .handle_drop_request(ann_session, &drop_on(sword, ann))
        .await;
    assert_eq!(inside(&state), Ok(ann_pack));

    // She reaches into it from two tiles, and one she has open stays so a tile farther.
    let horse_at = state.world.mobile_snapshot(horse);
    let horse_at = horse_at.map_err(|e| e.to_string())?.pos;
    for (steps, reaches, open) in [(2, true, true), (3, false, true), (6, false, false)] {
        state
            .apply_command(GameCommand::Teleport {
                mobile: ann,
                facet,
                to: Point3D::new(horse_at.x + steps, horse_at.y, horse_at.z),
            })
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(state.carries_for(ann, horse), reaches, "{steps} tiles");
        assert_eq!(state.still_open(ann, pack).is_some(), open, "{steps} tiles");
    }
    state.handle_double_click(ann_session, horse, false).await;
    let mut far = false;
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            packet: ServerPacket::UnicodeMessage { text, .. },
            ..
        } = command
        {
            far |= text == "That is too far away.";
        }
    }
    assert!(far);
    Ok(())
}
