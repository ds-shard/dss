//! The task that takes questions, asks the providers and keeps the caps.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use tokio::sync::mpsc;
use tokio::task::{Id, JoinError, JoinSet};
use tokio::time::{Duration, Instant, sleep_until, timeout_at};
use tracing::{debug, warn};
use uo_ecsr::MindTier;
use uo_types::Serial;

use crate::ledger::{Charge, Ledger};
use crate::provider::{Provider, ProviderError, Reply, Usage};
use crate::{Answer, Choice, Declined, Question};

/// One provider and how much of it may be used.
#[derive(Debug, Clone)]
pub struct Rung {
    /// Who is asked.
    pub provider: Arc<dyn Provider>,
    /// The tiers it is asked for.
    pub tiers: BTreeSet<MindTier>,
    /// The most calls in a window, for all minds together.
    pub calls: u32,
    /// The most tokens in a window, read and written.
    pub tokens: u64,
    /// The most calls at the same time.
    pub at_once: usize,
    /// How long one call may take before the next rung is tried.
    pub timeout: Duration,
}

/// How the broker works.
#[derive(Debug, Clone)]
pub struct BrokerConfig {
    /// The providers, the richest first. A question goes to the first rung that serves its tier
    /// and has budget left, and down from there when that one fails.
    pub ladder: Vec<Rung>,
    /// How long after it was asked an answer is still of use.
    pub patience: Duration,
    /// How long a budget window lasts. The first starts with the broker, which keeps its books in
    /// memory: a restart opens a new window.
    pub window: Duration,
    /// The most calls in a window for one mind, by its tier. A tier left out gets none.
    pub per_mind: BTreeMap<MindTier, u32>,
    /// The most questions that wait for a turn; more are declined at once.
    pub most_waiting: usize,
}

/// The shard's two ends of the broker. Dropping it stops the broker.
#[derive(Debug)]
pub struct Link {
    /// Where questions go. It is bounded: the shard uses `try_send` and never waits on it.
    pub questions: mpsc::Sender<Question>,
    /// Where one answer for every question taken comes back.
    pub answers: mpsc::UnboundedReceiver<Answer>,
}

/// Starts the broker on the runtime of the caller, which must not be the shard's own thread.
///
/// # Panics
/// Outside a tokio runtime with its clock enabled.
#[must_use]
pub fn spawn(config: BrokerConfig) -> Link {
    let (questions, asked) = mpsc::channel(config.most_waiting.max(1));
    let (answered, answers) = mpsc::unbounded_channel();
    tokio::spawn(Broker::new(config, answered).run(asked));
    Link { questions, answers }
}

/// The order questions are served in: the higher tier first, then who asked first.
type Turn = (Reverse<MindTier>, u64);

/// A question nobody has answered yet.
#[derive(Debug)]
struct Open {
    turn: Turn,
    question: Arc<Question>,
    asked: Instant,
    /// The first rung not tried yet.
    rung: usize,
    calls: u32,
    usage: Usage,
}

/// A call being made.
#[derive(Debug)]
struct Call {
    open: Open,
    rung: usize,
    charge: Charge,
}

/// What a call came to: a reply, a failure, or its time ran out.
type Came = Option<Result<Reply, ProviderError>>;

struct Broker {
    config: BrokerConfig,
    ledger: Ledger,
    waiting: BTreeMap<Turn, Open>,
    calls: HashMap<Id, Call>,
    running: JoinSet<Came>,
    at_work: Vec<usize>,
    /// Whose question is waiting or being asked.
    minds: BTreeSet<Serial>,
    next: u64,
    answered: mpsc::UnboundedSender<Answer>,
}

impl Broker {
    fn new(config: BrokerConfig, answered: mpsc::UnboundedSender<Answer>) -> Self {
        let rungs = config.ladder.len();
        Self {
            ledger: Ledger::new(config.window, rungs, Instant::now()),
            config,
            waiting: BTreeMap::new(),
            calls: HashMap::new(),
            running: JoinSet::new(),
            at_work: vec![0; rungs],
            minds: BTreeSet::new(),
            next: 0,
            answered,
        }
    }

    /// Serves until the shard drops its link. What is still being asked then is dropped.
    async fn run(mut self, mut asked: mpsc::Receiver<Question>) {
        loop {
            self.serve();
            // Every question waits as long, so the first to run out is the first that came.
            let first = self.waiting.values().map(|open| open.asked).min();
            let runs_out = first.map(|asked| asked + self.config.patience);
            tokio::select! {
                question = asked.recv() => match question {
                    Some(question) => self.take(question),
                    None => return,
                },
                Some(done) = self.running.join_next_with_id() => self.finish(done),
                () = sleep_until(runs_out.unwrap_or_else(Instant::now)), if runs_out.is_some() => {}
            }
        }
    }

