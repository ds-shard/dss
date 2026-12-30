//! Metal crafting tiers (RFC-0033 §7 front 4 & 15): Steel -> Lythinium -> Iridium -> Mithril, the
//! item types each is known by, and what the orthogonal [`MaterialProps`] of a piece are worth in
//! a fight, with zero item-vs-item branches (RFC-0006 Pillar B1). What each metal is, those
//! properties too, is in `data/labyrinth/metals.toml` ([`crate::metals`]).

use serde::Deserialize;
use uo_ecsr::{MaterialProps, MaterialState};

use crate::harvest::MINING_DEFINITION;
use crate::items::ItemType;
use crate::metals::{Metal, Metals};
use crate::recipes::Recipes;
use crate::smelting::INGOT_GRAPHIC;

/// Kinetic stimulus intensity applied to a forged weapon with [`MaterialProps`] on each hit.
pub(crate) const WEAPON_WEAR_INTENSITY: u16 = 20;
/// Kinetic stimulus intensity applied to the hit armor piece with [`MaterialProps`] on each hit.
pub(crate) const ARMOR_WEAR_INTENSITY: u16 = 25;

/// The four forged metal tiers of Rafdonia in strictly ascending order of hardness and skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MetalTier {
    /// Entry-tier alloy of iron, made at a forge and never mined.
    Steel,
    /// Light, arcane-conductive mid-tier alloy.
    Lythinium,
    /// Dense, heat-resistant high-tier metal.
    Iridium,
    /// Pinnacle metal: lightest, toughest, and most conductive.
    Mithril,
}

impl MetalTier {
    /// Every tier, from the softest to the hardest.
    pub(crate) const ALL: [Self; 4] = [Self::Steel, Self::Lythinium, Self::Iridium, Self::Mithril];
}

/// Prefab / item type name for ingots of `tier`.
#[must_use]
pub(crate) const fn ingot_type_for(tier: MetalTier) -> &'static str {
    match tier {
        MetalTier::Steel => "SteelIngot",
        MetalTier::Lythinium => "LythiniumIngot",
        MetalTier::Iridium => "IridiumIngot",
        MetalTier::Mithril => "MithrilIngot",
    }
}

/// Looks up the [`MetalTier`] whose ingot item type matches `ingot_type`.
#[must_use]
pub(crate) fn tier_for_ingot(ingot_type: &str) -> Option<MetalTier> {
    let mut tiers = MetalTier::ALL.into_iter();
    tiers.find(|&tier| ingot_type_for(tier) == ingot_type)
}

/// Prefab / item type name for raw ore of `tier`. Nothing gives ore of steel, an alloy
/// ([`crate::alloys`]), but a world saved when something did may still hold some, and it smelts.
#[must_use]
pub(crate) const fn ore_type_for(tier: MetalTier) -> &'static str {
    match tier {
        MetalTier::Steel => "SteelOre",
        MetalTier::Lythinium => "LythiniumOre",
        MetalTier::Iridium => "IridiumOre",
        MetalTier::Mithril => "MithrilOre",
    }
}

/// PascalCase prefab prefix for items forged from `tier` (e.g. `"Lythinium"`).
#[must_use]
pub(crate) const fn prefix_for(tier: MetalTier) -> &'static str {
    match tier {
        MetalTier::Steel => "Steel",
        MetalTier::Lythinium => "Lythinium",
        MetalTier::Iridium => "Iridium",
        MetalTier::Mithril => "Mithril",
    }
}

/// Looks up the [`MetalTier`] whose raw ore item type matches `ore_type`.
#[must_use]
pub(crate) fn tier_for_ore(ore_type: &str) -> Option<MetalTier> {
    let mut tiers = MetalTier::ALL.into_iter();
    tiers.find(|&tier| ore_type_for(tier) == ore_type)
}

