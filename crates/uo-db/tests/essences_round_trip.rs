//! End to end (RFC-0033 §3): essence kinds, an essence on the ground, one absorbed and tamed,
//! and a fragment stone, saved to SQLite and rebuilt from the saved world and the op-log.
#![allow(clippy::expect_used)]

use uo_db::WorldDb;
use uo_ecsr::{
    AbsorbedEssence, EcsrWorld, EssenceColor, EssenceProps, FragmentStone, RelationData,
    RelationKind, RelationTarget,
};
use uo_types::{Facet, Point3D};

#[test]
fn essences_survive_a_save_a_reload_and_a_recovery() {
    let dir = std::env::temp_dir().join(format!("uo-db-essences-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut db = WorldDb::open(dir.join("essences.db")).expect("open");

    let at = Point3D::new(1495, 1629, 10);
    let mut world = EcsrWorld::new();
    let ann = world
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    db.save_checkpoint(&world.snapshot(), 0)
        .expect("checkpoint 0");
    world.set_fact_recording(true);

    let props = EssenceProps {
        grade: 9,
        color: EssenceColor::Green,
        is_guardian: false,
        passive_id: 7,
        active_ids: [21, 0, 0, 0],
        soul_cost: 0,
    };
    world
        .define_essence("Essence_Goblin_Green", props, 0x1F19, 0x0044)
        .expect("kind");
    let held = world
        .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, at, 5_000)
        .expect("drop");
    let lying = world
        .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, at, 6_000)
        .expect("drop");
    world.absorb_essence(ann, held, 10).expect("absorb");
    world.advance_essence_taming(ann, held, 400).expect("tame");
    let stone = world
        .spawn_item("a fragment stone", None, Some(0x1F1C))
        .expect("stone");
    world
        .set_fragment_stone(
            stone,
            FragmentStone {
                charges: 3,
                lookback_ticks: 72_000,
            },
        )
        .expect("fragment");

    db.append_facts(1, &world.drain_facts()).expect("append");
    let snap = world.snapshot();
    assert!(snap.relations.iter().any(|r| {
        r.kind == RelationKind::AbsorbedEssence
            && r.target == RelationTarget::Entity(held)
            && r.data
                == Some(RelationData::AbsorbedEssence(AbsorbedEssence {
                    taming_progress: 400,
                    absorbed_tick: 10,
                }))
    }));
    db.save_world(&snap).expect("save");
    db.checkpoint().expect("wal");

    let loaded = db.load_world().expect("load").expect("world");
    assert_eq!(loaded, snap, "SQLite snapshot round-trip must be lossless");
    let restored = EcsrWorld::from_snapshot(&loaded).expect("restore");
    assert_eq!(restored.query_view(), world.query_view());
    assert_eq!(restored.essence_props(lying), Some(props));
    let recovery = db.load_recovery().expect("recovery").expect("some");
    assert_eq!(recovery.snapshot, snap);

    drop(db);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
