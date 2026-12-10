//! Tests for the RFC-0008 op-log: appending facts, checkpoints and recovery.

use rusqlite::Connection;
use uo_ecsr::{
    ComponentKind, EcsrWorld, Fact, Hue, RelationKind, RelationTarget, SnapshotComponent,
    SnapshotRelation,
};
use uo_types::{Facet, Layer, Point3D, Serial};

use super::{count, empty_snapshot, raw, rich_snapshot};
use crate::schema::{MIGRATIONS, migrate};
use crate::{Checkpoint, DbError, WorldDb};

/// Facts from a live world that cover every [`Fact`] variant.
fn every_kind_of_fact() -> Vec<Fact> {
    let mut world = EcsrWorld::new();
    world.set_fact_recording(true);
    let hero = world
        .spawn_mobile(
            "Hero",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1495, 1629, 10),
            None,
        )
        .expect("spawn hero");
    world.join_faction(hero, "Britain").expect("faction");
    let gem = world.spawn_item("Gem", None, Some(0x0F10)).expect("gem");
    world
        .place_item_on_ground(gem, Facet::Felucca, Point3D::new(1496, 1629, 10))
        .expect("ground");
    world.lift_item(hero, gem).expect("lift");
    world.despawn(gem).expect("despawn");
    let pouch = world
        .spawn_item("Pouch", None, Some(0x0E79))
        .expect("pouch");
    let ring = world.spawn_item("Ring", None, Some(0x108A)).expect("ring");
    world.put_in_container(ring, pouch).expect("contain");
    world.equip_item(ring, hero, Layer::Ring).expect("equip");
    world.drain_facts()
}

fn kinds(facts: &[Fact]) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = facts
        .iter()
        .map(|fact| match fact {
            Fact::Spawn { .. } => "Spawn",
            Fact::Despawn { .. } => "Despawn",
            Fact::SetComponent { .. } => "SetComponent",
            Fact::RemoveComponent { .. } => "RemoveComponent",
            Fact::AddRelation(_) => "AddRelation",
            Fact::RemoveRelation(_) => "RemoveRelation",
            Fact::DefineFaction { .. } => "DefineFaction",
        })
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

fn hue(serial: u32, value: u16) -> Fact {
    Fact::SetComponent {
        serial: Serial::new(serial),
        component: SnapshotComponent::Hue(Hue(value)),
    }
}

fn payload_of(db: &WorldDb, id: u64) -> String {
    let bytes: Vec<u8> = db
        .conn
        .query_row(
            "SELECT payload FROM ops WHERE id = ?1",
            [i64::try_from(id).expect("small id")],
            |row| row.get(0),
        )
        .expect("op row");
    String::from_utf8(bytes).expect("utf-8 payload")
}

#[test]
fn every_fact_kind_round_trips_through_the_log() -> Result<(), DbError> {
    let facts = every_kind_of_fact();
    assert_eq!(
        kinds(&facts),
        [
            "AddRelation",
            "DefineFaction",
            "Despawn",
            "RemoveComponent",
            "RemoveRelation",
            "SetComponent",
            "Spawn",
        ],
        "the scenario covers every fact kind"
    );

    let mut db = WorldDb::open_in_memory()?;
    db.save_checkpoint(&empty_snapshot(), 0)?;
    let last = db.append_facts(3, &facts)?.expect("facts were appended");
    let logged = db.facts_after(0)?;

    assert_eq!(
        logged.iter().map(|op| op.fact.clone()).collect::<Vec<_>>(),
        facts
    );
    assert_eq!(logged.last().map(|op| op.id), Some(last));
    for (index, op) in logged.iter().enumerate() {
        assert_eq!(op.tick, 3);
        assert_eq!(usize::try_from(op.seq).expect("small seq"), index);
    }
    Ok(())
}

