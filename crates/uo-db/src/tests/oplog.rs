//! Tests for the RFC-0008 op-log: appending facts, checkpoints and recovery.

use rusqlite::Connection;
use uo_ecsr::{
    CharacterLook, CommandRejection, ComponentKind, DocumentPlacement, DropTarget, EcsrWorld, Fact,
    GameCommand, Hue, RelationKind, RelationTarget, SnapshotComponent, SnapshotRelation, Stats,
    Temper, WornLook,
};
use uo_types::{Direction, Facet, Layer, Point3D, Serial, SkillLock};

use super::{count, empty_snapshot, raw, rich_snapshot};
use crate::schema::{MIGRATIONS, migrate};
use crate::{Checkpoint, CommandRecord, DbError, LogEntry, LoggedOp, WorldDb};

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
    let ann = world
        .spawn_character(7, 0, "Ann", Facet::Felucca, Point3D::new(1497, 1629, 10))
        .expect("character");
    world.set_character_online(ann, true).expect("log in");
    world
        .define_prefab(
            "GoldCoin",
            &[
                SnapshotComponent::Name(uo_ecsr::Name("gold coin".to_string())),
                SnapshotComponent::Body(uo_ecsr::Body(0x0EED)),
            ],
        )
        .expect("item type");
    world
        .spawn_ground_item(
            "GoldCoin",
            Facet::Felucca,
            Point3D::new(1498, 1629, 10),
            50,
            Some(0x0035),
        )
        .expect("gold");
    let mut facts = world.drain_facts();
    // Written by the shard for a session mobile, never by a world method.
    facts.push(Fact::ReserveSerial {
        serial: Serial::new(0x0000_0009),
    });
    facts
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
            Fact::DefinePrefab { .. } => "DefinePrefab",
            Fact::ReserveSerial { .. } => "ReserveSerial",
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
            "DefinePrefab",
            "Despawn",
            "RemoveComponent",
            "RemoveRelation",
            "ReserveSerial",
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
        Fact::ReserveSerial {
            serial: Serial::new(2),
        },
        Fact::DefinePrefab {
            name: "GoldCoin".to_string(),
            components: vec![
                SnapshotComponent::Body(uo_ecsr::Body(0x0EED)),
                SnapshotComponent::Name(uo_ecsr::Name("gold coin".to_string())),
            ],
        },
        Fact::SetComponent {
            serial: Serial::new(0x4000_0002),
            component: SnapshotComponent::Amount(uo_ecsr::Amount(50)),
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
        (8, r#"{"serial":"0x00000002"}"#),
        (
            9,
            concat!(
                r#"{"name":"GoldCoin","components":[{"type":"Body","data":{"body":3821}},"#,
                r#"{"type":"Name","data":{"name":"gold coin"}}]}"#
            ),
        ),
        (
            3,
            r#"{"serial":"0x40000002","type":"Amount","data":{"amount":50}}"#,
        ),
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
    assert_eq!(recovery.tick, 7);
    Ok(())
}

#[test]
fn a_recovery_without_later_facts_resumes_at_the_checkpoint_tick() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(2, &[hue(1, 1)])?;
    db.save_checkpoint(&empty_snapshot(), 9)?;
    let recovery = db.load_recovery()?.expect("something to recover");
    assert!(recovery.facts.is_empty());
    assert_eq!(recovery.tick, 9);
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
    let db = WorldDb {
        conn,
        writer_lock: None,
    };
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

fn record(command: GameCommand, result: Result<(), CommandRejection>) -> CommandRecord {
    CommandRecord { command, result }
}

/// One record of every [`GameCommand`] variant, covering both outcomes and every rejection.
fn every_kind_of_command() -> Vec<CommandRecord> {
    let mobile = Serial::new(1);
    vec![
        record(
            GameCommand::EnterWorld {
                name: "Ann \"the Bold\"".to_string(),
            },
            Ok(()),
        ),
        record(
            GameCommand::Move {
                mobile,
                direction: Direction::Up,
                running: true,
            },
            Ok(()),
        ),
        record(
            GameCommand::Move {
                mobile,
                direction: Direction::North,
                running: false,
            },
            Err(CommandRejection::Blocked),
        ),
        record(
            GameCommand::SetWarMode {
                mobile,
                war_mode: true,
            },
            Ok(()),
        ),
        record(
            GameCommand::LeaveWorld { mobile },
            Err(CommandRejection::Failed),
        ),
        record(
            GameCommand::CreateCharacter {
                account: 7,
                slot: 0,
                name: "Ann".to_string(),
                look: None,
            },
            Ok(()),
        ),
        record(GameCommand::LogIn { mobile }, Ok(())),
        record(
            GameCommand::LogOut { mobile },
            Err(CommandRejection::Failed),
        ),
        record(
            GameCommand::CreateCharacter {
                account: 7,
                slot: 1,
                name: "Bo".to_string(),
                look: Some(CharacterLook {
                    body: 0x0191,
                    hue: 0x83EA,
                    stats: Stats {
                        str_val: 40,
                        dex_val: 30,
                        int_val: 20,
                    },
                    worn: vec![WornLook {
                        layer: Layer::Hair,
                        graphic: 0x203B,
                        hue: 0x044E,
                    }],
                    skills: vec![(1, 500), (25, 300)],
                }),
            },
            Ok(()),
        ),
        record(GameCommand::DeleteCharacter { mobile }, Ok(())),
        record(
            GameCommand::SetSkillLock {
                mobile,
                skill: 25,
                lock: SkillLock::Locked,
            },
            Ok(()),
        ),
        record(
            GameCommand::SpawnCreature {
                name: "a rabbit".to_string(),
                body: 0x00CD,
                hue: 0,
                facet: Facet::Trammel,
                at: Point3D::new(1497, 1630, 10),
                home: Point3D::new(1495, 1629, 10),
                range: 8,
                temper: Temper::Timid,
            },
            Ok(()),
        ),
        record(
            GameCommand::DefineItemType {
                item_type: "GoldCoin".to_string(),
                name: "gold coin".to_string(),
                graphic: 0x0EED,
                hue: 0,
                weight: 0,
            },
            Ok(()),
        ),
        record(
            GameCommand::SpawnItem {
                item_type: "GoldCoin".to_string(),
                facet: Facet::Felucca,
                at: Point3D::new(1498, 1629, 10),
                amount: 50,
                hue: Some(0x0035),
            },
            Ok(()),
        ),
        record(
            GameCommand::SpawnItem {
                item_type: "Nowhere".to_string(),
                facet: Facet::Malas,
                at: Point3D::new(1, 2, 3),
                amount: 1,
                hue: None,
            },
            Err(CommandRejection::Failed),
        ),
    ]
}

#[test]
fn commands_and_the_facts_they_caused_share_one_tick_batch() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_checkpoint(&empty_snapshot(), 0)?;
    let commands = every_kind_of_command();
    let entries = vec![
        LogEntry {
            command: Some(commands[0].clone()),
            facts: vec![hue(1, 1), hue(1, 2)],
        },
        LogEntry {
            command: Some(commands[2].clone()),
            facts: Vec::new(),
        },
        LogEntry {
            command: None,
            facts: vec![hue(2, 3)],
        },
        LogEntry {
            command: Some(commands[3].clone()),
            facts: vec![hue(1, 4)],
        },
    ];
    let last = db.append_tick(5, &entries)?;
    assert_eq!(last, Some(7), "4 facts and 3 commands");

    let logged_commands = db.commands_after(0)?;
    assert_eq!(
        logged_commands
            .iter()
            .map(|c| (c.id, c.seq, c.record.clone()))
            .collect::<Vec<_>>(),
        [
            (1, 0, commands[0].clone()),
            (4, 3, commands[2].clone()),
            (6, 5, commands[3].clone()),
        ]
    );
    assert!(logged_commands.iter().all(|c| c.tick == 5));

    let facts = db.facts_after(0)?;
    assert_eq!(
        facts
            .iter()
            .map(|f| (f.id, f.seq, f.cause, f.fact.clone()))
            .collect::<Vec<_>>(),
        [
            (2, 1, Some(1), hue(1, 1)),
            (3, 2, Some(1), hue(1, 2)),
            (5, 4, None, hue(2, 3)),
            (7, 6, Some(6), hue(1, 4)),
        ],
        "a fact points at the command logged before it in its entry; others have no cause"
    );
    Ok(())
}

