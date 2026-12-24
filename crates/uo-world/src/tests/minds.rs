//! What wakes a mind (RFC-0018 §2) when the thing that moved, or that thinks, is no mobile.
#![allow(clippy::expect_used)]

use super::*;
use crate::minds::MindScheduler;
use uo_ecsr::{CrisisStage, EcsrWorld, MindTier};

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
