//! End to end: a live `EcsrWorld` saved to a WAL SQLite file and rebuilt from it.
#![allow(clippy::expect_used)]

use uo_db::WorldDb;
use uo_ecsr::{
    ClaimRecord, CollectiveRole, CrisisStage, DocumentPlacement, EcsrWorld, MarkKind, MindTier,
};
use uo_types::{Facet, Layer, Point3D};

#[test]
fn live_world_survives_a_save_and_reload_from_disk() {
    let mut world = EcsrWorld::new();
    let hero = world
        .spawn_mobile(
            "Hero",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1495, 1629, 10),
            None,
        )
        .expect("spawn hero");
    let foe = world
        .spawn_mobile(
            "Foe",
            None,
            Facet::Felucca,
            Point3D::new(1497, 1629, 10),
            Some(0x0009),
        )
        .expect("spawn foe");
    let pack = world.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    let sword = world
        .spawn_item("Sword", Some("IronLongsword"), None)
        .expect("sword");
    let gem = world.spawn_item("Gem", None, Some(0x0F10)).expect("gem");
    world
        .equip_item(pack, hero, Layer::Backpack)
        .expect("equip");
    world.put_in_container(sword, pack).expect("contain");
    world
        .place_item_on_ground(gem, Facet::Felucca, Point3D::new(1496, 1629, 10))
        .expect("ground");
    world.lift_item(hero, gem).expect("held across the save");
    world.set_hostile(hero, foe).expect("hostile");
    world.join_faction(hero, "Britain").expect("faction");
    let wisp = world
        .spawn_mirror_spirit(
            "Shrine Wisp",
            0x003A,
            Facet::Felucca,
            Facet::Malas,
            Point3D::new(1495, 1629, 10),
            0x0480,
            900,
        )
        .expect("spawn mirror spirit");
    world.entangle_entities(gem, wisp).expect("entangle");
    world
        .propagate_mirror_perturbation(gem, 450)
        .expect("perturb");

    let deed = world
        .issue_document(
            hero,
            Some("deed"),
            "Market Stall Deed",
            ClaimRecord {
                subject: foe,
                beneficiary: hero,
                obligation_amount: 500,
                claim_label: "Market Stall #1".to_string(),
                revoked: false,
            },
            DocumentPlacement::Container { container: pack },
        )
        .expect("issue deed");
    world.seal_document(hero, deed).expect("seal deed");
    let forged = world
        .forge_document(
            foe,
            hero,
            Some("contract"),
            "Forged IOU",
            ClaimRecord {
                subject: hero,
                beneficiary: foe,
                obligation_amount: 900,
                claim_label: "Forged Debt".to_string(),
                revoked: false,
            },
            725,
            DocumentPlacement::Ground {
                facet: Facet::Felucca,
                pos: Point3D::new(1498, 1629, 10),
            },
        )
        .expect("forge iou");
    world.break_seal(foe, forged).expect("break seal");
    let scroll = world
        .spawn_ground_item(
            "parchment",
            Facet::Felucca,
            Point3D::new(1499, 1629, 10),
            1,
            None,
        )
        .expect("spawn parchment");
    let puddle = world
        .place_terrain_mark(
            Facet::Felucca,
            Point3D::new(1499, 1629, 10),
            MarkKind::Puddle,
            700,
            1,
            25,
        )
        .expect("puddle mark");

    let dir = std::env::temp_dir().join(format!("uo-db-ecsr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("world.db");
    let snapshot = world.snapshot();
    {
        let mut db = WorldDb::open(&path).expect("open");
        db.save_world(&snapshot).expect("save");
        db.checkpoint().expect("checkpoint");
    }

    let loaded = WorldDb::open(&path)
        .expect("reopen")
        .load_world()
        .expect("load")
        .expect("a saved world");
    assert_eq!(loaded, snapshot, "SQLite round trip is lossless");

    let restored = EcsrWorld::from_snapshot(&loaded).expect("restore");
    assert_eq!(restored.snapshot(), snapshot);
    assert_eq!(restored.held_item(hero), Some(gem));
    assert!(restored.are_hostile(foe, hero).expect("symmetric"));
    assert!(restored.are_entangled(wisp, gem).expect("entangled"));
    assert_eq!(restored.mirror_spirit(wisp).expect("spirit").resonance, 405);
    assert_eq!(
        restored.items_in_container(pack).expect("pack"),
        vec![sword, deed]
    );
    assert_eq!(restored.claims_backing(foe).expect("backing"), vec![deed]);
    assert_eq!(restored.issued_by(forged).expect("forged by"), Some(foe));
    let forged_check = restored.inspect_claim(forged, 800).expect("inspect forged");
    assert!(!forged_check.appears_enforceable);
    assert!(!forged_check.seal_intact);
    assert!(
        restored
            .material_state(scroll)
            .expect("scroll state")
            .is_some()
    );
    assert_eq!(
        restored
            .terrain_mark(puddle)
            .expect("mark")
            .map(|m| m.mark_kind),
        Some(MarkKind::Puddle)
    );

    std::fs::remove_dir_all(&dir).expect("cleanup");
}

/// RFC-0008 invariant 1 through SQLite: the newest checkpoint plus the facts logged after it,
/// read back from disk, rebuild the live world exactly.
#[test]
fn recovery_replays_logged_facts_onto_the_newest_checkpoint() {
    let dir = std::env::temp_dir().join(format!("uo-db-oplog-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("world.db");
    let mut db = WorldDb::open(&path).expect("open");

    let mut world = EcsrWorld::new();
    db.save_checkpoint(&world.snapshot(), 0)
        .expect("first checkpoint");
    world.set_fact_recording(true);

    // Tick 1: a hero and a backpack.
    let hero = world
        .spawn_mobile(
            "Hero",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1495, 1629, 10),
            None,
        )
        .expect("hero");
    let pack = world.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    world
        .equip_item(pack, hero, Layer::Backpack)
        .expect("equip");
    db.append_facts(1, &world.drain_facts()).expect("tick 1");

    // Tick 2: a foe, a faction and a sword. Then a checkpoint mid-way through the log.
    let foe = world
        .spawn_mobile(
            "Foe",
            None,
            Facet::Felucca,
            Point3D::new(1497, 1629, 10),
            Some(0x0009),
        )
        .expect("foe");
    world.join_faction(hero, "Britain").expect("faction");
    let sword = world
        .spawn_item("Sword", Some("IronLongsword"), None)
        .expect("sword");
    world.put_in_container(sword, pack).expect("contain");
    db.append_facts(2, &world.drain_facts()).expect("tick 2");
    let checkpoint = db
        .save_checkpoint(&world.snapshot(), 3)
        .expect("second checkpoint");

    // Ticks 5 and 8: changes only the log knows about.
    world.set_hostile(hero, foe).expect("hostile");
    world.set_war_mode(hero, true).expect("war mode");
    db.append_facts(5, &world.drain_facts()).expect("tick 5");
    let gem = world.spawn_item("Gem", None, Some(0x0F10)).expect("gem");
    world
        .place_item_on_ground(gem, Facet::Felucca, Point3D::new(1496, 1629, 10))
        .expect("ground");
    world.lift_item(hero, gem).expect("lift");
    world.despawn(foe).expect("despawn");
    db.append_facts(8, &world.drain_facts()).expect("tick 8");
    db.checkpoint().expect("wal checkpoint");
    drop(db);

    let recovery = WorldDb::open(&path)
        .expect("reopen")
        .load_recovery()
        .expect("load")
        .expect("something to recover");
    assert_eq!(recovery.checkpoint, checkpoint);
    assert_eq!(recovery.tick, 8);
    assert!(
        recovery
            .facts
            .iter()
            .all(|op| op.id > checkpoint.last_op_id),
        "facts already in the checkpoint are not replayed"
    );

    let mut restored = EcsrWorld::from_snapshot(&recovery.snapshot).expect("restore");
    for op in &recovery.facts {
        restored.apply_fact(&op.fact).expect("apply");
    }
    assert_eq!(restored.snapshot(), world.snapshot());
    assert_eq!(restored.held_item(hero), Some(gem));

    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn dense_social_relations_collectives_and_crises_round_trip_through_sqlite() {
    let dir = std::env::temp_dir().join(format!("uo-db-social-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("social.db");
    let mut db = WorldDb::open(&path).expect("open");

    let mut world = EcsrWorld::new();
    db.save_checkpoint(&world.snapshot(), 0)
        .expect("checkpoint 0");
    world.set_fact_recording(true);

    let alice = world
        .spawn_mobile(
            "Alice",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1495, 1629, 10),
            None,
        )
        .expect("alice");
    let bob = world
        .spawn_mobile(
            "Bob",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1497, 1629, 10),
            None,
        )
        .expect("bob");
    let guild = world
        .spawn_collective("MerchantsGuild", "guild")
        .expect("guild");
    let polity = world
        .spawn_collective("BritainPolity", "polity")
        .expect("polity");
    let crisis = world
        .spawn_crisis(
            "Miasma",
            Some(Facet::Felucca),
            Point3D::new(1500, 1630, 10),
            20,
            400,
            CrisisStage::Escalation,
        )
        .expect("crisis");

    world.set_knows(alice, bob).expect("knows");
    world.set_opinion(alice, bob, -450).expect("opinion");
    world.set_owes(bob, guild, 750).expect("owes");
    world.set_trades_with(alice, bob).expect("trades");
    world
        .join_collective(alice, guild, CollectiveRole::Founder)
        .expect("founder");
    world
        .join_collective(guild, polity, CollectiveRole::Agent)
        .expect("nested");
    world
        .join_collective(guild, crisis, CollectiveRole::Dependent)
        .expect("crisis link");
    world
        .recompute_collective_aggregates(guild)
        .expect("recompute");
    world
        .assign_mind(alice, MindTier::Prominent, 20, 50)
        .expect("assign mind");
    world.adjust_renown(alice, 120).expect("renown");
    world
        .spawn_chronicle_book(
            alice,
            Facet::Felucca,
            Point3D::new(1496, 1629, 10),
            "Chronicle of Britain".to_string(),
            "Alice founded the MerchantsGuild.".to_string(),
            1,
            10,
        )
        .expect("chronicle book");

    db.append_facts(1, &world.drain_facts()).expect("append");
    let snap = world.snapshot();
    db.save_world(&snap).expect("save");
    db.checkpoint().expect("wal");

    let loaded = db.load_world().expect("load").expect("world");
    assert_eq!(loaded, snap, "SQLite snapshot round-trip must be lossless");
    let restored = EcsrWorld::from_snapshot(&loaded).expect("restore");
    assert_eq!(restored.opinion_of(alice, bob).expect("op"), Some(-450));
    assert_eq!(restored.owes(bob, guild).expect("owes"), Some(750));
    assert_eq!(
        restored.collective_role(guild, polity).expect("nested"),
        Some(CollectiveRole::Agent)
    );
    assert_eq!(
        restored
            .collective(guild)
            .expect("collective")
            .map(|c| c.wealth),
        Some(750)
    );

    let recovery = db.load_recovery().expect("recovery").expect("some");
    assert_eq!(recovery.snapshot, snap);

    drop(db);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
