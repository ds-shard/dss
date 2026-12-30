//! Steel (RFC-0044 §7): an alloy a smelter makes, never an ore. No vein, rock or body has any.
//!
//! Double-clicking iron ingots the player carries asks for a forge, as ore does
//! ([`crate::smelting`]). Some ingots of the pile and some logs of the backpack, burnt to charcoal
//! ([`SteelAlloy`]), make one steel ingot, as many as both allow. It checks the smelting skill over
//! steel's range (`data/labyrinth/metals.toml`), once for the whole; a failure loses half.

use std::sync::Arc;

use uo_ecsr::UnitsTaken;
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::Serial;

use crate::gains;
use crate::metal_tiers::MetalTier;
use crate::metals::SteelAlloy;
use crate::smelting::{self, INGOT, SMELTING};
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

const NO_ALLOY: &str = "Só o ferro forma liga, e essa liga é o aço.";
const TOO_FAR: &str = "Os lingotes estão longe demais.";
const TOO_GREEN: &str = "Você ainda não sabe fazer aço.";
const MADE: &str =
    "Você faz carvão da madeira, derrete o ferro sobre ele e guarda o aço na mochila.";
const SPOILED: &str = "O ferro absorve carvão na medida errada, e um pouco dos dois se perde.";

impl SteelAlloy {
    /// The steel ingots `iron` ingots and `logs` logs make.
    fn steel_of(self, iron: u16, logs: u16) -> u16 {
        (iron / self.iron).min(logs / self.logs)
    }

    /// Asks for the forge.
    fn ask(self) -> String {
        let iron = match self.iron {
            1 => "um".to_string(),
            2 => "dois".to_string(),
            more => more.to_string(),
        };
        let logs = match self.logs {
            1 => "uma tora, que vira".to_string(),
            more => format!("{more} toras, que viram"),
        };
        format!(
            "Escolha a forja onde fazer o aço. Cada lingote leva {iron} de ferro e {logs} carvão."
        )
    }

    /// Says what a steel ingot takes to someone who has less.
    fn short(self) -> String {
        let iron = match self.iron {
            1 => "um lingote".to_string(),
            2 => "dois lingotes".to_string(),
            more => format!("{more} lingotes"),
        };
        let logs = match self.logs {
            1 => "uma tora".to_string(),
            more => format!("{more} toras"),
        };
        format!("Cada lingote de aço pede {iron} de ferro e {logs}.")
    }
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
            self.tell(session, self.config.content.metals.steel.ask())
                .await;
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
        let content = Arc::clone(&self.config.content);
        let (spec, alloy) = (content.metals.of(MetalTier::Steel), content.metals.steel);
        if gains::effective(&content.skills, &self.world, own, SMELTING) < spec.min_skill_tenths {
            self.tell(session, TOO_GREEN).await;
            return;
        }
        let logs = self.resource_piles(own, "Log");
        let wood: u32 = logs.iter().map(|&(_, amount, _)| u32::from(amount)).sum();
        let steel = alloy.steel_of(pile.amount, u16::try_from(wood).unwrap_or(u16::MAX));
        if steel == 0 {
            self.tell(session, alloy.short()).await;
            return;
        }
        let (ingot_type, _, difficulty) = smelting::tier_output(spec);
        let success = self.use_skill(own, SMELTING, difficulty).await;
        let spent = if success {
            steel
        } else {
            smelting::burned(steel)
        };
        let mut used = taken([(iron, pile.amount)], spent * alloy.iron);
        let logs = logs.into_iter().map(|(pile, amount, _)| (pile, amount));
        used.extend(taken(logs, spent * alloy.logs));
        let made = success.then_some((ingot_type, spec.hue, steel));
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
        let alloy = SteelAlloy { iron: 2, logs: 1 };
        assert_eq!(alloy.steel_of(50, 20), 20);
        assert_eq!(alloy.steel_of(9, 20), 4);
        assert_eq!(alloy.steel_of(1, 20), 0);
        assert_eq!(alloy.steel_of(50, 0), 0);
        assert_eq!(alloy.steel_of(u16::MAX, u16::MAX), u16::MAX / 2);
    }

    #[test]
    fn what_the_player_reads_follows_the_numbers() {
        let told = |iron, logs| {
            let alloy = SteelAlloy { iron, logs };
            (alloy.ask(), alloy.short())
        };
        let (ask, short) = told(2, 1);
        assert!(ask.ends_with("Cada lingote leva dois de ferro e uma tora, que vira carvão."));
        assert_eq!(
            short,
            "Cada lingote de aço pede dois lingotes de ferro e uma tora."
        );
        let (ask, short) = told(1, 3);
        assert!(ask.ends_with("Cada lingote leva um de ferro e 3 toras, que viram carvão."));
        assert_eq!(
            short,
            "Cada lingote de aço pede um lingote de ferro e 3 toras."
        );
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
