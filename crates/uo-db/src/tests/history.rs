//! Tests for the kept history: the world copy of every checkpoint and the world at a tick.

use rusqlite::Connection;
use uo_ecsr::{Door, EcsrWorld, Fact, GameCommand, Hue, SnapshotComponent, StimulusKind};
use uo_types::{Direction, Facet, Point3D, Serial};

use super::{canonicalize, count, empty_snapshot, raw, rich_snapshot};
use crate::schema::{MIGRATIONS, migrate};
use crate::{Checkpoint, CommandRecord, DbError, LogEntry, WorldDb};

fn hue(serial: u32, value: u16) -> Fact {
    Fact::SetComponent {
        serial: Serial::new(serial),
        component: SnapshotComponent::Hue(Hue(value)),
    }
}

fn facts_of(past: &crate::PastWorld) -> Vec<(u64, Fact)> {
    past.facts
        .iter()
        .map(|logged| (logged.tick, logged.fact.clone()))
        .collect()
}

#[test]
fn every_checkpoint_keeps_the_world_it_saved() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let rich = canonicalize(rich_snapshot());
    let first = db.save_checkpoint(&rich, 1)?;
    db.save_world(&empty_snapshot())?;
    let second = db
        .latest_checkpoint()?
        .expect("save_world records a checkpoint");

    assert_eq!(db.kept_checkpoints()?, [first, second]);
    assert_eq!(db.checkpoint_world(first.id)?, Some(rich));
    assert_eq!(db.checkpoint_world(second.id)?, Some(empty_snapshot()));
    assert_eq!(
        db.load_world()?,
        Some(empty_snapshot()),
        "the tables hold the newest"
    );
    assert_eq!(db.checkpoint_world(99)?, None);
    Ok(())
}

#[test]
fn world_copies_keep_their_pinned_json_shape() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let mut snapshot = empty_snapshot();
    snapshot.factions.push("Britain".to_string());
    let checkpoint = db.save_checkpoint(&snapshot, 0)?;
    let payload: Vec<u8> = db.conn.query_row(
        "SELECT payload FROM checkpoint_worlds WHERE checkpoint_id = ?1",
        [i64::try_from(checkpoint.id).expect("small id")],
        |row| row.get(0),
    )?;
    assert_eq!(
        String::from_utf8(payload).expect("utf-8"),
        r#"{"format_version":2,"next_mobile":1,"next_item":1073741824,"next_social":2147483648,"factions":["Britain"],"prefabs":[],"entities":[],"relations":[]}"#
    );
    Ok(())
}

/// The world at a tick is the newest kept copy at or before it, plus the facts of the ticks
/// after that copy up to and including the tick asked for, commands left out.
#[test]
fn the_world_at_a_tick_is_the_newest_copy_and_the_facts_after_it() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let start = db.save_checkpoint(&empty_snapshot(), 0)?;
    db.append_facts(1, &[hue(1, 1)])?;
    db.append_facts(2, &[hue(1, 2)])?;
    let middle = db.save_checkpoint(&canonicalize(rich_snapshot()), 2)?;
    // A tick can keep logging after a checkpoint saved during it.
    db.append_facts(2, &[hue(1, 3)])?;
    db.append_tick(
        3,
        &[LogEntry {
            command: Some(CommandRecord {
                command: GameCommand::Move {
                    mobile: Serial::new(1),
                    direction: Direction::East,
                    running: false,
                },
                result: Ok(()),
            }),
            facts: vec![hue(1, 4)],
        }],
    )?;
    db.append_facts(5, &[hue(1, 5)])?;

    let at_0 = db.load_at_tick(0)?;
    assert_eq!((at_0.tick, at_0.checkpoint), (0, start));
    assert_eq!(at_0.snapshot, empty_snapshot());
    assert!(at_0.facts.is_empty());

    let at_1 = db.load_at_tick(1)?;
    assert_eq!(at_1.checkpoint, start);
    assert_eq!(facts_of(&at_1), [(1, hue(1, 1))]);

    let at_2 = db.load_at_tick(2)?;
    assert_eq!(at_2.checkpoint, middle);
    assert_eq!(at_2.snapshot, canonicalize(rich_snapshot()));
    assert_eq!(facts_of(&at_2), [(2, hue(1, 3))]);

    let at_4 = db.load_at_tick(4)?;
    assert_eq!(at_4.checkpoint, middle);
    assert_eq!(
        facts_of(&at_4),
        [(2, hue(1, 3)), (3, hue(1, 4))],
        "tick 4 logged nothing; the command of tick 3 is not a fact"
    );

    let at_5 = db.load_at_tick(5)?;
    assert_eq!(facts_of(&at_5).len(), 3);

    let err = db.load_at_tick(6).expect_err("tick 6 was never reached");
    assert!(
        matches!(&err, DbError::OutOfHistory(reason) if reason.contains("newest tick 5")),
        "got {err:?}"
    );
    Ok(())
}

