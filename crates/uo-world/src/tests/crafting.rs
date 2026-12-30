//! Gathering and crafting.

use super::*;

/// Basic parity front 15 (RFC-0028 §1–2): a new miner and lumberjack finds a pickaxe and
/// a hatchet in its pack. The pickaxe asks where to dig (`0x6C`, ground allowed); grass is
/// refused, a cave floor within two tiles starts a swing, and when the work is done the
/// Mining check either fails or puts iron ore in the backpack through a logged `Gather`.
/// The hatchet works only from the hands, on a tree.
#[tokio::test]
async fn a_miner_digs_ore_and_a_lumberjack_chops_logs_into_the_backpack() -> Result<(), String> {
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
    let mut request = creation("Digger");
    request.skills = vec![
        (classic(crate::harvest::MINING), 50),
        (classic(crate::harvest::LUMBERJACKING), 50),
        (2, 0),
        (3, 0),
    ];
    state.handle_create_character(session, request).await;
    let digger = *state
        .session_to_serial
        .get(&session)
        .ok_or("the digger is in the world")?;
    let pack = state.worn_backpack(digger).ok_or("a backpack")?;
    let find = |state: &ShardState, graphic: u16| {
        state
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .find(|&item| state.world.item_graphic(item) == Ok(graphic))
    };
    let pickaxe = find(&state, 0x0E86).ok_or("a miner starts with a pickaxe")?;
    let hatchet = find(&state, 0x0F44).ok_or("a lumberjack starts with a hatchet")?;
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
    let said = |packets: &[ServerPacket]| -> Vec<String> {
        packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let cursor_of = |packets: &[ServerPacket]| {
        packets.iter().find_map(|packet| match packet {
            ServerPacket::TargetCursor {
                ground,
                cursor,
                flags,
            } => Some((*ground, *cursor, *flags)),
            _ => None,
        })
    };
    let me = state
        .world
        .mobile_snapshot(digger)
        .map_err(|e| e.to_string())?;
    let spot = |cursor: u32, dx: u16, graphic: u16| ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_GROUND,
        cursor,
        flags: 0,
        serial: Serial::ZERO,
        x: me.pos.x + dx,
        y: me.pos.y,
        z: me.pos.z,
        graphic,
    };
    sent(&mut rx);

    // Grass gives no ore; a cave floor three tiles off is too far.
    state.handle_double_click(session, pickaxe, false).await;
    let packets = sent(&mut rx);
    let (ground, cursor, flags) = cursor_of(&packets).ok_or("a target cursor")?;
    assert_eq!((ground, flags), (true, uo_protocol::TargetFlags::Neutral));
    assert!(said(&packets).contains(&"Onde você quer cavar?".to_string()));
    state
        .handle_target_response(session, spot(cursor, 1, 0x0004))
        .await;
    assert!(said(&sent(&mut rx)).contains(&"Não dá para minerar aí.".to_string()));
    state.handle_double_click(session, pickaxe, false).await;
    let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a second cursor")?;
    state
        .handle_target_response(session, spot(cursor, 3, 0x053B))
        .await;
    assert!(said(&sent(&mut rx)).contains(&"Isso está longe demais.".to_string()));
    assert!(state.harvesting.is_idle());

    // A cave floor next to the miner: each swing either fails or gives one ore.
    let mut ore = None;
    for _ in 0..30 {
        state.handle_double_click(session, pickaxe, false).await;
        let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a digging cursor")?;
        state
            .handle_target_response(session, spot(cursor, 1, 0x053B))
            .await;
        assert!(!state.harvesting.is_idle(), "the swing started");
        for _ in 0..=crate::harvest::HARVEST_DELAY_TICKS {
            state.run_tick(0.05).await;
        }
        assert!(state.harvesting.is_idle(), "the swing is done");
        let text = said(&sent(&mut rx));
        ore = find(&state, crate::harvest::MINING_DEFINITION.graphic);
        if ore.is_some() {
            assert!(text.contains(&crate::harvest::MINING_DEFINITION.success.to_string()));
            break;
        }
        assert!(text.contains(&crate::harvest::MINING_DEFINITION.fail.to_string()));
    }
    let ore = ore.ok_or("thirty swings at 50.0 Mining dig some ore")?;
    assert_eq!(state.world.amount_of(ore), Ok(1));
    let db = state.db.as_ref().ok_or("a database")?;
    let gathered: Vec<GameCommand> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|logged| logged.record.command)
        .filter(|command| matches!(command, GameCommand::Economy(EconomyCmd::Gather { .. })))
        .collect();
    assert_eq!(
        gathered,
        [GameCommand::Economy(EconomyCmd::Gather {
            mobile: digger,
            item_type: "IronOre".to_string(),
            amount: 1,
            into: pack,
            joins: None,
            at: match gathered.first() {
                Some(GameCommand::Economy(EconomyCmd::Gather { at, .. })) => *at,
                _ => Point3D::new(0, 0, 0),
            },
        })]
    );

    // The hatchet chops only from the hands, and only trees.
    state.handle_double_click(session, hatchet, false).await;
    let packets = sent(&mut rx);
    assert!(cursor_of(&packets).is_none());
    assert!(said(&packets).contains(&crate::harvest::AXE_NOT_EQUIPPED.to_string()));
    state
        .apply_command(GameCommand::LiftItem {
            mobile: digger,
            item: hatchet,
            amount: None,
        })
        .map_err(|e| format!("{e:?}"))?;
    state
        .apply_command(GameCommand::EquipItem {
            mobile: digger,
            item: hatchet,
            wearer: digger,
            layer: Layer::TwoHanded,
        })
        .map_err(|e| format!("{e:?}"))?;
    state.handle_double_click(session, hatchet, false).await;
    let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a chopping cursor")?;
    state
        .handle_target_response(session, spot(cursor, 1, 0x053B))
        .await;
    assert!(said(&sent(&mut rx)).contains(&"Não dá para usar um machado nisso.".to_string()));
    let mut logs = None;
    for _ in 0..30 {
        state.handle_double_click(session, hatchet, false).await;
        let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a chopping cursor")?;
        state
            .handle_target_response(session, spot(cursor, 1, 0x0CCA))
            .await;
        for _ in 0..=crate::harvest::HARVEST_DELAY_TICKS {
            state.run_tick(0.05).await;
        }
        logs = find(&state, crate::harvest::LUMBERJACKING_DEFINITION.graphic);
        if logs.is_some() {
            break;
        }
    }
    let logs = logs.ok_or("thirty swings at 50.0 Lumberjacking chop some logs")?;
    assert_eq!(state.world.amount_of(logs), Ok(10));
    Ok(())
}

