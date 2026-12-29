//! What subsystems tell each other (`events.rs`): the contract of the queue and of its list of
//! listeners; the order the shard's own list has; each side of an event without the other; the
//! same events leading to the same commands after a restart; and a guard that whoever publishes
//! names nobody who answers.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use uo_db::LoggedOp;
use uo_ecsr::StructureCmd;

use super::interactions::names;
use super::portals::plaza;
use super::*;
use crate::collapse::BringDownUnsupported;
use crate::events::{DomainEvent, Listener, Listeners};
use crate::interactions::in_order;
use crate::{
    COLLAPSE_WARNING_TICKS, HeadlessShard, StructurePlacement, compile_place, replay_op_log,
};

const HERE: Point3D = Point3D::new(1_000, 1_000, 0);

thread_local! {
    /// Who heard of whose act, in order.
    static HEARD: RefCell<Vec<(u8, u32)>> = const { RefCell::new(Vec::new()) };
}

/// Notes what it hears; told of an act by a serial below `ECHO`, it publishes another, `ECHO`
/// higher.
struct StandIn<const ID: u8, const ECHO: u32>;

impl<const ID: u8, const ECHO: u32> Listener for StandIn<ID, ECHO> {
    async fn hear(shard: &mut ShardState, event: &DomainEvent) {
        if let DomainEvent::CityWallStruck { doer } = event {
            HEARD.with_borrow_mut(|heard| heard.push((ID, doer.raw())));
            if doer.raw() < ECHO {
                shard.publish(struck_by(doer.raw() + ECHO));
            }
        }
    }
}

const fn struck_by(doer: u32) -> DomainEvent {
    DomainEvent::CityWallStruck {
        doer: Serial::new(doer),
    }
}

/// Listeners `L` hear `published`, in the order `heard`, and leave nothing unheard.
async fn assert_listener_contract<L: Listener>(
    state: &mut ShardState,
    published: &[u32],
    heard: &[(u8, u32)],
) {
    for &doer in published {
        state.publish(struck_by(doer));
    }
    assert_eq!(HEARD.take(), [], "nobody hears before the delivery");
    state.deliver_events_to::<L>().await;
    assert_eq!(HEARD.take(), heard);
    assert_eq!(state.unheard_events(), []);
}

#[tokio::test]
async fn events_are_heard_oldest_first_by_every_listener_in_order() -> Result<(), String> {
    let (mut state, _rx, ..) = plaza().await?;
    let state = &mut state;
    type Nobody = in_order![];
    type Two = in_order![StandIn<1, 0>, StandIn<2, 0>];
    type TheOtherWay = in_order![StandIn<2, 0>, StandIn<1, 0>];
    type FirstAnswers = in_order![StandIn<1, 10>, StandIn<2, 0>];
    assert_listener_contract::<Nobody>(state, &[7, 8], &[]).await;
    assert_listener_contract::<Two>(state, &[], &[]).await;
    assert_listener_contract::<Two>(state, &[7, 8], &[(1, 7), (2, 7), (1, 8), (2, 8)]).await;
    assert_listener_contract::<TheOtherWay>(state, &[7], &[(2, 7), (1, 7)]).await;
    // What a listener publishes waits behind what was already said.
    assert_listener_contract::<FirstAnswers>(
        state,
        &[7, 8],
        &[
            (1, 7),
            (2, 7),
            (1, 8),
            (2, 8),
            (1, 17),
            (2, 17),
            (1, 18),
            (2, 18),
        ],
    )
    .await;
    Ok(())
}

/// A change of who hears first is a change of the order commands are logged in: it is made here
/// too.
#[test]
fn the_shards_own_list_keeps_its_order() {
    assert_eq!(
        names::<Listeners>(),
        ["JudgeVandals", "BringDownUnsupported"]
    );
}

#[tokio::test]
async fn whatever_a_tick_publishes_is_heard_before_it_ends() -> Result<(), String> {
    let (mut state, _rx, ..) = plaza().await?;
    state.publish(struck_by(7));
    state.run_tick(0.05).await;
    assert_eq!(state.unheard_events(), []);
    Ok(())
}

/// A tavern of two storeys in `dir`, a tick after it was raised and saved, and its serial.
async fn tavern(dir: &Path) -> Result<(HeadlessShard, ShardConfig, Serial), String> {
    let tavern = compile_place("inn_tavern")?;
    let config = ShardConfig {
        db_path: Some(dir.join("world.db")),
        structures: vec![StructurePlacement::from_plan(
            tavern,
            Facet::Felucca,
            HERE,
            0,
        )],
        history_retention: None,
        ..ShardConfig::default()
    };
    let mut shard = HeadlessShard::open(config.clone()).map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    let serial = shard.world().structures().first().ok_or("a tavern")?.serial;
    if !shard.save_checkpoint() {
        return Err("not saved".to_string());
    }
    let config = ShardConfig {
        structures: Vec::new(),
        ..config
    };
    Ok((shard, config, serial))
}

