//! Skills, stat locks, names, paperdolls, status bars and what ghosts see.

use super::*;
use crate::DEFAULT_AOI_RANGE;

/// RFC-0023 §6: the living see a ghost only while it is in war mode, ghosts see everyone,
/// and everyone who saw the death hears it.
#[tokio::test]
async fn only_ghosts_and_manifest_ghosts_are_seen() -> Result<(), String> {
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
    let (ann_session, bob_session, cy_session) = (SessionId(3), SessionId(4), SessionId(5));
    for (session, name) in [
        (ann_session, "Ann"),
        (bob_session, "Bob"),
        (cy_session, "Cy"),
    ] {
        state
            .handle_login_character(session, name.to_string(), 0)
            .await;
    }
    let serial = |state: &ShardState, session| {
        state
            .session_to_serial
            .get(&session)
            .copied()
            .ok_or("in the world")
    };
    let (ann, bob, cy) = (
        serial(&state, ann_session)?,
        serial(&state, bob_session)?,
        serial(&state, cy_session)?,
    );
    // What `to` was sent about `about`: 'I' for 0x78, 'R' for 0x1D, 'M' for 0x77, and how
    // many sounds.
    let told = |sent: &[NetCommand], to: SessionId, about: Serial| {
        let mut seen = String::new();
        let mut sounds = 0;
        for command in sent {
            let NetCommand::Send { session, packet } = command else {
                continue;
            };
            if *session != to {
                continue;
            }
            match packet {
                ServerPacket::MobileIncoming { serial, .. } if *serial == about => {
                    seen.push('I');
                }
                ServerPacket::RemoveEntity { serial } if *serial == about => seen.push('R'),
                ServerPacket::MobileMoving { serial, .. } if *serial == about => {
                    seen.push('M');
                }
                ServerPacket::PlaySound { .. } => sounds += 1,
                _ => {}
            }
        }
        (seen, sounds)
    };
    let collect = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut all = Vec::new();
        while let Ok(command) = rx.try_recv() {
            all.push(command);
        }
        all
    };
    let hits = |state: &ShardState, mobile| {
        state
            .world
            .vitals_of(mobile)
            .map(|vitals| vitals.hits)
            .map_err(|e| e.to_string())
    };
    collect(&mut rx);

    // Bob dies: Ann and Cy hear him and lose sight of his ghost.
    let fallen = state
        .world
        .mobile_snapshot(bob)
        .map_err(|e| e.to_string())?;
    let corpse = state
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: bob,
            damage: hits(&state, bob)?,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("Bob died")?;
    state.announce_death(&fallen, corpse).await;
    let sent = collect(&mut rx);
    assert_eq!(told(&sent, ann_session, bob), ("R".to_string(), 1));
    assert_eq!(told(&sent, cy_session, bob), ("R".to_string(), 1));
    assert!(state.visible_to(ann_session, bob).is_none());

    // In war mode he manifests to the living; out of it he fades again.
    state.handle_war_mode(bob_session, true).await;
    assert_eq!(told(&collect(&mut rx), ann_session, bob).0, "I");
    state.handle_war_mode(bob_session, false).await;
    assert_eq!(told(&collect(&mut rx), ann_session, bob).0, "R");
    // A living player's stance is shown to those who see it.
    state.handle_war_mode(ann_session, true).await;
    assert_eq!(told(&collect(&mut rx), cy_session, ann).0, "M");

    // Cy dies too and sees Bob's ghost; Bob sees Cy's.
    let fallen = state.world.mobile_snapshot(cy).map_err(|e| e.to_string())?;
    let corpse = state
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: cy,
            damage: hits(&state, cy)?,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("Cy died")?;
    state.announce_death(&fallen, corpse).await;
    let sent = collect(&mut rx);
    assert_eq!(told(&sent, cy_session, bob).0, "I");
    assert_eq!(told(&sent, bob_session, cy).0, "I");
    assert_eq!(told(&sent, ann_session, cy).0, "R");
    assert!(state.visible_to(cy_session, bob).is_some());
    Ok(())
}

