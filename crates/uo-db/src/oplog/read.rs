//! Reads rows of the `ops` table back as commands and facts, in log order.

use rusqlite::{Connection, params};

use super::facts::decode_fact;
use super::{
    FIRST_COMMAND_KIND, LoggedCommand, LoggedFact, LoggedOp, OpContext, decode_command,
    from_sql_int, to_sql_int,
};
use crate::error::DbError;

/// Every fact of `branch` after the op with id `op_id`, in log order.
pub(super) fn read_facts_after(
    conn: &Connection,
    branch: i64,
    op_id: u64,
) -> Result<Vec<LoggedFact>, DbError> {
    read_facts_through(conn, branch, op_id, None)
}

/// Every fact of `branch` after the op with id `op_id`, in log order, up to and including the
/// facts of tick `through_tick` when one is given.
pub(crate) fn read_facts_through(
    conn: &Connection,
    branch: i64,
    op_id: u64,
    through_tick: Option<u64>,
) -> Result<Vec<LoggedFact>, DbError> {
    Ok(
        read_ops(conn, branch, op_id, OpFilter::Facts, through_tick)?
            .into_iter()
            .filter_map(|op| match op {
                LoggedOp::Fact(fact) => Some(fact),
                LoggedOp::Command(_) => None,
            })
            .collect(),
    )
}

/// Every command and fact of `branch` after the op with id `op_id`, in log order.
pub(crate) fn read_all_ops(
    conn: &Connection,
    branch: i64,
    op_id: u64,
) -> Result<Vec<LoggedOp>, DbError> {
    read_ops(conn, branch, op_id, OpFilter::All, None)
}

/// Which `ops` rows [`read_ops`] returns.
#[derive(Debug, Clone, Copy)]
pub(super) enum OpFilter {
    Facts,
    Commands,
    All,
}

impl OpFilter {
    /// The inclusive range of `ops.kind` codes the filter keeps.
    const fn kinds(self) -> (i64, i64) {
        match self {
            Self::Facts => (i64::MIN, FIRST_COMMAND_KIND - 1),
            Self::Commands => (FIRST_COMMAND_KIND, i64::MAX),
            Self::All => (i64::MIN, i64::MAX),
        }
    }
}

/// Every row of `branch` after the op with id `op_id` that `filter` keeps, decoded, in log
/// order. With `through_tick`, rows of later ticks are left out.
pub(super) fn read_ops(
    conn: &Connection,
    branch: i64,
    op_id: u64,
    filter: OpFilter,
    through_tick: Option<u64>,
) -> Result<Vec<LoggedOp>, DbError> {
    let mut ops = Vec::new();
    visit_ops(conn, branch, op_id, filter, through_tick, |op| ops.push(op))?;
    Ok(ops)
}

/// Hands every row of `branch` after the op with id `op_id` to `visit`, decoded, in log order,
/// without keeping them.
pub(crate) fn visit_all_ops(
    conn: &Connection,
    branch: i64,
    op_id: u64,
    visit: impl FnMut(LoggedOp),
) -> Result<(), DbError> {
    visit_ops(conn, branch, op_id, OpFilter::All, None, visit)
}

/// [`read_ops`], one op at a time.
fn visit_ops(
    conn: &Connection,
    branch: i64,
    op_id: u64,
    filter: OpFilter,
    through_tick: Option<u64>,
    mut visit: impl FnMut(LoggedOp),
) -> Result<(), DbError> {
    let (min_kind, max_kind) = filter.kinds();
    let max_tick = through_tick.map_or(Ok(i64::MAX), |tick| to_sql_int(tick, "tick"))?;
    let mut stmt = conn.prepare(
        "SELECT id, tick, seq, kind, payload, cause FROM ops \
         WHERE branch = ?1 AND id > ?2 AND kind BETWEEN ?3 AND ?4 AND tick <= ?5 ORDER BY id",
    )?;
    let mut rows = stmt.query(params![
        branch,
        to_sql_int(op_id, "op id")?,
        min_kind,
        max_kind,
        max_tick
    ])?;
    while let Some(row) = rows.next()? {
        let raw_id: i64 = row.get(0)?;
        let context = OpContext(raw_id);
        let id = from_sql_int(raw_id, "ops.id")?;
        let (tick, seq) = read_position(row, context)?;
        let kind: i64 = row.get(3)?;
        let payload: Vec<u8> = row.get(4)?;
        visit(if kind >= FIRST_COMMAND_KIND {
            LoggedOp::Command(LoggedCommand {
                id,
                tick,
                seq,
                record: decode_command(kind, &payload, context)?,
            })
        } else {
            let cause: Option<i64> = row.get(5)?;
            LoggedOp::Fact(LoggedFact {
                id,
                tick,
                seq,
                cause: cause.map(|c| from_sql_int(c, "ops.cause")).transpose()?,
                fact: decode_fact(kind, &payload, context)?,
            })
        });
    }
    Ok(())
}

/// Reads the `tick` (column 1) and `seq` (column 2) of an `ops` row.
fn read_position(row: &rusqlite::Row<'_>, context: OpContext) -> Result<(u64, u32), DbError> {
    let tick: i64 = row.get(1)?;
    let seq: i64 = row.get(2)?;
    Ok((
        from_sql_int(tick, "ops.tick")?,
        u32::try_from(seq)
            .map_err(|_| context.error(format_args!("seq {seq} is outside the u32 range")))?,
    ))
}
