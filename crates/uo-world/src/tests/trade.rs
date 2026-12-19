//! Secure trades, parties, banks and vendors.

use super::*;

/// RFC-0030 §1: gold dropped on another player opens a secure trade; what each puts in
/// its box shows in both windows, clears both accept boxes, and changes hands only once
/// both accepted. A cancelled trade leaves an offer in its owner's backpack.
#[tokio::test]
async fn two_players_swap_gold_through_a_secure_trade() -> Result<(), String> {
    let (dir, path) = temp_db("trade")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![gold_coin()];
    let pile = |x, amount| ItemPlacement {
        item_type: GOLD.to_string(),
        facet,
        at: Point3D::new(x, spawn.y, spawn.z),
        amount,
        hue: None,
    };
    cfg.items = vec![pile(spawn.x + 1, 30), pile(spawn.x - 1, 20)];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    // Bob first: a client learns its own backpack before anyone else is in view.
    let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
    let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let pile_at = |entry: &Entry, x| {
        entry
            .ground
            .iter()
            .find(|(item, _)| item.pos.x == x)
            .map(|(item, _)| item.serial)
            .ok_or("a pile lies beside the spawn")
    };
    let thirty = pile_at(&ann_entry, spawn.x + 1)?;
    let twenty = pile_at(&bob_entry, spawn.x - 1)?;
    let bob_pack = bob_entry
        .backpack
        .ok_or_else(|| format!("Bob wears a backpack: {:?}", bob_entry.worn))?;
    while maybe_packet(&mut ann).await?.is_some() {}
    while maybe_packet(&mut bob).await?.is_some() {}

    // Ann drops her thirty coins on Bob: a trade opens for both, with her offer in it.
    lift_part_and_drop(&mut ann, ver, thirty, 30, bob_entry.serial, (30, 30)).await?;
    let packets = drain_through(&mut ann, |p| matches!(p, ServerPacket::DropAck)).await?;
    let (ann_box, bob_box) =
        trade_boxes(&packets).ok_or_else(|| format!("Ann's window opens: {packets:?}"))?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerItem { item, .. }
                if item.serial == thirty && item.container == ann_box && item.amount == 30
        )),
        "the gold lies in Ann's box: {packets:?}"
    );
    let packets = drain_through(
        &mut bob,
        |p| matches!(p, ServerPacket::ContainerItem { item, .. } if item.serial == thirty),
    )
    .await?;
    assert_eq!(
        trade_boxes(&packets),
        Some((bob_box, ann_box)),
        "{packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::TradeOpen { partner, name, .. }
                if *partner == ann_entry.serial && name == "Ann"
        )),
        "{packets:?}"
    );

    // Bob cannot take Ann's gold out of her box.
    lift_part_and_drop(&mut bob, ver, thirty, 30, bob_pack, (50, 50)).await?;
    let packets = drain_through(&mut bob, |p| matches!(p, ServerPacket::LiftReject { .. })).await?;
    assert_eq!(lift_rejects(&packets), vec![LiftRejectReason::NotYours]);

    // Ann accepts; Bob's offer clears her box before he accepts too.
    let accept = |container, yes| ClientPacket::SecureTrade {
        container,
        action: TradeAction::Accept(yes),
    };
    send(&mut ann, &accept(ann_box, true)).await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(
            p,
            ServerPacket::TradeChecks {
                mine: false,
                theirs: true,
                ..
            }
        )
    })
    .await?;
    assert!(!packets.is_empty());
    lift_part_and_drop(&mut bob, ver, twenty, 20, bob_box, (10, 10)).await?;
    let packets = drain_through(&mut ann, |p| {
        matches!(
            p,
            ServerPacket::TradeChecks {
                mine: false,
                theirs: false,
                ..
            }
        )
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerItem { item, .. }
                if item.serial == twenty && item.container == bob_box && item.amount == 20
        )),
        "Ann sees Bob's offer in his box: {packets:?}"
    );
    while maybe_packet(&mut bob).await?.is_some() {}
    send(&mut ann, &accept(ann_box, true)).await?;
    send(&mut bob, &accept(bob_box, true)).await?;
    let packets = drain_through(
        &mut ann,
        |p| matches!(p, ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 20),
    )
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::TradeClose { container } if *container == ann_box)),
        "the window closes: {packets:?}"
    );
    let packets = drain_through(
        &mut bob,
        |p| matches!(p, ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 30),
    )
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == ann_box)),
        "{packets:?}"
    );

    // A second trade, cancelled: Bob's thirty coins stay in his backpack.
    lift_part_and_drop(&mut bob, ver, thirty, 30, ann_entry.serial, (0, 0)).await?;
    let packets = drain_through(&mut bob, |p| matches!(p, ServerPacket::DropAck)).await?;
    let (bob_box, _) = trade_boxes(&packets).ok_or_else(|| format!("{packets:?}"))?;
    send(
        &mut bob,
        &ClientPacket::DoubleClick {
            serial: bob_pack,
            paperdoll: false,
        },
    )
    .await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(p, ServerPacket::ContainerContents { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerContents { items, .. }
                if items.iter().all(|item| item.serial != thirty)
        )),
        "an offer is not shown in the backpack: {packets:?}"
    );
    send(
        &mut bob,
        &ClientPacket::SecureTrade {
            container: bob_box,
            action: TradeAction::Cancel,
        },
    )
    .await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(p, ServerPacket::ContainerItem { item, .. }
            if item.serial == thirty && item.container == bob_pack)
    })
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::TradeClose { container } if *container == bob_box)),
        "{packets:?}"
    );
    drain_through(
        &mut ann,
        |p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == bob_box),
    )
    .await?;
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}

