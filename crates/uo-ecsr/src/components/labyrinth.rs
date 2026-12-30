//! Dungeon and Stone: the Labyrinth's cycle and its portals (RFC-0033 §2–3).

use flecs_ecs::prelude::*;
use uo_types::{Facet, Point3D};

/// Ticks after a cycle's start at which the Blue portal closes: 10 minutes at 20 Hz
/// (RFC-0033 §2.2).
pub const BLUE_CLOSES_TICKS: u64 = 12_000;
/// Ticks after a cycle's start at which the Red portal opens: 50 minutes.
pub const RED_OPENS_TICKS: u64 = 60_000;
/// Ticks after a cycle's start at which the Red portal closes: 60 minutes.
pub const RED_CLOSES_TICKS: u64 = 72_000;
/// Ticks after a cycle's start at which the first floor closes and expels everyone on it:
/// 120 minutes.
pub const FLOOR1_EXPULSION_TICKS: u64 = 144_000;
/// Ticks after a cycle's start at which the first floor's ways down to the second open: 60
/// minutes, as the Red portal closes (provisional, RFC-0033 §3.3). They close with the first
/// floor.
pub const DESCENT_OPENS_TICKS: u64 = 72_000;
/// Ticks after a cycle's start at which the second floor closes and expels everyone on it:
/// 180 minutes (RFC-0033 §2.2), an hour after the first floor.
pub const FLOOR2_EXPULSION_TICKS: u64 = 216_000;

/// What a portal is for (RFC-0033 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PortalKind {
    /// The primary portal on the Dimensional Plaza: open for the first 10 minutes.
    Blue,
    /// The late portal on the plaza: open from minute 50 to 60, to the same first floor.
    Red,
    /// A way down to the next floor.
    Descent,
    /// The lower end of a way down (RFC-0045 §4): back up to the floor it came from.
    Ascent,
    /// The way into a rift, an instance opened on demand.
    Rift,
    /// The way out of a rift whose guardian fell (RFC-0043 §6). It has two ends: the one in the
    /// rift's place stands open, and the one outside never opens, for it only leads out.
    RiftExit,
}

/// One monthly cycle of the Labyrinth (RFC-0033 §2), on a social entity. At most one is
/// active at a time. Instance-only.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct LabyrinthCycle {
    /// Which cycle, counted from 1.
    pub cycle_id: u64,
    /// Tick it opened (`x` in RFC-0033 §2.2): every portal and expulsion is timed from it.
    pub start_tick: u64,
    /// Tick the first floor closes and expels everyone on it.
    pub floor1_expulsion_tick: u64,
    /// What this cycle's first floor is dug from (RFC-0040 §3); 0 leaves it as the shard
    /// opened it.
    pub floor1_seed: u64,
    /// Where on its first floor each of those who died for good there fell, in that order. It
    /// is kept here because their records go with them when they are deleted.
    pub fallen: Vec<Point3D>,
    /// Whether it is still running: it stops when its first floor is expelled.
    pub active: bool,
}

/// A portal standing in the world (RFC-0033 §2), on an item entity with a place. Which
/// cycle it belongs to is the active one. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortalGate {
    /// What the portal is for.
    pub kind: PortalKind,
    /// Tick it opens.
    pub opens_tick: u64,
    /// Tick it closes.
    pub closes_tick: u64,
    /// The facet it leads to: a Labyrinth floor.
    pub target_facet: Facet,
    /// Whether whoever enters arrives at a spot the shard draws, not one fixed spot.
    pub random_arrival: bool,
    /// Whether it lets anyone through now: the shard opens and closes it on its ticks.
    pub open: bool,
}

/// The rule of one Labyrinth floor (RFC-0033 §1, §2.2), on a social entity. Floor `n` is
/// facet `n` (`Facet::from_id`). Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorRule {
    /// Which floor, from 1.
    pub floor_number: u8,
    /// Whether the floor starts over every cycle (floors 1 to 5).
    pub resets_on_cycle: bool,
    /// Tick everyone still on the floor is sent back to Rafdonia.
    pub expulsion_tick: u64,
}

/// How an explorer entered the Labyrinth this cycle (RFC-0033 §2.2): pioneers come through
/// the Blue portal, latecomers through the Red. Instance-only, on a mobile.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CycleEntry {
    /// The cycle it entered.
    pub cycle_id: u64,
    /// The portal it came through.
    pub portal: PortalKind,
    /// Tick it entered.
    pub entered_tick: u64,
}
