//! A cycle of the Labyrinth has one plan from its start to its end (RFC-0055, decision 4): none
//! opens before its plan is saved, and no shard opens on a cycle whose plan it cannot use.

use std::path::Path;

use rusqlite::Connection;
use uo_data::places::{Place, Places};

use super::floor1_shape::{boot, config};
use super::*;
use crate::Content;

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

/// A document that the database gives back changed is no plan to open a cycle on, and what is
/// logged names it, the tables and the way out.
#[tokio::test]
async fn no_cycle_opens_on_a_plan_that_reads_back_changed() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    for id in ["crystal_cavern", "bloody_citadel"] {
        let (dir, path) = temp_db(&format!("changed-{id}"))?;
        let mut state = boot(&path, &opened, true)?;
        let change = format!(
            "CREATE TRIGGER other AFTER INSERT ON place_documents WHEN NEW.id = '{id}' BEGIN \
             UPDATE place_documents SET toml_source = 'other' WHERE id = NEW.id; END;"
        );
        outside(&path, &change)?;
        state.run_tick(0.05).await;
        assert!(state.world.active_cycle().is_none(), "{id}");
        let unbound = state.unbound.as_ref().ok_or("why")?;
        for part in [id, "cycle_places", "place_documents", "backup"] {
            assert!(
                unbound.why.contains(part),
                "no {part:?} in: {}",
                unbound.why
            );
        }
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }
    Ok(())
}

/// A plan whose document was written another way by an earlier build, which this one cannot read,
/// says the same and so has the same meaning. The cycle that opens is bound to the text of the
/// build that opens it, and the shard boots on it.
#[tokio::test]
async fn a_cycle_is_bound_to_a_text_its_own_build_reads() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    let (dir, path) = temp_db("cycle-text")?;
    let mut state = boot(&path, &opened, true)?;
    let source = Places::raw_source("crystal_cavern").ok_or("the cavern")?;
    let place = Place::read("the cavern", source).map_err(|e| e.to_string())?;
    let db = state.db.as_ref().ok_or("a database")?;
    db.save_place_document(place.meaning(), "floor", place.id(), "an older syntax")
        .map_err(|e| e.to_string())?;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    let db = state.db.as_ref().ok_or("a database")?;
    let bound = db.load_cycle_place(1, cycle.start_tick, 1);
    let (_, _, text) = bound.map_err(|e| e.to_string())?.ok_or("its plan")?;
    assert_eq!(text, source);
    drop(state);
    let shard = spawn_shard(on(&path, &opened)?).await;
    let shard = shard.map_err(|e| e.to_string())?;
    shard.shutdown_and_wait().await;
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// A cycle opened by a build that saved no plan with it is dug from this build's: the shard opens.
/// If that cannot be done, no table and no backup is to blame, and the error does not say so.
#[tokio::test]
async fn a_running_cycle_with_no_saved_plan_has_the_builds() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    let (dir, path) = temp_db("cycle-bare")?;
    in_a_cycle(&path, &opened).await?;
    outside(&path, "DELETE FROM cycle_places;")?;
    let shard = spawn_shard(on(&path, &opened)?).await;
    let shard = shard.map_err(|e| e.to_string())?;
    shard.shutdown_and_wait().await;

    for bound in [false, true] {
        if bound {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            in_a_cycle(&path, &opened).await?;
        }
        let mut on = on(&path, &opened)?;
        on.content = Arc::new(Content::embedded().map(|mut content| {
            content.plans.citadel.spaces.clear();
            content
        })?);
        let refused = spawn_shard(on).await.err().ok_or("it opened")?.to_string();
        for part in ["cycle 1", "floor 1", "the build that opened the cycle"] {
            assert!(refused.contains(part), "no {part:?} in: {refused}");
        }
        for part in ["backup", "cycle_places"] {
            assert!(!refused.contains(part), "{part:?} in: {refused}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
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
        (
            "citadel",
            "UPDATE place_documents SET toml_source = 'nonsense' WHERE id = 'bloody_citadel';",
            "bloody_citadel",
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
