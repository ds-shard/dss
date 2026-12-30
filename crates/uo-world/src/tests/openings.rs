//! What gets through the openings of a drawn building comes from the materials table (RFC-0067 §4),
//! each kind from its own row.

use uo_data::places::{Materials, Passage, Place};
use uo_ecsr::{Permeability, StructurePlan, WallPortalKind, WallPortalState};

use crate::structures::place_to_structure_plan;

/// Two rooms with every opening the drawing has a letter for.
const SHOP: &str = r#"
[document]
format = 1
kind = "building"
id = "openings_shop"
name = "Shop of Openings"

[building]
use = "house"
walls = "fieldstone"
inner_walls = "dark_wood"
roof = "shingle"

[[storeys]]
spaces = { 1 = "hall", 2 = "bedroom" }
plan = """
##==#####
#..1.#.2#
#....+..#
#....X..#
#..t.L..#
#..../..#
###+#####
"""
"#;

/// A row no other opening has.
const fn row(of: u16) -> Passage {
    Passage {
        sight: of,
        sound: of + 1,
        gas: of + 2,
        heat: of + 3,
    }
}

fn is_row(it: Permeability, of: u16) -> bool {
    let row = row(of);
    (it.sight, it.sound, it.gas, it.heat) == (row.sight, row.sound, row.gas, row.heat)
}

/// A table whose openings differ from one another in every number.
fn told_apart() -> Result<Materials, String> {
    let mut materials = Materials::embedded().map_err(|err| err.to_string())?;
    materials.openings.outer_door = row(10);
    materials.openings.inner_door = row(20);
    materials.openings.barricade = row(30);
    materials.openings.window = row(40);
    materials.openings.archway = row(50);
    materials.openings.stair = row(60);
    Ok(materials)
}

/// The rows of the ways of `kind` and `state` through walls between this many rooms.
fn leaves(
    plan: &StructurePlan,
    kind: WallPortalKind,
    state: WallPortalState,
    rooms: usize,
) -> Vec<Permeability> {
    let of = |wall: u16| plan.walls.get(usize::from(wall)).map(|it| it.cells.len());
    plan.portals
        .iter()
        .filter(|it| it.portal.kind == kind && it.portal.state == state)
        .filter(|it| of(it.wall) == Some(rooms))
        .map(|it| it.portal.leaf)
        .collect()
}

#[test]
fn each_opening_lets_through_what_its_row_says() -> Result<(), String> {
    use WallPortalKind::{Archway, Door, Window};
    use WallPortalState::{Barricaded, Closed, Locked, Open};

    let shop = Place::read("openings_shop.toml", SHOP).map_err(|err| err.to_string())?;
    let plan = place_to_structure_plan(&shop, &told_apart()?)?;
    for (kind, state, rooms, of) in [
        (Door, Closed, 1, 10),
        (Door, Closed, 2, 20),
        (Door, Locked, 2, 20),
        (Door, Barricaded, 2, 30),
        (Window, Open, 1, 40),
        (Archway, Open, 2, 50),
    ] {
        let found = leaves(&plan, kind, state, rooms);
        assert!(!found.is_empty(), "no {state:?} {kind:?} of {rooms} rooms");
        assert!(
            found.iter().all(|it| is_row(*it, of)),
            "{kind:?}: {found:?}"
        );
    }
    Ok(())
}

#[test]
fn a_stair_lets_through_what_its_row_says() -> Result<(), String> {
    let places = uo_data::places::Places::embedded().map_err(|err| err.to_string())?;
    let tavern = places.get("inn_tavern").ok_or("a tavern")?;
    let plan = place_to_structure_plan(tavern, &told_apart()?)?;
    assert_eq!(plan.stairs.len(), 1);
    assert!(is_row(plan.stairs[0].link.through, 60));
    Ok(())
}
