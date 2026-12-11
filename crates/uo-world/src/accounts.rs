//! Login accounts (RFC-0012): password hashes and the checks that run off the tick loop.
//!
//! Passwords are stored as Argon2id PHC strings (`$argon2id$v=19$...`), which carry their own
//! salt and cost, so a later change of cost still verifies old hashes. Hashing is deliberately
//! slow, so it never runs on the shard loop: [`spawn_check`] does the work on tokio's blocking
//! pool and sends the [`PasswordCheck`] back to the loop, which applies it between ticks like
//! any other event.

use std::io;

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use tokio::sync::mpsc;
use uo_db::{DbError, WorldDb};
use uo_net::SessionId;
use uo_types::ClientVersion;

use crate::ShardConfig;

/// Creates the account `username` with `password` in the database at `config.db_path`, for a
/// shard that does not create accounts on first login (`auto_create_accounts = false`).
///
/// Opens the database as its writer, so the shard must be stopped.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] when there is no database path, the name or password is
/// empty, or the account already exists; [`io::ErrorKind::ResourceBusy`] while a shard has
/// the database open; [`io::ErrorKind::InvalidData`] when the database cannot be written.
pub fn add_account(config: &ShardConfig, username: &str, password: &str) -> io::Result<()> {
    let (db, username) = open_for_accounts(config, username, password)?;
    let hash = hash_password(password).map_err(invalid_data)?;
    match db.create_account(username, &hash) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(invalid_input(format!(
            "account '{username}' already exists"
        ))),
        Err(err) => Err(invalid_data(err.to_string())),
    }
}

/// Replaces the password of the existing account `username` in the database at
/// `config.db_path`. Like [`add_account`], the shard must be stopped.
///
/// # Errors
///
/// As [`add_account`], with [`io::ErrorKind::InvalidInput`] when the account does not exist.
pub fn reset_password(config: &ShardConfig, username: &str, password: &str) -> io::Result<()> {
    let (db, username) = open_for_accounts(config, username, password)?;
    let hash = hash_password(password).map_err(invalid_data)?;
    match db.set_password_hash(username, &hash) {
        Ok(_) => Ok(()),
        Err(DbError::NotFound(_)) => Err(invalid_input(format!(
            "account '{username}' does not exist"
        ))),
        Err(err) => Err(invalid_data(err.to_string())),
    }
}

fn open_for_accounts<'a>(
    config: &ShardConfig,
    username: &'a str,
    password: &str,
) -> io::Result<(WorldDb, &'a str)> {
    let path = config
        .db_path
        .as_deref()
        .ok_or_else(|| invalid_input("accounts need a database path".to_string()))?;
    let username = username.trim();
    if username.is_empty() {
        return Err(invalid_input("the account name is empty".to_string()));
    }
    if password.is_empty() {
        return Err(invalid_input("the password is empty".to_string()));
    }
    let db = WorldDb::open_writer(path).map_err(|e| match e {
        DbError::InUse(_) => io::Error::new(io::ErrorKind::ResourceBusy, e.to_string()),
        e => invalid_data(format!("open {}: {e}", path.display())),
    })?;
    Ok((db, username))
}

fn invalid_input(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn invalid_data(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Hashes `password` with Argon2id and a fresh random salt.
///
/// # Errors
///
/// Returns the hasher's message if hashing fails (it does not for valid inputs).
pub(crate) fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|err| err.to_string())
}

/// Whether `password` matches `hash`. A hash that does not parse never matches.
pub(crate) fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// What the loop should do with a login once its password is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AfterCheck {
    /// A `0x80` account login: answer with the server list.
    ServerList,
    /// A `0x91` game login the shard accepted without a relay (`dev_accept_any_auth`): go on
    /// to the character list.
    GameLogin {
        /// Client version to use for the session.
        client_version: ClientVersion,
    },
}

/// The password work a login needs, decided on the loop from the account row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CheckRequest {
    /// The account exists with a password: verify it.
    Verify {
        /// Stored hash.
        hash: String,
    },
    /// The account exists without a password: the first login sets it.
    SetPassword,
    /// No such account and auto-creation is on: create it with this password.
    Create,
}

/// The outcome of a [`CheckRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CheckOutcome {
    /// The password matches the stored hash.
    Verified,
    /// The password does not match.
    WrongPassword,
    /// The account has no password yet; this is the hash of the one given.
    NewPassword(String),
    /// The account does not exist yet; this is the hash of the password given.
    NewAccount(String),
    /// Hashing failed.
    Failed(String),
}

