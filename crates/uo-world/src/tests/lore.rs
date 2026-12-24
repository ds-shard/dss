//! Lore skills used from the skill window (RFC-0015 §6): Anatomy and Evaluating Intelligence.

use super::*;
use uo_ecsr::{Stats, Vitals};
use uo_protocol::LocalizedMessage;

use crate::lore::{EVALUATING_INTELLIGENCE, LORE_DELAY_TICKS};

#[tokio::test]
async fn a_master_sizes_up_another_player_and_a_novice_learns_by_trying() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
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
    let (reader_session, subject_session) = (SessionId(9), SessionId(10));
    state.sessions.entry(reader_session).or_default().account = Some(7);
    state.sessions.entry(subject_session).or_default().account = Some(8);
    state
        .handle_create_character(reader_session, creation("Healer"))
        .await;
    state
        .handle_create_character(subject_session, creation("Brute"))
        .await;
    let reader = *state
        .session_to_serial
        .get(&reader_session)
        .ok_or("the reader is in the world")?;
    let subject = *state
        .session_to_serial
        .get(&subject_session)
        .ok_or("the subject is in the world")?;
    let mut skills = state.world.skills_of(reader).map_err(|e| e.to_string())?;
    skills.0[usize::from(crate::gains::ANATOMY)].base = 1000;
    skills.0[usize::from(EVALUATING_INTELLIGENCE)].base = 1000;
    state
        .world
        .set_skills(reader, skills)
        .map_err(|e| e.to_string())?;
    state
        .world
        .set_stats(
            subject,
            Stats {
                str_val: 73,
                dex_val: 41,
                int_val: 35,
            },
        )
        .map_err(|e| e.to_string())?;
    state
        .world
        .set_vitals(
            subject,
            Vitals {
                stam: 50,
                mana: 20,
                ..Vitals::default()
            },
        )
        .map_err(|e| e.to_string())?;
    let drain = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut sent = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send { session, packet } = command
                && session == reader_session
            {
                sent.push(packet);
            }
        }
        sent
    };
    let clilocs = |sent: &[ServerPacket]| -> Vec<(Serial, u32)> {
        sent.iter()
            .filter_map(|packet| match packet {
                ServerPacket::LocalizedMessage(LocalizedMessage { serial, number, .. }) => {
                    Some((*serial, *number))
                }
                _ => None,
            })
            .collect()
    };
    let cursor_of = |sent: &[ServerPacket]| {
        sent.iter().find_map(|packet| match packet {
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
    drain(&mut rx);

    // Anatomy at 100.0 reads strength, dexterity and stamina with no margin.
    state.handle_use_skill(reader_session, 1).await;
    let sent = drain(&mut rx);
    assert_eq!(clilocs(&sent), vec![(Serial::MINUS_ONE, 500_321)]);
    let cursor = cursor_of(&sent).ok_or("a target cursor")?;
    state
        .handle_target_response(reader_session, pick(cursor, subject))
        .await;
    assert_eq!(
        clilocs(&drain(&mut rx)),
        vec![(subject, 1_038_045 + 7 * 11 + 4), (subject, 1_038_303 + 5)]
    );

    // A second use waits a second.
    state.handle_use_skill(reader_session, 1).await;
    assert!(cursor_of(&drain(&mut rx)).is_none());
    state.tick += LORE_DELAY_TICKS;

    // Evaluating Intelligence at 100.0 reads his intelligence and mana.
    state
        .handle_use_skill(reader_session, u16::from(EVALUATING_INTELLIGENCE))
        .await;
    let cursor = cursor_of(&drain(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(reader_session, pick(cursor, subject))
        .await;
    assert_eq!(
        clilocs(&drain(&mut rx)),
        vec![(subject, 1_038_169 + 3), (subject, 1_038_202 + 2)]
    );

    // Oneself, and someone too far away, get ModernUO's answers.
    state.tick += LORE_DELAY_TICKS;
    state.handle_use_skill(reader_session, 1).await;
    let cursor = cursor_of(&drain(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(reader_session, pick(cursor, reader))
        .await;
    assert_eq!(clilocs(&drain(&mut rx)), vec![(reader, 500_324)]);
    let me = state
        .world
        .mobile_snapshot(reader)
        .map_err(|e| e.to_string())?;
    let far = state
        .world
        .spawn_mobile(
            "Wanderer",
            Some("Human"),
            me.facet,
            Point3D::new(me.pos.x + 20, me.pos.y, me.pos.z),
            None,
        )
        .map_err(|e| e.to_string())?;
    state.tick += LORE_DELAY_TICKS;
    state.handle_use_skill(reader_session, 1).await;
    let cursor = cursor_of(&drain(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(reader_session, pick(cursor, far))
        .await;
    assert_eq!(clilocs(&drain(&mut rx)), vec![(Serial::MINUS_ONE, 500_446)]);

    // A novice fails, and learns from the try.
    let mut skills = state.world.skills_of(reader).map_err(|e| e.to_string())?;
    skills.0[usize::from(crate::gains::ANATOMY)].base = 0;
    state
        .world
        .set_skills(reader, skills)
        .map_err(|e| e.to_string())?;
    state.tick += LORE_DELAY_TICKS;
    state.handle_use_skill(reader_session, 1).await;
    let cursor = cursor_of(&drain(&mut rx)).ok_or("a target cursor")?;
    state
        .handle_target_response(reader_session, pick(cursor, subject))
        .await;
    let sent = drain(&mut rx);
    assert_eq!(clilocs(&sent), vec![(subject, 1_042_666)]);
    assert!(
        sent.iter()
            .any(|packet| matches!(packet, ServerPacket::SkillUpdate { .. }))
    );
    let anatomy = state
        .world
        .skills_of(reader)
        .ok()
        .and_then(|skills| skills.get(crate::gains::ANATOMY))
        .map_or(0, |value| value.base);
    assert!((1..=4).contains(&anatomy), "anatomy rose to {anatomy}");
    Ok(())
}
