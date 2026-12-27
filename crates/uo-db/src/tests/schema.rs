//! Tests for connection settings and schema migrations.

use rusqlite::Connection;

use super::{
    TempDir, canonicalize, count, has_table, pragma_int, pragma_text, rich_snapshot, table_names,
};
use crate::schema::{MIGRATIONS, Migration, current_version, migrate};
use crate::{DbError, WorldDb};

/// The schema version of a database with every migration applied.
fn latest_version() -> u32 {
    u32::try_from(MIGRATIONS.len()).expect("the migration list fits a u32")
}

const ONE: Migration = Migration {
    name: "one",
    sql: "CREATE TABLE first (id INTEGER);",
};

const TWO: Migration = Migration {
    name: "two",
    sql: "CREATE TABLE second (id INTEGER);",
};

const THREE: Migration = Migration {
    name: "three",
    sql: "CREATE TABLE third (id INTEGER);",
};

#[test]
fn fresh_database_reaches_the_latest_schema_version() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    assert_eq!(db.schema_version()?, latest_version());
    assert_eq!(
        count(&db.conn, "schema_migrations")?,
        MIGRATIONS.len() as i64
    );

    let mut stmt = db
        .conn
        .prepare("SELECT version, name, applied_at FROM schema_migrations ORDER BY version")?;
    let applied: Vec<(i64, String, i64)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    assert_eq!(applied.len(), MIGRATIONS.len());
    for (index, (version, name, applied_at)) in applied.iter().enumerate() {
        assert_eq!(
            *version,
            i64::try_from(index).expect("index fits an i64") + 1
        );
        assert_eq!(*name, MIGRATIONS[index].name);
        assert!(*applied_at > 0, "the migration records when it ran");
    }

    let tables = table_names(&db.conn)?;
    for table in [
        "schema_migrations",
        "world_meta",
        "entities",
        "components",
        "relations",
        "prefabs",
        "factions",
        "accounts",
        "ops",
        "checkpoints",
    ] {
        assert!(
            tables.iter().any(|found| found == table),
            "{table} is missing"
        );
    }
    Ok(())
}

#[test]
fn migrations_are_idempotent_when_the_file_is_reopened() -> Result<(), DbError> {
    let mut dir = TempDir::new("reopen")?;
    let path = dir.db_path();
    let recorded = MIGRATIONS.len() as i64;

    let first = WorldDb::open(&path)?;
    let version = first.schema_version()?;
    assert_eq!(version, latest_version());
    first.upsert_account_at("alice", Some("hash"), 10)?;
    assert_eq!(count(&first.conn, "schema_migrations")?, recorded);
    drop(first);

    let mut second = WorldDb::open(&path)?;
    assert_eq!(second.schema_version()?, version);
    assert_eq!(count(&second.conn, "schema_migrations")?, recorded);
    assert_eq!(
        second.list_accounts()?.len(),
        1,
        "existing rows are untouched"
    );

    // Running the migrator on an up-to-date database changes nothing either.
    migrate(&mut second.conn, MIGRATIONS)?;
    assert_eq!(second.schema_version()?, version);
    assert_eq!(count(&second.conn, "schema_migrations")?, recorded);
    assert_eq!(second.list_accounts()?.len(), 1);
    dir.cleanup()
}

#[test]
fn only_missing_migrations_are_applied() -> Result<(), DbError> {
    let mut conn = Connection::open_in_memory()?;
    migrate(&mut conn, &[ONE, TWO])?;
    assert_eq!(current_version(&conn)?, 2);

    // None of the migrations use `IF NOT EXISTS`, so re-running an applied one would fail.
    migrate(&mut conn, &[ONE, TWO, THREE])?;
    assert_eq!(current_version(&conn)?, 3);
    assert_eq!(count(&conn, "schema_migrations")?, 3);
    for table in ["first", "second", "third"] {
        assert!(has_table(&conn, table)?, "{table} exists");
    }
    Ok(())
}

