//! Swings, corpses, resurrection and guards.

use super::*;

/// RFC-0023 §5: a swing plays the attacker's animation and a miss its miss sound; a blow
/// that lands plays the struck mobile's flinch and the bodies' sounds for everyone who sees
/// them. People fight bare-handed with punches and grunt when hurt; a creature's miss is
/// silent.
#[tokio::test]
async fn swings_miss_flinch_and_sound_by_body() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(4_096);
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
    let session = SessionId(3);
    state
        .handle_login_character(session, "Ann".to_string(), 0)
        .await;
    let player = *state
        .session_to_serial
        .get(&session)
        .ok_or("the player is in the world")?;
    let at = state
        .world
        .mobile_snapshot(player)
        .map_err(|e| e.to_string())?
        .pos;
    let rabbit = state
        .world
        .spawn_mobile(
            "a rabbit",
            None,
            Facet::Felucca,
            Point3D::new(at.x + 1, at.y, at.z),
            Some(0xCD),
        )
        .map_err(|e| e.to_string())?;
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
    sent(&mut rx);
    let sounds_of = |packets: &[ServerPacket]| -> Vec<u16> {
        packets
            .iter()
            .filter_map(|packet| match packet {
                ServerPacket::PlaySound { sound, .. } => Some(*sound),
                _ => None,
            })
            .collect()
    };

    state
        .swing(player, rabbit, crate::bodies::swing(0x190).action, None)
        .await;
    let packets = sent(&mut rx);
    let animations: Vec<(Serial, u16, u16)> = packets
        .iter()
        .filter_map(|packet| match packet {
            ServerPacket::MobileAnimation {
                serial,
                action,
                frame_count,
                ..
            } => Some((*serial, *action, *frame_count)),
            _ => None,
        })
        .collect();
    assert_eq!(animations, [(player, 31, 7)], "a miss has no flinch");
    assert_eq!(sounds_of(&packets), [0x238], "the fist cuts air");

    state
        .swing(player, rabbit, crate::bodies::swing(0x190).action, Some(1))
        .await;
    let packets = sent(&mut rx);
    let animations: Vec<(Serial, u16, u16)> = packets
        .iter()
        .filter_map(|packet| match packet {
            ServerPacket::MobileAnimation {
                serial,
                action,
                frame_count,
                ..
            } => Some((*serial, *action, *frame_count)),
            _ => None,
        })
        .collect();
    assert_eq!(animations, [(player, 31, 7), (rabbit, 7, 5)]);
    assert_eq!(
        sounds_of(&packets),
        [0x135, 0xCA],
        "the punch lands, the rabbit squeals"
    );

    state
        .swing(rabbit, player, crate::bodies::swing(0xCD).action, Some(1))
        .await;
    let packets = sent(&mut rx);
    let animations: Vec<(Serial, u16, u16)> = packets
        .iter()
        .filter_map(|packet| match packet {
            ServerPacket::MobileAnimation {
                serial,
                action,
                frame_count,
                ..
            } => Some((*serial, *action, *frame_count)),
            _ => None,
        })
        .collect();
    assert_eq!(animations, [(rabbit, 5, 7), (player, 20, 5)]);
    let sounds = sounds_of(&packets);
    assert_eq!(sounds.len(), 2, "a bite, then a grunt: {sounds:?}");
    assert_eq!(sounds[0], 0xC9, "the rabbit bites");
    assert!(
        (0x154..=0x159).contains(&sounds[1]),
        "the bitten man grunts: {sounds:?}"
    );

    state
        .world
        .spawn_worn(player, "katana", Layer::OneHanded, 0x13FF, 0)
        .map_err(|e| e.to_string())?;
    state.swing(player, rabbit, 9, Some(1)).await;
    assert_eq!(
        sounds_of(&sent(&mut rx)),
        [0x23B, 0xCA],
        "a katana that lands, then the rabbit"
    );
    state.swing(player, rabbit, 9, None).await;
    assert_eq!(sounds_of(&sent(&mut rx)), [0x23A], "a katana that misses");
    state.swing(rabbit, player, 5, None).await;
    assert!(
        sounds_of(&sent(&mut rx)).is_empty(),
        "a creature's miss is silent"
    );
    Ok(())
}

