//! Lifting, dropping, wearing, stacks, weight and backpacks.

use super::*;

#[tokio::test]
async fn wire_lift_0x07_and_drop_0x08_update_ground_items_for_observers() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![ItemType {
        item_type: "TestDeed".to_string(),
        name: "deed".to_string(),
        graphic: 0x14EF,
        hue: 0,
        weight: 1,
    }];
    let start_pos = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    let drop_pos = Point3D::new(spawn.x + 2, spawn.y + 1, spawn.z);
    cfg.items = vec![ItemPlacement {
        item_type: "TestDeed".to_string(),
        facet,
        at: start_pos,
        amount: 1,
        hue: None,
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut alice_reader, alice) = login_entry(
        shard.local_addr,
        "Alice",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let (mut bob_reader, _bob) = login_entry(
        shard.local_addr,
        "Bob",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    // Drain Bob's initial `0x78` / `0x1D` or Alice arrival packets.
    while maybe_packet(&mut bob_reader).await?.is_some() {}
    while maybe_packet(&mut alice_reader).await?.is_some() {}

    let item_serial = alice
        .ground
        .iter()
        .find(|(g, _)| g.pos == start_pos)
        .map(|(g, _)| g.serial)
        .ok_or("deed on the ground at entry")?;

    // Alice lifts the deed via `0x07` (7 bytes).
    let mut lift = vec![0x07u8];
    lift.extend_from_slice(&item_serial.raw().to_be_bytes());
    lift.extend_from_slice(&1u16.to_be_bytes());
    alice_reader
        .stream
        .write_all(&lift)
        .await
        .map_err(|e| e.to_string())?;

    match bob_reader.read_packet().await? {
        ServerPacket::RemoveEntity { serial } => assert_eq!(serial, item_serial),
        other => return Err(format!("expected 0x1D removal on lift, got {other:?}")),
    }

    // Alice drops the deed at `drop_pos` via modern `0x08` (15 bytes with grid index).
    let mut drop_pkt = vec![0x08u8];
    drop_pkt.extend_from_slice(&item_serial.raw().to_be_bytes());
    drop_pkt.extend_from_slice(&drop_pos.x.to_be_bytes());
    drop_pkt.extend_from_slice(&drop_pos.y.to_be_bytes());
    drop_pkt.push(drop_pos.z as u8);
    drop_pkt.push(0); // grid index >= 6.0.1.7
    drop_pkt.extend_from_slice(&Serial::MINUS_ONE.raw().to_be_bytes());
    alice_reader
        .stream
        .write_all(&drop_pkt)
        .await
        .map_err(|e| e.to_string())?;

    match bob_reader.read_packet().await? {
        ServerPacket::WorldItem { item, .. } => {
            assert_eq!(item.serial, item_serial);
            assert_eq!(item.pos, drop_pos);
        }
        other => return Err(format!("expected 0xF3 WorldItem on drop, got {other:?}")),
    }

    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn lifting_beyond_reach_is_refused_and_the_item_stays_put() -> Result<(), String> {
    let (shard, mut alice, mut bob, deeds, _) = reach_shard(&[(5, 0)], None).await?;

    send_lift(&mut alice, deeds[0]).await?;

    let to_alice = drain(&mut alice).await?;
    assert_eq!(lift_rejects(&to_alice), vec![LiftRejectReason::OutOfRange]);
    let to_bob = drain(&mut bob).await?;
    assert!(
        !to_bob
            .iter()
            .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == deeds[0])),
        "the deed must not vanish for Bob: {to_bob:?}"
    );
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_drop_beyond_reach_puts_the_item_back_and_frees_the_cursor() -> Result<(), String> {
    let (shard, mut alice, mut bob, deeds, _) = reach_shard(&[(1, 0)], None).await?;
    let (_, spawn) = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0))).spawn;
    let origin = Point3D::new(spawn.x + 1, spawn.y, spawn.z);

    send_lift(&mut alice, deeds[0]).await?;
    drain(&mut alice).await?;
    drain(&mut bob).await?;

    send_ground_drop(
        &mut alice,
        deeds[0],
        Point3D::new(spawn.x + 6, spawn.y, spawn.z),
    )
    .await?;
    let to_alice = drain(&mut alice).await?;
    assert_eq!(lift_rejects(&to_alice), vec![LiftRejectReason::OutOfRange]);
    for (who, packets) in [("Alice", &to_alice), ("Bob", &drain(&mut bob).await?)] {
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::WorldItem { item, .. } if item.serial == deeds[0] && item.pos == origin
            )),
            "{who} sees the deed back where it was lifted: {packets:?}"
        );
    }

    // The cursor is free again: a second lift is accepted, not refused as "already holding".
    send_lift(&mut alice, deeds[0]).await?;
    assert!(lift_rejects(&drain(&mut alice).await?).is_empty());
    assert!(
        drain(&mut bob)
            .await?
            .iter()
            .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == deeds[0]))
    );
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_drop_within_reach_is_acknowledged_with_0x29() -> Result<(), String> {
    let (shard, mut alice, _bob, deeds, _) = reach_shard(&[(1, 0)], None).await?;
    let (_, spawn) = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0))).spawn;

    send_lift(&mut alice, deeds[0]).await?;
    drain(&mut alice).await?;
    send_ground_drop(
        &mut alice,
        deeds[0],
        Point3D::new(spawn.x, spawn.y + 2, spawn.z),
    )
    .await?;
    let to_alice = drain(&mut alice).await?;
    assert!(lift_rejects(&to_alice).is_empty(), "{to_alice:?}");
    assert!(
        to_alice.iter().any(|p| matches!(p, ServerPacket::DropAck)),
        "ClassicUO waits for 0x29 after a drop: {to_alice:?}"
    );
    shard.shutdown_and_wait().await;
    Ok(())
}