#[test]
fn every_command_kind_round_trips_through_the_log() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let commands = every_kind_of_command();
    let entries: Vec<LogEntry> = commands
        .iter()
        .map(|record| LogEntry {
            command: Some(record.clone()),
            facts: Vec::new(),
        })
        .collect();
    db.append_tick(1, &entries)?;
    assert_eq!(
        db.commands_after(0)?
            .into_iter()
            .map(|c| c.record)
            .collect::<Vec<_>>(),
        commands
    );
    assert!(db.facts_after(0)?.is_empty(), "commands are not facts");
    assert_eq!(
        db.commands_after(3)?.len(),
        commands.len() - 3,
        "commands_after starts after the given op"
    );
    Ok(())
}

#[test]
fn a_look_logged_before_starting_skills_replays_with_none() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    let json = concat!(
        r#"{"account":7,"slot":1,"name":"Bo","look":{"body":401,"hue":33770,"#,
        r#""str":40,"dex":30,"int":20,"worn":[]},"result":"ok"}"#
    );
    raw(
        &db,
        &format!(
            "INSERT INTO ops (tick, seq, kind, payload) VALUES (1, 0, 104, CAST('{json}' AS BLOB));"
        ),
    );
    let commands = db.commands_after(0)?;
    let [command] = commands.as_slice() else {
        panic!("one command, got {commands:?}");
    };
    let GameCommand::CreateCharacter {
        look: Some(look), ..
    } = &command.record.command
    else {
        panic!("a creation with a look, got {command:?}");
    };
    assert!(look.skills.is_empty());
    Ok(())
}

