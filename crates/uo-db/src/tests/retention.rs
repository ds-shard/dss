//! Tests for history retention: what compaction keeps, what it deletes, and how reads of the
//! compacted past answer.

use rusqlite::params;
use uo_ecsr::{Fact, Hue, SnapshotComponent, WorldSnapshot};
use uo_types::Serial;

use super::{count, empty_snapshot};
use crate::{Compaction, DbError, Retention, WorldDb};

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;
/// A wall-clock start that is a whole number of days since the epoch.
const DAY0: i64 = 20_000 * DAY;

fn hue(value: u16) -> Fact {
    Fact::SetComponent {
        serial: Serial::new(1),
        component: SnapshotComponent::Hue(Hue(value)),
    }
}

fn world(tick: u64) -> WorldSnapshot {
    let mut snapshot = empty_snapshot();
    snapshot.factions.push(format!("tick {tick}"));
    snapshot
}

/// Saves a checkpoint of `world(tick)` and dates it `created_at`.
fn checkpoint(db: &mut WorldDb, tick: u64, created_at: i64) -> Result<u64, DbError> {
    let saved = db.save_checkpoint(&world(tick), tick)?;
    db.conn.execute(
        "UPDATE checkpoints SET created_at = ?1 WHERE id = ?2",
        params![created_at, i64::try_from(saved.id).unwrap_or(i64::MAX)],
    )?;
    Ok(saved.id)
}

fn kept_ticks(db: &WorldDb) -> Result<Vec<u64>, DbError> {
    Ok(db.kept_checkpoints()?.iter().map(|c| c.tick).collect())
}

fn fact_ticks(db: &WorldDb, tick: u64) -> Result<Vec<u64>, DbError> {
    Ok(db
        .load_at_tick(tick)?
        .facts
        .iter()
        .map(|logged| logged.tick)
        .collect())
}

/// Ten days of history: a checkpoint every 6 hours at tick `hour + 1`, each after one fact of
/// that tick. The first checkpoint of day 1 has a fact of its own tick logged after it.
fn ten_days() -> Result<WorldDb, DbError> {
    let mut db = WorldDb::open_in_memory()?;
    checkpoint(&mut db, 0, DAY0)?;
    for hour in (0..10 * 24).step_by(6) {
        let tick = hour + 1;
        db.append_facts(tick, &[hue(1)])?;
        checkpoint(
            &mut db,
            tick,
            DAY0 + i64::try_from(hour).unwrap_or(0) * HOUR,
        )?;
        if hour == 24 {
            db.append_facts(tick, &[hue(2)])?;
        }
    }
    Ok(db)
}

/// The phase 4c policy: a week of whole history, then one world per day. Days 0 to 2 keep
/// their first whole checkpoint, and every tick from the base (day 3, tick 73) on can still be
/// rebuilt.
#[test]
fn a_week_is_kept_whole_and_older_days_keep_one_world() -> Result<(), DbError> {
    let mut db = ten_days()?;
    let ops_before = count(&db.conn, "ops")?;
    let done = db.compact_history_at(DAY0 + 10 * DAY, &Retention::WEEK_THEN_DAILY)?;

    // Day 1's first checkpoint (tick 25) had a fact of its tick after it, so the next one of
    // that day (tick 31) stands for day 1.
    let kept = kept_ticks(&db)?;
    assert_eq!(kept[..4], [0, 31, 49, 73]);
    assert_eq!(kept.len(), 3 + (234 - 72) / 6 + 1);
    // Ticks 1 to 73: 13 facts and the extra one at tick 25.
    assert_eq!(
        done,
        Compaction {
            ops_deleted: 14,
            worlds_deleted: 13 - 3,
        }
    );
    assert_eq!(count(&db.conn, "ops")?, ops_before - 14);
    assert_eq!(count(&db.conn, "checkpoints")?, 1 + 40);

    // Before the base only the kept checkpoints' ticks can be rebuilt, from their own world.
    let past = db.load_at_tick(31)?;
    assert_eq!((past.snapshot, past.facts.len()), (world(31), 0));
    for (tick, nearest) in [(25, "ticks 0 and 31"), (50, "ticks 49 and 73")] {
        let err = db.load_at_tick(tick).expect_err("compacted");
        assert!(
            matches!(&err, DbError::OutOfHistory(why)
                if why.contains("was compacted") && why.contains(nearest)),
            "tick {tick}: {err:?}"
        );
    }
    // From the base on, every tick still is.
    assert_eq!(db.load_at_tick(73)?.snapshot, world(73));
    assert_eq!(db.load_at_tick(80)?.checkpoint.tick, 79);
    assert!(db.load_recovery()?.is_some());

    // The same compaction again deletes nothing.
    assert_eq!(
        db.compact_history_at(DAY0 + 10 * DAY, &Retention::WEEK_THEN_DAILY)?,
        Compaction::default()
    );
    // A day later day 3 keeps the old base alone, and the base moves to tick 97.
    db.append_facts(236, &[hue(5)])?;
    let done = db.compact_history_at(DAY0 + 11 * DAY, &Retention::WEEK_THEN_DAILY)?;
    assert_eq!(done.worlds_deleted, 3);
    assert_eq!(done.ops_deleted, 4);
    assert_eq!(kept_ticks(&db)?[..5], [0, 31, 49, 73, 97]);
    assert!(db.load_at_tick(80).is_err());
    assert_eq!(fact_ticks(&db, 236)?, [236]);
    Ok(())
}