#[test]
fn fact_payloads_keep_their_pinned_json_shape() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let facts = [
        Fact::Spawn {
            serial: Serial::new(1),
            mobile: true,
            prefab: Some("Human".to_string()),
        },
        Fact::Spawn {
            serial: Serial::new(0x4000_0001),
            mobile: false,
            prefab: None,
        },
        hue(1, 1002),
        Fact::RemoveComponent {
            serial: Serial::new(1),
            kind: ComponentKind::Hue,
        },
        Fact::AddRelation(SnapshotRelation {
            subject: Serial::new(0x4000_0001),
            kind: RelationKind::ContainedIn,
            target: RelationTarget::Entity(Serial::new(1)),
        }),
        Fact::DefineFaction {
            name: "Britain".to_string(),
        },
        Fact::Despawn {
            serial: Serial::new(0x4000_0001),
        },
    ];
    db.append_facts(0, &facts)?;
    let expected = [
        (
            1,
            r#"{"serial":"0x00000001","mobile":true,"prefab":"Human"}"#,
        ),
        (1, r#"{"serial":"0x40000001","mobile":false,"prefab":null}"#),
        (
            3,
            r#"{"serial":"0x00000001","type":"Hue","data":{"hue":1002}}"#,
        ),
        (4, r#"{"serial":"0x00000001","type":"Hue"}"#),
        (
            5,
            r#"{"subject":"0x40000001","relation":"ContainedIn","object":"serial:0x00000001"}"#,
        ),
        (7, r#"{"name":"Britain"}"#),
        (2, r#"{"serial":"0x40000001"}"#),
    ];
    for (index, (kind, json)) in expected.iter().enumerate() {
        let id = u64::try_from(index + 1).expect("small id");
        let stored_kind: i64 = db.conn.query_row(
            "SELECT kind FROM ops WHERE id = ?1",
            [i64::try_from(id).expect("small id")],
            |row| row.get(0),
        )?;
        assert_eq!(stored_kind, *kind, "kind of op {id}");
        assert_eq!(payload_of(&db, id), *json, "payload of op {id}");
    }
    Ok(())
}

#[test]
fn an_empty_batch_writes_nothing() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    assert_eq!(db.append_facts(5, &[])?, None);
    assert_eq!(count(&db.conn, "ops")?, 0);
    // An empty batch does not move the log forward either.
    db.append_facts(1, &[hue(1, 1)])?;
    Ok(())
}

#[test]
fn seq_restarts_every_tick_and_continues_within_one() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(1, &[hue(1, 1), hue(1, 2)])?;
    db.append_facts(1, &[hue(1, 3)])?;
    db.append_facts(2, &[hue(1, 4), hue(1, 5)])?;
    let order: Vec<(u64, u64, u32)> = db
        .facts_after(0)?
        .iter()
        .map(|op| (op.id, op.tick, op.seq))
        .collect();
    assert_eq!(
        order,
        [(1, 1, 0), (2, 1, 1), (3, 1, 2), (4, 2, 0), (5, 2, 1)]
    );
    Ok(())
}

#[test]
fn the_log_never_moves_back_in_time() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(10, &[hue(1, 1)])?;

    let err = db
        .append_facts(9, &[hue(1, 2)])
        .expect_err("a fact older than the newest one");
    assert!(matches!(err, DbError::InvalidOpLog(_)), "got {err:?}");
    let err = db
        .save_checkpoint(&empty_snapshot(), 9)
        .expect_err("a checkpoint older than the newest fact");
    assert!(matches!(err, DbError::InvalidOpLog(_)), "got {err:?}");

    db.save_checkpoint(&empty_snapshot(), 20)?;
    let err = db
        .append_facts(15, &[hue(1, 3)])
        .expect_err("a fact older than the newest checkpoint");
    assert!(matches!(err, DbError::InvalidOpLog(_)), "got {err:?}");

    let err = db
        .append_facts(u64::MAX, &[hue(1, 4)])
        .expect_err("a tick SQLite cannot store");
    assert!(matches!(err, DbError::InvalidOpLog(_)), "got {err:?}");

    assert_eq!(count(&db.conn, "ops")?, 1, "rejected batches left no row");
    assert_eq!(count(&db.conn, "checkpoints")?, 1);
    Ok(())
}

#[test]
fn a_checkpoint_contains_every_fact_logged_before_it() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let first = db.save_checkpoint(&empty_snapshot(), 0)?;
    assert_eq!(
        first,
        Checkpoint {
            id: 1,
            tick: 0,
            last_op_id: 0
        }
    );
    db.append_facts(1, &[hue(1, 1), hue(1, 2)])?;
    let second = db.save_checkpoint(&rich_snapshot(), 4)?;
    assert_eq!(
        second,
        Checkpoint {
            id: 2,
            tick: 4,
            last_op_id: 2
        }
    );
    db.append_facts(6, &[hue(1, 3)])?;
    db.append_facts(7, &[hue(1, 4)])?;

    assert_eq!(db.latest_checkpoint()?, Some(second));
    let recovery = db.load_recovery()?.expect("something to recover");
    assert_eq!(recovery.checkpoint, second);
    assert_eq!(recovery.snapshot, db.load_world()?.expect("saved world"));
    assert_eq!(
        recovery
            .facts
            .iter()
            .map(|op| op.fact.clone())
            .collect::<Vec<_>>(),
        [hue(1, 3), hue(1, 4)],
        "only facts after the checkpoint are replayed"
    );
    assert_eq!(recovery.tick(), 7);
    Ok(())
}

#[test]
fn a_recovery_without_later_facts_resumes_at_the_checkpoint_tick() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(2, &[hue(1, 1)])?;
    db.save_checkpoint(&empty_snapshot(), 9)?;
    let recovery = db.load_recovery()?.expect("something to recover");
    assert!(recovery.facts.is_empty());
    assert_eq!(recovery.tick(), 9);
    Ok(())
}

