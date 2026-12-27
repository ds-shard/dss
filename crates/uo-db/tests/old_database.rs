//! A database written by an older build opens, and goes on from there: its rows are the ones
//! that build wrote (`fixtures/`), not ones this build makes up.
#![allow(clippy::expect_used)]

use rusqlite::Connection;
use uo_db::{CommandRecord, LogEntry, LoggedOp, WorldDb};
use uo_ecsr::{EcsrWorld, GameCommand};
use uo_types::Serial;

const ANN: Serial = Serial::new(0x0000_0001);
const PACK: Serial = Serial::new(0x4000_0000);
const ANTIDOTES: Serial = Serial::new(0x4000_0001);

/// The newest world in `db` (its checkpoint with the facts after it) and its tick.
fn recovered(db: &WorldDb) -> (EcsrWorld, u64) {
    let recovery = db
        .load_recovery()
        .expect("the database reads")
        .expect("a world");
    let mut world = EcsrWorld::from_snapshot(&recovery.snapshot).expect("the world restores");
    for logged in &recovery.facts {
        world.apply_fact(&logged.fact).expect("a logged fact");
    }
    (world, recovery.tick)
}

/// Before #228 an antidote was a plain `ConsumeItem`, and what it did was never written down.
/// Such a database opens with nobody protected, and an antidote drunk from now on is kept, from
/// the op-log and from a saved world.
#[test]
fn a_database_from_before_antidotes_were_kept_opens_and_keeps_the_next_one() {
    let dir = std::env::temp_dir().join(format!("uo-db-old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("world.db");
    Connection::open(&path)
        .expect("a new file")
        .execute_batch(include_str!("fixtures/before_antidote.sql"))
        .expect("the old rows");

    let mut db = WorldDb::open(&path).expect("an old database opens");
    let (mut world, tick) = recovered(&db);
    assert_eq!(tick, 2);
    assert!(!world.contains(ANTIDOTES), "both bottles were drunk");
    assert_eq!(world.miasma_protection(ANN), None);
    let drunk: Vec<u64> = db
        .load_replay_from(0)
        .expect("the old log reads")
        .source
        .ops
        .into_iter()
        .filter_map(|op| match op {
            LoggedOp::Command(logged) => Some((logged.tick, logged.record.command)),
            LoggedOp::Fact(_) => None,
        })
        .filter_map(|(tick, command)| match command {
            GameCommand::ConsumeItem { mobile: ANN, item } if item == ANTIDOTES => Some(tick),
            _ => None,
        })
        .collect();
    assert_eq!(drunk, [1, 2]);

    let bottle = world
        .spawn_item_in(
            "MiasmaAntidote",
            PACK,
            uo_types::Point3D::new(60, 80, 0),
            1,
            None,
        )
        .expect("the old type still makes bottles");
    db.save_checkpoint(&world.snapshot(), tick).expect("save");
    world.set_fact_recording(true);
    world
        .drink_miasma_antidote(ANN, bottle, 6_002)
        .expect("drink");
    let entry = LogEntry {
        command: Some(CommandRecord {
            command: GameCommand::DrinkMiasmaAntidote {
                mobile: ANN,
                item: bottle,
                until_tick: 6_002,
            },
            result: Ok(()),
        }),
        facts: world.drain_facts(),
    };
    db.append_tick(3, &[entry]).expect("append");
    for saved in [false, true] {
        if saved {
            db.save_checkpoint(&world.snapshot(), 3).expect("save");
        }
        drop(db);
        db = WorldDb::open(&path).expect("reopen");
        let (back, _) = recovered(&db);
        assert_eq!(back.snapshot(), world.snapshot());
        let protection = back.miasma_protection(ANN).expect("still protected");
        assert_eq!(protection.until_tick, 6_002, "saved: {saved}");
    }
    drop(db);
    std::fs::remove_dir_all(&dir).expect("clean up");
}
