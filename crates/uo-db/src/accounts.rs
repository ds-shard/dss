//! Login accounts, stored independently of the saved world.

use rusqlite::{OptionalExtension, Row, Transaction, TransactionBehavior, params};

use crate::WorldDb;
use crate::error::DbError;

/// Refreshes an existing account and stamps its login time.
const UPDATE_ACCOUNT_SQL: &str = "
    UPDATE accounts SET password_hash = ?2, last_login_at = ?3 WHERE username = ?1
";

/// Creates an account with its creation and login time set to the same instant.
const INSERT_ACCOUNT_SQL: &str = "
    INSERT INTO accounts (username, password_hash, created_at, last_login_at)
    VALUES (?1, ?2, ?3, ?3)
";

/// Stamps the login time of an existing account without touching its password hash.
const RECORD_LOGIN_SQL: &str = "
    UPDATE accounts SET last_login_at = ?2 WHERE username = ?1
    RETURNING id, username, password_hash, created_at, last_login_at
";

/// Replaces the password hash of an existing account.
const SET_PASSWORD_SQL: &str = "
    UPDATE accounts SET password_hash = ?2 WHERE username = ?1
    RETURNING id, username, password_hash, created_at, last_login_at
";

const FIND_ACCOUNT_SQL: &str = "
    SELECT id, username, password_hash, created_at, last_login_at
    FROM accounts WHERE username = ?1
";

const LIST_ACCOUNTS_SQL: &str = "
    SELECT id, username, password_hash, created_at, last_login_at
    FROM accounts ORDER BY id
";

/// A login account.
///
/// Accounts are not part of the world snapshot: they survive every
/// [`WorldDb::save_world`]. Timestamps are whole seconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Row identifier, unique for the life of the database.
    pub id: i64,
    /// Login name. Lookups compare it exactly, so `"Alice"` and `"alice"` are two accounts.
    pub username: String,
    /// Verifier for the password, in whatever format the caller's authentication layer
    /// produces. `None` when the account has no password.
    pub password_hash: Option<String>,
    /// When the account was created.
    pub created_at: i64,
    /// When the account was last stamped by a login or an upsert; `None` if never.
    pub last_login_at: Option<i64>,
}

fn account_from_row(row: &Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: row.get("id")?,
        username: row.get("username")?,
        password_hash: row.get("password_hash")?,
        created_at: row.get("created_at")?,
        last_login_at: row.get("last_login_at")?,
    })
}

impl WorldDb {
    /// Creates `username` if it does not exist and refreshes it otherwise, stamping the
    /// current time as its login time.
    ///
    /// On an existing account the password hash is replaced with `password_hash` and
    /// `last_login_at` is updated; `id` and `created_at` never change. The whole upsert is
    /// atomic, so concurrent logins can never create two rows for one username.
    ///
    /// # Errors
    ///
    /// Returns an error if `username` is empty, if SQLite cannot run the statement, or if a
    /// stored value does not fit an [`Account`].
    pub fn upsert_account(
        &self,
        username: &str,
        password_hash: Option<&str>,
    ) -> Result<Account, DbError> {
        self.upsert_account_at(username, password_hash, crate::now_unix())
    }

    /// [`WorldDb::upsert_account`] with an explicit `now_unix`, for callers and tests that
    /// need reproducible timestamps.
    ///
    /// # Errors
    ///
    /// Same conditions as [`WorldDb::upsert_account`].
    pub fn upsert_account_at(
        &self,
        username: &str,
        password_hash: Option<&str>,
        now_unix: i64,
    ) -> Result<Account, DbError> {
        // `BEGIN IMMEDIATE` serialises this upsert with every other connection up front.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;

        // The update is tried first: an `INSERT ... ON CONFLICT DO UPDATE` would consume an
        // identifier from the AUTOINCREMENT counter on every login of an existing account.
        let updated = tx.execute(
            UPDATE_ACCOUNT_SQL,
            params![username, password_hash, now_unix],
        )?;
        if updated == 0 {
            tx.execute(
                INSERT_ACCOUNT_SQL,
                params![username, password_hash, now_unix],
            )?;
        }

        let account = tx.query_row(FIND_ACCOUNT_SQL, [username], account_from_row)?;
        tx.commit().map_err(DbError::from)?;
        Ok(account)
    }

    /// Stamps the current time as the login time of `username`, leaving its password hash
    /// untouched.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::NotFound`] if no account has that exact username.
    pub fn record_login(&self, username: &str) -> Result<Account, DbError> {
        self.record_login_at(username, crate::now_unix())
    }

    /// [`WorldDb::record_login`] with an explicit `now_unix`.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::NotFound`] if no account has that exact username.
    pub fn record_login_at(&self, username: &str, now_unix: i64) -> Result<Account, DbError> {
        self.conn
            .prepare_cached(RECORD_LOGIN_SQL)?
            .query_row(params![username, now_unix], account_from_row)
            .optional()?
            .ok_or_else(|| DbError::NotFound(username.to_string()))
    }

    /// Creates `username` with `password_hash`, or returns `None` if the name is taken. Unlike
    /// [`WorldDb::upsert_account`], an existing account is never touched, so a login can never
    /// replace someone else's password.
    ///
    /// # Errors
    ///
    /// Returns an error if `username` is empty or SQLite cannot run the statements.
    pub fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<Option<Account>, DbError> {
        self.create_account_at(username, password_hash, crate::now_unix())
    }

    /// [`WorldDb::create_account`] with an explicit `now_unix`.
    ///
    /// # Errors
    ///
    /// Same conditions as [`WorldDb::create_account`].
    pub fn create_account_at(
        &self,
        username: &str,
        password_hash: &str,
        now_unix: i64,
    ) -> Result<Option<Account>, DbError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let taken = tx
            .query_row(FIND_ACCOUNT_SQL, [username], account_from_row)
            .optional()?
            .is_some();
        if taken {
            return Ok(None);
        }
        tx.execute(
            INSERT_ACCOUNT_SQL,
            params![username, password_hash, now_unix],
        )?;
        let account = tx.query_row(FIND_ACCOUNT_SQL, [username], account_from_row)?;
        tx.commit()?;
        Ok(Some(account))
    }

    /// Replaces the password hash of `username`.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::NotFound`] if no account has that exact username.
    pub fn set_password_hash(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<Account, DbError> {
        self.conn
            .prepare_cached(SET_PASSWORD_SQL)?
            .query_row(params![username, password_hash], account_from_row)
            .optional()?
            .ok_or_else(|| DbError::NotFound(username.to_string()))
    }

    /// Returns the account whose username equals `username` exactly.
    ///
    /// # Errors
    ///
    /// Returns an error if SQLite cannot run the query or a stored value does not fit an
    /// [`Account`].
    pub fn find_account(&self, username: &str) -> Result<Option<Account>, DbError> {
        self.conn
            .prepare_cached(FIND_ACCOUNT_SQL)?
            .query_row([username], account_from_row)
            .optional()
            .map_err(DbError::from)
    }

    /// Returns every account, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error if SQLite cannot run the query or a stored value does not fit an
    /// [`Account`].
    pub fn list_accounts(&self) -> Result<Vec<Account>, DbError> {
        let mut stmt = self.conn.prepare_cached(LIST_ACCOUNTS_SQL)?;
        let rows = stmt.query_map([], account_from_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
    }
}
