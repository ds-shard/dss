//! Whom a fire burns, and by how much.

use uo_types::{Facet, Layer, Point3D, Serial};

use crate::chemistry::PARCHMENT_PROPS;
use crate::command::{CombatCmd, GameCommand};
use crate::components::{ATMOSPHERE_HAZARD_INTERVAL_TICKS, MaterialProps, MaterialState};
use crate::world::{EcsrError, EcsrWorld};

const HERE: Facet = Facet::Felucca;
const FIRE: Point3D = Point3D::new(50, 50, 0);

const STEEL: MaterialProps = MaterialProps {
    thermal_resistance: 780,
    flammability: 0,
    ..PARCHMENT_PROPS
};

/// A chest burning at [`FIRE`].
fn light(w: &mut EcsrWorld) -> Result<Serial, EcsrError> {
    let chest = w.spawn_ground_item("oak_chest", HERE, FIRE, 1, None)?;
    let burning = MaterialState {
        ignited: true,
        temperature: 300,
        ..w.material_state(chest)?.unwrap_or_default()
    };
    w.set_material_state(chest, burning)?;
    Ok(chest)
}

fn body(w: &mut EcsrWorld, at: Point3D) -> Result<Serial, EcsrError> {
    w.spawn_mobile("somebody", None, HERE, at, None)
}

/// `mobile` wears something whole of `props` on `layer`.
fn wear(
    w: &mut EcsrWorld,
    mobile: Serial,
    layer: Layer,
    props: MaterialProps,
) -> Result<Serial, EcsrError> {
    let item = w.spawn_item("gear", None, None)?;
    w.set_material_props(item, props)?;
    w.equip_item(item, mobile, layer)?;
    Ok(item)
}

/// What the fires of `w` take from `mobile` at once.
fn toll(w: &EcsrWorld, mobile: Serial) -> u16 {
    w.burns().get(&mobile).copied().unwrap_or(0)
}

#[test]
fn a_fire_hurts_by_how_near_it_is() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    light(&mut w)?;
    // 14 up is the storey above a fire that burns on a table.
    for (dx, z, hits) in [(0, 0, 5), (1, 0, 2), (2, 0, 0), (0, 14, 0), (0, 20, 0)] {
        let who = body(&mut w, Point3D::new(FIRE.x + dx, FIRE.y, z))?;
        assert_eq!(toll(&w, who), hits, "{dx} tiles away at {z}");
    }
    Ok(())
}

#[test]
fn a_bigger_fire_hurts_more_up_to_what_leaves_time_to_flee() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    let (on, beside) = (body(&mut w, FIRE)?, Point3D::new(FIRE.x, FIRE.y + 1, 0));
    let beside = body(&mut w, beside)?;
    let mut tolls = Vec::new();
    for _ in 0..5 {
        light(&mut w)?;
        tolls.push((toll(&w, on), toll(&w, beside)));
    }
    assert_eq!(tolls, [(5, 2), (10, 5), (10, 7), (10, 10), (10, 10)]);
    Ok(())
}

/// A piece shields the part of the body it covers and no other, and only while it is whole.
#[test]
fn what_is_worn_shields_by_its_material() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    let who = body(&mut w, FIRE)?;
    assert_eq!(w.bareness(who), 1_000);
    wear(&mut w, who, Layer::OneHanded, STEEL)?;
    assert_eq!(w.bareness(who), 1_000, "a sword covers nothing");
    wear(&mut w, who, Layer::Gloves, STEEL)?;
    assert_eq!(w.bareness(who), 961, "gloves cover the hands");
    let tunic = wear(&mut w, who, Layer::InnerTorso, STEEL)?;
    assert_eq!(w.bareness(who), 680);
    wear(&mut w, who, Layer::Cloak, PARCHMENT_PROPS)?;
    assert_eq!(w.bareness(who), 676, "paper over steel adds little");
    let whole = w.material_state(tunic)?.unwrap_or_default();
    let broken = MaterialState {
        integrity: 0,
        ..whole
    };
    w.set_material_state(tunic, broken)?;
    assert_eq!(w.bareness(who), 943);
    w.set_material_state(tunic, whole)?;

    light(&mut w)?;
    assert_eq!(toll(&w, who), 3, "of 5");
    Ok(())
}

/// It takes its toll once a second, and whoever pays for the air too pays the worse of the two.
#[test]
fn a_body_pays_once_for_the_air_and_the_flames() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    let (ann, bob) = (body(&mut w, FIRE)?, body(&mut w, FIRE)?);
    light(&mut w)?;
    let hurt = |mobile, damage| GameCommand::Combat(CombatCmd::Hurt { mobile, damage });
    w.plan_burns(ATMOSPHERE_HAZARD_INTERVAL_TICKS);
    assert!(w.drain_pending_commands().is_empty(), "not yet");
    w.plan_burns(ATMOSPHERE_HAZARD_INTERVAL_TICKS + 1);
    for (mobile, by_the_air) in [(bob, 9), (ann, 1)] {
        w.systems.plan(mobile, hurt(mobile, by_the_air));
    }
    assert_eq!(w.drain_pending_commands(), [hurt(ann, 5), hurt(bob, 9)]);
    Ok(())
}
