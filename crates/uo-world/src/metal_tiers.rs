//! Metal crafting tiers (RFC-0033 §7 front 4 & 15): pure data table mapping
//! Steel -> Lythinium -> Iridium -> Mithril directly onto orthogonal [`MaterialProps`] with
//! zero item-vs-item branches (RFC-0006 Pillar B1).

use serde::Deserialize;
use uo_ecsr::{MaterialProps, MaterialState};

use crate::harvest::MINING_DEFINITION;
use crate::items::ItemType;
use crate::recipes::Recipes;
use crate::smelting::INGOT_GRAPHIC;

/// Kinetic stimulus intensity applied to a forged weapon with [`MaterialProps`] on each hit.
pub(crate) const WEAPON_WEAR_INTENSITY: u16 = 20;
/// Kinetic stimulus intensity applied to the hit armor piece with [`MaterialProps`] on each hit.
pub(crate) const ARMOR_WEAR_INTENSITY: u16 = 25;

/// The four forged metal tiers of Rafdonia in strictly ascending order of hardness and skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetalTier {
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

/// Complete immutable specification of a single [`MetalTier`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetalTierSpec {
    /// Tier enum tag.
    pub tier: MetalTier,
    /// Lowercase display name.
    pub name: &'static str,
    /// Prefab / item type name for ingots of this tier.
    pub ingot_type: &'static str,
    /// UO palette hue.
    pub hue: u16,
    /// Minimum blacksmithy skill in tenths required to attempt this tier.
    pub min_skill_tenths: u16,
    /// Blacksmithy skill in tenths at which attempts reach full success rate.
    pub max_skill_tenths: u16,
    /// Orthogonal material physics properties (RFC-0006 Pillar B1).
    pub props: MaterialProps,
}

/// Ordered data table for all four metal tiers (`Steel -> Lythinium -> Iridium -> Mithril`).
pub const ALL_METAL_TIERS: [MetalTierSpec; 4] = [
    MetalTierSpec {
        tier: MetalTier::Steel,
        name: "steel",
        ingot_type: "SteelIngot",
        hue: 0x0455,
        min_skill_tenths: 200,
        max_skill_tenths: 700,
        props: MaterialProps {
            flammability: 0,
            conductivity: 850,
            brittleness: 200,
            buoyancy: 60,
            porosity: 20,
            thermal_resistance: 780,
            max_integrity: 350,
        },
    },
    MetalTierSpec {
        tier: MetalTier::Lythinium,
        name: "lythinium",
        ingot_type: "LythiniumIngot",
        hue: 0x0482,
        min_skill_tenths: 450,
        max_skill_tenths: 900,
        props: MaterialProps {
            flammability: 0,
            conductivity: 900,
            brittleness: 140,
            buoyancy: 120,
            porosity: 10,
            thermal_resistance: 860,
            max_integrity: 520,
        },
    },
    MetalTierSpec {
        tier: MetalTier::Iridium,
        name: "iridium",
        ingot_type: "IridiumIngot",
        hue: 0x048E,
        min_skill_tenths: 700,
        max_skill_tenths: 1050,
        props: MaterialProps {
            flammability: 0,
            conductivity: 940,
            brittleness: 90,
            buoyancy: 40,
            porosity: 5,
            thermal_resistance: 930,
            max_integrity: 720,
        },
    },
    MetalTierSpec {
        tier: MetalTier::Mithril,
        name: "mithril",
        ingot_type: "MithrilIngot",
        hue: 0x0481,
        min_skill_tenths: 850,
        max_skill_tenths: 1200,
        props: MaterialProps {
            flammability: 0,
            conductivity: 980,
            brittleness: 40,
            buoyancy: 240,
            porosity: 0,
            thermal_resistance: 990,
            max_integrity: 950,
        },
    },
];

/// Returns the immutable specification for `tier`.
#[must_use]
pub const fn spec_for(tier: MetalTier) -> &'static MetalTierSpec {
    match tier {
        MetalTier::Steel => &ALL_METAL_TIERS[0],
        MetalTier::Lythinium => &ALL_METAL_TIERS[1],
        MetalTier::Iridium => &ALL_METAL_TIERS[2],
        MetalTier::Mithril => &ALL_METAL_TIERS[3],
    }
}

