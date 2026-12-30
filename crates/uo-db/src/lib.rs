//! Relational-graph persistence (SQLite WAL) for `dss`.
//!
//! `uo-db` maps a [`uo_ecsr::WorldSnapshot`] to SQLite tables and back, and keeps the RFC-0008
//! op-log: the [`uo_ecsr::GameCommand`]s applied and the [`uo_ecsr::Fact`]s logged since a
//! checkpoint, so a crash loses at most one tick batch and every fact can name its cause. It contains no gameplay rules and is synchronous so it can run on the deterministic
//! shard thread.
//!
//! # Layout
//!
//! | Table | Holds |
//! | :--- | :--- |
//! | `schema_migrations` | The applied migrations; the schema version is the newest one. |
//! | `world_meta` | One row: the snapshot format version and the serial allocator cursors. |
//! | `entities` | One row per serial: the mobile flag, the item flag, a nullable prefab name. |
//! | `components` | `(serial, component_type, data_json)` for each instance-owned component. |
//! | `relations` | `(subject_serial, relation, object_key, payload_json)` for each directed edge. |
//! | `prefabs` | A prefab's name and its components as one JSON array. |
//! | `factions` | The faction names. |
//! | `accounts` | Login accounts. Not part of the world; never replaced by a save. |
//! | `ops` | The op-log: `(id, branch, tick, seq, kind, cause, payload)` per command or fact. Append-only. |
//! | `checkpoints` | `(id, branch, tick, last_op_id)` for every save of the world tables. |
//! | `checkpoint_worlds` | A JSON copy of the world each checkpoint saved, so older ticks can be rebuilt. |
//! | `branches` | Timeline branches: branch 0 is the main timeline; a fork names its parent, op and tick. |
//! | `timeline` | One row: the branch every read and write uses. |
//! | `history_gaps` | For a checkpoint saved after lost tick batches, the first tick that was not logged. |
//! | `history_horizons` | Per branch, where whole history starts after compaction: ops up to it may be deleted. |
//!
//! Component and relation rows cascade when their entity is deleted.
//!
//! # Guarantees
//!
//! * [`WorldDb::save_world`] replaces the previous world inside one transaction, so a crash or
//!   a rejected snapshot leaves the previously saved world untouched.
//! * [`WorldDb::load_world`] returns `None` until a world is saved, and afterwards rebuilds it
//!   in canonical order (entities by serial, components by type name, relations by their sort
//!   key, factions and prefabs by name).
//! * The world is stored losslessly. `uo-db` does not judge the graph it is given beyond what
//!   the schema enforces, and anything it cannot read back exactly is an error, never a
//!   silently dropped value.
//! * Every save of the world is a checkpoint that contains every fact logged before it.
//!   [`WorldDb::append_tick`] writes one tick batch per transaction (each command, then the
//!   facts it caused), ticks never move backwards, and [`WorldDb::load_recovery`] returns the
//!   newest checkpoint with the facts logged after it. Recovery never re-runs commands.
//! * Every checkpoint keeps a copy of the world it saved, so [`WorldDb::load_at_tick`] can
//!   rebuild the world at any tick from the newest copy at or before it. Ticks whose batches
//!   were lost before a checkpoint ([`WorldDb::save_checkpoint_after_lost_ticks`]) are reported
//!   as missing, never rebuilt without their facts.
//! * Rewinding never deletes: [`WorldDb::fork_at`] starts a new branch at a past tick and makes
//!   it the one written, and [`WorldDb::switch_branch`] goes back to any branch.
//!   [`WorldDb::fork_branch_at`] forks another branch than the active one in the same single
//!   transaction, so a rewind that fails moves nothing.
//! * [`WorldDb::compact_history`] keeps whole history for a [`Retention`] window and one
//!   checkpoint world per period before it. Before the window, [`WorldDb::load_at_tick`]
//!   rebuilds only the ticks of the checkpoints it kept and reports any other tick as
//!   compacted; it never rebuilds a tick without its facts.
//! * [`WorldDb::open_writer`] holds a lock file beside the database for as long as the handle
//!   lives, so a second shard cannot write the same database (and cannot fork it from under the
//!   running one).
//! * Every connection enables foreign keys and a busy timeout; every file database also uses
//!   WAL journaling. [`WorldDb::open_read_only`] opens an existing database for a sidecar
//!   reader (a replay tool, an inspector) that never migrates or writes it.
//!
//! # Errors
//!
//! No operation panics on bad data. Malformed stored rows, unknown enum names, unsupported
//! format versions and schema problems are all reported as [`DbError`].

