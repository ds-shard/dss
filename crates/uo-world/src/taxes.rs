//! The annual residence tax (RFC-0033 §9): every residence year an explorer owes the Crown of
//! Rafdonia [`ANNUAL_TAX`] magic stones, and pays them to the Crown's collector.
//!
//! A residence year is [`YEAR_CYCLES`] Labyrinth cycles the explorer went into: 12 cycles a
//! real day for 30 days. A player who stays away owes nothing more. The tax is Clara's (250
//! stones, 2026-12-21); the grace month and what happens to a debt left unpaid come later.

use uo_ecsr::{EconomyCmd, GameCommand, RuleKey};
use uo_types::Serial;

use crate::ledger::{EconomyLedger, Payment};
use crate::requests::Want;
use crate::state::ShardState;

/// Magic stones the Crown asks each residence year.
pub(crate) const ANNUAL_TAX: u32 = 250;
/// Cycles entered that make a residence year.
pub(crate) const YEAR_CYCLES: u32 = 360;
/// The kind of the collective that taxes, and its name.
pub(crate) const POLITY: &str = "polity";
pub(crate) const CROWN: &str = "the Crown of Rafdonia";
/// What the rules know the Crown by (RFC-0053).
pub(crate) fn crown_key() -> RuleKey {
    RuleKey::of("crown")
}

/// How near the collector an explorer must be.
pub(crate) const COLLECTOR_RANGE: u16 = 4;
/// What an order to pay may name, as `words::plain` writes it.
pub(crate) const DUES: &[&str] = &[
    "imposto", "impostos", "tax", "taxes", "coroa", "da", "crown",
];

/// What comes of an explorer's visit to the collector.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// It owes nothing.
    Nothing,
    /// It asked what it owes: this much.
    Told(u32),
    /// It owes this much and carries no stone to pay with.
    Unpaid(u32),
    /// It owes this much and pays that, all of it or what it carries.
    Paid(u32, Payment),
}

impl Due {
    /// What `ledger` says `explorer`, who came for `want`, owes `crown` and can pay.
    pub(crate) fn of(
        ledger: &impl EconomyLedger,
        explorer: Serial,
        crown: Serial,
        want: Want,
    ) -> Self {
        let owed = ledger.debt(explorer, crown);
        if owed == 0 {
            return Self::Nothing;
        }
        if want == Want::Price {
            return Self::Told(owed);
        }
        let stones = ledger.stones_for(explorer, owed);
        if stones.amount == 0 {
            return Self::Unpaid(owed);
        }
        Self::Paid(owed, stones)
    }
}

impl ShardState {
    /// The Crown's collective, made the first time it is needed.
    pub(crate) fn crown(&mut self) -> Option<Serial> {
        self.collective_of(POLITY, crown_key(), CROWN)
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
            .apply_command(GameCommand::Economy(EconomyCmd::AssessAnnualTax {
                polity: crown,
                resident: explorer,
                amount: ANNUAL_TAX,
            }))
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

    /// The Crown's collector tells `explorer` what it owes or, when it means to pay, takes what it
    /// can in the magic stones it carries.
    pub(crate) async fn settle_tax(&mut self, explorer: Serial, want: Want) {
        let Some(crown) = self.crown() else {
            return;
        };
        let (owed, stones) = match Due::of(self.ledger(), explorer, crown, want) {
            Due::Nothing => {
                self.tell_mobile(explorer, "You owe the Crown nothing.")
                    .await;
                return;
            }
            Due::Told(owed) => {
                let owed =
                    format!("You owe the Crown {owed} magic stones. Say \"pay tax\" to pay.");
                self.tell_mobile(explorer, &owed).await;
                return;
            }
            Due::Unpaid(owed) => {
                let owed = format!("You owe the Crown {owed} magic stones and carry none.");
                self.tell_mobile(explorer, &owed).await;
                return;
            }
            Due::Paid(owed, stones) => (owed, stones),
        };
        let amount = stones.amount;
        if self
            .apply_command(GameCommand::Economy(EconomyCmd::PayTax {
                resident: explorer,
                polity: crown,
                amount,
                paid: stones.paid.clone(),
            }))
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
