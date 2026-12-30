//! Versioned schema migrations.
//!
//! Migrations form an ordered list ([`MIGRATIONS`]); a migration's version is its position in
//! that list plus one, so the applied versions are always the contiguous range `1..=N`. Each
//! migration runs inside its own transaction together with the row that records it, so a
//! migration that fails leaves no trace and is retried the next time the database is opened.

use rusqlite::{Connection, params};

use crate::error::DbError;

/// Creates the table that records applied migrations. Runs before any versioned migration.
const BOOTSTRAP_SQL: &str = "
    CREATE TABLE IF NOT EXISTS schema_migrations (
        version    INTEGER PRIMARY KEY,
        name       TEXT NOT NULL,
        applied_at INTEGER NOT NULL
    );
";

/// The complete versioned history of the `uo-db` schema.
///
/// Append only: never edit an entry that has shipped, because existing databases record it
/// as applied and would never see the change.
pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        name: "relational world graph and accounts",
        sql: SCHEMA_V1,
    },
    Migration {
        name: "op-log facts and checkpoints",
        sql: SCHEMA_V2,
    },
    Migration {
        name: "checkpoint worlds",
        sql: SCHEMA_V3,
    },
    Migration {
        name: "timeline branches",
        sql: SCHEMA_V4,
    },
    Migration {
        name: "history gaps",
        sql: SCHEMA_V5,
    },
    Migration {
        name: "history retention",
        sql: SCHEMA_V6,
    },
    Migration {
        name: "social entity serial cursor and format v2",
        sql: SCHEMA_V7,
    },
    Migration {
        name: "op-log head indexes",
        sql: SCHEMA_V8,
    },
    Migration {
        name: "place documents and cycle bindings",
        sql: SCHEMA_V9,
    },
];

/// Version 1: the relational graph tables described in the crate documentation.
const SCHEMA_V1: &str = "
    CREATE TABLE world_meta (
        id             INTEGER PRIMARY KEY CHECK (id = 1),
        format_version INTEGER NOT NULL,
        next_mobile    INTEGER NOT NULL,
        next_item      INTEGER NOT NULL
    );

    CREATE TABLE factions (
        name TEXT PRIMARY KEY
    );

    CREATE TABLE prefabs (
        name            TEXT PRIMARY KEY,
        components_json TEXT NOT NULL
    );

    CREATE TABLE entities (
        serial      INTEGER PRIMARY KEY,
        is_mobile   INTEGER NOT NULL CHECK (is_mobile IN (0, 1)),
        is_item     INTEGER NOT NULL CHECK (is_item IN (0, 1)),
        prefab_name TEXT
    );

    CREATE TABLE components (
        serial         INTEGER NOT NULL REFERENCES entities(serial) ON DELETE CASCADE,
        component_type TEXT NOT NULL,
        data_json      TEXT NOT NULL,
        PRIMARY KEY (serial, component_type)
    );

    CREATE INDEX components_component_type_idx ON components (component_type);

    CREATE TABLE relations (
        subject_serial INTEGER NOT NULL REFERENCES entities(serial) ON DELETE CASCADE,
        relation       TEXT NOT NULL,
        object_key     TEXT NOT NULL,
        payload_json   TEXT,
        PRIMARY KEY (subject_serial, relation, object_key)
    );

    CREATE INDEX relations_object_key_idx ON relations (object_key);

    CREATE TABLE accounts (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        username      TEXT NOT NULL UNIQUE CHECK (length(username) > 0),
        password_hash TEXT,
        created_at    INTEGER NOT NULL,
        last_login_at INTEGER
    );
";

/// Version 2: the RFC-0008 op-log. `ops` holds tick-stamped facts and is append-only;
/// `checkpoints` records each saved world with the newest fact it contains. A world saved
/// before this migration becomes the first checkpoint, at tick 0 with no facts.
const SCHEMA_V2: &str = "
    CREATE TABLE ops (
        id      INTEGER PRIMARY KEY AUTOINCREMENT,
        branch  INTEGER NOT NULL DEFAULT 0 CHECK (branch >= 0),
        tick    INTEGER NOT NULL CHECK (tick >= 0),
        seq     INTEGER NOT NULL CHECK (seq >= 0),
        kind    INTEGER NOT NULL,
        cause   INTEGER,
        payload BLOB NOT NULL,
        UNIQUE (branch, tick, seq)
    );

    CREATE TRIGGER ops_no_update BEFORE UPDATE ON ops
    BEGIN
        SELECT RAISE(ABORT, 'ops is append-only');
    END;

    CREATE TRIGGER ops_no_delete BEFORE DELETE ON ops
    BEGIN
        SELECT RAISE(ABORT, 'ops is append-only');
    END;

    CREATE TABLE checkpoints (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        branch     INTEGER NOT NULL DEFAULT 0 CHECK (branch >= 0),
        tick       INTEGER NOT NULL CHECK (tick >= 0),
        last_op_id INTEGER NOT NULL CHECK (last_op_id >= 0),
        created_at INTEGER NOT NULL
    );

    INSERT INTO checkpoints (branch, tick, last_op_id, created_at)
    SELECT 0, 0, 0, CAST(strftime('%s', 'now') AS INTEGER) FROM world_meta;
