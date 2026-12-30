//! Integration tests for `0xBF 0x4E57` (`skills_ext`) capability gating, catalog caching,
//! progressive-discovery state snapshots, GURPS defaults, locks, gains, and decay (RFC-0046
//! Phase C).

use uo_ecsr::SkillValue;
use uo_protocol::{SkillsExtClient, SkillsExtServer, WireSkillState};

use super::*;
use crate::gains::{Difficulty, SKILL_DECAY_CHECK_INTERVAL, SKILL_DECAY_IDLE_TICKS};
use crate::skills_catalog::SkillCatalog;

fn test_state() -> (ShardState, mpsc::Receiver<NetCommand>) {
    let (world, tick) = build_world(None, None, None).unwrap_or_else(|e| panic!("{e}"));
    let (tx, rx) = mpsc::channel(4_096);
    let state = ShardState::new(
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
    (state, rx)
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
async fn skills_ext_streams_catalog_and_caches_by_hash() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let announced = Capabilities::SKILLS_EXT;
    let (mut reader, _) =
        game_login_announcing(shard.local_addr, "Kora", "secret", ver, Some(announced)).await?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::CapabilitiesAccepted {
            accepted: Capabilities::SKILLS_EXT
        }
    );

    send(
        &mut reader,
        &ClientPacket::SkillsExt(SkillsExtClient::RequestCatalog { known_hash: 0 }),
    )
    .await?;

    let mut domains = Vec::new();
    let mut skills = Vec::new();
    let mut catalog_hash = 0;
    let mut received = 0usize;
    let mut expected_chunks = None;

    while expected_chunks.is_none_or(|total| received < total) {
        match reader.read_packet().await? {
            ServerPacket::SkillsExt(SkillsExtServer::CatalogChunk {
                catalog_hash: hash,
                decay_floor_tenths,
                chunk_index,
                chunk_count,
                domains: chunk_domains,
                skills: chunk_skills,
            }) => {
                assert_ne!(hash, 0);
                assert_eq!(
                    decay_floor_tenths,
                    crate::Content::test_embedded().skills.decay_floor_tenths()
                );
                assert_eq!(usize::from(chunk_index), received);
                if catalog_hash == 0 {
                    catalog_hash = hash;
                } else {
                    assert_eq!(hash, catalog_hash);
                }
                expected_chunks = Some(usize::from(chunk_count));
                domains.extend(chunk_domains);
                skills.extend(chunk_skills);
                received += 1;
            }
            other => return Err(format!("expected CatalogChunk, got {other:?}")),
        }
    }

    let usable = ServerPacket::SkillsExt(SkillsExtServer::Usable {
        skills: crate::hiding::USABLE.to_vec(),
    });
    assert_eq!(reader.read_packet().await?, usable);

    let catalog = &crate::Content::test_embedded().skills;
    assert_eq!(domains.len(), catalog.domains().len());
    assert_eq!(skills.len(), catalog.skills().len());
    assert!(skills.iter().any(|s| s.id == 250));
    assert!(skills.iter().any(|s| s.id == 261));

    // Re-requesting with the received hash returns CatalogUpToDate instead of chunks.
    send(
        &mut reader,
        &ClientPacket::SkillsExt(SkillsExtClient::RequestCatalog {
            known_hash: catalog_hash,
        }),
    )
    .await?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::SkillsExt(SkillsExtServer::CatalogUpToDate { catalog_hash })
    );
    assert_eq!(reader.read_packet().await?, usable);

    drop(reader);
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn skills_ext_progressive_state_defaults_locks_gains_and_decay() -> Result<(), String> {
    let (mut state, mut rx) = test_state();
    let session = SessionId(7);
    state.sessions.entry(session).or_default().capabilities = Capabilities::SKILLS_EXT;
    state
        .handle_login_character(session, "Aldo".to_string(), 0)
        .await;
    let mobile = *state.session_to_serial.get(&session).ok_or("logged in")?;

    // Set sparse skills: espadas_1m (0) = 800, espadas_2m (1) = 0 with Lock Down (so it appears
    // in sparse state with effective = 400 from espadas_1m), and skill 250 = 850 (for decay).
    let mut initial = state.world.skills_of(mobile).map_err(|e| e.to_string())?;
    initial.set(
        0,
        SkillValue {
            base: 800,
            lock: SkillLock::Up,
            peak_base: 800,
            last_used_tick: 100,
        },
    );
    initial.set(1, SkillValue::new(0, SkillLock::Down));
    initial.set(
        250,
        SkillValue {
            base: 850,
            lock: SkillLock::Up,
            peak_base: 850,
            last_used_tick: 100,
        },
    );
    state
        .world
        .set_skills(mobile, initial)
        .map_err(|e| e.to_string())?;
    let _ = drain_sent(&mut rx);

    // RequestState returns only the 3 sparse entries ("Minhas Skills"), with GURPS effective.
    state
        .handle_skills_ext(session, SkillsExtClient::RequestState)
        .await;
    let sent = drain_sent(&mut rx);
    assert_eq!(sent.len(), 1);
    let ServerPacket::SkillsExt(SkillsExtServer::StateSnapshot { entries }) = &sent[0].1 else {
        return Err(format!("expected StateSnapshot, got {:?}", sent[0].1));
    };
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries[1],
        WireSkillState {
            id: 1,
            base: 0,
            effective: 400,
            peak_base: 0,
            cap: SKILL_CAP,
            lock: SkillLock::Down,
        }
    );

    // Legacy 0x34 StatusRequest::Skills also projects sparse StateSnapshot when SKILLS_EXT is on.
    state
        .handle_status_request(session, StatusRequest::Skills, mobile)
        .await;
    let sent = drain_sent(&mut rx);
    assert!(matches!(
        &sent[..],
        [(_, ServerPacket::SkillsExt(SkillsExtServer::StateSnapshot { entries }))] if entries.len() == 3
    ));

    // SetLock on extended skill 250 updates lock and answers with StateDelta (never 0x3A).
    state
        .handle_skills_ext(
            session,
            SkillsExtClient::SetLock {
                skill: 250,
                lock: SkillLock::Locked,
            },
        )
        .await;
    let sent = drain_sent(&mut rx);
    assert_eq!(sent.len(), 1);
    assert!(matches!(
        &sent[0].1,
        ServerPacket::SkillsExt(SkillsExtServer::StateDelta { entries })
            if entries == &[WireSkillState {
                id: 250,
                base: 850,
                effective: 850,
                peak_base: 850,
                cap: SKILL_CAP,
                lock: SkillLock::Locked,
            }]
    ));

    // Gain on extended skill 251 (novice -> sure gain) emits StateDelta, never 0x3A.
    state.tick = 101;
    let _ = state
        .use_skill(
            mobile,
            251,
            Difficulty::Direct {
                chance: 5_000,
                success: true,
            },
        )
        .await;
    let sent = drain_sent(&mut rx);
    assert!(
        sent.iter()
            .all(|(_, pkt)| !matches!(pkt, ServerPacket::SkillUpdate { .. })),
        "SKILLS_EXT client must not receive legacy 0x3A SkillUpdate: {sent:?}"
    );
    assert!(
        sent.iter().any(|(_, pkt)| matches!(
            pkt,
            ServerPacket::SkillsExt(SkillsExtServer::StateDelta { entries })
                if entries.iter().any(|e| e.id == 251 && e.base > 0)
        )),
        "expected StateDelta for gained skill 251: {sent:?}"
    );

    // Decay on idle extended skill 250 emits StateDelta with peak_base > base.
    state.tick = (100 + SKILL_DECAY_IDLE_TICKS).div_ceil(SKILL_DECAY_CHECK_INTERVAL)
        * SKILL_DECAY_CHECK_INTERVAL;
    state.run_skill_decay().await;
    let sent = drain_sent(&mut rx);
    assert!(
        sent.iter()
            .all(|(_, pkt)| !matches!(pkt, ServerPacket::SkillUpdate { .. })),
        "SKILLS_EXT client must not receive legacy 0x3A SkillUpdate on decay: {sent:?}"
    );
    assert!(
        sent.iter().any(|(_, pkt)| matches!(
            pkt,
            ServerPacket::SkillsExt(SkillsExtServer::StateDelta { entries })
                if entries.iter().any(|e| e.id == 250 && e.base == 849 && e.peak_base == 850)
        )),
        "expected StateDelta for decayed skill 250: {sent:?}"
    );

    // Raising trunk espadas_1m (0) propagates effective delta to tracked specialty espadas_2m (1).
    let before = state.world.skills_of(mobile).map_err(|e| e.to_string())?;
    let mut after = before.clone();
    after.set_base(0, 802);
    state
        .world
        .set_skills(mobile, after.clone())
        .map_err(|e| e.to_string())?;
    state.send_skills_ext_delta(session, &before, &after).await;
    let sent = drain_sent(&mut rx);
    assert!(
        sent.iter().any(|(_, pkt)| matches!(
            pkt,
            ServerPacket::SkillsExt(SkillsExtServer::StateDelta { entries })
                if entries.iter().any(|e| e.id == 0 && e.base == 802)
                    && entries.iter().any(|e| e.id == 1 && e.base == 0 && e.effective == 401)
        )),
        "expected StateDelta propagating trunk effective change to specialty 1: {sent:?}"
    );
    Ok(())
}

