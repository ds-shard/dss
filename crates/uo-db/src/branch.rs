//! Timeline branches (RFC-0008 phase 4b): rewinding the shard forks the history instead of
//! erasing it.
//!
//! Branch 0 is the main timeline. [`WorldDb::fork_at`] starts a new branch at the end of an
//! earlier tick: the new branch keeps its parent's ops up to that tick, starts with a checkpoint
//! of the world at that tick, and becomes the branch the shard writes to. Nothing logged after
//! the fork point is deleted, so [`WorldDb::switch_branch`] can go back to any branch later.
//!
//! The ops and checkpoints of every branch live in the same tables, told apart by their
//! `branch` column. `timeline` holds the one branch reads and writes use, so a process that
//! opens the database later sees the branch the shard was last moved to.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use uo_ecsr::WorldSnapshot;

use crate::WorldDb;
use crate::error::DbError;
use crate::history::read_checkpoint_world;
use crate::oplog::{
    from_sql_int, insert_checkpoint, read_head, read_latest_checkpoint, to_sql_int,
};
use crate::world::{check_format_version, write_world};

/// Where a branch left its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fork {
    /// The branch it was forked from.
    pub parent: u64,
    /// The newest op of the parent it keeps: the last op of `tick` on the parent's history.
    pub op_id: u64,
    /// The tick it was forked at. The branch holds the world as it was at the end of this tick
    /// on its parent, and everything after that is its own.
    pub tick: u64,
}

/// One timeline branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Branch {
    /// Its id. Branch 0 is the main timeline.
    pub id: u64,
    /// Where it left its parent, or `None` for the main timeline.
    pub fork: Option<Fork>,
    /// The newest tick recorded on it.
    pub head_tick: u64,
    /// Whether it is the branch the shard reads and writes.
    pub active: bool,
}

impl WorldDb {
    /// The id of the branch the shard reads and writes.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Schema`] if the timeline row is missing, and an error if SQLite
    /// fails.
    pub fn active_branch(&self) -> Result<u64, DbError> {
        from_sql_int(active_branch(&self.conn)?, "timeline.branch")
    }