fn scratch(name: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("dss_events_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

/// Beside the wall that holds up the west side of the tavern.
const BLAST: Point3D = Point3D::new(HERE.x + 1, HERE.y + 3, 0);

#[tokio::test]
async fn a_blast_says_what_it_broke_and_nothing_comes_down_until_that_is_heard()
-> Result<(), String> {
    let dir = scratch("blast")?;
    let (mut shard, _, tavern) = tavern(&dir).await?;
    let state = &mut shard.state;
    let report = state.detonate_bomb(Facet::Felucca, BLAST, 3, 1_200);
    let events = state.unheard_events();
    let [
        DomainEvent::BearingWallsBroke {
            structure, walls, ..
        },
    ] = events.as_slice()
    else {
        return Err(format!("{events:?}"));
    };
    assert_eq!((*structure, walls.len()), (tavern, report.walls_broken));
    assert_eq!(state.walls_coming_down(), 0);
    state
        .deliver_events_to::<in_order![BringDownUnsupported]>()
        .await;
    let coming_down = state.walls_coming_down();
    assert!(coming_down > 0);

    // Told twice, it brings nothing down twice.
    state.publish(events[0].clone());
    state.deliver_events().await;
    assert_eq!(state.walls_coming_down(), coming_down);
    drop(shard);
    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

/// Every command from a blast to the fall it leads to, with the tick, place in it and facts of
/// each, in the order logged. With `restart`, the shard is shut and opened again before the
/// blast.
async fn blast_and_fall(name: &str, restart: bool) -> Result<Vec<String>, String> {
    let dir = scratch(name)?;
    let (mut shard, config, _) = tavern(&dir).await?;
    if restart {
        drop(shard);
        shard = HeadlessShard::open(config.clone()).map_err(|err| err.to_string())?;
    }
    let before = shard.tick();
    let report = shard.detonate_bomb(Facet::Felucca, BLAST, 3, 1_200).await;
    assert!(report.collapses_scheduled > 0, "{report:?}");
    for _ in 0..=COLLAPSE_WARNING_TICKS {
        shard.step_default_tick().await;
    }
    drop(shard);

    let replayed = replay_op_log(&config).map_err(|err| err.to_string())?;
    assert_eq!(replayed.divergence, None, "{replayed}");
    let path = dir.join("world.db");
    let db = uo_db::WorldDb::open_read_only(path).map_err(|err| err.to_string())?;
    let ops = db.ops_after(0).map_err(|err| err.to_string())?;
    let ops = ops.iter().filter(|op| op.tick() > before);
    let told = ops.map(|op| match op {
        LoggedOp::Command(it) => format!("{} {} {:?}", it.tick, it.seq, it.record),
        LoggedOp::Fact(it) => format!("{} {} {:?}", it.tick, it.seq, it.fact),
    });
    let told = told.collect();
    let _ = fs::remove_dir_all(&dir);
    Ok(told)
}

#[tokio::test]
async fn a_blast_leads_to_the_same_commands_after_a_restart() -> Result<(), String> {
    let (straight, restarted) = tokio::join!(
        blast_and_fall("straight", false),
        blast_and_fall("restarted", true)
    );
    let (straight, restarted) = (straight?, restarted?);
    let struck = format!("{:?}", GameCommand::Structure(StructureCmd::SettleAir));
    let struck = struck.split("SettleAir").next().unwrap_or_default();
    let strikes = straight.iter().filter(|op| op.contains(struck)).count();
    assert!(
        strikes > 2,
        "the blast and the fall strike walls: {straight:#?}"
    );
    assert_eq!(straight, restarted);
    Ok(())
}

/// Who publishes, and what it would have to name to reach whoever answers.
const PUBLISHERS: [(&str, &[&str]); 2] = [
    (
        "breaches.rs",
        &["law", "Law", "after_act", "in_town", "JudgeVandals"],
    ),
    (
        "blast.rs",
        &["collapse", "Collapse", "coming_down", "BringDown", "tell_"],
    ),
];

#[test]
fn whoever_publishes_names_nobody_who_answers() -> Result<(), String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for (name, answering) in PUBLISHERS {
        let source = fs::read_to_string(src.join(name)).map_err(|err| err.to_string())?;
        assert!(source.contains("self.publish("), "{name} publishes nothing");
        let code = source.lines().enumerate();
        // The report a blast hands back keeps a field for what others add to it.
        let code = code.filter(|(_, line)| {
            !line.trim_start().starts_with("//") && !line.contains("pub collapses_scheduled")
        });
        for (nth, line) in code {
            let words = answering.iter().filter(|word| line.contains(**word));
            found.extend(words.map(|word| format!("{name}:{}: {word}", nth + 1)));
        }
    }
    assert!(
        found.is_empty(),
        "publish an event (events.rs) and answer to it where it matters:\n{}",
        found.join("\n")
    );
    Ok(())
}
