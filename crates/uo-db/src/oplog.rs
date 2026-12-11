//! The op-log (RFC-0008): tick-stamped facts and the checkpoints they are replayed from.
//!
//! Every [`Fact`] an `EcsrWorld` emits is appended to the `ops` table, one transaction per tick
//! batch. A checkpoint is the saved world (the relational tables) plus the id of the newest
//! fact it already contains, so recovery is "load the newest checkpoint, then apply every fact
//! after it" ([`WorldDb::load_recovery`]).
//!
//! # Storage format
//!
//! * `ops.kind` says which [`Fact`] variant a row holds ([`OpKind`]); `ops.payload` is that
//!   fact's JSON document as UTF-8 bytes. Component values reuse the snapshot's component
//!   encoding (`crate::mapping`), so the world has one encoder.
//! * Only branch `0` is written today. `ops.cause` stays `NULL` until commands are logged
//!   (RFC-0008 phase 3).
//! * `ops` is append-only: triggers reject every `UPDATE` and `DELETE`.

use std::fmt;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uo_ecsr::{ComponentKind, Fact, RelationKind, RelationTarget, SnapshotRelation, WorldSnapshot};

use crate::WorldDb;
use crate::error::DbError;
use crate::mapping::{decode_component, encode_component, parse_serial};
use crate::world::{check_format_version, read_world, write_world};

/// The only timeline branch written before rewind exists (RFC-0008 phase 4).
const MAIN_BRANCH: i64 = 0;

/// One fact read back from the op-log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedFact {
    /// Position in the log. Ids only grow and are never reused.
    pub id: u64,
    /// Simulation tick the fact happened in.
    pub tick: u64,
    /// Order of the fact within its tick, from `0`.
    pub seq: u32,
    /// The state change itself.
    pub fact: Fact,
}

/// A saved world and the point of the op-log it reflects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    /// Position in the checkpoint history. Ids only grow.
    pub id: u64,
    /// Simulation tick the world was saved at.
    pub tick: u64,
    /// Newest fact already contained in the saved world; `0` when it contains none.
    pub last_op_id: u64,
}

/// Everything needed to rebuild the world as it was when the last tick batch was logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// The newest checkpoint.
    pub checkpoint: Checkpoint,
    /// The world saved by that checkpoint.
    pub snapshot: WorldSnapshot,
    /// Every fact logged after the checkpoint, in log order. Applying them to a world restored
    /// from `snapshot` rebuilds the newest logged state (RFC-0008 invariant 1).
    pub facts: Vec<LoggedFact>,
}

impl Recovery {
    /// The tick the recovered world is at: the tick of the newest fact, or the checkpoint's
    /// tick when no fact followed it.
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.facts
            .last()
            .map_or(self.checkpoint.tick, |logged| logged.tick)
    }
}

/// How far the log has got: the newest fact id and the newest tick that any fact or
/// checkpoint was recorded at.
#[derive(Debug, Clone, Copy, Default)]
struct LogHead {
    last_op_id: u64,
    tick: u64,
}

/// The stored code of each [`Fact`] variant in `ops.kind`.
///
/// Codes are part of the on-disk format: never renumber one. Command records (phase 3) will
/// use codes from 100 upwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpKind {
    Spawn = 1,
    Despawn = 2,
    SetComponent = 3,
    RemoveComponent = 4,
    AddRelation = 5,
    RemoveRelation = 6,
    DefineFaction = 7,
}

impl OpKind {
    const fn of(fact: &Fact) -> Self {
        match fact {
            Fact::Spawn { .. } => Self::Spawn,
            Fact::Despawn { .. } => Self::Despawn,
            Fact::SetComponent { .. } => Self::SetComponent,
            Fact::RemoveComponent { .. } => Self::RemoveComponent,
            Fact::AddRelation(_) => Self::AddRelation,
            Fact::RemoveRelation(_) => Self::RemoveRelation,
            Fact::DefineFaction { .. } => Self::DefineFaction,
        }
    }

