//! Per-session known-set differ used to drive area-of-interest updates.
//!
//! A [`VisibilityTracker`] is a wire-free "what can this player see" memory. Each tick the
//! shard computes the set of entities in range (for example with
//! [`EcsrWorld::entities_in_range`](crate::world::EcsrWorld::entities_in_range)) and hands it
//! to [`VisibilityTracker::update`]. The returned [`ViewDiff`] says which entities entered and
//! left the view as plain domain facts; `uo-world` decides which packets describe them.

use std::collections::BTreeSet;

use uo_types::Serial;

/// Entities that entered or left a view. Both lists are sorted by serial.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewDiff {
    /// Entities that are visible now but were not before.
    pub entered: Vec<Serial>,
    /// Entities that were visible before but are not now.
    pub left: Vec<Serial>,
}

impl ViewDiff {
    /// `true` when the view did not change.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entered.is_empty() && self.left.is_empty()
    }
}

/// The set of entities one session currently knows about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VisibilityTracker {
    known: BTreeSet<Serial>,
}

impl VisibilityTracker {
    /// Creates a tracker that knows nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            known: BTreeSet::new(),
        }
    }

    /// Entities currently in the view, in ascending serial order.
    pub fn known(&self) -> impl Iterator<Item = Serial> + '_ {
        self.known.iter().copied()
    }

    /// Number of entities currently in the view.
    #[must_use]
    pub fn len(&self) -> usize {
        self.known.len()
    }

    /// `true` when the view is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// Drops `serial` from the view without reporting it as left. Use it when the entity is
    /// gone for good (despawned) and the leave message is sent, or must not be sent, by the
    /// caller.
    pub fn forget(&mut self, serial: Serial) {
        self.known.remove(&serial);
    }

    /// Replaces the view with `visible` (any order, duplicates allowed) and returns what changed.
    pub fn update(&mut self, visible: Vec<Serial>) -> ViewDiff {
        let visible: BTreeSet<Serial> = visible.into_iter().collect();

        let mut entered = Vec::with_capacity(visible.len());
        let mut left = Vec::with_capacity(self.known.len());
        let mut old = self.known.iter().copied().peekable();
        let mut new = visible.iter().copied().peekable();

        // Both sets are sorted, so one merge pass yields both difference lists in order.
        loop {
            match (old.peek().copied(), new.peek().copied()) {
                (Some(a), Some(b)) if a == b => {
                    old.next();
                    new.next();
                }
                (Some(a), Some(b)) if a < b => {
                    left.push(a);
                    old.next();
                }
                (Some(_), Some(b)) => {
                    entered.push(b);
                    new.next();
                }
                (Some(a), None) => {
                    left.push(a);
                    old.next();
                }
                (None, Some(b)) => {
                    entered.push(b);
                    new.next();
                }
                (None, None) => break,
            }
        }

        self.known = visible;
        ViewDiff { entered, left }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn s(raw: u32) -> Serial {
        Serial::new(raw)
    }

    fn known(tracker: &VisibilityTracker) -> Vec<Serial> {
        tracker.known().collect()
    }

    #[test]
    fn first_update_reports_everything_as_entered() {
        let mut tracker = VisibilityTracker::new();
        assert!(tracker.is_empty());

        let diff = tracker.update(vec![s(3), s(1), s(2)]);
        assert_eq!(diff.entered, vec![s(1), s(2), s(3)]);
        assert!(diff.left.is_empty());
        assert!(!diff.is_empty());
        assert_eq!(known(&tracker), vec![s(1), s(2), s(3)]);
        assert_eq!(tracker.len(), 3);
    }

    #[test]
    fn unchanged_view_produces_an_empty_diff() {
        let mut tracker = VisibilityTracker::new();
        tracker.update(vec![s(5), s(2), s(9)]);

        // Order and duplicates in the input must not matter.
        let diff = tracker.update(vec![s(9), s(2), s(5), s(2)]);
        assert_eq!(diff, ViewDiff::default());
        assert!(diff.is_empty());
        assert_eq!(known(&tracker), vec![s(2), s(5), s(9)]);
    }

    #[test]
    fn partial_change_reports_entered_and_left_sorted() {
        let mut tracker = VisibilityTracker::new();
        tracker.update(vec![s(1), s(4), s(8), s(6)]);

        let diff = tracker.update(vec![s(7), s(4), s(3), s(9)]);
        assert_eq!(diff.entered, vec![s(3), s(7), s(9)]);
        assert_eq!(diff.left, vec![s(1), s(6), s(8)]);
        assert_eq!(known(&tracker), vec![s(3), s(4), s(7), s(9)]);
    }

    #[test]
    fn empty_view_reports_everything_as_left() {
        let mut tracker = VisibilityTracker::new();
        tracker.update(vec![s(2), s(1)]);

        let diff = tracker.update(Vec::new());
        assert!(diff.entered.is_empty());
        assert_eq!(diff.left, vec![s(1), s(2)]);
        assert!(tracker.is_empty());
        assert_eq!(tracker.len(), 0);
    }

    #[test]
    fn forget_removes_silently_and_changes_the_next_diff() {
        let mut tracker = VisibilityTracker::new();
        tracker.update(vec![s(1), s(2), s(3)]);

        tracker.forget(s(2));
        tracker.forget(s(2));
        tracker.forget(s(77));
        assert_eq!(known(&tracker), vec![s(1), s(3)]);

        // The forgotten entity is gone from memory: it is not reported as left...
        let diff = tracker.update(vec![s(1), s(3)]);
        assert!(diff.is_empty());

        // ...and coming back it is reported as entered again.
        let diff = tracker.update(vec![s(1), s(2), s(3)]);
        assert_eq!(diff.entered, vec![s(2)]);
        assert!(diff.left.is_empty());
    }

    #[test]
    fn known_iterates_in_ascending_order() {
        let mut tracker = VisibilityTracker::new();
        let input: Vec<Serial> = (0..64).rev().map(|i| s(i + 1)).collect();
        tracker.update(input);

        let known: Vec<Serial> = tracker.known().collect();
        assert_eq!(known.first(), Some(&s(1)));
        assert_eq!(known.last(), Some(&s(64)));
        assert!(known.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn two_trackers_are_independent() {
        let mut alice = VisibilityTracker::default();
        let mut bob = VisibilityTracker::new();
        alice.update(vec![s(1)]);
        bob.update(vec![s(2)]);

        assert_eq!(known(&alice), vec![s(1)]);
        assert_eq!(known(&bob), vec![s(2)]);
        assert_eq!(alice.update(vec![s(2)]).left, vec![s(1)]);
        assert_eq!(known(&bob), vec![s(2)]);
    }

    #[test]
    fn diff_matches_a_bruteforce_set_difference() {
        let mut tracker = VisibilityTracker::new();
        let round = |seed: u32| -> Vec<Serial> {
            (0..40u32)
                .filter(|i| !(i * 7 + seed * 13).is_multiple_of(5))
                .map(|i| s(i + 1))
                .collect()
        };
        let before = round(1);
        tracker.update(before.clone());

        let after = round(2);
        let diff = tracker.update(after.clone());
        let mut expected_entered: Vec<Serial> = after
            .iter()
            .filter(|s| !before.contains(s))
            .copied()
            .collect();
        let mut expected_left: Vec<Serial> = before
            .iter()
            .filter(|s| !after.contains(s))
            .copied()
            .collect();
        expected_entered.sort_unstable();
        expected_left.sort_unstable();
        assert_eq!(diff.entered, expected_entered);
        assert_eq!(diff.left, expected_left);
        assert!(!diff.entered.is_empty() && !diff.left.is_empty());
    }
}
