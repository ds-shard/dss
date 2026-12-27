//! The kept history of the world (RFC-0008 phase 4): a copy of the world each checkpoint saved,
//! and the world rebuilt at any tick from the copy before it and the facts logged since.
//!
//! The world tables only ever hold the newest save. Each checkpoint therefore also writes its
//! world to `checkpoint_worlds` as one JSON document, in the same transaction. To rebuild the
//! world at the end of tick *t* ([`WorldDb::load_at_tick`]), the newest checkpoint at or before
//! *t* that keeps a copy is loaded, and every fact logged after it up to and including tick *t*
//! is applied on top (by the caller, which owns the world type).
//!
//! # Storage format
//!
//! `checkpoint_worlds.payload` is a [`WorldSnapshot`] as UTF-8 JSON:
//!
//! ```json
//! {"format_version": 1, "next_mobile": 2, "next_item": 1073741825,
//!  "factions": ["Britain"],
//!  "prefabs": [{"name": "Human", "components": [{"type": "Body", "data": {"body": 400}}]}],
//!  "entities": [{"serial": "0x00000001", "mobile": true, "item": false, "prefab": "Human",
//!                "components": [{"type": "Hue", "data": {"hue": 1002}}]}],
//!  "relations": [{"subject": "0x00000001", "relation": "MemberOf", "object": "faction:Britain"}]}
//! ```
//!
//! Components use the snapshot's component encoding and relations the op-log's relation
//! encoding, so the world still has one encoder. The doors that stand shut are packed under
//! `shut_doors` (`crate::shut_doors`).

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uo_ecsr::{PrefabSnapshot, SerialCursors, SnapshotEntity, WorldSnapshot};

use crate::WorldDb;
use crate::branch::{active_branch, branch_holding, existing_branch};
use crate::error::DbError;
use crate::mapping::{decode_components, encode_components, parse_serial};
use crate::oplog::{
    Checkpoint, LoggedFact, LoggedOp, RelationJson, ReplaySource, from_sql_int, read_all_ops,
    read_facts_through, read_head, read_latest_checkpoint, to_sql_int, visit_all_ops,
};
use crate::retention::read_horizon;
use crate::shut_doors::{self, ShutDoorsJson};
use crate::world::check_format_version;

/// Everything needed to rebuild the world as it was at the end of one tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastWorld {
    /// The tick asked for.
    pub tick: u64,
    /// The newest checkpoint at or before `tick` that keeps a copy of its world.
    pub checkpoint: Checkpoint,
    /// The world that checkpoint saved.
    pub snapshot: WorldSnapshot,
    /// Every fact logged after the checkpoint, up to and including tick `tick`, in log order.
    /// Applying them to a world restored from `snapshot` rebuilds the world at `tick`.
    pub facts: Vec<LoggedFact>,
}

/// What re-running every command logged since a chosen tick needs, and where it must end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryReplay {
    /// The newest kept checkpoint at or before the chosen tick, its world, and every command
    /// and fact logged after it.
    pub source: ReplaySource,
    /// The newest checkpoint of the branch.
    pub newest: Checkpoint,
    /// The world the newest checkpoint saved: replaying `source` must rebuild it.
    pub newest_world: WorldSnapshot,
}