/// The agent's `dropground` names container `0` for the ground, which RunUO also takes.
#[tokio::test]
async fn a_drop_on_serial_zero_lands_on_the_ground() -> Result<(), String> {
    let (shard, mut alice, mut bob, deeds, _) = reach_shard(&[(1, 0)], None).await?;
    let (_, spawn) = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0))).spawn;
    let to = Point3D::new(spawn.x, spawn.y + 1, spawn.z);

    send_lift(&mut alice, deeds[0]).await?;
    drain(&mut alice).await?;
    drain(&mut bob).await?;
    let mut drop_pkt = vec![0x08u8];
    drop_pkt.extend_from_slice(&deeds[0].raw().to_be_bytes());
    drop_pkt.extend_from_slice(&to.x.to_be_bytes());
    drop_pkt.extend_from_slice(&to.y.to_be_bytes());
    drop_pkt.push(to.z as u8);
    drop_pkt.push(0);
    drop_pkt.extend_from_slice(&0u32.to_be_bytes());
    alice
        .stream
        .write_all(&drop_pkt)
        .await
        .map_err(|e| e.to_string())?;

    let to_alice = drain(&mut alice).await?;
    assert!(lift_rejects(&to_alice).is_empty(), "{to_alice:?}");
    assert!(to_alice.iter().any(|p| matches!(p, ServerPacket::DropAck)));
    let to_bob = drain(&mut bob).await?;
    assert!(
        to_bob.iter().any(|p| matches!(
            p,
            ServerPacket::WorldItem { item, .. } if item.serial == deeds[0] && item.pos == to
        )),
        "Bob sees the deed where it was dropped: {to_bob:?}"
    );
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_second_lift_while_holding_is_refused() -> Result<(), String> {
    let (shard, mut alice, _bob, deeds, _) = reach_shard(&[(1, 0), (0, 1)], None).await?;

    send_lift(&mut alice, deeds[0]).await?;
    assert!(lift_rejects(&drain(&mut alice).await?).is_empty());
    send_lift(&mut alice, deeds[1]).await?;
    assert_eq!(
        lift_rejects(&drain(&mut alice).await?),
        vec![LiftRejectReason::AlreadyHolding]
    );
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn another_players_clothes_cannot_be_lifted() -> Result<(), String> {
    // With accounts, characters come from the creation screen dressed.
    let (dir, path) = temp_db("clothes")?;
    let (shard, mut alice, mut bob, _, bob_worn) = reach_shard(&[], Some(path)).await?;
    let shirt = worn_on(&bob_worn, Layer::Shirt)?;

    send_lift(&mut alice, shirt).await?;

    assert_eq!(
        lift_rejects(&drain(&mut alice).await?),
        vec![LiftRejectReason::NotYours]
    );
    let to_bob = drain(&mut bob).await?;
    assert!(
        !to_bob
            .iter()
            .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == shirt)),
        "Bob keeps his clothes: {to_bob:?}"
    );
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

