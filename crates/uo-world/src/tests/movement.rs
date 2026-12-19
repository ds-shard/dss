//! Walking, what players see of each other and of items, and travel.

use super::*;

/// RFC-0024 §4: doors show up with the ground; a double-click in reach swings a door and
/// its other half open with their sound, and a second one closes the first.
#[tokio::test]
async fn a_door_opens_with_its_other_half_and_closes() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let door_at = Point3D::new(1411, 1621, 30);
    let door = crate::doors::in_range(Facet::Felucca, door_at, 0)
        .find(|&i| crate::doors::DOORS[i].at == door_at)
        .ok_or("a door at the Britain bank")?;
    let serial = crate::doors::serial_of(door);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.spawn = (Facet::Felucca, Point3D::new(1411, 1623, 30));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entry) = login_entry(shard.local_addr, "Porter", "pw", ver).await?;
    let shown = entry
        .ground
        .iter()
        .find(|(item, _)| item.serial == serial)
        .map(|(item, _)| *item)
        .ok_or("the door is shown on entry")?;
    assert_eq!(
        (shown.graphic, shown.pos, shown.flags),
        (0x0675, door_at, 0)
    );

    let mut swung = Vec::new();
    for _ in 0..2 {
        send(
            &mut reader,
            &ClientPacket::DoubleClick {
                serial,
                paperdoll: false,
            },
        )
        .await?;
        send(&mut reader, &ClientPacket::Ping { sequence: 1 }).await?;
        loop {
            match reader.read_packet().await? {
                ServerPacket::WorldItem { item, .. } => {
                    swung.push((item.graphic, (item.pos.x, item.pos.y)));
                }
                ServerPacket::PlaySound { sound, .. } => swung.push((sound, (0, 0))),
                ServerPacket::PingAck { .. } => break,
                _ => {}
            }
        }
    }
    assert_eq!(
        swung,
        [
            (0x0676, (1410, 1622)),
            (0xEC, (0, 0)),
            (0x0678, (1413, 1622)),
            (0xEC, (0, 0)),
            (0x0675, (1411, 1621)),
            (0xF3, (0, 0)),
        ],
        "both halves open; the first closes alone"
    );
    drop(reader);
    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0024 §5: a step onto Shame's entrance takes the player into the dungeon, where the
/// client is told where it stands, the light goes dark, and its next step starts again at
/// sequence 0.
#[tokio::test]
async fn a_step_onto_a_teleporter_takes_the_player_through() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let entrance = Point3D::new(512, 1559, 0);
    let inside = crate::teleporters::at(Facet::Felucca, entrance)
        .map(|t| t.to)
        .ok_or("Shame's entrance is a teleporter")?;
    let dungeon = crate::regions::at(Facet::Felucca, inside).ok_or("Shame is a region")?;
    assert_eq!(dungeon.kind, crate::regions::RegionKind::Dungeon);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.spawn = (Facet::Felucca, Point3D::new(512, 1560, 0));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entry) = login_entry(shard.local_addr, "Delver", "pw", ver).await?;
    assert_ne!(
        entry.light,
        Some(crate::sky::DUNGEON_LIGHT),
        "outside it is not dark"
    );

    // The first request may only turn the player north; the second steps.
    let mut drawn = None;
    let mut lights = Vec::new();
    let mut music = Vec::new();
    for sequence in 0..2 {
        send(
            &mut reader,
            &ClientPacket::MoveRequest {
                direction: Direction::North,
                running: false,
                sequence,
                fastwalk_key: 0,
            },
        )
        .await?;
        send(&mut reader, &ClientPacket::Ping { sequence }).await?;
        loop {
            match reader.read_packet().await? {
                ServerPacket::MoveReject { .. } => return Err("the step was refused".into()),
                ServerPacket::DrawGamePlayer { serial, pos, .. } => {
                    assert_eq!(serial, entry.serial);
                    drawn = Some(pos);
                }
                ServerPacket::GlobalLight { level } => lights.push(level),
                ServerPacket::PlayMusic { music: tune } => music.push(tune),
                ServerPacket::PingAck { .. } => break,
                _ => {}
            }
        }
        if drawn.is_some() {
            break;
        }
    }
    assert_eq!(drawn, Some(inside), "the client is told where it arrived");
    assert_eq!(lights, [crate::sky::DUNGEON_LIGHT]);
    assert_eq!(music, dungeon.music.into_iter().collect::<Vec<_>>());

    // `0x20` started the walk over: the next step is sequence 0 again.
    send(
        &mut reader,
        &ClientPacket::MoveRequest {
            direction: Direction::North,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
        },
    )
    .await?;
    loop {
        match reader.read_packet().await? {
            ServerPacket::MoveAck { sequence, .. } => {
                assert_eq!(sequence, 0);
                break;
            }
            ServerPacket::MoveReject { .. } => {
                return Err("the first step inside was refused".into());
            }
            _ => {}
        }
    }
    drop(reader);
    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0024 §6: a step into Britain's moongate opens its list; picking Yew sends the
