//! The annual residence tax (RFC-0033 §9): every residence year an explorer owes the Crown of
//! Rafdonia [`ANNUAL_TAX`] magic stones, and pays them to the Crown's collector.
//!
//! A residence year is [`YEAR_CYCLES`] Labyrinth cycles the explorer went into: 12 cycles a
//! real day for 30 days. A player who stays away owes nothing more. The tax is Clara's (250
//! stones, 2026-12-21); the grace month and what happens to a debt left unpaid come later.

use uo_ecsr::GameCommand;
use uo_types::Serial;

use crate::npcs::{self, NpcRole};
use crate::state::ShardState;
use crate::words::{self, Word};

/// Magic stones the Crown asks each residence year.
pub(crate) const ANNUAL_TAX: u32 = 250;
/// Cycles entered that make a residence year.
pub(crate) const YEAR_CYCLES: u32 = 360;
/// Name of the polity that taxes.
pub(crate) const CROWN: &str = "the Crown of Rafdonia";
/// How near the collector an explorer must be.
const COLLECTOR_RANGE: u16 = 4;
/// What an order to pay may name, as `words::plain` writes it.
const DUES: &[&str] = &[
    "imposto", "impostos", "tax", "taxes", "coroa", "da", "crown",
];

impl ShardState {
    /// The Crown's collective, made the first time it is needed.
    pub(crate) fn crown(&mut self) -> Option<Serial> {
        let found = self.world.collectives().into_iter().find(|(serial, c)| {
            c.kind == "polity" && self.world.entity_name(*serial).as_deref() == Some(CROWN)
        });
        if let Some((serial, _)) = found {
            return Some(serial);
        }
        self.apply_command(GameCommand::SpawnCollective {
            name: CROWN.to_string(),
            kind: "polity".to_string(),
        })
        .ok()
        .flatten()
    }

    /// After `explorer` went into a cycle: a residence year over, the Crown assesses its tax.
    pub(crate) async fn count_residence(&mut self, explorer: Serial) {
        let entered = self
            .world
            .explorer_progress(explorer)
            .map_or(0, |progress| progress.cycles_entered);
        if !self.world.is_explorer(explorer) || entered == 0 || !entered.is_multiple_of(YEAR_CYCLES)
        {
            return;
        }
        let Some(crown) = self.crown() else {
            return;
        };
        if self
            .apply_command(GameCommand::AssessAnnualTax {
                polity: crown,
                resident: explorer,
                amount: ANNUAL_TAX,
            })
            .is_ok()
        {
            self.tell_mobile(
                explorer,
                &format!(
                    "A year in Rafdonia has passed. The Crown asks {ANNUAL_TAX} magic stones of you."
                ),
            )
            .await;
        }
    }

    /// "imposto" said by an explorer near the Crown's collector: it hears what it owes, and with
    /// the order to "pagar" it pays what it can in the magic stones it carries.
    pub(crate) async fn hear_collector(&mut self, explorer: Serial, text: &str) {
        if !words::says(text, Word::Tax) || !self.world.is_explorer(explorer) {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        if npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::TaxCollector,
            me.facet,
            me.pos,
            COLLECTOR_RANGE,
        )
        .is_empty()
        {
            return;
        }
        let Some(crown) = self.crown() else {
            return;
        };
        let owed = self.world.owes(explorer, crown).ok().flatten().unwrap_or(0);
        if owed == 0 {
            self.tell_mobile(explorer, "You owe the Crown nothing.")
                .await;
            return;
        }
        if !words::orders(text, Word::Pay, DUES) {
            let owed = format!("You owe the Crown {owed} magic stones. Say \"pay tax\" to pay.");
            self.tell_mobile(explorer, &owed).await;
            return;
        }
        let stones = self.stones_for(explorer, owed);
        let amount = stones.amount;
        if amount == 0 {
            self.tell_mobile(
                explorer,
                &format!("You owe the Crown {owed} magic stones and carry none."),
            )
            .await;
            return;
        }
        if self
            .apply_command(GameCommand::PayTax {
                resident: explorer,
                polity: crown,
                amount,
                paid: stones.paid.clone(),
            })
            .is_ok()
        {
            self.show_stones_paid(explorer, &stones).await;
            let left = owed - amount;
            let text = if left == 0 {
                format!("You pay the Crown {amount} magic stones. Your tax is paid.")
            } else {
                format!("You pay the Crown {amount} magic stones and still owe {left}.")
            };
            self.tell_mobile(explorer, &text).await;
        } else {
            self.tell_mobile(explorer, "You cannot pay the Crown now.")
                .await;
        }
    }
}