mod accounts;
mod branch;
mod error;
mod history;
mod mapping;
mod oplog;
mod retention;
mod schema;
mod shut_doors;
#[cfg(test)]
mod tests;
mod world;

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};

pub use accounts::Account;
pub use branch::{Branch, Fork};
pub use error::DbError;
pub use history::{HistoryReplay, PastWorld};
pub use oplog::{
    Checkpoint, CommandRecord, LogEntry, LoggedCommand, LoggedFact, LoggedOp, Recovery,
    ReplaySource,
};
pub use retention::{Compaction, Retention};

/// The lock file [`WorldDb::open_writer`] holds beside the database at `path`.
fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

/// How long a connection waits for a competing connection before failing with
/// [`DbError::Sqlite`].
const BUSY_TIMEOUT_MS: i64 = 5_000;

/// A synchronous connection to one shard's SQLite database.
///
/// The handle is `Send` but not `Sync`: move it to the shard thread that owns it and keep it
/// there. All world and account operations go through this one connection.
pub struct WorldDb {
    conn: Connection,
    /// The lock file held by [`WorldDb::open_writer`] for as long as this handle lives.
    writer_lock: Option<File>,
}

impl fmt::Debug for WorldDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorldDb")
            .field("path", &self.conn.path())
            .finish()
    }
}

