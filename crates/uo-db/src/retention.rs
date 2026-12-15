//! History retention (RFC-0008 phase 4c): how long the whole history is kept, and what is
//! left of it after that.
//!
//! [`WorldDb::compact_history`] keeps every op and every checkpoint's world of the last
//! [`Retention::full`], so any tick of that window can be rebuilt. Before the window it keeps
//! one checkpoint world per [`Retention::then_every`] (the first one of each period) and
//! deletes the ops, so only those checkpoints' ticks can still be rebuilt. Checkpoint rows are
//! kept; only their copies of the world go.
//!
//! The window starts at the *base*: the newest checkpoint of the branch that keeps its world
//! and was saved at least [`Retention::full`] ago. `history_horizons` records it per branch
//! before anything is deleted, the `ops` delete trigger refuses every op past it, and
//! [`WorldDb::load_at_tick`] reads it to refuse ticks before it that no kept checkpoint holds.
//! Each branch is compacted on its own clock: a branch nobody writes any more keeps its newest
//! checkpoint (its base) and everything after it.

use std::collections::BTreeSet;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::WorldDb;
use crate::error::DbError;
use crate::oplog::from_sql_int;

/// How much history [`WorldDb::compact_history`] keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    /// How long every op and checkpoint world is kept, so any tick can be rebuilt.
    pub full: Duration,
    /// Before that, one checkpoint world is kept per period of this length (the first one
    /// saved in it, by wall-clock time), and the ops are deleted. Periods shorter than a
    /// second count as one second.
    pub then_every: Duration,
}

impl Retention {
    /// Every tick of the last 7 days, then one checkpoint world per day.
    pub const WEEK_THEN_DAILY: Self = Self {
        full: Duration::from_secs(7 * 24 * 60 * 60),
        then_every: Duration::from_secs(24 * 60 * 60),
    };
}

impl Default for Retention {
    fn default() -> Self {
        Self::WEEK_THEN_DAILY
    }
}

/// What one [`WorldDb::compact_history`] deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Compaction {
    /// Ops (facts and commands) deleted.
    pub ops_deleted: u64,
    /// Checkpoint copies of the world deleted.
    pub worlds_deleted: u64,
}

/// Where whole history starts on one branch after a compaction.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Horizon {
    pub(crate) base_tick: u64,
}

impl WorldDb {
    /// Applies `retention` to every branch, as of now. On each branch it keeps every op and
    /// checkpoint world saved since [`Retention::full`] ago (from the newest checkpoint saved
    /// before that, the *base*), keeps one whole checkpoint world per
    /// [`Retention::then_every`] before it, and deletes the rest of those worlds and the ops up
    /// to the base. The base is recorded first, and [`WorldDb::load_at_tick`] then reports a
    /// tick before it that no kept checkpoint holds as compacted.
    ///
    /// # Errors
    ///
    /// Returns an error if a stored number is out of range or SQLite fails; nothing is
    /// deleted then.
    pub fn compact_history(&mut self, retention: &Retention) -> Result<Compaction, DbError> {
        self.compact_history_at(crate::now_unix(), retention)
    }

    /// Applies `retention` as of `now` (seconds since the Unix epoch, compared with the
    /// checkpoints' `created_at`). Everything happens in one transaction.
    ///
    /// # Errors
    ///
    /// As [`WorldDb::compact_history`].
    pub fn compact_history_at(
        &mut self,
        now: i64,
        retention: &Retention,
    ) -> Result<Compaction, DbError> {
        let full = i64::try_from(retention.full.as_secs()).unwrap_or(i64::MAX);
        let period = i64::try_from(retention.then_every.as_secs())
            .unwrap_or(i64::MAX)
            .max(1);
        let cutoff = now.saturating_sub(full);
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let branches: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT id FROM branches ORDER BY id")?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        let mut done = Compaction::default();
        for branch in branches {
            let compacted = compact_branch(&tx, branch, cutoff, period)?;
            done.ops_deleted += compacted.ops_deleted;
            done.worlds_deleted += compacted.worlds_deleted;
        }
        tx.commit()?;
        Ok(done)
    }
}

/// A checkpoint that keeps its world, as compaction sees it.
struct KeptCheckpoint {
    id: i64,
    tick: i64,
    last_op_id: i64,
    created_at: i64,
}