#[test]
fn command_payloads_keep_their_pinned_json_shape() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let entries: Vec<LogEntry> = every_kind_of_command()
        .into_iter()
        .map(|record| LogEntry {
            command: Some(record),
            facts: Vec::new(),
        })
        .collect();
    db.append_tick(1, &entries)?;
    let kinds: Vec<i64> = {
        let mut stmt = db.conn.prepare("SELECT kind FROM ops ORDER BY id")?;
        stmt.query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    assert_eq!(
        kinds,
        [
            100, 102, 102, 103, 101, 104, 105, 106, 104, 107, 108, 109, 110, 111, 111
        ]
    );
    let payloads: Vec<String> = (1..=15).map(|id| payload_of(&db, id)).collect();
    assert_eq!(
        payloads,
        [
            r#"{"name":"Ann \"the Bold\"","result":"ok"}"#,
            r#"{"mobile":"0x00000001","direction":7,"running":true,"result":"ok"}"#,
            r#"{"mobile":"0x00000001","direction":0,"running":false,"result":"blocked"}"#,
            r#"{"mobile":"0x00000001","war_mode":true,"result":"ok"}"#,
            r#"{"mobile":"0x00000001","result":"failed"}"#,
            r#"{"account":7,"slot":0,"name":"Ann","result":"ok"}"#,
            r#"{"mobile":"0x00000001","result":"ok"}"#,
            r#"{"mobile":"0x00000001","result":"failed"}"#,
            concat!(
                r#"{"account":7,"slot":1,"name":"Bo","look":{"body":401,"hue":33770,"#,
                r#""str":40,"dex":30,"int":20,"worn":[{"layer":11,"graphic":8251,"hue":1102}],"#,
                r#""skills":[{"skill":1,"base":500},{"skill":25,"base":300}]},"result":"ok"}"#
            ),
            r#"{"mobile":"0x00000001","result":"ok"}"#,
            r#"{"mobile":"0x00000001","skill":25,"lock":2,"result":"ok"}"#,
            concat!(
                r#"{"name":"a rabbit","body":205,"hue":0,"facet":1,"#,
                r#""at":{"x":1497,"y":1630,"z":10},"home":{"x":1495,"y":1629,"z":10},"#,
                r#""range":8,"temper":"timid","result":"ok"}"#
            ),
            concat!(
                r#"{"item_type":"GoldCoin","name":"gold coin","graphic":3821,"hue":0,"#,
                r#""weight":0,"result":"ok"}"#
            ),
            concat!(
                r#"{"item_type":"GoldCoin","facet":0,"at":{"x":1498,"y":1629,"z":10},"#,
                r#""amount":50,"hue":53,"result":"ok"}"#
            ),
            concat!(
                r#"{"item_type":"Nowhere","facet":3,"at":{"x":1,"y":2,"z":3},"amount":1,"#,
                r#""result":"failed"}"#
            ),
        ]
    );
    Ok(())
}

