//! Tests for the account table.

use rusqlite::ErrorCode;

use super::{TempDir, canonicalize, count, empty_snapshot, rich_snapshot};
use crate::{Account, DbError, WorldDb};

fn account(
    id: i64,
    username: &str,
    password_hash: Option<&str>,
    created_at: i64,
    last_login_at: Option<i64>,
) -> Account {
    Account {
        id,
        username: username.to_string(),
        password_hash: password_hash.map(str::to_string),
        created_at,
        last_login_at,
    }
}

#[test]
fn upsert_inserts_then_updates_without_duplicating() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;

    let created = db.upsert_account_at("alice", Some("hash-v1"), 1_000)?;
    assert_eq!(
        created,
        account(1, "alice", Some("hash-v1"), 1_000, Some(1_000))
    );
    assert_eq!(db.find_account("alice")?, Some(created.clone()));
    assert_eq!(db.find_account("bob")?, None);

    let refreshed = db.upsert_account_at("alice", Some("hash-v2"), 2_000)?;
    assert_eq!(
        refreshed,
        account(1, "alice", Some("hash-v2"), 1_000, Some(2_000))
    );
    assert_eq!(db.find_account("alice")?, Some(refreshed.clone()));
    assert_eq!(count(&db.conn, "accounts")?, 1);
    assert_eq!(db.list_accounts()?, vec![refreshed]);
    Ok(())
}

#[test]
fn upsert_can_set_and_clear_a_password_hash() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    assert_eq!(
        db.upsert_account_at("alice", None, 1_000)?,
        account(1, "alice", None, 1_000, Some(1_000))
    );
    assert_eq!(
        db.upsert_account_at("alice", Some("hash"), 2_000)?,
        account(1, "alice", Some("hash"), 1_000, Some(2_000))
    );
    assert_eq!(
        db.upsert_account_at("alice", None, 3_000)?,
        account(1, "alice", None, 1_000, Some(3_000))
    );
    assert_eq!(count(&db.conn, "accounts")?, 1);
    Ok(())
}

#[test]
fn upsert_account_stamps_the_wall_clock() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    let before = crate::now_unix();
    let created = db.upsert_account("alice", None)?;
    let after = crate::now_unix();

    assert!(created.created_at >= before && created.created_at <= after);
    assert_eq!(created.last_login_at, Some(created.created_at));
    assert_eq!(created.password_hash, None);
    assert_eq!(db.list_accounts()?, vec![created]);
    Ok(())
}

#[test]
fn usernames_are_matched_exactly() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    db.upsert_account("Alice", Some("upper"))?;
    db.upsert_account("alice", Some("lower"))?;

    let hash_of = |username: &str| -> Result<Option<Option<String>>, DbError> {
        Ok(db.find_account(username)?.map(|found| found.password_hash))
    };
    assert_eq!(hash_of("Alice")?, Some(Some("upper".to_string())));
    assert_eq!(hash_of("alice")?, Some(Some("lower".to_string())));
    assert_eq!(hash_of("ALICE")?, None);
    assert_eq!(hash_of("Alice ")?, None);
    assert_eq!(db.list_accounts()?.len(), 2);
    Ok(())
}

#[test]
fn a_username_cannot_be_inserted_twice() -> Result<(), DbError> {
    let mut dir = TempDir::new("unique-username")?;
    let path = dir.db_path();

    // Two connections to one file: the unique index binds both, however their statements
    // interleave, so concurrent logins can never create two rows for one username.
    let first = WorldDb::open(&path)?;
    let second = WorldDb::open(&path)?;
    first.upsert_account("alice", Some("one"))?;
    let shared = second.upsert_account("alice", Some("two"))?;
    assert_eq!(shared.password_hash.as_deref(), Some("two"));
    assert_eq!(first.list_accounts()?, vec![shared]);
    assert_eq!(second.list_accounts()?.len(), 1);

    let err = first
        .conn
        .execute(
            "INSERT INTO accounts (username, created_at) VALUES ('alice', 0)",
            [],
        )
        .expect_err("a second row for the same username must be rejected");
    assert_eq!(
        err.sqlite_error_code(),
        Some(ErrorCode::ConstraintViolation)
    );
    let err = DbError::from(err);
    assert!(
        err.to_string()
            .contains("UNIQUE constraint failed: accounts.username"),
        "{err}"
    );
    assert_eq!(count(&first.conn, "accounts")?, 1);
    dir.cleanup()
}

