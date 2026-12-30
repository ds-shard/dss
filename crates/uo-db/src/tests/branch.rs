//! Tests for timeline branches: forking at a past tick, logging on the new branch and switching
//! between branches without losing either history.

use rusqlite::Connection;
use uo_ecsr::{Fact, Hue, SnapshotComponent, WorldSnapshot};
use uo_types::Serial;

use super::{canonicalize, count, empty_snapshot, rich_snapshot};
use crate::schema::{MIGRATIONS, migrate};
use crate::{Branch, Checkpoint, DbError, Fork, WorldDb};

fn hue(value: u16) -> Fact {
    Fact::SetComponent {
        serial: Serial::new(1),
        component: SnapshotComponent::Hue(Hue(value)),
    }
}

fn hues(facts: &[crate::LoggedFact]) -> Vec<(u64, Fact)> {
    facts
        .iter()
        .map(|logged| (logged.tick, logged.fact.clone()))
        .collect()
}

/// Logs one hue fact at `tick` and returns its op id.
fn log(db: &mut WorldDb, tick: u64, value: u16) -> u64 {
    db.append_facts(tick, &[hue(value)])
        .expect("the tick is not before the head")
        .expect("one fact was logged")
}

fn world_with_faction(name: &str) -> WorldSnapshot {
    let mut snapshot = empty_snapshot();
    snapshot.factions.push(name.to_string());
    snapshot
}

#[test]
fn a_fresh_database_writes_the_main_branch() -> Result<(), DbError> {
    let db = WorldDb::open_in_memory()?;
    assert_eq!(db.active_branch()?, 0);
    assert_eq!(
        db.branches()?,
        [Branch {
            id: 0,
            fork: None,
            head_tick: 0,
            active: true
        }]
    );
    Ok(())
}

/// The scenario from RFC-0008 phase 4b: rewinding forks a branch at the tick, the shard goes on
/// from there, and the main timeline stays whole and can be switched back to.
#[test]
fn a_fork_keeps_its_parent_up_to_the_tick_and_logs_on_its_own() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    let start = db.save_checkpoint(&empty_snapshot(), 0)?;
    let op_1 = log(&mut db, 1, 1);
    log(&mut db, 2, 2);
    log(&mut db, 3, 3);

    let rewound = world_with_faction("Rewound");
    let branch = db.fork_at(1, &rewound)?;
    let fork = Fork {
        parent: 0,
        op_id: op_1,
        tick: 1,
    };
    assert_eq!(
        branch,
        Branch {
            id: 1,
            fork: Some(fork),
            head_tick: 1,
            active: true
        }
    );
    assert_eq!(db.active_branch()?, 1);
    assert_eq!(db.load_world()?, Some(rewound.clone()));
    let recovery = db.load_recovery()?.expect("the fork saved a checkpoint");
    assert_eq!(
        recovery.checkpoint,
        Checkpoint {
            id: 2,
            tick: 1,
            last_op_id: op_1
        }
    );
    assert_eq!((recovery.tick, recovery.facts.len()), (1, 0));
    // A save before the branch logs anything still keeps the parent's ops it inherited.
    db.save_world(&rewound)?;
    assert_eq!(
        db.latest_checkpoint()?.map(|c| (c.tick, c.last_op_id)),
        Some((1, op_1))
    );

    // The new branch goes on from tick 1, whatever the main timeline reached.
    let op_2b = log(&mut db, 2, 20);
    let recovery = db.load_recovery()?.expect("still a checkpoint");
    assert_eq!(hues(&recovery.facts), [(2, hue(20))]);
    assert_eq!(recovery.tick, 2);
    assert_eq!(recovery.facts[0].id, op_2b);

    // Its history reaches back through the main timeline before the fork.
    let at_0 = db.load_at_tick(0)?;
    assert_eq!((at_0.checkpoint, at_0.facts.len()), (start, 0));
    let at_1 = db.load_at_tick(1)?;
    assert_eq!((at_1.snapshot.clone(), at_1.facts.len()), (rewound, 0));
    assert_eq!(hues(&db.load_at_tick(2)?.facts), [(2, hue(20))]);
    let err = db
        .load_at_tick(3)
        .expect_err("branch 1 has not reached tick 3");
    assert!(matches!(err, DbError::OutOfHistory(_)), "got {err:?}");

    assert_eq!(
        db.branches()?,
        [
            Branch {
                id: 0,
                fork: None,
                head_tick: 3,
                active: false
            },
            Branch {
                id: 1,
                fork: Some(fork),
                head_tick: 2,
                active: true
            },
        ]
    );

    // Nothing of the main timeline was lost.
    db.switch_branch(0)?;
    assert_eq!(db.active_branch()?, 0);
    assert_eq!(db.load_world()?, Some(empty_snapshot()));
    let recovery = db.load_recovery()?.expect("main keeps its checkpoint");
    assert_eq!(recovery.checkpoint, start);
    assert_eq!(
        hues(&recovery.facts),
        [(1, hue(1)), (2, hue(2)), (3, hue(3))]
    );
    assert_eq!(recovery.tick, 3);
    assert_eq!(hues(&db.load_at_tick(2)?.facts), [(1, hue(1)), (2, hue(2))]);
    Ok(())
}