/// RFC-0015: the skills picked on the creation screen show in the skill window, a lock
/// changed there is answered with that one skill, and both outlast a reconnect and a
/// restart of the shard.
#[tokio::test]
async fn starting_skills_and_their_locks_reach_the_skill_window() -> Result<(), String> {
    let (dir, path) = temp_db("skills")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path.clone());
    let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    // `creation` picks skills 0 and 1 at 50 each: Alchemy and Anatomy, which the catalog's
    // `alquimia_agua_magica` and `diagnostico_medico` stand for (RFC-0046).
    let (mut sam, serial, _) = login_as(shard.local_addr, "Sam", "pw", ver).await?;
    let skills = request_skills(&mut sam, serial).await?;
    assert_eq!(skills.len(), SKILL_COUNT);
    let entry = |id: u16, base: u16, lock: SkillLock| SkillEntry {
        id,
        value: base,
        base,
        lock,
        cap: SKILL_CAP,
    };
    assert_eq!(skills[0], entry(0, 500, SkillLock::Up));
    assert_eq!(skills[1], entry(1, 500, SkillLock::Up));
    assert_eq!(skills[57], entry(57, 0, SkillLock::Up));

    send(
        &mut sam,
        &ClientPacket::SkillLockRequest {
            skill: 1,
            lock: SkillLock::Locked,
        },
    )
    .await?;
    assert_eq!(
        sam.read_packet().await?,
        ServerPacket::SkillUpdate {
            skill: entry(1, 500, SkillLock::Locked)
        }
    );
    // A skill that does not exist changes nothing and gets no answer.
    send(
        &mut sam,
        &ClientPacket::SkillLockRequest {
            skill: 99,
            lock: SkillLock::Down,
        },
    )
    .await?;
    let skills = request_skills(&mut sam, serial).await?;
    assert_eq!(skills[1].lock, SkillLock::Locked);
    drop(sam);

    let (mut sam, again, _) = login_again(shard.local_addr, "Sam", "pw", ver).await?;
    assert_eq!(again, serial);
    assert_eq!(
        request_skills(&mut sam, serial).await?[1],
        entry(1, 500, SkillLock::Locked)
    );
    drop(sam);
    shard.shutdown_and_wait().await;

    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut sam, again, _) = login_again(shard.local_addr, "Sam", "pw", ver).await?;
    assert_eq!(again, serial);
    let skills = request_skills(&mut sam, serial).await?;
    assert_eq!(skills[0], entry(0, 500, SkillLock::Up));
    assert_eq!(skills[1], entry(1, 500, SkillLock::Locked));
    drop(sam);
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// RFC-0015 §5: the own status gump gets the stat locks after the `0x11`; an arrow the
/// player changes is answered, kept, and still there after a restart.
#[tokio::test]
async fn stat_locks_reach_the_status_gump_and_are_kept() -> Result<(), String> {
    async fn own_status(reader: &mut GameReader, serial: Serial) -> Result<[SkillLock; 3], String> {
        send(
            reader,
            &ClientPacket::StatusRequest {
                request: StatusRequest::Status,
                serial,
            },
        )
        .await?;
        let status = reader.read_packet().await?;
        assert!(
            matches!(
                status,
                ServerPacket::MobileStatus {
                    details: Some(_),
                    ..
                }
            ),
            "{status:?}"
        );
        match reader.read_packet().await? {
            ServerPacket::StatLocks { serial: of, locks } if of == serial => Ok(locks),
            other => Err(format!("stat locks after the status: {other:?}")),
        }
    }

    let (dir, path) = temp_db("stat-locks")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut sam, serial, _) = login_as(shard.local_addr, "Sam", "pw", ver).await?;
    assert_eq!(own_status(&mut sam, serial).await?, [SkillLock::Up; 3]);

    send(
        &mut sam,
        &ClientPacket::StatLockRequest {
            stat: Stat::Dex,
            lock: SkillLock::Down,
        },
    )
    .await?;
    let changed = [SkillLock::Up, SkillLock::Down, SkillLock::Up];
    assert_eq!(
        sam.read_packet().await?,
        ServerPacket::StatLocks {
            serial,
            locks: changed
        }
    );
    drop(sam);
    shard.shutdown_and_wait().await;

    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut sam, again, _) = login_again(shard.local_addr, "Sam", "pw", ver).await?;
    assert_eq!(again, serial);
    assert_eq!(own_status(&mut sam, serial).await?, changed);
    drop(sam);
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// RFC-0016: a click shows a name, a double click opens a paperdoll and `0x34` type `4`
/// fills a status bar, for the player and for others in view, never for what is not.
#[tokio::test]
async fn names_paperdolls_and_status_bars_answer_what_is_in_view() -> Result<(), String> {
    let (dir, path) = temp_db("names")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    cfg.starter_horse = false;
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let (_bo, bo_entry) = login_entry(shard.local_addr, "Bo", "pw", ver).await?;
    let (ann_serial, bo_serial) = (ann_entry.serial, bo_entry.serial);
    assert!(incoming_items(&ann.read_packet().await?, bo_serial).is_some());

    send(&mut ann, &ClientPacket::SingleClick { serial: bo_serial }).await?;
    assert_eq!(
        ann.read_packet().await?,
        ServerPacket::UnicodeMessage {
            serial: bo_serial,
            graphic: bo_entry.body,
            msg_type: 0x06,
            hue: 0x0059,
            font: 3,
            lang: "ENU".to_string(),
            name: "Bo".to_string(),
            text: "Bo".to_string(),
        }
    );

    send(
        &mut ann,
        &ClientPacket::DoubleClick {
            serial: bo_serial,
            paperdoll: false,
        },
    )
    .await?;
    assert_eq!(
        ann.read_packet().await?,
        ServerPacket::OpenPaperdoll {
            serial: bo_serial,
            text: "Bo".to_string(),
            war_mode: false,
            can_lift: false,
        }
    );
    // The paperdoll button sends the bit, whatever serial it carries.
    send(
        &mut ann,
        &ClientPacket::DoubleClick {
            serial: Serial(0),
            paperdoll: true,
        },
    )
    .await?;
    assert_eq!(
        ann.read_packet().await?,
        ServerPacket::OpenPaperdoll {
            serial: ann_serial,
            text: "Ann".to_string(),
            war_mode: false,
            can_lift: true,
        }
    );

    let status = |serial| ClientPacket::StatusRequest {
        request: StatusRequest::Status,
        serial,
    };
    send(&mut ann, &status(bo_serial)).await?;
    assert_eq!(
        ann.read_packet().await?,
        ServerPacket::MobileStatus {
            serial: bo_serial,
            name: "Bo".to_string(),
            hits: 25,
            hits_max: 25,
            can_rename: false,
            details: None,
        }
    );

    // Nothing answers a click on a serial that is not in view.
    send(
        &mut ann,
        &ClientPacket::SingleClick {
            serial: Serial(0x7FFF_FFF0),
        },
    )
    .await?;
    send(&mut ann, &status(ann_serial)).await?;
    let ServerPacket::MobileStatus {
        serial,
        name,
        details: Some(details),
        ..
    } = ann.read_packet().await?
    else {
        return Err("expected Ann's own status with details".to_string());
    };
    assert_eq!((serial, name.as_str()), (ann_serial, "Ann"));
    // `creation` asks for a man with 45 / 35 / 10.
    assert_eq!(
        (details.strength, details.dexterity, details.intelligence),
        (45, 35, 10)
    );
    assert!(!details.female);
    assert_eq!(details.race, 1);
    assert_eq!(details.weight_max, 40 + 45 * 7 / 2);
    assert_eq!(details.stat_cap, 225);

    drop(ann);
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn hidden_hits_count_out_of_25_and_never_show_a_living_mobile_dead() {
    assert_eq!(hidden_hits(100, 100), (25, 25));
    assert_eq!(hidden_hits(1, 100), (1, 25));
    assert_eq!(hidden_hits(0, 100), (0, 25));
    assert_eq!(hidden_hits(50, 100), (13, 25));
    assert_eq!(hidden_hits(150, 100), (25, 25));
    assert_eq!(hidden_hits(0, 0), (0, 25));
}

/// Basic parity front 8: a heal potion heals and keeps the next one waiting 10 seconds, a
/// refresh potion gives stamina back, food fills a hungry player and is refused when it is
/// full, and a player online grows hungrier every 5 minutes.
#[tokio::test]
async fn a_hider_vanishes_and_shows_itself_again() -> Result<(), String> {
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
    let (hider_session, watcher_session) = (SessionId(9), SessionId(10));
    state.sessions.entry(hider_session).or_default().account = Some(7);
    state.sessions.entry(watcher_session).or_default().account = Some(8);
    state
        .handle_create_character(hider_session, creation("Shade"))
        .await;
    state
        .handle_create_character(watcher_session, creation("Lookout"))
        .await;
    let hider = *state
        .session_to_serial
        .get(&hider_session)
        .ok_or("the hider is in the world")?;
    let watcher = *state
        .session_to_serial
        .get(&watcher_session)
        .ok_or("the watcher is in the world")?;
    let mut skills = state.world.skills_of(hider).map_err(|e| e.to_string())?;
    skills.set_base(crate::hiding::HIDING, 1000);
    state
        .world
        .set_skills(hider, skills)
        .map_err(|e| e.to_string())?;
    let drain = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut sent = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send { session, packet } = command {
                sent.push((session, packet));
            }
        }
        sent
    };
    let said = |sent: &[(SessionId, ServerPacket)], text: &str| {
        sent.iter().any(|(session, packet)| {
            *session == hider_session
                && matches!(packet, ServerPacket::UnicodeMessage { text: t, .. } if t == text)
        })
    };
    drain(&mut rx);

    // A grandmaster hides: drawn gray to itself, gone for the watcher.
    let use_hiding = ClientPacket::TextCommand {
        kind: uo_protocol::TEXT_COMMAND_USE_SKILL,
        text: "21 0".to_string(),
    };
    let skill = use_hiding.used_skill().ok_or("0x12 names a skill")?;
    state.handle_use_skill(hider_session, skill).await;
    assert!(state.world.hidden(hider).is_some());
    let sent = drain(&mut rx);
    assert!(said(&sent, "Você se escondeu bem."));
    assert!(
        sent.iter()
            .any(|(session, packet)| *session == hider_session
                && matches!(packet, ServerPacket::DrawGamePlayer { flags, .. }
            if flags & MobileFlags::HIDDEN.to_wire() != 0))
    );
    assert!(
        sent.iter()
            .any(|(session, packet)| *session == watcher_session
                && *packet == ServerPacket::RemoveEntity { serial: hider })
    );
    let seen = state
        .world
        .mobile_snapshot(hider)
        .map_err(|e| e.to_string())?;
    assert!(!state.sees(watcher, &seen));
    assert!(state.sees(hider, &seen));

    // Skills wait ten seconds between uses; only Hiding is usable yet.
    state.handle_use_skill(hider_session, skill).await;
    assert!(said(
        &drain(&mut rx),
        "Espere um pouco antes da próxima ação."
    ));
    state.tick += crate::hiding::SKILL_DELAY_TICKS;
    state.handle_use_skill(hider_session, 1).await;
    assert!(said(&drain(&mut rx), "Essa skill não se usa por si só."));

    // A step shows the hider again, to the watcher too.
    state
        .handle_move_request(hider_session, Direction::North, false, 0)
        .await;
    assert!(state.world.hidden(hider).is_none());
    assert!(drain(&mut rx).iter().any(|(session, packet)| *session
        == watcher_session
        && matches!(packet, ServerPacket::MobileIncoming { serial, .. } if *serial == hider)));

    // Nobody hides from someone fighting them close by.
    state.tick += crate::hiding::SKILL_DELAY_TICKS;
    state
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: watcher,
            target: Some(hider),
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.handle_use_skill(hider_session, skill).await;
    assert!(state.world.hidden(hider).is_none());
    assert!(said(&drain(&mut rx), "Agora não dá para se esconder."));

    // Out of the fight it hides again, and war mode shows it.
    state
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: watcher,
            target: None,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.tick += crate::hiding::SKILL_DELAY_TICKS;
    state.handle_use_skill(hider_session, skill).await;
    assert!(state.world.hidden(hider).is_some());
    state.handle_war_mode(hider_session, true).await;
    assert!(state.world.hidden(hider).is_none());
    Ok(())
}