#[test]
fn failing_migration_leaves_no_trace() -> Result<(), DbError> {
    let mut conn = Connection::open_in_memory()?;
    let broken = Migration {
        name: "broken",
        sql: "CREATE TABLE second (id INTEGER); INSERT INTO nowhere (id) VALUES (1);",
    };

    migrate(&mut conn, &[ONE])?;
    assert_eq!(current_version(&conn)?, 1);

    let err = migrate(&mut conn, &[ONE, broken]).expect_err("a failing migration is an error");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");
    assert_eq!(
        current_version(&conn)?,
        1,
        "the failed migration is not recorded"
    );
    assert!(
        !has_table(&conn, "second")?,
        "its statements were rolled back"
    );
    assert_eq!(count(&conn, "schema_migrations")?, 1);

    // Once repaired it is applied on the next attempt.
    migrate(&mut conn, &[ONE, TWO])?;
    assert_eq!(current_version(&conn)?, 2);
    assert!(has_table(&conn, "second")?);
    Ok(())
}

#[test]
fn incomplete_migration_history_is_rejected() -> Result<(), DbError> {
    let mut conn = Connection::open_in_memory()?;
    migrate(&mut conn, &[ONE, TWO, THREE])?;
    conn.execute("DELETE FROM schema_migrations WHERE version = 2", [])?;

    let err = current_version(&conn).expect_err("a gap in the history is an error");
    assert!(
        matches!(&err, DbError::Schema(message) if message.contains("incomplete")),
        "got {err:?}"
    );
    let err = migrate(&mut conn, &[ONE, TWO, THREE]).expect_err("the gap is not papered over");
    assert!(matches!(err, DbError::Schema(_)), "got {err:?}");
    Ok(())
}

#[test]
fn database_migrated_by_a_newer_build_is_rejected() -> Result<(), DbError> {
    let mut dir = TempDir::new("newer-schema")?;
    let path = dir.db_path();
    let from_the_future = i64::from(latest_version()) + 1;
    {
        let db = WorldDb::open(&path)?;
        db.conn.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) \
             VALUES (?1, 'from the future', 0)",
            [from_the_future],
        )?;
    }

    let err = WorldDb::open(&path).expect_err("a newer schema must be rejected");
    assert!(
        matches!(
            err,
            DbError::SchemaTooNew { found, supported }
                if found == from_the_future as u32 && supported == latest_version()
        ),
        "got {err:?}"
    );
    assert!(err.to_string().contains("newer"), "{err}");

    // The rejected open left the newer schema exactly as it found it.
    let conn = Connection::open(&path)?;
    assert_eq!(
        count(&conn, "schema_migrations")?,
        i64::try_from(MIGRATIONS.len()).expect("migration count fits an i64") + 1
    );
    dir.cleanup()
}

#[test]
fn database_with_foreign_tables_is_rejected() -> Result<(), DbError> {
    let mut dir = TempDir::new("foreign")?;
    let path = dir.db_path();
    {
        let conn = Connection::open(&path)?;
        conn.execute_batch("CREATE TABLE stuff (id INTEGER); INSERT INTO stuff VALUES (1);")?;
    }

    let err = WorldDb::open(&path).expect_err("a foreign database must be rejected");
    assert!(
        matches!(&err, DbError::Schema(message) if message.contains("not a uo-db database")),
        "got {err:?}"
    );

    // Nothing was migrated into it and the foreign data is untouched.
    let conn = Connection::open(&path)?;
    assert_eq!(count(&conn, "stuff")?, 1);
    assert!(!has_table(&conn, "accounts")?);
    assert!(!has_table(&conn, "schema_migrations")?);
    dir.cleanup()
}

