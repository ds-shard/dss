//! What a hunting bot knows of the creatures around it (RFC-0022 §3), read from the packets a
//! client draws them by: it goes for the nearest and stays on it until it falls or gets away.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use uo_types::Serial;

/// How far off a creature may be for a bot to go for it, in tiles: what a client is shown.
const SIGHT: u16 = uo_world::DEFAULT_AOI_RANGE;
/// How often a bot asks again for the fight it is in: a knockout ends it on the shard's side.
const ASK_AGAIN: Duration = Duration::from_secs(3);
/// Steps refused in a row after which a bot stands still for [`BREATHER`]: it is walled in, or
/// lies knocked out, and a client does not run on the spot either.
const REFUSALS: u8 = 5;
const BREATHER: Duration = Duration::from_secs(1);

type Tile = (u16, u16);

/// The hunt of one bot.
#[derive(Debug, Default)]
pub(crate) struct Hunt {
    /// Every creature on its screen.
    seen: BTreeMap<Serial, Tile>,
    foe: Option<Serial>,
    asked: Option<Instant>,
    refused: u8,
    stands_until: Option<Instant>,
}

/// Whether `body` is a person's or a ghost's.
const fn is_person(body: u16) -> bool {
    matches!(body, 0x0190..=0x0193)
}

fn apart(a: Tile, b: Tile) -> u16 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

impl Hunt {
    /// A mobile of `body` came into view, or moved, at `at`.
    pub(crate) fn see(&mut self, mobile: Serial, body: u16, at: Tile) {
        if !is_person(body) {
            self.seen.insert(mobile, at);
        }
    }

    /// `mobile` left the screen.
    pub(crate) fn lose(&mut self, mobile: Serial) {
        self.seen.remove(&mobile);
    }

    /// The bot is on another map: nothing it saw is there.
    pub(crate) fn arrive(&mut self) {
        *self = Self::default();
    }

    /// The creature a bot at `from` is on, and where: the nearest, but for one just as near as
    /// the one it already fights.
    pub(crate) fn foe(&mut self, from: Tile) -> Option<(Serial, Tile)> {
        let current = self.foe;
        let near = self.seen.iter().map(|(&foe, &at)| (foe, at));
        let nearest = near
            .filter(|&(_, at)| apart(from, at) <= SIGHT)
            .min_by_key(|&(foe, at)| (apart(from, at), Some(foe) != current, foe));
        let foe = nearest.map(|(foe, _)| foe);
        if foe != current {
            self.foe = foe;
            self.asked = None;
        }
        nearest
    }

    /// Whether to ask the shard for the fight at `now`: with a new foe, and now and then.
    pub(crate) fn asks(&mut self, now: Instant) -> bool {
        let due = self.asked.is_none_or(|asked| now - asked >= ASK_AGAIN);
        if due {
            self.asked = Some(now);
        }
        due
    }

    /// The shard refused a step at `now`.
    pub(crate) fn step_refused(&mut self, now: Instant) {
        self.refused += 1;
        if self.refused >= REFUSALS {
            self.refused = 0;
            self.stands_until = Some(now + BREATHER);
        }
    }

    /// The shard took a step.
    pub(crate) const fn stepped(&mut self) {
        self.refused = 0;
    }

    /// Whether the bot stands still at `now`.
    pub(crate) fn stands(&self, now: Instant) -> bool {
        self.stands_until.is_some_and(|until| now < until)
    }
}

/// Whether a bot at `from` reaches somebody at `to` with a sword.
pub(crate) fn in_reach(from: Tile, to: Tile) -> bool {
    apart(from, to) <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOBLIN: u16 = 0x0011;
    const A: Serial = Serial::new(1);
    const B: Serial = Serial::new(2);

    #[test]
    fn a_bot_goes_for_the_nearest_creature_and_stays_on_it() {
        let mut hunt = Hunt::default();
        assert_eq!(hunt.foe((50, 50)), None);
        hunt.see(Serial::new(9), 0x0190, (50, 51));
        assert_eq!(hunt.foe((50, 50)), None, "people are left alone");
        hunt.see(B, GOBLIN, (53, 50));
        hunt.see(A, GOBLIN, (50, 80));
        assert_eq!(hunt.foe((50, 50)), Some((B, (53, 50))));
        hunt.see(A, GOBLIN, (47, 50));
        assert_eq!(hunt.foe((50, 50)), Some((B, (53, 50))), "as near as A");
        hunt.see(A, GOBLIN, (48, 50));
        assert_eq!(hunt.foe((50, 50)), Some((A, (48, 50))));
        hunt.lose(A);
        assert_eq!(hunt.foe((50, 50)), Some((B, (53, 50))));
        hunt.arrive();
        assert_eq!(hunt.foe((50, 50)), None);
    }

    #[test]
    fn a_fight_is_asked_for_once_and_then_now_and_then() {
        let now = Instant::now();
        let mut hunt = Hunt::default();
        hunt.see(A, GOBLIN, (50, 51));
        assert!(hunt.foe((50, 50)).is_some());
        assert!(hunt.asks(now));
        assert!(!hunt.asks(now + Duration::from_secs(1)));
        assert!(hunt.asks(now + ASK_AGAIN));
        hunt.lose(A);
        hunt.see(B, GOBLIN, (50, 51));
        assert!(hunt.foe((50, 50)).is_some());
        assert!(hunt.asks(now + ASK_AGAIN), "another foe");
    }

    #[test]
    fn a_bot_that_cannot_move_stands_for_a_while() {
        let now = Instant::now();
        let mut hunt = Hunt::default();
        for _ in 1..REFUSALS {
            hunt.step_refused(now);
        }
        assert!(!hunt.stands(now));
        hunt.stepped();
        hunt.step_refused(now);
        assert!(!hunt.stands(now), "a step in between");
        for _ in 1..REFUSALS {
            hunt.step_refused(now);
        }
        assert!(hunt.stands(now));
        assert!(!hunt.stands(now + BREATHER));
    }
}
