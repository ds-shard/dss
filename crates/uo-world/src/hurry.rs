//! A test aid: the Labyrinth in a hurry ([`crate::ShardConfig::labyrinth_hurry`]), for a load
//! run or a tester that cannot wait two hours for a cycle to go round (RFC-0033 §2.2).
//!
//! The timetable stays as it is. Once a stretch of it (Blue open, both shut, Red open, both shut
//! until the expulsion) has lasted as many ticks as the setting allows, the shard's tick leaps
//! to the end of the stretch. The tick is the shard's only clock, so whatever else was to happen
//! in the ticks left out is due at once, and the op-log holds the ticks its commands ran at: a
//! replay needs to know nothing of the leap.

use uo_ecsr::PortalKind;

use crate::state::ShardState;

impl ShardState {
    /// Leaps to the end of the timetable's running stretch once it has lasted
    /// [`crate::ShardConfig::labyrinth_hurry`] ticks. Called before anything else in a tick;
    /// nothing leaps without the setting or between cycles.
    pub(crate) fn hurry_labyrinth(&mut self) {
        let Some(most) = self.config.labyrinth_hurry else {
            return;
        };
        let Some((_, cycle)) = self.world.active_cycle() else {
            return;
        };
        let mut marks = vec![cycle.start_tick, cycle.floor1_expulsion_tick];
        for (_, gate) in self.world.portal_gates() {
            if matches!(gate.kind, PortalKind::Blue | PortalKind::Red) {
                marks.extend([gate.opens_tick, gate.closes_tick]);
            }
        }
        // The tick this one is logged as, as the timetable's are (`CommandRules::tick`).
        let now = self.tick.saturating_add(1);
        let since = marks.iter().copied().filter(|&mark| mark <= now).max();
        let next = marks.iter().copied().filter(|&mark| mark > now).min();
        if let (Some(since), Some(next)) = (since, next)
            && now - since >= u64::from(most)
        {
            self.tick = next - 1;
        }
    }
}