#[tokio::test]
async fn a_lifted_shirt_is_worn_again_with_0x13() -> Result<(), String> {
    let (dir, path) = temp_db("wear")?;
    let (shard, mut alice, mut bob, _, bob_wears) = reach_shard(&[], Some(path)).await?;
    let shirt = worn_on(&bob_wears, Layer::Shirt)?;

    send_lift(&mut bob, shirt).await?;
    assert!(lift_rejects(&drain(&mut bob).await?).is_empty());
    // Alice hears of it on the next tick, which a busy CI runner can run late.
    let came_off =
        |p: &ServerPacket| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == shirt);
    assert!(
        drain_through(&mut alice, came_off)
            .await?
            .iter()
            .any(came_off),
        "Alice sees the shirt come off"
    );

    send_equip(&mut bob, shirt, Layer::Shirt, bob_wears.0).await?;
    // A busy CI runner can tick late; an empty drain was taken for "no 0x29".
    let to_bob = drain_through(&mut bob, |p| matches!(p, ServerPacket::DropAck)).await?;
    assert!(lift_rejects(&to_bob).is_empty(), "{to_bob:?}");
    assert!(
        to_bob.iter().any(|p| matches!(p, ServerPacket::DropAck)),
        "ClassicUO lets go of the item on 0x29: {to_bob:?}"
    );
    assert!(
        to_bob.iter().any(
            |p| matches!(p, ServerPacket::MobileStatus { serial, .. } if *serial == bob_wears.0)
        ),
        "Bob's status bar is refreshed for the armor he now wears: {to_bob:?}"
    );
    let worn_again = |p: &ServerPacket| {
        matches!(
            p,
            ServerPacket::WornItem { serial, layer: Layer::Shirt, mobile, .. }
                if *serial == shirt && *mobile == bob_wears.0
        )
    };
    let to_alice = drain_through(&mut alice, worn_again).await?;
    for (who, packets) in [("Bob", &to_bob), ("Alice", &to_alice)] {
        assert!(
            packets.iter().any(|p| matches!(
                p,
                ServerPacket::WornItem { serial, layer: Layer::Shirt, mobile, .. }
                    if *serial == shirt && *mobile == bob_wears.0
            )),
            "{who} sees the shirt worn again: {packets:?}"
        );
    }
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

