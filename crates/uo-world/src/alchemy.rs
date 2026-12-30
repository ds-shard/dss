//! Miasma alchemy (RFC-0033 §7 front 15): how the draughts are brewed, deterministic
//! `SoulPower` restoration clamping, and tick-bounded miasma protection for players in
//! Rafdonia's grey perimeter.
//!
//! Brewing is a craft like the others ([`crate::crafting`], RFC-0028 §6): a mortar and pestle
//! the player carries opens the menu, and a draught takes its reagent from the backpack.
//! What each takes and does is in `data/recipes.toml` ([`crate::recipes`]).
//!
//! What a draught does is world state, changed by logged commands alone: Magic Water is
//! `GameCommand::RestoreSoulPower` and a `ConsumeItem`, the antidote one
//! `GameCommand::DrinkMiasmaAntidote`. The protection is a component of its drinker that says
//! when it ends, so it outlives a restart and nothing here keeps time.

use uo_ecsr::{EcsrWorld, GameCommand};
use uo_net::SessionId;
use uo_types::Serial;

use crate::food;
use crate::recipes::Draught;
use crate::state::ShardState;

/// Catalog id of `alquimia_agua_magica` (RFC-0046), the alchemist's skill.
pub(crate) const ALCHEMY: u16 = uo_types::skill_ids::ALQUIMIA_AGUA_MAGICA;
/// Item type of the mortar and pestle, the alchemist's tool.
pub(crate) const MORTAR: &str = "MortarPestle";
/// Graphic of the mortar and pestle (ModernUO `MortarPestle`).
pub(crate) const MORTAR_GRAPHIC: u16 = 0x0E9B;

/// Whether an antidote keeps the miasma's dimming/corrosion off `mobile` at `tick`.
pub(crate) fn is_shielded(world: &EcsrWorld, mobile: Serial, tick: u64) -> bool {
    let protection = world.miasma_protection(mobile);
    protection.is_some_and(|protection| tick < protection.until_tick)
}

impl ShardState {
    /// `own` drinks the `item` that holds `draught`.
    pub(crate) async fn drink_alchemy(
        &mut self,
        session: SessionId,
        own: Serial,
        item: Serial,
        draught: Draught,
    ) {
        if !self.has_free_hand(own) {
            self.tell(session, "You must have a free hand to drink a potion.")
                .await;
            return;
        }
        match draught {
            Draught::RestoresSoul(amount) => {
                self.drink_magic_water(session, own, item, amount).await;
            }
            Draught::ShieldsFromMiasma(ticks) => {
                self.drink_miasma_antidote(session, own, item, ticks).await;
            }
        }
    }

    async fn drink_magic_water(
        &mut self,
        session: SessionId,
        own: Serial,
        item: Serial,
        amount: u16,
    ) {
        if !self.world.is_explorer(own) {
            self.tell(session, "Only an explorer can benefit from magic water.")
                .await;
            return;
        }
        let Ok(before) = self.world.explorer_progress(own) else {
            return;
        };
        if before.soul_power >= before.soul_power_max {
            self.tell(
                session,
                "You decide against drinking this magic water, as your soul power is full.",
            )
            .await;
            return;
        }
        if !self.world.contains(item) || self.world.item_stack(item).is_err() {
            return;
        }
        if self
            .apply_command(GameCommand::RestoreSoulPower {
                explorer: own,
                amount,
            })
            .is_err()
        {
            self.tell(session, "You cannot drink this magic water right now.")
                .await;
            return;
        }
        if !self.consume(own, item).await {
            return;
        }
        if let Ok(me) = self.world.mobile_snapshot(own) {
            self.eat_motion(&me, food::DRINK_SOUND).await;
        }
        let after = self.world.explorer_progress(own).unwrap_or(before);
        let gained = after.soul_power.saturating_sub(before.soul_power);
        self.send_status(session, own, own).await;
        self.tell(
            session,
            format!(
                "The magic water restores {gained} soul power ({}/{}).",
                after.soul_power, after.soul_power_max
            ),
        )
        .await;
    }

    async fn drink_miasma_antidote(
        &mut self,
        session: SessionId,
        own: Serial,
        item: Serial,
        ticks: u64,
    ) {
        let container = self.world.contained_item(item).ok().map(|c| c.container);
        let ground = self.world.ground_item(item).ok();
        if self
            .apply_command(GameCommand::DrinkMiasmaAntidote {
                mobile: own,
                item,
                until_tick: self.tick.saturating_add(ticks),
            })
            .is_err()
        {
            return;
        }
        self.used_up(own, item, container, ground).await;
        if let Ok(me) = self.world.mobile_snapshot(own) {
            self.eat_motion(&me, food::DRINK_SOUND).await;
            // Re-evaluate miasma dimming right away so a player already in the grey lifts it.
            self.send_light(session, &me).await;
        }
        self.tell(session, "The antidote shields you from the witch's miasma.")
            .await;
    }
}

#[cfg(test)]
mod tests {
    use crate::crafting::Craft;
    use crate::recipes::{Recipe, Words};

    fn draughts() -> &'static [Recipe] {
        let recipes = &crate::Content::test_embedded().recipes;
        &recipes.of(Craft::Alchemy).menu[0].recipes
    }

    #[test]
    fn the_menu_says_what_each_draught_takes() {
        for recipe in draughts() {
            let Words::Text(label) = &recipe.label else {
                panic!("{:?} has no words of the shard's", recipe.item);
            };
            let units = format!("({} ", recipe.units);
            assert!(
                label.starts_with(&recipe.item.name) && label.contains(&units),
                "{label}"
            );
        }
    }

    #[test]
    fn a_novice_can_learn_alchemy_up_to_the_antidote() {
        let [water, antidote] = draughts() else {
            panic!("two draughts");
        };
        assert_eq!(water.min, 0, "skills start at zero");
        assert!(antidote.min <= water.max);
    }
}