";

/// Version 3: a copy of the world each checkpoint saved (RFC-0008 phase 4), so the world can
/// be rebuilt at any tick after the oldest kept copy. `payload` is the world as one JSON
/// document in UTF-8. Checkpoints saved before this migration keep no copy.
const SCHEMA_V3: &str = "
    CREATE TABLE checkpoint_worlds (
        checkpoint_id INTEGER PRIMARY KEY REFERENCES checkpoints (id) ON DELETE CASCADE,
        payload       BLOB NOT NULL
    );
";

/// Version 4: timeline branches (RFC-0008 phase 4b). Branch 0 is the main timeline every
/// earlier op and checkpoint belongs to. A branch forked by rewind names its parent, the
/// parent's last op it keeps (`fork_op_id`) and the tick it starts after (`fork_tick`).
/// `timeline` holds the one branch the shard writes to.
const SCHEMA_V4: &str = "
    CREATE TABLE branches (
        id         INTEGER PRIMARY KEY CHECK (id >= 0),
        parent     INTEGER REFERENCES branches (id),
        fork_op_id INTEGER CHECK (fork_op_id >= 0),
        fork_tick  INTEGER CHECK (fork_tick >= 0),
        created_at INTEGER NOT NULL,
        CHECK ((id = 0) = (parent IS NULL)),
        CHECK ((parent IS NULL) = (fork_op_id IS NULL)),
        CHECK ((parent IS NULL) = (fork_tick IS NULL))
    );

    INSERT INTO branches (id, parent, fork_op_id, fork_tick, created_at)
    VALUES (0, NULL, NULL, NULL, CAST(strftime('%s', 'now') AS INTEGER));

    CREATE TABLE timeline (
        id     INTEGER PRIMARY KEY CHECK (id = 1),
        branch INTEGER NOT NULL REFERENCES branches (id)
    );

    INSERT INTO timeline (id, branch) VALUES (1, 0);
";

/// Version 5: `history_gaps` marks a checkpoint the shard wrote after it lost tick batches:
/// the ticks from `first_lost_tick` up to the checkpoint's own tick were never logged, so the
/// world at those ticks cannot be rebuilt.
const SCHEMA_V5: &str = "
    CREATE TABLE history_gaps (
        checkpoint_id   INTEGER PRIMARY KEY REFERENCES checkpoints (id) ON DELETE CASCADE,
        first_lost_tick INTEGER NOT NULL CHECK (first_lost_tick >= 0)
    );
";

/// Version 6: history retention (RFC-0008 phase 4c). `history_horizons` records, per branch,
/// the checkpoint compaction last kept whole history from (`base_checkpoint`, at `base_tick`):
/// its ops up to `through_op_id` may be deleted, and before `base_tick` only the checkpoints
/// that still keep their world can be rebuilt. A horizon only moves forward and is never
/// removed, and `ops` stays append-only past it.
const SCHEMA_V6: &str = "
    CREATE TABLE history_horizons (
        branch          INTEGER PRIMARY KEY REFERENCES branches (id),
        base_checkpoint INTEGER NOT NULL REFERENCES checkpoints (id),
        base_tick       INTEGER NOT NULL CHECK (base_tick >= 0),
        through_op_id   INTEGER NOT NULL CHECK (through_op_id >= 0)
    );

    CREATE TRIGGER history_horizons_forward BEFORE UPDATE ON history_horizons
    WHEN NEW.branch <> OLD.branch
        OR NEW.base_checkpoint < OLD.base_checkpoint
        OR NEW.base_tick < OLD.base_tick
        OR NEW.through_op_id < OLD.through_op_id
    BEGIN
        SELECT RAISE(ABORT, 'a history horizon only moves forward');
    END;

    CREATE TRIGGER history_horizons_no_delete BEFORE DELETE ON history_horizons
    BEGIN
        SELECT RAISE(ABORT, 'a history horizon is never removed');
    END;

    DROP TRIGGER ops_no_delete;

    CREATE TRIGGER ops_no_delete BEFORE DELETE ON ops
    WHEN OLD.id > COALESCE(
        (SELECT through_op_id FROM history_horizons WHERE branch = OLD.branch), -1)
    BEGIN
        SELECT RAISE(ABORT, 'ops is append-only past its history horizon');
    END;
";

/// Version 7: social/collective/crisis serial cursor (`0x8000_0000`) and snapshot format v2
/// (dense `DontFragment` relation payloads + `Collective` / `Crisis` components).
const SCHEMA_V7: &str = "
    ALTER TABLE world_meta ADD COLUMN next_social INTEGER NOT NULL DEFAULT 2147483648;
    UPDATE world_meta SET format_version = 2 WHERE format_version = 1;
";