#[test]
fn save_world_records_a_checkpoint_at_the_head_of_the_log() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_world(&empty_snapshot())?;
    assert_eq!(
        db.latest_checkpoint()?,
        Some(Checkpoint {
            id: 1,
            tick: 0,
            last_op_id: 0
        })
    );
    db.append_facts(12, &[hue(1, 1), hue(1, 2)])?;
    db.save_world(&rich_snapshot())?;
    assert_eq!(
        db.latest_checkpoint()?,
        Some(Checkpoint {
            id: 2,
            tick: 12,
            last_op_id: 2
        })
    );
    assert!(db.load_recovery()?.expect("recovery").facts.is_empty());
    Ok(())
}

#[test]
fn a_fresh_database_has_nothing_to_recover() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    assert_eq!(db.load_recovery()?, None);
    assert_eq!(db.latest_checkpoint()?, None);
    assert!(db.facts_after(0)?.is_empty());
    Ok(())
}

#[test]
fn facts_without_a_checkpoint_cannot_be_recovered() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(1, &[hue(1, 1)])?;
    let err = db.load_recovery().expect_err("no world to replay onto");
    assert!(matches!(err, DbError::InvalidOpLog(_)), "got {err:?}");
    Ok(())
}

#[test]
fn a_world_without_a_checkpoint_row_is_rejected() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_world(&empty_snapshot())?;
    raw(&db, "DELETE FROM checkpoints;");
    let err = db.load_recovery().expect_err("inconsistent history");
    assert!(matches!(err, DbError::InvalidOpLog(_)), "got {err:?}");
    Ok(())
}

#[test]
fn ops_is_append_only() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(1, &[hue(1, 1)])?;
    for sql in [
        "UPDATE ops SET tick = 0",
        "DELETE FROM ops",
        "UPDATE ops SET payload = X'7B7D'",
    ] {
        let err = db.conn.execute(sql, []).expect_err("the trigger aborts");
        assert!(err.to_string().contains("append-only"), "{sql}: {err}");
    }
    assert_eq!(count(&db.conn, "ops")?, 1);
    Ok(())
}

#[test]
fn malformed_op_rows_are_errors_that_name_the_row() -> Result<(), DbError> {
    let planted = [
        ("99", r#"{"serial":"0x00000001"}"#, "unknown op kind 99"),
        ("2", r#"["0x00000001"]"#, "expected a JSON object"),
        (
            "2",
            r#"{"serial":"0x00000001","extra":1}"#,
            "malformed payload",
        ),
        ("2", r#"{"serial":"zz"}"#, "invalid serial"),
        (
            "3",
            r#"{"serial":"0x00000001","type":"Mana","data":{}}"#,
            "unknown component type",
        ),
        (
            "3",
            r#"{"serial":"0x00000001","type":"Hue","data":{"hue":-1}}"#,
            "malformed JSON",
        ),
        ("4", r#"{"serial":"0x00000001","type":"Mana"}"#, "Mana"),
        (
            "5",
            r#"{"subject":"0x00000001","relation":"Owns","object":"facet:Felucca"}"#,
            "unknown relation kind",
        ),
        (
            "6",
            r#"{"subject":"0x00000001","relation":"ContainedIn","object":"moon:1"}"#,
            "unknown relation target",
        ),
    ];
    for (kind, json, expected) in planted {
        let db = WorldDb::open_in_memory()?;
        raw(
            &db,
            &format!(
                "INSERT INTO ops (tick, seq, kind, payload) VALUES (1, 0, {kind}, CAST('{json}' AS BLOB));"
            ),
        );
        let err = db.facts_after(0).expect_err(json);
        let DbError::InvalidOpLog(message) = &err else {
            panic!("{json}: expected InvalidOpLog, got {err:?}");
        };
        assert!(message.starts_with("op 1: "), "{json}: {message}");
        assert!(message.contains(expected), "{json}: {message}");
    }
    Ok(())
}

#[test]
fn a_world_saved_before_the_op_log_becomes_the_first_checkpoint() -> Result<(), DbError> {
    let mut conn = Connection::open_in_memory()?;
    migrate(&mut conn, &MIGRATIONS[..1])?;
    conn.execute_batch(
        "INSERT INTO world_meta (id, format_version, next_mobile, next_item) \
         VALUES (1, 1, 1, 1073741824);",
    )?;
    migrate(&mut conn, MIGRATIONS)?;
    let db = WorldDb { conn };
    assert_eq!(
        db.latest_checkpoint()?,
        Some(Checkpoint {
            id: 1,
            tick: 0,
            last_op_id: 0
        })
    );

    // Without a saved world there is nothing to turn into a checkpoint.
    let fresh = WorldDb::open_in_memory()?;
    assert_eq!(count(&fresh.conn, "checkpoints")?, 0);
    Ok(())
}
