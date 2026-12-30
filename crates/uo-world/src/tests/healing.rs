//! Bandages, potions, food and poison.

use super::*;

/// Basic parity front 8: a new healer finds bandages in its pack. Double-clicking them asks
/// for a target (`0x6C`, beneficial); picking itself while unhurt is refused, Escape closes
/// the cursor and so does the timeout. Picking itself while hurt uses one bandage up, and
/// when the work is done the bandage heals through a logged `Restore`.
#[tokio::test]
async fn a_healer_bandages_itself_through_the_target_cursor() -> Result<(), String> {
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
    let mut request = creation("Medic");
    request.skills = vec![(17, 50), (1, 50), (2, 0), (3, 0)];
    state.handle_create_character(session, request).await;
    let medic = *state
        .session_to_serial
        .get(&session)
        .ok_or("the healer is in the world")?;
    let pack = state
        .world
        .worn_items(medic)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|worn| worn.layer == Layer::Backpack)
        .map(|worn| worn.serial)
        .ok_or("a backpack")?;
    let bandage = state
        .world
        .items_in_container(pack)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x0E21))
        .ok_or("a healer starts with bandages")?;
    assert_eq!(
        state.world.amount_of(bandage),
        Ok(crate::uses::STARTER_BANDAGES)
    );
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
    let pick = |cursor: u32, serial: Serial| ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor,
        flags: 2,
        serial,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };
    sent(&mut rx);

    // Unhurt, the healer is told there is nothing to heal; no bandage is used.
    state.handle_double_click(session, bandage, false).await;
    let (ground, cursor, flags) = cursor_of(&sent(&mut rx)).ok_or("a target cursor")?;
    assert_eq!(
        (ground, flags),
        (false, uo_protocol::TargetFlags::Beneficial)
    );
    state
        .handle_target_response(session, pick(cursor, medic))
        .await;
    assert!(state.bandaging.is_idle());
    assert_eq!(
        state.world.amount_of(bandage),
        Ok(crate::uses::STARTER_BANDAGES)
    );

    // Escape closes the cursor; a pick that comes after it does nothing.
    state.handle_double_click(session, bandage, false).await;
    let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a second cursor")?;
    let escape = ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor,
        flags: uo_protocol::TARGET_OBJECT,
        serial: Serial::ZERO,
        x: 0xFFFF,
        y: 0xFFFF,
        z: 0,
        graphic: 0,
    };
    state.handle_target_response(session, escape).await;
    assert!(!state.targets.contains_key(&session));

    // A cursor left open is cancelled by the shard when it times out.
    state.handle_double_click(session, bandage, false).await;
    let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a third cursor")?;
    for _ in 0..=crate::targeting::TARGET_TIMEOUT_TICKS {
        state.run_tick(0.05).await;
    }
    assert_eq!(
        cursor_of(&sent(&mut rx)),
        Some((false, cursor, uo_protocol::TargetFlags::Cancel))
    );
    assert!(!state.targets.contains_key(&session));

    // Hurt, the healer bandages itself: one bandage is used up at once.
    let mut vitals = state.world.vitals_of(medic).map_err(|e| e.to_string())?;
    vitals.hits = 1;
    state
        .world
        .set_vitals(medic, vitals)
        .map_err(|e| e.to_string())?;
    state.handle_double_click(session, bandage, false).await;
    let (_, cursor, _) = cursor_of(&sent(&mut rx)).ok_or("a fourth cursor")?;
    state
        .handle_target_response(session, pick(cursor, medic))
        .await;
    assert_eq!(
        state.world.amount_of(bandage),
        Ok(crate::uses::STARTER_BANDAGES - 1)
    );
    assert!(!state.bandaging.is_idle());
    let dex = state
        .world
        .stats_of(medic)
        .map_err(|e| e.to_string())?
        .map_or(0, |stats| stats.dex_val);
    for _ in 0..=crate::healing::delay_ticks(true, dex) {
        state.run_tick(0.05).await;
    }
    assert!(state.bandaging.is_idle(), "the bandage is done");
    let db = state.db.as_ref().ok_or("a database")?;
    let restored = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|logged| {
            matches!(
                logged.record.command,
                GameCommand::Restore { patient, .. } if patient == medic
            )
        })
        .count();
    let texts: Vec<String> = sent(&mut rx)
        .into_iter()
        .filter_map(|packet| match packet {
            ServerPacket::UnicodeMessage { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| text.contains("bandages")),
        "the healer hears how it went: {texts:?}"
    );
    assert!(
        restored >= 1 || texts.iter().any(|text| text.contains("barely help")),
        "a success heals through Restore"
    );
    Ok(())
}