    /// Every branch, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error if a stored number is out of range or SQLite fails.
    pub fn branches(&self) -> Result<Vec<Branch>, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let active = active_branch(&tx)?;
        let mut stmt =
            tx.prepare("SELECT id, parent, fork_op_id, fork_tick FROM branches ORDER BY id")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        let mut branches = Vec::new();
        for row in rows {
            let (id, parent, op_id, tick): (i64, Option<i64>, Option<i64>, Option<i64>) = row?;
            branches.push(Branch {
                id: from_sql_int(id, "branches.id")?,
                fork: fork_from(parent, op_id, tick)?,
                head_tick: read_head(&tx, id)?.tick,
                active: id == active,
            });
        }
        drop(stmt);
        tx.commit()?;
        Ok(branches)
    }

    /// Forks a new branch at the end of tick `tick` of the active branch's history and makes it
    /// the active branch. `snapshot` must be the world as it was at the end of that tick, as
    /// rebuilt from [`WorldDb::load_at_tick`]; it becomes the new branch's first checkpoint and
    /// the saved world.
    ///
    /// The new branch's parent is the branch that holds `tick`: the active branch, or the
    /// ancestor it was forked from when `tick` is before its fork point. Nothing is deleted.
    /// Everything happens in one transaction.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::OutOfHistory`] if `tick` is after the active branch's newest tick,
    /// the errors of [`WorldDb::save_world`] for a malformed snapshot, and an error if SQLite
    /// fails.
    pub fn fork_at(&mut self, tick: u64, snapshot: &WorldSnapshot) -> Result<Branch, DbError> {
        let active = self.active_branch()?;
        self.fork_branch_at(active, tick, snapshot)
    }

    /// Like [`WorldDb::fork_at`], but forks tick `tick` of branch `from`'s history, which
    /// need not be the active branch; `snapshot` comes from
    /// [`WorldDb::load_at_tick_on_branch`]. The new branch becomes the active branch in the
    /// same transaction, so a failure leaves the active branch and the saved world as they were.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::NoSuchBranch`] for an unknown `from`, and the errors of
    /// [`WorldDb::fork_at`].
    pub fn fork_branch_at(
        &mut self,
        from: u64,
        tick: u64,
        snapshot: &WorldSnapshot,
    ) -> Result<Branch, DbError> {
        check_format_version(snapshot.format_version)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let from = existing_branch(&tx, from)?;
        let head = read_head(&tx, from)?;
        if tick > head.tick {
            return Err(DbError::OutOfHistory(format!(
                "tick {tick} is after the newest tick {} recorded",
                head.tick
            )));
        }
        let parent = branch_holding(&tx, from, tick)?;
        let op_id = last_op_through(&tx, parent, tick)?;
        tx.execute(
            "INSERT INTO branches (parent, fork_op_id, fork_tick, created_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                parent,
                to_sql_int(op_id, "op id")?,
                to_sql_int(tick, "tick")?,
                crate::now_unix()
            ],
        )?;
        let id = tx.last_insert_rowid();
        set_active_branch(&tx, id)?;
        write_world(&tx, snapshot)?;
        insert_checkpoint(&tx, id, snapshot, tick, op_id)?;
        tx.commit()?;
        Ok(Branch {
            id: from_sql_int(id, "branches.id")?,
            fork: Some(Fork {
                parent: from_sql_int(parent, "branches.parent")?,
                op_id,
                tick,
            }),
            head_tick: tick,
            active: true,
        })
    }

    /// Makes branch `id` the active branch: the saved world becomes the world of its newest
    /// checkpoint, and recovery and new ops continue it. Switching to the active branch
    /// changes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::NoSuchBranch`] for an unknown id, [`DbError::OutOfHistory`] if the
    /// branch's newest checkpoint keeps no copy of its world (only checkpoints saved before
    /// copies were kept, RFC-0008 phase 4a), and an error if its copy cannot be read or SQLite
    /// fails.
    pub fn switch_branch(&mut self, id: u64) -> Result<(), DbError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let branch = existing_branch(&tx, id)?;
        if active_branch(&tx)? == branch {
            return Ok(());
        }
        let checkpoint = read_latest_checkpoint(&tx, branch)?.ok_or_else(|| {
            DbError::OutOfHistory(format!("branch {id} has no checkpoint to continue from"))
        })?;
        let snapshot = read_checkpoint_world(&tx, checkpoint.id)?.ok_or_else(|| {
            DbError::OutOfHistory(format!(
                "branch {id}'s newest checkpoint {} keeps no copy of its world",
                checkpoint.id
            ))
        })?;
        write_world(&tx, &snapshot)?;
        set_active_branch(&tx, branch)?;
        tx.commit()?;
        Ok(())
    }
}

/// Cycles a branch can number before its keys in `cycle_places` would run into the next one's.
const CYCLES_PER_BRANCH: u64 = 1 << 40;

/// The key in `cycle_places` of cycle `cycle_id`, opened on `branch`: two branches of one history
/// number their cycles alike. On the main timeline it is the number itself.
pub(crate) fn cycle_key(branch: u64, cycle_id: u64) -> Result<i64, DbError> {
    let key = branch.checked_mul(CYCLES_PER_BRANCH);
    let key = key.filter(|_| cycle_id < CYCLES_PER_BRANCH);
    let key = key.and_then(|key| i64::try_from(key + cycle_id).ok());
    key.ok_or_else(|| {
        DbError::Schema(format!(
            "cycle {cycle_id} of branch {branch} is out of range"
        ))
    })
}

