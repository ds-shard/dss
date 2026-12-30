//! A cycle keeps the content of its first floor over a restart, on a build whose data say
//! otherwise: the citadel's land, and the rules that say where things live in the cavern.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Connection;
use uo_ecsr::PortalKind;

use super::floor1_shape::{boot_as, config};
use super::*;
use crate::config::Landing;
use crate::floor1::{self, CITADEL_BLOCK};
use crate::{Content, CreatureSpawn};

const FLOOR: Facet = Facet::Trammel;
const CAVERN: &str = "places/crystal_cavern.toml";
const CITADEL: &str = "places/bloody_citadel.toml";

/// The build's content with `change` made to the file at `path`.
fn changed(path: &str, change: impl Fn(&str) -> String) -> Result<Arc<Content>, String> {
    let source = crate::content::embedded_source(path).ok_or("the file")?;
    let text = change(source);
    assert_ne!(text, source, "nothing changed in {path}");
    Content::embedded_but(path, Some(&text)).map(Arc::new)
}

/// Goblins and ghouls live in each other's nests, and the first chamber is the last on the plan,
/// so that every draw among the chambers comes out otherwise.
fn swapped(source: &str) -> String {
    let source = source.replace("goblin_watch", "zz_watch");
    let (goblins, ghouls) = ("\"goblin_pack\"", "\"ghoul_brood\"");
    let source = source.replace(goblins, "\"?\"").replace(ghouls, goblins);
    source.replace("\"?\"", ghouls)
}

/// A shard with `content` on the database at `path`.
fn with(
    path: &Path,
    opened: &Arc<ClientData>,
    content: Arc<Content>,
) -> Result<ShardState, String> {
    let mut config = config(opened, true)?;
    config.explorers = true;
    config.content = content;
    boot_as(path, config)
}

/// The rules of the first floor's creatures.
fn rules(state: &ShardState) -> Vec<CreatureSpawn> {
    let rules = state.config.creatures.iter();
    rules.filter(|rule| rule.facet == FLOOR).cloned().collect()
}

/// Where a walker stands on each tile of the citadel's hall.
fn hall(state: &ShardState) -> Result<Vec<Option<i8>>, String> {
    let land = state.config.terrain.as_ref().ok_or("land")?;
    let (west, north) = CITADEL_BLOCK.origin();
    let tiles = (0..64).flat_map(|x| (0..64).map(move |y| (west + x, north + y)));
    tiles
        .map(|(x, y)| land.walk_height(FLOOR, x, y, 0).map_err(|e| e.to_string()))
        .collect()
}

/// Where the parties of some leaders arrive, on a shard that takes them to the nests.
fn landings(state: &mut ShardState, start_tick: u64) -> Vec<Point3D> {
    state.config.labyrinth_landing = Some(Landing::Nests);
    let leaders = (1..60).map(Serial::new);
    leaders
        .map(|leader| state.landing(start_tick, leader))
        .collect()
}

/// The veins on the first floor.
fn veins(state: &ShardState) -> BTreeMap<Serial, Point3D> {
    let items = state
        .world
        .items_in_range(FLOOR, floor1::FLOOR1_HOME, u16::MAX);
    let veins = items.into_iter();
    veins
        .filter_map(|item| Some((item, state.vein(item)?.2)))
        .collect()
}

/// Where each lower end on the second floor leads up to.
fn ways_above(state: &ShardState) -> Vec<Option<Point3D>> {
    let ends = state.world.portals_of(PortalKind::Ascent).into_iter();
    let ends = ends.filter_map(|end| Some(state.world.ground_item(end).ok()?.pos));
    ends.map(|end| state.way_above(end)).collect()
}

#[tokio::test]
async fn a_restart_digs_the_citadel_the_cycle_opened_with() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    let (dir, path) = temp_db("citadel-kept")?;
    let smaller = changed(CITADEL, |source| {
        let source = source.replace("at = [8, 8]", "at = [12, 12]");
        source.replace("size = [48, 48]", "size = [40, 40]")
    })?;
    let mut state = with(&path, &opened, smaller)?;
    let builds = hall(&state)?;
    state.run_tick(0.05).await;
    let cycles = hall(&state)?;
    assert_ne!(cycles, builds, "a hall of its own");
    drop(state);
    let state = with(&path, &opened, Content::default_embedded())?;
    assert!(state.world.active_cycle().is_some());
    assert_eq!(hall(&state)?, cycles);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Whoever lives in a nest, and where the ways down lead, are the cycle's until it ends. The next
/// one has the build's.
#[tokio::test]
async fn a_restart_keeps_the_rules_of_the_floor_until_the_next_cycle() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    let (dir, path) = temp_db("rules-kept")?;
    let theirs = changed(CAVERN, swapped)?;
    let ours = Content::default_embedded();
    assert_ne!(floor1::creatures(&theirs), floor1::creatures(&ours));

    let mut state = with(&path, &opened, Arc::clone(&theirs))?;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    let ways = ways_above(&state);
    assert!(!ways.is_empty() && ways.iter().all(Option::is_some));
    let start = cycle.start_tick;
    let arrivals = landings(&mut state, start);
    drop(state);

    let mut state = with(&path, &opened, Arc::clone(&ours))?;
    assert_eq!(rules(&state), floor1::creatures(&theirs));
    assert_eq!(ways_above(&state), ways);
    assert_eq!(landings(&mut state, start), arrivals);
    let mut elsewhere = 0;
    for _ in 0..10 {
        let before = veins(&state);
        state.run_tick(0.05).await;
        let since = state.tick - start;
        let laid = veins(&state).into_iter();
        for (_, at) in laid.filter(|(item, _)| !before.contains_key(item)) {
            let within = |content: &Content| {
                let chamber = content.plans.cavern.lode_chamber(start, since);
                chamber.is_some_and(|it| it.middle.chebyshev_distance(at) <= it.reach.into())
            };
            assert!(within(&theirs), "a vein at {at:?}");
            elsewhere += u32::from(!within(&ours));
        }
    }
    assert!(elsewhere > 0, "none that the build would lay in another");

    state.tick = cycle.floor1_expulsion_tick - 1;
    for _ in 0..3 {
        state.run_tick(0.05).await;
    }
    let (_, next) = state.world.active_cycle().ok_or("the next cycle")?;
    assert_eq!(next.cycle_id, 2);
    assert_eq!(rules(&state), floor1::creatures(&ours));
    assert_ne!(landings(&mut state, start), arrivals);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// A saved plan that this build's catalog does not go with still gives the land, and the shard
/// opens with the build's rules.
#[tokio::test]
async fn a_plan_the_catalog_does_not_go_with_still_gives_the_land() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    let (dir, path) = temp_db("rules-apart")?;
    let mut state = with(&path, &opened, Content::default_embedded())?;
    state.run_tick(0.05).await;
    drop(state);
    let db = Connection::open(&path).map_err(|e| e.to_string())?;
    db.execute_batch(
        "UPDATE place_documents SET toml_source = replace(toml_source, 'goblin_pack', 'nobody');",
    )
    .map_err(|e| e.to_string())?;
    drop(db);
    let state = with(&path, &opened, Content::default_embedded())?;
    assert!(state.world.active_cycle().is_some());
    let ours = floor1::creatures(&Content::default_embedded());
    assert_eq!(rules(&state), ours);
    let land = state.config.terrain.as_ref().ok_or("land")?;
    assert!(!Arc::ptr_eq(land, &opened), "the cycle's own floor");
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