/// Prefab / item type name for a blacksmithy recipe forged from `tier`.
#[must_use]
pub(crate) fn crafted_item_type(tier: MetalTier, base_item_type: &str) -> String {
    format!("{}{base_item_type}", prefix_for(tier))
}

/// Weapon damage bonus derived purely from orthogonal [`MaterialProps`] and optional
/// [`MaterialState`] (RFC-0006 Pillar B1: zero item-vs-item branches).
///
/// Scales monotonically with `max_integrity * (1000 - brittleness)`. Broken items
/// (`state.integrity == 0`), flammable materials, or non-conductive/soft materials return `0`.
#[must_use]
pub(crate) const fn material_damage_bonus(
    props: &MaterialProps,
    state: Option<&MaterialState>,
) -> u16 {
    material_combat_bonus(props, state)
}

/// Armor rating bonus derived purely from orthogonal [`MaterialProps`] and optional
/// [`MaterialState`] (RFC-0006 Pillar B1: zero item-vs-item branches).
#[must_use]
pub(crate) const fn material_armor_bonus(
    props: &MaterialProps,
    state: Option<&MaterialState>,
) -> u16 {
    material_combat_bonus(props, state)
}

const fn material_combat_bonus(props: &MaterialProps, state: Option<&MaterialState>) -> u16 {
    if !props.is_metal() || props.max_integrity <= 200 {
        return 0;
    }
    if let Some(st) = state
        && st.integrity == 0
    {
        return 0;
    }
    let brittleness = if props.brittleness > 1000 {
        1000
    } else {
        props.brittleness
    };
    let hardness = 1000_u32 - brittleness as u32;
    let bonus = (props.max_integrity as u32 * hardness) / 100_000;
    if bonus > u16::MAX as u32 {
        u16::MAX
    } else {
        bonus as u16
    }
}

/// Built-in [`ItemType`] and [`MaterialProps`] for a metal-tier ore, ingot, or forged
/// blacksmithy item, one of `recipes`, of one of `metals`. Ingots are weighed as a tenth of a stone each by
/// [`crate::weight::pile_weight`].
#[must_use]
pub(crate) fn material_builtin_type(
    recipes: &Recipes,
    metals: &Metals,
    item_type: &str,
) -> Option<(ItemType, MaterialProps)> {
    if let Some(tier) = tier_for_ingot(item_type) {
        return Some((ingot(metals.of(tier)), metals.of(tier).props));
    }
    if let Some(tier) = tier_for_ore(item_type) {
        let spec = metals.of(tier);
        return Some((
            ItemType {
                item_type: ore_type_for(tier).to_string(),
                name: format!("{} ore", spec.name),
                graphic: MINING_DEFINITION.graphic,
                hue: spec.hue,
                weight: MINING_DEFINITION.weight,
            },
            spec.props,
        ));
    }
    for spec in metals.all() {
        let prefix = prefix_for(spec.tier);
        if let Some(base) = item_type.strip_prefix(prefix)
            && let Some(forged) = recipes.forged(base)
        {
            return Some((
                ItemType {
                    item_type: item_type.to_string(),
                    name: format!("{} {}", spec.name, forged.name),
                    graphic: forged.graphic,
                    hue: spec.hue,
                    weight: forged.weight,
                },
                spec.props,
            ));
        }
    }
    None
}

/// Built-in [`ItemType`] for a metal-tier ingot, weighed as a tenth of a stone each by
/// [`crate::weight::pile_weight`].
#[must_use]
pub(crate) fn builtin_type(metals: &Metals, item_type: &str) -> Option<ItemType> {
    tier_for_ingot(item_type).map(|tier| ingot(metals.of(tier)))
}

fn ingot(metal: &Metal) -> ItemType {
    ItemType {
        item_type: ingot_type_for(metal.tier).to_string(),
        name: format!("{} ingot", metal.name),
        graphic: INGOT_GRAPHIC,
        hue: metal.hue,
        weight: 1,
    }
}
