//! What a step sounds like to an aggressive creature (RFC-0041 §2).

use super::floor1::replays;
use super::leap_and_taunt::{Pick, asks};
use super::portals::{ANN, plaza, run};
use super::*;
use crate::creatures::{LISTEN_PERIOD, STEP_PERIOD};
use uo_ecsr::{FloorPlan, Opening, Space, StimulusKind};
use uo_types::TileRect;

const HERE: Facet = Facet::Felucca;
const DEN: Point3D = Point3D::new(15, 10, 0);

/// Ann at (10, 10) and a wolf at its den, 5 tiles away across a ridge that ends at y = 14.
async fn across_a_ridge() -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String>
{
    let (mut state, rx, ann, bob) = plaza().await?;
    let terrain = tiny_terrain_of(&[], |x, y| if x == 12 && y < 14 { 60 } else { 0 })?;
    state.config.terrain = Some(terrain);
    state.config.labyrinth = None;
    let facet = HERE;
    for (mobile, x) in [(ann, 10), (bob, 50)] {
        let to = Point3D::new(x, 10, 0);
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }
    let wolf = wolf(&mut state, DEN, 0)?;
    Ok((state, rx, ann, wolf))
}

fn wolf(state: &mut ShardState, at: Point3D, range: u8) -> Result<Serial, String> {
    let wolf = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a wolf".to_string(),
        key: Some(RuleKey::of("wolf")),
        body: 0x00E1,
        hue: 0,
        facet: HERE,
        at,
        home: at,
        range,
        temper: Temper::Aggressive,
        stats: None,
    });
    run(state, wolf)?.ok_or_else(|| "a wolf".to_string())
}

/// Ann's client asks for a step that way, turning first if she has to.
async fn step(state: &mut ShardState, ann: Serial, direction: Direction, running: bool) {
    let facing = state.world.mobile_snapshot(ann).map(|s| s.direction);
    let asks = if facing == Ok(direction) { 1 } else { 2 };
    for _ in 0..asks {
        let sequence = state.sessions.entry(ANN).or_default().expected_move_seq;
        state
            .handle_move_request(ANN, direction, running, sequence.raw())
            .await;
    }
}

fn at(state: &ShardState, mobile: Serial) -> Result<Point3D, String> {
    let snapshot = state.world.mobile_snapshot(mobile);
    snapshot.map(|s| s.pos).map_err(|e| e.to_string())
}

/// A wolf that does not see Ann lets her walk by and comes round the ridge when she runs. What it
/// did replays from the log alone.
#[tokio::test]
async fn a_creature_goes_to_see_who_runs_by_out_of_sight() -> Result<(), String> {
    let (mut state, _rx, ann, wolf) = across_a_ridge().await?;
    state.run_tick(0.05).await;
    for direction in [Direction::North, Direction::South] {
        step(&mut state, ann, direction, false).await;
        for _ in 0..STEP_PERIOD * 2 {
            state.run_tick(0.05).await;
        }
    }
    assert_eq!(at(&state, ann)?, Point3D::new(10, 10, 0), "she walked");
    assert_eq!(at(&state, wolf)?, DEN, "it heard nothing");

    step(&mut state, ann, Direction::North, true).await;
    state.run_tick(0.05).await;
    state.run_tick(0.05).await;
    assert!(state.wander.is_walking(wolf), "it goes and sees");
    assert_eq!(state.world.combatant(wolf), None, "whom, it cannot tell");
    for _ in 0..STEP_PERIOD * 12 {
        if state.world.combatant(wolf).is_some() {
            break;
        }
        state.run_tick(0.05).await;
    }
    assert_eq!(
        state.world.combatant(wolf),
        Some(ann),
        "it found her from {:?}",
        at(&state, wolf)?
    );
    state.run_tick(0.05).await;

    replays(&state)?;
    Ok(())
}

