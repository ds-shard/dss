//! Miasma alchemy (RFC-0033 §7 front 15): how the draughts are brewed, deterministic
//! `SoulPower` restoration clamping, and tick-bounded miasma protection for players in
//! Rafdonia's grey perimeter.
//!
//! Brewing is a craft like the others ([`crate::crafting`], RFC-0028 §6): a mortar and pestle
//! the player carries opens the menu, and a draught takes its reagent from the backpack.
//! **Every number and reagent of [`ALCHEMY_RECIPES`] is provisional** (RFC-0033 §3.3), kept in
//! that one table: the reagents are what the shard already gives, until herbs grow in the wild
//! ring.
//!
//! What a draught does is world state, changed by logged commands alone: Magic Water is
//! `GameCommand::RestoreSoulPower` and a `ConsumeItem`, the antidote one
//! `GameCommand::DrinkMiasmaAntidote`. The protection is a component of its drinker that says
//! when it ends, so it outlives a restart and nothing here keeps time.

use uo_ecsr::GameCommand;
use uo_net::SessionId;
use uo_types::Serial;

use crate::crafting::{Category, CraftSystem, LOGS, Recipe, Supply, Words};
use crate::floor1::MAGIC_STONE;
use crate::food;
use crate::items::ItemType;
use crate::state::ShardState;

/// Catalog id of `alquimia_agua_magica` (RFC-0046), which brews both draughts. The antidote
/// has a skill of its own in the catalog, `antidotos_miasma`, a specialty of this one; it takes
/// over once specialties draw on their trunk (RFC-0046 phase B3), for until then nobody could
/// start it.
pub(crate) const ALCHEMY: u16 = uo_types::skill_ids::ALQUIMIA_AGUA_MAGICA;
/// Item type of the mortar and pestle, the alchemist's tool.
pub(crate) const MORTAR: &str = "MortarPestle";
/// Graphic of the mortar and pestle (ModernUO `MortarPestle`).
pub(crate) const MORTAR_GRAPHIC: u16 = 0x0E9B;

/// Graphic for Magic Water (blue potion bottle; distinct from `food.rs` potions).
pub(crate) const MAGIC_WATER_GRAPHIC: u16 = 0x0F09;
/// Graphic for Miasma Antidote (black potion bottle; distinct from `food.rs` potions).
pub(crate) const MIASMA_ANTIDOTE_GRAPHIC: u16 = 0x0F06;

/// Default soul power restored by a dose of Magic Water.
pub(crate) const MAGIC_WATER_SOUL_GAIN: u16 = 10;
/// Default duration of Miasma Antidote protection: 5 real minutes at 20 Hz.
pub(crate) const MIASMA_ANTIDOTE_DURATION_TICKS: u64 = 5 * 60 * 20;

/// Kind of alchemy draught supported by this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AlchemyKind {
    /// Restores explorer `SoulPower` (capped at `soul_power_max`).
    MagicWater,
    /// Grants tick-bounded shielding from miasma grey dimming/corrosion.
    MiasmaAntidote,
}

/// Pure data specification for an alchemy recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AlchemyRecipe {
    /// Draught kind produced.
    pub kind: AlchemyKind,
    /// Item type / prefab name.
    pub item_type: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Bottle graphic.
    pub graphic: u16,
    /// UO palette hue.
    pub hue: u16,
    /// Its name in the menu, which says what it takes.
    pub label: &'static str,
    /// Lowest alchemy skill, in tenths, that may brew it: then half the brews come out.
    pub min_skill_tenths: i16,
    /// Alchemy skill, in tenths, from which no brew fails.
    pub max_skill_tenths: i16,
    /// The reagent.
    pub reagent: Supply,
    /// Units of reagent consumed per brew.
    pub reagent_units: u16,
    /// Soul power restored on consumption (`0` for non-restoring draughts).
    pub soul_power_gain: u16,
    /// Ticks of miasma protection granted on consumption (`0` for non-protecting draughts).
    pub protection_ticks: u64,
}

/// Magic stones of the common grade 9; the graded ones the Exchange House buys are left alone.
const STONES: Supply = Supply {
    item_type: MAGIC_STONE,
    unit_weight: 0,
    short: Words::Text("You do not have enough magic stones to make that."),
};

/// Pure table of Rafdonia's miasma alchemy recipes (RFC-0033 §7 front 15).
pub(crate) const ALCHEMY_RECIPES: [AlchemyRecipe; 2] = [
    AlchemyRecipe {
        kind: AlchemyKind::MagicWater,
        item_type: "MagicWater",
        name: "magic water",
        graphic: MAGIC_WATER_GRAPHIC,
        hue: 0x0481,
        label: "magic water (2 magic stones)",
        min_skill_tenths: 0,
        max_skill_tenths: 500,
        reagent: STONES,
        reagent_units: 2,
        soul_power_gain: MAGIC_WATER_SOUL_GAIN,
        protection_ticks: 0,
    },
    AlchemyRecipe {
        kind: AlchemyKind::MiasmaAntidote,
        item_type: "MiasmaAntidote",
        name: "miasma antidote",
        graphic: MIASMA_ANTIDOTE_GRAPHIC,
        hue: 0x0455,
        label: "miasma antidote (3 logs)",
        min_skill_tenths: 500,
        max_skill_tenths: 1000,
        // Charred and ground: charcoal.
        reagent: LOGS,
        reagent_units: 3,
        soul_power_gain: 0,
        protection_ticks: MIASMA_ANTIDOTE_DURATION_TICKS,
    },
];

