//! The broker keeps its caps and answers everyone in time, whatever the providers do. The clock
//! is tokio's, stopped, so nothing here waits.
#![allow(clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use uo_ecsr::MindTier;
use uo_mind::{
    Answer, Asking, BrokerConfig, Declined, Link, Provider, ProviderError, Question, Reply, Rung,
    Usage, spawn,
};
use uo_types::Serial;

const SECOND: Duration = Duration::from_secs(1);

/// What a scripted provider does when it is asked.
#[derive(Debug, Clone, Copy)]
enum Does {
    Answers(Duration),
    Fails,
    BreaksDown,
    /// Picks an option there is none of.
    Babbles,
}

#[derive(Debug)]
struct Scripted {
    name: &'static str,
    does: Does,
    asked: AtomicU32,
    minds: Mutex<Vec<Serial>>,
}

impl Scripted {
    fn new(name: &'static str, does: Does) -> Arc<Self> {
        Arc::new(Self {
            name,
            does,
            asked: AtomicU32::new(0),
            minds: Mutex::new(Vec::new()),
        })
    }

    fn asked(&self) -> u32 {
        self.asked.load(Ordering::SeqCst)
    }
}

impl Provider for Scripted {
    fn name(&self) -> &str {
        self.name
    }

    fn release(&self) -> &str {
        "1"
    }

    fn most_written(&self) -> u32 {
        100
    }

    fn ask(self: Arc<Self>, question: Arc<Question>) -> Asking {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.minds.lock().expect("minds").push(question.mind);
        Box::pin(async move {
            let usage = Usage {
                read: u64::from(question.tokens()),
                written: 10,
            };
            match self.does {
                Does::Answers(after) => tokio::time::sleep(after).await,
                Does::Fails => return Err(ProviderError("scripted".to_string())),
                Does::BreaksDown => panic!("scripted"),
                Does::Babbles => {}
            }
            let pick = match self.does {
                Does::Babbles => question.options.len(),
                _ => 0,
            };
            let mut odds = vec![0; question.options.len()];
            odds[0] = 10_000;
            Ok(Reply { pick, odds, usage })
        })
    }
}

fn rung(provider: &Arc<Scripted>) -> Rung {
    Rung {
        provider: Arc::clone(provider) as Arc<dyn Provider>,
        tiers: BTreeSet::from([MindTier::Notable, MindTier::Prominent]),
        calls: 100,
        tokens: 1_000_000,
        at_once: 8,
        timeout: SECOND,
    }
}

fn config(ladder: Vec<Rung>) -> BrokerConfig {
    BrokerConfig {
        ladder,
        patience: 2 * SECOND,
        window: 3_600 * SECOND,
        per_mind: BTreeMap::from([(MindTier::Notable, 50), (MindTier::Prominent, 50)]),
        most_waiting: 64,
    }
}

fn question(id: u64, mind: u32, tier: MindTier) -> Question {
    Question {
        id,
        mind: Serial::new(mind),
        tier,
        about: "Somebody comes up to you. What do you do?".to_string(),
        options: vec!["Greet them.".to_string(), "Say nothing.".to_string()],
    }
}

async fn ask(link: &mut Link, id: u64, mind: u32) -> Answer {
    let question = question(id, mind, MindTier::Notable);
    link.questions.try_send(question).expect("room");
    link.answers.recv().await.expect("an answer")
}

#[tokio::test(start_paused = true)]
async fn an_answer_names_who_chose_and_what_it_cost() {
    let model = Scripted::new("model", Does::Answers(SECOND / 2));
    let mut link = spawn(config(vec![rung(&model)]));
    let answer = ask(&mut link, 7, 1).await;
    assert_eq!((answer.id, answer.mind), (7, Serial::new(1)));
    assert_eq!((answer.calls, answer.usage.written), (1, 10));
    let choice = answer.outcome.expect("a choice");
    assert_eq!((choice.provider.as_str(), choice.pick), ("model", 0));
    assert_eq!(choice.took.as_millis(), 500);
}

/// However many ask, no more calls are made than each cap allows, until the window is over.
#[tokio::test(start_paused = true)]
async fn caps_are_hard_and_come_back_with_the_window() {
    let tokens = u64::from(question(0, 1, MindTier::Notable).tokens());
    let calls = |config: &mut BrokerConfig| config.ladder[0].calls = 3;
    // A call reserves all it may write, and gives back what it did not: the first two calls
    // leave room for no third.
    let read = move |config: &mut BrokerConfig| config.ladder[0].tokens = 3 * tokens + 110;
    let per_mind = |config: &mut BrokerConfig| {
        config.per_mind.insert(MindTier::Notable, 1);
    };
    type Cap<'a> = &'a dyn Fn(&mut BrokerConfig);
    for (cap, minds, allowed) in [(&calls as Cap, 20, 3), (&read, 20, 2), (&per_mind, 4, 4)] {
        let model = Scripted::new("model", Does::Answers(Duration::from_millis(1)));
        let mut config = config(vec![rung(&model)]);
        cap(&mut config);
        let mut link = spawn(config);
        for round in 1..=2 {
            for id in 0..20 {
                let answer = ask(&mut link, id, u32::try_from(id).expect("small") % minds).await;
                if let Err(why) = answer.outcome {
                    assert_eq!((why, answer.calls), (Declined::NoBudget, 0));
                }
            }
            assert_eq!(model.asked(), allowed * round, "round {round}");
            tokio::time::sleep(3_600 * SECOND).await;
        }
    }
}

