//! Arms Lore used from the skill window (RFC-0015 §6).

use super::*;
use uo_protocol::LocalizedMessage;

use crate::arms_lore::{ARMS_LORE, ARMS_LORE_DELAY_TICKS};

#[tokio::test]
async fn arms_lore_tells_how_hard_a_weapon_hits_and_that_a_person_is_neither() -> Result<(), String>
{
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
    skills.0[usize::from(ARMS_LORE)].base = 1000;
    state
        .world
        .set_skills(reader, skills)
        .map_err(|e| e.to_string())?;
    let pack = state.worn_backpack(reader).ok_or("a backpack")?;
    let sword = state
        .world
        .spawn_item("a broadsword", None, Some(0x0F5E))
        .map_err(|e| e.to_string())?;
    state
        .world
        .put_in_container(sword, pack)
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

    let study = async |state: &mut ShardState, rx: &mut mpsc::Receiver<NetCommand>, what| {
        state.tick += ARMS_LORE_DELAY_TICKS;
        state
            .handle_use_skill(reader_session, u16::from(ARMS_LORE))
            .await;
        let sent = drain(rx);
        let cursor = cursor_of(&sent);
        assert_eq!(clilocs(&sent), vec![(Serial::MINUS_ONE, 500_349)]);
        if let Some(cursor) = cursor {
            state
                .handle_target_response(reader_session, pick(cursor, what))
                .await;
        }
        clilocs(&drain(rx))
    };

    // A master tells a broadsword in the pack hits like a one-handed blade of mean 17.
    assert_eq!(
        study(&mut state, &mut rx, sword).await,
        vec![(Serial::MINUS_ONE, 1_038_220 + 4 * 9)]
    );
    // Another player is neither weapon nor armor.
    assert_eq!(
        study(&mut state, &mut rx, subject).await,
        vec![(Serial::MINUS_ONE, 500_352)]
    );
    Ok(())
}
