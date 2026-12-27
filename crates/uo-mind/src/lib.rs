//! The broker that asks decision models what the shard's minds do, beside the shard and never in
//! it (RFC-0018 §4).
//!
//! The shard sends a [`Question`]: what one mind sees, in words, and what it may do, as a list of
//! options. [`spawn`] starts the task that asks a [`Provider`] and sends an [`Answer`] back: which
//! option, with the odds the model gave each, or why nobody was asked. A model only ever picks
//! from the list, so it can do nothing the shard did not offer.
//!
//! Every question is answered within [`BrokerConfig::patience`], whatever the providers do, and
//! what may be spent in a window is a hard cap ([`Rung`], [`BrokerConfig::per_mind`]). A question
//! that a rung of the ladder cannot take goes to the next one, and past the last it is declined:
//! the shard's rules then decide.

mod broker;
mod ledger;
mod provider;
mod simulated;

pub use broker::{BrokerConfig, Link, Rung, spawn};
pub use provider::{Asking, Provider, ProviderError, Reply, Usage, WHOLE};
pub use simulated::{Latency, Simulated};

use std::time::Duration;

use uo_ecsr::MindTier;
use uo_types::Serial;

/// What one mind has to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Chosen by the asker, and given back in the [`Answer`].
    pub id: u64,
    /// Whose decision it is. A mind waits for one answer at a time.
    pub mind: Serial,
    /// How much attention it gets: the higher tier is served first.
    pub tier: MindTier,
    /// What the mind is, what it sees and what is asked, in words.
    pub about: String,
    /// What it may do, at least two things.
    pub options: Vec<String>,
}

impl Question {
    /// The whole question as a model reads it: what the mind sees, then the numbered options.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = self.about.clone();
        for (number, option) in (1..).zip(&self.options) {
            text.push_str(&format!("\n{number}. {option}"));
        }
        text
    }

    /// About how many tokens the question is: a token for every four bytes, rounded up. Good
    /// enough to reserve a budget; what a provider reports is what is charged.
    #[must_use]
    pub fn tokens(&self) -> u32 {
        u32::try_from(self.text().len().div_ceil(4)).unwrap_or(u32::MAX)
    }
}

/// What came of a [`Question`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The [`Question::id`].
    pub id: u64,
    /// The [`Question::mind`].
    pub mind: Serial,
    /// How many times a provider was asked, answered or not.
    pub calls: u32,
    /// What those calls used, as far as the providers said.
    pub usage: Usage,
    /// The choice, or why there is none.
    pub outcome: Result<Choice, Declined>,
}

/// What a provider chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Who chose.
    pub provider: String,
    /// Its pinned release.
    pub release: String,
    /// Which of [`Question::options`], counted from 0.
    pub pick: usize,
    /// The odds it gave each option, in basis points: they add up to [`WHOLE`].
    pub odds: Vec<u16>,
    /// How long the answer took, waiting for a turn included.
    pub took: Duration,
}

/// Why no provider chose. The shard's rules decide instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub enum Declined {
    /// What may be spent in this window is spent, or no rung serves the mind's tier.
    #[error("no budget left")]
    NoBudget,
    /// Too many questions wait already, or this mind waits for an answer.
    #[error("too many questions")]
    Crowded,
    /// The answer would come too late to be of use.
    #[error("too late")]
    Late,
    /// Every provider that was asked failed.
    #[error("the provider failed")]
    Failed,
}

impl Declined {
    /// A stable name, for metrics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoBudget => "no_budget",
            Self::Crowded => "crowded",
            Self::Late => "late",
            Self::Failed => "failed",
        }
    }
}
