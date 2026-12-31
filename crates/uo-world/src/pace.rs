//! How fast a player steps (issue #576).
//!
//! A client waits out each step before it asks for the next, but nothing makes it. Here each
//! session has credit for steps, which comes back as the ticks go by at the pace of its last
//! step: walking or running, on foot or mounted. A step that finds no credit is held until its
//! tick, not refused: a refusal puts the player back where it stood, and whoever has a bad
//! connection would be the first to see that.

use std::collections::{BTreeMap, VecDeque};

use uo_net::SessionId;
use uo_types::{Direction, MoveSequence, Serial};

use crate::state::ShardState;

/// Ticks a step takes walking on foot (400 ms), the slowest there is.
const WALK_TICKS: u64 = 8;
/// Ticks a step takes running on foot, or on a mount that walks (200 ms).
const RUN_TICKS: u64 = 4;
/// Ticks a step takes on a mount that runs (100 ms).
const GALLOP_TICKS: u64 = 2;

/// The most steps a session holds, and so the most a client may have unanswered: ClassicUO asks
/// for no more (`MAX_STEP_COUNT`). One step beyond them is refused.
pub(crate) const HELD_STEPS: usize = 5;
/// The most steps taken at once, after the player stood or the line stalled. While the line
/// stalls a client asks for the [`HELD_STEPS`] it may leave unanswered, and the first answer lets
/// it ask for one more. Every later one has waited for its own pace since that answer.
pub(crate) const BURST: u64 = HELD_STEPS as u64 + 1;

/// What one step costs. Credit is counted in parts of a step, so that every pace gets a whole
/// number of them back in a tick.
const STEP: u64 = WALK_TICKS;

/// How many ticks a step takes.
pub(crate) const fn ticks_a_step(running: bool, mounted: bool) -> u64 {
    match (running, mounted) {
        (false, false) => WALK_TICKS,
        (true, false) | (false, true) => RUN_TICKS,
        (true, true) => GALLOP_TICKS,
    }
}

/// A step a client asked for, as its `0x02` said it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Asked {
    direction: Direction,
    running: bool,
    sequence: u8,
}

/// What comes of a step a client asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// It is time for it.
    Now,
    /// It waits for its tick.
    Held,
    /// It asks for more than any client may, and is refused.
    TooFast,
    /// It was on its way when an earlier one was refused, and gets no answer (RFC-0005 §3):
    /// another refusal would put the client back again.
    Stale,
}

/// The steps a player may take, and those that wait for their tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pace {
    /// Credit left, in parts of a [`STEP`].
    credit: u64,
    /// What comes back each tick: a step at the pace of the last one taken.
    each_tick: u64,
    /// The tick `credit` was last counted up to ([`ShardState::elapsed`]).
    since: u64,
    /// What the last step let through cost, until the next one shows what came of it.
    paid: Option<u64>,
    /// Whether a step was refused, and the client has not started again at sequence 0.
    refused: bool,
    held: VecDeque<Asked>,
    /// Whether the next step asked for is one that was held, and its tick has come.
    due: bool,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            credit: BURST * STEP,
            each_tick: 1,
            since: 0,
            paid: None,
            refused: false,
            held: VecDeque::new(),
            due: false,
        }
    }
}

impl Pace {
    /// Sees what came of the last step let through. One that was refused moved nobody and gives
    /// back what it cost: `expected`, the sequence the shard waits for, is 0 only after a refusal,
    /// for the numbers wrap to 1.
    fn settle(&mut self, expected: MoveSequence) {
        if let Some(paid) = self.paid.take()
            && expected == MoveSequence::INITIAL
        {
            self.credit += paid;
            self.refused = true;
        }
    }

    /// Counts the credit up to `now`. `expected` is as for [`Self::settle`].
    fn count(&mut self, now: u64, expected: MoveSequence) {
        self.settle(expected);
        let ticks = now.saturating_sub(self.since);
        self.since = now;
        self.credit = self
            .credit
            .saturating_add(ticks.saturating_mul(self.each_tick))
            .min(BURST * STEP);
    }

    /// Whether nothing but its turn keeps a step waiting. `ticks` is how long it takes, `None`
    /// for one that only turns the player, which costs nothing.
    fn affords(&self, ticks: Option<u64>) -> bool {
        ticks.is_none() || self.credit >= STEP
    }

