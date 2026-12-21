//! The Labyrinth on the shard (RFC-0033 §2.2): a cycle opens by itself on the plaza, a step
//! onto the open Blue portal takes a player to the first floor, and the floor's expulsion
//! brings it back to the Blue portal's tile; the whole run replays with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::replay::replay;

#[tokio::test]
async fn a_player_walks_into_the_labyrinth_and_is_cast_back_out() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(65_536);
    let mut config = ShardConfig::default();
    let (facet, at) = config.spawn;
    let blue_at = Point3D::new(at.x + 3, at.y, at.z);
    config.labyrinth = Some(LabyrinthPlaza {
        facet,
        blue_at,
        red_at: Point3D::new(at.x + 6, at.y, at.z),
    });
    let mut state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a character")?;
    let session = SessionId(9);
    state.serial_to_session.insert(ann, session);
    state.session_to_serial.insert(session, ann);
    state.run_tick(0.05).await;
    assert!(
        state.world.active_cycle().is_some(),
        "a cycle opened by itself"
    );

    state
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet,
            to: blue_at,
        })
        .map_err(|e| format!("{e:?}"))?;
    let on_portal = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let (in_view, items) = (
        state.others_in_view(&on_portal),
        state.items_in_view(&on_portal),
    );
    assert!(
        state
            .take_portal(session, ann, &on_portal, &in_view, &items)
            .await,
        "the open Blue portal takes her"
    );
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    assert_eq!(state.world.mobile_snapshot(ann).map(|s| s.facet), Ok(floor));
    state.run_tick(0.05).await;

    let opened = state
        .world
        .active_cycle()
        .map(|(_, c)| c.start_tick)
        .ok_or("cycle")?;
    state.tick = opened + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    let back = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        (back.facet, back.pos),
        (facet, blue_at),
        "cast back to the plaza"
    );
    state.run_tick(0.05).await;
    assert!(
        state.world.active_cycle().is_some(),
        "the next cycle opened"
    );

    let source = state
        .db
        .as_ref()
        .ok_or("a database")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}
