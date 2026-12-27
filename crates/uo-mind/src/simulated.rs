//! A model that is only played: it calls nobody, costs nothing, takes as long as it is told to
//! and picks by dice. It stands where a real one will, so that budgets, delays and what the
//! shard does with a choice can be measured before one is paid for.

use std::sync::Arc;
use std::time::Duration;

use crate::Question;
use crate::provider::{Asking, Provider, ProviderError, Reply, Usage, WHOLE};

/// How long a played model takes: log-normal, as network round trips are, so a few answers take
/// much longer than most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Latency {
    /// Half of the answers take less.
    pub median: Duration,
    /// One in twenty takes longer.
    pub p95: Duration,
}

impl Latency {
    /// The latency of an answer that `dice` (even over all of `u64`) falls on.
    fn of(self, dice: u64) -> Duration {
        /// How many standard deviations above the mean one in twenty lies.
        const P95: f64 = 1.644_853_6;
        let median = self.median.as_secs_f64();
        let spread = (self.p95.as_secs_f64() / median.max(1e-6)).max(1.0).ln() / P95;
        // Two even draws make a normal one (Box and Muller).
        let even = |bits: u64| (bits as f64 + 1.0) / (f64::from(u32::MAX) + 2.0);
        let (one, other) = (even(dice >> 32), even(dice & u64::from(u32::MAX)));
        let normal = (-2.0 * one.ln()).sqrt() * (std::f64::consts::TAU * other).cos();
        Duration::from_secs_f64((median * (spread * normal).exp()).min(3_600.0))
    }
}

/// The played model. Its choices follow from its seed and the question alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Simulated {
    /// Another seed, other choices.
    pub seed: u64,
    /// How long it takes.
    pub latency: Latency,
    /// How many calls in a thousand fail, after as long as an answer would take.
    pub failures: u16,
    /// The tokens it says it wrote in each answer.
    pub writes: u32,
}

impl Default for Simulated {
    /// A model that answers typed questions over the network and writes nothing: provisional
    /// figures, to be replaced by those of the model the owner picks.
    fn default() -> Self {
        Self {
            seed: 0x0018_2026,
            latency: Latency {
                median: Duration::from_millis(300),
                p95: Duration::from_millis(900),
            },
            failures: 5,
            writes: 0,
        }
    }
}

impl Simulated {
    /// The odds it gives `options` options and the one it picks.
    fn choose(options: usize, mut dice: u64) -> (usize, Vec<u16>) {
        let weights: Vec<u64> = (0..options)
            .map(|_| {
                dice = splitmix64(dice);
                1 + dice % 1_000
            })
            .collect();
        let all: u64 = weights.iter().sum();
        let whole = u64::from(WHOLE);
        let mut odds: Vec<u16> = weights
            .iter()
            .map(|weight| u16::try_from(weight * whole / all.max(1)).unwrap_or(WHOLE))
            .collect();
        // What rounding down lost goes to the first.
        let given: u16 = odds.iter().sum();
        if let Some(first) = odds.first_mut() {
            *first += WHOLE - given;
        }
        let drawn = u16::try_from(splitmix64(dice) % whole).unwrap_or(0);
        let mut below = 0;
        let pick = odds.iter().position(|&bps| {
            below += bps;
            drawn < below
        });
        (pick.unwrap_or(0), odds)
    }
}

impl Provider for Simulated {
    fn name(&self) -> &str {
        "simulated"
    }

    fn release(&self) -> &str {
        "dice-1"
    }

    fn most_written(&self) -> u32 {
        self.writes
    }

    fn ask(self: Arc<Self>, question: Arc<Question>) -> Asking {
        Box::pin(async move {
            let text = question.text();
            let heard = text.bytes().fold(self.seed ^ question.id, |hash, byte| {
                splitmix64(hash ^ u64::from(byte))
            });
            tokio::time::sleep(self.latency.of(splitmix64(heard ^ 1))).await;
            if splitmix64(heard ^ 2) % 1_000 < u64::from(self.failures) {
                return Err(ProviderError("a played failure".to_string()));
            }
            let (pick, odds) = Self::choose(question.options.len(), heard);
            Ok(Reply {
                pick,
                odds,
                usage: Usage {
                    read: u64::from(question.tokens()),
                    written: u64::from(self.writes),
                },
            })
        })
    }
}

const fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_gives_whole_odds_and_picks_by_them() {
        let mut picked = [0u32; 4];
        let mut expected = [0.0f64; 4];
        for dice in 0..20_000 {
            let (pick, odds) = Simulated::choose(4, dice);
            let reply = Reply {
                pick,
                odds,
                usage: Usage::default(),
            };
            assert!(reply.fits(4), "{reply:?}");
            picked[pick] += 1;
            for (sum, &bps) in expected.iter_mut().zip(&reply.odds) {
                *sum += f64::from(bps) / f64::from(WHOLE);
            }
        }
        for (got, want) in picked.iter().zip(expected) {
            assert!((f64::from(*got) - want).abs() < 300.0, "{got} vs {want}");
        }
    }

    #[test]
    fn it_takes_as_long_as_it_is_told_to() {
        let latency = Simulated::default().latency;
        let mut took: Vec<Duration> = (0..20_000).map(|i| latency.of(splitmix64(i))).collect();
        took.sort_unstable();
        for (at, want) in [
            (took.len() / 2, latency.median),
            (took.len() * 19 / 20, latency.p95),
        ] {
            let off = took[at].as_secs_f64() / want.as_secs_f64();
            assert!((0.95..1.05).contains(&off), "{:?} vs {want:?}", took[at]);
        }
    }
}
