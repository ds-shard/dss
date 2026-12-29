//! Tests for BIM Cycle 21 (RFC-0067 §7, Emenda 1 §3): sleeping buildings hold zero Flecs
//! entities, wake on fire/smoke preserving prior wall damage, sleep again when quiet, scale
//! across 20 simultaneous fires, and vent open/breached exterior walls into ephemeral
//! [`OutdoorPlume`] sinks without waking neighbouring buildings.

use uo_ecsr::{GameCommand, StructureCmd};
use uo_types::{Facet, Point3D};

use crate::{HeadlessShard, SLEEP_IDLE_TICKS, ShardConfig};

#[tokio::test]
async fn sleeping_building_has_zero_entities_wakes_on_fire_preserves_damage_and_sleeps_when_quiet()
-> Result<(), String> {
    let mut shard = HeadlessShard::open(ShardConfig::default()).map_err(|err| err.to_string())?;
    let at = Point3D::new(1_000, 1_000, 0);
    shard.register_sleeping_building("stone_cottage", Facet::Felucca, at, 0)?;

    // Sleeping building holds zero Flecs structures.
    assert!(shard.world().structures().is_empty());

    // Inject small smoke inside the hall (local (3, 3)) to wake only this cottage.
    let inside = Point3D::new(at.x + 3, at.y + 3, 0);
    let serial = shard
        .inject_fire_at(Facet::Felucca, inside, 5, 0)?
        .ok_or("expected cottage to wake")?;
    assert_eq!(shard.world().structures().len(), 1);

    // Damage an interior wall (non-breaching) before letting the building cool down and sleep.
    let wall = shard
        .world()
        .structure(serial)
        .and_then(|s| s.walls.iter().find(|w| w.wall.hp > 100).map(|w| w.serial))
        .ok_or("expected an intact wall")?;
    shard
        .apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
            wall,
            damage: 150,
        }))
        .map_err(|err| format!("{err:?}"))?;
    let damaged_hp = shard
        .world()
        .structure(serial)
        .and_then(|s| s.walls.iter().find(|w| w.serial == wall).map(|w| w.wall.hp))
        .ok_or("wall missing after strike")?;

    // Advance enough ticks for the smoke to settle and SLEEP_IDLE_TICKS quiet ticks to pass.
    for _ in 0..(12 + SLEEP_IDLE_TICKS + 5) {
        shard.step_default_tick().await;
    }
    assert!(
        shard.world().structures().is_empty(),
        "quiet building should have gone back to sleep"
    );

    // Waking it a second time preserves the earlier wall damage.
    let serial2 = shard
        .inject_fire_at(Facet::Felucca, inside, 3, 0)?
        .ok_or("expected cottage to wake again")?;
    let woken = shard
        .world()
        .structure(serial2)
        .ok_or("woken structure missing")?;
    assert!(
        woken.walls.iter().any(|w| w.wall.hp == damaged_hp),
        "expected preserved wall hp {damaged_hp} after wake"
    );
    Ok(())
}

#[tokio::test]
async fn twenty_simultaneous_fires_wake_and_sleep_cleanly() -> Result<(), String> {
    let mut shard = HeadlessShard::open(ShardConfig::default()).map_err(|err| err.to_string())?;
    let origins: Vec<Point3D> = (0u16..20)
        .map(|i| Point3D::new(1_000 + (i % 5) * 20, 1_000 + (i / 5) * 20, 0))
        .collect();
    for &at in &origins {
        shard.register_sleeping_building("stone_cottage", Facet::Felucca, at, 0)?;
    }
    assert!(shard.world().structures().is_empty());

    for &at in &origins {
        let inside = Point3D::new(at.x + 3, at.y + 3, 0);
        shard.inject_fire_at(Facet::Felucca, inside, 4, 0)?;
    }
    assert_eq!(shard.world().structures().len(), 20);

    for _ in 0..(12 + SLEEP_IDLE_TICKS + 5) {
        shard.step_default_tick().await;
    }
    assert!(
        shard.world().structures().is_empty(),
        "all 20 quiet buildings should return to sleep"
    );
    assert!(shard.outdoor_plumes().is_empty());
    Ok(())
}

#[tokio::test]
async fn breached_exterior_wall_vents_into_ephemeral_outdoor_plume_without_waking_neighbours()
-> Result<(), String> {
    let mut shard = HeadlessShard::open(ShardConfig::default()).map_err(|err| err.to_string())?;
    let a = Point3D::new(1_000, 1_000, 0);
    let b = Point3D::new(1_016, 1_000, 0);
    shard.register_sleeping_building("stone_cottage", Facet::Felucca, a, 0)?;
    shard.register_sleeping_building("stone_cottage", Facet::Felucca, b, 0)?;
    assert!(shard.world().structures().is_empty());

    // Wake cottage A with smoke and heat (it already has open exterior windows `=`).
    let inside_a = Point3D::new(a.x + 3, a.y + 3, 0);
    shard.inject_fire_at(Facet::Felucca, inside_a, 20, 40_000)?;
    assert_eq!(shard.world().structures().len(), 1);

    // Step 1 tick: cottage A vents into an ephemeral outdoor plume; cottage B stays asleep.
    shard.step_default_tick().await;
    assert_eq!(
        shard.world().structures().len(),
        1,
        "neighbour cottage B must stay asleep"
    );
    assert!(
        !shard.outdoor_plumes().is_empty(),
        "open/breached exterior wall must vent into an outdoor plume"
    );

    // Step until cottage A cools/settles, sleeps, and the ephemeral plume vanishes.
    for _ in 0..80 {
        shard.step_default_tick().await;
    }
    assert!(
        shard.world().structures().is_empty(),
        "cottage A should return to sleep once quiet"
    );
    assert!(
        shard.outdoor_plumes().is_empty(),
        "ephemeral outdoor plume should dissipate once ambient"
    );
    Ok(())
}