/// RFC-0027 invariant 3 (#162): a player who still sees a mobile after `show_change` gets its
/// `0x77` in the color that player sees, not the one stored on the mobile.
#[tokio::test]
async fn show_change_colors_each_viewer_s_0x77_for_that_viewer() -> Result<(), String> {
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
    let (rogue_session, watcher_session) = (SessionId(3), SessionId(4));
    for (session, name) in [(rogue_session, "Rogue"), (watcher_session, "Lookout")] {
        state
            .handle_login_character(session, name.to_string(), 0)
            .await;
    }
    let rogue = *state
        .session_to_serial
        .get(&rogue_session)
        .ok_or("the rogue is in the world")?;
    let watcher = *state
        .session_to_serial
        .get(&watcher_session)
        .ok_or("the lookout is in the world")?;
    let saw_a_murder = uo_ecsr::SocialRelation::KnownMurders(1);
    state
        .world
        .set_social_relation(watcher, rogue, saw_a_murder)
        .map_err(|e| e.to_string())?;
    let before = state
        .world
        .mobile_snapshot(rogue)
        .map_err(|e| e.to_string())?;
    // The stored value is not what anyone sees, so a packet built from it would be wrong.
    assert_eq!(before.notoriety, uo_types::Notoriety::Innocent);
    let saw: std::collections::BTreeSet<SessionId> =
        state.sessions_seeing(&before).into_iter().collect();
    assert!(saw.contains(&watcher_session));
    while rx.try_recv().is_ok() {}

    state.show_change(rogue, &saw).await;

    let mut colors = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            session,
            packet: ServerPacket::MobileMoving {
                serial, notoriety, ..
            },
        } = command
            && session == watcher_session
            && serial == rogue
        {
            colors.push(notoriety);
        }
    }
    assert_eq!(colors, vec![uo_types::Notoriety::Murderer]);
    Ok(())
}

