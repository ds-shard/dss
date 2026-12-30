//! A step visits only the matter it can change (#283).

use uo_types::{Facet, Layer, Point3D, Serial};

use super::*;
use crate::fact::Fact;

/// A small repeatable generator of numbers.
struct Dice(u64);

impl Dice {
    /// A number from 0 to `sides - 1`.
    fn roll(&mut self, sides: u16) -> u16 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % u64::from(sides)) as u16
    }
}

/// A crowded corner of a world, the same for the same `seed`: matter on the ground of two storeys,
/// nested in chests, in a bag that is made of nothing, worn, and in the pack of somebody who is
/// logged out, some of it burning, wet, cold or broken, over marks of every kind.
fn corner(seed: u64) -> Result<EcsrWorld, EcsrError> {
    const FACET: Facet = Facet::Felucca;
    let mut dice = Dice(seed);
    let mut w = EcsrWorld::new();
    let spot = |dice: &mut Dice| {
        let storey = if dice.roll(4) == 0 { 20 } else { 0 };
        Point3D::new(50 + dice.roll(7), 50 + dice.roll(7), storey)
    };

    let mut holders: Vec<Serial> = Vec::new();
    for n in 0..4u16 {
        let at = spot(&mut dice);
        let who = match n {
            0 | 1 => w.spawn_mobile(format!("m{n}"), None, FACET, at, None)?,
            _ => w.spawn_character(u64::from(n), 0, format!("m{n}"), FACET, at)?,
        };
        let pack = w.spawn_item("bag", None, None)?;
        w.equip_item(pack, who, Layer::Backpack)?;
        let cloak = w.spawn_item("cloak", Some("cloth_cloak"), None)?;
        w.equip_item(cloak, who, Layer::Cloak)?;
        holders.push(pack);
        if n == 2 {
            w.set_character_online(who, true)?;
        }
    }
    let mut matter = Vec::new();
    for _ in 0..40 {
        let kind = SEEDED_MATERIALS[usize::from(dice.roll(6))].name;
        let at = spot(&mut dice);
        let item = w.spawn_ground_item(kind, FACET, at, 1, None)?;
        if dice.roll(2) == 0 {
            let holder = holders[usize::from(dice.roll(holders.len() as u16))];
            w.put_in_container(item, holder)?;
        }
        if kind == "oak_chest" || kind == "iron_lockbox" {
            holders.push(item);
        }
        matter.push(item);
    }
    for item in matter {
        let mut state = w.material_state(item)?.unwrap_or_default();
        match dice.roll(8) {
            0 => {
                state.ignited = true;
                state.temperature = 200 + dice.roll(600) as i16;
            }
            1 => state.wetness = 1 + dice.roll(1000),
            2 => state.temperature = dice.roll(600) as i16 - 100,
            3 => state.integrity = dice.roll(4),
            4 => state.contamination = dice.roll(1001),
            _ => {}
        }
        w.set_material_state(item, state)?;
    }
    for _ in 0..12 {
        let kind = [
            MarkKind::Puddle,
            MarkKind::OilSlick,
            MarkKind::SaltLine,
            MarkKind::MiasmaResidue,
            MarkKind::MiasmaResidue,
        ][usize::from(dice.roll(5))];
        let (at, strength) = (spot(&mut dice), 1 + dice.roll(1000));
        w.place_terrain_mark(FACET, at, kind, strength, 0, u64::from(dice.roll(30)))?;
    }
    Ok(w)
}

/// Everything with a material state, sorted by serial: what a step used to visit.
fn all_matter(w: &EcsrWorld) -> Vec<Serial> {
    let mut all = Vec::new();
    w.queries.active_chemistry.each(|(s, _)| all.push(s.0));
    all.sort_unstable();
    all
}