#[test]
fn an_empty_username_is_rejected() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    let err = db
        .upsert_account("", Some("hash"))
        .expect_err("an empty username must be rejected");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");
    assert!(err.to_string().contains("CHECK constraint failed"), "{err}");
    assert_eq!(db.list_accounts()?, vec![]);
    Ok(())
}

#[test]
fn record_login_updates_only_the_login_time() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    db.upsert_account_at("alice", Some("hash"), 1_000)?;

    let stamped = db.record_login_at("alice", 2_000)?;
    assert_eq!(
        stamped,
        account(1, "alice", Some("hash"), 1_000, Some(2_000))
    );
    assert_eq!(count(&db.conn, "accounts")?, 1);

    let err = db
        .record_login_at("bob", 2_000)
        .expect_err("logging in to a missing account is an error");
    assert!(
        matches!(err, DbError::NotFound(ref name) if name == "bob"),
        "got {err:?}"
    );

    let stamped = db.record_login("alice")?;
    assert!(matches!(stamped.last_login_at, Some(at) if at > 2_000));
    assert_eq!(stamped.password_hash.as_deref(), Some("hash"));
    Ok(())
}

#[test]
fn list_accounts_returns_accounts_oldest_first() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    let carol = db.upsert_account_at("carol", None, 1_000)?;
    let alice = db.upsert_account_at("alice", None, 2_000)?;
    let bob = db.upsert_account_at("bob", None, 3_000)?;

    assert_eq!(carol.id, 1);
    assert_eq!(alice.id, 2);
    assert_eq!(bob.id, 3);
    assert_eq!(db.list_accounts()?, vec![carol, alice, bob]);
    Ok(())
}

#[test]
fn relogging_in_does_not_consume_account_identifiers() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    for now in 1..=5 {
        db.upsert_account_at("alice", None, now)?;
    }
    let bob = db.upsert_account_at("bob", None, 6)?;
    assert_eq!(
        bob.id, 2,
        "alice's four refreshes must not advance the counter"
    );
    Ok(())
}

#[test]
fn accounts_survive_world_saves() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.upsert_account_at("alice", Some("hash"), 1_000)?;

    db.save_world(&canonicalize(rich_snapshot()))?;
    db.save_world(&empty_snapshot())?;
    db.record_login_at("alice", 2_000)?;

    assert_eq!(
        db.list_accounts()?,
        vec![account(1, "alice", Some("hash"), 1_000, Some(2_000))]
    );
    Ok(())
}

#[test]
fn a_corrupt_account_row_is_an_error_not_a_panic() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    db.upsert_account("alice", None)?;
    db.conn
        .execute("UPDATE accounts SET last_login_at = 'soon'", [])
        .expect("planting a corrupt account row succeeds");

    let err = db
        .find_account("alice")
        .expect_err("text is not a timestamp");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");
    let err = db
        .list_accounts()
        .expect_err("text is not a timestamp either in a listing");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");
    Ok(())
}

#[test]
fn the_io_error_variant_propagates_file_system_failures() -> Result<(), DbError> {
    fn read_missing() -> Result<String, DbError> {
        // The `?` conversion is what lets callers mix file-system work with database calls.
        std::fs::read_to_string("/nonexistent-directory/uo-db/missing.txt")?;
        Ok(String::new())
    }

    let err = read_missing().expect_err("the file does not exist");
    assert!(
        matches!(err, DbError::Io(ref source) if source.kind() == std::io::ErrorKind::NotFound),
        "got {err:?}"
    );
    assert!(err.to_string().starts_with("io error:"), "{err}");
    Ok(())
}

#[test]
fn create_never_touches_an_existing_account() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    let alice = db.create_account_at("alice", "hash-a", 1_000)?;
    assert_eq!(
        alice,
        Some(account(1, "alice", Some("hash-a"), 1_000, Some(1_000)))
    );
    assert_eq!(db.create_account_at("alice", "hash-b", 2_000)?, None);
    assert_eq!(
        db.find_account("alice")?.and_then(|a| a.password_hash),
        Some("hash-a".to_string())
    );

    let changed = db.set_password_hash("alice", "hash-c")?;
    assert_eq!(changed.password_hash.as_deref(), Some("hash-c"));
    assert_eq!(
        changed.last_login_at,
        Some(1_000),
        "a new password is not a login"
    );
    assert!(matches!(
        db.set_password_hash("bob", "x"),
        Err(DbError::NotFound(_))
    ));
    assert!(db.create_account_at("", "x", 3_000).is_err());
    Ok(())
}