/// RFC-0026 §5: a ghost within four tiles of a healer comes back to life, and the healer
/// says so; with no healer at its post, the ghost stays dead.
#[tokio::test]
async fn a_healer_resurrects_a_ghost_nearby() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(4_096);
    let mut config = ShardConfig::default();
    let (facet, spawn) = config.spawn;
    config.npcs = vec![NpcSpawn {
        name: "Hal the healer".to_string(),
        key: RuleKey::of("hal_the_healer"),
        role: Some(NpcRole::Healer),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: Point3D::new(spawn.x, spawn.y + 3, spawn.z),
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }];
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
    let (ann_session, bob_session) = (SessionId(3), SessionId(4));
    for (session, name) in [(ann_session, "Ann"), (bob_session, "Bob")] {
        state
            .handle_login_character(session, name.to_string(), 0)
            .await;
    }
    let ann = *state.session_to_serial.get(&ann_session).ok_or("Ann")?;
    let bob = *state.session_to_serial.get(&bob_session).ok_or("Bob")?;
    let hits = state.world.vitals_of(bob).map_err(|e| e.to_string())?.hits;
    state
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: bob,
            damage: hits,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.resurrect_near_ankh(bob).await;
    assert!(
        state.world.dead(bob).is_some(),
        "no healer yet: Bob stays a ghost"
    );

    state.run_tick(0.05).await;
    let healer = crate::npcs::near(
        &state.world,
        &state.config.npcs,
        NpcRole::Healer,
        facet,
        spawn,
        crate::npcs::HEALER_RANGE,
    );
    assert_eq!(healer.len(), 1, "Hal stands at his post");
    while rx.try_recv().is_ok() {}
    state.resurrect_near_ankh(bob).await;
    assert!(state.world.dead(bob).is_none(), "Hal brings Bob back");
    let mut heard = false;
    let mut back = false;
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send { session, packet } = command
            && session == bob_session
        {
            heard |= matches!(&packet, ServerPacket::UnicodeMessage { serial, text, .. }
                if *serial == healer[0] && text == crate::npcs::HEALER_LINE);
            back |= matches!(packet, ServerPacket::DeathStatus { action: 1 });
        }
    }
    assert!(
        heard && back,
        "Bob hears Hal ({heard}) and lives again ({back})"
    );
    Ok(())
}