/// RFC-0029 §7: a bandage on a poisoned patient cures instead of healing. Below 60 Healing
/// and Anatomy it never cures; at 100 it always cures greater poison, through a logged
/// `CurePoison` whose actor is the healer. A poisoned patient may be bandaged unhurt.
#[tokio::test]
async fn a_bandage_cures_poison_with_enough_healing_and_anatomy() -> Result<(), String> {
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
    let mut request = creation("Medic");
    request.skills = vec![(17, 50), (1, 50), (2, 0), (3, 0)];
    state.handle_create_character(session, request).await;
    let medic = *state
        .session_to_serial
        .get(&session)
        .ok_or("the healer is in the world")?;
    let pack = state
        .world
        .worn_items(medic)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|worn| worn.layer == Layer::Backpack)
        .map(|worn| worn.serial)
        .ok_or("a backpack")?;
    let bandage = state
        .world
        .items_in_container(pack)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x0E21))
        .ok_or("a healer starts with bandages")?;
    let texts = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut texts = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send {
                session: to,
                packet: ServerPacket::UnicodeMessage { text, .. },
            } = command
                && to == session
            {
                texts.push(text);
            }
        }
        texts
    };
    let dex = state
        .world
        .stats_of(medic)
        .map_err(|e| e.to_string())?
        .map_or(0, |stats| stats.dex_val);
    // Bandages itself through the cursor and waits until the work is done.
    let bandage_self = async |state: &mut ShardState, rx: &mut mpsc::Receiver<NetCommand>| {
        state.handle_double_click(session, bandage, false).await;
        let mut cursor = None;
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send {
                packet: ServerPacket::TargetCursor { cursor: id, .. },
                ..
            } = command
            {
                cursor = Some(id);
            }
        }
        let cursor = cursor.ok_or("a target cursor")?;
        state
            .handle_target_response(
                session,
                ClientPacket::TargetResponse {
                    cursor_type: uo_protocol::TARGET_OBJECT,
                    cursor,
                    flags: 2,
                    serial: medic,
                    x: 0,
                    y: 0,
                    z: 0,
                    graphic: 0,
                },
            )
            .await;
        for _ in 0..=crate::healing::delay_ticks(true, dex) {
            state.run_tick(0.05).await;
        }
        Ok::<(), String>(())
    };

    // 5.0 Healing never cures; the poison stays.
    assert!(state.poison_mobile(medic, medic, 1).await);
    texts(&mut rx);
    bandage_self(&mut state, &mut rx).await?;
    let heard = texts(&mut rx);
    assert!(
        heard
            .iter()
            .any(|text| text == "You have failed to cure your target!"),
        "{heard:?}"
    );
    assert_eq!(state.world.poison_of(medic), Some(1));

    // 100.0 Healing and Anatomy always cure greater poison, which takes over the regular
    // one and starts its clock afresh.
    let mut skills = state.world.skills_of(medic).map_err(|e| e.to_string())?;
    skills.set_base(crate::healing::HEALING, 1000);
    skills.set_base(crate::healing::ANATOMY, 1000);
    state
        .world
        .set_skills(medic, skills)
        .map_err(|e| e.to_string())?;
    assert!(state.poison_mobile(medic, medic, 2).await);
    bandage_self(&mut state, &mut rx).await?;
    let heard = texts(&mut rx);
    assert!(
        heard
            .iter()
            .any(|text| text == "You have been cured of all poisons."),
        "{heard:?}"
    );
    assert_eq!(state.world.poison_of(medic), None);
    let db = state.db.as_ref().ok_or("a database")?;
    let cures = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|logged| {
            matches!(
                logged.record.command,
                GameCommand::Combat(CombatCmd::CurePoison { actor, mobile }) if actor == medic && mobile == medic
            )
        })
        .count();
    assert_eq!(cures, 1, "one bandage cured, through the log");
    Ok(())
}