#[test]
fn file_that_is_not_a_database_is_rejected() -> Result<(), DbError> {
    let mut dir = TempDir::new("not-a-database")?;
    let path = dir.db_path();
    std::fs::write(
        &path,
        b"this is a text file and not a SQLite database at all, really",
    )?;

    let err = WorldDb::open(&path).expect_err("a non-database file must be rejected");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");
    dir.cleanup()
}

#[test]
fn open_fails_cleanly_when_the_directory_does_not_exist() -> Result<(), DbError> {
    let mut dir = TempDir::new("missing-directory")?;
    let path = dir.path().join("missing").join("world.db");

    let err = WorldDb::open(&path).expect_err("a missing directory is an error");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");
    assert!(!path.exists());
    dir.cleanup()
}

#[test]
fn file_database_uses_wal_foreign_keys_and_a_busy_timeout() -> Result<(), DbError> {
    let mut dir = TempDir::new("pragmas")?;
    let db = WorldDb::open(dir.db_path())?;
    assert_eq!(pragma_text(&db, "journal_mode")?, "wal");
    assert_eq!(pragma_int(&db, "foreign_keys")?, 1);
    assert_eq!(pragma_int(&db, "busy_timeout")?, 5_000);

    // Foreign keys and the busy timeout are per-connection settings: a second connection
    // to the same file gets them too, and WAL is persisted with the file.
    let again = WorldDb::open(dir.db_path())?;
    assert_eq!(pragma_text(&again, "journal_mode")?, "wal");
    assert_eq!(pragma_int(&again, "foreign_keys")?, 1);
    assert_eq!(pragma_int(&again, "busy_timeout")?, 5_000);
    dir.cleanup()
}

#[test]
fn in_memory_database_enables_foreign_keys_and_a_busy_timeout() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    assert_eq!(pragma_text(&db, "journal_mode")?, "memory");
    assert_eq!(pragma_int(&db, "foreign_keys")?, 1);
    assert_eq!(pragma_int(&db, "busy_timeout")?, 5_000);
    Ok(())
}

#[test]
fn checkpoint_makes_the_main_file_complete_on_its_own() -> Result<(), DbError> {
    let mut dir = TempDir::new("checkpoint")?;
    let path = dir.db_path();
    let wal = dir.path().join("world.db-wal");
    let copy = dir.path().join("copy.db");
    let snapshot = canonicalize(rich_snapshot());

    let mut db = WorldDb::open(&path)?;
    db.save_world(&snapshot)?;
    assert!(
        wal.metadata()?.len() > 0,
        "the committed frames live in the write-ahead log"
    );
    std::fs::copy(&path, &copy)?;
    assert_eq!(
        WorldDb::open(&copy)?.load_world()?,
        None,
        "without the log the main file does not hold the world yet"
    );

    db.checkpoint()?;

    assert_eq!(wal.metadata()?.len(), 0, "the checkpoint truncates the log");
    std::fs::copy(&path, &copy)?;
    assert_eq!(
        WorldDb::open(&copy)?.load_world()?,
        Some(snapshot.clone()),
        "the main file alone now holds the whole world"
    );
    assert_eq!(db.load_world()?, Some(snapshot));
    assert!(db.checkpoint().is_ok(), "checkpointing again is harmless");
    dir.cleanup()
}

#[test]
fn checkpoint_of_an_in_memory_database_succeeds() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    assert!(db.checkpoint().is_ok());
    Ok(())
}

#[test]
fn world_db_can_be_moved_to_the_shard_thread() -> Result<(), DbError> {
    fn assert_send<T: Send>() {}
    assert_send::<WorldDb>();

    let db = WorldDb::open_in_memory()?;
    let version = std::thread::spawn(move || db.schema_version())
        .join()
        .expect("the thread panics neither")?;
    assert_eq!(version, latest_version());
    Ok(())
}