    /// What comes of `asked` at `now`.
    fn ask(
        &mut self,
        now: u64,
        expected: MoveSequence,
        asked: Asked,
        ticks: Option<u64>,
    ) -> Answer {
        self.count(now, expected);
        let due = std::mem::take(&mut self.due);
        if asked.sequence == MoveSequence::INITIAL.raw() {
            self.refused = false;
        } else if self.refused {
            return Answer::Stale;
        }
        if !self.affords(ticks) || (!due && !self.held.is_empty()) {
            if self.held.len() < HELD_STEPS {
                self.held.push_back(asked);
                return Answer::Held;
            }
            self.held.clear();
            self.refused = true;
            return Answer::TooFast;
        }
        let cost = ticks.map_or(0, |ticks| {
            self.each_tick = STEP / ticks;
            STEP
        });
        self.credit = self.credit.saturating_sub(cost);
        self.paid = Some(cost);
        Answer::Now
    }

    /// Takes the first step held, if its tick has come. `ticks` is as for [`Self::affords`].
    fn release(&mut self, now: u64, expected: MoveSequence, ticks: Option<u64>) -> Option<Asked> {
        self.count(now, expected);
        // One that is stale is let out to be dropped.
        if !self.refused && !self.affords(ticks) {
            return None;
        }
        self.due = !self.held.is_empty();
        self.held.pop_front()
    }

    /// The client was put somewhere (`0x20`) and starts again at sequence 0: what it asked for
    /// from where it was is forgotten. `expected` is as for [`Self::settle`], from
    /// before it was set back.
    pub(crate) fn start_again(&mut self, expected: MoveSequence) {
        self.settle(expected);
        self.held.clear();
        self.refused = false;
    }
}

impl ShardState {
    /// How many ticks a step of `mobile` toward `direction` takes, or `None` when it only turns.
    fn pace_of(&self, mobile: Serial, direction: Direction, running: bool) -> Option<u64> {
        if self.world.mobile_snapshot(mobile).ok()?.direction != direction {
            return None;
        }
        Some(ticks_a_step(running, self.world.mount_of(mobile).is_some()))
    }

    /// Whether the step `session` asks for is taken now. If not, it was held, dropped or refused
    /// here.
    pub(crate) async fn keeps_pace(
        &mut self,
        session: SessionId,
        serial: Serial,
        direction: Direction,
        running: bool,
        sequence: u8,
    ) -> bool {
        let ticks = self.pace_of(serial, direction, running);
        let asked = Asked {
            direction,
            running,
            sequence,
        };
        let state = self.sessions.entry(session).or_default();
        let expected = state.expected_move_seq;
        match state.pace.ask(self.elapsed, expected, asked, ticks) {
            Answer::Now => return true,
            Answer::Held => self.metrics.steps_held += 1,
            Answer::TooFast => {
                self.metrics.steps_refused += 1;
                self.reject_move(session, serial, sequence).await;
            }
            Answer::Stale => {}
        }
        false
    }

    /// Takes the steps held whose tick has come, each as if it had just been asked for.
    pub(crate) async fn run_held_steps(&mut self) {
        let waiting: BTreeMap<SessionId, Serial> = self
            .sessions
            .iter()
            .filter(|(_, state)| !state.pace.held.is_empty())
            .filter_map(|(session, _)| {
                let serial = self.session_to_serial.get(session)?;
                Some((*session, *serial))
            })
            .collect();
        for (session, serial) in waiting {
            while let Some(step) = self.step_due(session, serial) {
                self.handle_move_request(session, step.direction, step.running, step.sequence)
                    .await;
                self.deliver_events().await;
            }
        }
    }

    /// The first step held for `session`, taken from those that wait if its tick has come.
    fn step_due(&mut self, session: SessionId, serial: Serial) -> Option<Asked> {
        let first = *self.sessions.get(&session)?.pace.held.front()?;
        let ticks = self.pace_of(serial, first.direction, first.running);
        let state = self.sessions.get_mut(&session)?;
        state
            .pace
            .release(self.elapsed, state.expected_move_seq, ticks)
    }
}