/// The names `session` is shown over `serial` after it clicked it (`0x09`).
pub(super) async fn names_on_click(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    session: SessionId,
    serial: Serial,
) -> Vec<String> {
    portals::sent(rx);
    state.handle_single_click(session, serial).await;
    portals::sent(rx)
        .into_iter()
        .filter_map(|(to, packet)| match packet {
            ServerPacket::UnicodeMessage {
                serial: over, text, ..
            } if to == session && over == serial => Some(text),
            _ => None,
        })
        .collect()
}

/// dss-client asks the name of each corpse that comes into view, and of each item clicked while
/// tooltips are off: one lying in view is named as a mobile is.
#[tokio::test]
async fn a_click_names_a_corpse_and_an_item_on_the_ground_in_view() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = portals::plaza().await?;
    let me = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    trade::put_in(&mut state, pack, "Apple", 0x09D0, 1)?;
    let lay = |state: &mut ShardState, facet, steps: u16| {
        portals::run(
            state,
            GameCommand::SpawnItem {
                item_type: "Apple".to_string(),
                facet,
                at: Point3D::new(me.pos.x + steps, me.pos.y, me.pos.z),
                amount: 5,
                hue: None,
            },
        )?
        .ok_or("apples")
        .map_err(str::to_string)
    };
    let apples = lay(&mut state, me.facet, DEFAULT_AOI_RANGE)?;
    let far = lay(&mut state, me.facet, DEFAULT_AOI_RANGE + 1)?;
    let elsewhere = lay(&mut state, Facet::Malas, 0)?;
    let rat = portals::run(
        &mut state,
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a rat".to_string(),
            key: Some(RuleKey::of("rat")),
            body: 0x00EE,
            hue: 0,
            facet: me.facet,
            at: me.pos,
            home: me.pos,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }),
    )?
    .ok_or("a rat")?;
    let corpse = portals::run(
        &mut state,
        GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: rat,
            damage: u16::MAX,
        }),
    )?
    .ok_or("a corpse")?;

    let corpse_name = format!("{}a rat", uo_ecsr::CORPSE_NAME_PREFIX);
    for (item, graphic, name) in [
        (apples, 0x09D0, "apple"),
        (corpse, uo_ecsr::CORPSE_GRAPHIC, corpse_name.as_str()),
    ] {
        portals::sent(&mut rx);
        state.handle_single_click(portals::ANN, item).await;
        assert_eq!(
            portals::sent(&mut rx),
            [(
                portals::ANN,
                ServerPacket::UnicodeMessage {
                    serial: item,
                    graphic,
                    msg_type: 0x06,
                    hue: 0x0059,
                    font: 3,
                    lang: "ENU".to_string(),
                    name: name.to_string(),
                    text: name.to_string(),
                }
            )]
        );
    }
    for unseen in [far, elsewhere] {
        let names = names_on_click(&mut state, &mut rx, portals::ANN, unseen).await;
        assert!(names.is_empty(), "{names:?}");
    }
    Ok(())
}