    const fn code(self) -> i64 {
        self as i64
    }

    const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            1 => Self::Spawn,
            2 => Self::Despawn,
            3 => Self::SetComponent,
            4 => Self::RemoveComponent,
            5 => Self::AddRelation,
            6 => Self::RemoveRelation,
            7 => Self::DefineFaction,
            _ => return None,
        })
    }
}

/// `{"serial": "0x00000001", "mobile": true, "prefab": "Human"}` (`prefab` may be `null`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnJson {
    serial: String,
    mobile: bool,
    prefab: Option<String>,
}

/// `{"serial": "0x40000001"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SerialJson {
    serial: String,
}

/// `{"serial": "0x00000001", "type": "Hue", "data": {"hue": 1002}}`; `data` is the
/// component's snapshot encoding.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetComponentJson {
    serial: String,
    #[serde(rename = "type")]
    type_name: String,
    data: serde_json::Value,
}

/// `{"serial": "0x00000001", "type": "Hue"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveComponentJson {
    serial: String,
    #[serde(rename = "type")]
    type_name: String,
}

/// `{"subject": "0x40000002", "relation": "ContainedIn", "object": "serial:0x40000001"}`, with
/// the same relation names and object keys as the `relations` table.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RelationJson {
    subject: String,
    relation: String,
    object: String,
}

/// `{"name": "Britain"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FactionJson {
    name: String,
}

