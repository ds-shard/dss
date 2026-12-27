//! What was spent in the running window, against its hard caps (RFC-0018 invariant 4).

use std::collections::BTreeMap;

use tokio::time::{Duration, Instant};
use uo_types::Serial;

use crate::provider::Usage;

/// What one rung spent in the window.
#[derive(Debug, Clone, Copy, Default)]
struct Spent {
    calls: u32,
    tokens: u64,
}

/// The books of the running window. A call is charged before it is made, at the most it can cost,
/// and what it did not use is given back when it says so: one that fails or never comes back may
/// have been billed all the same, and stays charged.
#[derive(Debug)]
pub(crate) struct Ledger {
    window: Duration,
    /// When the running window started.
    since: Instant,
    /// Which window it is, so that a call of an older one gives nothing back.
    number: u64,
    rungs: Vec<Spent>,
    minds: BTreeMap<Serial, u32>,
}

/// A call charged in a window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Charge {
    rung: usize,
    window: u64,
    tokens: u64,
}

impl Ledger {
    pub(crate) fn new(window: Duration, rungs: usize, now: Instant) -> Self {
        Self {
            window: window.max(Duration::from_millis(1)),
            since: now,
            number: 0,
            rungs: vec![Spent::default(); rungs],
            minds: BTreeMap::new(),
        }
    }

    /// Opens a new window when the running one is over.
    pub(crate) fn turn(&mut self, now: Instant) {
        let gone = now.saturating_duration_since(self.since);
        if gone < self.window {
            return;
        }
        // Windows nobody asked in are skipped.
        let over = gone.as_nanos() / self.window.as_nanos();
        let over = u32::try_from(over).unwrap_or(u32::MAX);
        self.since += self.window.saturating_mul(over);
        self.number += u64::from(over);
        self.rungs.fill(Spent::default());
        self.minds.clear();
    }

    /// How many calls were made for `mind` in this window.
    pub(crate) fn calls_of(&self, mind: Serial) -> u32 {
        self.minds.get(&mind).copied().unwrap_or(0)
    }

    /// Whether `rung` may still make a call of up to `tokens`, under caps of `calls` and
    /// `most_tokens`.
    pub(crate) fn affords(&self, rung: usize, tokens: u64, calls: u32, most_tokens: u64) -> bool {
        let spent = self.rungs[rung];
        spent.calls < calls && spent.tokens.saturating_add(tokens) <= most_tokens
    }

    /// Charges a call of up to `tokens` to `rung`, for `mind`.
    pub(crate) fn charge(&mut self, rung: usize, mind: Serial, tokens: u64) -> Charge {
        let spent = &mut self.rungs[rung];
        spent.calls = spent.calls.saturating_add(1);
        spent.tokens = spent.tokens.saturating_add(tokens);
        let calls = self.minds.entry(mind).or_default();
        *calls = calls.saturating_add(1);
        Charge {
            rung,
            window: self.number,
            tokens,
        }
    }

    /// `charge` used `usage` and no more, or even more than was reserved.
    pub(crate) fn settle(&mut self, charge: Charge, usage: Usage) {
        if charge.window == self.number {
            let spent = &mut self.rungs[charge.rung];
            let others = spent.tokens.saturating_sub(charge.tokens);
            spent.tokens = others.saturating_add(usage.total());
        }
    }
}