/// What the shard calls usable is what it does something for, by its catalog id.
#[tokio::test]
async fn only_what_is_usable_does_something_when_asked() -> Result<(), String> {
    let (mut state, mut rx) = test_state();
    let session = SessionId(9);
    state.sessions.entry(session).or_default().capabilities = Capabilities::SKILLS_EXT;
    state
        .handle_login_character(session, "Caio".to_string(), 0)
        .await;
    assert!(crate::hiding::USABLE.is_sorted());
    for skill in crate::Content::test_embedded().skills.skills() {
        let _ = drain_sent(&mut rx);
        state.tick += crate::hiding::SKILL_DELAY_TICKS;
        let id = skill.id;
        state
            .handle_skills_ext(session, SkillsExtClient::UseSkill { skill: id })
            .await;
        let sent = drain_sent(&mut rx);
        assert!(!sent.is_empty(), "{} says nothing at all", skill.name);
        let refused = sent.iter().any(|(_, packet)| {
            matches!(packet, ServerPacket::UnicodeMessage { text, .. }
                if text == "Essa skill não se usa por si só.")
        });
        let usable = crate::hiding::USABLE.contains(&id);
        assert_eq!(refused, !usable, "{}", skill.name);
    }
    Ok(())
}

#[tokio::test]
async fn vanilla_client_stays_on_legacy_0x3a_and_ignores_skills_ext() -> Result<(), String> {
    let (mut state, mut rx) = test_state();
    let session = SessionId(8);
    state.sessions.entry(session).or_default().capabilities = Capabilities::NONE;
    state
        .handle_login_character(session, "Beto".to_string(), 0)
        .await;
    let mobile = *state.session_to_serial.get(&session).ok_or("logged in")?;
    let _ = drain_sent(&mut rx);

    // 0x34 StatusRequest::Skills still sends legacy 58-entry 0x3A list.
    state
        .handle_status_request(session, StatusRequest::Skills, mobile)
        .await;
    let sent = drain_sent(&mut rx);
    assert!(matches!(
        &sent[..],
        [(_, ServerPacket::SkillList { skills })] if skills.len() == SKILL_COUNT
    ));

    // Incoming 0xBF 0x4E57 requests from vanilla client are silently ignored.
    state
        .handle_skills_ext(session, SkillsExtClient::RequestCatalog { known_hash: 0 })
        .await;
    state
        .handle_skills_ext(session, SkillsExtClient::RequestState)
        .await;
    state
        .handle_skills_ext(
            session,
            SkillsExtClient::SetLock {
                skill: 250,
                lock: SkillLock::Locked,
            },
        )
        .await;
    assert!(drain_sent(&mut rx).is_empty());
    assert_eq!(
        state
            .world
            .skills_of(mobile)
            .map_err(|e| e.to_string())?
            .get(250)
            .lock,
        SkillLock::Up
    );

    // Legacy 0x3A lock request for id >= 58 is rejected without SKILLS_EXT.
    state.handle_skill_lock(session, 250, SkillLock::Down).await;
    assert!(drain_sent(&mut rx).is_empty());
    assert_eq!(
        state
            .world
            .skills_of(mobile)
            .map_err(|e| e.to_string())?
            .get(250)
            .lock,
        SkillLock::Up
    );
    Ok(())
}