impl WorldDb {
    /// Appends the facts of one tick to the op-log, all or nothing, and returns the id of the
    /// last one (`None`, without touching the database, when `facts` is empty).
    ///
    /// Facts are numbered `seq = 0, 1, ...` in the order given. A second batch for the same
    /// tick continues that numbering.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidOpLog`] if `tick` is older than a fact or checkpoint already
    /// recorded (the log only moves forward), or does not fit SQLite's integer range, and
    /// [`DbError::Sqlite`] if the write fails.
    pub fn append_facts(&mut self, tick: u64, facts: &[Fact]) -> Result<Option<u64>, DbError> {
        if facts.is_empty() {
            return Ok(None);
        }
        let stored_tick = to_sql_int(tick, "tick")?;
        let mut rows = Vec::with_capacity(facts.len());
        for fact in facts {
            rows.push((OpKind::of(fact).code(), encode_fact(fact)?));
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        reject_tick_before_head(&tx, tick)?;
        let first_seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq) + 1, 0) FROM ops WHERE branch = ?1 AND tick = ?2",
            params![MAIN_BRANCH, stored_tick],
            |row| row.get(0),
        )?;
        let mut last_id = 0;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO ops (branch, tick, seq, kind, cause, payload) \
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
            )?;
            for (seq, (kind, payload)) in (first_seq..).zip(&rows) {
                stmt.execute(params![MAIN_BRANCH, stored_tick, seq, kind, payload])?;
                last_id = tx.last_insert_rowid();
            }
        }
        tx.commit()?;
        Ok(Some(from_sql_int(last_id, "ops.id")?))
    }

    /// Saves `snapshot` as a checkpoint at `tick`, all or nothing.
    ///
    /// The stored world is replaced as by [`WorldDb::save_world`], and the checkpoint records
    /// the newest logged fact as already contained in it. Append every fact the snapshot
    /// reflects with [`WorldDb::append_facts`] first: a fact appended later is replayed on top
    /// of this checkpoint during recovery.
    ///
    /// # Errors
    ///
    /// Everything [`WorldDb::save_world`] rejects, and [`DbError::InvalidOpLog`] if `tick` is
    /// older than a fact or checkpoint already recorded.
    pub fn save_checkpoint(
        &mut self,
        snapshot: &WorldSnapshot,
        tick: u64,
    ) -> Result<Checkpoint, DbError> {
        check_format_version(snapshot.format_version)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let head = reject_tick_before_head(&tx, tick)?;
        write_world(&tx, snapshot)?;
        let checkpoint = insert_checkpoint(&tx, tick, head.last_op_id)?;
        tx.commit()?;
        Ok(checkpoint)
    }

    /// The newest checkpoint, or `None` if no world was ever saved.
    ///
    /// # Errors
    ///
    /// Returns an error if a stored number is out of range or SQLite fails.
    pub fn latest_checkpoint(&self) -> Result<Option<Checkpoint>, DbError> {
        read_latest_checkpoint(&self.conn)
    }

    /// Every fact logged after the fact with id `op_id`, in log order. `facts_after(0)` is the
    /// whole log.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidOpLog`] naming the first row that is malformed (an unknown
    /// kind, a payload this build cannot decode, numbers out of range).
    pub fn facts_after(&self, op_id: u64) -> Result<Vec<LoggedFact>, DbError> {
        read_facts_after(&self.conn, op_id)
    }

    /// The newest checkpoint with its world and the facts logged after it, or `None` for a
    /// database that has neither.
    ///
    /// Everything is read in one transaction, so a tick batch committing concurrently is
    /// either fully included or not at all.
    ///
    /// # Errors
    ///
    /// Everything [`WorldDb::load_world`] and [`WorldDb::facts_after`] report, and
    /// [`DbError::InvalidOpLog`] if facts are logged but no checkpoint was ever saved, or a
    /// world is stored without a checkpoint.
    pub fn load_recovery(&self) -> Result<Option<Recovery>, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let snapshot = read_world(&tx)?;
        let checkpoint = read_latest_checkpoint(&tx)?;
        let recovery = match (snapshot, checkpoint) {
            (None, None) => {
                let head = read_head(&tx)?;
                if head.last_op_id != 0 {
                    return Err(DbError::InvalidOpLog(
                        "facts are logged but no checkpoint was ever saved".to_string(),
                    ));
                }
                None
            }
            (Some(snapshot), Some(checkpoint)) => {
                let facts = read_facts_after(&tx, checkpoint.last_op_id)?;
                Some(Recovery {
                    checkpoint,
                    snapshot,
                    facts,
                })
            }
            (Some(_), None) => {
                return Err(DbError::InvalidOpLog(
                    "a world is saved but no checkpoint records it".to_string(),
                ));
            }
            (None, Some(checkpoint)) => {
                return Err(DbError::InvalidOpLog(format!(
                    "checkpoint {} has no saved world",
                    checkpoint.id
                )));
            }
        };
        tx.commit()?;
        Ok(recovery)
    }
}

/// Records the checkpoint written by [`WorldDb::save_world`], at the tick the log has reached.
pub(crate) fn checkpoint_at_head(conn: &Connection) -> Result<Checkpoint, DbError> {
    let head = read_head(conn)?;
    insert_checkpoint(conn, head.tick, head.last_op_id)
}

fn insert_checkpoint(conn: &Connection, tick: u64, last_op_id: u64) -> Result<Checkpoint, DbError> {
    conn.execute(
        "INSERT INTO checkpoints (branch, tick, last_op_id, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            MAIN_BRANCH,
            to_sql_int(tick, "tick")?,
            to_sql_int(last_op_id, "last_op_id")?,
            crate::now_unix(),
        ],
    )?;
    Ok(Checkpoint {
        id: from_sql_int(conn.last_insert_rowid(), "checkpoints.id")?,
        tick,
        last_op_id,
    })
}

/// Fails unless `tick` is at or after every fact and checkpoint already recorded.
fn reject_tick_before_head(conn: &Connection, tick: u64) -> Result<LogHead, DbError> {
    let head = read_head(conn)?;
    if tick < head.tick {
        return Err(DbError::InvalidOpLog(format!(
            "tick {tick} is older than tick {} already recorded",
            head.tick
        )));
    }
    Ok(head)
}