impl WorldDb {
    /// Opens or creates the database at `path`, applying the migrations it is missing.
    ///
    /// # Errors
    ///
    /// Fails with [`DbError::SchemaTooNew`] if the database was migrated by a newer build, with
    /// [`DbError::Schema`] if it holds tables that are not a `uo-db` schema or if WAL or
    /// foreign keys cannot be enabled, and with [`DbError::Sqlite`] for any other SQLite
    /// failure (for example when `path` is not a SQLite database file).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DbError> {
        let conn = Connection::open(path)?;
        Self::initialize(conn)
    }

    /// Opens or creates the database at `path` like [`WorldDb::open`], as its one writer.
    ///
    /// The handle holds an exclusive lock on the file `<path>.lock` (created beside the
    /// database) until it is dropped, so a second shard started on the same database fails
    /// here, before it writes anything, instead of writing beside the running one. Readers
    /// opened with [`WorldDb::open_read_only`] take no lock and still work beside the writer.
    ///
    /// # Errors
    ///
    /// Fails with [`DbError::InUse`] while another writer holds the database, with
    /// [`DbError::Io`] if the lock file cannot be created or locked, and with the errors of
    /// [`WorldDb::open`].
    pub fn open_writer(path: impl AsRef<Path>) -> Result<Self, DbError> {
        let path = path.as_ref();
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path(path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(DbError::InUse(path.display().to_string()));
            }
            Err(TryLockError::Error(err)) => return Err(DbError::Io(err)),
        }
        let mut db = Self::open(path)?;
        db.writer_lock = Some(lock);
        Ok(db)
    }

    /// Opens an existing database at `path` for reading only, as a sidecar reader beside the
    /// running shard (RFC-0008 §4): nothing is created, migrated or written through this
    /// handle, and every write it is asked for fails.
    ///
    /// # Errors
    ///
    /// Fails with [`DbError::Sqlite`] if `path` does not exist or is not a SQLite database,
    /// with [`DbError::SchemaTooNew`] if the database was migrated by a newer build, and with
    /// [`DbError::Schema`] if it is not a `uo-db` database or is still at an older schema
    /// version (opening it once with [`WorldDb::open`] migrates it).
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, DbError> {
        let path = path.as_ref();
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.pragma_update(None, "busy_timeout", BUSY_TIMEOUT_MS)?;
        let current = schema::current_version(&conn)?;
        let latest = schema::latest_version(schema::MIGRATIONS)?;
        if current > latest {
            return Err(DbError::SchemaTooNew {
                found: current,
                supported: latest,
            });
        }
        if current < latest {
            return Err(DbError::Schema(format!(
                "database {} is at schema version {current} but this build reads version \
                 {latest}; open it once with the shard to migrate it",
                path.display()
            )));
        }
        Ok(Self {
            conn,
            writer_lock: None,
        })
    }

    /// Opens a private in-memory database with the same schema and migration rules.
    ///
    /// An in-memory database has no journal to write ahead, so WAL does not apply to it; every
    /// other guarantee is identical. The database vanishes when the handle is dropped.
    ///
    /// # Errors
    ///
    /// Returns an error if SQLite cannot open the connection or a migration fails.
    pub fn open_in_memory() -> Result<Self, DbError> {
        let conn = Connection::open_in_memory()?;
        Self::initialize(conn)
    }

    /// The schema version currently recorded in the database.
    ///
    /// After [`WorldDb::open`] this is always the newest version this build knows.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Schema`] if the recorded migration history is incomplete.
    pub fn schema_version(&self) -> Result<u32, DbError> {
        schema::current_version(&self.conn)
    }

    /// Forces a WAL checkpoint so the main database file is complete on disk.
    ///
    /// The write-ahead log is also truncated, which leaves the `-wal` file beside the database
    /// empty. The database stays consistent whether or not the checkpoint completes.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::CheckpointBusy`] if another connection prevented the checkpoint from
    /// finishing.
    pub fn checkpoint(&self) -> Result<(), DbError> {
        let (busy, _log_frames, _checkpointed_frames): (i64, i64, i64) =
            self.conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
        if busy == 0 {
            Ok(())
        } else {
            Err(DbError::CheckpointBusy)
        }
    }

    /// Applies the per-connection settings and the pending migrations to a new connection.
    fn initialize(mut conn: Connection) -> Result<Self, DbError> {
        apply_connection_pragmas(&conn)?;
        schema::migrate(&mut conn, schema::MIGRATIONS)?;
        Ok(Self {
            conn,
            writer_lock: None,
        })
    }

    /// Persists a content-addressed `data/places/` TOML document under a 64-bit key
    /// (`INSERT OR IGNORE`, immutable per key; RFC-0055 step 3, RFC-0067 §8). The key is a hash of
    /// the text. Older builds used the hash of its meaning, which gives the column its name and
    /// which texts of different syntax can share.
    ///
    /// # Errors
    /// Returns [`DbError::Sqlite`] if the statement fails.
    pub fn save_place_document(
        &self,
        meaning_hash: u64,
        kind: &str,
        id: &str,
        toml_source: &str,
    ) -> Result<(), DbError> {
        let key = format!("{meaning_hash:016x}");
        self.conn.execute(
            "INSERT OR IGNORE INTO place_documents (meaning_hash, kind, id, toml_source) \
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![key, kind, id, toml_source],
        )?;
        Ok(())
    }

    /// Loads a stored `data/places/` document `(kind, id, toml_source)` by its meaning hash.
    ///
    /// # Errors
    /// Returns [`DbError::Sqlite`] if the query fails.
    pub fn load_place_document(
        &self,
        meaning_hash: u64,
    ) -> Result<Option<(String, String, String)>, DbError> {
        let key = format!("{meaning_hash:016x}");
        let mut stmt = self
            .conn
            .prepare("SELECT kind, id, toml_source FROM place_documents WHERE meaning_hash = ?1")?;
        let mut rows = stmt.query(rusqlite::params![key])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some((row.get(0)?, row.get(1)?, row.get(2)?)))
    }

    /// Binds floor `floor_number` of cycle `cycle_id`, which opens on the active branch, to a
    /// previously stored `place_documents` meaning hash.
    ///
    /// # Errors
    /// Returns [`DbError::Sqlite`] if the hash is missing or the statement fails.
    pub fn bind_cycle_place(
        &self,
        cycle_id: u64,
        floor_number: u8,
        meaning_hash: u64,
    ) -> Result<(), DbError> {
        let cycle = branch::cycle_key(self.active_branch()?, cycle_id)?;
        let key = format!("{meaning_hash:016x}");
        self.conn.execute(
            "INSERT OR REPLACE INTO cycle_places (cycle_id, floor_number, meaning_hash) \
             VALUES (?1, ?2, ?3)",
            rusqlite::params![cycle, i64::from(floor_number), key],
        )?;
        Ok(())
    }

    /// Loads the `(meaning_hash, id, toml_source)` bound to floor `floor_number` of cycle
    /// `cycle_id` of the active branch, which opened at `start_tick`. One that opened before the
    /// branch was forked is its parent's.
    ///
    /// # Errors
    /// Returns [`DbError::Sqlite`] or [`DbError::Schema`] if the query or hash decode fails.
    pub fn load_cycle_place(
        &self,
        cycle_id: u64,
        start_tick: u64,
        floor_number: u8,
    ) -> Result<Option<(u64, String, String)>, DbError> {
        let opened_on = branch::branch_of(&self.branches()?, self.active_branch()?, start_tick);
        let cycle = branch::cycle_key(opened_on, cycle_id)?;
        // Before the key told branches apart, it was the bare number on every branch: such a row
        // stands for a cycle that has none under its own key. Those builds saved floor 1 alone.
        let bare = if floor_number == 1 { 0 } else { opened_on };
        let bare = branch::cycle_key(bare, cycle_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT p.meaning_hash, p.id, p.toml_source \
             FROM cycle_places c \
             JOIN place_documents p ON p.meaning_hash = c.meaning_hash \
             WHERE c.cycle_id IN (?1, ?2) AND c.floor_number = ?3 \
             ORDER BY c.cycle_id DESC",
        )?;
        let mut rows = stmt.query(rusqlite::params![cycle, bare, i64::from(floor_number)])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let hash_hex: String = row.get(0)?;
        let hash = u64::from_str_radix(&hash_hex, 16)
            .map_err(|err| DbError::Schema(format!("invalid meaning_hash {hash_hex:?}: {err}")))?;
        Ok(Some((hash, row.get(1)?, row.get(2)?)))
    }
}

/// Enables the busy timeout, WAL journaling and foreign key enforcement on one connection.
///
/// `journal_mode` and `foreign_keys` are per-connection settings, so they are set on every
/// connection rather than being stored with the database file.
fn apply_connection_pragmas(conn: &Connection) -> Result<(), DbError> {
    conn.pragma_update(None, "busy_timeout", BUSY_TIMEOUT_MS)?;

    let journal_mode: String =
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    // An in-memory database keeps its "memory" journal; every file database must end up in
    // WAL mode, or a concurrent reader would block the shard's writes.
    if journal_mode != "wal" && journal_mode != "memory" {
        return Err(DbError::Schema(format!(
            "could not enable WAL journal mode (database reported {journal_mode:?})"
        )));
    }

    conn.pragma_update(None, "foreign_keys", "ON")?;
    let foreign_keys: i64 = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    if foreign_keys != 1 {
        return Err(DbError::Schema(format!(
            "could not enable foreign key enforcement (database reported {foreign_keys})"
        )));
    }
    Ok(())
}

/// The current wall-clock time in whole seconds since the Unix epoch.
fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}
