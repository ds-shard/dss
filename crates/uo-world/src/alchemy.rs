//! Miasma alchemy (RFC-0033 §7 front 15): pure recipe table, deterministic `SoulPower`
//! restoration clamping, and tick-bounded miasma protection for players in Rafdonia's grey
//! perimeter.
//!
//! Item consumption goes strictly through [`ShardState::consume`] (logged
//! `GameCommand::ConsumeItem`). Protection timers are ephemeral planner state stored on
//! [`Alchemy`], never persisted directly to the ECS world, matching `potion_ready` and
//! `miasma.rs`.

use std::collections::BTreeMap;

use uo_ecsr::GameCommand;
use uo_net::SessionId;
use uo_types::Serial;

use crate::food;
use crate::items::ItemType;
use crate::state::ShardState;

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
    /// Minimum alchemy skill in tenths required to brew.
    pub min_skill_tenths: u16,
    /// Units of reagent consumed per brew.
    pub reagent_units: u16,
    /// Soul power restored on consumption (`0` for non-restoring draughts).
    pub soul_power_gain: u16,
    /// Ticks of miasma protection granted on consumption (`0` for non-protecting draughts).
    pub protection_ticks: u64,
}

/// Pure table of Rafdonia's miasma alchemy recipes (RFC-0033 §7 front 15).
pub(crate) const ALCHEMY_RECIPES: [AlchemyRecipe; 2] = [
    AlchemyRecipe {
        kind: AlchemyKind::MagicWater,
        item_type: "MagicWater",
        name: "magic water",
        graphic: MAGIC_WATER_GRAPHIC,
        hue: 0x0481,
        min_skill_tenths: 300,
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
        min_skill_tenths: 500,
        reagent_units: 3,
        soul_power_gain: 0,
        protection_ticks: MIASMA_ANTIDOTE_DURATION_TICKS,
    },
];

/// Tick-bounded protection record for a mobile under the effect of a Miasma Antidote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MiasmaProtection {
    /// First simulation tick on which the protection is no longer active.
    pub until_tick: u64,
}

/// Ephemeral alchemy planner state owned by [`ShardState`].
#[derive(Debug, Default)]
pub(crate) struct Alchemy {
    /// Active miasma protections keyed by mobile serial.
    protections: BTreeMap<Serial, MiasmaProtection>,
}

impl Alchemy {
    /// Grants `duration_ticks` of miasma protection to `mobile` starting at `now_tick`,
    /// extending (never shortening) any active protection.
    pub(crate) fn grant_miasma_protection(
        &mut self,
        mobile: Serial,
        now_tick: u64,
        duration_ticks: u64,
    ) -> MiasmaProtection {
        let candidate = now_tick.saturating_add(duration_ticks);
        let until_tick = self
            .protections
            .get(&mobile)
            .map_or(candidate, |prev| prev.until_tick.max(candidate));
        let protection = MiasmaProtection { until_tick };
        self.protections.insert(mobile, protection);
        protection
    }

    /// Returns whether `mobile` is actively shielded from miasma at `tick`
    /// (`tick < until_tick`).
    #[must_use]
    pub(crate) fn has_miasma_protection(&self, mobile: Serial, tick: u64) -> bool {
        self.protections
            .get(&mobile)
            .is_some_and(|protection| tick < protection.until_tick)
    }

    /// Drops expired protection entries as of `tick`.
    pub(crate) fn prune_expired(&mut self, tick: u64) {
        self.protections
            .retain(|_, protection| tick < protection.until_tick);
    }
}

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
        weight: 1,
    })
}

impl ShardState {
    /// Returns whether `mobile` is currently shielded from miasma dimming/corrosion at
    /// `self.tick`.
    #[must_use]
    pub(crate) fn has_miasma_protection(&self, mobile: Serial, tick: u64) -> bool {
        self.alchemy.has_miasma_protection(mobile, tick)
    }

    /// Consumes a Magic Water or Miasma Antidote bottle through the op-logged
    /// [`GameCommand::ConsumeItem`] and [`GameCommand::RestoreSoulPower`] paths.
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
        if !self.consume(own, item).await {
            return;
        }
        self.alchemy
            .grant_miasma_protection(own, self.tick, recipe.protection_ticks);
        if let Ok(me) = self.world.mobile_snapshot(own) {
            self.eat_motion(&me, food::DRINK_SOUND).await;
            // Re-evaluate miasma dimming right away so a player already in the grey lifts it.
            self.send_light(session, &me).await;
        }
        self.tell(session, "The antidote shields you from the witch's miasma.")
            .await;
    }
}