fn read_head(conn: &Connection) -> Result<LogHead, DbError> {
    let (last_op_id, op_tick, checkpoint_tick): (i64, i64, i64) = conn.query_row(
        "SELECT \
            (SELECT COALESCE(MAX(id), 0) FROM ops WHERE branch = ?1), \
            (SELECT COALESCE(MAX(tick), 0) FROM ops WHERE branch = ?1), \
            (SELECT COALESCE(MAX(tick), 0) FROM checkpoints WHERE branch = ?1)",
        [MAIN_BRANCH],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok(LogHead {
        last_op_id: from_sql_int(last_op_id, "ops.id")?,
        tick: from_sql_int(op_tick.max(checkpoint_tick), "tick")?,
    })
}

fn read_latest_checkpoint(conn: &Connection) -> Result<Option<Checkpoint>, DbError> {
    let row: Option<(i64, i64, i64)> = conn
        .query_row(
            "SELECT id, tick, last_op_id FROM checkpoints WHERE branch = ?1 \
             ORDER BY id DESC LIMIT 1",
            [MAIN_BRANCH],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    row.map(|(id, tick, last_op_id)| {
        Ok(Checkpoint {
            id: from_sql_int(id, "checkpoints.id")?,
            tick: from_sql_int(tick, "checkpoints.tick")?,
            last_op_id: from_sql_int(last_op_id, "checkpoints.last_op_id")?,
        })
    })
    .transpose()
}

fn read_facts_after(conn: &Connection, op_id: u64) -> Result<Vec<LoggedFact>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, tick, seq, kind, payload FROM ops WHERE branch = ?1 AND id > ?2 ORDER BY id",
    )?;
    let mut rows = stmt.query(params![MAIN_BRANCH, to_sql_int(op_id, "op id")?])?;
    let mut facts = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let context = OpContext(id);
        let tick: i64 = row.get(1)?;
        let seq: i64 = row.get(2)?;
        let kind: i64 = row.get(3)?;
        let payload: Vec<u8> = row.get(4)?;
        facts.push(LoggedFact {
            id: from_sql_int(id, "ops.id")?,
            tick: from_sql_int(tick, "ops.tick")?,
            seq: u32::try_from(seq)
                .map_err(|_| context.error(format_args!("seq {seq} is outside the u32 range")))?,
            fact: decode_fact(kind, &payload, context)?,
        });
    }
    Ok(facts)
}

/// Names one `ops` row in error messages.
#[derive(Debug, Clone, Copy)]
struct OpContext(i64);

impl OpContext {
    fn error(self, reason: impl fmt::Display) -> DbError {
        DbError::InvalidOpLog(format!("{self}: {reason}"))
    }

    /// Converts an error raised by the shared snapshot decoders into one naming this row.
    fn wrap(self, err: DbError) -> DbError {
        match err {
            DbError::InvalidSnapshot(reason) => self.error(reason),
            other => other,
        }
    }
}

impl fmt::Display for OpContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "op {}", self.0)
    }
}

/// The JSON payload of `fact`, as stored in `ops.payload`.
fn encode_fact(fact: &Fact) -> Result<Vec<u8>, DbError> {
    let json = match fact {
        Fact::Spawn {
            serial,
            mobile,
            prefab,
        } => serde_json::to_vec(&SpawnJson {
            serial: serial.to_string(),
            mobile: *mobile,
            prefab: prefab.clone(),
        }),
        Fact::Despawn { serial } => serde_json::to_vec(&SerialJson {
            serial: serial.to_string(),
        }),
        Fact::SetComponent { serial, component } => serde_json::to_vec(&SetComponentJson {
            serial: serial.to_string(),
            type_name: component.type_name().to_string(),
            data: serde_json::from_str(&encode_component(component)?)?,
        }),
        Fact::RemoveComponent { serial, kind } => serde_json::to_vec(&RemoveComponentJson {
            serial: serial.to_string(),
            type_name: kind.as_str().to_string(),
        }),
        Fact::AddRelation(relation) | Fact::RemoveRelation(relation) => {
            serde_json::to_vec(&RelationJson {
                subject: relation.subject.to_string(),
                relation: relation.kind.as_str().to_string(),
                object: relation.target.object_key(),
            })
        }
        Fact::DefineFaction { name } => serde_json::to_vec(&FactionJson { name: name.clone() }),
    };
    json.map_err(DbError::from)
}