/// A rung that fails, breaks down, answers nonsense or takes too long passes the question down.
#[tokio::test(start_paused = true)]
async fn a_question_goes_down_the_ladder() {
    for does in [
        Does::Fails,
        Does::BreaksDown,
        Does::Babbles,
        Does::Answers(5 * SECOND),
    ] {
        let rich = Scripted::new("rich", does);
        let plain = Scripted::new("plain", Does::Answers(Duration::from_millis(1)));
        let mut link = spawn(config(vec![rung(&rich), rung(&plain)]));
        let answer = ask(&mut link, 1, 1).await;
        assert_eq!(answer.calls, 2, "{does:?}");
        assert_eq!(answer.outcome.expect("a choice").provider, "plain");

        let mut link = spawn(config(vec![rung(&rich)]));
        let answer = ask(&mut link, 1, 1).await;
        assert_eq!(answer.outcome, Err(Declined::Failed), "{does:?}");
    }
}

/// Without budget on the first rung, the next one is asked at once.
#[tokio::test(start_paused = true)]
async fn an_empty_rung_is_passed_over() {
    let rich = Scripted::new("rich", Does::Answers(SECOND / 10));
    let plain = Scripted::new("plain", Does::Answers(SECOND / 10));
    let mut ladder = vec![rung(&rich), rung(&plain)];
    ladder[0].calls = 1;
    let mut link = spawn(config(ladder));
    for (id, by) in [(1, "rich"), (2, "plain"), (3, "plain")] {
        let choice = ask(&mut link, id, 1).await.outcome.expect("a choice");
        assert_eq!(choice.provider, by);
    }
}

/// Nobody waits longer than the broker's patience, not even for a turn.
#[tokio::test(start_paused = true)]
async fn every_question_is_answered_in_time() {
    let slow = Scripted::new("slow", Does::Answers(60 * SECOND));
    let mut config = config(vec![rung(&slow)]);
    config.ladder[0].at_once = 2;
    config.ladder[0].timeout = 60 * SECOND;
    let mut link = spawn(config);
    let start = tokio::time::Instant::now();
    for mind in 1..=10 {
        let question = question(u64::from(mind), mind, MindTier::Notable);
        link.questions.try_send(question).expect("room");
    }
    for _ in 0..10 {
        let answer = link.answers.recv().await.expect("an answer");
        assert_eq!(answer.outcome, Err(Declined::Late));
    }
    let waited = start.elapsed();
    assert!(waited <= 2 * SECOND + SECOND / 100, "{waited:?}");
    assert_eq!(slow.asked(), 2);
}

/// The higher tier is served first, then who asked first, and a mind waits for one answer.
#[tokio::test(start_paused = true)]
async fn turns_go_by_tier_and_a_mind_asks_one_thing_at_a_time() {
    let model = Scripted::new("model", Does::Answers(SECOND / 10));
    let mut config = config(vec![rung(&model)]);
    config.ladder[0].at_once = 1;
    let mut link = spawn(config);
    let (low, high) = (MindTier::Notable, MindTier::Prominent);
    for (id, mind, tier) in [(1, 1, low), (2, 2, low), (3, 3, high), (4, 2, low)] {
        link.questions
            .try_send(question(id, mind, tier))
            .expect("room");
    }
    let refused = link.answers.recv().await.expect("an answer");
    for _ in 0..3 {
        link.answers.recv().await.expect("an answer");
    }
    assert_eq!((refused.id, refused.outcome), (4, Err(Declined::Crowded)));
    let served = model.minds.lock().expect("minds").clone();
    // The first was the only one there when it came.
    assert_eq!(served, [1, 3, 2].map(Serial::new));
}

/// A tier no rung serves, or that has no allowance, asks nobody.
#[tokio::test(start_paused = true)]
async fn a_tier_without_a_rung_is_declined() {
    let model = Scripted::new("model", Does::Fails);
    let mut link = spawn(config(vec![rung(&model)]));
    link.questions
        .try_send(question(1, 1, MindTier::Common))
        .expect("room");
    let answer = link.answers.recv().await.expect("an answer");
    assert_eq!(answer.outcome, Err(Declined::NoBudget));
    assert_eq!(model.asked(), 0);
}
