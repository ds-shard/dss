//! The Labyrinth's cycle (RFC-0033 §2): opening a cycle, its portals, entering and the first
//! floor's expulsion go through `apply_command`, are logged, and replay with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

#[tokio::test]
async fn a_labyrinth_cycle_replays_without_divergence() -> Result<(), String> {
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
    let plaza = Point3D::new(1495, 1629, 10);
    let apply = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let explorer = apply(
        &mut state,
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "an explorer".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: plaza,
            home: plaza,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }),
    )?
    .ok_or("explorer")?;
    state.run_tick(0.05).await;

    let start = GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
        cycle_id: 1,
        plaza: Facet::Felucca,
        blue_at: Point3D::new(plaza.x + 1, plaza.y, plaza.z),
        red_at: Point3D::new(plaza.x + 3, plaza.y, plaza.z),
        floor1_seed: 0,
    });
    apply(&mut state, start.clone())?.ok_or("the cycle")?;
    assert_eq!(
        state.apply_command(start),
        Err(CommandRejection::Failed),
        "one cycle at a time"
    );
    let gate = |state: &ShardState, kind| {
        state
            .world
            .portal_gates()
            .into_iter()
            .find(|(_, gate)| gate.kind == kind)
            .map(|(serial, _)| serial)
            .ok_or_else(|| format!("no {kind:?} portal"))
    };
    let red = gate(&state, uo_ecsr::PortalKind::Red)?;
    let blue = gate(&state, uo_ecsr::PortalKind::Blue)?;
    let through_red = GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
        mobile: explorer,
        portal: red,
        dest_pos: Point3D::new(20, 20, 0),
    });
    assert_eq!(
        state.apply_command(through_red),
        Err(CommandRejection::Failed),
        "the Red portal waits"
    );
    apply(
        &mut state,
        GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
            mobile: explorer,
            portal: blue,
            dest_pos: Point3D::new(20, 20, 0),
        }),
    )?;
    apply(
        &mut state,
        GameCommand::Labyrinth(LabyrinthCmd::SetPortalState {
            portal: blue,
            open: false,
        }),
    )?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let expel = GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
        facet: floor,
        to_facet: Facet::Felucca,
        to_pos: plaza,
    });
    assert_eq!(
        state.apply_command(expel.clone()),
        Err(CommandRejection::Failed),
        "the first floor closes two hours in"
    );
    // Log this tick's commands before the clock jumps two hours. The portal clock reopens
    // the Blue portal closed by hand inside its window (RFC-0033 §4.3).
    state.run_tick(0.05).await;
    assert_eq!(
        state.world.portal_gate(blue).map(|gate| gate.open),
        Some(true)
    );
    state.tick += uo_ecsr::FLOOR1_EXPULSION_TICKS;
    apply(&mut state, expel)?;
    state.run_tick(0.05).await;

    assert_eq!(state.world.active_cycle(), None);
    assert!(state.world.portal_gates().is_empty());
    assert_eq!(
        state.world.cycle_entry(explorer).map(|entry| entry.portal),
        Some(uo_ecsr::PortalKind::Blue),
        "a creature stays on the floor with its entry"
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
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(report.commands, 9, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

#[test]
fn cycle_place_binding_round_trips_the_embedded_cavern_plan() -> Result<(), String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let path = crate::plans::path_of("crystal_cavern");
    let content = crate::Content::test_embedded();
    let source = content.text(&path).ok_or("the cavern")?;
    let hash = crate::plans::key_of(source);
    db.save_place_document(hash, "floor", "crystal_cavern", source)
        .map_err(|e| e.to_string())?;
    db.bind_cycle_place(1, 1, hash).map_err(|e| e.to_string())?;
    let (loaded_hash, id, loaded_source) = db
        .load_cycle_place(1, 0, 1)
        .map_err(|e| e.to_string())?
        .ok_or("cycle 1 floor 1 binding missing")?;
    assert_eq!(loaded_hash, hash);
    assert_eq!(id, "crystal_cavern");
    let from_db = crate::plans::rock_plan("crystal_cavern", &loaded_source)?;
    let embedded = crate::cavern::embedded().plan();
    assert_eq!(from_db.manifest_hash(), embedded.manifest_hash());
    Ok(())
}