#[test]
fn a_batch_of_commands_alone_is_written_and_counts_toward_the_checkpoint() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_checkpoint(&empty_snapshot(), 0)?;
    assert_eq!(db.append_tick(1, &[LogEntry::default()])?, None);
    assert_eq!(count(&db.conn, "ops")?, 0, "an empty entry writes nothing");

    let enter = every_kind_of_command().swap_remove(0);
    db.append_tick(
        2,
        &[LogEntry {
            command: Some(enter),
            facts: Vec::new(),
        }],
    )?;
    let checkpoint = db.save_checkpoint(&empty_snapshot(), 2)?;
    assert_eq!(checkpoint.last_op_id, 1);
    db.append_facts(3, &[hue(1, 1)])?;

    let recovery = db.load_recovery()?.expect("something to recover");
    assert_eq!(
        recovery
            .facts
            .iter()
            .map(|op| (op.id, op.cause, op.fact.clone()))
            .collect::<Vec<_>>(),
        [(2, None, hue(1, 1))],
        "recovery replays facts only"
    );
    assert_eq!(recovery.tick, 3);

    // A later tick that logged only a refused command still moves the recovered tick on, so
    // the shard never resumes behind a tick it already recorded.
    let refused = every_kind_of_command().swap_remove(4);
    db.append_tick(
        4,
        &[LogEntry {
            command: Some(refused),
            facts: Vec::new(),
        }],
    )?;
    let recovery = db.load_recovery()?.expect("something to recover");
    assert_eq!(recovery.tick, 4);
    db.save_checkpoint(&empty_snapshot(), recovery.tick)?;
    Ok(())
}