/// The one of `branches` that ran tick `tick` of the history of `branch`: a branch holds its
/// parent's up to the tick it was forked at.
pub(crate) fn branch_of(branches: &[Branch], branch: u64, tick: u64) -> u64 {
    let fork = |id| branches.iter().find(|it| it.id == id)?.fork;
    let parents = std::iter::successors(Some(branch), |&id| {
        fork(id).filter(|it| tick <= it.tick).map(|it| it.parent)
    });
    parents.last().unwrap_or(branch)
}

/// The branch reads and writes use, from the `timeline` row.
pub(crate) fn active_branch(conn: &Connection) -> Result<i64, DbError> {
    conn.query_row("SELECT branch FROM timeline WHERE id = 1", [], |row| {
        row.get(0)
    })
    .optional()?
    .ok_or_else(|| DbError::Schema("the timeline row is missing".to_string()))
}

/// `id` as a SQL value, once a branch with that id is known to exist.
pub(crate) fn existing_branch(conn: &Connection, id: u64) -> Result<i64, DbError> {
    let branch = to_sql_int(id, "branch id")?;
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM branches WHERE id = ?1)",
        [branch],
        |row| row.get(0),
    )?;
    if exists {
        Ok(branch)
    } else {
        Err(DbError::NoSuchBranch(id))
    }
}

fn set_active_branch(conn: &Connection, branch: i64) -> Result<(), DbError> {
    conn.execute("UPDATE timeline SET branch = ?1 WHERE id = 1", [branch])?;
    Ok(())
}

/// The branch whose own ops and checkpoints hold tick `tick` of `branch`'s history: `branch`
/// itself, or the nearest ancestor when `tick` is before a fork point.
pub(crate) fn branch_holding(conn: &Connection, branch: i64, tick: u64) -> Result<i64, DbError> {
    let mut current = branch;
    while let Some(fork) = read_fork(conn, current)? {
        if tick >= fork.tick {
            break;
        }
        current = to_sql_int(fork.parent, "branch id")?;
    }
    Ok(current)
}

/// The newest op of `branch`'s history at or before tick `tick`: its own newest op of those
/// ticks, or the parent op its fork checkpoint keeps.
fn last_op_through(conn: &Connection, branch: i64, tick: u64) -> Result<u64, DbError> {
    let (op_id, checkpoint_op_id): (i64, i64) = conn.query_row(
        "SELECT \
            (SELECT COALESCE(MAX(id), 0) FROM ops WHERE branch = ?1 AND tick <= ?2), \
            (SELECT COALESCE(MAX(last_op_id), 0) FROM checkpoints \
             WHERE branch = ?1 AND tick <= ?2)",
        params![branch, to_sql_int(tick, "tick")?],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    from_sql_int(op_id.max(checkpoint_op_id), "ops.id")
}

fn read_fork(conn: &Connection, branch: i64) -> Result<Option<Fork>, DbError> {
    let row: Option<(Option<i64>, Option<i64>, Option<i64>)> = conn
        .query_row(
            "SELECT parent, fork_op_id, fork_tick FROM branches WHERE id = ?1",
            [branch],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let (parent, op_id, tick) = row.ok_or_else(|| {
        DbError::InvalidOpLog(format!("branch {branch} is used but not recorded"))
    })?;
    fork_from(parent, op_id, tick)
}

fn fork_from(
    parent: Option<i64>,
    op_id: Option<i64>,
    tick: Option<i64>,
) -> Result<Option<Fork>, DbError> {
    match (parent, op_id, tick) {
        (Some(parent), Some(op_id), Some(tick)) => Ok(Some(Fork {
            parent: from_sql_int(parent, "branches.parent")?,
            op_id: from_sql_int(op_id, "branches.fork_op_id")?,
            tick: from_sql_int(tick, "branches.fork_tick")?,
        })),
        (None, None, None) => Ok(None),
        _ => Err(DbError::InvalidOpLog(
            "a branch records only part of its fork point".to_string(),
        )),
    }
}
