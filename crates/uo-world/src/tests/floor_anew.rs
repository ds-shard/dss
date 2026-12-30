//! A floor of the Labyrinth starts anew (RFC-0033 §1): what one cycle leaves on its ground is
//! gone in the next, and only there.

use super::floor1::{boot, living, replays, ticks};
use super::portals::run;
use super::*;
use crate::floor1::FLOOR1_HOME;
use crate::rift::MONUMENT_AT;

/// Leaves a pile of stones, a scorch and Ann's corpse, with what she wore, on `facet`.
/// Returns them, and something the corpse holds.
fn leave_behind(
    state: &mut ShardState,
    account: u64,
    facet: Facet,
    at: Point3D,
) -> Result<Vec<Serial>, String> {
    assert!(state.ensure_builtin_type(crate::floor1::MAGIC_STONE));
    let stones = GameCommand::SpawnItem {
        item_type: crate::floor1::MAGIC_STONE.to_string(),
        facet,
        at,
        amount: 7,
        hue: None,
    };
    let stones = run(state, stones)?.ok_or("stones")?;
    let scorch = GameCommand::PlaceTerrainMark {
        facet,
        at,
        mark_kind: uo_ecsr::MarkKind::Scorch,
        intensity: 500,
        created_tick: state.tick,
        decay_ticks: 0,
    };
    run(state, scorch)?;
    let ann = GameCommand::CreateCharacter {
        account,
        slot: 0,
        name: format!("Ann{account}"),
        look: Some(crate::appearance::settle_look(&creation("Ann"))),
    };
    let ann = run(state, ann)?.ok_or("Ann")?;
    let killer = GameCommand::CreateCharacter {
        account: account + 1,
        slot: 0,
        name: format!("Bob{account}"),
        look: None,
    };
    let killer = run(state, killer)?.ok_or("Bob")?;
    for mobile in [ann, killer] {
        run(
            state,
            GameCommand::Teleport {
                mobile,
                facet,
                to: at,
            },
        )?;
    }
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: killer,
        defender: ann,
        damage: 10_000,
    });
    let corpse = run(state, blow)?.ok_or("a corpse")?;
    // It would outlast the cycle, were it not for the floor's end.
    state.combat.corpse_fell(corpse, state.tick + 1_000_000);
    let held = state.world.items_in_container(corpse);
    let held = held.map_err(|e| e.to_string())?;
    let shirt = *held.first().ok_or("her shirt")?;
    let lying = state.world.items_in_range(facet, at, 0);
    assert!(lying.contains(&stones) && lying.contains(&corpse));
    assert_eq!(lying.len(), 3, "the scorch too: {lying:?}");
    // Nobody is left there: the living go up with the floor's end.
    let (home, to) = state.config.spawn;
    for mobile in [ann, killer] {
        run(
            state,
            GameCommand::Teleport {
                mobile,
                facet: home,
                to,
            },
        )?;
    }
    Ok(lying.into_iter().chain([shirt]).collect())
}

#[tokio::test]
async fn what_a_cycle_leaves_on_the_ground_is_gone_in_the_next() -> Result<(), String> {
    let (dir, path) = temp_db("floor-anew")?;
    let floors = [1, 2].map(uo_ecsr::floor_facet);
    let [Some(first), Some(second)] = floors else {
        return Err("two floors".to_string());
    };
    let mut state = boot(&path)?;
    ticks(&mut state, 1).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    // The second floor is held from its ways' opening to its own expulsion.
    state.tick = cycle.start_tick + uo_ecsr::DESCENT_OPENS_TICKS - 1;
    ticks(&mut state, 1).await;

    let (plaza, spawn) = state.config.spawn;
    let near = Point3D::new(FLOOR1_HOME.x + 3, FLOOR1_HOME.y + 3, FLOOR1_HOME.z);
    let above = leave_behind(
        &mut state,
        20,
        plaza,
        Point3D::new(spawn.x + 9, spawn.y + 9, spawn.z),
    )?;
    let on_first = leave_behind(&mut state, 30, first, near)?;
    let on_second = leave_behind(&mut state, 40, second, near)?;
    let there = |state: &ShardState, left: &[Serial]| {
        left.iter()
            .filter(|&&item| state.world.contains(item))
            .count()
    };
    let monument = |state: &ShardState| state.world.items_in_range(first, MONUMENT_AT, 0);
    let stood = monument(&state);
    assert_eq!(stood.len(), 1);

    state.clear_floor(second).await;
    assert_eq!(there(&state, &on_second), 0, "corpse and contents too");
    assert_eq!(there(&state, &on_first), 4, "each floor on its own");
    let again = leave_behind(&mut state, 50, second, near)?;

    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, 2).await;
    let (_, next) = state.world.active_cycle().ok_or("the next cycle")?;
    assert_eq!(next.cycle_id, cycle.cycle_id + 1);
    assert_eq!(there(&state, &on_first), 0);
    assert_eq!(monument(&state), stood, "what the shard stood there stays");
    assert_eq!(there(&state, &again), 4, "the second floor is still open");

    state.tick = cycle.start_tick + uo_ecsr::FLOOR2_EXPULSION_TICKS - 1;
    ticks(&mut state, 1).await;
    assert_eq!(there(&state, &again), 0, "and closed");
    assert!(living(&state, second).is_empty());
    assert_eq!(there(&state, &above), 4, "Rafdonia keeps what lies there");
    let due = state.combat.decayed(&state.world, u64::MAX);
    assert_eq!(due.len(), 1, "only Rafdonia's corpse has yet to decay");
    assert!(above.contains(&due[0]));
    assert!(replays(&state)? > 0);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