/// A stored world copy, as JSON.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorldJson {
    format_version: u32,
    next_mobile: u32,
    next_item: u32,
    next_social: u32,
    factions: Vec<String>,
    prefabs: Vec<PrefabJson>,
    entities: Vec<EntityJson>,
    relations: Vec<RelationJson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shut_doors: Vec<ShutDoorsJson>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PrefabJson {
    name: String,
    components: serde_json::Value,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntityJson {
    serial: String,
    mobile: bool,
    item: bool,
    prefab: Option<String>,
    components: serde_json::Value,
}

impl WorldDb {
    /// The checkpoints of the active branch that keep a copy of their world, oldest first. Each
    /// one is a point the world can be rebuilt from; checkpoints saved before copies were kept
    /// are left out.
    ///
    /// # Errors
    ///
    /// Returns an error if a stored number is out of range or SQLite fails.
    pub fn kept_checkpoints(&self) -> Result<Vec<Checkpoint>, DbError> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.tick, c.last_op_id FROM checkpoints c \
             JOIN checkpoint_worlds w ON w.checkpoint_id = c.id \
             WHERE c.branch = ?1 ORDER BY c.id",
        )?;
        let rows = stmt.query_map([active_branch(&self.conn)?], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        let mut checkpoints = Vec::new();
        for row in rows {
            checkpoints.push(checkpoint_from(row?)?);
        }
        Ok(checkpoints)
    }

    /// Hands every op logged on the active branch at or after tick `tick` to `visit`, in log
    /// order: what a fragment stone reads (RFC-0033 §3.2). The first one is found by its tick,
    /// so a short look back reads only the end of the log, and no op is kept.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidOpLog`] naming the first row that is malformed, or an error if
    /// SQLite fails.
    pub fn visit_ops_since_tick(
        &self,
        tick: u64,
        visit: impl FnMut(LoggedOp),
    ) -> Result<(), DbError> {
        let branch = active_branch(&self.conn)?;
        let first: Option<i64> = self
            .conn
            .prepare_cached(
                "SELECT id FROM ops WHERE branch = ?1 AND tick >= ?2 ORDER BY tick, seq LIMIT 1",
            )?
            .query_row(params![branch, to_sql_int(tick, "tick")?], |row| row.get(0))
            .optional()?;
        match first {
            Some(id) => visit_all_ops(&self.conn, branch, from_sql_int(id - 1, "ops.id")?, visit),
            None => Ok(()),
        }
    }

    /// The world the checkpoint with id `checkpoint_id` saved, or `None` if it keeps no copy.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidSnapshot`] naming the checkpoint if its copy cannot be read
    /// back exactly, and [`DbError::UnsupportedFormatVersion`] for a copy in another format.
    pub fn checkpoint_world(&self, checkpoint_id: u64) -> Result<Option<WorldSnapshot>, DbError> {
        read_checkpoint_world(&self.conn, checkpoint_id)
    }

    /// What rebuilding the world as it was at the end of tick `tick` of the active branch's
    /// history needs: the newest checkpoint at or before it that keeps its world, that world,
    /// and the facts logged after it up to and including tick `tick`.
    ///
    /// A tick before the active branch's fork point is read from the branch it was forked
    /// from, so the history of a branch reaches back through its ancestors.
    ///
    /// Everything is read in one transaction, so it can run beside the shard writing the log.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::OutOfHistory`] if `tick` is after the newest tick recorded or no
    /// checkpoint at or before it keeps its world, and the errors of
    /// [`WorldDb::checkpoint_world`] and [`WorldDb::facts_after`].
    pub fn load_at_tick(&self, tick: u64) -> Result<PastWorld, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let active = active_branch(&tx)?;
        let past = past_world(&tx, active, tick)?;
        tx.commit()?;
        Ok(past)
    }

    /// Like [`WorldDb::load_at_tick`], but reads tick `tick` of branch `branch`'s history,
    /// which need not be the active branch. Nothing is written.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::NoSuchBranch`] for an unknown `branch`, and the errors of
    /// [`WorldDb::load_at_tick`].
    pub fn load_at_tick_on_branch(&self, branch: u64, tick: u64) -> Result<PastWorld, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let branch = existing_branch(&tx, branch)?;
        let past = past_world(&tx, branch, tick)?;
        tx.commit()?;
        Ok(past)
    }

    /// What re-running every command logged on the active branch since tick `tick` needs
    /// (RFC-0008 invariant 2): the newest checkpoint at or before `tick` that keeps its world,
    /// that world, every op after it, and the newest saved world, which replaying those ops
    /// must rebuild (invariant 1). A test shard asks for tick 0, the checkpoint it saved when
    /// it booted on a fresh database, so one replay covers its whole run.
    ///
    /// Only the active branch is read: a replay never crosses a fork. Everything is read in
    /// one transaction, so it can run beside the shard writing the log.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::OutOfHistory`] if no kept checkpoint at or before `tick` is on the
    /// branch, if `tick` was compacted away, or if the log lost tick batches after that
    /// checkpoint (their commands were never logged, so no replay can cross them); and the
    /// errors of [`WorldDb::checkpoint_world`] and [`WorldDb::ops_after`].
    pub fn load_replay_from(&self, tick: u64) -> Result<HistoryReplay, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let branch = active_branch(&tx)?;
        if let Some(horizon) = read_horizon(&tx, branch)?
            && tick < horizon.base_tick
        {
            return Err(DbError::OutOfHistory(format!(
                "tick {tick} was compacted: whole history starts at tick {}",
                horizon.base_tick
            )));
        }
        let checkpoint = kept_checkpoint_at_or_before(&tx, branch, tick)?
            .ok_or_else(|| no_kept_checkpoint(&tx, branch, tick))?;
        reject_gap_after(&tx, branch, checkpoint)?;
        let lost_world = |id: u64| DbError::InvalidOpLog(format!("checkpoint {id} lost its world"));
        let snapshot =
            read_checkpoint_world(&tx, checkpoint.id)?.ok_or_else(|| lost_world(checkpoint.id))?;
        let ops = read_all_ops(&tx, branch, checkpoint.last_op_id)?;
        let newest = read_latest_checkpoint(&tx, branch)?.unwrap_or(checkpoint);
        let newest_world =
            read_checkpoint_world(&tx, newest.id)?.ok_or_else(|| lost_world(newest.id))?;
        tx.commit()?;
        Ok(HistoryReplay {
            source: ReplaySource {
                checkpoint,
                snapshot,
                ops,
            },
            newest,
            newest_world,
        })
    }
}

