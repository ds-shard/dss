//! Tests for BIM Cycle 20 (RFC-0067 §7, Emenda 1 §2): unified blast attenuation, top-down
//! collapse of unsupported upper walls, rubble persistence across restart, falling mobiles, and
//! non-building bridge pillar collapse using the same Flecs `Supports` graph.

use std::collections::BTreeMap;

use uo_ecsr::{
    BoundarySegment, CreatureCmd, Enclosure, GameCommand, Permeability, PlannedCell, PlannedWall,
    SpaceCell, StructurePlan, TILE_Q, Temper,
};
use uo_types::{Facet, Point3D};

use crate::{
    COLLAPSE_WARNING_TICKS, FALL_DAMAGE_PER_STOREY, HeadlessShard, ShardConfig, StructurePlacement,
    blast_damage_at, compile_place,
};

#[test]
fn blast_damage_attenuates_linearly_with_distance_and_zero_outside_radius() {
    assert_eq!(blast_damage_at(1_200, 0, 3), 1_200);
    assert_eq!(blast_damage_at(1_200, 1, 3), 900);
    assert_eq!(blast_damage_at(1_200, 2, 3), 600);
    assert_eq!(blast_damage_at(1_200, 3, 3), 300);
    assert_eq!(blast_damage_at(1_200, 4, 3), 0);
    assert_eq!(blast_damage_at(0, 0, 3), 0);
}

