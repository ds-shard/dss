//! The fragment stone that reads the past (RFC-0033 §3.2).

use super::*;

/// A new explorer finds a fragment stone in its pack. Reading it spends a charge through a
/// logged `InspectFragmentStone` and shows what the op-log holds about the tiles around the
/// reader: someone who hid next to it is seen, someone who hid after walking far off is not.
/// A spent stone shows nothing.
#[tokio::test]
async fn a_fragment_stone_shows_what_happened_nearby() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        ShardConfig {
            explorers: true,
            ..ShardConfig::default()
        },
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
        .handle_create_character(session, creation("Ann"))
        .await;
    let ann = *state
        .session_to_serial
        .get(&session)
        .ok_or("Ann is in the world")?;
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let stone = state
        .world
        .items_in_container(pack)
        .unwrap_or_default()
        .into_iter()
        .find(|&item| state.world.fragment_stone(item).is_some())
        .ok_or("a new explorer carries a fragment stone")?;
    let charges = |state: &ShardState| state.world.fragment_stone(stone).map(|s| s.charges);
    assert_eq!(charges(&state), Some(crate::fragment::STARTER_CHARGES));

    let character = |state: &mut ShardState, name: &str| {
        state
            .apply_command(GameCommand::CreateCharacter {
                account: 8,
                slot: 0,
                name: name.to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| format!("{name} is created"))
    };
    let bob = character(&mut state, "Bob")?;
    let cid = character(&mut state, "Cid")?;
    let here = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    state
        .world
        .set_mobile_position(bob, here.facet, here.pos)
        .map_err(|e| e.to_string())?;
    let far = Point3D::new(here.pos.x + 40, here.pos.y, here.pos.z);
    state
        .world
        .set_mobile_position(cid, here.facet, far)
        .map_err(|e| e.to_string())?;
    for mobile in [bob, cid] {
        state
            .apply_command(GameCommand::Hide {
                mobile,
                stealth_steps: 0,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    state.run_tick(0.05).await;

    let said = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut lines = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send {
                session: to,
                packet: ServerPacket::UnicodeMessage { text, .. },
            } = command
                && to == session
            {
                lines.push(text);
            }
        }
        lines
    };
    let _ = said(&mut rx);
    assert!(state.use_item(session, stone).await);
    let lines = said(&mut rx);
    assert_eq!(
        lines,
        [
            "The stone shows what happened here:",
            "[moments ago] Bob vanished from sight."
        ],
        "Cid hid out of the stone's reach"
    );
    assert_eq!(charges(&state), Some(crate::fragment::STARTER_CHARGES - 1));
    state.run_tick(0.05).await;
    let logged = state
        .db
        .as_ref()
        .ok_or("a database")?
        .commands_after(0)
        .map_err(|e| e.to_string())?;
    assert!(logged.iter().any(|c| matches!(
        c.record.command,
        GameCommand::InspectFragmentStone { mobile, stone: read, .. } if mobile == ann && read == stone
    )));

    state
        .apply_command(GameCommand::ChargeFragmentStone {
            item: stone,
            charges: 0,
            lookback_ticks: crate::fragment::LOOKBACK_TICKS,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert!(state.use_item(session, stone).await);
    assert_eq!(said(&mut rx), ["The stone is spent."]);
    Ok(())
}
