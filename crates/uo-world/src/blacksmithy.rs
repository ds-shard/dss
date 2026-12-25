//! Blacksmithy (basic parity front 15, RFC-0028 §5): the smith's tools, the anvil and the
//! forge it must stand by, and what it makes of iron ingots.
//!
//! The crafting itself is [`crate::crafting`]'s, the same menu and rules as carpentry with the
//! smith's own: the hammer's sound, no chance at an item's lowest skill, and an anvil and a
//! forge within [`ANVIL_REACH`] tiles, items or statics, when the menu opens, when the craft
//! starts and when it is done.
//!
//! The recipes are ModernUO's (`DefBlacksmithy.cs`) before Age of Shadows, iron only: ringmail,
//! chainmail, platemail, helmets, shields and the weapons the shard fights with (the war mace,
//! which the weapon table does not have yet, is left out).

use uo_types::{Facet, Serial};

use crate::crafting::{Category, CraftSystem, Recipe, Supply, Words, recipe};
use crate::metal_tiers::{self, MetalTier};
use crate::smelting::{self, INGOT};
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
/// Cliloc "Para forjar, fique perto de uma bigorna e de uma forja."
pub(crate) const NOT_NEAR_CLILOC: u32 = 1_044_267;

/// Blacksmithy (ModernUO `DefBlacksmithy`): the hammer's sound 0x2A.
pub(crate) const SYSTEM: CraftSystem = CraftSystem {
    skill: BLACKSMITH,
    title: 1_044_002, // BLACKSMITHY MENU
    menu: &MENU,
    supply: Supply {
        item_type: INGOT,
        // An ingot weighs a tenth of a stone.
        unit_weight: 0,
        short: Words::Cliloc(1_044_037), // You do not have sufficient metal to make that.
    },
    half_at_min: false,
    sound: 0x2A,
    at_anvil: true,
};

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

/// The ingot item type consumed for `tier` (`"IronIngot"` for `None`).
pub(crate) fn resource_for(tier: Option<MetalTier>) -> &'static str {
    match tier {
        None => INGOT,
        Some(tier) => metal_tiers::spec_for(tier).ingot_type,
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
pub(crate) fn skill_range_for(tier: Option<MetalTier>, recipe: &Recipe) -> (i16, i16) {
    let Some(tier) = tier else {
        return (recipe.min, recipe.max);
    };
    let spec = metal_tiers::spec_for(tier);
    let min = recipe
        .min
        .max(i16::try_from(spec.min_skill_tenths).unwrap_or(i16::MAX));
    let max = recipe
        .max
        .max(i16::try_from(spec.max_skill_tenths).unwrap_or(i16::MAX));
    (min, max.max(min + 1))
}

/// Looks up a base blacksmithy recipe by its `item_type` (e.g. `"Broadsword"`).
pub(crate) fn recipe_by_type(item_type: &str) -> Option<&'static Recipe> {
    MENU.iter()
        .flat_map(|category| category.recipes)
        .find(|r| r.item_type == item_type)
}