fn compact_branch(
    conn: &Connection,
    branch: i64,
    cutoff: i64,
    period: i64,
) -> Result<Compaction, DbError> {
    let base = conn
        .query_row(
            "SELECT c.id, c.tick, c.last_op_id, c.created_at FROM checkpoints c \
             JOIN checkpoint_worlds w ON w.checkpoint_id = c.id \
             WHERE c.branch = ?1 AND c.created_at <= ?2 ORDER BY c.id DESC LIMIT 1",
            params![branch, cutoff],
            kept_checkpoint,
        )
        .optional()?;
    let Some(base) = base else {
        return Ok(Compaction::default());
    };
    let (previous_base, previous_tick): (i64, i64) = conn
        .query_row(
            "SELECT base_checkpoint, base_tick FROM history_horizons WHERE branch = ?1",
            [branch],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .unwrap_or((-1, -1));
    if previous_base >= base.id {
        return Ok(Compaction::default());
    }

    // A kept checkpoint from before the previous base, at a tick before the previous base's tick,
    // is settled: an earlier compaction checked it while its ops were still there, and no op can
    // be logged at its tick any more. Settled checkpoints never change, so only the newest one's
    // period matters here. A checkpoint at the previous base's own tick is not settled, because
    // more ops may have been logged at that tick since, so it is checked again with the rest.
    let mut periods = BTreeSet::new();
    let newest_settled: Option<i64> = conn
        .query_row(
            "SELECT c.created_at FROM checkpoints c \
             JOIN checkpoint_worlds w ON w.checkpoint_id = c.id \
             WHERE c.branch = ?1 AND c.id < ?2 AND c.tick < ?3 ORDER BY c.id DESC LIMIT 1",
            params![branch, previous_base, previous_tick],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(created_at) = newest_settled {
        periods.insert(created_at.div_euclid(period));
    }

    let unsettled: Vec<KeptCheckpoint> = {
        let mut stmt = conn.prepare(
            "SELECT c.id, c.tick, c.last_op_id, c.created_at FROM checkpoints c \
             JOIN checkpoint_worlds w ON w.checkpoint_id = c.id \
             WHERE c.branch = ?1 AND c.id < ?2 AND (c.id >= ?3 OR c.tick >= ?4) ORDER BY c.id",
        )?;
        let rows = stmt.query_map(
            params![branch, base.id, previous_base, previous_tick],
            kept_checkpoint,
        )?;
        rows.collect::<Result<_, _>>()?
    };
    let mut dropped = Vec::new();
    for checkpoint in unsettled {
        let period_of = checkpoint.created_at.div_euclid(period);
        let keep = !periods.contains(&period_of) && is_whole(conn, branch, &checkpoint)?;
        if keep {
            periods.insert(period_of);
        } else {
            dropped.push(checkpoint.id);
        }
    }
    let mut worlds_deleted = 0;
    for id in dropped {
        worlds_deleted += conn.execute(
            "DELETE FROM checkpoint_worlds WHERE checkpoint_id = ?1",
            [id],
        )?;
    }

    conn.execute(
        "INSERT INTO history_horizons (branch, base_checkpoint, base_tick, through_op_id) \
         VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT (branch) DO UPDATE SET base_checkpoint = excluded.base_checkpoint, \
         base_tick = excluded.base_tick, through_op_id = excluded.through_op_id",
        params![branch, base.id, base.tick, base.last_op_id],
    )?;
    let ops_deleted = conn.execute(
        "DELETE FROM ops WHERE branch = ?1 AND id <= ?2",
        params![branch, base.last_op_id],
    )?;
    Ok(Compaction {
        ops_deleted: u64::try_from(ops_deleted).unwrap_or(u64::MAX),
        worlds_deleted: u64::try_from(worlds_deleted).unwrap_or(u64::MAX),
    })
}

fn kept_checkpoint(row: &rusqlite::Row<'_>) -> rusqlite::Result<KeptCheckpoint> {
    Ok(KeptCheckpoint {
        id: row.get(0)?,
        tick: row.get(1)?,
        last_op_id: row.get(2)?,
        created_at: row.get(3)?,
    })
}

/// Whether `checkpoint` holds the whole world of its tick: no op of that tick was logged after
/// it. Only such a checkpoint can stand for its tick once the ops around it are deleted.
fn is_whole(conn: &Connection, branch: i64, checkpoint: &KeptCheckpoint) -> Result<bool, DbError> {
    let later: bool = conn.query_row(
        // `+id` keeps SQLite on `(branch, tick, seq)`, which reads one tick; through
        // `(branch, id)` it would read every op logged after the checkpoint.
        "SELECT EXISTS (SELECT 1 FROM ops WHERE branch = ?1 AND tick = ?2 AND +id > ?3)",
        params![branch, checkpoint.tick, checkpoint.last_op_id],
        |row| row.get(0),
    )?;
    Ok(!later)
}

/// Where whole history starts on `branch`, if it was ever compacted.
pub(crate) fn read_horizon(conn: &Connection, branch: i64) -> Result<Option<Horizon>, DbError> {
    let tick: Option<i64> = conn
        .query_row(
            "SELECT base_tick FROM history_horizons WHERE branch = ?1",
            [branch],
            |row| row.get(0),
        )
        .optional()?;
    tick.map(|tick| {
        Ok(Horizon {
            base_tick: from_sql_int(tick, "history_horizons.base_tick")?,
        })
    })
    .transpose()
}
