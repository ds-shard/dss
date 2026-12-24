//! The first floor takes a new shape with each cycle (RFC-0040 §3): the shard walks its players
//! on it, a restart finds it again, and a replay of the log digs the same.

use std::path::Path;

use uo_data::{RafdoniaTerrain, StepOutcome};

use super::*;
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::replay::replay;

const FLOOR: Facet = Facet::Trammel;

/// A shard on the database at `path`, with Rafdonia's plaza and the first floor as `opened`
/// has it, that sends clients its land or not.
fn boot(path: &Path, opened: &Arc<ClientData>, live_map: bool) -> Result<ShardState, String> {
    let (mut db, recovery) =
        open_db(Some(path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(|e| e.to_string())?;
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
    let (tx, _rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        config,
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
fn replays(state: &ShardState, opened: &ClientData, least: usize) -> Result<(), String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: Some(opened),
        spawn: state.config.spawn,
        tick: 0,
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
    let opened = floor1_lands()?.swap_remove(0);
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

/// A pet its master left where the next cycle has rock is found in a chamber; one that stands on
/// open ground stays.
#[tokio::test]
async fn a_pet_left_behind_is_not_walled_in() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-pet")?;
    let opened = floor1_lands()?.swap_remove(0);
    let mut state = boot(&path, &opened, true)?;
    let run = |state: &mut ShardState, command: GameCommand| {
        let what = format!("{command:?}");
        let done = state.apply_command(command);
        done.map_err(|e| format!("{what}: {e:?}"))
    };
    let ann = run(
        &mut state,
        GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        },
    )?
    .ok_or("a character")?;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    let first = Arc::clone(land(&state)?);
    let (_, second) = state.next_floor1(2);
    let second = second.ok_or("the next floor")?;
    let stands =
        |land: &ClientData, at: Point3D| matches!(land.top_z(FLOOR, at.x, at.y), Ok(Some(_)));
    let mut tiles = (300..900)
        .step_by(8)
        .flat_map(|x| (300..900).step_by(4).map(move |y| Point3D::new(x, y, 0)));
    let tunnel = tiles
        .find(|&at| stands(&first, at) && !stands(&second, at))
        .ok_or("a tunnel that closes")?;
    let hall = crate::floor1::FLOOR1_HOME;
    let mut pets = Vec::new();
    for at in [tunnel, hall] {
        let pet = GameCommand::SpawnCreature {
            name: "a dog".to_string(),
            body: 0x00D9,
            hue: 0,
            temper: uo_ecsr::Temper::Calm,
            facet: FLOOR,
            at,
            home: at,
            range: 4,
            stats: None,
        };
        let creature = run(&mut state, pet)?.ok_or("a dog")?;
        let tamer = ann;
        run(&mut state, GameCommand::Tame { tamer, creature })?;
        let pet = creature;
        pets.push(pet);
    }
    state.tick = cycle.floor1_expulsion_tick - 1;
    state.run_tick(0.05).await;
    state.run_tick(0.05).await;
    let place = |pet: &Serial| state.world.entity_placement(*pet).map(|(_, at)| at);
    let found = place(&pets[0]).ok_or("the pet")?;
    assert_ne!(found, tunnel);
    assert!(stands(land(&state)?, found), "{found:?}");
    assert_eq!(place(&pets[1]), Some(hall));
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Clients that are sent no land walk on map files somebody gave them, so the floor stays.
#[tokio::test]
async fn without_live_maps_the_floor_keeps_its_shape() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-same")?;
    let opened = floor1_lands()?.swap_remove(0);
    let mut state = boot(&path, &opened, false)?;
    state.run_tick(0.05).await;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    assert_eq!(cycle.floor1_seed, 0);
    assert!(Arc::ptr_eq(land(&state)?, &opened));
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
