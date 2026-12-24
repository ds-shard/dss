//! The Labyrinth's second floor (RFC-0033 §2.2): the first floor's ways down open an hour into
//! the cycle, whoever takes one stays below after the first floor closes, and the second floor
//! sends them back to the plaza three hours in, before the next cycle's ways down open; the
//! whole run replays with no divergence.

use super::portals::{ANN, both_below, plaza, run, sent};
use super::*;
use crate::command::CommandRules;
use crate::floor2::{DESCENTS_OPEN, FLOOR2_HOME};
use crate::replay::replay;
use uo_ecsr::PortalKind;

/// The ways down standing now, with whether each is open.
fn ways_down(state: &ShardState) -> Vec<(Serial, bool)> {
    let gates = state.world.portal_gates().into_iter();
    gates
        .filter(|(_, gate)| gate.kind == PortalKind::Descent)
        .map(|(way, gate)| (way, gate.open))
        .collect()
}

#[tokio::test]
async fn an_explorer_goes_down_to_the_second_floor_and_is_cast_back_an_hour_later()
-> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let (plaza_facet, at) = state.config.spawn;
    let blue_at = Point3D::new(at.x + 3, at.y, at.z);
    let (first, second) = (
        uo_ecsr::floor_facet(1).ok_or("floor 1")?,
        uo_ecsr::floor_facet(2).ok_or("floor 2")?,
    );
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    let ways = ways_down(&state);
    assert_eq!(ways.len(), 2, "two ways down stand with the cycle");
    assert!(
        ways.iter().all(|(_, open)| !open),
        "closed for the first hour"
    );
    both_below(&mut state, ann, bob)?;
    // Log this tick's commands before the clock jumps.
    state.run_tick(0.05).await;

    state.tick = cycle.start_tick + uo_ecsr::DESCENT_OPENS_TICKS - 1;
    let _ = sent(&mut rx);
    state.run_tick(0.05).await;
    assert!(
        ways_down(&state).iter().all(|(_, open)| *open),
        "an hour in"
    );
    let told = sent(&mut rx).into_iter().filter(|(session, packet)| {
        *session == ANN && format!("{packet:?}").contains(DESCENTS_OPEN)
    });
    assert_eq!(told.count(), 1, "she hears it once");

    let (way, _) = ways_down(&state)[0];
    let ground = state.world.ground_item(way).map_err(|e| e.to_string())?;
    run(
        &mut state,
        GameCommand::Teleport {
            mobile: ann,
            facet: first,
            to: ground.pos,
        },
    )?;
    let on_way = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let (in_view, items) = (state.others_in_view(&on_way), state.items_in_view(&on_way));
    assert!(
        state.take_portal(ANN, ann, &on_way, &in_view, &items).await,
        "the open way down takes her"
    );
    let below = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    assert_eq!(below.facet, second);
    assert!(
        below.pos.x.abs_diff(FLOOR2_HOME.x) <= 8 && below.pos.y.abs_diff(FLOOR2_HOME.y) <= 8,
        "near the floor's home: {:?}",
        below.pos
    );
    state.run_tick(0.05).await;

    state.tick = cycle.start_tick + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    let place = |state: &ShardState, mobile| {
        let seen = state.world.mobile_snapshot(mobile);
        seen.map(|s| (s.facet, s.pos)).map_err(|e| e.to_string())
    };
    assert_eq!(
        place(&state, bob)?,
        (plaza_facet, blue_at),
        "Bob is cast out"
    );
    assert_eq!(place(&state, ann)?.0, second, "Ann stays below");
    state.run_tick(0.05).await;
    let (_, next) = state.world.active_cycle().ok_or("the next cycle")?;
    assert!(next.cycle_id > cycle.cycle_id);
    assert!(
        ways_down(&state).iter().all(|(_, open)| !open),
        "the next cycle's ways down wait"
    );

    state.tick = cycle.start_tick + uo_ecsr::FLOOR2_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    assert_eq!(
        place(&state, ann)?,
        (plaza_facet, blue_at),
        "three hours in, the second floor casts her back"
    );
    assert_eq!(state.world.floor_rule(second), None);

    state.tick = next.start_tick + uo_ecsr::DESCENT_OPENS_TICKS - 1;
    state.run_tick(0.05).await;
    assert!(
        ways_down(&state).iter().all(|(_, open)| *open),
        "the next cycle's ways down open"
    );
    assert_eq!(
        state
            .world
            .floor_rule(second)
            .map(|(_, rule)| rule.expulsion_tick),
        Some(next.start_tick + uo_ecsr::FLOOR2_EXPULSION_TICKS)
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

/// With a real install (`UO_DATA_DIR`), the second floor's home has ground to stand on.
#[test]
fn the_second_floor_can_be_walked_on_a_real_install() -> Result<(), String> {
    let Some(dir) = std::env::var_os("UO_DATA_DIR") else {
        eprintln!("UO_DATA_DIR not set; skipping the second floor's ground");
        return Ok(());
    };
    let (terrain, _) =
        crate::open_rafdonia(std::path::Path::new(&dir), 42).map_err(|e| e.to_string())?;
    let floor = uo_ecsr::floor_facet(2).ok_or("floor 2")?;
    let Point3D { x, y, z } = FLOOR2_HOME;
    let ground = terrain.walk_height(floor, x, y, z);
    assert!(
        ground.map_err(|e| e.to_string())?.is_some(),
        "no ground at {FLOOR2_HOME:?}"
    );
    Ok(())
}
