//! Paying in magic stones (RFC-0033 §3.1): the temple's fee, the Crown's tax and the
//! monument's offering all take units from the piles in the payer's backpack. `ledger.rs` picks
//! them; whoever pays shows the payment here, so a stone that left the world never stays on a
//! screen.

use uo_types::Serial;

use crate::ledger::Payment;
use crate::state::ShardState;

impl ShardState {
    /// Shows that `payer` paid with `stones`: what is left of each pile, or that it is gone,
    /// to whoever has its container open, and the payer's status.
    pub(crate) async fn show_stones_paid(&mut self, payer: Serial, stones: &Payment) {
        self.show_units_used(&stones.piles).await;
        if let Some(&session) = self.serial_to_session.get(&payer) {
            self.send_status(session, payer, payer).await;
        }
    }
}
