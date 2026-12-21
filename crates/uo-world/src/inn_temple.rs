//! Getting knockout charges back in Rafdonia (RFC-0033 §6.2): a free rest at an inn, or the
//! temple's fee in magic stones. Both end in a logged `RecoverKnockoutCharge`; a rest being
//! taken is planner state, never saved.
//!
//! The rest's length and the ranges are provisional (Clara, 2026-12-20); the fee is hers
//! (`uo_ecsr::temple_fee`).

use std::collections::BTreeMap;

use uo_ecsr::{GameCommand, UnitsTaken};
use uo_types::Serial;

use crate::npcs::{self, NpcRole};
use crate::state::ShardState;
use crate::weight;

/// How long an explorer rests by the innkeeper for one charge: one in-game day, 2 real hours
/// at 20 Hz (RFC-0033 §6.2's example). Provisional.
pub(crate) const INN_REST_TICKS: u64 = 144_000;
/// How near the innkeeper or the priest an explorer must be.
pub(crate) const INN_TEMPLE_RANGE: u16 = 4;

/// The rests being taken: by explorer, the innkeeper and the tick it began.
#[derive(Debug, Default)]
pub(crate) struct Rests(BTreeMap<Serial, (Serial, u64)>);

impl ShardState {
    /// "recover" said by an explorer near a priest: with every charge, it hears so; short of
    /// the fee in magic stones, it hears the fee; otherwise the stones are taken and a charge
    /// comes back.
    pub(crate) async fn hear_priest(&mut self, explorer: Serial, text: &str) {
        if !npcs::says(text, "recover") || !self.world.is_explorer(explorer) {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        if npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Priest,
            me.facet,
            me.pos,
            INN_TEMPLE_RANGE,
        )
        .is_empty()
        {
            return;
        }
        let Ok(progress) = self.world.explorer_progress(explorer) else {
            return;
        };
        if progress.knockout_charges >= progress.knockout_max {
            self.tell_mobile(explorer, "The priest says your soul is whole.")
                .await;
            return;
        }
        let fee = uo_ecsr::temple_fee(progress.temple_recoveries);
        let piles = self
            .backpack_of(explorer)
            .map(|(pack, _)| weight::stone_piles(&self.world, pack))
            .unwrap_or_default();
        let mut paid = Vec::new();
        let mut owed = fee;
        for (pile, units) in piles {
            if owed == 0 {
                break;
            }
            let take = u16::try_from(owed.min(u32::from(units))).unwrap_or(units);
            paid.push(UnitsTaken { pile, amount: take });
            owed -= u32::from(take);
        }
        if owed > 0 {
            self.tell_mobile(
                explorer,
                &format!("The temple asks {fee} magic stones to mend your soul."),
            )
            .await;
            return;
        }
        if self
            .apply_command(GameCommand::RecoverKnockoutCharge {
                mobile: explorer,
                cost_stones: fee,
                paid,
            })
            .is_ok()
        {
            self.tell_mobile(
                explorer,
                &format!("You pay {fee} magic stones and can survive one more fall."),
            )
            .await;
        }
    }

    /// "rest" said by an explorer near an innkeeper, short of a charge: it begins to rest.
    pub(crate) async fn hear_innkeeper(&mut self, explorer: Serial, text: &str) {
        if !npcs::says(text, "rest") || !self.world.is_explorer(explorer) {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        let Some(&innkeeper) = npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Innkeeper,
            me.facet,
            me.pos,
            INN_TEMPLE_RANGE,
        )
        .first() else {
            return;
        };
        let full = self
            .world
            .explorer_progress(explorer)
            .is_ok_and(|p| p.knockout_charges >= p.knockout_max);
        if full {
            self.tell_mobile(explorer, "You are well rested already.")
                .await;
            return;
        }
        self.rests.0.insert(explorer, (innkeeper, self.tick));
        self.tell_mobile(explorer, "You take a room and begin to rest.")
            .await;
    }

    /// Finishes the rests whose day is over and drops those whose explorer walked off.
    pub(crate) async fn run_rests(&mut self) {
        let mut done = Vec::new();
        let mut left = Vec::new();
        for (&explorer, &(innkeeper, since)) in &self.rests.0 {
            let near = match (
                self.world.mobile_snapshot(explorer),
                self.world.mobile_snapshot(innkeeper),
            ) {
                (Ok(me), Ok(host)) => {
                    me.facet == host.facet
                        && me.pos.chebyshev_distance(host.pos) <= INN_TEMPLE_RANGE
                }
                _ => false,
            };
            if !near || self.world.downed(explorer).is_some() {
                left.push(explorer);
            } else if self.tick >= since + INN_REST_TICKS {
                done.push(explorer);
            }
        }
        for explorer in left {
            self.rests.0.remove(&explorer);
            self.tell_mobile(explorer, "You leave the inn before you are rested.")
                .await;
        }
        for explorer in done {
            self.rests.0.remove(&explorer);
            if self
                .apply_command(GameCommand::RecoverKnockoutCharge {
                    mobile: explorer,
                    cost_stones: 0,
                    paid: Vec::new(),
                })
                .is_ok()
            {
                self.tell_mobile(explorer, "You wake rested and can survive one more fall.")
                    .await;
            }
        }
    }
}
