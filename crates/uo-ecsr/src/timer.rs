//! Deterministic hierarchical timer wheel keyed by simulation tick.
//!
//! Four levels of 64 slots cover `2^24` ticks (~9.7 days at 20 Hz); later deadlines wait in an
//! overflow bucket that is re-examined every `2^24` ticks. Scheduling and cancelling are O(1)
//! (cancellation is lazy: a cancelled id is dropped from the live table and skipped when its
//! slot is swept). Timers due on the same tick fire in insertion order, so the overall firing
//! order is `(due tick, insertion sequence)` on every run.

use std::collections::{HashMap, HashSet};

use uo_types::Serial;

/// Bits of tick covered by one wheel level.
pub const WHEEL_BITS: u32 = 6;
/// Slots per wheel level.
pub const WHEEL_SLOTS: usize = 1 << WHEEL_BITS;
/// Number of wheel levels before the overflow bucket.
pub const WHEEL_LEVELS: usize = 4;
/// Ticks covered by the wheel levels; later deadlines wait in the overflow bucket.
pub const WHEEL_SPAN: u64 = 1 << (WHEEL_BITS as usize * WHEEL_LEVELS);

const SLOT_MASK: u64 = WHEEL_SLOTS as u64 - 1;

/// Stable handle of a scheduled timer; also its insertion sequence number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId(pub u64);

/// Small, data-only payload carried by a timer. Its meaning belongs to whoever scheduled it
/// (`kind` is a caller-defined discriminant, `arg` a free argument): no closures, so a timer is
/// always serialisable and replayable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TimerPayload {
    /// Caller-defined timer kind (e.g. "swing", "decay", "spell-effect").
    pub kind: u16,
    /// Caller-defined argument.
    pub arg: u32,
}

/// A timer that came due during a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FiredTimer {
    /// Handle returned when the timer was scheduled.
    pub id: TimerId,
    /// Tick at which it fired.
    pub due: u64,
    /// Entity the timer targets.
    pub target: Serial,
    /// Its payload.
    pub payload: TimerPayload,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    due: u64,
    target: Serial,
    payload: TimerPayload,
}

/// Hierarchical timer wheel. See the module docs for its ordering guarantees.
#[derive(Debug, Clone)]
pub struct TimerWheel {
    now: u64,
    next_seq: u64,
    slots: Vec<Vec<u64>>,
    overflow: Vec<u64>,
    entries: HashMap<u64, Entry>,
    by_target: HashMap<Serial, HashSet<u64>>,
}

impl Default for TimerWheel {
    fn default() -> Self {
        Self::new()
    }
}

impl TimerWheel {
    /// An empty wheel at tick 0.
    #[must_use]
    pub fn new() -> Self {
        Self {
            now: 0,
            next_seq: 0,
            slots: vec![Vec::new(); WHEEL_SLOTS * WHEEL_LEVELS],
            overflow: Vec::new(),
            entries: HashMap::new(),
            by_target: HashMap::new(),
        }
    }