/// RFC-0030 §3: a player invites another with the party gump's target cursor; the invited
/// one accepts, both get the member list and each other's real hits, talk on the party
/// line, and the party disbands when one of the two leaves.
#[tokio::test]
async fn two_players_form_a_party_talk_and_disband() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
    let (ann_serial, bob_serial) = (ann_entry.serial, bob_entry.serial);
    while maybe_packet(&mut ann).await?.is_some() {}
    while maybe_packet(&mut bob).await?.is_some() {}

    // Ann asks to add a member and picks Bob; Bob is invited.
    send(&mut ann, &ClientPacket::Party(PartyRequest::Add)).await?;
    let packets =
        drain_through(&mut ann, |p| matches!(p, ServerPacket::TargetCursor { .. })).await?;
    assert!(said(&packets, "Who would you like to add to your party?"));
    let cursor = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        })
        .ok_or("a target cursor")?;
    send(
        &mut ann,
        &ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor,
            flags: 0,
            serial: bob_serial,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        },
    )
    .await?;
    let packets = drain_through(&mut ann, |p| {
        matches!(p, ServerPacket::UnicodeMessage { text, .. }
            if text == "You have invited them to join the party.")
    })
    .await?;
    assert!(!packets.is_empty());
    let packets = drain_through(
        &mut bob,
        |p| matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("/accept")),
    )
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::PartyInvite { leader } if *leader == ann_serial)),
        "{packets:?}"
    );

    // Bob accepts: both learn the list, Ann first, and each other's real hits.
    send(
        &mut bob,
        &ClientPacket::Party(PartyRequest::Accept(ann_serial)),
    )
    .await?;
    let members = vec![ann_serial, bob_serial];
    for (client, other) in [(&mut ann, bob_serial), (&mut bob, ann_serial)] {
        let packets = drain_through(client, |p| {
            matches!(p, ServerPacket::MobileStatus { serial, details: None, .. }
                if *serial == other)
        })
        .await?;
        assert!(
            packets
                .iter()
                .any(|p| matches!(p, ServerPacket::PartyMembers { members: m } if *m == members)),
            "{packets:?}"
        );
        assert!(
            packets.iter().any(|p| matches!(p,
                ServerPacket::MobileStatus { serial, hits, hits_max, .. }
                    if *serial == other && *hits == *hits_max && *hits_max > 25)),
            "a party member's bar shows real hits: {packets:?}"
        );
    }

    // Ann speaks on the party line; Bob hears it.
    send(
        &mut ann,
        &ClientPacket::Party(PartyRequest::Say("  to the dungeon  ".to_string())),
    )
    .await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(p, ServerPacket::PartyText { from, text, private: false }
            if *from == ann_serial && text == "to the dungeon")
    })
    .await?;
    assert!(!packets.is_empty());

    // Bob leaves: a party of one disbands.
    send(
        &mut bob,
        &ClientPacket::Party(PartyRequest::Remove(bob_serial)),
    )
    .await?;
    let packets = drain_through(
        &mut ann,
        |p| matches!(p, ServerPacket::PartyRemoved { members, .. } if members.is_empty()),
    )
    .await?;
    assert!(
        said(&packets, "The last person has left the party..."),
        "{packets:?}"
    );
    send(
        &mut ann,
        &ClientPacket::Party(PartyRequest::Say("anyone?".to_string())),
    )
    .await?;
    let packets = drain_through(&mut ann, |p| {
        matches!(p, ServerPacket::UnicodeMessage { text, .. } if text == "You are not in a party.")
    })
    .await?;
    assert!(!packets.is_empty());
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_banker_keeps_the_gold_of_a_player_in_its_bank_box() -> Result<(), String> {
    let (dir, path) = temp_db("bank")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![gold_coin()];
    let gold_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    cfg.items = vec![ItemPlacement {
        item_type: GOLD.to_string(),
        facet,
        at: gold_at,
        amount: 30,
        hue: None,
    }];
    cfg.npcs = vec![NpcSpawn {
        name: "Ada the banker".to_string(),
        role: Some(NpcRole::Banker),
        body: 0x0191,
        hue: 0x83EA,
        facet,
        home: Point3D::new(spawn.x - 2, spawn.y, spawn.z),
        range: 0,
        outfit: default_outfit(0x0191),
        sells: Vec::new(),
        buys: Vec::new(),
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let (banker, banker_worn) = ann
        .others
        .first()
        .cloned()
        .ok_or("the banker stands by the spawn")?;
    assert!(
        banker_worn
            .iter()
            .any(|&(layer, _, _)| layer == Layer::Shirt),
        "the banker wears its clothes: {banker_worn:?}"
    );
    let pile = ann
        .ground
        .iter()
        .find(|(item, _)| item.pos == gold_at)
        .map(|(item, _)| item.serial)
        .ok_or("the gold lies at the player's feet")?;
    while maybe_packet(&mut reader).await?.is_some() {}

    send(&mut reader, &ClientPacket::AttackRequest { serial: banker }).await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::ChangeCombatant { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ChangeCombatant { combatant } if *combatant == Serial::ZERO
        )),
        "a banker cannot be attacked: {packets:?}"
    );

    say(&mut reader, "Bank, please").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::OpenContainer { .. })
    })
    .await?;
    let bank = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::WornItem { serial, layer, .. } if *layer == Layer::Bank => Some(*serial),
            _ => None,
        })
        .ok_or_else(|| format!("the bank box is shown to its owner: {packets:?}"))?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::OpenContainer { serial, gump, .. } if *serial == bank && *gump == 0x4A
        )),
        "{packets:?}"
    );

    lift_part_and_drop(&mut reader, ver, pile, 30, bank, (0xFFFF, 0xFFFF)).await?;
    let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerItem { item, .. } if item.container == bank && item.amount == 30
        )),
        "the gold goes in the bank box: {packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 0
        )),
        "gold in the bank is not carried: {packets:?}"
    );

    say(&mut reader, "balance").await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == banker),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { serial, text, .. }
                if *serial == banker && text == "Thy current bank balance is 30 gold."
        )),
        "{packets:?}"
    );

    // 14 steps east take the player more than 12 tiles from the banker.
    for sequence in 0..15 {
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
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == bank),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::RemoveEntity { serial } if *serial == bank
        )),
        "the bank box closes: {packets:?}"
    );
    let mut lift = vec![0x07u8];
    lift.extend_from_slice(&pile.raw().to_be_bytes());
    lift.extend_from_slice(&30u16.to_be_bytes());
    reader
        .stream
        .write_all(&lift)
        .await
        .map_err(|e| e.to_string())?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::LiftReject { .. })
    })
    .await?;
    assert!(!lift_rejects(&packets).is_empty(), "{packets:?}");
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}

