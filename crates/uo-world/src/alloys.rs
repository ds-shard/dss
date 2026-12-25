//! Steel (RFC-0044 §7): an alloy a smelter makes, never an ore. No vein, rock or body has any.
//!
//! Double-clicking iron ingots the player carries asks for a forge, as ore does
//! ([`crate::smelting`]). Every [`IRON`] ingots of the pile and [`LOGS`] of the backpack, burnt to
//! charcoal, make one steel ingot, as many as both allow. It checks the smelting skill over
//! steel's range of the metal table, once for the whole; a failure loses half. The recipe is
//! provisional.

use uo_ecsr::UnitsTaken;
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::Serial;

use crate::crafting;
use crate::gains;
use crate::metal_tiers::{MetalTier, spec_for};
use crate::smelting::{self, INGOT, SMELTING};
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

/// Iron ingots in a steel ingot.
pub(crate) const IRON: u16 = 2;
/// Logs burnt for a steel ingot.
pub(crate) const LOGS: u16 = 1;

const ASK: &str = "Select the forge on which to make steel. Each ingot takes two of iron and a \
                   log to burn to charcoal.";
const NO_ALLOY: &str = "Only iron makes an alloy, and that is steel.";
const TOO_FAR: &str = "The ingots are too far away.";
const TOO_GREEN: &str = "You do not know how to make steel yet.";
const SHORT: &str = "You need two iron ingots and a log for each ingot of steel.";
const MADE: &str = "You burn the wood to charcoal, melt the iron over it and put the steel in \
                    your backpack.";
const SPOILED: &str = "The iron takes the wrong measure of charcoal, and some of both is lost.";

/// The steel ingots `iron` ingots and `logs` logs make.
const fn steel_of(iron: u16, logs: u16) -> u16 {
    let (by_iron, by_logs) = (iron / IRON, logs / LOGS);
    if by_iron < by_logs { by_iron } else { by_logs }
}

/// Takes `units` from `piles` (each a pile and its amount), the first ones first.
fn taken(piles: impl IntoIterator<Item = (Serial, u16)>, units: u16) -> Vec<UnitsTaken> {
    let mut left = units;
    let take = |(pile, has): (Serial, u16)| {
        let amount = has.min(left);
        left -= amount;
        (amount > 0).then_some(UnitsTaken { pile, amount })
    };
    piles.into_iter().filter_map(take).collect()
}

impl ShardState {
    /// Double-click on ingots: iron the player carries asks for the forge to make steel at.
    pub(crate) async fn use_ingots(&mut self, session: SessionId, own: Serial, ingots: Serial) {
        let stack = self.world.item_stack(ingots);
        let refusal = if !stack.is_ok_and(|stack| stack.item_type.as_deref() == Some(INGOT)) {
            NO_ALLOY
        } else if !self.carries(own, ingots) {
            TOO_FAR
        } else {
            self.tell(session, ASK).await;
            let alloy = Purpose::Alloy { iron: ingots };
            self.ask_target(session, alloy, TargetFlags::Neutral, true)
                .await;
            return;
        };
        self.tell(session, refusal).await;
    }

    /// The player picked where to make steel of the pile `iron`: a forge in reach does, or spoils
    /// half of what goes in.
    pub(crate) async fn alloy_target(&mut self, session: SessionId, iron: Serial, picked: Picked) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if self.world.dead(own).is_some() {
            return;
        }
        let pile = self.world.item_stack(iron).ok();
        let pile = pile.filter(|pile| pile.item_type.as_deref() == Some(INGOT));
        let Some(pile) = pile.filter(|_| self.carries(own, iron)) else {
            self.tell(session, TOO_FAR).await;
            return;
        };
        if !self.at_forge(session, own, picked).await {
            return;
        }
        let spec = spec_for(MetalTier::Steel);
        if gains::effective(&self.world, own, SMELTING) < spec.min_skill_tenths {
            self.tell(session, TOO_GREEN).await;
            return;
        }
        let logs = self.resource_piles(own, crafting::LOGS.item_type);
        let wood: u32 = logs.iter().map(|&(_, amount, _)| u32::from(amount)).sum();
        let steel = steel_of(pile.amount, u16::try_from(wood).unwrap_or(u16::MAX));
        if steel == 0 {
            self.tell(session, SHORT).await;
            return;
        }
        let (_, _, difficulty) = smelting::tier_output(spec);
        let success = self.use_skill(own, SMELTING, difficulty).await;
        let spent = if success {
            steel
        } else {
            smelting::burned(steel)
        };
        let mut used = taken([(iron, pile.amount)], spent * IRON);
        let logs = logs.into_iter().map(|(pile, amount, _)| (pile, amount));
        used.extend(taken(logs, spent * LOGS));
        let made = success.then_some((spec.ingot_type, spec.hue, steel));
        if self.pour(session, own, used, made).await {
            self.tell(session, if success { MADE } else { SPOILED })
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scarcer_of_iron_and_wood_says_how_much_steel() {
        assert_eq!(steel_of(50, 20), 20);
        assert_eq!(steel_of(9, 20), 4);
        assert_eq!(steel_of(1, 20), 0);
        assert_eq!(steel_of(50, 0), 0);
        assert_eq!(steel_of(u16::MAX, u16::MAX), u16::MAX / 2);
    }

    #[test]
    fn units_come_from_the_first_piles_first() {
        let piles = [(Serial(1), 3), (Serial(2), 5), (Serial(3), 5)];
        let of = |units| -> Vec<_> {
            let taken = taken(piles, units).into_iter();
            taken
                .map(|taken| (taken.pile.raw(), taken.amount))
                .collect()
        };
        assert_eq!(of(7), [(1, 3), (2, 4)]);
        assert_eq!(of(3), [(1, 3)]);
        assert_eq!(of(0), []);
    }
}