/// A finished password check, on its way back to the shard loop.
#[derive(Debug, Clone)]
pub(crate) struct PasswordCheck {
    /// The session that logged in.
    pub session: SessionId,
    /// The account name, trimmed.
    pub username: String,
    /// What to do next.
    pub after: AfterCheck,
    /// The result.
    pub outcome: CheckOutcome,
}

/// Runs `request` on tokio's blocking pool and sends the result to `results`.
pub(crate) fn spawn_check(
    results: mpsc::UnboundedSender<PasswordCheck>,
    session: SessionId,
    username: String,
    password: String,
    after: AfterCheck,
    request: CheckRequest,
) {
    tokio::task::spawn_blocking(move || {
        let outcome = run_check(&request, &password);
        // The loop may have shut down meanwhile; the check is then moot.
        let _ = results.send(PasswordCheck {
            session,
            username,
            after,
            outcome,
        });
    });
}

fn run_check(request: &CheckRequest, password: &str) -> CheckOutcome {
    match request {
        CheckRequest::Verify { hash } => {
            if verify_password(hash, password) {
                CheckOutcome::Verified
            } else {
                CheckOutcome::WrongPassword
            }
        }
        CheckRequest::SetPassword => {
            hash_password(password).map_or_else(CheckOutcome::Failed, CheckOutcome::NewPassword)
        }
        CheckRequest::Create => {
            hash_password(password).map_or_else(CheckOutcome::Failed, CheckOutcome::NewAccount)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_added_and_reset_offline() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-world-add-account-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let config = ShardConfig {
            db_path: Some(dir.join("world.db")),
            ..ShardConfig::default()
        };
        add_account(&config, " Ann ", "one").map_err(|e| e.to_string())?;
        let kind = |r: io::Result<()>| r.err().map(|e| e.kind());
        assert_eq!(
            kind(add_account(&config, "Ann", "two")),
            Some(io::ErrorKind::InvalidInput),
            "already exists"
        );
        assert_eq!(
            kind(reset_password(&config, "Nobody", "x")),
            Some(io::ErrorKind::InvalidInput)
        );
        assert_eq!(
            kind(add_account(&config, "Bob", "")),
            Some(io::ErrorKind::InvalidInput)
        );
        reset_password(&config, "Ann", "three").map_err(|e| e.to_string())?;
        {
            let _shard = WorldDb::open_writer(dir.join("world.db")).map_err(|e| e.to_string())?;
            assert_eq!(
                kind(reset_password(&config, "Ann", "four")),
                Some(io::ErrorKind::ResourceBusy),
                "not while a shard runs"
            );
        }
        let db = WorldDb::open(dir.join("world.db")).map_err(|e| e.to_string())?;
        let hash = db
            .find_account("Ann")
            .map_err(|e| e.to_string())?
            .and_then(|a| a.password_hash)
            .ok_or("Ann has a password")?;
        assert!(verify_password(&hash, "three"));
        drop(db);
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[test]
    fn a_hash_verifies_only_its_own_password() -> Result<(), String> {
        let hash = hash_password("swordfish")?;
        assert!(hash.starts_with("$argon2id$"), "{hash}");
        assert!(verify_password(&hash, "swordfish"));
        assert!(!verify_password(&hash, "Swordfish"));
        assert!(!verify_password("not a hash", "swordfish"));
        assert_ne!(
            hash,
            hash_password("swordfish")?,
            "every hash has its own salt"
        );
        Ok(())
    }

    #[test]
    fn each_request_has_its_outcome() {
        let hash = hash_password("pw").unwrap_or_default();
        let verify = CheckRequest::Verify { hash };
        assert_eq!(run_check(&verify, "pw"), CheckOutcome::Verified);
        assert_eq!(run_check(&verify, "nope"), CheckOutcome::WrongPassword);
        assert!(matches!(
            run_check(&CheckRequest::Create, "pw"),
            CheckOutcome::NewAccount(h) if verify_password(&h, "pw")
        ));
        assert!(matches!(
            run_check(&CheckRequest::SetPassword, "pw"),
            CheckOutcome::NewPassword(h) if verify_password(&h, "pw")
        ));
    }
}
