//! Tunnels that fell in (RFC-0040 §1): a digging tool, a throw or fire clears the way, creatures
//! go round, and each cycle has falls of its own.

use super::floor1::{replays, ticks};
use super::floor1_shape::{boot, replays as floor_replays};
use super::lodes::{give, said, use_on};
use super::portals::{ANN, plaza, run, sent};
use super::*;
use crate::floor1::FLOOR1_HOME;
use crate::harvest::{HARVEST_DELAY_TICKS, Resource, Work};
use uo_ecsr::{PhysicalAction, StimulusKind};

const HERE: Facet = Facet::Felucca;
const ANN_AT: Point3D = Point3D::new(10, 20, 0);
const PIECE_AT: Point3D = Point3D::new(11, 20, 0);
const BOB_AT: Point3D = Point3D::new(60, 60, 0);

/// Ann on open grass, with a piece of `item_type` east of her.
async fn before_a_fall(
    item_type: &str,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, rx, ann, bob) = plaza().await?;
    state.config.terrain = Some(walled_terrain(|_, _| false)?);
    state.config.labyrinth = None;
    for (mobile, to) in [(ann, ANN_AT), (bob, BOB_AT)] {
        let facet = HERE;
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }
    raise(&mut state, item_type, &[PIECE_AT])?;
    let piece = lying(&state, PIECE_AT).ok_or("a piece")?;
    Ok((state, rx, ann, piece))
}

fn raise(state: &mut ShardState, item_type: &str, at: &[Point3D]) -> Result<(), String> {
    assert!(state.ensure_builtin_type(item_type), "{item_type}");
    let command = GameCommand::RaiseBarrier {
        item_type: item_type.to_string(),
        facet: HERE,
        tiles: at.iter().map(|&at| (at, 0x134F)).collect(),
    };
    run(state, command).map(|_| ())
}

/// Bars floor 1's tunnels as the cycle that digs it from `seed` does, and none of another's.
pub(super) fn raise_falls(state: &mut ShardState, seed: u64) -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    run(
        state,
        GameCommand::Labyrinth(LabyrinthCmd::ClearFloor { facet: floor }),
    )?;
    let plan = crate::cavern::plan().map_err(|e| e.to_string())?;
    let echo = uo_data::dungeon::CycleEchoSummary::default();
    let dungeon = uo_data::dungeon::synthesize(&plan, seed, &echo);
    let dungeon = dungeon.map_err(|e| e.to_string())?;
    let heaps = crate::rubble::heaps(&dungeon, (0, 0)).collect();
    state.raise_heaps(floor, heaps);
    assert!(!state.world.barriers(floor).is_empty(), "seed {seed}");
    Ok(())
}

fn lying(state: &ShardState, at: Point3D) -> Option<Serial> {
    let items = state.world.items_in_range(HERE, at, 0);
    items.into_iter().find(|&item| state.world.is_barrier(item))
}

fn integrity(state: &ShardState, item: Serial) -> Option<u16> {
    let matter = state.world.material_state(item).ok().flatten()?;
    Some(matter.integrity)
}

fn step_east(state: &mut ShardState, mobile: Serial) -> Result<(), String> {
    let direction = Direction::East;
    let step = GameCommand::Move {
        mobile,
        direction,
        running: false,
    };
    run(state, step.clone())?;
    run(state, step).map(|_| ())
}

fn wolf(state: &mut ShardState, at: Point3D) -> Result<Serial, String> {
    let wolf = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a wolf".to_string(),
        key: Some(RuleKey::of("wolf")),
        body: 0x00E1,
        hue: 0,
        facet: HERE,
        at,
        home: at,
        range: 0,
        temper: Temper::Aggressive,
        stats: None,
    });
    run(state, wolf)?.ok_or_else(|| "a wolf".to_string())
}

