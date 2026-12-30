//! The Flecs systems' plans (RFC-0033 §4.3): what `progress` queues is applied as logged
//! commands, so a replay re-runs them with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

#[tokio::test]
async fn planned_wakes_and_portal_ticks_are_logged_and_replay() -> Result<(), String> {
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
    let at = Point3D::new(1495, 1629, 10);
    let apply = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let ann = apply(
        &mut state,
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "Ann".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }),
    )?
    .ok_or("ann")?;
    let now = state.tick;
    apply(
        &mut state,
        GameCommand::Combat(CombatCmd::KnockoutMobile {
            mobile: ann,
            attacker: None,
            wake_tick: now + 3,
        }),
    )?;
    apply(
        &mut state,
        GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
            cycle_id: 1,
            plaza: Facet::Felucca,
            blue_at: Point3D::new(at.x + 1, at.y, at.z),
            red_at: Point3D::new(at.x + 3, at.y, at.z),
            floor1_seed: 0,
        }),
    )?;
    for _ in 0..4 {
        state.run_tick(0.05).await;
    }
    assert_eq!(state.world.downed(ann), None, "Ann woke by herself");
    // Jump to the tick before the Blue portal's closing tick: the portal clock closes it
    // there, so the command is logged on the closing tick itself.
    let blue = state
        .world
        .portal_gates()
        .first()
        .map(|(_, gate)| *gate)
        .ok_or("blue")?;
    assert!(
        blue.open,
        "the Blue portal opened with the cycle and stayed open"
    );
    state.tick = blue.closes_tick - 1;
    state.run_tick(0.05).await;
    let open: Vec<bool> = state
        .world
        .portal_gates()
        .into_iter()
        .map(|(_, gate)| gate.open)
        .collect();
    assert_eq!(
        open,
        [false, false],
        "the Blue portal closed; the Red one waits"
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
    assert_eq!(
        report.commands, 5,
        "spawn, knockout, cycle, wake, close: {report}"
    );
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}