#[test]
fn malformed_command_rows_are_errors_that_name_the_row() -> Result<(), DbError> {
    let planted = [
        (
            "150",
            r#"{"mobile":"0x00000001","result":"ok"}"#,
            "unknown op kind 150",
        ),
        ("101", r#"{"mobile":"0x00000001"}"#, "malformed payload"),
        (
            "101",
            r#"{"mobile":"0x00000001","result":"nope"}"#,
            "unknown command result",
        ),
        (
            "102",
            r#"{"mobile":"0x00000001","direction":8,"running":false,"result":"ok"}"#,
            "unknown direction 8",
        ),
        (
            "103",
            r#"{"mobile":"zz","war_mode":true,"result":"ok"}"#,
            "invalid serial",
        ),
        (
            "104",
            concat!(
                r#"{"account":7,"slot":1,"name":"Bo","look":{"body":401,"hue":33770,"#,
                r#""str":40,"dex":30,"int":20,"worn":[],"skills":[{"skill":58,"base":500}]},"#,
                r#""result":"ok"}"#
            ),
            "unknown skill 58",
        ),
        (
            "108",
            r#"{"mobile":"0x00000001","skill":1,"lock":3,"result":"ok"}"#,
            "unknown skill lock 3",
        ),
        (
            "109",
            concat!(
                r#"{"name":"a rabbit","body":205,"hue":0,"facet":9,"#,
                r#""at":{"x":1,"y":2,"z":0},"home":{"x":1,"y":2,"z":0},"range":8,"result":"ok"}"#
            ),
            "unknown facet 9",
        ),
        (
            "109",
            concat!(
                r#"{"name":"a rabbit","body":205,"hue":0,"facet":1,"at":{"x":1,"y":2,"z":0},"#,
                r#""home":{"x":1,"y":2,"z":0},"range":8,"temper":"angry","result":"ok"}"#
            ),
            "unknown temper \"angry\"",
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
        assert!(db.facts_after(0)?.is_empty(), "{json}: not a fact row");
        let err = db.commands_after(0).expect_err(json);
        let DbError::InvalidOpLog(message) = &err else {
            panic!("{json}: expected InvalidOpLog, got {err:?}");
        };
        assert!(message.starts_with("op 1: "), "{json}: {message}");
        assert!(message.contains(expected), "{json}: {message}");
    }
    Ok(())
}

/// RFC-0020: a spawn row written before creatures had a temper reads as a calm creature.
#[test]
fn a_spawn_row_without_a_temper_is_a_calm_creature() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    let json = concat!(
        r#"{"name":"a cat","body":201,"hue":0,"facet":1,"at":{"x":1,"y":2,"z":0},"#,
        r#""home":{"x":1,"y":2,"z":0},"range":4,"result":"ok"}"#
    );
    raw(
        &db,
        &format!(
            "INSERT INTO ops (tick, seq, kind, payload) VALUES (1, 0, 109, CAST('{json}' AS BLOB));"
        ),
    );
    let commands = db.commands_after(0)?;
    assert!(matches!(
        commands.as_slice(),
        [entry] if matches!(
            entry.record.command,
            GameCommand::SpawnCreature { temper: Temper::Calm, .. }
        )
    ));
    Ok(())
}

#[test]
fn physical_claims_and_item_agency_commands_round_trip_with_reserved_kinds() -> Result<(), DbError>
{
    let mut db = WorldDb::open_in_memory()?;
    let mobile = Serial::new(1);
    let subject = Serial::new(2);
    let item = Serial::new(0x4000_0001);
    let container = Serial::new(0x4000_0002);

    let records = vec![
        record(GameCommand::LiftItem { mobile, item }, Ok(())),
        record(
            GameCommand::DropItem {
                mobile,
                item,
                target: DropTarget::Ground {
                    facet: Facet::Felucca,
                    pos: Point3D::new(1495, 1629, 10),
                },
            },
            Ok(()),
        ),
        record(
            GameCommand::DropItem {
                mobile,
                item,
                target: DropTarget::Container { container },
            },
            Ok(()),
        ),
        record(
            GameCommand::EquipItem {
                mobile,
                item,
                wearer: subject,
                layer: Layer::OneHanded,
            },
            Ok(()),
        ),
        record(
            GameCommand::IssueDocument {
                issuer: mobile,
                prefab: Some("deed".to_string()),
                name: "Stall Deed".to_string(),
                subject,
                beneficiary: mobile,
                obligation_amount: 500,
                claim_label: "Stall #3".to_string(),
                placement: DocumentPlacement::Container { container },
            },
            Ok(()),
        ),
        record(
            GameCommand::SealDocument {
                issuer: mobile,
                document: item,
            },
            Ok(()),
        ),
        record(
            GameCommand::ForgeDocument {
                forger: subject,
                purported_issuer: mobile,
                prefab: Some("contract".to_string()),
                name: "Forged IOU".to_string(),
                subject,
                beneficiary: subject,
                obligation_amount: 800,
                claim_label: "Fake Debt".to_string(),
                forged_quality: 650,
                placement: DocumentPlacement::Ground {
                    facet: Facet::Felucca,
                    pos: Point3D::new(1496, 1629, 10),
                },
            },
            Ok(()),
        ),
        record(
            GameCommand::BreakSeal {
                actor: mobile,
                document: item,
            },
            Ok(()),
        ),
        record(
            GameCommand::DestroyDocument {
                actor: mobile,
                document: item,
            },
            Ok(()),
        ),
        record(
            GameCommand::VerifyClaim {
                verifier: mobile,
                document: item,
                scrutiny_skill: 500,
            },
            Err(CommandRejection::Failed),
        ),
    ];

    let entries: Vec<LogEntry> = records
        .iter()
        .cloned()
        .map(|cmd| LogEntry {
            command: Some(cmd),
            facts: Vec::new(),
        })
        .collect();
    db.append_tick(1, &entries)?;

    let kinds: Vec<i64> = {
        let mut stmt = db.conn.prepare("SELECT kind FROM ops ORDER BY id")?;
        stmt.query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    assert_eq!(kinds, [130, 131, 131, 132, 133, 134, 135, 136, 137, 138]);
    assert_eq!(
        db.commands_after(0)?
            .into_iter()
            .map(|c| c.record)
            .collect::<Vec<_>>(),
        records
    );
    Ok(())
}

#[test]
fn ops_after_reads_commands_and_facts_together_in_log_order() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let commands = every_kind_of_command();
    db.append_tick(
        3,
        &[
            LogEntry {
                command: Some(commands[0].clone()),
                facts: vec![hue(1, 1)],
            },
            LogEntry {
                command: None,
                facts: vec![hue(2, 2)],
            },
            LogEntry {
                command: Some(commands[2].clone()),
                facts: Vec::new(),
            },
        ],
    )?;
    let ops = db.ops_after(0)?;
    let ids: Vec<u64> = ops.iter().map(LoggedOp::id).collect();
    assert_eq!(ids, [1, 2, 3, 4]);
    assert!(ops.iter().all(|op| op.tick() == 3));
    assert!(matches!(&ops[0], LoggedOp::Command(c) if c.record == commands[0]));
    assert!(matches!(&ops[1], LoggedOp::Fact(f) if f.cause == Some(1) && f.fact == hue(1, 1)));
    assert!(matches!(&ops[2], LoggedOp::Fact(f) if f.cause.is_none() && f.fact == hue(2, 2)));
    assert!(matches!(&ops[3], LoggedOp::Command(c) if c.record == commands[2]));
    assert_eq!(
        db.ops_after(2)?.len(),
        2,
        "ops_after starts after the given op"
    );
    Ok(())
}

#[test]
fn a_replay_starts_after_the_newest_checkpoint() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    assert_eq!(
        db.load_replay()?,
        None,
        "a fresh database has nothing to replay"
    );

    let commands = every_kind_of_command();
    db.save_checkpoint(&empty_snapshot(), 0)?;
    db.append_tick(
        1,
        &[LogEntry {
            command: Some(commands[0].clone()),
            facts: vec![hue(1, 1)],
        }],
    )?;
    let checkpoint = db.save_checkpoint(&rich_snapshot(), 1)?;
    db.append_tick(
        2,
        &[LogEntry {
            command: Some(commands[3].clone()),
            facts: vec![hue(1, 2)],
        }],
    )?;

    let replay = db.load_replay()?.expect("a checkpoint was saved");
    assert_eq!(replay.checkpoint, checkpoint);
    assert_eq!(
        replay.snapshot,
        db.load_world()?.expect("the checkpoint world")
    );
    assert_eq!(
        replay.ops.iter().map(LoggedOp::id).collect::<Vec<_>>(),
        [3, 4],
        "only the ops after the newest checkpoint"
    );
    assert_eq!(
        replay.ops,
        db.ops_after(checkpoint.last_op_id)?,
        "the same rows ops_after reads"
    );
    Ok(())
}