#[tokio::test]
async fn potions_and_food_fill_what_they_should() -> Result<(), String> {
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
        .handle_create_character(session, creation("Diner"))
        .await;
    let diner = *state
        .session_to_serial
        .get(&session)
        .ok_or("the diner is in the world")?;
    let pack = state
        .world
        .worn_items(diner)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|worn| worn.layer == Layer::Backpack)
        .map(|worn| worn.serial)
        .ok_or("a backpack")?;
    let give = |state: &mut ShardState, item_type: &str, graphic: u16, amount: u16| {
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: item_type.to_string(),
                name: item_type.to_lowercase(),
                graphic,
                hue: 0,
                weight: 1,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::SpawnItemIn {
                item_type: item_type.to_string(),
                container: pack,
                at: Point3D::new(50, 50, 0),
                amount,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| "an item".to_string())
    };
    let heal = give(&mut state, "HealPotion", 0x0F0C, 2)?;
    let refresh = give(&mut state, "RefreshPotion", 0x0F0B, 1)?;
    let apple = give(&mut state, "Apple", 0x09D0, 2)?;
    let told = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut texts = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send {
                packet: ServerPacket::UnicodeMessage { text, .. },
                ..
            } = command
            {
                texts.push(text);
            }
        }
        texts
    };
    told(&mut rx);

    // At full health the potion stays in its bottle.
    state.handle_double_click(session, heal, false).await;
    assert_eq!(state.world.amount_of(heal), Ok(2));
    assert!(
        told(&mut rx)
            .iter()
            .any(|t| t.contains("already at full health"))
    );

    // Hurt and tired, the diner drinks one heal potion; the second has to wait.
    let mut vitals = state.world.vitals_of(diner).map_err(|e| e.to_string())?;
    vitals.hits = 1;
    vitals.stam = 1;
    state
        .world
        .set_vitals(diner, vitals)
        .map_err(|e| e.to_string())?;
    state.handle_double_click(session, heal, false).await;
    assert_eq!(state.world.amount_of(heal), Ok(1));
    let hits = state
        .world
        .vitals_of(diner)
        .map_err(|e| e.to_string())?
        .hits;
    assert!(
        (7..=21).contains(&hits),
        "a heal potion heals 6 to 20: {hits}"
    );
    state.handle_double_click(session, heal, false).await;
    assert_eq!(state.world.amount_of(heal), Ok(1));
    assert!(
        told(&mut rx)
            .iter()
            .any(|t| t.contains("must wait 10 seconds"))
    );

    // A refresh potion gives back a quarter of the stamina pool; the bottle is gone.
    state.handle_double_click(session, refresh, false).await;
    assert!(!state.world.contains(refresh));
    let after = state.world.vitals_of(diner).map_err(|e| e.to_string())?;
    assert_eq!(after.stam, 1 + crate::food::refresh_stamina(after.stam_max));

    // Full, the diner cannot eat; hungry, an apple fills one step and gives stamina.
    state.handle_double_click(session, apple, false).await;
    assert_eq!(state.world.amount_of(apple), Ok(2));
    assert!(told(&mut rx).iter().any(|t| t.contains("too full")));
    state
        .world
        .set_hunger(diner, 5)
        .map_err(|e| e.to_string())?;
    let stam = state
        .world
        .vitals_of(diner)
        .map_err(|e| e.to_string())?
        .stam;
    state.handle_double_click(session, apple, false).await;
    assert_eq!(state.world.amount_of(apple), Ok(1));
    assert_eq!(state.world.hunger_of(diner), Ok(6));
    let fed = state
        .world
        .vitals_of(diner)
        .map_err(|e| e.to_string())?
        .stam;
    assert!((stam + 6..=stam + 8).contains(&fed), "{stam} -> {fed}");
    assert!(
        told(&mut rx)
            .iter()
            .any(|t| t.contains("begin to feel more satiated"))
    );

    // Five minutes later the diner is one step hungrier.
    while state.tick <= crate::food::HUNGER_DECAY_TICKS {
        state.run_tick(0.05).await;
    }
    assert_eq!(state.world.hunger_of(diner), Ok(5));
    Ok(())
}