/// A carpenter's saw opens the craft menu (`0xDD`); picking a category shows its items,
/// and picking one it has the skill and the logs for uses the logs up after the craft's
/// time and puts the item in the backpack through a logged `Craft`, then shows the menu
/// again with what happened. Make last repeats it; too little skill or wood only says so.
#[tokio::test]
async fn a_carpenter_makes_a_stool_from_logs_through_the_craft_menu() -> Result<(), String> {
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
    let mut request = creation("Jo");
    request.skills = vec![
        (classic(crate::crafting::CARPENTRY), 50),
        (1, 50),
        (2, 0),
        (3, 0),
    ];
    state.handle_create_character(session, request).await;
    let jo = *state
        .session_to_serial
        .get(&session)
        .ok_or("the carpenter is in the world")?;
    let pack = state.worn_backpack(jo).ok_or("a backpack")?;
    let find = |state: &ShardState, graphic: u16| {
        state
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .find(|&item| state.world.item_graphic(item) == Ok(graphic))
    };
    let saw = find(&state, 0x1034).ok_or("a carpenter starts with a saw")?;
    assert!(state.ensure_builtin_type("Log"));
    let logs = state
        .apply_command(GameCommand::Economy(EconomyCmd::Gather {
            mobile: jo,
            item_type: "Log".to_string(),
            amount: 20,
            into: pack,
            joins: None,
            at: Point3D::new(60, 80, 0),
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a log pile")?;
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
    let menu_of = |packets: &[ServerPacket]| {
        packets.iter().find_map(|packet| match packet {
            ServerPacket::CompressedGump {
                serial,
                gump_id: crate::crafting::CRAFT_GUMP,
                layout,
                ..
            } if *serial == jo => Some(layout.clone()),
            _ => None,
        })
    };
    let press = |button: u32| ClientPacket::GumpResponse {
        serial: jo,
        gump_id: crate::crafting::CRAFT_GUMP,
        button,
        switches: Vec::new(),
        texts: Vec::new(),
    };
    let notice = |cliloc: u32| format!("{{ xmfhtmlgumpcolor 170 295 350 40 {cliloc} 0 0 32767 }}");
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    sent(&mut rx);

    // The saw opens the menu on its first category; furniture lists the stool second.
    state.handle_double_click(session, saw, false).await;
    let layout = menu_of(&sent(&mut rx)).ok_or("the craft menu")?;
    assert!(layout.contains("1027857"), "barrel staves, under Other");
    state.handle_packet(session, version, press(8)).await;
    let layout = menu_of(&sent(&mut rx)).ok_or("the furniture")?;
    assert!(layout.contains("{ xmfhtmlgumpcolor 255 83 220 18 1022602 0 0 32767 }"));

    // A stool (11.0 to 36.0) is sure at 50.0 Carpentry: nine logs make one.
    state.handle_packet(session, version, press(9)).await;
    assert!(
        menu_of(&sent(&mut rx)).is_none(),
        "the menu waits for the craft"
    );
    assert!(!state.crafting.is_idle());
    for _ in 0..=crate::crafting::CRAFT_DELAY_TICKS {
        state.run_tick(0.05).await;
    }
    let layout = menu_of(&sent(&mut rx)).ok_or("the menu again")?;
    assert!(layout.contains(&notice(1_044_154)), "you create the item");
    let stool = find(&state, 0x0A2A).ok_or("a stool in the pack")?;
    assert_eq!(state.world.amount_of(logs), Ok(11));

    // A large table needs 84.2; make last makes a second stool; then the wood runs short.
    state.handle_packet(session, version, press(58)).await;
    let layout = menu_of(&sent(&mut rx)).ok_or("the menu with a notice")?;
    assert!(layout.contains(&notice(1_044_153)), "not the skill");
    state.handle_packet(session, version, press(21)).await;
    for _ in 0..=crate::crafting::CRAFT_DELAY_TICKS {
        state.run_tick(0.05).await;
    }
    let layout = menu_of(&sent(&mut rx)).ok_or("the menu after the second stool")?;
    assert!(layout.contains(&notice(1_044_154)));
    assert_eq!(state.world.amount_of(logs), Ok(2));
    state.handle_packet(session, version, press(21)).await;
    let layout = menu_of(&sent(&mut rx)).ok_or("the menu with no wood")?;
    assert!(layout.contains(&notice(1_044_351)), "not the wood");

    // Exit closes the menu; an answer to it then makes nothing.
    state.handle_packet(session, version, press(0)).await;
    state.handle_packet(session, version, press(21)).await;
    assert!(state.crafting.is_idle());
    assert!(menu_of(&sent(&mut rx)).is_none());

    let db = state.db.as_ref().ok_or("a database")?;
    let crafts: Vec<GameCommand> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|logged| logged.record.command)
        .filter(|command| matches!(command, GameCommand::Economy(EconomyCmd::Craft { .. })))
        .collect();
    assert_eq!(crafts.len(), 2, "two stools, two logged crafts");
    assert!(matches!(
        &crafts[0],
        GameCommand::Economy(EconomyCmd::Craft { mobile, used, made: Some(made) })
            if *mobile == jo && used.len() == 1 && used[0].amount == 9
                && made.item_type == "Stool" && made.into == pack
    ));
    assert!(state.world.contains(stool));
    Ok(())
}

/// Basic parity front 15, RFC-0028 §5: a smith's hammer opens the blacksmithy menu only by an
/// anvil and a forge; a dagger, sure at 50.0 Blacksmithy, uses three ingots after the craft's
/// time and lands in the backpack through a logged `Craft`.
#[tokio::test]
async fn a_smith_makes_a_dagger_from_ingots_at_an_anvil_and_a_forge() -> Result<(), String> {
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
    let mut request = creation("Jo");
    request.skills = vec![
        (classic(crate::blacksmithy::BLACKSMITH), 50),
        (1, 50),
        (2, 0),
        (3, 0),
    ];
    state.handle_create_character(session, request).await;
    let jo = *state
        .session_to_serial
        .get(&session)
        .ok_or("the smith is in the world")?;
    let pack = state.worn_backpack(jo).ok_or("a backpack")?;
    let me = state.world.mobile_snapshot(jo).map_err(|e| e.to_string())?;
    let find = |state: &ShardState, graphic: u16| {
        state
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .find(|&item| state.world.item_graphic(item) == Ok(graphic))
    };
    let hammer =
        find(&state, crate::blacksmithy::HAMMER_GRAPHIC).ok_or("a smith starts with a hammer")?;
    assert!(state.ensure_builtin_type(crate::smelting::INGOT));
    let ingots = state
        .apply_command(GameCommand::Economy(EconomyCmd::Gather {
            mobile: jo,
            item_type: crate::smelting::INGOT.to_string(),
            amount: 5,
            into: pack,
            joins: None,
            at: Point3D::new(60, 80, 0),
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ingots")?;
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
    let said = |packets: &[ServerPacket]| -> Vec<String> {
        packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let menu_of = |packets: &[ServerPacket]| {
        packets.iter().find_map(|packet| match packet {
            ServerPacket::CompressedGump {
                serial,
                gump_id: crate::crafting::CRAFT_GUMP,
                layout,
                ..
            } if *serial == jo => Some(layout.clone()),
            _ => None,
        })
    };
    let press = |button: u32| ClientPacket::GumpResponse {
        serial: jo,
        gump_id: crate::crafting::CRAFT_GUMP,
        button,
        switches: Vec::new(),
        texts: Vec::new(),
    };
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    sent(&mut rx);

    // Away from an anvil and a forge the hammer only says so.
    state.handle_double_click(session, hammer, false).await;
    let packets = sent(&mut rx);
    assert!(menu_of(&packets).is_none());
    assert!(said(&packets).contains(&crate::blacksmithy::NOT_NEAR.to_string()));

    for (item_type, graphic, dx) in [("Anvil", 0x0FAF, 1), ("Forge", 0x0FB1, 2)] {
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: item_type.to_string(),
                name: item_type.to_lowercase(),
                graphic,
                hue: 0,
                weight: 255,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::SpawnItem {
                item_type: item_type.to_string(),
                facet: me.facet,
                at: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?;
    }

    // By them it opens on ringmail; bladed is the sixth category, the dagger its third.
    state.handle_double_click(session, hammer, false).await;
    let layout = menu_of(&sent(&mut rx)).ok_or("the blacksmithy menu")?;
    assert!(layout.contains("1044002"), "the blacksmithy title");
    state.handle_packet(session, version, press(36)).await;
    let layout = menu_of(&sent(&mut rx)).ok_or("the bladed weapons")?;
    assert!(layout.contains("1023921"), "the dagger");
    state.handle_packet(session, version, press(16)).await;
    for _ in 0..=crate::crafting::CRAFT_DELAY_TICKS {
        state.run_tick(0.05).await;
    }
    let layout = menu_of(&sent(&mut rx)).ok_or("the menu again")?;
    assert!(layout.contains("1044154"), "you create the item");
    let dagger = find(&state, 0x0F52).ok_or("a dagger in the pack")?;
    assert!(crate::weapons::weapon_of(0x0F52).is_some());
    assert_eq!(state.world.amount_of(ingots), Ok(2));

    let db = state.db.as_ref().ok_or("a database")?;
    let crafts: Vec<GameCommand> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|logged| logged.record.command)
        .filter(|command| matches!(command, GameCommand::Economy(EconomyCmd::Craft { .. })))
        .collect();
    assert!(matches!(
        crafts.as_slice(),
        [GameCommand::Economy(EconomyCmd::Craft { mobile, used, made: Some(made) })]
            if *mobile == jo && used.len() == 1 && used[0].amount == 3
                && made.item_type == "Dagger"
    ));
    assert!(state.world.contains(dagger));
    Ok(())
}

/// Basic parity front 15, RFC-0028 §4: ore double-clicked asks for a forge; a forge out of
/// reach only says so; at a forge in reach a sure Mining check turns each large ore into two
/// ingots in the backpack through a logged `Craft`.
#[tokio::test]
async fn a_miner_smelts_ore_into_ingots_at_a_forge() -> Result<(), String> {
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
    let mut request = creation("Jo");
    request.skills = vec![
        (classic(crate::harvest::MINING), 50),
        (1, 50),
        (2, 0),
        (3, 0),
    ];
    state.handle_create_character(session, request).await;
    let jo = *state
        .session_to_serial
        .get(&session)
        .ok_or("the miner is in the world")?;
    let mut skills = state.world.skills_of(jo).map_err(|e| e.to_string())?;
    skills.set_base(crate::harvest::MINING, 800);
    skills.set_base(crate::smelting::SMELTING, 800);
    state
        .world
        .set_skills(jo, skills)
        .map_err(|e| e.to_string())?;
    let pack = state.worn_backpack(jo).ok_or("a backpack")?;
    let me = state.world.mobile_snapshot(jo).map_err(|e| e.to_string())?;
    assert!(state.ensure_builtin_type("IronOre"));
    let ore = state
        .apply_command(GameCommand::Economy(EconomyCmd::Gather {
            mobile: jo,
            item_type: "IronOre".to_string(),
            amount: 5,
            into: pack,
            joins: None,
            at: Point3D::new(60, 80, 0),
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("an ore pile")?;
    state
        .apply_command(GameCommand::DefineItemType {
            item_type: "Forge".to_string(),
            name: "forge".to_string(),
            graphic: 0x0FB1,
            hue: 0,
            weight: 255,
        })
        .map_err(|e| format!("{e:?}"))?;
    let forge_at = |dx: u16| Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z);
    let forge = |state: &mut ShardState, dx: u16| {
        state
            .apply_command(GameCommand::SpawnItem {
                item_type: "Forge".to_string(),
                facet: me.facet,
                at: forge_at(dx),
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| "a forge".to_string())
    };
    let far = forge(&mut state, 3)?;
    let near = forge(&mut state, 2)?;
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
    let said = |packets: &[ServerPacket]| -> Vec<String> {
        packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let cursor_of = |packets: &[ServerPacket]| {
        packets.iter().find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        })
    };
    let pick = |cursor: u32, serial: Serial| ClientPacket::TargetResponse {
        cursor_type: 0,
        cursor,
        flags: 0,
        serial,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };
    sent(&mut rx);

    // A forge three tiles off is too far, and the ore stays.
    state.handle_double_click(session, ore, false).await;
    let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(session, pick(cursor, far))
        .await;
    assert!(said(&sent(&mut rx)).contains(&"Isso está longe demais.".to_string()));
    assert_eq!(state.world.amount_of(ore), Ok(5));

    // At 80.0 Mining iron never fails: five large ore make ten ingots.
    state.handle_double_click(session, ore, false).await;
    let cursor = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(session, pick(cursor, near))
        .await;
    let packets = sent(&mut rx);
    assert!(
        said(&packets)
            .iter()
            .any(|text| text.starts_with("Você funde o minério"))
    );
    assert!(!state.world.contains(ore));
    let ingots = state
        .world
        .items_in_container(pack)
        .unwrap_or_default()
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(crate::smelting::INGOT_GRAPHIC))
        .ok_or("ingots in the pack")?;
    assert_eq!(state.world.amount_of(ingots), Ok(10));

    state.run_tick(0.05).await;
    let db = state.db.as_ref().ok_or("a database")?;
    let crafts: Vec<GameCommand> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|logged| logged.record.command)
        .filter(|command| matches!(command, GameCommand::Economy(EconomyCmd::Craft { .. })))
        .collect();
    assert!(matches!(
        crafts.as_slice(),
        [GameCommand::Economy(EconomyCmd::Craft { mobile, used, made: Some(made) })]
            if *mobile == jo && used.len() == 1 && used[0].amount == 5
                && made.item_type == crate::smelting::INGOT && made.amount == 10
    ));
    Ok(())
}