/// A fork at a tick before the active branch's own fork point leaves from the ancestor that
/// holds that tick, so every branch's parent holds the history it keeps.
#[test]
fn a_fork_leaves_from_the_branch_that_holds_the_tick() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_checkpoint(&empty_snapshot(), 0)?;
    let main_1 = log(&mut db, 1, 1);
    let main_2 = log(&mut db, 2, 2);
    log(&mut db, 3, 3);

    let one = db.fork_at(2, &world_with_faction("One"))?;
    assert_eq!(
        one.fork,
        Some(Fork {
            parent: 0,
            op_id: main_2,
            tick: 2
        })
    );
    let one_3 = log(&mut db, 3, 30);
    log(&mut db, 4, 40);

    // At tick 3, branch 1 holds the tick itself.
    let two = db.fork_at(3, &world_with_faction("Two"))?;
    assert_eq!(
        two.fork,
        Some(Fork {
            parent: 1,
            op_id: one_3,
            tick: 3
        })
    );
    // Branch 2's history: main up to tick 2, branch 1's tick 3, then its own.
    let at_1 = db.load_at_tick(1)?;
    assert_eq!(hues(&at_1.facts), [(1, hue(1))]);
    let at_2 = db.load_at_tick(2)?;
    assert_eq!(at_2.snapshot, world_with_faction("One"));
    assert!(at_2.facts.is_empty());
    let at_3 = db.load_at_tick(3)?;
    assert_eq!(at_3.snapshot, world_with_faction("Two"));

    // At its own fork tick, branch 1 keeps the op its fork checkpoint keeps.
    db.switch_branch(1)?;
    let three = db.fork_at(2, &world_with_faction("Three"))?;
    assert_eq!(
        three.fork,
        Some(Fork {
            parent: 1,
            op_id: main_2,
            tick: 2
        })
    );

    // Before branch 1's fork point, the fork leaves from the main timeline.
    db.switch_branch(1)?;
    let four = db.fork_at(1, &world_with_faction("Four"))?;
    assert_eq!(
        four.fork,
        Some(Fork {
            parent: 0,
            op_id: main_1,
            tick: 1
        })
    );
    assert_eq!(
        db.branches()?
            .iter()
            .map(|b| b.head_tick)
            .collect::<Vec<_>>(),
        [3, 4, 3, 2, 1]
    );
    Ok(())
}

#[test]
fn a_fork_after_the_head_or_to_an_unknown_branch_changes_nothing() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_checkpoint(&canonicalize(rich_snapshot()), 0)?;
    log(&mut db, 1, 1);

    let err = db
        .fork_at(2, &empty_snapshot())
        .expect_err("tick 2 was never reached");
    assert!(
        matches!(&err, DbError::OutOfHistory(reason) if reason.contains("newest tick 1")),
        "got {err:?}"
    );
    let mut wrong_format = empty_snapshot();
    wrong_format.format_version = 99;
    assert!(matches!(
        db.fork_at(1, &wrong_format),
        Err(DbError::UnsupportedFormatVersion { found: 99, .. })
    ));
    assert!(matches!(db.switch_branch(7), Err(DbError::NoSuchBranch(7))));
    db.switch_branch(0)?;

    assert_eq!(db.branches()?.len(), 1);
    assert_eq!(count(&db.conn, "checkpoints")?, 1);
    assert_eq!(db.load_world()?, Some(canonicalize(rich_snapshot())));
    Ok(())
}

/// A branch whose newest checkpoint was saved before world copies were kept cannot be switched
/// back to, because its world can no longer be read whole.
#[test]
fn switching_needs_a_copy_of_the_branchs_newest_world() -> Result<(), DbError> {
    let mut conn = Connection::open_in_memory()?;
    migrate(&mut conn, &MIGRATIONS[..1])?;
    conn.execute_batch(
        "INSERT INTO world_meta (id, format_version, next_mobile, next_item) \
         VALUES (1, 1, 1, 1073741824);",
    )?;
    migrate(&mut conn, MIGRATIONS)?;
    let mut db = WorldDb {
        conn,
        writer_lock: None,
    };
    log(&mut db, 1, 1);

    db.fork_at(1, &empty_snapshot())?;
    let err = db
        .switch_branch(0)
        .expect_err("main's only checkpoint keeps no copy");
    assert!(
        matches!(&err, DbError::OutOfHistory(reason) if reason.contains("keeps no copy")),
        "got {err:?}"
    );
    assert_eq!(db.active_branch()?, 1, "a failed switch changes nothing");
    Ok(())
}