/// Visiting only what can change leaves the world, and the facts of how it came to be, as visiting
/// everything does, and whatever a step destroys was listed before it.
#[test]
fn a_step_changes_what_a_step_over_everything_does() -> Result<(), EcsrError> {
    let (mut visited, mut existing, mut destroyed) = (0, 0, 0);
    for seed in 1..=16 {
        let (mut some, mut every) = (corner(seed)?, corner(seed)?);
        assert_eq!(some.snapshot(), every.snapshot(), "seed {seed}");
        some.set_fact_recording(true);
        every.set_fact_recording(true);
        for tick in 1..=15 {
            let all = all_matter(&every);
            let listed = some.perishables();
            let before = all_matter(&some);
            let report = some.step_chemistry(tick)?;
            let mut expected = every.step_matter(&all, tick)?;
            existing += expected.entities_stepped;
            visited += report.entities_stepped;
            expected.entities_stepped = report.entities_stepped;
            assert_eq!(report, expected, "seed {seed}, tick {tick}");
            assert_eq!(
                some.snapshot(),
                every.snapshot(),
                "seed {seed}, tick {tick}"
            );
            assert_eq!(some.drain_facts(), every.drain_facts(), "seed {seed}");
            for item in before.into_iter().filter(|&item| !some.contains(item)) {
                destroyed += 1;
                assert!(listed.contains(&item), "seed {seed}, tick {tick}: {item}");
            }
        }
    }
    assert!(destroyed > 100, "{destroyed} destroyed");
    assert!(visited < existing, "{visited} of {existing}");
    Ok(())
}

/// What nothing acts on is not visited, wherever it lies, and one fading puddle does not change
/// that.
#[test]
fn matter_at_rest_is_not_visited() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    let at = Point3D::new(50, 50, 0);
    let chest = w.spawn_ground_item("oak_chest", Facet::Felucca, at, 1, None)?;
    for _ in 0..10 {
        let page = w.spawn_ground_item("parchment", Facet::Felucca, at, 1, None)?;
        w.put_in_container(page, chest)?;
    }
    let puddle = w.place_terrain_mark(Facet::Felucca, at, MarkKind::Puddle, 900, 0, 40)?;
    assert!(w.has_active_chemistry());
    assert_eq!(w.perishables(), [puddle]);
    assert_eq!(w.step_chemistry(1)?.entities_stepped, 0);

    // Someone who logged out there still has a cloak on, which the miasma eats too.
    let away = w.spawn_character(1, 0, "Away", Facet::Felucca, at)?;
    let cloak = w.spawn_item("cloak", Some("cloth_cloak"), None)?;
    w.equip_item(cloak, away, Layer::Cloak)?;
    w.place_terrain_mark(Facet::Felucca, at, MarkKind::MiasmaResidue, 300, 1, 40)?;
    assert!(w.perishables().contains(&cloak));
    assert_eq!(w.step_chemistry(2)?.entities_stepped, 12);
    let soiled = w.material_state(cloak)?.map(|state| state.contamination);
    assert!(soiled > Some(0), "{soiled:?}");
    Ok(())
}

/// A chest burns up on the ground floor: what lies beside it or on a table over it burns too, and
/// what lies over them on the storey above feels neither (#679).
#[test]
fn a_fire_heats_its_own_storey_alone() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    let page = |w: &mut EcsrWorld, dx: u16, z: i8| {
        let at = Point3D::new(50 + dx, 50, z);
        w.spawn_ground_item("parchment", Facet::Felucca, at, 1, None)
    };
    let below = [page(&mut w, 1, 0)?, page(&mut w, 0, 6)?];
    let above = [page(&mut w, 0, 20)?, page(&mut w, 1, 20)?];
    let cold = [w.material_state(above[0])?, w.material_state(above[1])?];
    let at = Point3D::new(50, 50, 0);
    let chest = w.spawn_ground_item("oak_chest", Facet::Felucca, at, 1, None)?;
    let burning = MaterialState {
        ignited: true,
        ..w.material_state(chest)?.unwrap_or_default()
    };
    w.set_material_state(chest, burning)?;
    assert!(!w.perishables().iter().any(|it| above.contains(it)));
    for tick in 1..=200 {
        w.step_chemistry(tick)?;
    }
    assert!(!w.contains(chest), "it burned up");
    assert!(!below.iter().any(|&page| w.contains(page)), "with them");
    let after = [w.material_state(above[0])?, w.material_state(above[1])?];
    assert_eq!(after, cold);
    Ok(())
}