#[tokio::test]
async fn a_pickaxe_clears_fallen_rock() -> Result<(), String> {
    let (mut state, mut rx, ann, rock) = before_a_fall("FallenRock").await?;
    state.ensure_backpack(ann);
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let pickaxe = give(&mut state, pack, "Pickaxe")?;
    assert!(step_east(&mut state, ann).is_err_and(|why| why.contains("Blocked")));

    use_on(&mut state, &mut rx, pickaxe, rock).await?;
    ticks(&mut state, 1).await;
    let mut blows = 0;
    while state.world.contains(rock) && blows < 40 {
        let whole = integrity(&state, rock);
        ticks(&mut state, HARVEST_DELAY_TICKS).await;
        blows += 1;
        assert!(integrity(&state, rock) < whole, "blow {blows} wears it");
    }
    assert_eq!(blows, 7, "at 60 strength, some 11 seconds");
    let packets = sent(&mut rx);
    assert!(
        said(&packets).contains(&"Você quebra o que restava, e o caminho está livre.".to_string())
    );
    let gone = |(to, packet): &(SessionId, ServerPacket)| {
        *to == ANN && matches!(packet, ServerPacket::RemoveEntity { serial } if *serial == rock)
    };
    assert!(packets.iter().any(gone), "off her screen");
    ticks(&mut state, HARVEST_DELAY_TICKS + 1).await;
    assert!(state.harvesting.is_idle(), "nothing left to strike");
    step_east(&mut state, ann)?;
    ticks(&mut state, 1).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Whoever walks off stops striking, and what was worn stays worn.
#[tokio::test]
async fn walking_off_ends_the_blows() -> Result<(), String> {
    let (mut state, mut rx, ann, rock) = before_a_fall("FallenRock").await?;
    state.ensure_backpack(ann);
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let pickaxe = give(&mut state, pack, "Pickaxe")?;
    use_on(&mut state, &mut rx, pickaxe, rock).await?;
    ticks(&mut state, HARVEST_DELAY_TICKS + 1).await;
    let worn = integrity(&state, rock).ok_or("still there")?;
    let far = GameCommand::Teleport {
        mobile: ann,
        facet: HERE,
        to: Point3D::new(30, 20, 0),
    };
    run(&mut state, far)?;
    ticks(&mut state, HARVEST_DELAY_TICKS * 2).await;
    assert!(worn < 1_000, "one blow fell");
    assert_eq!(integrity(&state, rock), Some(worn));
    assert!(state.harvesting.is_idle());
    Ok(())
}

/// Two strike one piece: whoever breaks it is told so, and the other that nothing is left.
#[tokio::test]
async fn two_clear_a_piece_together() -> Result<(), String> {
    let (mut state, mut rx, ann, rock) = before_a_fall("FallenRock").await?;
    let bob = state.world.mobiles_in_range(HERE, BOB_AT, 0);
    let &bob = bob.first().ok_or("Bob")?;
    let beside = GameCommand::Teleport {
        mobile: bob,
        facet: HERE,
        to: Point3D::new(10, 21, 0),
    };
    run(&mut state, beside)?;
    for mobile in [ann, bob] {
        state.ensure_backpack(mobile);
        let pack = state.worn_backpack(mobile).ok_or("a backpack")?;
        let pickaxe = give(&mut state, pack, "Pickaxe")?;
        if mobile == ann {
            use_on(&mut state, &mut rx, pickaxe, rock).await?;
        } else {
            let work = Work {
                tool: pickaxe,
                resource: Resource::Ore,
                facet: HERE,
                pos: PIECE_AT,
                struck: Some(rock),
                done_at: state.tick + HARVEST_DELAY_TICKS / 2,
            };
            state.harvesting.begin(bob, work);
        }
    }
    let mut waited = 0;
    while !state.harvesting.is_idle() && waited < 20 * HARVEST_DELAY_TICKS {
        ticks(&mut state, 1).await;
        waited += 1;
    }
    assert!(!state.world.contains(rock));
    assert!(waited <= 5 * HARVEST_DELAY_TICKS, "faster by two: {waited}");
    let told = said(&sent(&mut rx));
    let last = told.last().map(String::as_str);
    assert_eq!(last, Some("Não sobrou nada."), "Bob broke it");
    Ok(())
}

/// Nobody is seen past a piece, and what is thrown at it lands on it and wears it, with the
/// land loaded or not.
#[tokio::test]
async fn a_piece_hides_what_is_behind_and_stops_a_throw() -> Result<(), String> {
    for land in [true, false] {
        let (mut state, _rx, ann, rock) = before_a_fall("FallenRock").await?;
        if !land {
            state.config.terrain = None;
        }
        let behind = Point3D::new(13, 20, 0);
        let bob = state.world.mobiles_in_range(HERE, BOB_AT, 0);
        let &bob = bob.first().ok_or("Bob")?;
        let to = GameCommand::Teleport {
            mobile: bob,
            facet: HERE,
            to: behind,
        };
        run(&mut state, to)?;
        let terrain = state.config.terrain.clone();
        let sees = |state: &ShardState, target| {
            crate::physical_verbs::in_sight(&state.world, terrain.as_deref(), ann, target).is_ok()
        };
        assert!(sees(&state, rock) && !sees(&state, bob));

        let stone = state
            .world
            .spawn_ground_item("oak_chest", HERE, ANN_AT, 1, None);
        let stone = stone.map_err(|e| e.to_string())?;
        let whole = integrity(&state, rock);
        let throw = PhysicalAction::Throw {
            target: stone,
            dest: behind,
        };
        let thrown = state.perform_action(ann, throw).await;
        thrown.map_err(|e| format!("{e:?}"))?;
        let lies = state.world.ground_item(stone).map_err(|e| e.to_string())?;
        assert_eq!((lies.pos.x, lies.pos.y), (PIECE_AT.x, PIECE_AT.y));
        assert!(integrity(&state, rock) < whole, "the throw wore it");
    }
    Ok(())
}

/// A piece muffles a run: nine tiles off, only the wolf with nothing in between hears it.
#[tokio::test]
async fn a_piece_muffles_steps() -> Result<(), String> {
    let (mut state, _rx, ann, _) = before_a_fall("FallenRock").await?;
    let behind = wolf(&mut state, Point3D::new(19, 20, 0))?;
    let open = wolf(&mut state, Point3D::new(10, 29, 0))?;
    state.step_is_heard(ann, true);
    assert!(state.wander.has_heard(open));
    assert!(!state.wander.has_heard(behind));
    Ok(())
}

/// What bars a tunnel tells what it was: a portcullis takes more blows than rock, and a cracked
/// wall fewer than either.
#[tokio::test]
async fn what_bars_a_tunnel_is_what_its_opening_was() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut state, _rx, ..) = plaza().await?;
    let mut looks = std::collections::BTreeSet::new();
    for seed in 0..12 {
        raise_falls(&mut state, seed)?;
        let lying = state.world.items_in_range(floor, FLOOR1_HOME, u16::MAX);
        for item in lying.into_iter().filter(|&it| state.world.is_barrier(it)) {
            let item = state.world.item_stack(item).map_err(|e| e.to_string())?;
            looks.extend(item.item_type);
        }
    }
    let kinds = ["CrackedWall", "FallenRock", "Portcullis", "Wreck"];
    assert!(looks.iter().map(String::as_str).eq(kinds), "{looks:?}");

    let mut blows = Vec::new();
    for item_type in ["CrackedWall", "FallenRock", "Portcullis"] {
        let (mut state, _rx, ann, piece) = before_a_fall(item_type).await?;
        let mut struck = 1;
        while state.strike_barrier(ann, piece).await && struck < 40 {
            struck += 1;
        }
        blows.push(struck);
    }
    assert!(blows.is_sorted_by(|a, b| a < b), "{blows:?}");
    assert!(blows[2] < 40, "{blows:?}");
    Ok(())
}