/// The blacksmithy menu (ModernUO `DefBlacksmithy.InitCraftList` before Age of Shadows, iron
/// only).
pub(crate) const MENU: [Category; 9] = [
    Category {
        label: Words::Cliloc(1_011_076), // Ringmail
        recipes: &[
            recipe(
                "RingmailGloves",
                "ringmail gloves",
                1_025_099,
                0x13EB,
                2,
                (120, 620),
                10,
            ),
            recipe(
                "RingmailLegs",
                "ringmail leggings",
                1_025_104,
                0x13F0,
                15,
                (194, 694),
                16,
            ),
            recipe(
                "RingmailArms",
                "ringmail sleeves",
                1_025_103,
                0x13EE,
                15,
                (169, 669),
                14,
            ),
            recipe(
                "RingmailChest",
                "ringmail tunic",
                1_025_100,
                0x13EC,
                15,
                (219, 719),
                18,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_077), // Chainmail
        recipes: &[
            recipe(
                "ChainCoif",
                "chainmail coif",
                1_025_051,
                0x13BB,
                1,
                (145, 645),
                10,
            ),
            recipe(
                "ChainLegs",
                "chainmail leggings",
                1_025_054,
                0x13BE,
                7,
                (367, 867),
                18,
            ),
            recipe(
                "ChainChest",
                "chainmail tunic",
                1_025_055,
                0x13BF,
                7,
                (391, 891),
                20,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_078), // Platemail
        recipes: &[
            recipe(
                "PlateArms",
                "platemail arms",
                1_025_136,
                0x1410,
                5,
                (663, 1163),
                18,
            ),
            recipe(
                "PlateGloves",
                "platemail gloves",
                1_025_140,
                0x1414,
                2,
                (589, 1089),
                12,
            ),
            recipe(
                "PlateGorget",
                "platemail gorget",
                1_025_139,
                0x1413,
                2,
                (564, 1064),
                10,
            ),
            recipe(
                "PlateLegs",
                "platemail legs",
                1_025_137,
                0x1411,
                7,
                (688, 1188),
                20,
            ),
            recipe(
                "PlateChest",
                "platemail tunic",
                1_046_431,
                0x1415,
                10,
                (750, 1250),
                25,
            ),
            recipe(
                "FemalePlateChest",
                "female plate",
                1_046_430,
                0x1C04,
                4,
                (441, 941),
                20,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_079), // Helmets
        recipes: &[
            recipe("Bascinet", "bascinet", 1_025_132, 0x140C, 5, (83, 583), 15),
            recipe(
                "CloseHelm",
                "close helmet",
                1_025_128,
                0x1408,
                5,
                (379, 879),
                15,
            ),
            recipe("Helmet", "helmet", 1_025_130, 0x140A, 5, (379, 879), 15),
            recipe(
                "NorseHelm",
                "norse helm",
                1_025_134,
                0x140E,
                5,
                (379, 879),
                15,
            ),
            recipe(
                "PlateHelm",
                "plate helm",
                1_025_138,
                0x1412,
                5,
                (626, 1126),
                15,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_080), // Shields
        recipes: &[
            recipe("Buckler", "buckler", 1_027_027, 0x1B73, 5, (-250, 250), 10),
            recipe(
                "BronzeShield",
                "bronze shield",
                1_027_026,
                0x1B72,
                6,
                (-152, 348),
                12,
            ),
            recipe(
                "HeaterShield",
                "heater shield",
                1_027_030,
                0x1B76,
                8,
                (243, 743),
                18,
            ),
            recipe(
                "MetalShield",
                "metal shield",
                1_027_035,
                0x1B7B,
                6,
                (-102, 398),
                14,
            ),
            recipe(
                "MetalKiteShield",
                "metal kite shield",
                1_027_028,
                0x1B74,
                7,
                (46, 546),
                16,
            ),
            recipe(
                "WoodenKiteShield",
                "wooden kite shield",
                1_027_032,
                0x1B78,
                5,
                (-152, 348),
                8,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_081), // Bladed
        recipes: &[
            recipe(
                "Broadsword",
                "broadsword",
                1_023_934,
                0x0F5E,
                6,
                (354, 854),
                10,
            ),
            recipe("Cutlass", "cutlass", 1_025_185, 0x1441, 8, (243, 743), 8),
            recipe("Dagger", "dagger", 1_023_921, 0x0F52, 1, (-4, 496), 3),
            recipe("Katana", "katana", 1_025_119, 0x13FF, 6, (441, 941), 8),
            recipe("Kryss", "kryss", 1_025_121, 0x1401, 2, (367, 867), 8),
            recipe(
                "Longsword",
                "longsword",
                1_023_937,
                0x0F61,
                7,
                (280, 780),
                12,
            ),
            recipe("Scimitar", "scimitar", 1_025_046, 0x13B6, 5, (317, 817), 10),
            recipe(
                "VikingSword",
                "viking sword",
                1_025_049,
                0x13B9,
                6,
                (243, 743),
                14,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_082), // Axes
        recipes: &[
            recipe("Axe", "axe", 1_023_913, 0x0F49, 4, (342, 842), 14),
            recipe(
                "BattleAxe",
                "battle axe",
                1_023_911,
                0x0F47,
                4,
                (305, 805),
                14,
            ),
            recipe(
                "DoubleAxe",
                "double axe",
                1_023_915,
                0x0F4B,
                8,
                (293, 793),
                12,
            ),
            recipe(
                "ExecutionersAxe",
                "executioner's axe",
                1_023_909,
                0x0F45,
                8,
                (342, 842),
                14,
            ),
            recipe(
                "LargeBattleAxe",
                "large battle axe",
                1_025_115,
                0x13FB,
                6,
                (280, 780),
                12,
            ),
            recipe(
                "TwoHandedAxe",
                "two-handed axe",
                1_025_187,
                0x1443,
                8,
                (330, 830),
                16,
            ),
            recipe("WarAxe", "war axe", 1_025_040, 0x13B0, 8, (391, 891), 16),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_083), // Polearms
        recipes: &[
            recipe("Bardiche", "bardiche", 1_023_917, 0x0F4D, 7, (317, 817), 18),
            recipe("Halberd", "halberd", 1_025_183, 0x143E, 16, (391, 891), 20),
            recipe(
                "ShortSpear",
                "short spear",
                1_025_123,
                0x1403,
                4,
                (453, 953),
                6,
            ),
            recipe("Spear", "spear", 1_023_938, 0x0F62, 7, (490, 990), 12),
            recipe("WarFork", "war fork", 1_025_125, 0x1405, 9, (429, 929), 12),
        ],
    },
    Category {
        label: Words::Cliloc(1_011_084), // Bashing
        recipes: &[
            recipe(
                "HammerPick",
                "hammer pick",
                1_025_181,
                0x143D,
                9,
                (342, 842),
                16,
            ),
            recipe("Mace", "mace", 1_023_932, 0x0F5C, 14, (145, 645), 6),
            recipe("Maul", "maul", 1_025_179, 0x143B, 10, (194, 694), 10),
            recipe(
                "WarHammer",
                "war hammer",
                1_025_177,
                0x1439,
                10,
                (342, 842),
                16,
            ),
        ],
    },
];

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
    use crate::{armor, weapons};

    #[test]
    fn what_a_smith_makes_is_armor_a_shield_or_a_weapon_the_shard_knows() {
        for (i, category) in MENU.iter().enumerate() {
            for r in category.recipes {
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