/// Water thrown on a tile wets it, those beside it and what lies on a table there, and nothing on
/// the storey above or below (#640).
#[test]
fn water_wets_its_own_storey_alone() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    let page = |w: &mut EcsrWorld, dx: u16, z: i8| {
        let at = Point3D::new(50 + dx, 50, z);
        w.spawn_ground_item("parchment", Facet::Felucca, at, 1, None)
    };
    let (far, near) = (page(&mut w, 2, 20)?, page(&mut w, 1, 20)?);
    let (under, table) = (page(&mut w, 0, 20)?, page(&mut w, 0, 26)?);
    let others = [
        page(&mut w, 0, 0)?,
        page(&mut w, 1, 0)?,
        page(&mut w, 0, 40)?,
    ];
    let at = Point3D::new(50, 50, 20);
    w.apply_stimulus(
        Facet::Felucca,
        at,
        1,
        None,
        StimulusKind::Moisture,
        1_000,
        1,
    )?;
    let wetness = |item| {
        w.material_state(item)
            .map(|it| it.map_or(0, |it| it.wetness))
    };
    assert!(wetness(under)? > wetness(near)? && wetness(near)? > 0);
    assert_eq!(wetness(table)?, wetness(under)?);
    assert_eq!(wetness(far)?, 0, "out of reach");
    for other in others {
        assert_eq!(wetness(other)?, 0);
    }
    Ok(())
}

/// What is made of a matter keeps the points it had lost when the matter is defined again, as
/// facts by serial; what has a matter of its own, or was broken, stays as it was.
#[test]
fn a_matter_defined_again_leaves_each_thing_what_it_had_lost() -> Result<(), EcsrError> {
    let mut w = EcsrWorld::new();
    let oak = |most: u16| MaterialProps {
        flammability: 700,
        max_integrity: most,
        ..MaterialProps::default()
    };
    let define =
        |w: &mut EcsrWorld, most| w.define_material_prefab("Crate", "crate", 1, 0, 1, oak(most));
    define(&mut w, 600)?;
    let at = Point3D::new(50, 50, 0);
    let mut place = |left: Option<u16>| {
        let item = w.spawn_ground_item("Crate", Facet::Felucca, at, 1, None)?;
        let state = w.material_state(item)?.unwrap_or_default();
        let integrity = left.unwrap_or(state.integrity);
        let burnt = MaterialState {
            integrity,
            wetness: 300,
            ..state
        };
        w.set_material_state(item, burnt)?;
        Ok::<_, EcsrError>(item)
    };
    let (whole, worn, broken) = (place(None)?, place(Some(450))?, place(Some(0))?);
    let other = place(None)?;
    w.set_material_props(other, oak(600))?;

    let left = |w: &EcsrWorld| {
        [whole, worn, broken, other].map(|it| {
            let state = w.material_state(it).ok().flatten();
            state.map(|state| (state.integrity, state.wetness))
        })
    };
    w.set_fact_recording(true);
    define(&mut w, 950)?;
    assert_eq!(left(&w), [950, 800, 0, 600].map(|it| Some((it, 300))));
    let facts = w.drain_facts();
    let touched: Vec<Serial> = facts
        .iter()
        .filter_map(|fact| match fact {
            Fact::SetComponent { serial, .. } => Some(*serial),
            _ => None,
        })
        .collect();
    assert_eq!(touched, [whole, worn]);
    define(&mut w, 100)?;
    assert_eq!(left(&w), [100, 1, 0, 600].map(|it| Some((it, 300))));
    w.drain_facts();
    define(&mut w, 100)?;
    assert!(w.drain_facts().is_empty(), "the same again");
    Ok(())
}
