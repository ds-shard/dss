//! The commands on what players leave on the ground (RFC-0021 §6).

use super::*;

/// What becomes of an item that a player left on the ground. The shard gives each: nobody does one
/// of its own will.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LitterCmd {
    /// The time of `item`, which lies on the ground, starts: it goes at `until_tick`. One that had
    /// a time already has this one from now on. How long that is, is the shard's rule.
    Leave {
        /// The item.
        item: Serial,
        /// Tick from which it goes.
        until_tick: u64,
    },
    /// The time of `item` is up: it goes, with everything in it. Refused before its tick, for one
    /// that nobody left or that is off the ground, and for one that is kept for good or holds
    /// something that is (`EcsrWorld::keeps_for_good`).
    Decay {
        /// The item.
        item: Serial,
    },
}