/// Who hears a run: nobody that is busy or calm, nor one the sound would take too far from home;
/// and nobody hears a sneak, however fast.
#[tokio::test]
async fn a_run_is_heard_only_by_whoever_would_go() -> Result<(), String> {
    let (mut state, mut rx, ann, near) = across_a_ridge().await?;
    // Heard at 10 tiles with nothing in the way, and at 5 behind the ridge.
    let open = wolf(&mut state, Point3D::new(1, 10, 0), 0)?;
    let muffled = wolf(&mut state, Point3D::new(16, 10, 0), 0)?;
    let calm = wolf(&mut state, Point3D::new(1, 12, 0), 0)?;
    let mut creature = state.world.creature(calm).ok_or("a creature")?;
    creature.temper = Temper::Calm;
    let set = state.world.set_creature(calm, creature);
    set.map_err(|e| e.to_string())?;
    let heard = |state: &mut ShardState| {
        state.step_is_heard(ann, true);
        let heard: Vec<Serial> = [near, open, muffled, calm]
            .into_iter()
            .filter(|&wolf| state.wander.has_heard(wolf))
            .collect();
        state.wander = crate::creatures::Wander::default();
        heard
    };
    assert_eq!(heard(&mut state), [near, open]);

    let hide = |stealth_steps| GameCommand::Hide {
        mobile: ann,
        stealth_steps,
    };
    run(&mut state, hide(3))?;
    assert_eq!(heard(&mut state), [], "she sneaks");
    run(&mut state, hide(0))?;
    assert_eq!(heard(&mut state), [near, open], "she only hid");

    let landing = Pick::Tile(Point3D::new(10, 12, 0));
    asks(&mut state, &mut rx, "leap", landing).await;
    assert_eq!(at(&state, ann)?, Point3D::new(10, 12, 0), "she leapt");
    assert!(state.wander.has_heard(open), "as loud as a run");
    assert!(state.world.hidden(ann).is_none(), "and out of hiding");
    state.wander = crate::creatures::Wander::default();

    let (mobile, target) = (open, Some(near));
    run(
        &mut state,
        GameCommand::Combat(CombatCmd::Attack { mobile, target }),
    )?;
    assert_eq!(heard(&mut state), [near], "the other is busy");
    // Lured this far, it goes no further from its den.
    let (mobile, facet) = (near, HERE);
    for (x, goes) in [(31, true), (32, false)] {
        let to = Point3D::new(x, 30, 0);
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
        let to = Point3D::new(x, 21, 0);
        let mobile = ann;
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
        assert_eq!(!heard(&mut state).is_empty(), goes, "at x = {x}");
    }
    Ok(())
}

/// The sound is the maker's: none for a turn, a stealth step or a ghost, and more for a load and
/// a big body. A tamed creature leaves it to its master.
#[tokio::test]
async fn a_step_sounds_like_whoever_takes_it() -> Result<(), String> {
    let (mut state, _rx, ann, near) = across_a_ridge().await?;
    // Behind the ridge like the first, 7 and 8 tiles from her.
    let further = wolf(&mut state, Point3D::new(17, 10, 0), 0)?;
    let furthest = wolf(&mut state, Point3D::new(18, 10, 0), 0)?;
    let took = |state: &mut ShardState| {
        let heard: Vec<Serial> = [near, further, furthest]
            .into_iter()
            .filter(|&wolf| state.wander.has_heard(wolf))
            .collect();
        state.wander = crate::creatures::Wander::default();
        heard
    };
    let facing = state.world.mobile_snapshot(ann).map(|s| s.direction);
    let (turn, back) = if facing == Ok(Direction::South) {
        (Direction::North, Direction::South)
    } else {
        (Direction::South, Direction::North)
    };
    let sequence = state.sessions.entry(ANN).or_default().expected_move_seq;
    let sequence = sequence.raw();
    state.handle_move_request(ANN, turn, true, sequence).await;
    assert_eq!(at(&state, ann)?, Point3D::new(10, 10, 0));
    assert_eq!(took(&mut state), [], "she only turned");

    let hide = GameCommand::Hide {
        mobile: ann,
        stealth_steps: 1,
    };
    run(&mut state, hide)?;
    step(&mut state, ann, turn, true).await;
    assert_ne!(at(&state, ann)?, Point3D::new(10, 10, 0));
    assert_eq!(took(&mut state), [], "the last stealth step is one too");
    step(&mut state, ann, back, true).await;
    assert_eq!(at(&state, ann)?, Point3D::new(10, 10, 0));
    assert_eq!(took(&mut state), [near], "none left");

    let big = |scale_pct| GameCommand::SetBodyScale {
        mobile: ann,
        scale_pct,
    };
    run(&mut state, big(160))?;
    state.step_is_heard(ann, true);
    assert_eq!(took(&mut state), [near, further, furthest], "a big body");
    run(&mut state, big(100))?;
    load(&mut state, ann)?;
    state.step_is_heard(ann, true);
    assert_eq!(took(&mut state), [near, further], "a full load");

    let (creature, tamer) = (near, ann);
    run(
        &mut state,
        GameCommand::Creature(CreatureCmd::Tame { creature, tamer }),
    )?;
    state.step_is_heard(ann, true);
    assert_eq!(took(&mut state), [further], "the near one is hers");
    // Her load stays with her corpse, so somebody near has to listen.
    let other = wolf(&mut state, DEN, 0)?;
    state.world.kill(ann).map_err(|e| e.to_string())?;
    assert!(state.world.dead(ann).is_some());
    state.step_is_heard(ann, true);
    assert!(!state.wander.has_heard(other), "nobody hears a ghost");
    Ok(())
}

/// Puts more than `mobile` can carry in its pack.
fn load(state: &mut ShardState, mobile: Serial) -> Result<(), String> {
    state.ensure_backpack(mobile);
    let container = state.worn_backpack(mobile).ok_or("a backpack")?;
    let define = GameCommand::DefineItemType {
        item_type: "Anchor".to_string(),
        name: "anchor".to_string(),
        graphic: 0x14F7,
        hue: 0,
        weight: 200,
    };
    run(state, define)?;
    let put = GameCommand::SpawnItemIn {
        item_type: "Anchor".to_string(),
        container,
        at: Point3D::new(60, 80, 0),
        amount: 5,
        hue: None,
    };
    run(state, put).map(|_| ())
}

