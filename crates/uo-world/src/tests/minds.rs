//! What wakes a mind (RFC-0018 §2) when the thing that moved, or that thinks, is no mobile.
#![allow(clippy::expect_used)]

use super::grapple::side_by_side;
use super::leap_and_taunt::{Pick, asks};
use super::portals::run;
use super::*;
use crate::minds::MindScheduler;
use uo_ecsr::{CrisisStage, EcsrWorld, MindAction, MindTier, PhysicalAction};

const HERE: Point3D = Point3D::new(1500, 1600, 0);

/// How many minds the facts recorded in `world` since the last call wake.
fn woken(world: &mut EcsrWorld) -> usize {
    let facts = world.drain_facts();
    let mut minds = MindScheduler::new();
    minds.observe_facts(&facts, 1, world);
    minds.queue_len()
}

fn captain(world: &mut EcsrWorld, facet: Facet, at: Point3D) -> Serial {
    let captain = world
        .spawn_mobile("Captain", Some("Human"), facet, at, None)
        .expect("captain");
    world
        .assign_mind(captain, MindTier::Notable, 5, 1_000)
        .expect("mind");
    captain
}

/// An item laid on the ground wakes the minds near it. One put in a container does not: its
/// place there is a spot in a gump, which is no tile.
#[test]
fn an_item_wakes_the_minds_near_where_it_lies() {
    let mut world = EcsrWorld::new();
    captain(&mut world, Facet::Trammel, HERE);
    let spot = Point3D::new(60, 80, 0);
    captain(&mut world, Facet::Felucca, spot);
    let bag = world.spawn_item("bag", None, None).expect("bag");
    let relic = world.spawn_item("relic", None, None).expect("relic");
    world.set_fact_recording(true);
    assert_eq!(woken(&mut world), 0);

    world
        .place_item_on_ground(relic, Facet::Trammel, HERE)
        .expect("on the ground");
    assert_eq!(woken(&mut world), 1, "laid at the captain's feet");
    world
        .put_in_container_at(relic, bag, Some(spot))
        .expect("in the bag");
    assert_eq!(woken(&mut world), 0, "put in a bag");
}

/// A crisis wakes the minds it reaches, an item's as much as a mobile's.
#[test]
fn a_crisis_wakes_the_mind_of_an_item_it_reaches() {
    let mut world = EcsrWorld::new();
    let relic = |world: &mut EcsrWorld, at| {
        let relic = world.spawn_item("relic", None, None).expect("relic");
        world
            .place_item_on_ground(relic, Facet::Felucca, at)
            .expect("on the ground");
        world
            .assign_mind(relic, MindTier::Common, 5, 1_000)
            .expect("mind");
    };
    captain(&mut world, Facet::Felucca, HERE);
    relic(&mut world, HERE);
    relic(&mut world, Point3D::new(HERE.x + 50, HERE.y, 0));
    world.set_fact_recording(true);
    world
        .spawn_crisis("Blight", None, HERE, 5, 100, CrisisStage::Escalation)
        .expect("crisis");
    assert_eq!(woken(&mut world), 2, "the captain and the relic beside it");
}

/// What the minds of `state` did since its checkpoint, and whether the world let them.
fn mind_acts(state: &ShardState) -> Result<Vec<(MindAction, bool)>, String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let logged = db.commands_after(0).map_err(|e| e.to_string())?;
    let acts = logged.into_iter().filter_map(|logged| {
        let done = logged.record.result.is_ok();
        match logged.record.command {
            GameCommand::MindAct { action, .. } => Some((action, done)),
            _ => None,
        }
    });
    Ok(acts.collect())
}

/// Gives `mobile` a mind that wants to reach a crisis far to the east of where it stands.
fn sent_east(state: &mut ShardState, mobile: Serial) -> Result<(), String> {
    let stands = state.world.mobile_snapshot(mobile);
    let stands = stands.map_err(|e| e.to_string())?;
    let crisis = GameCommand::SpawnCrisis {
        name: "Blight".to_string(),
        facet: Some(stands.facet),
        center: Point3D::new(stands.pos.x + 40, stands.pos.y, stands.pos.z),
        radius: 5,
        intensity: 100,
        stage: CrisisStage::Escalation,
    };
    let mind = GameCommand::AssignMind {
        mobile,
        tier: MindTier::Prominent,
        budget: 5,
        plan_due_tick: 0,
    };
    for command in [crisis, mind] {
        run(state, command)?;
    }
    Ok(())
}

/// Runs `state` for three seconds, in which `mobile` stays where it is and its mind has four
/// turns to act (RFC-0018 §1), none of them refused.
async fn waits(state: &mut ShardState, mobile: Serial) -> Result<Vec<MindAction>, String> {
    let stood = state.world.mobile_snapshot(mobile).map(|m| m.pos);
    for _ in 0..60 {
        state.run_tick(0.05).await;
    }
    assert_eq!(state.world.mobile_snapshot(mobile).map(|m| m.pos), stood);
    let acts = mind_acts(state)?;
    assert!(acts.iter().all(|(_, done)| *done), "{acts:?}");
    assert_eq!(acts.len(), 4, "{acts:?}");
    Ok(acts.into_iter().map(|(action, _)| action).collect())
}

/// A mind whose body is held does something else until it is let go, and the log keeps no
/// refused step of it (#347). Then it walks.
#[tokio::test]
async fn a_mind_whose_body_is_held_does_not_try_to_walk() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    assert_eq!(state.world.grappled_by(bob), Some(ann));
    sent_east(&mut state, bob)?;
    let steps = |acts: &[MindAction]| {
        let steps = acts.iter();
        steps
            .filter(|a| matches!(a, MindAction::StepToward { .. }))
            .count()
    };
    let acts = waits(&mut state, bob).await?;
    assert_eq!(steps(&acts), 0, "{acts:?}");

    let let_go = state.perform_action(ann, PhysicalAction::LetGo).await;
    let_go.map_err(|e| format!("she lets go: {e:?}"))?;
    for _ in 0..60 {
        state.run_tick(0.05).await;
    }
    let acts: Vec<_> = mind_acts(&state)?.into_iter().map(|(a, _)| a).collect();
    assert!(steps(&acts) > 0, "{acts:?}");
    Ok(())
}

/// Nor does it walk into a wall.
#[tokio::test]
async fn a_mind_before_a_wall_does_not_try_to_walk_into_it() -> Result<(), String> {
    let (mut state, _rx, _, bob) = side_by_side().await?;
    // Impassable at (11, 10).
    state.config.terrain = Some(tiny_terrain()?);
    state.config.labyrinth = None;
    let go = GameCommand::Teleport {
        mobile: bob,
        facet: Facet::Felucca,
        to: Point3D::new(10, 10, 0),
    };
    run(&mut state, go)?;
    sent_east(&mut state, bob)?;
    let acts = waits(&mut state, bob).await?;
    let calls = |a: &MindAction| matches!(a, MindAction::Proclaim { .. });
    assert!(acts.iter().all(calls), "{acts:?}");
    Ok(())
}