#[test]
fn the_history_starts_at_the_oldest_checkpoint_that_keeps_its_world() -> Result<(), DbError> {
    let fresh = WorldDb::open_in_memory()?;
    let err = fresh.load_at_tick(0).expect_err("nothing was saved");
    assert!(
        matches!(&err, DbError::OutOfHistory(reason) if reason.contains("no checkpoint keeps")),
        "got {err:?}"
    );

    // A world saved before copies were kept becomes a checkpoint without one.
    let mut conn = Connection::open_in_memory()?;
    migrate(&mut conn, &MIGRATIONS[..1])?;
    conn.execute_batch(
        "INSERT INTO world_meta (id, format_version, next_mobile, next_item) \
         VALUES (1, 1, 1, 1073741824);",
    )?;
    migrate(&mut conn, MIGRATIONS)?;
    let mut db = WorldDb {
        conn,
        writer_lock: None,
    };
    assert_eq!(count(&db.conn, "checkpoints")?, 1);
    assert_eq!(count(&db.conn, "checkpoint_worlds")?, 0);
    assert!(db.kept_checkpoints()?.is_empty());

    db.append_facts(1, &[hue(1, 1)])?;
    let kept = db.save_checkpoint(&empty_snapshot(), 3)?;
    assert_eq!(
        kept,
        Checkpoint {
            id: 2,
            tick: 3,
            last_op_id: 1
        }
    );
    assert_eq!(db.kept_checkpoints()?, [kept]);
    let err = db.load_at_tick(2).expect_err("no copy at or before tick 2");
    assert!(
        matches!(&err, DbError::OutOfHistory(reason) if reason.contains("before tick 3")),
        "got {err:?}"
    );
    assert_eq!(db.load_at_tick(3)?.checkpoint, kept);
    Ok(())
}

#[test]
fn malformed_world_copies_are_errors_that_name_the_checkpoint() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let checkpoint = db.save_checkpoint(&empty_snapshot(), 0)?;
    for (payload, expected) in [
        ("[]", "expected an object"),
        ("{}", "malformed JSON"),
        (
            r#"{"format_version":2,"next_mobile":1,"next_item":1073741824,"next_social":2147483648,"factions":[],"prefabs":[],"entities":[{"serial":"0x00000001","mobile":true,"item":false,"prefab":null,"components":[{"type":"Mood","data":{}}]}],"relations":[]}"#,
            "unknown component type",
        ),
    ] {
        raw(
            &db,
            &format!(
                "UPDATE checkpoint_worlds SET payload = CAST('{payload}' AS BLOB) \
                 WHERE checkpoint_id = {}",
                checkpoint.id
            ),
        );
        let err = db
            .checkpoint_world(checkpoint.id)
            .expect_err("a malformed copy");
        let reason = err.to_string();
        assert!(
            reason.contains(&format!("checkpoint {}", checkpoint.id)) && reason.contains(expected),
            "{payload}: {reason}"
        );
        assert!(db.load_at_tick(0).is_err());
    }
    Ok(())
}

/// Ticks whose batches were lost before a checkpoint are missing from the history: rebuilding
/// them from the copy before the gap would silently leave out what they changed.
#[test]
fn ticks_lost_before_a_checkpoint_are_not_rebuilt() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_checkpoint(&empty_snapshot(), 0)?;
    db.append_facts(1, &[hue(1, 1)])?;
    // Ticks 2 and 3 could not be logged; the shard resumed with a checkpoint at tick 4.
    let resumed = db.save_checkpoint_after_lost_ticks(&canonicalize(rich_snapshot()), 4, 2)?;
    db.append_facts(5, &[hue(1, 5)])?;

    assert_eq!(facts_of(&db.load_at_tick(1)?), [(1, hue(1, 1))]);
    for lost in [2, 3] {
        let err = db.load_at_tick(lost).expect_err("a lost tick");
        assert!(
            matches!(&err, DbError::OutOfHistory(reason)
                if reason.contains(&format!("tick {lost} was not logged"))
                    && reason.contains("lost ticks 2 to 3")),
            "got {err:?}"
        );
    }
    assert_eq!(db.load_at_tick(4)?.checkpoint, resumed);
    assert_eq!(facts_of(&db.load_at_tick(5)?), [(5, hue(1, 5))]);

    // A checkpoint at the tick that failed loses nothing before it, so nothing is marked.
    db.save_checkpoint_after_lost_ticks(&empty_snapshot(), 6, 6)?;
    assert_eq!(count(&db.conn, "history_gaps")?, 1);
    assert!(db.load_at_tick(5).is_ok());
    Ok(())
}