/// Forking another branch than the active one (a rewind of `--branch N`) reads and forks that
/// branch's history, and when it fails the active branch and the saved world stay as they were.
#[test]
fn a_fork_of_another_branch_changes_nothing_until_it_succeeds() -> Result<(), DbError> {
    let mut db = WorldDb::open_in_memory()?;
    db.save_checkpoint(&empty_snapshot(), 0)?;
    log(&mut db, 1, 1);
    log(&mut db, 2, 2);
    let main_3 = log(&mut db, 3, 3);
    db.fork_at(1, &world_with_faction("One"))?;
    log(&mut db, 2, 20);
    let saved = db.load_world()?;

    // Branch 0's tick 3 is read from branch 0, though branch 1 is active.
    let past = db.load_at_tick_on_branch(0, 3)?;
    assert_eq!(hues(&past.facts), [(1, hue(1)), (2, hue(2)), (3, hue(3))]);
    assert!(matches!(
        db.load_at_tick_on_branch(9, 1),
        Err(DbError::NoSuchBranch(9))
    ));

    // Failed forks leave branch 1 active and its world saved.
    assert!(matches!(
        db.fork_branch_at(0, 4, &world_with_faction("Late")),
        Err(DbError::OutOfHistory(_))
    ));
    assert!(matches!(
        db.fork_branch_at(9, 1, &world_with_faction("Nowhere")),
        Err(DbError::NoSuchBranch(9))
    ));
    assert_eq!(db.active_branch()?, 1);
    assert_eq!(db.load_world()?, saved);
    assert_eq!(db.branches()?.len(), 2);

    let two = db.fork_branch_at(0, 3, &world_with_faction("Two"))?;
    assert_eq!(
        two.fork,
        Some(Fork {
            parent: 0,
            op_id: main_3,
            tick: 3
        })
    );
    assert_eq!(db.active_branch()?, two.id);
    assert_eq!(db.load_world()?, Some(world_with_faction("Two")));
    Ok(())
}

/// Each branch numbers its cycles on from the fork, so the same number is another cycle with a
/// plan of its own; the cycles before the fork are the parent's.
#[test]
fn a_cycle_keeps_its_plan_when_another_branch_opens_one_of_the_same_number() -> Result<(), DbError>
{
    let mut db = WorldDb::open_in_memory()?;
    for (hash, id) in [(1, "first"), (2, "old"), (3, "new"), (4, "newest")] {
        db.save_place_document(hash, "floor", id, id)?;
    }
    let plan = |db: &WorldDb, cycle_id, start_tick| {
        let bound = db.load_cycle_place(cycle_id, start_tick, 1)?;
        Ok::<_, DbError>(bound.map(|(_, id, _)| id))
    };
    db.save_checkpoint(&empty_snapshot(), 0)?;
    // Cycle 1 opens at tick 10, and cycle 2 at tick 20, ten ticks after the fork to come.
    db.bind_cycle_place(1, 1, 1)?;
    log(&mut db, 10, 1);
    db.bind_cycle_place(2, 1, 2)?;
    log(&mut db, 20, 2);

    let one = db.fork_at(10, &world_with_faction("One"))?;
    assert_eq!(plan(&db, 1, 10)?.as_deref(), Some("first"), "the parent's");
    db.bind_cycle_place(2, 1, 3)?;
    log(&mut db, 30, 3);
    assert_eq!(plan(&db, 2, 30)?.as_deref(), Some("new"));

    // A branch of the branch, whose third cycle is its own.
    db.fork_at(30, &world_with_faction("Two"))?;
    db.bind_cycle_place(3, 1, 4)?;
    log(&mut db, 40, 4);
    assert_eq!(plan(&db, 1, 10)?.as_deref(), Some("first"));
    assert_eq!(plan(&db, 2, 30)?.as_deref(), Some("new"));
    assert_eq!(plan(&db, 3, 40)?.as_deref(), Some("newest"));

    db.switch_branch(one.id)?;
    // Builds before the key told branches apart left the bare number, as the main timeline does.
    db.switch_branch(0)?;
    db.bind_cycle_place(7, 1, 4)?;
    db.switch_branch(one.id)?;
    assert_eq!(plan(&db, 7, 70)?.as_deref(), Some("newest"));
    assert_eq!(plan(&db, 2, 30)?.as_deref(), Some("new"));
    // They saved nothing but floor 1: any other row under the bare number is the main timeline's.
    db.switch_branch(0)?;
    db.bind_cycle_place(7, 101, 2)?;
    assert!(db.load_cycle_place(7, 70, 101)?.is_some());
    db.switch_branch(one.id)?;
    assert_eq!(db.load_cycle_place(7, 70, 101)?, None);
    db.switch_branch(0)?;
    assert_eq!(plan(&db, 2, 20)?.as_deref(), Some("old"));
    Ok(())
}
