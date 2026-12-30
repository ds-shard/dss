//! What gets through the walls and openings of a building, drawn or of the city, comes from the
//! materials table (RFC-0067 §4), each kind from its own row.

use std::collections::BTreeSet;

use uo_data::places::{Materials, Passage, Place};
use uo_data::rafdonia::RafdoniaTerrain;
use uo_ecsr::{Permeability, StructurePlan, WallPortalKind, WallPortalState};
use uo_types::Facet;

use crate::structures::{materials, passage, place_to_structure_plan, through_wall};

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

#[test]
fn a_shut_window_hides_and_muffles() -> Result<(), String> {
    let window = materials()?.openings.window;
    assert!(window.sight < 1_000 && window.sound < 500 && window.gas < 500);
    Ok(())
}

/// The houses of the city are of the same materials as the drawn ones: each wall is what its row
/// says, and so is each opening.
#[test]
fn the_city_reads_the_same_table() -> Result<(), String> {
    let table = materials()?;
    let (width, height) = Facet::Felucca.dimensions();
    let island = RafdoniaTerrain::new(24_301, width, height).map_err(|err| err.to_string())?;
    let numbers = |it: Permeability| (it.sight, it.sound, it.gas, it.heat);
    let mut kinds = BTreeSet::new();
    let mut of_walls = BTreeSet::new();
    for (nth, building) in island.buildings().iter().enumerate() {
        let house = crate::convert_rafdonia_building(nth, building);
        let house = house
            .ok_or_else(|| format!("no plan for building {nth}"))?
            .plan;
        let mut said = BTreeSet::new();
        for wall in building.storeys().flat_map(|it| &it.walls) {
            let row = table.wall(wall.material).ok_or(wall.material)?;
            of_walls.insert(wall.material);
            let through = numbers(through_wall(row));
            said.insert((row.max_integrity, row.flammability, through));
        }
        for it in house.walls.iter().map(|it| it.wall) {
            let found = (it.max_hp, it.flammability, numbers(it.through));
            assert!(said.contains(&found), "building {nth}: {found:?}");
        }
        for portal in &house.portals {
            let outer = house.walls[usize::from(portal.wall)].cells.len() == 1;
            let row = match portal.portal.kind {
                WallPortalKind::Door if outer => table.openings.outer_door,
                WallPortalKind::Door => table.openings.inner_door,
                WallPortalKind::Window => table.openings.window,
                WallPortalKind::Archway => table.openings.archway,
                WallPortalKind::Breach => return Err(format!("building {nth} has a hole")),
            };
            assert_eq!(portal.portal.leaf, passage(row), "building {nth}");
            kinds.insert((portal.portal.kind.as_str(), outer));
        }
        for stair in &house.stairs {
            assert_eq!(stair.link.through, passage(table.openings.stair));
        }
    }
    assert!(
        of_walls.len() > 5 && kinds.len() >= 3,
        "{of_walls:?} {kinds:?}"
    );
    Ok(())
}
