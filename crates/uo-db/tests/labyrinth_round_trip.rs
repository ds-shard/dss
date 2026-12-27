//! End to end (RFC-0033 §2): a Labyrinth cycle, its portals, the first floor's rule and the
//! explorers' entries saved to SQLite, rebuilt from the saved world and from the op-log.
#![allow(clippy::expect_used)]

use uo_db::WorldDb;
use uo_ecsr::{EcsrWorld, LabyrinthStart, PortalKind, floor_facet};
use uo_types::{Facet, Point3D};

#[test]
fn the_labyrinth_survives_a_save_a_reload_and_a_recovery() {
    let dir = std::env::temp_dir().join(format!("uo-db-labyrinth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut db = WorldDb::open(dir.join("labyrinth.db")).expect("open");

    let plaza = Point3D::new(3584, 2048, 0);
    let mut world = EcsrWorld::new();
    let pioneer = world
        .spawn_character(1, 0, "Pioneer", Facet::Felucca, plaza)
        .expect("pioneer");
    let latecomer = world
        .spawn_character(2, 0, "Late", Facet::Felucca, plaza)
        .expect("latecomer");
    for character in [pioneer, latecomer] {
        world.set_character_online(character, true).expect("online");
    }
    db.save_checkpoint(&world.snapshot(), 0)
        .expect("checkpoint 0");
    world.set_fact_recording(true);

    let start = LabyrinthStart {
        cycle_id: 1,
        plaza: Facet::Felucca,
        blue_at: plaza,
        red_at: Point3D::new(plaza.x + 4, plaza.y, 0),
        floor1_seed: 7,
    };
    world.start_labyrinth_cycle(start, 100).expect("cycle");
    let gate = |world: &EcsrWorld, kind| {
        world
            .portal_gates()
            .into_iter()
            .find(|(_, gate)| gate.kind == kind)
            .map(|(serial, _)| serial)
            .expect("portal")
    };
    let (blue, red) = (
        gate(&world, PortalKind::Blue),
        gate(&world, PortalKind::Red),
    );
    world
        .enter_portal(pioneer, blue, Point3D::new(10, 10, 0), 110)
        .expect("blue");
    world.set_portal_open(blue, false).expect("blue closes");
    world.set_portal_open(red, true).expect("red opens");
    world
        .enter_portal(latecomer, red, Point3D::new(12, 10, 0), 60_100)
        .expect("red");

    db.append_facts(1, &world.drain_facts()).expect("append");
    let snap = world.snapshot();
    db.save_world(&snap).expect("save");
    db.checkpoint().expect("wal");

    let loaded = db.load_world().expect("load").expect("world");
    assert_eq!(loaded, snap, "SQLite snapshot round-trip must be lossless");
    let mut restored = EcsrWorld::from_snapshot(&loaded).expect("restore");
    assert_eq!(restored.query_view(), world.query_view());
    assert_eq!(
        restored.cycle_entry(latecomer).map(|entry| entry.portal),
        Some(PortalKind::Red)
    );
    let recovery = db.load_recovery().expect("recovery").expect("some");
    assert_eq!(recovery.snapshot, snap);

    let floor = floor_facet(1).expect("floor 1");
    let expelled = restored
        .expel_floor(floor, Facet::Felucca, plaza, 100 + 144_000)
        .expect("expel");
    assert_eq!(expelled, vec![pioneer, latecomer]);
    assert_eq!(restored.active_cycle(), None);

    drop(db);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
