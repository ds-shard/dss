//! A cycle of the Labyrinth has one plan from its start to its end (RFC-0055, decision 4): none
//! opens before its plan is saved, and no shard opens on a cycle whose plan it cannot use.

use std::path::Path;

use rusqlite::Connection;

use super::floor1_shape::{boot, config};
use super::*;

/// Runs `sql` on the database at `path` from outside the shard.
fn outside(path: &Path, sql: &str) -> Result<(), String> {
    let db = Connection::open(path).map_err(|e| e.to_string())?;
    db.execute_batch(sql).map_err(|e| e.to_string())
}

/// How many worlds the database at `path` keeps.
fn checkpoints(path: &Path) -> Result<i64, String> {
    let db = Connection::open(path).map_err(|e| e.to_string())?;
    let count = db.query_row("SELECT COUNT(*) FROM checkpoints", [], |row| row.get(0));
    count.map_err(|e| e.to_string())
}

/// A whole shard on the database at `path`.
fn on(path: &Path, opened: &Arc<ClientData>) -> Result<ShardConfig, String> {
    let mut on = config(opened, true)?;
    on.net.bind_addr = SocketAddr::from(([127, 0, 0, 1], 0));
    on.db_path = Some(path.to_path_buf());
    Ok(on)
}

/// A saved world whose first cycle is running.
async fn in_a_cycle(path: &Path, opened: &Arc<ClientData>) -> Result<(), String> {
    let mut state = boot(path, opened, true)?;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    assert_ne!(cycle.floor1_seed, 0, "a floor of its own");
    Ok(())
}

/// Whichever half of the binding fails, the plaza waits: the shard tries again now and then, and
/// the cycle opens bound once the database takes it.
#[tokio::test]
async fn no_cycle_opens_until_its_plan_is_saved() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    for table in ["place_documents", "cycle_places"] {
        let (dir, path) = temp_db(&format!("unbound-{table}"))?;
        let mut state = boot(&path, &opened, true)?;
        let full = format!(
            "CREATE TRIGGER full BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT, 'full'); END;"
        );
        outside(&path, &full)?;
        for _ in 0..3 {
            state.run_tick(0.05).await;
        }
        assert!(state.world.active_cycle().is_none(), "{table}");
        assert!(state.world.portal_gates().is_empty(), "{table}");
        assert_eq!(state.metrics.cycles_unbound, 1, "not on every tick");
        state.tick += 200;
        state.run_tick(0.05).await;
        assert!(state.world.active_cycle().is_none(), "{table}");
        assert_eq!(state.metrics.cycles_unbound, 2);

        outside(&path, "DROP TRIGGER full;")?;
        state.run_tick(0.05).await;
        assert!(state.world.active_cycle().is_none(), "not yet");
        state.tick += 200;
        state.run_tick(0.05).await;
        let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
        assert_eq!(cycle.cycle_id, 1);
        let db = state.db.as_ref().ok_or("a database")?;
        let bound = db.load_cycle_place(1, cycle.start_tick, 1);
        let (_, id, _) = bound.map_err(|e| e.to_string())?.ok_or("its plan")?;
        assert_eq!(id, "crystal_cavern");
        assert_eq!(state.metrics.cycles_unbound, 2);
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }
    Ok(())
}

/// A shard whose running cycle has a plan that does not read, or that the database cannot give,
/// does not open, says which cycle, why and what to do, and leaves the database as it was. Once
/// the cycle is over, nobody is on its floor and the shard opens.
#[tokio::test]
async fn no_shard_opens_on_a_cycle_whose_plan_it_cannot_use() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    for (name, sql, why) in [
        (
            "unread",
            "UPDATE place_documents SET toml_source = 'nonsense';",
            "crystal_cavern",
        ),
        ("lost", "DROP TABLE cycle_places;", "cycle_places"),
    ] {
        let (dir, path) = temp_db(&format!("cycle-{name}"))?;
        in_a_cycle(&path, &opened).await?;
        outside(&path, sql)?;
        let kept = checkpoints(&path)?;
        let on = on(&path, &opened)?;
        for _ in 0..2 {
            let refused = spawn_shard(on.clone()).await;
            let error = refused.err().ok_or(format!("{name}: it opened"))?;
            let error = error.to_string();
            for part in ["cycle 1", why, "backup", "place_documents"] {
                assert!(error.contains(part), "{name}: no {part:?} in: {error}");
            }
        }
        assert_eq!(checkpoints(&path)?, kept, "{name}: nothing written");
        let _ = std::fs::remove_dir_all(dir);
    }

    let (dir, path) = temp_db("cycle-over")?;
    let mut state = boot(&path, &opened, true)?;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    state.run_tick(0.05).await;
    assert!(state.world.active_cycle().is_none());
    drop(state);
    outside(
        &path,
        "UPDATE place_documents SET toml_source = 'nonsense';",
    )?;
    let handle = spawn_shard(on(&path, &opened)?)
        .await
        .map_err(|e| e.to_string())?;
    handle.shutdown_and_wait().await;
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