/// Rebuilds the fact stored with `kind` and `payload`.
fn decode_fact(kind: i64, payload: &[u8], context: OpContext) -> Result<Fact, DbError> {
    let kind = OpKind::from_code(kind)
        .ok_or_else(|| context.error(format_args!("unknown op kind {kind}")))?;
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    Ok(match kind {
        OpKind::Spawn => {
            let json: SpawnJson = parse_payload(payload, context)?;
            Fact::Spawn {
                serial: serial(&json.serial)?,
                mobile: json.mobile,
                prefab: json.prefab,
            }
        }
        OpKind::Despawn => {
            let json: SerialJson = parse_payload(payload, context)?;
            Fact::Despawn {
                serial: serial(&json.serial)?,
            }
        }
        OpKind::SetComponent => {
            let json: SetComponentJson = parse_payload(payload, context)?;
            let data = serde_json::to_string(&json.data)?;
            Fact::SetComponent {
                serial: serial(&json.serial)?,
                component: decode_component(&json.type_name, &data, &context.to_string())
                    .map_err(|err| context.wrap(err))?,
            }
        }
        OpKind::RemoveComponent => {
            let json: RemoveComponentJson = parse_payload(payload, context)?;
            Fact::RemoveComponent {
                serial: serial(&json.serial)?,
                kind: ComponentKind::parse(&json.type_name).ok_or_else(|| {
                    context.error(format_args!("unknown component type {:?}", json.type_name))
                })?,
            }
        }
        OpKind::AddRelation => Fact::AddRelation(decode_relation(payload, context)?),
        OpKind::RemoveRelation => Fact::RemoveRelation(decode_relation(payload, context)?),
        OpKind::DefineFaction => {
            let json: FactionJson = parse_payload(payload, context)?;
            Fact::DefineFaction { name: json.name }
        }
    })
}

fn decode_relation(payload: &[u8], context: OpContext) -> Result<SnapshotRelation, DbError> {
    let json: RelationJson = parse_payload(payload, context)?;
    Ok(SnapshotRelation {
        subject: parse_serial(&json.subject, &context.to_string())
            .map_err(|err| context.wrap(err))?,
        kind: RelationKind::parse(&json.relation).ok_or_else(|| {
            context.error(format_args!("unknown relation kind {:?}", json.relation))
        })?,
        target: RelationTarget::parse_object_key(&json.object).ok_or_else(|| {
            context.error(format_args!("unknown relation target {:?}", json.object))
        })?,
    })
}

fn parse_payload<J: DeserializeOwned>(payload: &[u8], context: OpContext) -> Result<J, DbError> {
    // As for components: serde would also accept a positional array, which is never written.
    if payload.trim_ascii_start().first() != Some(&b'{') {
        return Err(context.error("malformed payload (expected a JSON object)"));
    }
    serde_json::from_slice(payload)
        .map_err(|err| context.error(format_args!("malformed payload ({err})")))
}

/// Stores an unsigned counter in an SQLite integer column.
fn to_sql_int(value: u64, what: &str) -> Result<i64, DbError> {
    i64::try_from(value)
        .map_err(|_| DbError::InvalidOpLog(format!("{what} {value} does not fit SQLite's range")))
}

/// Reads an SQLite integer column that holds an unsigned counter.
fn from_sql_int(value: i64, column: &str) -> Result<u64, DbError> {
    u64::try_from(value).map_err(|_| DbError::InvalidOpLog(format!("{column} {value} is negative")))
}