/// A replay from a chosen tick starts at the newest kept checkpoint at or before it, reads
/// every op after it, and carries the newest saved world it must rebuild; it never starts
/// before a gap in the log, which it could not cross.
#[test]
fn a_replay_from_a_tick_reads_every_op_after_its_checkpoint() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let boot = db.save_checkpoint(&empty_snapshot(), 0)?;
    db.append_facts(1, &[hue(1, 1)])?;
    let later = db.save_checkpoint(&empty_snapshot(), 2)?;
    db.append_facts(3, &[hue(1, 3)])?;
    let newest = db.save_checkpoint(&canonicalize(rich_snapshot()), 4)?;

    let from_boot = db.load_replay_from(0)?;
    assert_eq!(from_boot.source.checkpoint, boot);
    assert_eq!(from_boot.source.snapshot, empty_snapshot());
    let ticks: Vec<u64> = from_boot
        .source
        .ops
        .iter()
        .map(crate::LoggedOp::tick)
        .collect();
    assert_eq!(
        ticks,
        [1, 3],
        "every op since boot, across the checkpoint at tick 2"
    );
    assert_eq!(from_boot.newest, newest);
    assert_eq!(from_boot.newest_world, canonicalize(rich_snapshot()));
    assert_eq!(db.load_replay_from(3)?.source.checkpoint, later);

    // The shard resumes with a checkpoint at tick 6 after losing ticks 5.
    db.save_checkpoint_after_lost_ticks(&empty_snapshot(), 6, 5)?;
    for before_gap in [0, 3] {
        let err = db.load_replay_from(before_gap).expect_err("a gap to cross");
        assert!(
            matches!(&err, DbError::OutOfHistory(reason) if reason.contains("lost ticks 5 to 5")),
            "got {err:?}"
        );
    }
    assert_eq!(db.load_replay_from(6)?.source.ops, []);
    Ok(())
}

/// A fragment stone reads the ops of the ticks it reaches back to, commands and facts, in log
/// order; a tick before the oldest op reads the whole log and a tick after the newest reads
/// nothing.
#[test]
fn ops_since_a_tick_are_the_end_of_the_log() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(1, &[hue(1, 1)])?;
    db.append_tick(
        3,
        &[LogEntry {
            command: Some(CommandRecord {
                command: GameCommand::Move {
                    mobile: Serial::new(1),
                    direction: Direction::East,
                    running: false,
                },
                result: Ok(()),
            }),
            facts: vec![hue(1, 2)],
        }],
    )?;
    db.append_facts(5, &[hue(1, 3)])?;
    let since = |tick| {
        let mut ops = Vec::new();
        db.visit_ops_since_tick(tick, |op| ops.push(op))?;
        Ok::<_, DbError>(ops)
    };
    let ticks =
        |tick| since(tick).map(|ops| ops.iter().map(crate::LoggedOp::tick).collect::<Vec<_>>());
    assert_eq!(ticks(0)?, [1, 3, 3, 5]);
    assert_eq!(ticks(2)?, [3, 3, 5]);
    assert_eq!(ticks(5)?, [5]);
    assert!(ticks(6)?.is_empty());
    assert!(matches!(
        since(3)?.first(),
        Some(crate::LoggedOp::Command(_))
    ));
    Ok(())
}

/// A copy lists the doors that stand shut in a few bytes each, and gives back the world it was
/// made of; an open one is an entity like the rest.
#[test]
fn a_world_copy_packs_the_shut_doors() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = EcsrWorld::new();
    let door = |x: u16| Door {
        at: Point3D::new(x, 20, -5),
        graphic: 1701,
        aside: (-1, 0),
    };
    let doors: Vec<Door> = (10..60).step_by(5).map(door).collect();
    world.hang_doors("stone_pillar", Facet::Trammel, &doors)?;
    let hung = world.doors(Facet::Trammel);
    world.set_door(hung[3].0, true)?;
    let blow = StimulusKind::Kinetic;
    world.apply_stimulus(
        Facet::Trammel,
        hung[5].1.at,
        0,
        Some(hung[5].0),
        blow,
        100,
        1,
    )?;
    let snapshot = world.snapshot();

    let mut db = WorldDb::open_in_memory()?;
    let checkpoint = db.save_checkpoint(&snapshot, 0)?;
    assert_eq!(db.checkpoint_world(checkpoint.id)?, Some(snapshot.clone()));
    assert_eq!(db.load_world()?, Some(snapshot));
    let payload: Vec<u8> = db.conn.query_row(
        "SELECT payload FROM checkpoint_worlds WHERE checkpoint_id = ?1",
        [i64::try_from(checkpoint.id)?],
        |row| row.get(0),
    )?;
    let kept: serde_json::Value = serde_json::from_slice(&payload)?;
    let entities = kept["entities"].as_array().ok_or("entities")?;
    assert_eq!(entities.len(), 1, "the open one");
    let packed = |group: &serde_json::Value| group["doors"].as_array().map(Vec::len);
    let groups = kept["shut_doors"].as_array().ok_or("shut doors")?;
    let groups: Vec<_> = groups.iter().map(packed).collect();
    assert_eq!(groups, [Some(8), Some(1)], "whole, and struck");
    Ok(())
}