/// The database itself refuses to delete an op past the horizon or to move a horizon back.
#[test]
fn the_horizon_guards_the_log() -> Result<(), DbError> {
    let mut db = ten_days()?;
    db.compact_history_at(DAY0 + 10 * DAY, &Retention::WEEK_THEN_DAILY)?;
    for sql in [
        "DELETE FROM ops WHERE id = (SELECT MAX(id) FROM ops)",
        "UPDATE history_horizons SET base_tick = 0",
        "UPDATE history_horizons SET through_op_id = 0",
        "DELETE FROM history_horizons",
    ] {
        let err = db.conn.execute(sql, []).expect_err(sql);
        assert!(
            err.to_string().contains("append-only") || err.to_string().contains("horizon"),
            "{sql}: {err}"
        );
    }
    Ok(())
}

/// Every branch is compacted on its own: a branch forked from the compacted past reads its own
/// fork checkpoint, and before its fork point it reads the parent's compacted history.
#[test]
fn each_branch_keeps_its_own_window() -> Result<(), DbError> {
    let mut db = ten_days()?;
    db.fork_at(49, &world(49))?;
    db.append_facts(50, &[hue(3)])?;
    let latest = db.save_checkpoint(&world(50), 50)?;
    db.append_facts(51, &[hue(4)])?;
    db.conn.execute(
        "UPDATE checkpoints SET created_at = ?1 WHERE branch = 1",
        [DAY0 + 10 * DAY],
    )?;
    db.compact_history_at(DAY0 + 10 * DAY, &Retention::WEEK_THEN_DAILY)?;

    // Branch 1 is new: nothing of it was compacted.
    assert_eq!(kept_ticks(&db)?, [49, 50]);
    assert_eq!(fact_ticks(&db, 51)?, [51]);
    assert_eq!(db.load_recovery()?.map(|r| r.checkpoint), Some(latest));
    // Before its fork point it reads branch 0, whose tick 31 is kept and tick 30 is not.
    assert_eq!(db.load_at_tick(31)?.snapshot, world(31));
    assert!(db.load_at_tick(30).is_err());

    // An old branch nobody writes keeps its newest checkpoint and what follows it.
    db.switch_branch(0)?;
    assert_eq!(db.load_recovery()?.map(|r| r.checkpoint.tick), Some(235));
    Ok(())
}

/// Retention of zero keeps only the newest world of each period, and never the ops before the
/// newest checkpoint; recovery still works.
#[test]
fn a_zero_window_keeps_recovery_whole() -> Result<(), DbError> {
    let mut db = ten_days()?;
    let retention = Retention {
        full: std::time::Duration::ZERO,
        then_every: std::time::Duration::ZERO,
    };
    db.compact_history_at(DAY0 + 10 * DAY, &retention)?;
    let recovery = db.load_recovery()?.expect("the newest checkpoint is kept");
    assert_eq!(recovery.checkpoint.tick, 235);
    assert!(recovery.facts.is_empty());
    assert_eq!(count(&db.conn, "ops")?, 0);
    Ok(())
}

/// A tick can gain facts after compaction made one of its checkpoints the base. A checkpoint
/// of that tick that an earlier compaction kept is checked again, so the compacted past never
/// answers with a world that misses those facts.
#[test]
fn a_tick_that_grew_after_compaction_is_checked_again() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.append_facts(5, &[hue(1)])?;
    checkpoint(&mut db, 5, DAY0)?;
    checkpoint(&mut db, 5, DAY0 + HOUR)?;
    db.compact_history_at(DAY0 + HOUR + 7 * DAY, &Retention::WEEK_THEN_DAILY)?;
    assert_eq!(kept_ticks(&db)?, [5, 5]);

    // Tick 5 is still the head, so it can gain a fact after both checkpoints.
    db.append_facts(5, &[hue(2)])?;
    db.append_facts(9, &[hue(3)])?;
    checkpoint(&mut db, 9, DAY0 + 2 * DAY)?;
    db.compact_history_at(DAY0 + 9 * DAY, &Retention::WEEK_THEN_DAILY)?;

    assert_eq!(kept_ticks(&db)?, [9]);
    assert!(db.load_at_tick(5).is_err());
    assert_eq!(db.load_at_tick(9)?.snapshot, world(9));
    Ok(())
}
