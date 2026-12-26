//! Login accounts (RFC-0012): password hashes and the checks that run off the tick loop.
//!
//! Passwords are stored as Argon2id PHC strings (`$argon2id$v=19$...`), which carry their own
//! salt and cost, so a later change of cost still verifies old hashes. Hashing is deliberately
//! slow, so it never runs on the shard loop: [`spawn_check`] does the work on tokio's blocking
//! pool and sends the [`PasswordCheck`] back to the loop, which applies it between ticks like
//! any other event.

use std::io;
use std::net::IpAddr;

use argon2::Argon2;
use argon2::password_hash::rand_core::{OsRng, RngCore};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use blake2::{Blake2s256, Digest};
use tokio::sync::mpsc;
use uo_db::{DbError, WorldDb};
use uo_net::SessionId;
use uo_types::ClientVersion;

use crate::config::ShardConfig;

/// An account the shard makes at boot when it is missing, with characters it makes for it when
/// they are missing: the testers of a test shard (dss-client `testers/README.md`), so a headless
/// client logs straight into a character without the creation screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedAccount {
    /// Login name.
    pub name: String,
    /// Password, kept only as its hash. An account that already exists keeps its own.
    pub password: String,
    /// Names of the characters it should have, in slot order (at most five).
    pub characters: Vec<String>,
}

/// Creates the accounts of `seeds` that `db` does not have, and returns each account's id with
/// the names of the characters it should have.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] for a name or password a client cannot send, or more
/// characters than an account has slots; [`io::ErrorKind::InvalidData`] when the database
/// cannot be read or written.
pub(crate) fn seed_accounts(
    db: &WorldDb,
    seeds: &[SeedAccount],
) -> io::Result<Vec<(u64, Vec<String>)>> {
    let mut seeded = Vec::with_capacity(seeds.len());
    for seed in seeds {
        let name = seed.name.trim();
        if let Some(problem) = credential_problem(name) {
            return Err(invalid_input(format!(
                "seed account name {name:?} {problem}"
            )));
        }
        if let Some(problem) = credential_problem(&seed.password) {
            return Err(invalid_input(format!(
                "the password of seed account {name:?} {problem}"
            )));
        }
        if seed.characters.len() > usize::from(crate::session::CHARACTER_SLOTS) {
            return Err(invalid_input(format!(
                "seed account {name:?} lists {} characters; an account has {} slots",
                seed.characters.len(),
                crate::session::CHARACTER_SLOTS
            )));
        }
        let account = match db
            .find_account(name)
            .map_err(|e| invalid_data(e.to_string()))?
        {
            Some(account) => account,
            None => {
                let hash = hash_password(&seed.password).map_err(invalid_data)?;
                db.create_account(name, &hash)
                    .map_err(|e| invalid_data(e.to_string()))?
                    .ok_or_else(|| invalid_data(format!("seed account {name:?} vanished")))?
            }
        };
        let id = u64::try_from(account.id)
            .map_err(|_| invalid_data(format!("seed account {name:?} has a negative id")))?;
        seeded.push((id, seed.characters.clone()));
    }
    Ok(seeded)
}

/// Creates the account `username` with `password` in the database at `config.db_path`, for a
/// shard that does not create accounts on first login (`auto_create_accounts = false`).
///
/// Opens the database as its writer, so the shard must be stopped.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] when there is no database path, the name or password is
/// not one a client can send (empty, longer than 30 characters, outside Latin-1 or with a
/// control character), or the account already exists; [`io::ErrorKind::ResourceBusy`] while a shard has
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
    if let Some(problem) = credential_problem(username) {
        return Err(invalid_input(format!("the account name {problem}")));
    }
    if let Some(problem) = credential_problem(password) {
        return Err(invalid_input(format!("the password {problem}")));
    }
    let db = WorldDb::open_writer(path).map_err(|e| match e {
        DbError::InUse(_) => io::Error::new(io::ErrorKind::ResourceBusy, e.to_string()),
        e => invalid_data(format!("open {}: {e}", path.display())),
    })?;
    Ok((db, username))
}

/// The longest account name or password a login packet carries (`0x80` and `0x91` give each
/// 30 bytes).
pub(crate) const MAX_CREDENTIAL_LEN: usize = 30;

/// Why `value` cannot be an account name or password a client sends, or `None` if it can:
/// login packets carry at most [`MAX_CREDENTIAL_LEN`] Latin-1 characters, and control
/// characters (NUL ends the field) do not come through.
pub(crate) fn credential_problem(value: &str) -> Option<&'static str> {
    if value.is_empty() {
        Some("is empty")
    } else if value.chars().count() > MAX_CREDENTIAL_LEN {
        Some("is longer than 30 characters")
    } else if value.chars().any(|c| u32::from(c) > 0xFF) {
        Some("has a character outside Latin-1")
    } else if value.chars().any(char::is_control) {
        Some("has a control character")
    } else {
        None
    }
}

/// A fast digest of a password, kept in memory between a `0x80` login and its `0x91` so the
/// game login proves the same password without a second Argon2 run.
pub(crate) type PasswordDigest = [u8; 32];

/// The [`PasswordDigest`] of `password`.
pub(crate) fn password_digest(password: &str) -> PasswordDigest {
    Blake2s256::digest(password.as_bytes()).into()
}

/// Whether two digests are equal, comparing every byte.
pub(crate) fn digests_match(a: &PasswordDigest, b: &PasswordDigest) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A random `u32` from the operating system, for relay `auth_id`s.
pub(crate) fn random_u32() -> u32 {
    OsRng.next_u32()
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
    /// The session's address, for the login limits.
    pub address: Option<IpAddr>,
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
    address: Option<IpAddr>,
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
            address,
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
        for bad in [
            "a".repeat(31),
            "naïve€".to_string(),
            "tab\there".to_string(),
        ] {
            assert_eq!(
                kind(reset_password(&config, "Ann", &bad)),
                Some(io::ErrorKind::InvalidInput),
                "{bad:?} cannot be sent by a client"
            );
        }
        assert_eq!(
            kind(add_account(&config, &"b".repeat(31), "pw")),
            Some(io::ErrorKind::InvalidInput)
        );
        add_account(&config, "Zoë", &"p".repeat(30)).map_err(|e| e.to_string())?;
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