#[tokio::test]
async fn a_refused_equip_puts_the_item_back_on() -> Result<(), String> {
    let (dir, path) = temp_db("wear-refused")?;
    let (shard, mut alice, mut bob, _, bob_wears) = reach_shard(&[], Some(path)).await?;
    let shirt = worn_on(&bob_wears, Layer::Shirt)?;

    // Nobody dresses in a bank box, a shirt is no hair, and Alice is not Bob's to dress.
    for (layer, wearer, reason) in [
        (Layer::Bank, bob_wears.0, LiftRejectReason::CannotLift),
        (Layer::Hair, bob_wears.0, LiftRejectReason::CannotLift),
        (
            Layer::Shirt,
            Serial::new(0x4000_0000),
            LiftRejectReason::NotYours,
        ),
    ] {
        send_lift(&mut bob, shirt).await?;
        assert!(lift_rejects(&drain(&mut bob).await?).is_empty());
        drain(&mut alice).await?;

        send_equip(&mut bob, shirt, layer, wearer).await?;
        let to_bob =
            drain_through(&mut bob, |p| matches!(p, ServerPacket::LiftReject { .. })).await?;
        assert_eq!(lift_rejects(&to_bob), vec![reason], "{layer:?}");
        drain_through(&mut alice, |p| {
            matches!(
                p,
                ServerPacket::WornItem { serial, layer: Layer::Shirt, .. } if *serial == shirt
            )
        })
        .await
        .map_err(|e| format!("Alice sees the shirt back on Bob after {layer:?}: {e}"))?;
    }
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// With tile data loaded, the item must be wearable on the layer the client names.
#[tokio::test]
async fn tile_data_decides_what_can_be_worn_where() -> Result<(), String> {
    const SHIRT_TILE: u16 = 5;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.terrain = Some(tiny_terrain_with(&[(
        usize::from(SHIRT_TILE),
        TileFlags::WEARABLE.bits(),
        Layer::Shirt.to_wire(),
    )])?);
    cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
    cfg.item_types = vec![
        ItemType {
            item_type: "TestShirt".to_string(),
            name: "shirt".to_string(),
            graphic: SHIRT_TILE,
            hue: 0,
            weight: 1,
        },
        ItemType {
            item_type: "TestDeed".to_string(),
            name: "deed".to_string(),
            graphic: 0x14EF,
            hue: 0,
            weight: 1,
        },
    ];
    let (shirt_at, deed_at) = (Point3D::new(10, 11, 0), Point3D::new(9, 10, 0));
    cfg.items = [("TestShirt", shirt_at), ("TestDeed", deed_at)]
        .into_iter()
        .map(|(item_type, at)| ItemPlacement {
            item_type: item_type.to_string(),
            facet: Facet::Felucca,
            at,
            amount: 1,
            hue: None,
        })
        .collect();
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entry) = login_entry(
        shard.local_addr,
        "Tailor",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    drain(&mut reader).await?;
    let on_ground = |at: Point3D| {
        entry
            .ground
            .iter()
            .find(|(g, _)| g.pos == at)
            .map(|(g, _)| g.serial)
            .ok_or_else(|| format!("an item at {at:?} on the ground at entry"))
    };
    let (shirt, deed) = (on_ground(shirt_at)?, on_ground(deed_at)?);

    for (item, layer, refused) in [
        (shirt, Layer::Helm, true),
        (deed, Layer::Shirt, true),
        (shirt, Layer::Shirt, false),
    ] {
        send_lift(&mut reader, item).await?;
        assert!(lift_rejects(&drain(&mut reader).await?).is_empty());
        send_equip(&mut reader, item, layer, entry.serial).await?;
        let packets = drain_through(&mut reader, |p| {
            matches!(p, ServerPacket::DropAck | ServerPacket::LiftReject { .. })
        })
        .await?;
        let worn = packets
            .iter()
            .any(|p| matches!(p, ServerPacket::WornItem { serial, .. } if *serial == item));
        if refused {
            assert_eq!(lift_rejects(&packets), vec![LiftRejectReason::CannotLift]);
            assert!(!worn, "{item:?} on {layer:?}: {packets:?}");
        } else {
            assert!(lift_rejects(&packets).is_empty(), "{packets:?}");
            assert!(worn, "the shirt is worn: {packets:?}");
        }
    }
    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0025 §1: lifting part of a gold pile leaves the rest on the ground under a new
/// serial, and gold dropped on the player joins the gold already in its backpack.
#[tokio::test]
async fn gold_splits_on_a_partial_lift_and_joins_the_gold_in_the_backpack() -> Result<(), String> {
    let (dir, path) = temp_db("gold-stacks")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![ItemType {
        item_type: "GoldCoin".to_string(),
        name: "gold coin".to_string(),
        graphic: 0x0EED,
        hue: 0,
        weight: 0,
    }];
    let at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    cfg.items = vec![ItemPlacement {
        item_type: "GoldCoin".to_string(),
        facet,
        at,
        amount: 50,
        hue: None,
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let pack = ann.backpack.ok_or("a new character wears a backpack")?;
    let pile = ann
        .ground
        .iter()
        .find(|(item, _)| item.pos == at)
        .map(|(item, _)| item.serial)
        .ok_or("the gold lies at the player's feet")?;
    while maybe_packet(&mut reader).await?.is_some() {}
    send(
        &mut reader,
        &ClientPacket::DoubleClick {
            serial: pack,
            paperdoll: false,
        },
    )
    .await?;
    drain(&mut reader).await?;

    // 20 of 50 go to the cursor and then the backpack; 30 stay on the ground.
    lift_part_and_drop(&mut reader, ver, pile, 20, ann.serial, (0xFFFF, 0xFFFF)).await?;
    let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
    let rest = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::WorldItem { item, .. } if item.pos == at => Some(*item),
            _ => None,
        })
        .ok_or_else(|| format!("the rest is shown on the ground: {packets:?}"))?;
    assert_ne!(
        rest.serial, pile,
        "the cursor keeps the serial it asked for"
    );
    assert_eq!(rest.amount, 30);
    let in_pack = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::ContainerItem { item, .. } => Some(*item),
            _ => None,
        })
        .ok_or_else(|| format!("the gold is shown in the backpack: {packets:?}"))?;
    assert_eq!(
        (in_pack.serial, in_pack.amount, in_pack.container),
        (pile, 20, pack)
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 20
        )),
        "the status bar counts the 20 coins: {packets:?}"
    );

    // 5 more, dropped on the player, join those 20 instead of lying beside them. The 5 keep
    // the serial of the 30 they were lifted from; the 25 left get a new one.
    lift_part_and_drop(
        &mut reader,
        ver,
        rest.serial,
        5,
        ann.serial,
        (0xFFFF, 0xFFFF),
    )
    .await?;
    let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::WorldItem { item, .. } if item.pos == at && item.amount == 25
        )),
        "25 stay on the ground: {packets:?}"
    );
    let joined = packets
        .iter()
        .filter_map(|p| match p {
            ServerPacket::ContainerItem { item, .. } => Some(*item),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        joined
            .iter()
            .map(|i| (i.serial, i.amount))
            .collect::<Vec<_>>(),
        vec![(pile, 25)]
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::RemoveEntity { serial } if *serial == rest.serial
        )),
        "the 5 coins that joined are gone: {packets:?}"
    );
    assert!(lift_rejects(&packets).is_empty(), "{packets:?}");
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}

