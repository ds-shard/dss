//! The Labyrinth in a hurry (`hurry.rs`): the tick leaps from one mark of the timetable to the
//! next, everything on it happens in its order, and the op-log replays with no divergence.

use super::portals::{ANN, plaza};
use super::*;
use crate::command::CommandRules;
use crate::replay::replay;
use uo_ecsr::{BLUE_CLOSES_TICKS, FLOOR1_EXPULSION_TICKS, RED_CLOSES_TICKS, RED_OPENS_TICKS};

/// Ticks each stretch of the timetable may last in these tests.
const MOST: u16 = 30;

/// What stands open on the plaza, and which cycle runs.
fn stands(state: &ShardState) -> (u64, bool, bool) {
    let open = |kind| {
        let mut gates = state.world.portal_gates().into_iter();
        gates.any(|(_, gate)| gate.kind == kind && gate.open)
    };
    (
        state.world.active_cycle().map_or(0, |(_, c)| c.cycle_id),
        open(uo_ecsr::PortalKind::Blue),
        open(uo_ecsr::PortalKind::Red),
    )
}

#[tokio::test]
async fn a_hurried_cycle_keeps_its_order_and_replays() -> Result<(), String> {
    let (mut state, _rx, ann, _bob) = plaza().await?;
    state.config.labyrinth_hurry = Some(MOST);
    let start = state.world.active_cycle().ok_or("a cycle")?.1.start_tick;
    let mut changes = vec![(state.tick, stands(&state))];
    let mut ticks_run = 0;
    while stands(&state).0 < 2 {
        state.run_tick(0.05).await;
        ticks_run += 1;
        assert!(ticks_run < 1_000, "the next cycle never came: {changes:?}");
        if changes
            .last()
            .is_none_or(|&(_, last)| last != stands(&state))
        {
            changes.push((state.tick, stands(&state)));
        }
    }
    assert_eq!(
        changes,
        [
            (start, (1, true, false)),
            (start + BLUE_CLOSES_TICKS, (1, false, false)),
            (start + RED_OPENS_TICKS, (1, false, true)),
            (start + RED_CLOSES_TICKS, (1, false, false)),
            (start + FLOOR1_EXPULSION_TICKS, (0, false, false)),
            (start + FLOOR1_EXPULSION_TICKS + 1, (2, true, false)),
        ],
        "every mark falls on the timetable's own tick"
    );
    assert_eq!(ticks_run, 4 * i32::from(MOST) + 1, "four short stretches");
    assert!(state.serial_to_session.get(&ann) == Some(&ANN));

    let source = state.db.as_ref().ok_or("a database")?.load_replay();
    let source = source.map_err(|e| e.to_string())?.ok_or("a checkpoint")?;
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

#[tokio::test]
async fn without_the_setting_no_tick_is_left_out() -> Result<(), String> {
    let (mut state, _rx, _ann, _bob) = plaza().await?;
    let tick = state.tick;
    for _ in 0..3 * u64::from(MOST) {
        state.run_tick(0.05).await;
    }
    assert_eq!(state.tick, tick + 3 * u64::from(MOST));
    assert_eq!(stands(&state), (1, true, false));
    Ok(())
}