/// Version 8: indexes that find a branch's newest op and checkpoint without reading the whole
/// branch. Every tick batch reads the head first ([`crate::oplog::HEAD_SQL`]); through
/// `UNIQUE (branch, tick, seq)` alone, `MAX(id)` visited every op of the branch, so a tick
/// cost more the longer the shard ran (RFC-0008 §4).
const SCHEMA_V8: &str = "
    CREATE INDEX ops_branch_id_idx ON ops (branch, id);
    CREATE INDEX checkpoints_branch_tick_idx ON checkpoints (branch, tick);
    CREATE INDEX checkpoints_branch_last_op_idx ON checkpoints (branch, last_op_id);
";

/// Version 9: content-addressed place documents (`data/places/` TOML) bound to Labyrinth cycles
/// so an open cycle finishes with the floor layout it started with (RFC-0055 step 3, RFC-0067 §8).
/// `cycle_places.cycle_id` also says which branch the cycle opened on ([`crate::branch::cycle_key`]).
const SCHEMA_V9: &str = "
    CREATE TABLE place_documents (
        meaning_hash TEXT PRIMARY KEY,
        kind         TEXT NOT NULL,
        id           TEXT NOT NULL,
        toml_source  TEXT NOT NULL
    );

    CREATE TABLE cycle_places (
        cycle_id     INTEGER NOT NULL,
        floor_number INTEGER NOT NULL,
        meaning_hash TEXT NOT NULL REFERENCES place_documents(meaning_hash),
        PRIMARY KEY (cycle_id, floor_number)
    );
";

/// One forward-only schema change.
#[derive(Clone, Copy)]
pub(crate) struct Migration {
    /// Short human-readable description, stored in `schema_migrations.name`.
    pub(crate) name: &'static str,
    /// SQL statements to run. They must not begin or commit a transaction themselves.
    pub(crate) sql: &'static str,
}

/// Brings `conn` up to the newest version in `migrations`, applying only the missing ones.
///
/// Fails with [`DbError::SchemaTooNew`] when the database already records a version beyond
/// the list, so that an older build never touches a newer schema.
pub(crate) fn migrate(conn: &mut Connection, migrations: &[Migration]) -> Result<(), DbError> {
    let current = current_version(conn)?;
    let latest = latest_version(migrations)?;
    if current > latest {
        return Err(DbError::SchemaTooNew {
            found: current,
            supported: latest,
        });
    }
    if current == latest {
        return Ok(());
    }

    conn.execute_batch(BOOTSTRAP_SQL)?;
    for (index, migration) in migrations.iter().enumerate() {
        let version = version_of(index)?;
        if version > current {
            apply(conn, version, migration)?;
        }
    }
    Ok(())
}

/// Reads the schema version currently recorded in `conn`: `0` for a database that has no
/// schema yet, otherwise the newest applied migration version.
pub(crate) fn current_version(conn: &Connection) -> Result<u32, DbError> {
    let where_ = conn.path().unwrap_or("<unnamed>");
    if !table_exists(conn, "schema_migrations")? {
        if object_count(conn)? == 0 {
            return Ok(0);
        }
        return Err(DbError::Schema(format!(
            "database {where_} already contains tables but has no schema_migrations table, \
             so it is not a uo-db database"
        )));
    }

    let newest: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;
    let applied: i64 = conn.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
        row.get(0)
    })?;
    let newest = u32::try_from(newest)
        .map_err(|_| DbError::Schema(format!("recorded schema version {newest} is not a u32")))?;
    if i64::from(newest) != applied {
        return Err(DbError::Schema(format!(
            "migration history is incomplete: {applied} migrations are recorded but the newest \
             recorded version is {newest}"
        )));
    }
    Ok(newest)
}

/// Applies one migration atomically: its SQL and the row recording it commit together, or
/// neither does.
fn apply(conn: &mut Connection, version: u32, migration: &Migration) -> Result<(), DbError> {
    let tx = conn.transaction()?;
    tx.execute_batch(migration.sql)?;
    tx.execute(
        "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        params![version, migration.name, crate::now_unix()],
    )?;
    tx.commit().map_err(DbError::from)
}

/// The version of the migration stored at `index`: versions start at 1 and have no gaps.
fn version_of(index: usize) -> Result<u32, DbError> {
    let version = index
        .checked_add(1)
        .ok_or_else(|| DbError::Schema("too many migrations to number".to_string()))?;
    u32::try_from(version).map_err(|_| DbError::Schema("too many migrations to number".into()))
}

/// The newest version in `migrations`, which is `0` when the list is empty.
pub(crate) fn latest_version(migrations: &[Migration]) -> Result<u32, DbError> {
    u32::try_from(migrations.len())
        .map_err(|_| DbError::Schema("too many migrations to number".into()))
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, DbError> {
    let found: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |row| row.get(0),
    )?;
    Ok(found != 0)
}

fn object_count(conn: &Connection) -> Result<i64, DbError> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| row.get(0))?;
    Ok(count)
}