/// RFC-0029: a poison potion poisons whoever drinks it, the poison bites in pulses shown
/// like blows and over the victim's head, a strong enough cure potion ends it, a cure with
/// nothing to cure keeps its bottle, and a poison left alone wears off. Every step is in the
/// op-log.
#[tokio::test]
async fn poison_bites_in_pulses_until_cured_or_worn_off() -> Result<(), String> {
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
        .handle_create_character(session, creation("Taster"))
        .await;
    let taster = *state
        .session_to_serial
        .get(&session)
        .ok_or("the taster is in the world")?;
    let mut vitals = state.world.vitals_of(taster).map_err(|e| e.to_string())?;
    vitals.hits_max = 200;
    vitals.hits = 200;
    state
        .world
        .set_vitals(taster, vitals)
        .map_err(|e| e.to_string())?;
    let pack = state
        .world
        .worn_items(taster)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|worn| worn.layer == Layer::Backpack)
        .map(|worn| worn.serial)
        .ok_or("a backpack")?;
    let give = |state: &mut ShardState, item_type: &str, name: &str, graphic: u16| {
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: item_type.to_string(),
                name: name.to_string(),
                graphic,
                hue: 0,
                weight: 1,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::SpawnItemIn {
                item_type: item_type.to_string(),
                container: pack,
                at: Point3D::new(50, 50, 0),
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| "an item".to_string())
    };
    let poison = give(&mut state, "PoisonPotion", "poison potion", 0x0F0A)?;
    let lesser = give(
        &mut state,
        "LesserPoisonPotion",
        "lesser poison potion",
        0x0F0A,
    )?;
    let cure = give(
        &mut state,
        "GreaterCurePotion",
        "greater cure potion",
        0x0F07,
    )?;
    let spare = give(&mut state, "LesserCurePotion", "lesser cure potion", 0x0F07)?;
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
    let texts = |packets: &[ServerPacket]| -> Vec<String> {
        packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let bar = |packets: &[ServerPacket]| {
        packets.iter().rev().find_map(|packet| match packet {
            ServerPacket::Healthbar {
                serial,
                color: HEALTHBAR_POISON,
                value,
            } if *serial == taster => Some(*value),
            _ => None,
        })
    };
    sent(&mut rx);

    // Nothing to cure: the bottle stays.
    state.handle_double_click(session, spare, false).await;
    assert!(state.world.contains(spare));
    assert!(
        texts(&sent(&mut rx))
            .iter()
            .any(|t| t == "You are not poisoned.")
    );

    // The regular poison takes: felt over the head, a green bar at level 1 plus one.
    state.handle_double_click(session, poison, false).await;
    assert!(!state.world.contains(poison), "the bottle is used");
    assert_eq!(state.world.poison_of(taster), Some(1));
    let packets = sent(&mut rx);
    assert!(
        texts(&packets)
            .iter()
            .any(|t| t == "* You feel disoriented and nauseous! *")
    );
    assert_eq!(bar(&packets), Some(2));

    // Three pulses, each shown as damage.
    for _ in 0..crate::poison::DELAY + 2 * crate::poison::strength(1).interval + 1 {
        state.run_tick(0.05).await;
    }
    let packets = sent(&mut rx);
    let pulses = packets
        .iter()
        .filter(|packet| matches!(packet, ServerPacket::Damage { serial, .. } if *serial == taster))
        .count();
    assert_eq!(pulses, 3, "a pulse at 3.5 s, then every 3 s");
    let hits = state
        .world
        .vitals_of(taster)
        .map_err(|e| e.to_string())?
        .hits;
    assert!(hits <= 200 - 3 * 5, "each pulse takes at least 5: {hits}");

    // A greater cure always beats a regular poison.
    state.handle_double_click(session, cure, false).await;
    assert_eq!(state.world.poison_of(taster), None);
    let packets = sent(&mut rx);
    assert!(
        texts(&packets)
            .iter()
            .any(|t| t == "You feel cured of poison!")
    );
    assert_eq!(bar(&packets), Some(0), "the bar is green no more");

    // A lesser poison left alone wears off after ten pulses.
    state.handle_double_click(session, lesser, false).await;
    assert_eq!(state.world.poison_of(taster), Some(0));
    for _ in 0..=crate::poison::DELAY + 10 * crate::poison::strength(0).interval {
        state.run_tick(0.05).await;
    }
    assert_eq!(state.world.poison_of(taster), None);
    let packets = sent(&mut rx);
    assert!(
        texts(&packets)
            .iter()
            .any(|t| t == "The poison seems to have worn off.")
    );
    assert_eq!(bar(&packets), Some(0));

    let db = state.db.as_ref().ok_or("a database")?;
    let logged: Vec<GameCommand> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|logged| logged.record.command)
        .collect();
    let count = |kind: fn(&GameCommand) -> bool| logged.iter().filter(|c| kind(c)).count();
    assert_eq!(
        count(|c| matches!(c, GameCommand::Combat(CombatCmd::Poison { .. }))),
        2
    );
    assert_eq!(
        count(|c| matches!(c, GameCommand::Combat(CombatCmd::PoisonDamage { .. }))),
        13
    );
    assert_eq!(
        count(|c| matches!(c, GameCommand::Combat(CombatCmd::CurePoison { .. }))),
        2
    );
    Ok(())
}
