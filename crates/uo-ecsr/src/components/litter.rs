//! What a player leaves on the ground (RFC-0021 §6).

use flecs_ecs::prelude::*;

/// An item that a player left on the ground, which goes when its time is up. Instance-only: it is
/// set as the item is left there and leaves it with the ground.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Litter {
    /// Tick from which it goes, if it lies on the ground then.
    pub until_tick: u64,
}
