//! Utility AI, the second of the four layers a mind decides with (RFC-0018 §1).
//!
//! The first layer, plain rules, says what a mind may do at all. This one says how much each of
//! those things is worth doing now: a worth of its own, scaled by whatever speaks for it. The
//! best is done, or by dice one that is nearly as good, so that two people alike are not always
//! met alike. It costs a few multiplications, asks nobody and, given the same dice, always says
//! the same. Models, the layers above, are asked what this one ranked, and when they give no
//! answer its choice stands.

use uo_mind::WHOLE;

/// The most a [`Reason`] or a worth can be.
pub(crate) const FULL: u16 = 1_000;
/// What is worth at least this much of the best, in thousandths, may be done in its place.
const NEARLY: u32 = 750;

/// Something that speaks for an act.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reason {
    /// What it is, for the op-log.
    pub what: &'static str,
    /// How much of the act's worth it leaves, up to [`FULL`].
    pub weight: u16,
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.what, self.weight)
    }
}

/// Where `value` stands between `from`, which is `low`, and `to`, which is [`FULL`].
pub(crate) fn rise(value: u64, from: u64, to: u64, low: u16) -> u16 {
    let low = low.min(FULL);
    if value >= to {
        return FULL;
    }
    let way = value.saturating_sub(from) * u64::from(FULL - low) / to.saturating_sub(from).max(1);
    low + u16::try_from(way).unwrap_or(FULL - low)
}

/// What an act worth `worth` at its best is worth when `reasons` speak for it.
pub(crate) fn weigh(worth: u16, reasons: &[Reason]) -> u16 {
    let full = u32::from(FULL);
    let score = reasons
        .iter()
        .fold(u32::from(worth.min(FULL)), |score, reason| {
            score * u32::from(reason.weight.min(FULL)) / full
        });
    u16::try_from(score).unwrap_or(FULL)
}

/// How likely each act is done, from what each is worth, in basis points of [`WHOLE`]: nothing
/// for what falls short of the best by more than [`NEARLY`] allows, and by worth for the rest.
/// Empty only when `worths` is.
pub(crate) fn odds(worths: &[u16]) -> Vec<u16> {
    let best = worths.iter().copied().max().unwrap_or(0);
    let near = |worth: u16| u32::from(worth) * u32::from(FULL) >= u32::from(best) * NEARLY;
    // Where nothing is worth anything, all is as good.
    let stake = |worth: u16| match worth {
        _ if best == 0 => 1,
        worth if near(worth) => u32::from(worth),
        _ => 0,
    };
    let all: u32 = worths.iter().map(|&worth| stake(worth)).sum();
    let whole = u32::from(WHOLE);
    let mut odds: Vec<u16> = worths
        .iter()
        .map(|&worth| u16::try_from(stake(worth) * whole / all.max(1)).unwrap_or(WHOLE))
        .collect();
    // What rounding down lost goes to the best.
    let lost = WHOLE - odds.iter().sum::<u16>();
    if let Some(at) = worths.iter().position(|&worth| worth == best) {
        odds[at] += lost;
    }
    odds
}

/// Which act `dice` (even over all of `u64`) falls on.
pub(crate) fn pick(odds: &[u16], dice: u64) -> usize {
    let mut left = dice % u64::from(WHOLE);
    for (at, &odds) in odds.iter().enumerate() {
        let odds = u64::from(odds);
        if left < odds {
            return at;
        }
        left -= odds;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_rises_from_low_to_full() {
        let at = |value| rise(value, 100, 200, 400);
        assert_eq!(
            [at(0), at(100), at(150), at(200), at(999)],
            [400, 400, 700, FULL, FULL]
        );
        assert_eq!(rise(5, 5, 5, 0), FULL);
    }

    #[test]
    fn every_reason_scales_the_worth_of_an_act() {
        let because = |weight| Reason { what: "", weight };
        assert_eq!(weigh(800, &[]), 800);
        assert_eq!(weigh(800, &[because(500)]), 400);
        assert_eq!(weigh(800, &[because(500), because(500)]), 200);
        assert_eq!(weigh(FULL, &[because(FULL), because(0)]), 0);
    }

    #[test]
    fn only_what_is_nearly_the_best_is_ever_done() {
        assert_eq!(odds(&[1_000, 749, 0]), [WHOLE, 0, 0]);
        assert_eq!(odds(&[600, 300, 600]), [5_000, 0, 5_000]);
        assert_eq!(odds(&[700, 600]), [5_385, 4_615]);
        assert_eq!(odds(&[0, 0]), [5_000, 5_000]);
        assert!(odds(&[]).is_empty());
        for worths in [&[1, 1, 1][..], &[1_000; 7], &[333, 444, 555, 1]] {
            assert_eq!(odds(worths).iter().sum::<u16>(), WHOLE, "{worths:?}");
        }
    }

    #[test]
    fn dice_fall_by_the_odds() {
        let odds = [2_500, 0, 7_500];
        assert_eq!(
            [0, 2_499, 2_500, 9_999, 10_000].map(|dice| pick(&odds, dice)),
            [0, 0, 2, 2, 0]
        );
    }
}