/// Weight of a draught, in stones.
const DRAUGHT_WEIGHT: u16 = 1;

/// `recipe` as the craft menu makes it.
const fn brew(recipe: &AlchemyRecipe) -> Recipe {
    Recipe {
        item_type: recipe.item_type,
        name: recipe.name,
        label: Words::Text(recipe.label),
        graphic: recipe.graphic,
        weight: DRAUGHT_WEIGHT,
        min: recipe.min_skill_tenths,
        max: recipe.max_skill_tenths,
        units: recipe.reagent_units,
        supply: Some(recipe.reagent),
    }
}

/// The alchemist's menu.
const MENU: [Category; 1] = [Category {
    label: Words::Text("Draughts"),
    recipes: &[brew(&ALCHEMY_RECIPES[0]), brew(&ALCHEMY_RECIPES[1])],
}];

/// Alchemy, with the title and the grinding sound of ModernUO's `DefAlchemy`.
pub(crate) const SYSTEM: CraftSystem = CraftSystem {
    skill: ALCHEMY,
    title: 1_044_001, // ALCHEMY MENU
    menu: &MENU,
    supply: STONES,
    half_at_min: true,
    sound: 0x242,
    at_anvil: false,
};

/// Returns the immutable recipe for `kind`.
#[must_use]
pub(crate) const fn recipe_for(kind: AlchemyKind) -> &'static AlchemyRecipe {
    match kind {
        AlchemyKind::MagicWater => &ALCHEMY_RECIPES[0],
        AlchemyKind::MiasmaAntidote => &ALCHEMY_RECIPES[1],
    }
}

/// Identifies an alchemy draught from its graphic and name, avoiding collisions with unrelated
/// blue/black bottles.
#[must_use]
pub(crate) fn alchemy_of(graphic: u16, name: &str) -> Option<AlchemyKind> {
    let trimmed = name.trim();
    match graphic {
        MAGIC_WATER_GRAPHIC if trimmed.eq_ignore_ascii_case("magic water") => {
            Some(AlchemyKind::MagicWater)
        }
        MIASMA_ANTIDOTE_GRAPHIC if trimmed.eq_ignore_ascii_case("miasma antidote") => {
            Some(AlchemyKind::MiasmaAntidote)
        }
        _ => None,
    }
}

/// Built-in [`ItemType`] definition for an alchemy draught.
#[must_use]
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    let recipe = ALCHEMY_RECIPES
        .iter()
        .find(|recipe| recipe.item_type == item_type)?;
    Some(ItemType {
        item_type: recipe.item_type.to_string(),
        name: recipe.name.to_string(),
        graphic: recipe.graphic,
        hue: recipe.hue,
        weight: DRAUGHT_WEIGHT,
    })
}

impl ShardState {
    /// Returns whether an antidote keeps the miasma's dimming/corrosion off `mobile` at `tick`.
    #[must_use]
    pub(crate) fn has_miasma_protection(&self, mobile: Serial, tick: u64) -> bool {
        self.world
            .miasma_protection(mobile)
            .is_some_and(|protection| tick < protection.until_tick)
    }

    /// `own` drinks a Magic Water or Miasma Antidote bottle.
    pub(crate) async fn drink_alchemy(
        &mut self,
        session: SessionId,
        own: Serial,
        item: Serial,
        kind: AlchemyKind,
    ) {
        if !self.has_free_hand(own) {
            self.tell(session, "You must have a free hand to drink a potion.")
                .await;
            return;
        }
        match kind {
            AlchemyKind::MagicWater => self.drink_magic_water(session, own, item).await,
            AlchemyKind::MiasmaAntidote => self.drink_miasma_antidote(session, own, item).await,
        }
    }

    async fn drink_magic_water(&mut self, session: SessionId, own: Serial, item: Serial) {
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
        let recipe = recipe_for(AlchemyKind::MagicWater);
        if self
            .apply_command(GameCommand::RestoreSoulPower {
                explorer: own,
                amount: recipe.soul_power_gain,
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

    async fn drink_miasma_antidote(&mut self, session: SessionId, own: Serial, item: Serial) {
        let recipe = recipe_for(AlchemyKind::MiasmaAntidote);
        let container = self.world.contained_item(item).ok().map(|c| c.container);
        let ground = self.world.ground_item(item).ok();
        if self
            .apply_command(GameCommand::DrinkMiasmaAntidote {
                mobile: own,
                item,
                until_tick: self.tick.saturating_add(recipe.protection_ticks),
            })
            .is_err()
        {
            return;
        }
        self.show_used(item, container, ground).await;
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
    use super::*;

    #[test]
    fn the_menu_says_what_each_draught_takes() {
        for recipe in ALCHEMY_RECIPES {
            let units = format!("({} ", recipe.reagent_units);
            assert!(
                recipe.label.starts_with(recipe.name) && recipe.label.contains(&units),
                "{}",
                recipe.label
            );
        }
        assert_eq!(MENU[0].recipes.len(), ALCHEMY_RECIPES.len());
    }

    #[test]
    fn a_novice_can_learn_alchemy_up_to_the_antidote() {
        let [water, antidote] = ALCHEMY_RECIPES;
        assert_eq!(water.min_skill_tenths, 0, "skills start at zero");
        assert!(antidote.min_skill_tenths <= water.max_skill_tenths);
    }
}