/// The wreck of a wooden door burns away; rock does not.
#[tokio::test]
async fn a_wreck_burns_and_rock_does_not() -> Result<(), String> {
    for (item_type, burns) in [("Wreck", true), ("FallenRock", false)] {
        let (mut state, _rx, _, piece) = before_a_fall(item_type).await?;
        for _ in 0..3 {
            let tick = state.tick;
            let fire = GameCommand::ApplyStimulus {
                facet: HERE,
                at: PIECE_AT,
                radius: 0,
                target: Some(piece),
                kind: StimulusKind::Thermal,
                intensity: 1_000,
                tick,
            };
            if state.world.contains(piece) {
                run(&mut state, fire)?;
            }
        }
        ticks(&mut state, 2_400).await;
        assert_eq!(state.world.contains(piece), !burns, "{item_type}");
        assert!(replays(&state)? > 0);
    }
    Ok(())
}

/// A wolf between which and Ann a row of rock lies goes round it, and asks for no step into it.
#[tokio::test]
async fn a_creature_goes_round_fallen_rock() -> Result<(), String> {
    let (mut state, _rx, ann, _) = before_a_fall("FallenRock").await?;
    let row: Vec<_> = (15..=26).map(|y| Point3D::new(13, y, 0)).collect();
    raise(&mut state, "FallenRock", &row)?;
    let wolf = wolf(&mut state, Point3D::new(16, 20, 0))?;
    let target = Some(ann);
    let attack = GameCommand::Combat(CombatCmd::Attack {
        mobile: wolf,
        target,
    });
    run(&mut state, attack)?;
    let mut arrived = false;
    for _ in 0..120 {
        state.run_tick(0.05).await;
        let stands = state.world.mobile_snapshot(wolf);
        let stands = stands.map_err(|e| e.to_string())?.pos;
        arrived |= stands.chebyshev_distance(ANN_AT) == 1;
    }
    assert!(arrived);
    let db = state.db.as_ref().ok_or("a database")?;
    let log = db.load_replay().map_err(|e| e.to_string())?;
    let refused = log.ok_or("a log")?.ops.into_iter().any(|op| match op {
        uo_db::LoggedOp::Command(logged) => {
            matches!(logged.record.command, GameCommand::Move { .. })
                && logged.record.result.is_err()
        }
        uo_db::LoggedOp::Fact(_) => false,
    });
    assert!(!refused, "no step into the rock");
    Ok(())
}

