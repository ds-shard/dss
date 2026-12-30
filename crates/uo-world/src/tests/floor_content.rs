//! A cycle keeps the content of its first floor over a restart, on a build whose data say
//! otherwise: the citadel's land, and the rules that say where things live in the cavern.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::Connection;
use tracing::field::{Field, Visit};
use uo_ecsr::{PortalKind, SnapshotComponent};

use super::floor1::{lose, slay_one, ticks};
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

/// Every nest but the Monument Hall is 32 tiles narrower, and so its middle lies elsewhere.
fn narrower(source: &str) -> String {
    let narrow = |space: &str| {
        let width = space
            .split("size = [")
            .nth(1)
            .and_then(|it| it.split(',').next());
        let width = width.and_then(|it| it.parse::<u16>().ok());
        let nest = space.contains("owner = ") && !space.contains("[spaces.monument_hall]");
        let Some(width) = width.filter(|_| nest) else {
            return space.to_string();
        };
        let (wide, narrow) = (
            format!("size = [{width},"),
            format!("size = [{},", width - 32),
        );
        space.replace(&wide, &narrow)
    };
    let spaces: Vec<String> = source.split("\n\n").map(narrow).collect();
    spaces.join("\n\n")
}

/// Keeps the text of everything that is logged while it listens.
#[derive(Clone, Default)]
struct Listener(Arc<Mutex<String>>);

impl Visit for Listener {
    fn record_debug(&mut self, _: &Field, value: &dyn std::fmt::Debug) {
        if let Ok(mut heard) = self.0.lock() {
            let _ = writeln!(heard, "{value:?}");
        }
    }
}

impl tracing::Subscriber for Listener {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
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

/// A cycle opened by a build that saved the cavern alone (#703) keeps that much: the shard opens
/// with its own citadel, and says so.
#[tokio::test]
async fn a_cycle_saved_with_no_citadel_has_the_builds() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    let (dir, path) = temp_db("no-citadel")?;
    let theirs = changed(CAVERN, narrower)?;
    let mut state = with(&path, &opened, Arc::clone(&theirs))?;
    state.run_tick(0.05).await;
    let citadel = hall(&state)?;
    drop(state);
    let db = Connection::open(&path).map_err(|e| e.to_string())?;
    let gone = db.execute("DELETE FROM cycle_places WHERE floor_number <> 1", []);
    assert_eq!(gone, Ok(1), "the citadel alone");
    drop(db);

    let listener = Listener::default();
    // With a single listener, `tracing` asks whichever thread logs a line first whether anybody
    // listens to it, for good, and the other tests have none.
    let _second = tracing::Dispatch::new(Listener::default());
    let ours = Content::default_embedded();
    let state = tracing::subscriber::with_default(listener.clone(), || with(&path, &opened, ours))?;
    let heard = listener.0.lock().map_err(|e| e.to_string())?.clone();
    assert!(heard.contains("no bloody_citadel was saved"), "{heard}");
    assert!(!heard.contains("no crystal_cavern"), "{heard}");
    assert!(state.world.active_cycle().is_some());
    assert_eq!(hall(&state)?, citadel);
    assert_eq!(rules(&state), floor1::creatures(&theirs));
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// What an echo raises after a restart rises in the cycle's chambers, leaves the loot of its rule,
/// and is known by it in a save from before the keys. The guardian rises in one nest, not in every
/// one that the build has elsewhere.
#[tokio::test]
async fn a_restart_keeps_the_echo_and_the_guardians_nest() -> Result<(), String> {
    let opened = floor_lands()?.swap_remove(0);
    let (dir, path) = temp_db("echo-kept")?;
    let theirs = changed(CAVERN, narrower)?;
    let ours = Content::default_embedded();
    let middle = |content: &Content| {
        let chamber = content.plans.cavern.nearest(Point3D::new(1008, 136, 0));
        chamber.map(|it| (it.middle.x, it.middle.y))
    };
    let home = middle(&theirs).ok_or("a chamber")?;
    assert_ne!(middle(&ours), Some(home));

    let mut state = with(&path, &opened, Arc::clone(&theirs))?;
    ticks(&mut state, 2).await;
    let (killer, _) = state.world.creatures().swap_remove(0);
    lose(
        &mut state,
        killer,
        (1, "Ann"),
        FLOOR,
        Point3D::new(home.0, home.1, 0),
    )
    .await?;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    assert_eq!(cycle.fallen.len(), 1);
    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, 3).await;
    let (_, cycle) = state.world.active_cycle().ok_or("the next cycle")?;
    assert_eq!(cycle.cycle_id, 2);
    drop(state);

    let mut state = with(&path, &opened, Arc::clone(&ours))?;
    ticks(&mut state, 60).await;
    let count: u16 = {
        let species = ours.catalog.creatures_of(1, crate::catalog::Place::Floor);
        species.map(crate::catalog::CatalogCreature::count).sum()
    };
    let on_the_floor = |state: &ShardState| {
        let creatures = state.world.creatures().into_iter();
        let of = creatures.filter_map(|(serial, creature)| {
            let mobile = state.world.mobile_snapshot(serial).ok()?;
            (mobile.facet == FLOOR).then_some((serial, creature, mobile))
        });
        of.collect::<Vec<_>>()
    };
    let there = on_the_floor(&state);
    assert_eq!(
        there.len(),
        usize::from(count) + 3,
        "the floor's own and an echo"
    );
    let key = &ours.echo_rules.first().ok_or("an echo")?.key;
    let echoes: Vec<Serial> = there
        .iter()
        .filter(|(_, creature, mobile)| {
            (creature.home.x, creature.home.y) == home && mobile.rule_key.as_ref() == Some(key)
        })
        .map(|&(serial, ..)| serial)
        .collect();
    assert_eq!(echoes.len(), 3);

    let mut snapshot = state.world.snapshot();
    for entity in &mut snapshot.entities {
        if echoes.contains(&entity.serial) {
            let keyed = |it: &SnapshotComponent| matches!(it, SnapshotComponent::RuleKey(_));
            entity.components.retain(|it| !keyed(it));
        }
    }
    let killer = there.iter().find(|(serial, ..)| !echoes.contains(serial));
    let corpse = slay_one(&mut state, killer.ok_or("a killer")?.0, echoes[0]).await?;
    let held = state.world.items_in_container(corpse);
    assert!(!held.map_err(|e| e.to_string())?.is_empty(), "no loot");

    let tick = state.tick;
    let db = state.db.as_mut().ok_or("a database")?;
    db.save_checkpoint(&snapshot, tick)
        .map_err(|e| e.to_string())?;
    drop(state);
    let mut state = with(&path, &opened, Arc::clone(&ours))?;
    assert_eq!(
        state
            .world
            .mobile_snapshot(echoes[0])
            .ok()
            .and_then(|it| it.rule_key),
        None
    );
    state.give_rule_keys();
    for echo in echoes {
        let known = state
            .world
            .mobile_snapshot(echo)
            .map_err(|e| e.to_string())?;
        assert_eq!(known.rule_key.as_ref(), Some(key));
    }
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