/// RFC-0023 §6: a corpse wears what its mobile wore; whoever sees the corpse is sent it
/// (`0x89` and `0x3C`), and whoever takes a piece takes it off the body for everyone.
#[tokio::test]
async fn a_corpse_wears_what_its_mobile_wore() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(4_096);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world,
            tick,
        },
    );
    let (ann_session, bob_session) = (SessionId(3), SessionId(4));
    for (session, name) in [(ann_session, "Ann"), (bob_session, "Bob")] {
        state
            .handle_login_character(session, name.to_string(), 0)
            .await;
    }
    let ann = *state.session_to_serial.get(&ann_session).ok_or("Ann")?;
    let bob = *state.session_to_serial.get(&bob_session).ok_or("Bob")?;
    let collect = |rx: &mut mpsc::Receiver<NetCommand>, to: SessionId| {
        let mut sent = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send { session, packet } = command
                && session == to
            {
                sent.push(packet);
            }
        }
        sent
    };
    for (layer, graphic) in [(Layer::Shirt, 0x1517), (Layer::Pants, 0x152E)] {
        state
            .apply_command(GameCommand::GiveWornItem {
                mobile: bob,
                layer,
                graphic,
                hue: 0,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    let worn: Vec<(Serial, Layer)> = state
        .world
        .equipped_items(bob)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|(_, layer)| !matches!(layer, Layer::Hair | Layer::FacialHair | Layer::Backpack))
        .collect();
    assert!(!worn.is_empty(), "Bob is dressed");
    collect(&mut rx, ann_session);

    let fallen = state
        .world
        .mobile_snapshot(bob)
        .map_err(|e| e.to_string())?;
    let hits = state.world.vitals_of(bob).map_err(|e| e.to_string())?.hits;
    let corpse = state
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: bob,
            damage: hits,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("Bob died")?;
    assert_eq!(
        state
            .world
            .corpse_clothing(corpse)
            .map_err(|e| e.to_string())?,
        worn
    );
    state.announce_death(&fallen, corpse).await;
    let sent = collect(&mut rx, ann_session);
    let clothing = sent
        .iter()
        .find_map(|packet| match packet {
            ServerPacket::CorpseClothing { corpse: c, items } if *c == corpse => {
                Some(items.clone())
            }
            _ => None,
        })
        .ok_or("Ann is sent what the corpse wears")?;
    assert_eq!(
        clothing,
        worn.iter()
            .map(|&(item, layer)| (layer, item))
            .collect::<Vec<_>>()
    );
    let contents = sent
        .iter()
        .find_map(|packet| match packet {
            ServerPacket::ContainerContents { items, .. } => Some(items.clone()),
            _ => None,
        })
        .ok_or("and what those items look like")?;
    assert_eq!(
        contents.iter().map(|item| item.serial).collect::<Vec<_>>(),
        worn.iter().map(|&(item, _)| item).collect::<Vec<_>>()
    );
    assert!(contents.iter().all(|item| item.container == corpse));

    // Ann takes the first piece: Bob's ghost no longer sees it on the body, Ann holds it.
    let (taken, _) = worn[0];
    collect(&mut rx, bob_session);
    let mut lift = vec![0x07];
    lift.extend_from_slice(&taken.raw().to_be_bytes());
    lift.extend_from_slice(&1u16.to_be_bytes());
    state.handle_lift_request(ann_session, &lift).await;
    assert_eq!(state.world.held_item(ann), Some(taken));
    assert!(collect(&mut rx, bob_session).contains(&ServerPacket::RemoveEntity { serial: taken }));
    assert!(!collect(&mut rx, ann_session).contains(&ServerPacket::RemoveEntity { serial: taken }));
    assert_eq!(
        state
            .world
            .corpse_clothing(corpse)
            .map_err(|e| e.to_string())?,
        worn[1..]
    );
    Ok(())
}

/// RFC-0027: attacking an innocent in a guarded town makes the attacker a criminal, gray to the
/// victim; the victim shouts "guards", a guard appears on the attacker and kills it with
/// one blow, then leaves.
#[tokio::test]
async fn guards_called_on_a_criminal_in_town_kill_it_and_leave() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.tick_interval = Duration::from_millis(5);
    cfg.guarded = vec![town()];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut thief, thief_entry) = login_entry(shard.local_addr, "Thief", "pw", ver).await?;
    let (mut victim, victim_entry) = login_entry(shard.local_addr, "Victim", "pw", ver).await?;
    assert!(
        victim_entry
            .others
            .iter()
            .any(|(serial, _)| *serial == thief_entry.serial),
        "the victim sees the thief"
    );

    send(&mut thief, &ClientPacket::WarModeRequest { war_mode: true }).await?;
    send(
        &mut thief,
        &ClientPacket::AttackRequest {
            serial: victim_entry.serial,
        },
    )
    .await?;
    system_text(&mut thief, "You've committed a criminal act!!").await?;
    system_text(&mut thief, "Guards can now be called on you!").await?;

    // The victim sees the thief turn gray.
    let gray = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let ServerPacket::MobileMoving {
                serial, notoriety, ..
            } = victim.read_packet().await?
                && serial == thief_entry.serial
                && notoriety == Notoriety::Criminal
            {
                return Ok::<(), String>(());
            }
        }
    })
    .await;
    gray.map_err(|_| "the thief never turned gray".to_string())??;

    send(
        &mut victim,
        &ClientPacket::UnicodeSpeechRequest {
            speech_type: 0,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            keywords: vec![crate::law::GUARDS_KEYWORD],
            text: "Guards!".to_string(),
        },
    )
    .await?;

    // A guard in plate appears and the thief falls; then the guard leaves.
    let mut guard = None;
    let watched = tokio::time::timeout(Duration::from_secs(20), async {
        let mut thief_fell = false;
        loop {
            match victim.read_packet().await? {
                ServerPacket::MobileIncoming {
                    serial,
                    body,
                    items,
                    ..
                } if serial != thief_entry.serial && guard.is_none() => {
                    assert_eq!(body, 0x0190, "a guard is a man");
                    assert!(
                        items.iter().any(|item| item.graphic == 0x143E),
                        "with a halberd"
                    );
                    guard = Some(serial);
                }
                ServerPacket::DeathAnimation { killed, .. } if killed == thief_entry.serial => {
                    assert!(guard.is_some(), "the guard came first");
                    thief_fell = true;
                }
                ServerPacket::RemoveEntity { serial } if Some(serial) == guard => {
                    assert!(thief_fell, "the guard leaves after its work");
                    return Ok::<(), String>(());
                }
                _ => {}
            }
        }
    })
    .await;
    watched.map_err(|_| format!("the guard never finished: {guard:?}"))??;
    system_text(&mut thief, "Guards can no longer be called on you.").await?;
    shard.shutdown_and_wait().await;
    Ok(())
}