#[tokio::test]
async fn bomb_beside_two_storey_building_collapses_section_and_persists_on_restart()
-> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("dss_cycle20_collapse_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let db_path = dir.join("world.db");

    let tavern = compile_place("inn_tavern")?;
    let at = Point3D::new(1_000, 1_000, 0);
    let mut cfg = ShardConfig {
        db_path: Some(db_path.clone()),
        structures: vec![StructurePlacement::from_plan(tavern, Facet::Felucca, at, 0)],
        ..ShardConfig::default()
    };
    cfg.history_retention = None;

    let mut shard = HeadlessShard::open(cfg.clone()).map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    let structure_serial = shard.world().structures()[0].serial;

    // Place a mobile on storey 1 inside s1_r2 (above the west outer wall at local (0, 3)).
    let upper_pos = Point3D::new(at.x + 2, at.y + 2, 20);
    let bystander = shard
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "watcher".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: upper_pos,
            home: upper_pos,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
        .map_err(|err| format!("{err:?}"))?
        .ok_or("spawned watcher has no serial")?;
    let hits_before = shard
        .world()
        .vitals_of(bystander)
        .map_err(|err| err.to_string())?
        .hits;

    // Detonate a bomb directly beside the load-bearing west ground wall at local (1, 3).
    let blast_center = Point3D::new(at.x + 1, at.y + 3, 0);
    let report = shard
        .detonate_bomb(Facet::Felucca, blast_center, 3, 1_200)
        .await;
    assert!(report.walls_hit >= 2, "{report:?}");
    assert!(report.walls_broken >= 1, "{report:?}");
    assert!(
        report.collapses_scheduled >= 1,
        "expected unsupported upper wall(s) scheduled: {report:?}"
    );

    // Step through the warning window so the top-down collapse fires.
    for _ in 0..=COLLAPSE_WARNING_TICKS {
        shard.step_default_tick().await;
    }

    let structure_after = shard
        .world()
        .structure(structure_serial)
        .ok_or("structure disappeared")?;
    let broken_upper: Vec<_> = structure_after
        .walls
        .iter()
        .filter(|w| w.wall.level > 0 && w.wall.hp == 0)
        .collect();
    assert!(
        !broken_upper.is_empty(),
        "expected at least one collapsed upper-storey wall"
    );

    let wall_hp_before_restart: BTreeMap<_, _> = structure_after
        .walls
        .iter()
        .map(|w| (w.serial, w.wall.hp))
        .collect();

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
    assert!(
        rubble_count >= 1,
        "expected WallRubble spawned after collapse"
    );

    let watcher_after = shard
        .world()
        .mobile_snapshot(bystander)
        .map_err(|err| err.to_string())?;
    assert_eq!(watcher_after.pos.z, 0, "watcher should drop to ground Z");
    let hits_after = shard
        .world()
        .vitals_of(bystander)
        .map_err(|err| err.to_string())?
        .hits;
    assert_eq!(
        hits_after,
        hits_before.saturating_sub(FALL_DAMAGE_PER_STOREY)
    );

    // Persist and reopen: the ruin must match identically.
    assert!(shard.save_checkpoint());
    drop(shard);

    let reopened = HeadlessShard::open(ShardConfig {
        db_path: Some(db_path),
        structures: Vec::new(),
        history_retention: None,
        ..ShardConfig::default()
    })
    .map_err(|err| err.to_string())?;
    let structure_reopened = reopened
        .world()
        .structure(structure_serial)
        .ok_or("structure missing after restart")?;
    let wall_hp_after_restart: BTreeMap<_, _> = structure_reopened
        .walls
        .iter()
        .map(|w| (w.serial, w.wall.hp))
        .collect();
    assert_eq!(wall_hp_before_restart, wall_hp_after_restart);

    let rubble_reopened = reopened
        .world()
        .items_in_range(Facet::Felucca, at, 32)
        .into_iter()
        .filter(|&item| {
            reopened
                .world()
                .item_stack(item)
                .ok()
                .and_then(|s| s.item_type)
                .as_deref()
                == Some("WallRubble")
        })
        .count();
    assert_eq!(rubble_count, rubble_reopened);

    let watcher_reopened = reopened
        .world()
        .mobile_snapshot(bystander)
        .map_err(|err| err.to_string())?;
    assert_eq!(watcher_reopened.pos, watcher_after.pos);
    let hits_reopened = reopened
        .world()
        .vitals_of(bystander)
        .map_err(|err| err.to_string())?
        .hits;
    assert_eq!(hits_reopened, hits_after);

    drop(reopened);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// Emenda 1 §2: a non-building natural bridge pillar at level 0 supporting an upper bridge deck
/// wall at level 1 via Flecs `Supports` collapses through the exact same pipeline.
#[tokio::test]
async fn bridge_pillar_collapse_uses_same_supports_graph() -> Result<(), String> {
    let at = Point3D::new(1_100, 1_100, 0);
    let seg = |level: i16| BoundarySegment {
        level,
        p0_q: [0, 0],
        p1_q: [TILE_Q * 2, 0],
        thickness_mm: 500,
        height_mm: 2_000,
        assembly: 1,
        hp: 1_000,
        max_hp: 1_000,
        load_bearing: true,
        flammability: 0,
        through: Permeability {
            sight: 0,
            sound: 200,
            gas: 0,
            heat: 50,
        },
    };
    let plan = StructurePlan {
        blueprint: "canyon_bridge_span".to_string(),
        blueprint_hash: [0x20; 32],
        cells: vec![
            PlannedCell {
                key: 1,
                name: "pillar_base".to_string(),
                cell: SpaceCell {
                    level: 0,
                    min_q: [0, 0],
                    max_q: [TILE_Q * 2, TILE_Q],
                    floor_z_mm: 0,
                    clear_height_mm: 2_000,
                    volume_dm3: 4_000,
                    enclosure: Enclosure::SemiOpen,
                    playable: true,
                    cutaway_group: 1,
                },
            },
            PlannedCell {
                key: 2,
                name: "bridge_deck".to_string(),
                cell: SpaceCell {
                    level: 1,
                    min_q: [0, 0],
                    max_q: [TILE_Q * 2, TILE_Q],
                    floor_z_mm: 2_000,
                    clear_height_mm: 2_000,
                    volume_dm3: 4_000,
                    enclosure: Enclosure::SemiOpen,
                    playable: true,
                    cutaway_group: 2,
                },
            },
        ],
        walls: vec![
            PlannedWall {
                key: 10,
                wall: seg(0),
                cells: vec![0],
            },
            PlannedWall {
                key: 11,
                wall: seg(1),
                cells: vec![1],
            },
        ],
        portals: Vec::new(),
        walls_on_map: false,
        stairs: Vec::new(),
    };

    let mut shard = HeadlessShard::open(ShardConfig {
        structures: vec![StructurePlacement::from_plan(plan, Facet::Felucca, at, 0)],
        ..ShardConfig::default()
    })
    .map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    let s_serial = shard.world().structures()[0].serial;

    // Verify Flecs Supports edge connects pillar (level 0) -> deck (level 1).
    let s = shard.world().structure(s_serial).ok_or("no bridge")?;
    let pillar = s
        .walls
        .iter()
        .find(|w| w.wall.level == 0)
        .ok_or("no pillar")?
        .serial;
    let deck = s
        .walls
        .iter()
        .find(|w| w.wall.level == 1)
        .ok_or("no deck")?
        .serial;
    assert_eq!(shard.world().supported_walls(pillar), vec![deck]);
    assert_eq!(shard.world().supporting_walls(deck), vec![pillar]);

    let report = shard
        .detonate_bomb(Facet::Felucca, Point3D::new(at.x + 1, at.y, 0), 2, 1_200)
        .await;
    assert_eq!(report.walls_broken, 1);
    assert_eq!(report.collapses_scheduled, 1);

    for _ in 0..=COLLAPSE_WARNING_TICKS {
        shard.step_default_tick().await;
    }

    let s_after = shard.world().structure(s_serial).ok_or("no bridge")?;
    let deck_hp = s_after
        .walls
        .iter()
        .find(|w| w.serial == deck)
        .map(|w| w.wall.hp);
    assert_eq!(deck_hp, Some(0), "bridge deck must collapse after warning");
    assert!(
        shard
            .world()
            .items_in_range(Facet::Felucca, at, 32)
            .into_iter()
            .any(|item| {
                shard
                    .world()
                    .item_stack(item)
                    .ok()
                    .and_then(|s| s.item_type)
                    .as_deref()
                    == Some("WallRubble")
            }),
        "collapsed bridge deck must leave rubble"
    );
    Ok(())
}
