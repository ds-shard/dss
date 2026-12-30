//! The first floor takes a new shape with each cycle (RFC-0040 §3): the shard walks its players
//! on it, a restart finds it again, and a replay of the log digs the same.

use std::path::Path;

use uo_data::{RafdoniaTerrain, StepOutcome};
use uo_ecsr::{NarrowPassage, RelationKind, RelationTarget};

use super::*;
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::replay::replay;

const FLOOR: Facet = Facet::Trammel;

/// Rafdonia's plaza over the first floor as `opened` has it, for a shard that sends clients its
/// land or not.
pub(super) fn config(opened: &Arc<ClientData>, live_map: bool) -> Result<ShardConfig, String> {
    let (width, height) = Facet::Felucca.dimensions();
    let island = RafdoniaTerrain::new(42, width, height).map_err(|e| e.to_string())?;
    let mut config = ShardConfig {
        terrain: Some(Arc::clone(opened)),
        rafdonia: Some(Arc::new(island)),
        live_map,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    config.labyrinth = Some(LabyrinthPlaza {
        facet,
        blue_at: Point3D::new(at.x + 3, at.y, at.z),
        red_at: Point3D::new(at.x + 6, at.y, at.z),
    });
    Ok(config)
}

/// A shard on the database at `path`, set as [`config`] says.
pub(super) fn boot(
    path: &Path,
    opened: &Arc<ClientData>,
    live_map: bool,
) -> Result<ShardState, String> {
    boot_as(path, config(opened, live_map)?)
}

/// A shard on the database at `path`, set as `config` says.
pub(super) fn boot_as(path: &Path, config: ShardConfig) -> Result<ShardState, String> {
    let (mut db, recovery) =
        open_db(Some(path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        config(opened, live_map)?,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );
    state.log_out_characters();
    Ok(state)
}

fn land(state: &ShardState) -> Result<&Arc<ClientData>, String> {
    state.config.terrain.as_ref().ok_or("land".to_string())
}

/// Whether a step east from `from` lands on the next tile.
fn open_east(land: &ClientData, from: Point3D) -> bool {
    matches!(
        land.resolve_step(FLOOR, from, Direction::East),
        Ok(StepOutcome::Stepped {
            direction: Direction::East,
            ..
        })
    )
}

/// A place from which one can step east on `land` and on none of `others`.
fn only_on(land: &ClientData, others: &[&ClientData]) -> Result<Point3D, String> {
    let tiles = (300..900).step_by(8);
    tiles
        .flat_map(|x| (300..900).step_by(4).map(move |y| Point3D::new(x, y, 0)))
        .find(|&at| open_east(land, at) && !others.iter().any(|other| open_east(other, at)))
        .ok_or("no way of its own".to_string())
}

/// Replays what `state` logged since its last checkpoint on the land it `opened`: at least
/// `least` commands, which must end in the world as it is.
pub(super) fn replays(state: &ShardState, opened: &ClientData, least: usize) -> Result<(), String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: Some(opened),
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert!(report.commands >= least, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

/// `mobile` is put at `from`, turns east and takes a step.
fn walk(state: &mut ShardState, mobile: Serial, from: Point3D) -> Result<Point3D, String> {
    let step = GameCommand::Move {
        mobile,
        direction: Direction::East,
        running: false,
    };
    let there = GameCommand::Teleport {
        mobile,
        facet: FLOOR,
        to: from,
    };
    let facing = state.world.mobile_snapshot(mobile).map(|m| m.direction);
    let turn = (facing != Ok(Direction::East)).then(|| step.clone());
    for command in [Some(there), turn, Some(step)].into_iter().flatten() {
        let what = format!("{command:?}");
        let done = state.apply_command(command);
        done.map_err(|e| format!("{what}: {e:?}"))?;
    }
    let placed = state.world.entity_placement(mobile).ok_or("a place")?;
    Ok(placed.1)
}

#[tokio::test]
async fn each_cycle_has_a_floor_of_its_own_that_a_restart_and_a_replay_find_again()
-> Result<(), String> {
    let (dir, path) = temp_db("floor1-shape")?;
    let opened = floor_lands()?.swap_remove(0);
    let mut state = boot(&path, &opened, true)?;
    let ann = state.apply_command(GameCommand::CreateCharacter {
        account: 7,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    });
    let ann = ann.map_err(|e| format!("{e:?}"))?.ok_or("a character")?;

    let mut before = Arc::clone(&opened);
    let mut seeds = BTreeSet::from([0]);
    for cycle_id in 1..=2 {
        state.run_tick(0.05).await;
        let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
        assert_eq!(cycle.cycle_id, cycle_id);
        assert!(seeds.insert(cycle.floor1_seed), "a seed of its own");
        let new = Arc::clone(land(&state)?);
        // The last cycle's floor and this one's each have ways the other has not.
        let from = only_on(&new, &[&before])?;
        only_on(&before, &[&new])?;
        let east = Point3D::new(from.x + 1, from.y, from.z);
        let at = walk(&mut state, ann, from)?;
        assert_eq!((at.x, at.y), (east.x, east.y), "she walks the new floor");
        before = new;
        state.tick = cycle.floor1_expulsion_tick - 1;
        state.run_tick(0.05).await;
        let after = state.world.entity_placement(ann).map(|(facet, _)| facet);
        assert_eq!(
            after,
            Some(state.config.spawn.0),
            "cast out as the floor closes"
        );
    }
    // The third cycle, which the restart finds running.
    state.run_tick(0.05).await;
    let third = Arc::clone(land(&state)?);
    let from = only_on(&third, &[&before, &opened])?;
    walk(&mut state, ann, from)?;
    state.run_tick(0.05).await;
    replays(&state, &opened, 10)?;

    drop(state);
    let mut state = boot(&path, &opened, true)?;
    let same = |state: &ShardState, floor: &ClientData| {
        let now = land(state)?;
        Ok::<_, String>(only_on(now, &[floor]).is_err() && only_on(floor, &[now]).is_err())
    };
    assert!(same(&state, &third)?, "dug again at boot");
    // What was logged since that boot replays from a checkpoint in the middle of the cycle, up
    // to a tile that is rock on every floor but this one.
    walk(&mut state, ann, from)?;
    state.run_tick(0.05).await;
    replays(&state, &opened, 3)?;

    // A restart between the end of the cycle and the start of the next.
    let (_, cycle) = state.world.active_cycle().ok_or("the third cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    state.run_tick(0.05).await;
    assert!(state.world.active_cycle().is_none());
    drop(state);
    let mut state = boot(&path, &opened, true)?;
    assert!(same(&state, &third)?, "nobody has dug since");
    state.run_tick(0.05).await;
    let fourth = Arc::clone(land(&state)?);
    walk(&mut state, ann, only_on(&fourth, &[&third, &opened])?)?;
    state.run_tick(0.05).await;
    replays(&state, &opened, 4)?;

    // Told to send no land any more, the shard ends the cycle on its floor, and the next has
    // the one that the map files it exports show.
    drop(state);
    let mut state = boot(&path, &opened, false)?;
    assert!(same(&state, &fourth)?);
    let (_, cycle) = state.world.active_cycle().ok_or("the fourth cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    state.run_tick(0.05).await;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("the fifth cycle")?;
    assert_eq!((cycle.cycle_id, cycle.floor1_seed), (5, 0));
    assert!(Arc::ptr_eq(land(&state)?, &opened));
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// The narrow passages of the first floor, with their serials.
fn passages(state: &ShardState) -> Vec<(Serial, NarrowPassage)> {
    let all = state.world.narrow_passages().into_iter();
    let ours = all.filter(|&(_, facet, _)| facet == FLOOR);
    ours.map(|(serial, _, passage)| (serial, passage)).collect()
}

/// A place before a narrow passage: a step east leads into it, and one more along it.
fn mouth(state: &ShardState) -> Result<Point3D, String> {
    let floor = land(state)?;
    let narrow = |at: Point3D| state.world.is_narrow_passage(FLOOR, at);
    let passages = passages(state).into_iter();
    let tiles = passages.flat_map(|(_, passage)| {
        (passage.0.min_y..=passage.0.max_y).map(move |y| Point3D::new(passage.0.min_x - 1, y, 0))
    });
    let mut mouths = tiles.filter(|&at| {
        let (first, second) = (
            Point3D::new(at.x + 1, at.y, 0),
            Point3D::new(at.x + 2, at.y, 0),
        );
        !narrow(at) && narrow(second) && open_east(floor, at) && open_east(floor, first)
    });
    mouths.next().ok_or("no way into a passage".to_string())
}

/// Each floor marks where a giant does not pass (RFC-0040 §2, RFC-0041 §1), whoever grew in
/// there walks out, and a replay of the log finds the same passages.
#[tokio::test]
async fn a_giant_stops_before_the_narrow_passages_of_each_floor() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-narrow")?;
    let opened = floor_lands()?.swap_remove(0);
    let mut state = boot(&path, &opened, true)?;
    let ann = state.apply_command(GameCommand::CreateCharacter {
        account: 7,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    });
    let ann = ann.map_err(|e| format!("{e:?}"))?.ok_or("a character")?;
    let size = |state: &mut ShardState, scale_pct| {
        let grown = GameCommand::SetBodyScale {
            mobile: ann,
            scale_pct,
        };
        let done = state.apply_command(grown).map(|_| ());
        done.map_err(|e| format!("{e:?}"))
    };
    let mut before: Vec<NarrowPassage> = Vec::new();
    for _ in 0..2 {
        state.run_tick(0.05).await;
        let now: Vec<_> = passages(&state).into_iter().map(|(_, at)| at).collect();
        assert!(!now.is_empty() && now != before, "the new floor's own");
        for passage in &now {
            let at = Point3D::new(passage.0.min_x, passage.0.min_y, 0);
            let ground = land(&state)?.steps_from(FLOOR, at);
            assert!(ground.is_ok_and(|ways| ways.iter().any(Option::is_some)));
        }
        before = now;

        let mouth = mouth(&state)?;
        size(&mut state, 150)?;
        let stopped = walk(&mut state, ann, mouth);
        assert!(stopped.is_err_and(|why| why.contains("Blocked")));
        size(&mut state, 100)?;
        let within = walk(&mut state, ann, mouth)?;
        assert_eq!((within.x, within.y), (mouth.x + 1, mouth.y));
        size(&mut state, 150)?;
        let on = walk(&mut state, ann, within)?;
        assert_eq!((on.x, on.y), (mouth.x + 2, mouth.y), "grown in there");

        let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
        state.tick = cycle.floor1_expulsion_tick - 1;
        state.run_tick(0.05).await;
    }
    state.run_tick(0.05).await;
    replays(&state, &opened, 10)?;
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// The world knows each floor's chambers and what joins them (RFC-0040 §1): the chambers stay, the
/// tunnels are the new floor's, and one gets from the Monument Hall to every chamber by them. A
/// replay of the log finds the same graph.
#[tokio::test]
async fn the_world_has_the_plan_of_each_floor() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-plan")?;
    let opened = floor_lands()?.swap_remove(0);
    let mut state = boot(&path, &opened, true)?;
    let mut before = uo_ecsr::FloorPlan::default();
    for _ in 0..2 {
        state.run_tick(0.05).await;
        let now = state.world.floor_plan(FLOOR);
        assert_ne!(now.openings, before.openings, "tunnels of its own");
        if !before.spaces.is_empty() {
            assert_eq!(now.spaces, before.spaces, "the same chambers");
        }
        before = now;

        let entities = state.world.snapshot().entities.into_iter();
        let names: BTreeMap<Serial, String> = entities
            .filter_map(|it| {
                state
                    .world
                    .entity_name(it.serial)
                    .map(|name| (it.serial, name))
            })
            .collect();
        let mut ways: BTreeMap<Serial, BTreeSet<Serial>> = BTreeMap::new();
        for relation in state.world.snapshot().relations {
            if let (RelationKind::ConnectedVia, RelationTarget::Entity(opening)) =
                (relation.kind, relation.target)
            {
                ways.entry(relation.subject).or_default().insert(opening);
                ways.entry(opening).or_default().insert(relation.subject);
            }
        }
        let hall = names.iter().find(|(_, name)| *name == "monument_hall");
        let (&hall, _) = hall.ok_or("the Monument Hall")?;
        let (mut reached, mut next) = (BTreeSet::from([hall]), vec![hall]);
        while let Some(at) = next.pop() {
            next.extend(ways[&at].iter().filter(|&&way| reached.insert(way)));
        }
        let chambers: Vec<String> = crate::cavern::embedded()
            .plan()
            .spaces
            .keys()
            .cloned()
            .collect();
        for chamber in chambers {
            let there = reached.iter().any(|at| names.get(at) == Some(&chamber));
            assert!(there, "no way to {chamber}");
        }

        let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
        state.tick = cycle.floor1_expulsion_tick - 1;
        state.run_tick(0.05).await;
    }
    state.run_tick(0.05).await;
    replays(&state, &opened, 10)?;
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Clients that are sent no land walk on map files somebody gave them, so the floor stays, and
/// its narrow passages with it.
#[tokio::test]
async fn without_live_maps_the_floor_keeps_its_shape() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-same")?;
    let opened = floor_lands()?.swap_remove(0);
    let mut state = boot(&path, &opened, false)?;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    assert_eq!(cycle.floor1_seed, 0);
    assert!(Arc::ptr_eq(land(&state)?, &opened));
    let marked = passages(&state);
    mouth(&state)?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    state.run_tick(0.05).await;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("the second cycle")?;
    assert_eq!(cycle.cycle_id, 2);
    assert_eq!(passages(&state), marked, "none was marked again");
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