/// Returns the [`MaterialProps`] for `tier` directly from the data table.
#[must_use]
pub const fn material_props_for(tier: MetalTier) -> MaterialProps {
    spec_for(tier).props
}

/// Looks up the [`MetalTier`] whose ingot item type matches `ingot_type`.
#[must_use]
pub fn tier_for_ingot(ingot_type: &str) -> Option<MetalTier> {
    ALL_METAL_TIERS
        .iter()
        .find(|spec| spec.ingot_type == ingot_type)
        .map(|spec| spec.tier)
}

/// Looks up a [`MetalTier`] by case-insensitive name (`"steel"`, `"lythinium"`, `"iridium"`,
/// `"mithril"`).
#[must_use]
pub fn tier_by_name(name: &str) -> Option<MetalTier> {
    ALL_METAL_TIERS
        .iter()
        .find(|spec| spec.name.eq_ignore_ascii_case(name))
        .map(|spec| spec.tier)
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
    ALL_METAL_TIERS
        .iter()
        .find(|spec| ore_type_for(spec.tier) == ore_type)
        .map(|spec| spec.tier)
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
/// blacksmithy item, one of `recipes`. Ingots are weighed as a tenth of a stone each by
/// [`crate::weight::pile_weight`].
#[must_use]
pub(crate) fn material_builtin_type(
    recipes: &Recipes,
    item_type: &str,
) -> Option<(ItemType, MaterialProps)> {
    if let Some(tier) = tier_for_ingot(item_type) {
        let spec = spec_for(tier);
        return Some((
            ItemType {
                item_type: spec.ingot_type.to_string(),
                name: format!("{} ingot", spec.name),
                graphic: INGOT_GRAPHIC,
                hue: spec.hue,
                weight: 1,
            },
            spec.props,
        ));
    }
    if let Some(tier) = tier_for_ore(item_type) {
        let spec = spec_for(tier);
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
    for spec in ALL_METAL_TIERS {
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
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    let spec = spec_for(tier_for_ingot(item_type)?);
    Some(ItemType {
        item_type: spec.ingot_type.to_string(),
        name: format!("{} ingot", spec.name),
        graphic: INGOT_GRAPHIC,
        hue: spec.hue,
        weight: 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metals::{EssenceDrop, Metal, SteelAlloy};
    use crate::{alloys, floor1, veins};

    /// `data/labyrinth/metals.toml` says what the tables of the metals, the rock, the veins, the
    /// alloy and the essences say, entry by entry (RFC-0055 step 5b). It goes with them.
    #[test]
    fn the_file_says_what_the_tables_say() {
        let metals = &crate::Content::test_embedded().metals;
        let old = ALL_METAL_TIERS.map(|old| Metal {
            tier: old.tier,
            name: old.name.to_string(),
            hue: old.hue,
            min_skill_tenths: old.min_skill_tenths,
            max_skill_tenths: old.max_skill_tenths,
            props: old.props,
        });
        assert_eq!(metals.all(), &old);
        for old in &old {
            assert_eq!(metals.of(old.tier), old);
        }
        let rock = &metals.floor1;
        let shares = rock.metals.iter().map(|it| (Some(it.tier), it.share));
        let shares: Vec<_> = [(None, rock.iron)].into_iter().chain(shares).collect();
        assert_eq!(shares, veins::FLOOR1);
        let ore: Vec<_> = rock.metals.iter().map(|it| (it.tier, it.ore)).collect();
        assert_eq!(ore, floor1::VEIN_ORE);
        assert_eq!(rock.veins, floor1::VEINS);
        let (iron, logs) = (alloys::IRON, alloys::LOGS);
        assert_eq!(metals.steel, SteelAlloy { iron, logs });
        assert_eq!(
            metals.essence_drop,
            EssenceDrop {
                first: floor1::DROP_P0_BASIS_POINTS,
                doubles_after: floor1::DROP_K,
                cap: floor1::DROP_CAP_BASIS_POINTS,
                fade_ticks: floor1::ESSENCE_FADE_TICKS,
            }
        );
        // The ingots are named after their metal, as the ore and the gear are.
        for old in ALL_METAL_TIERS {
            assert_eq!(old.ingot_type, format!("{}Ingot", prefix_for(old.tier)));
        }
    }
}