/// A click names what the player carries, what lies in a container it has open and what
/// somebody in sight wears; never what is in a closed container, in a closed bank box, on
/// somebody hidden or out of sight, or on somebody else's cursor.
#[tokio::test]
async fn a_click_names_only_the_items_the_player_can_see() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = portals::plaza().await?;
    for player in [ann, bob] {
        state.ensure_backpack(player);
    }
    let (ann_pack, _) = state.backpack_of(ann).ok_or("Ann's pack")?;
    let (bob_pack, _) = state.backpack_of(bob).ok_or("Bob's pack")?;
    let pouch = trade::put_in(&mut state, ann_pack, "Pouch", 0x0E79, 1)?;
    let carried = trade::put_in(&mut state, pouch, "Apple", 0x09D0, 1)?;
    let bobs = trade::put_in(&mut state, bob_pack, "Pear", 0x0994, 1)?;
    let me = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let chest = portals::run(
        &mut state,
        GameCommand::SpawnItem {
            item_type: "Pouch".to_string(),
            facet: me.facet,
            at: me.pos,
            amount: 1,
            hue: None,
        },
    )?
    .ok_or("a pouch on the ground")?;
    let inside = trade::put_in(&mut state, chest, "Plum", 0x09D2, 1)?;
    let wear = |state: &mut ShardState, mobile, layer, graphic| {
        portals::run(
            state,
            GameCommand::GiveWornItem {
                mobile,
                layer,
                graphic,
                hue: 0,
            },
        )?
        .ok_or_else(|| "worn".to_string())
    };
    let shirt = wear(&mut state, bob, Layer::Shirt, 0x1517)?;
    let bank = wear(&mut state, ann, Layer::Bank, 0x0E7C)?;
    let saved = trade::put_in(&mut state, bank, "Gem", 0x0F10, 1)?;
    let shirt_name = state.world.entity_name(shirt).ok_or("a shirt's name")?;
    let bobs_bank = wear(&mut state, bob, Layer::Bank, 0x0E7C)?;

    let mut check = async |state: &mut ShardState, item, expected: Option<&str>, when: &str| {
        let names = names_on_click(state, &mut rx, portals::ANN, item).await;
        assert_eq!(names, Vec::from_iter(expected), "{when}");
    };
    check(&mut state, carried, Some("apple"), "in a pouch she carries").await;
    check(&mut state, shirt, Some(&shirt_name), "Bob's shirt").await;
    check(&mut state, bobs, None, "in Bob's pack").await;
    check(&mut state, bobs_bank, None, "Bob's bank box").await;
    check(&mut state, inside, None, "in a closed pouch").await;
    state.handle_double_click(portals::ANN, chest, false).await;
    check(&mut state, inside, Some("plum"), "in an open pouch").await;
    check(&mut state, saved, None, "in her closed bank box").await;
    if let Some(ann) = state.sessions.get_mut(&portals::ANN) {
        ann.bank_with = Some(bob);
    }
    check(&mut state, saved, Some("gem"), "in her open bank box").await;

    portals::run(
        &mut state,
        GameCommand::Hide {
            mobile: bob,
            stealth_steps: 0,
        },
    )?;
    check(&mut state, shirt, None, "the shirt of a hidden Bob").await;
    portals::run(
        &mut state,
        GameCommand::Hide {
            mobile: ann,
            stealth_steps: 0,
        },
    )?;
    check(&mut state, carried, Some("apple"), "she hides herself").await;

    // She walks off: her client shuts the pouch past three tiles.
    let go = |state: &mut ShardState, who, steps: u16| {
        let to = Point3D::new(me.pos.x + steps, me.pos.y, me.pos.z);
        let moved = state.world.set_mobile_position(who, me.facet, to);
        moved.map_err(|e| e.to_string())
    };
    for (steps, name) in [(3, Some("plum")), (4, None)] {
        go(&mut state, ann, steps)?;
        let when = format!("in the pouch, {steps} tiles away");
        check(&mut state, inside, name, &when).await;
        // Nor is she shown what is put in it from there on.
        let put = trade::put_in(&mut state, chest, "Fig", 0x09D2, 1)?;
        state.show_in_container(chest, put).await;
        let open = &state.sessions[&portals::ANN].open_containers;
        assert_eq!(open.contains(&chest), name.is_some(), "{when}");
    }

    // Bob is seen again, first out of sight and then with the shirt on his cursor.
    portals::run(&mut state, GameCommand::Reveal { mobile: bob })?;
    go(&mut state, bob, 4 + DEFAULT_AOI_RANGE + 1)?;
    check(&mut state, shirt, None, "Bob's shirt, out of sight").await;
    go(&mut state, bob, 4)?;
    check(&mut state, shirt, Some(&shirt_name), "Bob is back").await;
    let lift = GameCommand::LiftItem {
        mobile: bob,
        item: shirt,
        amount: None,
    };
    portals::run(&mut state, lift)?;
    check(&mut state, shirt, None, "the shirt on Bob's cursor").await;
    Ok(())
}
