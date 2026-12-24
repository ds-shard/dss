//! `Grapple` on the shard (RFC-0041 §3): what a hold costs as it goes on, and what everyone sees
//! of it.
//!
//! The hold itself is in the world (`uo_ecsr`'s `grapple.rs`), which ends it by its own rules:
//! someone moved, fell or left. So nobody is told where that happens. Once a tick
//! [`ShardState::run_grapples`] compares the holds there are with those it showed, which also
//! covers a hold found in the world after a restart. When the next second is due is not saved:
//! a restart starts the second afresh, as poison does (RFC-0029 §2).

use std::collections::BTreeMap;

use uo_ecsr::{GameCommand, PhysicalAction};
use uo_types::Serial;

use crate::combat::retaliation;
use crate::state::ShardState;

/// Ticks between two payments of a hold: one second at 20 Hz.
const HOLD_PERIOD: u64 = 20;

/// The holds everyone was shown: who is held, by whom, and the tick its next second is due.
#[derive(Debug, Default)]
pub(crate) struct Holds(BTreeMap<Serial, (Serial, u64)>);

impl ShardState {
    /// `actor` took hold of `target`: it is an attack to the law and to a creature, what the held
    /// one was doing with its hands stops, and both are told.
    pub(crate) async fn took_hold(&mut self, actor: Serial, target: Serial) {
        self.announce_stamina(actor).await;
        self.reveal(actor).await;
        let _ = self.interrupt_execution(target).await;
        self.harm(actor, target).await;
        self.threats.grappled(target, actor, self.tick);
        if let Some(command) = retaliation(&self.world, actor, target) {
            let _ = self.apply_command(command);
        }
        let (me, foe) = (self.name_of(actor), self.name_of(target));
        self.tell_mobile(
            actor,
            &format!("You take hold of {foe}. Say \"let go\" to stop."),
        )
        .await;
        self.tell_mobile(target, &format!("{me} takes hold of you: you cannot walk!"))
            .await;
        self.run_grapples().await;
    }

    /// Takes the stamina each hold costs, ends those whose grappler has no more to give, and
    /// shows who was caught or freed since the last tick.
    pub(crate) async fn run_grapples(&mut self) {
        let standing: BTreeMap<Serial, Serial> = self.world.holds().into_iter().collect();
        if standing.is_empty() && self.holds.0.is_empty() {
            return;
        }
        for (&held, &grappler) in &standing {
            let due = match self.holds.0.get(&held) {
                Some(&(by, due)) if by == grappler => due,
                _ => {
                    self.show_held(held).await;
                    self.tick + HOLD_PERIOD
                }
            };
            if self.tick < due {
                self.holds.0.insert(held, (grappler, due));
                continue;
            }
            let cost = self.world.hold_cost(grappler, held);
            let breath = self.world.vitals_of(grappler).map_or(0, |v| v.stam);
            let paid = if breath < cost {
                self.apply_command(GameCommand::PerformAction {
                    actor: grappler,
                    action: PhysicalAction::LetGo,
                })
            } else {
                self.apply_command(GameCommand::Tire {
                    mobile: grappler,
                    stam: cost,
                })
            };
            if paid.is_ok() {
                self.announce_stamina(grappler).await;
            }
            self.holds
                .0
                .insert(held, (grappler, self.tick + HOLD_PERIOD));
        }
        let over: Vec<(Serial, Serial)> = self
            .holds
            .0
            .iter()
            .filter(|&(&held, &(grappler, _))| self.world.grappled_by(held) != Some(grappler))
            .map(|(&held, &(grappler, _))| (held, grappler))
            .collect();
        for (held, grappler) in over {
            self.holds.0.remove(&held);
            // A creature that died is gone from the world, and nobody needs telling.
            if self.world.contains(held) {
                let foe = self.name_of(held);
                self.tell_mobile(grappler, &format!("You no longer hold {foe}."))
                    .await;
            }
            if self
                .world
                .vitals_of(held)
                .is_ok_and(|vitals| vitals.hits > 0)
            {
                self.tell_mobile(held, "You are free to walk again.").await;
            }
            self.show_held(held).await;
        }
    }

    /// Redraws `mobile` with or without the mark of someone who cannot walk
    /// (`MobileFlags::FROZEN`): `dss-client` asks for no step while its player has it, and tints
    /// whoever does.
    async fn show_held(&mut self, mobile: Serial) {
        if let Ok(snapshot) = self.world.mobile_snapshot(mobile) {
            let saw = self.sessions_seeing(&snapshot).into_iter().collect();
            self.show_change(mobile, &saw).await;
        }
    }
}