    fn take(&mut self, question: Question) {
        let turn = (Reverse(question.tier), self.next);
        self.next += 1;
        let open = Open {
            turn,
            asked: Instant::now(),
            rung: 0,
            calls: 0,
            usage: Usage::default(),
            question: Arc::new(question),
        };
        let crowded = self.waiting.len() >= self.config.most_waiting;
        if crowded || self.minds.contains(&open.question.mind) {
            self.answer(open, Err(Declined::Crowded));
        } else {
            self.minds.insert(open.question.mind);
            self.waiting.insert(turn, open);
        }
    }

    /// Starts every call there is budget and room for, and declines what can wait no longer.
    fn serve(&mut self) {
        let now = Instant::now();
        self.ledger.turn(now);
        for (turn, mut open) in std::mem::take(&mut self.waiting) {
            if now.saturating_duration_since(open.asked) >= self.config.patience {
                self.close(open, Err(Declined::Late));
                continue;
            }
            let Some(rung) = self.rung_for(&open) else {
                let why = if open.calls > 0 {
                    Declined::Failed
                } else {
                    Declined::NoBudget
                };
                self.close(open, Err(why));
                continue;
            };
            if self.at_work[rung] >= self.config.ladder[rung].at_once {
                self.waiting.insert(turn, open);
                continue;
            }
            let Rung {
                provider, timeout, ..
            } = &self.config.ladder[rung];
            let until = (now + *timeout).min(open.asked + self.config.patience);
            let asking = Arc::clone(provider).ask(Arc::clone(&open.question));
            let most = most_tokens(&open.question, provider.as_ref());
            let charge = self.ledger.charge(rung, open.question.mind, most);
            let task = self
                .running
                .spawn(async move { timeout_at(until, asking).await.ok() });
            open.calls += 1;
            open.rung = rung + 1;
            self.at_work[rung] += 1;
            self.calls.insert(task.id(), Call { open, rung, charge });
        }
    }

    /// The next rung that may be asked `open`.
    fn rung_for(&self, open: &Open) -> Option<usize> {
        let Question { mind, tier, .. } = *open.question;
        let most = self.config.per_mind.get(&tier).copied().unwrap_or(0);
        if self.ledger.calls_of(mind) >= most {
            return None;
        }
        let rungs = self.config.ladder.iter().enumerate().skip(open.rung);
        let mut rungs = rungs.filter(|(_, rung)| rung.tiers.contains(&tier));
        rungs
            .find(|(at, rung)| {
                let tokens = most_tokens(&open.question, rung.provider.as_ref());
                self.ledger.affords(*at, tokens, rung.calls, rung.tokens)
            })
            .map(|(at, _)| at)
    }

    fn finish(&mut self, done: Result<(Id, Came), JoinError>) {
        let (id, came) = match done {
            Ok((id, came)) => (id, came),
            Err(err) => {
                // A provider that panics is one that failed.
                warn!(%err, "a provider broke down");
                let failed = Err(ProviderError("it broke down".to_string()));
                (err.id(), Some(failed))
            }
        };
        let Some(Call {
            mut open,
            rung,
            charge,
        }) = self.calls.remove(&id)
        else {
            return;
        };
        self.at_work[rung] -= 1;
        let provider = &self.config.ladder[rung].provider;
        match came {
            Some(Ok(reply)) => {
                self.ledger.settle(charge, reply.usage);
                open.usage.add(reply.usage);
                if reply.fits(open.question.options.len()) {
                    let choice = Choice {
                        provider: provider.name().to_string(),
                        release: provider.release().to_string(),
                        pick: reply.pick,
                        odds: reply.odds,
                        took: open.asked.elapsed(),
                    };
                    self.close(open, Ok(choice));
                    return;
                }
                warn!(
                    provider = provider.name(),
                    "an answer that fits no question"
                );
            }
            Some(Err(err)) => debug!(provider = provider.name(), %err, "a provider failed"),
            None => debug!(provider = provider.name(), "a provider took too long"),
        }
        // Down the ladder, if there is time left: `serve` sees to it.
        self.waiting.insert(open.turn, open);
    }

    /// Answers `open`, whose mind may ask again.
    fn close(&mut self, open: Open, outcome: Result<Choice, Declined>) {
        self.minds.remove(&open.question.mind);
        self.answer(open, outcome);
    }

    fn answer(&self, open: Open, outcome: Result<Choice, Declined>) {
        // Nobody listens any more when the shard is stopping.
        let _ = self.answered.send(Answer {
            id: open.question.id,
            mind: open.question.mind,
            calls: open.calls,
            usage: open.usage,
            outcome,
        });
    }
}

/// The most tokens `provider` may use on `question`.
fn most_tokens(question: &Question, provider: &dyn Provider) -> u64 {
    u64::from(question.tokens()) + u64::from(provider.most_written())
}
