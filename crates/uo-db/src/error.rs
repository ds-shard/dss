//! The error type returned by every fallible operation in `uo-db`.

/// Everything that can go wrong while using a [`crate::WorldDb`].
///
/// No operation panics on malformed input: every rejected value is reported through one of
/// these variants.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// SQLite rejected an operation: a constraint was violated, the database stayed busy
    /// longer than the busy timeout, a stored value did not fit its Rust type, ...
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A JSON document could not be encoded.
    ///
    /// JSON that cannot be *decoded* is reported as [`DbError::InvalidSnapshot`] instead, so
    /// that the error can name the row that is malformed.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    /// An I/O error that did not originate inside SQLite.
    ///
    /// `uo-db` never produces this variant itself. It exists so that callers which combine
    /// file-system work with database calls can propagate both through one error type.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// The database file is not a `uo-db` database, or its migration history is inconsistent.
    #[error("incompatible database schema: {0}")]
    Schema(String),
    /// The database was migrated by a build newer than this one.
    ///
    /// Opening such a database fails instead of letting an older build read tables it does
    /// not understand.
    #[error(
        "database schema version {found} is newer than the newest version {supported} known to \
         this build"
    )]
    SchemaTooNew {
        /// Schema version recorded by the database.
        found: u32,
        /// Newest schema version this build knows how to apply.
        supported: u32,
    },
    /// A stored world, or a snapshot handed to [`crate::WorldDb::save_world`], is malformed.
    #[error("invalid world snapshot: {0}")]
    InvalidSnapshot(String),
    /// A stored world was written in a snapshot format this build cannot read.
    #[error(
        "unsupported snapshot format version {found}: this build reads and writes version \
         {supported}"
    )]
    UnsupportedFormatVersion {
        /// Format version found in the stored world or in the rejected snapshot.
        found: u32,
        /// Snapshot format version this build reads and writes.
        supported: u32,
    },
    /// The op-log is malformed or was asked to move backwards: a row this build cannot read,
    /// a tick older than one already recorded, facts without a checkpoint to replay them on.
    #[error("invalid op log: {0}")]
    InvalidOpLog(String),
    /// A tick was asked for that the kept history cannot rebuild: it is after the newest tick
    /// recorded, or before the oldest checkpoint that keeps its world.
    #[error("not in the kept history: {0}")]
    OutOfHistory(String),
    /// No timeline branch has this id.
    #[error("no timeline branch has id {0}")]
    NoSuchBranch(u64),
    /// Another writer, usually a running shard, holds the database at this path
    /// (see [`crate::WorldDb::open_writer`]).
    #[error("another shard is already writing the database {0}")]
    InUse(String),
    /// The named account does not exist.
    #[error("account not found: {0}")]
    NotFound(String),
    /// A WAL checkpoint could not complete because another connection kept the database busy.
    #[error("wal checkpoint did not complete: another connection is using the database")]
    CheckpointBusy,
}

impl DbError {
    /// Builds [`DbError::InvalidSnapshot`] from a description of the offending location and
    /// the reason it was rejected.
    pub(crate) fn invalid(context: &str, reason: impl std::fmt::Display) -> Self {
        Self::InvalidSnapshot(format!("{context}: {reason}"))
    }
}