#[test]
fn debug_output_names_the_database_without_leaking_the_connection() -> Result<(), DbError> {
    let memory = WorldDb::open_in_memory()?;
    assert!(
        format!("{memory:?}").starts_with("WorldDb { path:"),
        "{memory:?}"
    );

    let mut dir = TempDir::new("debug")?;
    let db = WorldDb::open(dir.db_path())?;
    let rendered = format!("{db:?}");
    assert!(rendered.contains("world.db"), "{rendered}");
    assert!(!rendered.contains("InnerConnection"), "{rendered}");
    dir.cleanup()
}

#[test]
fn a_read_only_handle_follows_a_live_database_and_writes_nothing() -> Result<(), DbError> {
    let mut dir = TempDir::new("read-only")?;
    let path = dir.db_path();
    let mut writer = WorldDb::open(&path)?;
    writer.save_world(&rich_snapshot())?;

    let mut reader = WorldDb::open_read_only(&path)?;
    assert_eq!(reader.schema_version()?, latest_version());
    assert_eq!(
        reader.load_world()?.map(canonicalize),
        Some(canonicalize(rich_snapshot()))
    );

    let err = reader
        .save_world(&rich_snapshot())
        .expect_err("a read-only handle cannot write");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");

    // The writer is unaffected and the reader sees what it commits next.
    let before = reader.latest_checkpoint()?.map(|c| c.id);
    writer.save_world(&rich_snapshot())?;
    let after = reader.latest_checkpoint()?.map(|c| c.id);
    assert_ne!(before, after, "the reader follows the writer's commits");

    drop(reader);
    drop(writer);
    dir.cleanup()
}

#[test]
fn a_read_only_open_never_creates_or_migrates() -> Result<(), DbError> {
    let mut dir = TempDir::new("read-only-refusals")?;

    let missing = dir.path().join("missing.db");
    let err = WorldDb::open_read_only(&missing).expect_err("nothing is created");
    assert!(matches!(err, DbError::Sqlite(_)), "got {err:?}");
    assert!(!missing.exists());

    let older = dir.path().join("older.db");
    let older_version = latest_version() - 1;
    {
        let mut conn = Connection::open(&older)?;
        migrate(&mut conn, &MIGRATIONS[..MIGRATIONS.len() - 1])?;
    }
    let err = WorldDb::open_read_only(&older).expect_err("an older schema is not migrated");
    assert!(
        matches!(&err, DbError::Schema(message) if message.contains("open it once with the shard")),
        "got {err:?}"
    );
    assert_eq!(current_version(&Connection::open(&older)?)?, older_version);

    let newer = dir.db_path();
    {
        let db = WorldDb::open(&newer)?;
        db.conn.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) \
             VALUES (?1, 'from the future', 0)",
            [i64::from(latest_version()) + 1],
        )?;
    }
    let err = WorldDb::open_read_only(&newer).expect_err("a newer schema is rejected");
    assert!(matches!(err, DbError::SchemaTooNew { .. }), "got {err:?}");
    dir.cleanup()
}

/// One shard writes a database at a time: a second writer fails before it writes anything, a
/// reader still works beside the writer, and dropping the writer frees the database.
#[test]
fn a_database_has_one_writer_at_a_time() -> Result<(), DbError> {
    let mut dir = TempDir::new("one-writer")?;
    let path = dir.db_path();
    let mut writer = WorldDb::open_writer(&path)?;
    writer.save_world(&rich_snapshot())?;

    let err = WorldDb::open_writer(&path).expect_err("the database already has a writer");
    assert!(
        matches!(&err, DbError::InUse(held) if held == &path.display().to_string()),
        "got {err:?}"
    );
    let reader = WorldDb::open_read_only(&path)?;
    assert_eq!(
        reader.load_world()?.map(canonicalize),
        Some(canonicalize(rich_snapshot()))
    );
    drop(reader);

    drop(writer);
    let again = WorldDb::open_writer(&path)?;
    assert_eq!(
        again.load_world()?.map(canonicalize),
        Some(canonicalize(rich_snapshot()))
    );
    drop(again);
    dir.cleanup()
}
