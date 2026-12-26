//! What the broker needs of a decision model, whichever it is (RFC-0018 §4).

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::Question;

/// All the odds there are, in basis points.
pub const WHOLE: u16 = 10_000;

/// Something that answers questions: a decision model, or one that is only played.
///
/// It is asked at most once per question, never past the caps of its [`crate::Rung`], and its
/// future is dropped when the time is up.
pub trait Provider: Debug + Send + Sync {
    /// Its name, as the op-log keeps it (`"jev"`).
    fn name(&self) -> &str;

    /// The pinned release it asks, so that costs and calibration are those of one model.
    fn release(&self) -> &str;

    /// The most tokens it writes in one answer: reserved before it is asked.
    fn most_written(&self) -> u32;

    /// Asks `question`.
    fn ask(self: Arc<Self>, question: Arc<Question>) -> Asking;
}

/// An answer on its way.
pub type Asking = Pin<Box<dyn Future<Output = Result<Reply, ProviderError>> + Send>>;

/// What a provider answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Which option, counted from 0.
    pub pick: usize,
    /// The odds of each option, in basis points.
    pub odds: Vec<u16>,
    /// What the call used.
    pub usage: Usage,
}

impl Reply {
    /// Whether it answers a question with `options` options: it picks one of them, and gives odds
    /// that add up to [`WHOLE`].
    #[must_use]
    pub fn fits(&self, options: usize) -> bool {
        self.pick < options
            && self.odds.len() == options
            && self.odds.iter().map(|&bps| u32::from(bps)).sum::<u32>() == u32::from(WHOLE)
    }
}

/// Tokens a call used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Tokens the provider read.
    pub read: u64,
    /// Tokens it wrote.
    pub written: u64,
}

impl Usage {
    /// Both together.
    #[must_use]
    pub const fn total(self) -> u64 {
        self.read.saturating_add(self.written)
    }

    pub(crate) const fn add(&mut self, other: Self) {
        self.read = self.read.saturating_add(other.read);
        self.written = self.written.saturating_add(other.written);
    }
}

/// Why a provider did not answer. It never holds a key or what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ProviderError(pub String);