    /// The last tick this wheel has processed.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.now
    }

    /// Number of live (scheduled, not yet fired or cancelled) timers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when no timer is pending.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Due tick of a pending timer, or `None` if it fired or was cancelled.
    #[must_use]
    pub fn due_of(&self, id: TimerId) -> Option<u64> {
        self.entries.get(&id.0).map(|e| e.due)
    }

    /// Number of pending timers targeting `target`.
    #[must_use]
    pub fn pending_for(&self, target: Serial) -> usize {
        self.by_target.get(&target).map_or(0, HashSet::len)
    }

    /// Schedules a timer for absolute tick `due`. A deadline at or before [`Self::now`] is
    /// clamped to the next tick, so a timer never fires in the past or twice in one tick.
    pub fn schedule_at(&mut self, due: u64, target: Serial, payload: TimerPayload) -> TimerId {
        let due = due.max(self.now + 1);
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.insert(
            seq,
            Entry {
                due,
                target,
                payload,
            },
        );
        self.by_target.entry(target).or_default().insert(seq);
        self.place(seq, due);
        TimerId(seq)
    }

    /// Cancels a pending timer. Returns `false` if it already fired or was cancelled.
    pub fn cancel(&mut self, id: TimerId) -> bool {
        let Some(entry) = self.entries.remove(&id.0) else {
            return false;
        };
        self.unindex(entry.target, id.0);
        true
    }

    /// Cancels every pending timer targeting `target` (despawn). Returns how many were dropped.
    pub fn cancel_target(&mut self, target: Serial) -> usize {
        let Some(ids) = self.by_target.remove(&target) else {
            return 0;
        };
        for id in &ids {
            self.entries.remove(id);
        }
        ids.len()
    }

    /// Processes every tick up to and including `tick`, returning the timers that came due in
    /// `(due, insertion sequence)` order. Ticks at or before [`Self::now`] are no-ops.
    pub fn advance_to(&mut self, tick: u64) -> Vec<FiredTimer> {
        let mut fired = Vec::new();
        if self.entries.is_empty() && tick > self.now {
            // Nothing can fire: drop stale (cancelled) ids and jump.
            self.slots.iter_mut().for_each(Vec::clear);
            self.overflow.clear();
            self.now = tick;
            return fired;
        }
        while self.now < tick {
            let idle = self.idle_until().min(tick);
            if idle > self.now {
                self.now = idle;
            } else {
                self.step(&mut fired);
            }
        }
        fired
    }

    /// Last tick that is provably a no-op: with every slot below level `k` empty, nothing can
    /// fire or cascade before the next multiple of `64^k`.
    fn idle_until(&self) -> u64 {
        let lowest = (0..WHEEL_LEVELS)
            .find(|&level| {
                self.slots[level * WHEEL_SLOTS..(level + 1) * WHEEL_SLOTS]
                    .iter()
                    .any(|slot| !slot.is_empty())
            })
            .unwrap_or(WHEEL_LEVELS);
        if lowest == 0 {
            return self.now;
        }
        let boundary = 1u64 << (WHEEL_BITS as usize * lowest);
        (self.now / boundary + 1) * boundary - 1
    }

    fn step(&mut self, fired: &mut Vec<FiredTimer>) {
        self.now += 1;
        let t = self.now;
        // Cascade from the farthest bucket down so re-placed timers can keep falling.
        if t.is_multiple_of(WHEEL_SPAN) {
            let ids = std::mem::take(&mut self.overflow);
            self.replace_all(ids);
        }
        for level in (1..WHEEL_LEVELS).rev() {
            let shift = WHEEL_BITS as usize * level;
            if t & ((1u64 << shift) - 1) == 0 {
                let slot = level * WHEEL_SLOTS + slot_index(t, shift);
                let ids = std::mem::take(&mut self.slots[slot]);
                self.replace_all(ids);
            }
        }
        let start = fired.len();
        let ids = std::mem::take(&mut self.slots[slot_index(t, 0)]);
        for seq in ids {
            let Some(entry) = self.entries.get(&seq).copied() else {
                continue; // cancelled
            };
            if entry.due != t {
                self.place(seq, entry.due);
                continue;
            }
            self.entries.remove(&seq);
            self.unindex(entry.target, seq);
            fired.push(FiredTimer {
                id: TimerId(seq),
                due: t,
                target: entry.target,
                payload: entry.payload,
            });
        }
        fired[start..].sort_by_key(|f| f.id);
    }

    fn replace_all(&mut self, ids: Vec<u64>) {
        for seq in ids {
            if let Some(due) = self.entries.get(&seq).map(|e| e.due) {
                self.place(seq, due);
            }
        }
    }

    /// Puts a live timer in the slot that will be swept exactly at (or cascade towards) `due`.
    fn place(&mut self, seq: u64, due: u64) {
        let delta = due.saturating_sub(self.now);
        for level in 0..WHEEL_LEVELS {
            let shift = WHEEL_BITS as usize * level;
            if delta < 1u64 << (shift + WHEEL_BITS as usize) {
                self.slots[level * WHEEL_SLOTS + slot_index(due, shift)].push(seq);
                return;
            }
        }
        self.overflow.push(seq);
    }

    fn unindex(&mut self, target: Serial, seq: u64) {
        if let Some(set) = self.by_target.get_mut(&target) {
            set.remove(&seq);
            if set.is_empty() {
                self.by_target.remove(&target);
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation)] // masked to 6 bits
const fn slot_index(tick: u64, shift: usize) -> usize {
    ((tick >> shift) & SLOT_MASK) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Serial = Serial::new(1);
    const B: Serial = Serial::new(2);

    fn payload(kind: u16) -> TimerPayload {
        TimerPayload { kind, arg: 0 }
    }

    #[test]
    fn fires_exactly_on_due_tick_across_levels() {
        let mut wheel = TimerWheel::new();
        let delays = [
            1, 2, 63, 64, 65, 127, 4095, 4096, 4097, 262_143, 262_144, 300_001,
        ];
        let ids: Vec<(u64, TimerId)> = delays
            .iter()
            .map(|&d| (d, wheel.schedule_at(d, A, payload(0))))
            .collect();
        let mut seen = Vec::new();
        for _ in 0..300_001 {
            let now = wheel.now() + 1;
            for f in wheel.advance_to(now) {
                assert_eq!(f.due, now);
                seen.push((f.due, f.id));
            }
        }
        assert_eq!(seen, ids);
        assert!(wheel.is_empty());
    }

    #[test]
    fn late_schedule_crosses_levels_from_unaligned_now() {
        let mut wheel = TimerWheel::new();
        wheel.advance_to(37); // unaligned with every level boundary
        let due = 37 + 64 * 64 + 5;
        let id = wheel.schedule_at(due, A, payload(1));
        assert!(wheel.advance_to(due - 1).is_empty());
        let fired = wheel.advance_to(due);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].id, id);
        assert_eq!(fired[0].due, due);
    }

    #[test]
    fn overflow_bucket_beyond_wheel_span() {
        let mut wheel = TimerWheel::new();
        let due = WHEEL_SPAN + 70;
        let id = wheel.schedule_at(due, B, payload(2));
        // Keep a near timer alive so the empty-wheel fast path cannot skip the cascade logic.
        let near = wheel.schedule_at(WHEEL_SPAN - 1, A, payload(3));
        assert!(wheel.advance_to(WHEEL_SPAN - 2).is_empty());
        let fired = wheel.advance_to(due);
        let ids: Vec<TimerId> = fired.iter().map(|f| f.id).collect();
        assert_eq!(ids, vec![near, id]);
        assert_eq!(fired[1].due, due);
    }

    #[test]
    fn same_tick_fires_in_insertion_order() {
        let mut wheel = TimerWheel::new();
        // Inserted at different levels but all due on tick 4100.
        wheel.advance_to(0);
        let first = wheel.schedule_at(4100, B, payload(1));
        wheel.advance_to(4050);
        let second = wheel.schedule_at(4100, A, payload(2));
        let third = wheel.schedule_at(4100, B, payload(3));
        let early = wheel.schedule_at(4099, A, payload(4));
        let fired = wheel.advance_to(4100);
        let order: Vec<TimerId> = fired.iter().map(|f| f.id).collect();
        assert_eq!(order, vec![early, first, second, third]);
    }

    #[test]
    fn cancel_and_cancel_target() {
        let mut wheel = TimerWheel::new();
        let a1 = wheel.schedule_at(10, A, payload(1));
        let a2 = wheel.schedule_at(5000, A, payload(2));
        let b1 = wheel.schedule_at(10, B, payload(3));
        assert!(wheel.cancel(a1));
        assert!(!wheel.cancel(a1));
        assert_eq!(wheel.pending_for(A), 1);
        assert_eq!(wheel.cancel_target(A), 1);
        assert_eq!(wheel.due_of(a2), None);
        let fired = wheel.advance_to(6000);
        assert_eq!(fired.iter().map(|f| f.id).collect::<Vec<_>>(), vec![b1]);
        assert!(wheel.is_empty());
    }

    #[test]
    fn past_deadline_clamps_to_next_tick() {
        let mut wheel = TimerWheel::new();
        wheel.advance_to(100);
        let id = wheel.schedule_at(3, A, payload(0));
        assert_eq!(wheel.due_of(id), Some(101));
        assert_eq!(wheel.advance_to(101).len(), 1);
    }
}