/// Each floor's tunnels fall in where its own map says, what barred the last cycle's is gone,
/// and a replay of the log finds the same.
#[tokio::test]
async fn each_cycle_has_falls_of_its_own() -> Result<(), String> {
    const FLOOR: Facet = Facet::Trammel;
    let (dir, path) = temp_db("floor1-falls")?;
    let opened = floor_lands()?.swap_remove(0);
    let mut state = boot(&path, &opened, true)?;
    let mut before = BTreeSet::new();
    for _ in 0..2 {
        state.run_tick(0.05).await;
        let now = state.world.barriers(FLOOR);
        assert!(!now.is_empty() && now != before, "the new floor's own");
        let items = state.world.items_in_range(FLOOR, FLOOR1_HOME, u16::MAX);
        let pieces = items
            .into_iter()
            .filter(|&item| state.world.is_barrier(item));
        assert_eq!(pieces.count(), now.len(), "one piece a tile");
        let terrain = state.config.terrain.as_ref().ok_or("land")?;
        for &(x, y) in &now {
            let floor = terrain.top_z(FLOOR, x, y).map_err(|e| e.to_string())?;
            let at = Point3D::new(x, y, floor.ok_or("a floor")?);
            let piece = state.world.barrier_at(FLOOR, at);
            assert_eq!(piece, Some(at), "on the tunnel's floor");
        }
        before = now;
        let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
        state.tick = cycle.floor1_expulsion_tick - 1;
        state.run_tick(0.05).await;
    }
    state.run_tick(0.05).await;
    floor_replays(&state, &opened, 10)?;
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
