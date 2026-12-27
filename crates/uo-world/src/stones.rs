//! Paying in magic stones (RFC-0033 §3.1): the temple's fee, the Crown's tax and the
//! monument's offering all take units from the piles in the payer's backpack. Whoever pays
//! picks them here and shows the payment here, so a stone that left the world never stays on a
//! screen.

use uo_ecsr::UnitsTaken;
use uo_types::Serial;

use crate::state::ShardState;
use crate::weight;

/// Units of the magic stones someone carries, picked to pay with.
#[derive(Debug, Default)]
pub(crate) struct Stones {
    /// The units taken from each pile, for the command that pays.
    pub paid: Vec<UnitsTaken>,
    /// How many units that is.
    pub amount: u32,
    /// Each pile and the container it lies in.
    piles: Vec<(Serial, Serial)>,
}

impl ShardState {
    /// `asked` of the magic stones in `payer`'s backpack, or all of them when it carries fewer.
    pub(crate) fn stones_for(&self, payer: Serial, asked: u32) -> Stones {
        let mut stones = Stones::default();
        let Some((pack, _)) = self.backpack_of(payer) else {
            return stones;
        };
        for (pile, units) in weight::stone_piles(&self.world, pack) {
            let left = asked - stones.amount;
            if left == 0 {
                break;
            }
            let amount = u16::try_from(left).map_or(units, |left| left.min(units));
            stones.paid.push(UnitsTaken { pile, amount });
            stones.amount += u32::from(amount);
            if let Ok(contained) = self.world.contained_item(pile) {
                stones.piles.push((pile, contained.container));
            }
        }
        stones
    }

    /// Shows that `payer` paid with `stones`: what is left of each pile, or that it is gone,
    /// to whoever has its container open, and the payer's status.
    pub(crate) async fn show_stones_paid(&mut self, payer: Serial, stones: &Stones) {
        self.show_units_used(&stones.piles).await;
        if let Some(&session) = self.serial_to_session.get(&payer) {
            self.send_status(session, payer, payer).await;
        }
    }
}
