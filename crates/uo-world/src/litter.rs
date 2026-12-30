//! What players leave on the ground goes after a while (RFC-0021 §6).
//!
//! Only what a player's own hand left there has a time: dropped, thrown, or made with a full
//! backpack. What the shard or its operator placed never had one. The time is kept in the world
//! (`uo_ecsr`'s `Litter`), as a tick, so it is saved, and goes on after a restart where it was.
//!
//! Who puts something in a container or onto a pile that has a time starts that time again:
//! whoever left the last thing there finds it for as long as the first. Nothing else does.

use uo_ecsr::{DropTarget, GameCommand, LitterCmd};
use uo_types::Serial;

use crate::chemistry::Perishable;
use crate::state::ShardState;

/// Ticks that what a player left on the ground lies there: an hour at 20 ticks a second, as in
/// RunUO. It is enough to go to the bank and come back for the rest, and half of what the first
/// floor stays open, whose end clears it anyway.
pub(crate) const LITTER_TICKS: u64 = 72_000;

/// Most items that go in one tick. The rest go on the next ones, those due first before the
/// others.
pub(crate) const MAX_DECAYS_PER_TICK: usize = 32;

impl ShardState {
    /// A player put `item` down at `target`.
    pub(crate) fn put_down_by_a_player(&mut self, item: Serial, target: &DropTarget) {
        let into = match *target {
            DropTarget::Ground { .. } => return self.start_litter(item),
            DropTarget::Container { container, .. } => container,
            DropTarget::Stack { stack } => stack,
        };
        let lying = self.outermost_container(into);
        // Nobody's backpack has a time, nor has what the shard placed.
        if self.world.litter_until(lying).is_some() {
            self.start_litter(lying);
        }
    }

    /// A player threw `item`. If the blow broke it, what was in it lies there instead; `noted` is
    /// what the blow could break, as it was before.
    pub(crate) fn thrown_by_a_player(&mut self, item: Serial, noted: &[Perishable]) {
        let broken = noted
            .iter()
            .find(|was| was.item == item && !self.world.contains(item));
        let left = broken.map_or_else(|| vec![item], |was| was.held.clone());
        for item in left {
            if self.world.ground_item(item).is_ok() {
                self.start_litter(item);
            }
        }
    }

    /// `item`, which lies on the ground, goes in [`LITTER_TICKS`] from now.
    pub(crate) fn start_litter(&mut self, item: Serial) {
        // Commands are applied at the tick after this one (`CommandRules::tick`).
        let until_tick = self.tick.saturating_add(1).saturating_add(LITTER_TICKS);
        // Refused only for what is no longer there.
        let _ = self.apply_command(GameCommand::Litter(LitterCmd::Leave { item, until_tick }));
    }

    /// Takes away what players left on the ground whose time is up, with everything in it, and off
    /// the screens (`0x1D`). What is kept for good (`EcsrWorld::keeps_for_good`), or holds
    /// something that is, stays, and is looked at again in [`LITTER_TICKS`].
    pub(crate) async fn run_litter(&mut self) {
        let now = self.tick.saturating_add(1);
        for item in self.world.litter_due(now, MAX_DECAYS_PER_TICK) {
            if self.world.keeps_for_good(item) {
                self.start_litter(item);
                continue;
            }
            let lay = self.world.ground_item(item).ok();
            let decay = GameCommand::Litter(LitterCmd::Decay { item });
            if self.apply_command(decay).is_err() {
                continue;
            }
            for state in self.sessions.values_mut() {
                let world = &self.world;
                state.open_containers.retain(|&open| world.contains(open));
            }
            self.show_gone(item, None, lay).await;
        }
    }
}