/// A vendor shows its wares on "buy", sells what it has for the gold in the backpack, cuts
/// an order to its stock, and refuses an order the player cannot pay for or carry.
#[tokio::test]
async fn a_vendor_sells_its_stock_for_gold_from_the_backpack() -> Result<(), String> {
    let (dir, path) = temp_db("vendor")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    let item_type = |item_type: &str, name: &str, graphic, weight| ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight,
    };
    cfg.item_types = vec![
        gold_coin(),
        item_type("Torch", "torch", 0x0F6B, 1),
        item_type("Boulder", "boulder", 0x1363, 400),
    ];
    let gold_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    cfg.items = vec![ItemPlacement {
        item_type: GOLD.to_string(),
        facet,
        at: gold_at,
        amount: 30,
        hue: None,
    }];
    let ware = |item_type: &str, price, stock| Ware {
        item_type: item_type.to_string(),
        price,
        stock,
    };
    cfg.npcs = vec![NpcSpawn {
        name: "Bram the provisioner".to_string(),
        role: Some(NpcRole::Vendor),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: Point3D::new(spawn.x - 2, spawn.y, spawn.z),
        range: 0,
        outfit: default_outfit(0x0190),
        sells: vec![ware("Torch", 8, 3), ware("Boulder", 1, 5)],
        buys: vec![Purchase {
            item_type: "Torch".to_string(),
            price: 4,
        }],
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let (vendor, _) = ann
        .others
        .first()
        .cloned()
        .ok_or("the vendor stands by the spawn")?;
    let pack = ann.backpack.ok_or("a new character wears a backpack")?;
    let pile = ann
        .ground
        .iter()
        .find(|(item, _)| item.pos == gold_at)
        .map(|(item, _)| item.serial)
        .ok_or("the gold lies at the player's feet")?;
    while maybe_packet(&mut reader).await?.is_some() {}

    say(&mut reader, "I'd like to buy").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::OpenContainer { .. })
    })
    .await?;
    let shop_layers: Vec<(Layer, Serial)> = packets
        .iter()
        .filter_map(|p| match p {
            ServerPacket::WornItem {
                serial,
                layer,
                mobile,
                ..
            } if *mobile == vendor => Some((*layer, *serial)),
            _ => None,
        })
        .collect();
    assert_eq!(
        shop_layers.iter().map(|&(l, _)| l).collect::<Vec<_>>(),
        [Layer::ShopBuy, Layer::ShopResale, Layer::ShopSell],
        "ClassicUO needs all three shop containers: {packets:?}"
    );
    let shop = shop_layers[0].1;
    let shown: Vec<ContainedItem> = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::ContainerContents { items, .. } => Some(items.clone()),
            _ => None,
        })
        .ok_or_else(|| format!("the wares are shown: {packets:?}"))?;
    assert_eq!(
        shown
            .iter()
            .map(|i| (i.graphic, i.amount, i.container))
            .collect::<Vec<_>>(),
        [(0x1363, 5, shop), (0x0F6B, 3, shop)],
        "the last ware first, with its stock"
    );
    let (torches, boulders) = (shown[1].serial, shown[0].serial);
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::VendorBuyList { container, wares }
                if *container == shop
                    && wares.iter().map(|w| (w.price, w.name.as_str())).eq([(8, "torch"), (1, "boulder")])
        )),
        "{packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::OpenContainer { serial, gump, .. } if *serial == vendor && *gump == 0x30
        )),
        "{packets:?}"
    );

    order(&mut reader, vendor, &[(torches, 2)]).await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text.contains("canst not afford")
        )),
        "no gold, no torches: {packets:?}"
    );
    assert!(
        !packets
            .iter()
            .any(|p| matches!(p, ServerPacket::EndVendorBuy { .. }))
    );

    lift_part_and_drop(&mut reader, ver, pile, 30, ann.serial, (0xFFFF, 0xFFFF)).await?;
    drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
    order(&mut reader, vendor, &[(torches, 5)]).await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::EndVendorBuy { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. }
                if text == "The total of thy purchase is 24 gold. My thanks for the patronage."
        )),
        "five torches asked, the three it has sold: {packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 6
        )),
        "{packets:?}"
    );
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::EndVendorBuy { vendor: v } if *v == vendor))
    );

    send(
        &mut reader,
        &ClientPacket::DoubleClick {
            serial: pack,
            paperdoll: false,
        },
    )
    .await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::ContainerContents { .. })
    })
    .await?;
    let inside: Vec<(u16, u16)> = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::ContainerContents { items, .. } => {
                Some(items.iter().map(|i| (i.graphic, i.amount)).collect())
            }
            _ => None,
        })
        .ok_or_else(|| format!("the backpack opens: {packets:?}"))?;
    assert_eq!(
        inside.iter().filter(|&&(g, _)| g == 0x0F6B).count(),
        3,
        "{inside:?}"
    );
    assert!(inside.contains(&(0x0EED, 6)), "{inside:?}");

    say(&mut reader, "buy").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::OpenContainer { .. })
    })
    .await?;
    let shown = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::ContainerContents { items, .. } => {
                Some(items.iter().map(|i| i.serial).collect::<Vec<_>>())
            }
            _ => None,
        })
        .ok_or_else(|| format!("{packets:?}"))?;
    assert_eq!(shown, [boulders], "the torches are sold out");

    order(&mut reader, vendor, &[(boulders, 2)]).await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text == "Thy backpack cannot hold all that."
        )),
        "800 stones do not fit a backpack: {packets:?}"
    );

    // RFC-0026 §6: Bram buys torches back at 4 gold each.
    say(&mut reader, "sell").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::VendorSellList { .. })
    })
    .await?;
    let offers = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::VendorSellList { vendor: v, offers } if *v == vendor => {
                Some(offers.clone())
            }
            _ => None,
        })
        .ok_or_else(|| format!("the sell gump opens: {packets:?}"))?;
    assert_eq!(
        offers
            .iter()
            .map(|o| (o.graphic, o.amount, o.price, o.name.as_str()))
            .collect::<Vec<_>>(),
        [(0x0F6B, 1, 4, "torch"); 3],
        "the three torches, and not the gold: {offers:?}"
    );
    let left = offers[2].serial;
    sell(
        &mut reader,
        vendor,
        &[
            (offers[0].serial, 1),
            (offers[0].serial, 1),
            (offers[1].serial, 9),
            (pile, 6),
        ],
    )
    .await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. }
                if text == "Thank you! I bought 2 items. Here is your 8 gold."
        )),
        "each torch once, one unit each, and never the gold: {packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 14
        )),
        "{packets:?}"
    );
    say(&mut reader, "sell").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::VendorSellList { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::VendorSellList { offers, .. }
                if offers.len() == 1 && offers[0].serial == left
        )),
        "one torch is left: {packets:?}"
    );
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}
