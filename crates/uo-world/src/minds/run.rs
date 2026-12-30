//! The minds' part of the tick.

use uo_ecsr::{GameCommand, MindTier};

use crate::command::CommandRules;
use crate::senses::sight_of_mind;
use crate::state::ShardState;

impl ShardState {
    /// Drives tiered minds (wake queue, cadenced collective aggregate refreshes, protagonist
    /// homeostasis, and bounded provider dispatches) through [`Self::apply_command`].
    pub(crate) async fn run_minds(&mut self) {
        self.settle_thinkers();
        if self.world.minds().is_empty() {
            return;
        }
        if !self.world.is_recording_facts() {
            self.world.set_fact_recording(true);
        }
        self.collect_uncaused_facts();
        let tick = self.tick.saturating_add(1);
        self.run_thinkers(tick).await;
        // The townsfolk who think are served off the tick (`thinkers.rs`). What follows is for
        // minds decided on it, and with none there is nobody to rank, promote or count for.
        let minds = self.world.minds().into_iter();
        if minds
            .filter(|(_, mind)| !matches!(mind.tier, MindTier::Inert | MindTier::Chronicler))
            .all(|(mind, _)| self.thinkers.thinks(mind))
        {
            return;
        }

        for cmd in self.mind_scheduler.aggregate_commands(&self.world, tick) {
            let _ = self.apply_command(cmd);
        }
        for cmd in self.mind_scheduler.homeostasis_commands(&self.world, tick) {
            let _ = self.apply_command(cmd);
        }

        self.mind_scheduler.enqueue_cadence_wakes(&self.world, tick);
        self.wake_thinkers();
        let rules = CommandRules {
            terrain: self.config.terrain.as_deref(),
            spawn: self.config.spawn,
            tick,
            content: &self.config.content,
        };
        let world = &self.world;
        let commands = self.mind_scheduler.dispatch_due(
            world,
            tick,
            &mut self.mind_provider,
            self.mind_dispatch_per_tick,
            &|mind| {
                let sight = sight_of_mind(&self.config, world, tick, mind);
                (rules.open_ways(world, mind), sight)
            },
        );
        for cmd in commands {
            let moved_mobile = match &cmd {
                GameCommand::MindAct {
                    mobile,
                    action: uo_ecsr::MindAction::StepToward { .. },
                    ..
                } => Some(*mobile),
                _ => None,
            };
            let in_view_before = moved_mobile.map(|mobile| {
                self.world
                    .mobile_snapshot(mobile)
                    .map(|before| self.others_in_view(&before))
                    .unwrap_or_default()
            });
            if self.apply_command(cmd).is_ok()
                && let (Some(mobile), Some(before)) = (moved_mobile, in_view_before)
            {
                self.announce_move(mobile, &before).await;
            }
        }
    }
}