/// What a player carries shows on its status bar; carrying more than its strength allows
/// makes each step cost stamina, and a backpack takes at most 550 stones (RFC-0025 §2).
#[tokio::test]
async fn weight_shows_tires_walkers_and_fills_backpacks() -> Result<(), String> {
    let (dir, path) = temp_db("weight")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    let heavy = |item_type: &str, graphic, weight| ItemType {
        item_type: item_type.to_string(),
        name: item_type.to_lowercase(),
        graphic,
        hue: 0,
        weight,
    };
    cfg.item_types = vec![heavy("Anvil", 0x0FAF, 200), heavy("Boulder", 0x1363, 400)];
    let anvil_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    let boulder_at = Point3D::new(spawn.x, spawn.y + 1, spawn.z);
    let place = |item_type: &str, at| ItemPlacement {
        item_type: item_type.to_string(),
        facet,
        at,
        amount: 1,
        hue: None,
    };
    cfg.items = vec![place("Anvil", anvil_at), place("Boulder", boulder_at)];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let on_ground = |at| {
        ann.ground
            .iter()
            .find(|(item, _)| item.pos == at)
            .map(|(item, _)| item.serial)
    };
    let anvil = on_ground(anvil_at).ok_or("the anvil lies by the player")?;
    let boulder = on_ground(boulder_at).ok_or("the boulder lies by the player")?;
    while maybe_packet(&mut reader).await?.is_some() {}

    // The anvil goes in the backpack, and the status bar weighs it.
    lift_part_and_drop(&mut reader, ver, anvil, 1, ann.serial, (0xFFFF, 0xFFFF)).await?;
    let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
    let details = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::MobileStatus {
                details: Some(d), ..
            } => Some(*d),
            _ => None,
        })
        .ok_or_else(|| format!("the status bar is sent again: {packets:?}"))?;
    assert!(details.weight >= 14 + 200, "{details:?}");
    assert!(details.weight > details.weight_max + 4, "{details:?}");

    // Two steps east: whichever is a step and not a turn costs stamina.
    for sequence in 0..2 {
        send(
            &mut reader,
            &ClientPacket::MoveRequest {
                direction: Direction::East,
                running: false,
                sequence,
                fastwalk_key: 0,
            },
        )
        .await?;
    }
    let packets = drain(&mut reader).await?;
    let stamina = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::UpdateStamina { stam, stam_max, .. } => Some((*stam, *stam_max)),
            _ => None,
        })
        .ok_or_else(|| format!("an overloaded step costs stamina: {packets:?}"))?;
    assert!(stamina.0 < stamina.1, "{stamina:?}");

    // 200 and 400 stones are more than a backpack holds: the boulder goes back to the ground.
    lift_part_and_drop(&mut reader, ver, boulder, 1, ann.serial, (0xFFFF, 0xFFFF)).await?;
    let packets = drain(&mut reader).await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text == CONTAINER_TOO_HEAVY
        )),
        "{packets:?}"
    );
    assert!(
        !packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerItem { item, .. } if item.serial == boulder
        )),
        "{packets:?}"
    );
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}

