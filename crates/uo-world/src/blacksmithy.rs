//! Blacksmithy (basic parity front 15, RFC-0028 §5): the smith's tools, the anvil and the
//! forge it must stand by, and what it makes of iron ingots.
//!
//! The crafting itself is [`crate::crafting`]'s, the same menu and rules as carpentry with the
//! smith's own: the hammer's sound, no chance at an item's lowest skill, and an anvil and a
//! forge within [`ANVIL_REACH`] tiles, items or statics, when the menu opens, when the craft
//! starts and when it is done.
//!
//! The recipes are in `data/recipes.toml` ([`crate::recipes`]), for iron.

use uo_types::{Facet, Serial};

use crate::metal_tiers::{self, MetalTier};
use crate::metals::Metals;
use crate::recipes::Recipe;
use crate::smelting;
use crate::state::ShardState;

/// Catalog id of `forja_laminas`, the smith's skill (RFC-0046).
pub(crate) const BLACKSMITH: u16 = uo_types::skill_ids::FORJA_LAMINAS;
/// Item type of the smith's hammer a new smith starts with.
pub(crate) const HAMMER: &str = "SmithHammer";
/// Graphic of the smith's hammer.
pub(crate) const HAMMER_GRAPHIC: u16 = 0x13E3;
/// How far, in tiles, the anvil and the forge may be (ModernUO's range of 2).
pub(crate) const ANVIL_REACH: u16 = 2;
/// Cliloc 1044267, said when the menu would open away from them.
pub(crate) const NOT_NEAR: &str = "Para forjar, fique perto de uma bigorna e de uma forja.";
/// Cliloc "You must be near an anvil and a forge to smith items."
pub(crate) const NOT_NEAR_CLILOC: u32 = 1_044_267;

/// Whether `graphic` is a smith's tool (ModernUO `SmithHammer`, `Tongs`, `SledgeHammer`, both
/// facings).
pub(crate) const fn is_tool(graphic: u16) -> bool {
    matches!(graphic, 0x13E3 | 0x13E4 | 0x0FBB | 0x0FBC | 0x0FB4 | 0x0FB5)
}

/// Whether `graphic` is an anvil (ModernUO `CheckAnvilAndForge`).
pub(crate) const fn is_anvil(graphic: u16) -> bool {
    matches!(graphic, 0x0FAF | 0x0FB0 | 0x2DD5 | 0x2DD6)
}

/// Cycles the smith's selected metal resource: Iron -> Steel -> Lythinium -> Iridium -> Mithril
/// -> Iron.
pub(crate) const fn next_material(current: Option<MetalTier>) -> Option<MetalTier> {
    match current {
        None => Some(MetalTier::Steel),
        Some(MetalTier::Steel) => Some(MetalTier::Lythinium),
        Some(MetalTier::Lythinium) => Some(MetalTier::Iridium),
        Some(MetalTier::Iridium) => Some(MetalTier::Mithril),
        Some(MetalTier::Mithril) => None,
    }
}

/// Display label for the selected metal in the blacksmithy craft gump.
pub(crate) const fn material_label(tier: Option<MetalTier>) -> &'static str {
    match tier {
        None => "METAL: IRON",
        Some(MetalTier::Steel) => "METAL: STEEL",
        Some(MetalTier::Lythinium) => "METAL: LYTHINIUM",
        Some(MetalTier::Iridium) => "METAL: IRIDIUM",
        Some(MetalTier::Mithril) => "METAL: MITHRIL",
    }
}

/// The crafted item type name for `recipe_item_type` forged from `tier`.
pub(crate) fn crafted_type_for(tier: Option<MetalTier>, recipe_item_type: &str) -> String {
    match tier {
        None => recipe_item_type.to_string(),
        Some(tier) => metal_tiers::crafted_item_type(tier, recipe_item_type),
    }
}

/// Effective `(min, max)` Blacksmithy skill range (in tenths) for `recipe` forged from `tier`.
pub(crate) fn skill_range_for(
    metals: &Metals,
    tier: Option<MetalTier>,
    recipe: &Recipe,
) -> (i16, i16) {
    let Some(tier) = tier else {
        return (recipe.min, recipe.max);
    };
    let spec = metals.of(tier);
    let min = recipe
        .min
        .max(i16::try_from(spec.min_skill_tenths).unwrap_or(i16::MAX));
    let max = recipe
        .max
        .max(i16::try_from(spec.max_skill_tenths).unwrap_or(i16::MAX));
    (min, max.max(min + 1))
}

impl ShardState {
    /// Whether `own` stands within [`ANVIL_REACH`] tiles of an anvil and of a forge, each an
    /// item on the ground or, when the shard has the map, a static.
    pub(crate) fn near_anvil_and_forge(&self, own: Serial) -> bool {
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return false;
        };
        let mut graphics: Vec<u16> = self
            .world
            .items_in_range(me.facet, me.pos, ANVIL_REACH)
            .into_iter()
            .filter_map(|item| self.world.item_graphic(item).ok())
            .collect();
        if let Some(data) = self.config.terrain.as_deref() {
            graphics.extend(statics_around(data, me.facet, me.pos.x, me.pos.y));
        }
        graphics.iter().any(|&g| is_anvil(g)) && graphics.iter().any(|&g| smelting::is_forge(g))
    }
}

/// The graphics of the statics within [`ANVIL_REACH`] tiles of `(x, y)`.
fn statics_around(data: &uo_data::ClientData, facet: Facet, x: u16, y: u16) -> Vec<u16> {
    let reach = i32::from(ANVIL_REACH);
    let mut graphics = Vec::new();
    for dx in -reach..=reach {
        for dy in -reach..=reach {
            let (Ok(tx), Ok(ty)) = (
                u16::try_from(i32::from(x) + dx),
                u16::try_from(i32::from(y) + dy),
            ) else {
                continue;
            };
            if let Ok(tiles) = data.statics(facet, tx, ty) {
                graphics.extend(tiles.iter().map(|tile| tile.id));
            }
        }
    }
    graphics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::Craft;
    use crate::{armor, weapons};

    #[test]
    fn what_a_smith_makes_is_armor_a_shield_or_a_weapon_the_shard_knows() {
        let menu = &crate::Content::test_embedded()
            .recipes
            .of(Craft::Blacksmithy)
            .menu;
        for (i, category) in menu.iter().enumerate() {
            for r in category.recipes.iter().map(|recipe| &recipe.item) {
                let known = match i {
                    0..=3 => armor::rating_of(r.graphic).is_some(),
                    4 => true,
                    _ => weapons::weapon_of(r.graphic).is_some(),
                };
                assert!(known, "{} 0x{:04X}", r.item_type, r.graphic);
            }
        }
    }

    #[test]
    fn tools_anvils_and_forges_go_by_graphic() {
        assert!(is_tool(HAMMER_GRAPHIC) && is_tool(0x0FBB) && !is_tool(0x1034));
        assert!(is_anvil(0x0FAF) && !is_anvil(0x0FB1));
    }
}
