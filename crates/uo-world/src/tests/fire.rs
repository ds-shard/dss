//! Tests for BIM Cycle 22 (RFC-0067 §7): safe fire pacing gives occupants time to flee with
//! early warnings and lower per-second hazard damage, a burning wooden house collapses top-down
//! leaving rubble, and a stone building stays standing under the same heat.

use uo_data::places::{Materials, Place};
use uo_ecsr::{CreatureCmd, GameCommand, StructureCmd, Temper};
use uo_types::{Facet, Point3D};

use crate::{
    COLLAPSE_WARNING_TICKS, HeadlessShard, ShardConfig, StructurePlacement, compile_place,
    place_to_structure_plan,
};

const WOODEN_HOUSE_TOML: &str = r#"
[document]
format = 1
kind = "building"
id = "wooden_house_test"
name = "Wooden House"

[building]
use = "house"
walls = "dark_wood"
inner_walls = "dark_wood"
roof = "shingle"

[[storeys]]
spaces = { 1 = "hall", 2 = "kitchen" }
plan = """
###==#######=##
#f........#o.g#
#..t...t..#...#
#..q...q..+..2#
#..1......#...#
#n........#..x#
#.........#..s#
#..>>>>...#...#
#.........#...#
###+###==###=##
"""

[[storeys]]
spaces = { 1 = "hall", 2 = "bedroom", 3 = "bedroom" }
plan = """
###==#####==###
#b...a#b.....d#
#.....#.......#
#..2..#...3...#
#d...u#......a#
###+######+####
#k.........c.u#
#...:::...1...#
#n............#
###==#####==###
"""
"#;

#[tokio::test]
async fn burning_wooden_house_gives_time_to_flee_and_collapses() -> Result<(), String> {
    let place =
        Place::read("wooden_house_test.toml", WOODEN_HOUSE_TOML).map_err(|err| err.to_string())?;
    let materials = Materials::embedded().map_err(|err| err.to_string())?;
    let plan = place_to_structure_plan(&place, &materials)?;
    let at = Point3D::new(1_000, 1_000, 0);

    let mut shard = HeadlessShard::open(ShardConfig {
        structures: vec![StructurePlacement::from_plan(plan, Facet::Felucca, at, 0)],
        ..ShardConfig::default()
    })
    .map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    let serial = shard.world().structures()[0].serial;

    // Spawn a 100 HP occupant inside the ground-floor hall.
    let inside = Point3D::new(at.x + 2, at.y + 4, 0);
    let occupant = shard
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "resident".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: inside,
            home: inside,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
        .map_err(|err| format!("{err:?}"))?
        .ok_or("occupant has no serial")?;
    let hits_start = shard
        .world()
        .vitals_of(occupant)
        .map_err(|err| err.to_string())?
        .hits;
    assert_eq!(hits_start, 100);

    // Ignite the ground-floor hall.
    let hall = shard
        .world()
        .structure(serial)
        .and_then(|s| s.cell_at(inside).map(|c| c.serial))
        .ok_or("hall cell missing")?;
    shard
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: hall,
            smoke_delta: 10_000,
            heat_delta_milli_c: 350_000,
        }))
        .map_err(|err| format!("{err:?}"))?;

    // After 60 ticks (3 seconds) the occupant must still have plenty of HP to flee.
    for _ in 0..60 {
        shard.step_default_tick().await;
    }
    let hits_after_3s = shard
        .world()
        .vitals_of(occupant)
        .map_err(|err| err.to_string())?
        .hits;
    assert!(
        hits_after_3s >= 50,
        "occupant took too much damage in 3 s: {hits_after_3s}/{hits_start}"
    );
    assert!(
        hits_after_3s < hits_start,
        "expected occupant in burning room to take some hazard damage"
    );

    // Flee outside the building footprint: no more smoke/heat damage.
    let outside = Point3D::new(at.x - 5, at.y + 4, 0);
    shard
        .apply_command(GameCommand::Teleport {
            mobile: occupant,
            facet: Facet::Felucca,
            to: outside,
        })
        .map_err(|err| format!("{err:?}"))?;
    let hits_fled = shard
        .world()
        .vitals_of(occupant)
        .map_err(|err| err.to_string())?
        .hits;
    for _ in 0..40 {
        shard.step_default_tick().await;
    }
    let hits_outside_later = shard
        .world()
        .vitals_of(occupant)
        .map_err(|err| err.to_string())?
        .hits;
    assert_eq!(
        hits_outside_later, hits_fled,
        "occupant outside burning house must stop taking hazard damage"
    );

    // Advance enough ticks for wooden ground walls to burn through and the warning window to pass.
    for _ in 0..(40 + COLLAPSE_WARNING_TICKS) {
        shard.step_default_tick().await;
    }

    let after = shard
        .world()
        .structure(serial)
        .ok_or("structure disappeared")?;
    assert!(
        after
            .walls
            .iter()
            .any(|w| w.wall.level == 0 && w.wall.hp == 0),
        "expected wooden ground-floor walls to burn through"
    );
    assert!(
        after
            .walls
            .iter()
            .any(|w| w.wall.level > 0 && w.wall.hp == 0),
        "expected unsupported upper-storey walls to collapse after fire"
    );
    let rubble_count = shard
        .world()
        .items_in_range(Facet::Felucca, at, 32)
        .into_iter()
        .filter(|&item| {
            shard
                .world()
                .item_stack(item)
                .ok()
                .and_then(|s| s.item_type)
                .as_deref()
                == Some("WallRubble")
        })
        .count();
    assert!(rubble_count > 0, "expected WallRubble after collapse");
    Ok(())
}

#[tokio::test]
async fn stone_building_does_not_burn_or_collapse_under_fire() -> Result<(), String> {
    let temple = compile_place("temple")?;
    let at = Point3D::new(1_000, 1_000, 0);
    let mut shard = HeadlessShard::open(ShardConfig {
        structures: vec![StructurePlacement::from_plan(temple, Facet::Felucca, at, 0)],
        ..ShardConfig::default()
    })
    .map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    let serial = shard.world().structures()[0].serial;

    let cell = shard
        .world()
        .structure(serial)
        .and_then(|s| s.cells.first().map(|c| c.serial))
        .ok_or("temple has no cells")?;
    shard
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell,
            smoke_delta: 5_000,
            heat_delta_milli_c: 350_000,
        }))
        .map_err(|err| format!("{err:?}"))?;

    for _ in 0..80 {
        shard.step_default_tick().await;
    }

    let after = shard
        .world()
        .structure(serial)
        .ok_or("temple disappeared")?;
    assert!(
        after.walls.iter().all(|w| w.wall.hp == w.wall.max_hp),
        "stone walls must not burn or collapse"
    );
    let rubble_count = shard
        .world()
        .items_in_range(Facet::Felucca, at, 32)
        .into_iter()
        .filter(|&item| {
            shard
                .world()
                .item_stack(item)
                .ok()
                .and_then(|s| s.item_type)
                .as_deref()
                == Some("WallRubble")
        })
        .count();
    assert_eq!(rubble_count, 0, "stone temple must leave no rubble");
    Ok(())
}