/// A new character wears a backpack; double-clicking it opens it (`0x24` and `0x3C`), and
/// an item dropped in it, at a spot or on the player, shows up there (`0x25`) and stays.
#[tokio::test]
async fn a_backpack_opens_and_takes_items() -> Result<(), String> {
    let (dir, path) = temp_db("backpack")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![ItemType {
        item_type: "TestDeed".to_string(),
        name: "deed".to_string(),
        graphic: 0x14EF,
        hue: 0,
        weight: 1,
    }];
    let at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    cfg.items = vec![ItemPlacement {
        item_type: "TestDeed".to_string(),
        facet,
        at,
        amount: 1,
        hue: None,
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let pack = ann.backpack.ok_or("a new character wears a backpack")?;
    assert!(ann.worn.contains(&(Layer::Backpack, 0x0E75, 0)));
    let deed = ann
        .ground
        .iter()
        .find(|(item, _)| item.pos == at)
        .map(|(item, _)| item.serial)
        .ok_or("the deed lies at the player's feet")?;
    while maybe_packet(&mut reader).await?.is_some() {}

    let open = ClientPacket::DoubleClick {
        serial: pack,
        paperdoll: false,
    };
    send(&mut reader, &open).await?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::OpenContainer {
            serial: pack,
            gump: 0x3C,
            high_seas: ver.high_seas(),
        }
    );
    let ServerPacket::ContainerContents { items, grid } = reader.read_packet().await? else {
        return Err("no contents after the open backpack".to_string());
    };
    assert_eq!(grid, ver.container_grid_lines());
    let held: Vec<u16> = items.iter().map(|item| item.graphic).collect();
    assert_eq!(
        held,
        [crate::alchemy::MORTAR_GRAPHIC],
        "an alchemist starts with a mortar and pestle"
    );

    // Dropped at a spot in the open backpack, the deed is drawn where it was put.
    lift_and_drop(&mut reader, ver, deed, pack, (60, 80)).await?;
    let shown = ContainedItem {
        serial: deed,
        graphic: 0x14EF,
        amount: 1,
        x: 60,
        y: 80,
        grid_index: 0,
        container: pack,
        hue: 0,
    };
    assert_eq!(next_container_item(&mut reader).await?, shown);

    // Dropped off the gump, it is moved back inside it.
    lift_and_drop(&mut reader, ver, deed, pack, (500, 0)).await?;
    let clamped = next_container_item(&mut reader).await?;
    assert_eq!((clamped.x, clamped.y), (186, 65));

    // Dropped on the player, it goes in the backpack too, and the backpack lists it.
    lift_and_drop(&mut reader, ver, deed, ann.serial, (0, 0)).await?;
    let on_player = next_container_item(&mut reader).await?;
    assert_eq!(on_player.container, pack);
    send(&mut reader, &open).await?;
    assert!(matches!(
        reader.read_packet().await?,
        ServerPacket::OpenContainer { serial, .. } if serial == pack
    ));
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::ContainerContents {
            items: [vec![on_player], items].concat(),
            grid: ver.container_grid_lines(),
        }
    );

    // A deed is no container: it does not open.
    let poke = ClientPacket::DoubleClick {
        serial: deed,
        paperdoll: false,
    };
    send(&mut reader, &poke).await?;
    assert_eq!(maybe_packet(&mut reader).await?, None);
    drop(reader);
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// A character made before backpacks were part of the starting outfit gets one, through
/// the op-log, the next time it logs in; one that has a backpack gets no second one.
#[tokio::test]
async fn an_old_character_gets_a_backpack_at_login() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(256);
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
    let old = state
        .apply_command(GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Old".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a character")?;
    let packs = |state: &ShardState| -> Vec<Serial> {
        state
            .world
            .worn_items(old)
            .unwrap_or_default()
            .into_iter()
            .filter(|worn| worn.layer == Layer::Backpack)
            .map(|worn| worn.serial)
            .collect()
    };
    assert!(packs(&state).is_empty());

    let session = SessionId(9);
    state.sessions.entry(session).or_default().account = Some(7);
    state
        .handle_login_character(session, "Old".to_string(), 0)
        .await;
    let first = packs(&state);
    assert_eq!(first.len(), 1, "one backpack after the login");
    state.handle_disconnect(session).await;
    state.sessions.entry(session).or_default().account = Some(7);
    state
        .handle_login_character(session, "Old".to_string(), 0)
        .await;
    assert_eq!(
        packs(&state),
        first,
        "a second login keeps the same backpack"
    );
    state.run_tick(0.05).await;

    let db = state.db.as_ref().ok_or("a database")?;
    let given: Vec<CommandRecord> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|logged| logged.record)
        .filter(|record| matches!(record.command, GameCommand::GiveWornItem { .. }))
        .collect();
    assert_eq!(
        given,
        [CommandRecord {
            command: GameCommand::GiveWornItem {
                mobile: old,
                layer: Layer::Backpack,
                graphic: 0x0E75,
                hue: 0,
            },
            result: Ok(()),
        }]
    );
    Ok(())
}
