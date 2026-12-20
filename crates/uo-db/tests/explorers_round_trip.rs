//! End to end (RFC-0033): knockout charges, `Downed`, `Permadead`, the execution cooldown and
//! kill records saved to SQLite, rebuilt from the saved world and from the op-log.
#![allow(clippy::expect_used)]

use uo_db::WorldDb;
use uo_ecsr::{
    Body, EXECUTE_COOLDOWN_TICKS, EcsrWorld, KnockoutOutcome, Permadead, RelationData,
    RelationKind, RelationTarget, SnapshotComponent,
};
use uo_types::{Facet, Point3D, Serial};

#[test]
fn explorers_survive_a_save_a_reload_and_a_recovery() {
    let dir = std::env::temp_dir().join(format!("uo-db-explorers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut db = WorldDb::open(&dir.join("explorers.db")).expect("open");

    let mut world = EcsrWorld::new();
    world
        .define_prefab("Goblin", &[SnapshotComponent::Body(Body(0x0011))])
        .expect("species");
    let spawn = |world: &mut EcsrWorld, name: &str, x: u16| -> Serial {
        world
            .spawn_mobile(
                name,
                Some("Human"),
                Facet::Felucca,
                Point3D::new(x, 1629, 10),
                None,
            )
            .expect("spawn")
    };
    let ann = spawn(&mut world, "Ann", 1495);
    let rook = spawn(&mut world, "Rook", 1496);
    db.save_checkpoint(&world.snapshot(), 0)
        .expect("checkpoint 0");
    world.set_fact_recording(true);

    world
        .record_first_kill(ann, "Goblin", 50)
        .expect("first kill");
    world.count_species_kill(ann, "Goblin").expect("count");
    world.count_species_kill(ann, "Goblin").expect("count");
    world.knock_out(ann, Some(rook), 10, 910).expect("falls");
    world
        .execute_downed(rook, ann, 20, 20 + EXECUTE_COOLDOWN_TICKS)
        .expect("executes");
    for tick in [30, 40, 50] {
        world
            .knock_out(rook, None, tick, tick + 900)
            .expect("falls");
        if tick < 50 {
            world
                .revive_downed(rook, ann, tick + 1)
                .expect_err("ann is down");
            world.revive_downed(rook, rook, tick + 900).expect("wakes");
        }
    }
    assert_eq!(
        world
            .knock_out(rook, Some(ann), 60, 960)
            .expect_err("still down"),
        uo_ecsr::DungeonRefusal::Downed(rook).into()
    );
    world.revive_downed(rook, rook, 950).expect("wakes");
    assert_eq!(
        world.knock_out(rook, Some(ann), 1_000, 1_900),
        Ok(KnockoutOutcome::Permadead)
    );

    db.append_facts(1, &world.drain_facts()).expect("append");
    let snap = world.snapshot();
    assert!(
        snap.relations
            .iter()
            .any(|r| r.kind == RelationKind::FirstKill
                && r.target == RelationTarget::Prefab("Goblin".to_string()))
    );
    assert!(
        snap.relations
            .iter()
            .any(|r| r.kind == RelationKind::SpeciesKills
                && r.data == Some(RelationData::SpeciesKills(2)))
    );
    db.save_world(&snap).expect("save");
    db.checkpoint().expect("wal");

    let loaded = db.load_world().expect("load").expect("world");
    assert_eq!(loaded, snap, "SQLite snapshot round-trip must be lossless");
    let restored = EcsrWorld::from_snapshot(&loaded).expect("restore");
    assert_eq!(restored.query_view(), world.query_view());
    assert_eq!(restored.species_kills(ann, "Goblin"), Ok(2));
    assert_eq!(
        restored.permadead(rook),
        Some(Permadead {
            died_tick: 1_000,
            cause_serial: Some(ann)
        })
    );

    let recovery = db.load_recovery().expect("recovery").expect("some");
    assert_eq!(recovery.snapshot, snap);

    drop(db);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
