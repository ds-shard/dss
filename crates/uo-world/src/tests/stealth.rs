//! Stealth and Detecting Hidden from the skill window (RFC-0015 §6).

use super::*;
use uo_protocol::LocalizedMessage;

use crate::hiding::{HIDING, SKILL_DELAY_TICKS};
use crate::stealth::{DETECT_DELAY_TICKS, DETECTING_HIDDEN, STEALTH, STEALTH_DELAY_TICKS};

#[tokio::test]
async fn a_stealther_walks_hidden_until_it_runs_and_a_searcher_finds_it() -> Result<(), String> {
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
    let (thief_session, guard_session) = (SessionId(9), SessionId(10));
    state.sessions.entry(thief_session).or_default().account = Some(7);
    state.sessions.entry(guard_session).or_default().account = Some(8);
    state
        .handle_create_character(thief_session, creation("Shade"))
        .await;
    state
        .handle_create_character(guard_session, creation("Lookout"))
        .await;
    let thief = *state
        .session_to_serial
        .get(&thief_session)
        .ok_or("the thief is in the world")?;
    let guard = *state
        .session_to_serial
        .get(&guard_session)
        .ok_or("the guard is in the world")?;
    for (mobile, skill, base) in [
        (thief, HIDING, 1000),
        (thief, STEALTH, 1000),
        (guard, DETECTING_HIDDEN, 1000),
    ] {
        let mut skills = state.world.skills_of(mobile).map_err(|e| e.to_string())?;
        skills.0[usize::from(skill)].base = base;
        state
            .world
            .set_skills(mobile, skills)
            .map_err(|e| e.to_string())?;
    }
    let drain = |rx: &mut mpsc::Receiver<NetCommand>, to: SessionId| {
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
    let clilocs = |sent: &[ServerPacket]| -> Vec<u32> {
        sent.iter()
            .filter_map(|packet| match packet {
                ServerPacket::LocalizedMessage(LocalizedMessage { number, .. }) => Some(*number),
                _ => None,
            })
            .collect()
    };
    while rx.try_recv().is_ok() {}

    // Stealth needs hiding first.
    state
        .handle_use_skill(thief_session, u16::from(STEALTH))
        .await;
    assert_eq!(clilocs(&drain(&mut rx, thief_session)), vec![502_725]);
    state.tick += STEALTH_DELAY_TICKS;

    // Hidden, the thief moves quietly: ten steps at 100.0 Stealth.
    state
        .handle_use_skill(thief_session, u16::from(HIDING))
        .await;
    assert!(state.world.hidden(thief).is_some());
    state.tick += SKILL_DELAY_TICKS;
    while rx.try_recv().is_ok() {}
    state
        .handle_use_skill(thief_session, u16::from(STEALTH))
        .await;
    assert_eq!(clilocs(&drain(&mut rx, thief_session)), vec![502_730]);
    assert_eq!(
        state.world.hidden(thief).map(|hidden| hidden.stealth_steps),
        Some(10)
    );

    // A walked step spends one; a run shows the thief.
    state
        .handle_move_request(thief_session, Direction::North, false, 0)
        .await;
    assert_eq!(
        state.world.hidden(thief).map(|hidden| hidden.stealth_steps),
        Some(9)
    );
    state
        .handle_move_request(thief_session, Direction::North, true, 1)
        .await;
    assert!(state.world.hidden(thief).is_none());

    // Hidden again, a worse hider is found by a master searching where it stands.
    state.tick += STEALTH_DELAY_TICKS;
    state
        .handle_use_skill(thief_session, u16::from(HIDING))
        .await;
    assert!(state.world.hidden(thief).is_some());
    let mut skills = state.world.skills_of(thief).map_err(|e| e.to_string())?;
    skills.0[usize::from(HIDING)].base = 800;
    state
        .world
        .set_skills(thief, skills)
        .map_err(|e| e.to_string())?;
    while rx.try_recv().is_ok() {}
    state
        .handle_use_skill(guard_session, u16::from(DETECTING_HIDDEN))
        .await;
    let sent = drain(&mut rx, guard_session);
    assert_eq!(clilocs(&sent), vec![500_819]);
    let cursor = sent
        .iter()
        .find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, ground, .. } if *ground => Some(*cursor),
            _ => None,
        })
        .ok_or("a ground cursor")?;
    let at = state
        .world
        .mobile_snapshot(thief)
        .map_err(|e| e.to_string())?
        .pos;
    state
        .handle_target_response(
            guard_session,
            ClientPacket::TargetResponse {
                cursor_type: uo_protocol::TARGET_GROUND,
                cursor,
                flags: 0,
                serial: Serial(0),
                x: at.x,
                y: at.y,
                z: at.z,
                graphic: 0,
            },
        )
        .await;
    assert!(state.world.hidden(thief).is_none());
    assert!(clilocs(&drain(&mut rx, thief_session)).contains(&500_814));

    // Searching again waits thirty seconds; with nobody hidden there it finds nothing.
    state
        .handle_use_skill(guard_session, u16::from(DETECTING_HIDDEN))
        .await;
    assert!(clilocs(&drain(&mut rx, guard_session)).is_empty());
    state.tick += DETECT_DELAY_TICKS;
    state
        .handle_use_skill(guard_session, u16::from(DETECTING_HIDDEN))
        .await;
    let sent = drain(&mut rx, guard_session);
    let cursor = sent
        .iter()
        .find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        })
        .ok_or("a cursor")?;
    state
        .handle_target_response(
            guard_session,
            ClientPacket::TargetResponse {
                cursor_type: uo_protocol::TARGET_OBJECT,
                cursor,
                flags: 0,
                serial: guard,
                x: 0,
                y: 0,
                z: 0,
                graphic: 0,
            },
        )
        .await;
    assert_eq!(clilocs(&drain(&mut rx, guard_session)), vec![500_817]);
    Ok(())
}
