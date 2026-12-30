//! The first floor closes by itself (RFC-0033 §2.2): two hours into the cycle the shard's
//! clock expels everyone on floor 1 to the Blue portal's tile, the cycle ends, and the logged
//! expulsion replays with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

#[tokio::test]
async fn the_clock_expels_the_first_floor_and_ends_the_cycle() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(256);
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
    let apply = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let ann = apply(
        &mut state,
        GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        },
    )?
    .ok_or("a character")?;
    let (plaza, at) = state.config.spawn;
    let blue_at = Point3D::new(at.x + 1, at.y, at.z);
    apply(
        &mut state,
        GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
            cycle_id: 1,
            plaza,
            blue_at,
            red_at: Point3D::new(at.x + 3, at.y, at.z),
            floor1_seed: 0,
        }),
    )?;
    let blue = state
        .world
        .portal_gates()
        .into_iter()
        .find(|(_, gate)| gate.kind == uo_ecsr::PortalKind::Blue)
        .map(|(serial, gate)| (serial, gate.opens_tick))
        .ok_or("the Blue portal")?;
    apply(
        &mut state,
        GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
            mobile: ann,
            portal: blue.0,
            dest_pos: Point3D::new(20, 20, 0),
        }),
    )?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    assert_eq!(state.world.mobile_snapshot(ann).map(|s| s.facet), Ok(floor));
    state.run_tick(0.05).await;

    // The tick before the expulsion: the planned command lands on the expulsion tick itself.
    state.tick = blue.1 + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    let back = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        (back.facet, back.pos),
        (plaza, blue_at),
        "back at the Blue portal"
    );
    assert_eq!(state.world.active_cycle(), None, "the cycle is over");
    assert!(
        state.world.portal_gates().is_empty(),
        "its portals are gone"
    );
    state.run_tick(0.05).await;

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
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}