/// A creature on its way to a sound heeds the next one a second later, not at every step of
/// somebody who runs on.
#[tokio::test]
async fn a_creature_heeds_one_sound_a_second() -> Result<(), String> {
    let (mut state, _rx, ann, wolf) = across_a_ridge().await?;
    state.step_is_heard(ann, true);
    state.run_tick(0.05).await;
    assert!(state.wander.is_walking(wolf) && !state.wander.has_heard(wolf));
    state.step_is_heard(ann, true);
    for _ in 0..LISTEN_PERIOD - 1 {
        state.run_tick(0.05).await;
        assert!(state.wander.has_heard(wolf), "it waits");
    }
    state.run_tick(0.05).await;
    assert!(!state.wander.has_heard(wolf), "a second later it listens");
    Ok(())
}

/// Where a floor has a plan, a sound goes round by its openings (RFC-0040 §1): a run, heard ten
/// tiles off in the open, is heard as far as the one round the ridge lets it, and not at all
/// through rock. A heap that shuts it leaves half of that, until somebody breaks a way through.
#[tokio::test]
async fn an_opening_tells_how_much_of_a_sound_goes_through() -> Result<(), String> {
    let (mut state, _rx, ann, near) = across_a_ridge().await?;
    // Behind the ridge like the first, 8 and 10 tiles from her.
    let further = wolf(&mut state, Point3D::new(18, 10, 0), 0)?;
    let furthest = wolf(&mut state, Point3D::new(20, 10, 0), 0)?;
    let heard = |state: &mut ShardState| {
        state.step_is_heard(ann, true);
        let wolves = [near, further, furthest].into_iter();
        let heard: Vec<Serial> = wolves.filter(|&it| state.wander.has_heard(it)).collect();
        state.wander = crate::creatures::Wander::default();
        heard
    };
    let plan = |state: &mut ShardState, west: TileRect, openings: &[u16]| {
        let hall = |name: &str, area| {
            let space = Space {
                area,
                sound_permille: 1_000,
            };
            (name.to_string(), space)
        };
        let gap = |&sound_permille: &u16| {
            let gap = Opening {
                corridor: vec![TileRect::new(12, 14, 12, 20)],
                sound_permille,
                flooded: false,
            };
            ("gap".to_string(), gap)
        };
        let laid = GameCommand::SetFloorPlan {
            facet: HERE,
            plan: FloorPlan {
                spaces: vec![
                    hall("west", west),
                    hall("east", TileRect::new(13, 0, 30, 30)),
                ],
                openings: openings.iter().map(gap).collect(),
            },
        };
        run(state, laid).map(|_| ())
    };
    let west = TileRect::new(0, 0, 11, 30);
    assert_eq!(heard(&mut state), [near], "half of it, with no plan");
    plan(&mut state, west, &[800])?;
    assert_eq!(heard(&mut state), [near, further], "a wide gap");
    plan(&mut state, west, &[300, 500])?;
    assert_eq!(heard(&mut state), [near], "by the better of two ways");
    plan(&mut state, west, &[400])?;
    assert_eq!(heard(&mut state), [], "a poor one");
    plan(&mut state, west, &[])?;
    assert_eq!(heard(&mut state), [], "none: rock");
    plan(&mut state, TileRect::new(0, 0, 5, 30), &[])?;
    assert_eq!(heard(&mut state), [near], "she stands off the plan");

    plan(&mut state, west, &[1_000])?;
    assert_eq!(heard(&mut state), [near, further, furthest]);
    assert!(state.ensure_builtin_type("FallenRock"));
    let heap = GameCommand::RaiseBarrier {
        item_type: "FallenRock".to_string(),
        facet: HERE,
        tiles: (14..=20)
            .map(|y| (Point3D::new(12, y, 0), 0x134F))
            .collect(),
    };
    run(&mut state, heap)?;
    assert_eq!(heard(&mut state), [near], "past a heap");
    let middle = Point3D::new(12, 17, 0);
    let mut pieces = state.world.items_in_range(HERE, middle, 0).into_iter();
    let piece = pieces.find(|&it| state.world.is_barrier(it));
    let blow = GameCommand::ApplyStimulus {
        facet: HERE,
        at: middle,
        radius: 0,
        target: piece,
        kind: StimulusKind::Kinetic,
        intensity: 1_000,
        tick: state.tick,
    };
    for _ in 0..10 {
        if piece.is_some_and(|it| state.world.contains(it)) {
            run(&mut state, blow.clone())?;
        }
    }
    assert_eq!(state.world.barriers(HERE).len(), 6, "one piece is gone");
    assert_eq!(
        heard(&mut state),
        [near, further, furthest],
        "a way through"
    );
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);
    Ok(())
}
