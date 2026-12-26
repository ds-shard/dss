//! What asking a model for the townsfolk costs and how late it answers (RFC-0018 §4), with a
//! played model: `docs/experiments/0003-minds-asked-off-the-tick.md`.
//!
//! The shard, the broker and the op-log are the real ones; the clock is tokio's, stopped, so an
//! hour of the plaza takes seconds and every run is the same.
#![allow(clippy::expect_used)]

use std::time::Duration;

use uo_ecsr::GameCommand;
use uo_mind::{Latency, Simulated};
use uo_types::{Facet, Point3D, Serial};
use uo_world::{HeadlessShard, MindMetrics, MindsConfig, ShardConfig, play_rafdonia_plaza};

const PLAZA: Point3D = Point3D::new(1200, 1200, 0);
/// Where the three who think keep their posts, from the plaza's middle (`plaza.rs`).
const POSTS: [(i16, i16); 3] = [(-2, -2), (2, -2), (0, 4)];
/// So many that nobody is back at a post within the ten minutes a thinker leaves them alone.
const VISITORS: usize = 130;

/// Plays `ticks` of a plaza where somebody new comes up to one of the three posts every five
/// seconds, and leaves for the next.
async fn play(minds: MindsConfig, ticks: u64) -> MindMetrics {
    let mut config = ShardConfig {
        minds,
        ..ShardConfig::default()
    };
    play_rafdonia_plaza(&mut config, PLAZA);
    // The plaza alone: the Labyrinth's hours and creatures are not measured here.
    config.labyrinth = None;
    config.creatures.clear();
    let tick = config.tick_interval;
    let mut shard = HeadlessShard::open(config).expect("a shard");
    shard.connect_minds();
    let away = |n: usize| {
        let n = u16::try_from(n).expect("few");
        Point3D::new(PLAZA.x + 60 + n, PLAZA.y, PLAZA.z)
    };
    let mut visitors: Vec<Serial> = Vec::new();
    for n in 0..VISITORS {
        let created = shard.apply_command(GameCommand::CreateCharacter {
            account: u64::try_from(n).expect("few") + 1,
            slot: 0,
            name: format!("Visitor {n}"),
            look: None,
        });
        let visitor = created.expect("created").expect("a character");
        for command in [
            GameCommand::LogIn { mobile: visitor },
            GameCommand::Teleport {
                mobile: visitor,
                facet: Facet::Felucca,
                to: away(n),
            },
        ] {
            shard.apply_command(command).expect("in the world");
        }
        visitors.push(visitor);
    }
    let mut came = 0;
    for now in 0..ticks {
        if now % 100 == 50 {
            let go = |mobile, to| GameCommand::Teleport {
                mobile,
                facet: Facet::Felucca,
                to,
            };
            if came >= POSTS.len() {
                let gone = (came - POSTS.len()) % VISITORS;
                shard
                    .apply_command(go(visitors[gone], away(gone)))
                    .expect("goes");
            }
            let (dx, dy) = POSTS[came % POSTS.len()];
            let at = Point3D::new(
                PLAZA.x.saturating_add_signed(dx),
                PLAZA.y.saturating_add_signed(dy),
                PLAZA.z,
            );
            shard
                .apply_command(go(visitors[came % VISITORS], at))
                .expect("comes");
            came += 1;
        }
        tokio::time::sleep(tick).await;
        shard.step_tick(0.05).await;
    }
    shard.metrics().minds
}

fn asked_for(median_ms: u64, calls_each: u16) -> MindsConfig {
    let median = Duration::from_millis(median_ms);
    MindsConfig {
        model: Some(Simulated {
            latency: Latency {
                median,
                p95: median * 3,
            },
            ..Simulated::default()
        }),
        calls_each,
        ..MindsConfig::default()
    }
}

fn row(name: &str, minds: &MindMetrics) -> String {
    let by_utility: u64 = minds.by_utility.values().sum();
    let all = (minds.by_model + by_utility).max(1);
    let ms = |q| minds.ticks_to_act.quantile(q).map_or(0, |ticks| ticks * 50);
    format!(
        "| {name} | {} | {all} | {} % | {} | {} | {} | {:?} |",
        minds.calls,
        minds.by_model * 100 / all,
        ms(0.5),
        ms(0.95),
        minds.tokens_read / minds.calls.max(1),
        minds.by_utility,
    )
}

/// Half an hour of the plaza for every latency, then for every budget.
#[tokio::test(start_paused = true)]
#[ignore = "a measurement: run with --release"]
async fn what_minds_cost_and_how_late_they_answer() {
    let half_an_hour = 30 * 60 * 20;
    println!(
        "| run | calls | decisions | by the model | p50 ms | p95 ms | tokens a call | by utility |"
    );
    println!("| :--- | ---: | ---: | ---: | ---: | ---: | ---: | :--- |");
    for median in [100, 300, 700, 1_000, 1_500, 3_000] {
        let minds = play(asked_for(median, 1_000), half_an_hour).await;
        println!("{}", row(&format!("median {median} ms"), &minds));
    }
    for calls_each in [1, 5, 20, 100] {
        let minds = play(asked_for(300, calls_each), half_an_hour).await;
        println!("{}", row(&format!("{calls_each} a day each"), &minds));
    }
}

/// However slow the model, everyone who came is dealt with, and no more calls are made than the
/// budget has.
#[tokio::test(start_paused = true)]
async fn a_slow_model_leaves_nobody_waiting() {
    for (median, calls_each) in [(300, 2), (10_000, 1_000)] {
        let minds = play(asked_for(median, calls_each), 1_200).await;
        let by_utility: u64 = minds.by_utility.values().sum();
        assert_eq!(minds.moot, 0, "{minds:?}");
        assert!(minds.by_model + by_utility >= 11, "{minds:?}");
        assert!(minds.calls <= 3 * u64::from(calls_each), "{minds:?}");
        assert!(by_utility > 0, "{minds:?}");
        assert!(minds.ticks_to_act.max() <= 45, "{minds:?}");
    }
}