/// The world at the end of tick `tick` of `from`'s history.
fn past_world(tx: &Connection, from: i64, tick: u64) -> Result<PastWorld, DbError> {
    let head = read_head(tx, from)?;
    if tick > head.tick {
        return Err(DbError::OutOfHistory(format!(
            "tick {tick} is after the newest tick {} recorded",
            head.tick
        )));
    }
    let branch = branch_holding(tx, from, tick)?;
    if let Some(horizon) = read_horizon(tx, branch)?
        && tick < horizon.base_tick
    {
        return compacted_world(tx, branch, tick, horizon.base_tick);
    }
    reject_lost_tick(tx, branch, tick)?;
    let checkpoint = kept_checkpoint_at_or_before(tx, branch, tick)?
        .ok_or_else(|| no_kept_checkpoint(tx, branch, tick))?;
    let snapshot = read_checkpoint_world(tx, checkpoint.id)?.ok_or_else(|| {
        DbError::InvalidOpLog(format!("checkpoint {} lost its world", checkpoint.id))
    })?;
    let facts = read_facts_through(tx, branch, checkpoint.last_op_id, Some(tick))?;
    Ok(PastWorld {
        tick,
        checkpoint,
        snapshot,
        facts,
    })
}

/// The world at tick `tick` of `branch`, before its history horizon at `base_tick`: only a
/// kept checkpoint of exactly that tick holds it, because the ops around it were deleted.
/// Compaction keeps only checkpoints no op of their tick was logged after.
fn compacted_world(
    conn: &Connection,
    branch: i64,
    tick: u64,
    base_tick: u64,
) -> Result<PastWorld, DbError> {
    let sql_tick = to_sql_int(tick, "tick")?;
    let kept = |sql: &str| -> Result<Option<(i64, i64, i64)>, DbError> {
        Ok(conn
            .query_row(sql, params![branch, sql_tick], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?)
    };
    let select = "SELECT c.id, c.tick, c.last_op_id FROM checkpoints c \
                  JOIN checkpoint_worlds w ON w.checkpoint_id = c.id WHERE c.branch = ?1 AND ";
    if let Some(row) = kept(&format!("{select} c.tick = ?2 ORDER BY c.id DESC LIMIT 1"))? {
        let checkpoint = checkpoint_from(row)?;
        let snapshot = read_checkpoint_world(conn, checkpoint.id)?.ok_or_else(|| {
            DbError::InvalidOpLog(format!("checkpoint {} lost its world", checkpoint.id))
        })?;
        return Ok(PastWorld {
            tick,
            checkpoint,
            snapshot,
            facts: Vec::new(),
        });
    }
    let before = kept(&format!("{select} c.tick < ?2 ORDER BY c.id DESC LIMIT 1"))?;
    let after = kept(&format!("{select} c.tick > ?2 ORDER BY c.id LIMIT 1"))?;
    let nearest = match (before, after) {
        (Some(before), Some(after)) => {
            format!("the nearest are ticks {} and {}", before.1, after.1)
        }
        (Some(only), None) | (None, Some(only)) => format!("the nearest is tick {}", only.1),
        (None, None) => "none is kept".to_string(),
    };
    Err(DbError::OutOfHistory(format!(
        "tick {tick} was compacted: before tick {base_tick} only some checkpoints keep their \
         world, and {nearest}"
    )))
}

/// Stores the copy of the world a checkpoint saved. The caller owns the transaction and has
/// already checked the format version.
pub(crate) fn write_checkpoint_world(
    conn: &Connection,
    checkpoint_id: u64,
    snapshot: &WorldSnapshot,
) -> Result<(), DbError> {
    let payload = serde_json::to_vec(&encode_world(snapshot)?)?;
    conn.execute(
        "INSERT INTO checkpoint_worlds (checkpoint_id, payload) VALUES (?1, ?2)",
        params![to_sql_int(checkpoint_id, "checkpoint id")?, payload],
    )?;
    Ok(())
}

pub(crate) fn read_checkpoint_world(
    conn: &Connection,
    checkpoint_id: u64,
) -> Result<Option<WorldSnapshot>, DbError> {
    let payload: Option<Vec<u8>> = conn
        .query_row(
            "SELECT payload FROM checkpoint_worlds WHERE checkpoint_id = ?1",
            [to_sql_int(checkpoint_id, "checkpoint id")?],
            |row| row.get(0),
        )
        .optional()?;
    payload
        .map(|payload| decode_world(&payload, &format!("world of checkpoint {checkpoint_id}")))
        .transpose()
}

fn kept_checkpoint_at_or_before(
    conn: &Connection,
    branch: i64,
    tick: u64,
) -> Result<Option<Checkpoint>, DbError> {
    conn.query_row(
        "SELECT c.id, c.tick, c.last_op_id FROM checkpoints c \
         JOIN checkpoint_worlds w ON w.checkpoint_id = c.id \
         WHERE c.branch = ?1 AND c.tick <= ?2 ORDER BY c.id DESC LIMIT 1",
        params![branch, to_sql_int(tick, "tick")?],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()?
    .map(checkpoint_from)
    .transpose()
}

/// Rejects a tick whose facts were never logged: one in the gap before a checkpoint saved
/// after lost tick batches ([`WorldDb::save_checkpoint_after_lost_ticks`]).
fn reject_lost_tick(conn: &Connection, branch: i64, tick: u64) -> Result<(), DbError> {
    let gap: Option<(i64, i64)> = conn
        .query_row(
            "SELECT g.first_lost_tick, c.tick FROM history_gaps g \
             JOIN checkpoints c ON c.id = g.checkpoint_id \
             WHERE c.branch = ?1 AND g.first_lost_tick <= ?2 AND c.tick > ?2 \
             ORDER BY c.id LIMIT 1",
            params![branch, to_sql_int(tick, "tick")?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match gap {
        Some((first, checkpoint_tick)) => Err(DbError::OutOfHistory(format!(
            "tick {tick} was not logged: the log lost ticks {first} to {} and resumed at the \
             checkpoint at tick {checkpoint_tick}",
            checkpoint_tick - 1
        ))),
        None => Ok(()),
    }
}

/// Rejects a replay from `from` when the log of `branch` lost tick batches after it: a
/// checkpoint saved after lost ticks ([`WorldDb::save_checkpoint_after_lost_ticks`]) marks
/// commands that were never logged.
fn reject_gap_after(conn: &Connection, branch: i64, from: Checkpoint) -> Result<(), DbError> {
    let gap: Option<(i64, i64)> = conn
        .query_row(
            "SELECT g.first_lost_tick, c.tick FROM history_gaps g \
             JOIN checkpoints c ON c.id = g.checkpoint_id \
             WHERE c.branch = ?1 AND c.id > ?2 ORDER BY c.id LIMIT 1",
            params![branch, to_sql_int(from.id, "checkpoint id")?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match gap {
        Some((first, resumed)) => Err(DbError::OutOfHistory(format!(
            "the log lost ticks {first} to {} after the checkpoint at tick {}, so no replay \
             from it can cross them",
            resumed - 1,
            from.tick
        ))),
        None => Ok(()),
    }
}

/// Says why no checkpoint at or before `tick` can be rebuilt from.
fn no_kept_checkpoint(conn: &Connection, branch: i64, tick: u64) -> DbError {
    let oldest: Result<Option<i64>, _> = conn
        .query_row(
            "SELECT c.tick FROM checkpoints c \
             JOIN checkpoint_worlds w ON w.checkpoint_id = c.id \
             WHERE c.branch = ?1 ORDER BY c.id LIMIT 1",
            [branch],
            |row| row.get(0),
        )
        .optional();
    match oldest {
        Ok(Some(oldest)) => DbError::OutOfHistory(format!(
            "tick {tick} is before tick {oldest}, the oldest checkpoint that keeps its world"
        )),
        Ok(None) => DbError::OutOfHistory(
            "no checkpoint keeps its world yet; the shard saves one when it boots".to_string(),
        ),
        Err(err) => err.into(),
    }
}

fn checkpoint_from((id, tick, last_op_id): (i64, i64, i64)) -> Result<Checkpoint, DbError> {
    Ok(Checkpoint {
        id: from_sql_int(id, "checkpoints.id")?,
        tick: from_sql_int(tick, "checkpoints.tick")?,
        last_op_id: from_sql_int(last_op_id, "checkpoints.last_op_id")?,
    })
}

fn encode_world(snapshot: &WorldSnapshot) -> Result<WorldJson, DbError> {
    let mut prefabs = Vec::with_capacity(snapshot.prefabs.len());
    for prefab in &snapshot.prefabs {
        let context = format!("prefab {:?}", prefab.name);
        prefabs.push(PrefabJson {
            name: prefab.name.clone(),
            components: serde_json::from_str(&encode_components(&prefab.components, &context)?)?,
        });
    }
    let (shut_doors, packed) = shut_doors::pack(snapshot)?;
    let mut entities = Vec::with_capacity(snapshot.entities.len() - packed.len());
    let loose = |serial| !packed.contains(serial);
    for entity in snapshot.entities.iter().filter(|it| loose(&it.serial)) {
        let context = format!("entity {}", entity.serial);
        entities.push(EntityJson {
            serial: entity.serial.to_string(),
            mobile: entity.mobile,
            item: entity.item,
            prefab: entity.prefab.clone(),
            components: serde_json::from_str(&encode_components(&entity.components, &context)?)?,
        });
    }
    let mut relations = Vec::with_capacity(snapshot.relations.len() - packed.len());
    for relation in snapshot.relations.iter().filter(|it| loose(&it.subject)) {
        relations.push(RelationJson::of(relation)?);
    }
    Ok(WorldJson {
        format_version: snapshot.format_version,
        next_mobile: snapshot.cursors.next_mobile,
        next_item: snapshot.cursors.next_item,
        next_social: snapshot.cursors.next_social,
        factions: snapshot.factions.clone(),
        prefabs,
        entities,
        relations,
        shut_doors,
    })
}

/// Rebuilds a stored world copy; `context` names it in error messages.
fn decode_world(payload: &[u8], context: &str) -> Result<WorldSnapshot, DbError> {
    if payload.trim_ascii_start().first() != Some(&b'{') {
        return Err(DbError::invalid(
            context,
            "malformed JSON (expected an object)",
        ));
    }
    let json: WorldJson = serde_json::from_slice(payload)
        .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
    check_format_version(json.format_version)?;
    let mut prefabs = Vec::with_capacity(json.prefabs.len());
    for prefab in json.prefabs {
        let where_ = format!("{context}, prefab {:?}", prefab.name);
        prefabs.push(PrefabSnapshot {
            components: decode_components(&prefab.components.to_string(), &where_)?,
            name: prefab.name,
        });
    }
    let mut entities = Vec::with_capacity(json.entities.len());
    for entity in json.entities {
        let serial = parse_serial(&entity.serial, context)?;
        let where_ = format!("{context}, entity {serial}");
        entities.push(SnapshotEntity {
            serial,
            mobile: entity.mobile,
            item: entity.item,
            prefab: entity.prefab,
            components: decode_components(&entity.components.to_string(), &where_)?,
        });
    }
    let mut relations = json
        .relations
        .into_iter()
        .map(|relation| relation.into_relation(true, context))
        .collect::<Result<_, _>>()?;
    shut_doors::unpack(json.shut_doors, &mut entities, &mut relations, context)?;
    Ok(WorldSnapshot {
        format_version: json.format_version,
        prefabs,
        factions: json.factions,
        entities,
        relations,
        cursors: SerialCursors {
            next_mobile: json.next_mobile,
            next_item: json.next_item,
            next_social: json.next_social,
        },
    })
}