/// player there, an answer to a list that was not sent does nothing, and picking the gate
/// it stands at says so.
#[tokio::test]
async fn a_moongate_sends_a_player_to_the_gate_it_picks() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let britain = crate::moongates::at(Facet::Felucca, Point3D::new(1336, 1997, 5))
        .ok_or("Britain has a gate")?;
    let yew = Point3D::new(771, 752, 5);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.spawn = (Facet::Felucca, Point3D::new(1336, 1998, 5));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entry) = login_entry(shard.local_addr, "Traveller", "pw", ver).await?;
    assert!(
        entry
            .ground
            .iter()
            .any(|(item, _)| item.serial == britain.serial()
                && item.graphic == crate::moongates::GRAPHIC),
        "the gate is shown on entry"
    );

    let mut opened = None;
    let mut sounds = Vec::new();
    for sequence in 0..2 {
        send(
            &mut reader,
            &ClientPacket::MoveRequest {
                direction: Direction::North,
                running: false,
                sequence,
                fastwalk_key: 0,
            },
        )
        .await?;
        send(&mut reader, &ClientPacket::Ping { sequence }).await?;
        loop {
            match reader.read_packet().await? {
                ServerPacket::CompressedGump {
                    serial, gump_id, ..
                } => opened = Some((serial, gump_id)),
                ServerPacket::PlaySound { sound, .. } => sounds.push(sound),
                ServerPacket::PingAck { .. } => break,
                _ => {}
            }
        }
        if opened.is_some() {
            break;
        }
    }
    assert_eq!(opened, Some((britain.serial(), crate::moongates::GUMP_ID)));
    assert_eq!(sounds, [0x020E]);

    let pick = |serial, switch| ClientPacket::GumpResponse {
        serial,
        gump_id: crate::moongates::GUMP_ID,
        button: 1,
        switches: vec![switch],
        texts: Vec::new(),
    };
    // Felucca is the second list; Yew its fourth gate.
    send(&mut reader, &pick(britain.serial(), 103)).await?;
    send(&mut reader, &ClientPacket::Ping { sequence: 7 }).await?;
    let mut drawn = None;
    let mut sounds = Vec::new();
    loop {
        match reader.read_packet().await? {
            ServerPacket::DrawGamePlayer { pos, .. } => drawn = Some(pos),
            ServerPacket::PlaySound { sound, .. } => sounds.push(sound),
            ServerPacket::PingAck { .. } => break,
            _ => {}
        }
    }
    assert_eq!(drawn, Some(yew));
    assert_eq!(sounds, [0x01FE]);

    // The list was answered: the same answer again does nothing.
    send(&mut reader, &pick(britain.serial(), 101)).await?;
    // At Yew's gate, picking Yew.
    let yew_gate = crate::moongates::at(Facet::Felucca, yew).ok_or("Yew has a gate")?;
    send(
        &mut reader,
        &ClientPacket::DoubleClick {
            serial: yew_gate.serial(),
            paperdoll: false,
        },
    )
    .await?;
    send(&mut reader, &pick(yew_gate.serial(), 103)).await?;
    send(&mut reader, &ClientPacket::Ping { sequence: 8 }).await?;
    let mut said = Vec::new();
    loop {
        match reader.read_packet().await? {
            ServerPacket::DrawGamePlayer { .. } => return Err("moved again".into()),
            ServerPacket::UnicodeMessage { text, .. } => said.push(text),
            ServerPacket::PingAck { .. } => break,
            _ => {}
        }
    }
    assert_eq!(said, ["You are already there."]);
    drop(reader);
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn multiplayer_aoi_broadcasts_movement_speech_and_disconnect_remove() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let (mut alice, alice_entry) = login_entry(shard.local_addr, "Alice", "pw", ver).await?;
    let alice_serial = alice_entry.serial;
    let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;

    // Each sees the other arrive with what they wear (RFC-0014).
    assert_eq!(
        bob_entry.others,
        vec![(alice_serial, alice_entry.worn.clone())]
    );
    let arrived = alice.read_packet().await?;
    assert_eq!(
        incoming_items(&arrived, bob_entry.serial),
        Some(bob_entry.worn.clone()),
        "Alice sees Bob arrive: {arrived:?}"
    );

    // Alice turns East -> Alice gets MoveAck, Bob gets MobileMoving(alice_serial).
    let mv = encode_client_packet(&ClientPacket::MoveRequest {
        direction: Direction::East,
        running: false,
        sequence: 0,
        fastwalk_key: 0,
    })
    .map_err(|e| e.to_string())?;
    alice
        .stream
        .write_all(&mv)
        .await
        .map_err(|e| e.to_string())?;

    assert_eq!(
        alice.read_packet().await?,
        ServerPacket::MoveAck {
            sequence: 0,
            notoriety: Notoriety::Innocent
        }
    );
    assert!(matches!(
        bob.read_packet().await?,
        ServerPacket::MobileMoving { serial, direction: Direction::East, .. }
        if serial == alice_serial
    ));

    // Alice speaks -> both Alice and Bob receive 0xAE UnicodeMessage.
    let speech = encode_client_packet(&ClientPacket::UnicodeSpeechRequest {
        speech_type: 0,
        hue: 0x03B2,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: "Hello Bob!".to_string(),
    })
    .map_err(|e| e.to_string())?;
    alice
        .stream
        .write_all(&speech)
        .await
        .map_err(|e| e.to_string())?;

    assert!(matches!(
        alice.read_packet().await?,
        ServerPacket::UnicodeMessage { serial, ref text, .. }
        if serial == alice_serial && text == "Hello Bob!"
    ));
    assert!(matches!(
        bob.read_packet().await?,
        ServerPacket::UnicodeMessage { serial, ref text, .. }
        if serial == alice_serial && text == "Hello Bob!"
    ));

    // Alice disconnects -> Bob receives 0x1D RemoveEntity(alice_serial).
    drop(alice);
    assert_eq!(
        bob.read_packet().await?,
        ServerPacket::RemoveEntity {
            serial: alice_serial
        }
    );

    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn walking_out_of_view_and_back_removes_and_shows_both() -> Result<(), String> {
    // With accounts, characters come from the creation screen and wear what it chose.
    let (dir, path) = temp_db("view")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut alice_reader, alice) = login_entry(
        shard.local_addr,
        "Alice",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    // Bob plays a client older than 7.0.33.1, which reads item hues only when flagged.
    let (mut bob_reader, bob) =
        login_entry(shard.local_addr, "Bob", "pw", ClientVersion::CV_70300).await?;
    assert!(
        alice.worn.iter().any(|&(_, _, hue)| hue != 0),
        "something worn has a hue: {:?}",
        alice.worn
    );
    let arrived = alice_reader.read_packet().await?;
    assert_eq!(incoming_items(&arrived, bob.serial), Some(bob.worn.clone()));
    assert_eq!(bob.others, vec![(alice.serial, alice.worn.clone())]);

    // Alice walks East until Bob is out of her view: each is removed from the other's.
    let mut sequence = 0u8;
    let mut steps = 0;
    loop {
        if steps > 40 {
            return Err("Bob never left Alice's view".to_string());
        }
        let ack = send_move(&mut alice_reader, Direction::East, sequence).await?;
        if !matches!(ack, ServerPacket::MoveAck { .. }) {
            return Err(format!("expected 0x22, got {ack:?}"));
        }
        sequence += 1;
        steps += 1;
        match maybe_packet(&mut alice_reader).await? {
            None => {}
            Some(ServerPacket::RemoveEntity { serial }) if serial == bob.serial => break,
            Some(other) => return Err(format!("unexpected packet for Alice: {other:?}")),
        }
    }
    loop {
        match bob_reader.read_packet().await? {
            ServerPacket::MobileMoving { serial, .. } if serial == alice.serial => {}
            ServerPacket::RemoveEntity { serial } if serial == alice.serial => break,
            other => return Err(format!("unexpected packet for Bob: {other:?}")),
        }
    }

    // Alice turns back West (no step, still out of view), then steps into view again.
    for _ in 0..2 {
        let ack = send_move(&mut alice_reader, Direction::West, sequence).await?;
        if !matches!(ack, ServerPacket::MoveAck { .. }) {
            return Err(format!("expected 0x22, got {ack:?}"));
        }
        sequence += 1;
    }
    let back = alice_reader.read_packet().await?;
    assert_eq!(incoming_items(&back, bob.serial), Some(bob.worn.clone()));
    let back = bob_reader.read_packet().await?;
    assert_eq!(
        incoming_items(&back, alice.serial),
        Some(alice.worn.clone())
    );

    shard.shutdown_and_wait().await;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// RFC-0021: items the configuration places are shown on entry in the layout each client
/// reads, leave a player's view as it walks away and come back as it returns.
#[tokio::test]
async fn items_on_the_ground_are_shown_on_entry_and_follow_the_view() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.tick_interval = Duration::from_millis(5);
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![ItemType {
        item_type: "GoldCoin".to_string(),
        name: "gold coin".to_string(),
        graphic: 0x0EED,
        hue: 0,
        weight: 0,
    }];
    let near = Point3D::new(spawn.x + 1, spawn.y + 1, spawn.z);
    let far = Point3D::new(spawn.x + 2, spawn.y, spawn.z);
    cfg.items = vec![
        ItemPlacement {
            item_type: "GoldCoin".to_string(),
            facet,
            at: near,
            amount: 1,
            hue: None,
        },
        ItemPlacement {
            item_type: "GoldCoin".to_string(),
            facet,
            at: far,
            amount: 50,
            hue: Some(0x0035),
        },
    ];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut alice_reader, alice) = login_entry(
        shard.local_addr,
        "Alice",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let shown = |entry: &Entry| -> Vec<(Point3D, u16, u16, u16, WorldItemLayout)> {
        let mut shown: Vec<_> = entry
            .ground
            .iter()
            .map(|(item, layout)| (item.pos, item.graphic, item.amount, item.hue, *layout))
            .collect();
        shown.sort_by_key(|(pos, ..)| (pos.x, pos.y));
        shown
    };
    assert_eq!(
        shown(&alice),
        vec![
            (near, 0x0EED, 1, 0, WorldItemLayout::HighSeas),
            (far, 0x0EED, 50, 0x0035, WorldItemLayout::HighSeas),
        ]
    );
    assert!(
        alice
            .ground
            .iter()
            .all(|(item, _)| item.flags == GroundItem::MOVABLE),
        "ground items are shown as movable, so the client lets them be taken"
    );
    let serial_at = |entry: &Entry, pos: Point3D| {
        entry
            .ground
            .iter()
            .find(|(item, _)| item.pos == pos)
            .map(|(item, _)| item.serial)
    };
    let (near_serial, far_serial) = (serial_at(&alice, near), serial_at(&alice, far));

    // Alice walks East: the near coin leaves her view first, then the far pile.
    let mut sequence = 0u8;
    let mut removed = Vec::new();
    while removed.len() < 2 {
        if sequence > 40 {
            return Err(format!("items never left Alice's view: {removed:?}"));
        }
        let ack = send_move(&mut alice_reader, Direction::East, sequence).await?;
        if !matches!(ack, ServerPacket::MoveAck { .. }) {
            return Err(format!("expected 0x22, got {ack:?}"));
        }
        sequence += 1;
        while let Some(packet) = maybe_packet(&mut alice_reader).await? {
            match packet {
                ServerPacket::RemoveEntity { serial } => removed.push(Some(serial)),
                other => return Err(format!("unexpected packet for Alice: {other:?}")),
            }
        }
    }
    assert_eq!(removed, vec![near_serial, far_serial]);

    // A turn back West shows nothing; the first step back brings the far pile into view.
    for _ in 0..2 {
        let ack = send_move(&mut alice_reader, Direction::West, sequence).await?;
        if !matches!(ack, ServerPacket::MoveAck { .. }) {
            return Err(format!("expected 0x22, got {ack:?}"));
        }
        sequence += 1;
    }
    match alice_reader.read_packet().await? {
        ServerPacket::WorldItem { item, .. } => {
            assert_eq!((Some(item.serial), item.amount), (far_serial, 50));
        }
        other => return Err(format!("expected the pile again, got {other:?}")),
    }

    // A client older than 7.0.0.0 is sent the same items as `0x1A`.
    let (_bob_reader, bob) = login_entry(
        shard.local_addr,
        "Bob",
        "pw",
        ClientVersion::new(6, 0, 5, 0),
    )
    .await?;
    assert_eq!(
        shown(&bob),
        vec![
            (near, 0x0EED, 1, 0, WorldItemLayout::Legacy),
            (far, 0x0EED, 50, 0x0035, WorldItemLayout::Legacy),
        ]
    );

    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn move_sequence_wraps_255_to_1_and_reject_resets_to_zero() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let (mut reader, _serial) = login_player(shard.local_addr, "Runner", ver).await?;

    // Send 256 valid moves: seq 0, 1, ..., 255 -> next expected wraps to 1 (skipping 0!).
    let mut expected = MoveSequence::INITIAL;
    for step in 0..257u16 {
        let dir = if step % 2 == 0 {
            Direction::East
        } else {
            Direction::West
        };
        let pkt = encode_client_packet(&ClientPacket::MoveRequest {
            direction: dir,
            running: false,
            sequence: expected.raw(),
            fastwalk_key: 0,
        })
        .map_err(|e| e.to_string())?;
        reader
            .stream
            .write_all(&pkt)
            .await
            .map_err(|e| e.to_string())?;

        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::MoveAck {
                sequence: expected.raw(),
                notoriety: Notoriety::Innocent
            }
        );
        expected = expected.next();
    }
    // After step 255 (seq 255) and step 256 (wrapped seq 1), next expected is 2.
    assert_eq!(expected.raw(), 2);

    // Sending out-of-order seq 0 triggers MoveReject and resets expected sequence back to 0.
    let bad = encode_client_packet(&ClientPacket::MoveRequest {
        direction: Direction::North,
        running: false,
        sequence: 0,
        fastwalk_key: 0,
    })
    .map_err(|e| e.to_string())?;
    reader
        .stream
        .write_all(&bad)
        .await
        .map_err(|e| e.to_string())?;
    assert!(matches!(
        reader.read_packet().await?,
        ServerPacket::MoveReject { sequence: 0, .. }
    ));

    // Next move at seq 0 succeeds immediately.
    reader
        .stream
        .write_all(&bad)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::MoveAck {
            sequence: 0,
            notoriety: Notoriety::Innocent
        }
    );

    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn resync_request_redraws_the_player_and_restarts_the_sequence() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, serial) = login_player(shard.local_addr, "Lost", ver).await?;

    let step = |sequence| {
        encode_client_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence,
            fastwalk_key: 0,
        })
    };
    for sequence in [0, 1] {
        let pkt = step(sequence).map_err(|e| e.to_string())?;
        reader
            .stream
            .write_all(&pkt)
            .await
            .map_err(|e| e.to_string())?;
        assert!(matches!(
            reader.read_packet().await?,
            ServerPacket::MoveAck { sequence: s, .. } if s == sequence
        ));
    }

    // ClassicUO's 0x22: the client stops walking until it hears where it stands.
    reader
        .stream
        .write_all(&[0x22, 0x00, 0x00])
        .await
        .map_err(|e| e.to_string())?;
    match reader.read_packet().await? {
        ServerPacket::DrawGamePlayer { serial: s, pos, .. } => {
            assert_eq!(s, serial);
            // The first request turns the player east, the second steps.
            assert_eq!(
                pos.x,
                DEFAULT_SPAWN_POS.x + 1,
                "0x20 carries where it stands now"
            );
        }
        other => return Err(format!("expected 0x20, got {other:?}")),
    }

    // Both sides start again at 0.
    let pkt = step(0).map_err(|e| e.to_string())?;
    reader
        .stream
        .write_all(&pkt)
        .await
        .map_err(|e| e.to_string())?;
    assert!(matches!(
        reader.read_packet().await?,
        ServerPacket::MoveAck { sequence: 0, .. }
    ));

    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn terrain_blocks_impassable_steps_but_allows_turns() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.terrain = Some(tiny_terrain()?);
    cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, serial) = login_player(shard.local_addr, "Walker", ver).await?;

    // Turning east is always accepted (no translation, no terrain check).
    assert!(matches!(
        send_move(&mut reader, Direction::East, 0).await?,
        ServerPacket::MoveAck { sequence: 0, .. }
    ));
    // Stepping east into the impassable tile is rejected at the spawn (Z snapped to 0).
    match send_move(&mut reader, Direction::East, 1).await? {
        ServerPacket::MoveReject {
            sequence: 1, pos, ..
        } => {
            assert_eq!(pos, Point3D::new(10, 10, 0), "spawn Z snapped to terrain");
        }
        other => return Err(format!("expected 0x21, got {other:?}")),
    }
    // After the reject the client restarts at sequence 0: turn south, then step south.
    assert!(matches!(
        send_move(&mut reader, Direction::South, 0).await?,
        ServerPacket::MoveAck { sequence: 0, .. }
    ));
    assert!(matches!(
        send_move(&mut reader, Direction::South, 1).await?,
        ServerPacket::MoveAck { sequence: 1, .. }
    ));
    let _ = serial;
    shard.shutdown_and_wait().await;
    Ok(())
}
