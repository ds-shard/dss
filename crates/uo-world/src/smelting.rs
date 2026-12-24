//! Smelting (basic parity front 15, RFC-0028 §4): iron ore into ingots at a forge.
//!
//! Double-clicking ore the player carries asks for a target (`0x6C`, ground allowed). Picking
//! a forge within [`FORGE_REACH`] tiles, a forge item or a forge static, checks Mining from
//! 25 to 75 (ModernUO's iron difficulty of 50, give or take 25). A success turns the whole pile
//! into ingots in the backpack, two for each large ore; a failure burns half the pile away.
//! Either is one logged `GameCommand::Craft`: the ore leaves its pile and the ingots, on a
//! success, join a stack of ingots in the backpack or make a new one. Smelting takes no time,
//! as in ModernUO.
//!
//! The rules are ModernUO's (`Ore.cs`), iron only; combining two piles of ore is not done yet.

use tracing::warn;
use uo_ecsr::{GameCommand, ItemMade, ItemRoot, UnitsTaken};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::{Facet, Point3D, Serial};

use crate::gains::Difficulty;
use crate::items::ItemType;
use crate::targeting::{Picked, Purpose};
use crate::{containers, state::ShardState};

/// Catalog id of `fundicao_aco`, the skill that smelts ore (RFC-0046; Mining smelted before).
pub(crate) const SMELTING: u16 = uo_types::skill_ids::FUNDICAO_ACO;

/// Item type of the ingots smelting makes.
pub(crate) const INGOT: &str = "IronIngot";
/// Graphic of an iron ingot (ModernUO `BaseIngot`).
pub(crate) const INGOT_GRAPHIC: u16 = 0x1BF2;
/// How far, in tiles, the forge may be from the player (ModernUO's target range of 2).
pub(crate) const FORGE_REACH: u16 = 2;
/// The Mining check of smelting iron: no chance at 25.0, sure at 75.0.
pub(crate) const SMELT_DIFFICULTY: Difficulty = Difficulty::Range { min: 250, max: 750 };

/// Cliloc 501971.
const ASK: &str =
    "Select the forge on which to smelt the ore, or another pile of ore with which to combine it.";
/// Cliloc 501976.
const ORE_TOO_FAR: &str = "The ore is too far away.";
/// What the player hears when the forge is out of reach.
const FORGE_TOO_FAR: &str = "That is too far away.";
/// Cliloc 501987.
const NOT_ENOUGH: &str = "There is not enough metal-bearing ore in this pile to make an ingot.";
/// Cliloc 501988.
const SMELTED: &str =
    "You smelt the ore removing the impurities and put the metal in your backpack.";
/// Cliloc 501990.
const BURNED: &str = "You burn away the impurities but are left with less useable metal.";

/// Whether `graphic` is a pile of ore: small, medium clump, large and medium (ModernUO
/// `BaseOre`).
pub(crate) const fn is_ore(graphic: u16) -> bool {
    matches!(graphic, 0x19B7..=0x19BA)
}

/// Whether `graphic` is a forge, as an item or a static (ModernUO `IsForge`: the forge and
/// the parts of the large forges).
pub(crate) const fn is_forge(graphic: u16) -> bool {
    matches!(graphic, 0x0FB1 | 0x197A..=0x19A9 | 0x2DD8)
}

/// How much of a pile of `amount` ore of `graphic` a success uses and the ingots it gives
/// (ModernUO `Ore.OnTarget`): two ingots a large ore, one a medium, one for two small. `None`
/// when the pile makes no ingot.
pub(crate) fn smelt_yield(graphic: u16, amount: u16) -> Option<(u16, u16)> {
    let max = uo_ecsr::MAX_STACK;
    let (used, ingots) = match graphic {
        0x19B7 => {
            let used = amount - amount % 2;
            (used, used / 2)
        }
        0x19B9 => {
            let used = amount.min(max / 2);
            (used, used * 2)
        }
        _ => (amount, amount),
    };
    (ingots > 0).then_some((used, ingots))
}

/// The ore a failure burns away: half the pile, so a single ore is lost.
pub(crate) const fn burned(amount: u16) -> u16 {
    amount - amount / 2
}

/// The ingot item type, hue, and Mining difficulty for smelting a pile of `ore_type`.
/// Iron ore (and untyped ore) keeps its classic defaults; metal-tier ores smelt into their
/// canonical tier ingot type, hue, and skill range (RFC-0033 §7).
pub(crate) fn smelt_output(ore_type: Option<&str>) -> (&'static str, u16, Difficulty) {
    if let Some(tier) = ore_type.and_then(crate::metal_tiers::tier_for_ore) {
        let spec = crate::metal_tiers::spec_for(tier);
        return (
            spec.ingot_type,
            spec.hue,
            Difficulty::Range {
                min: spec.min_skill_tenths,
                max: spec
                    .max_skill_tenths
                    .max(spec.min_skill_tenths.saturating_add(1)),
            },
        );
    }
    (INGOT, 0, SMELT_DIFFICULTY)
}

/// The built-in item types of smelting: iron ingots and the RFC-0033 metal-tier ingots, defined
/// when the shard first makes one and the configuration does not define it.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    if item_type == INGOT {
        return Some(ItemType {
            item_type: INGOT.to_string(),
            name: "iron ingot".to_string(),
            graphic: INGOT_GRAPHIC,
            hue: 0,
            // Weighed as a tenth of a stone each by `weight::pile_weight`.
            weight: 1,
        });
    }
    crate::metal_tiers::builtin_type(item_type)
}

impl ShardState {
    /// Double-click on ore the player carries: asks for the forge.
    pub(crate) async fn use_ore(&mut self, session: SessionId, own: Serial, ore: Serial) {
        if !self.carries(own, ore) {
            self.tell(session, ORE_TOO_FAR).await;
            return;
        }
        self.tell(session, ASK).await;
        self.ask_target(session, Purpose::Smelt { ore }, TargetFlags::Neutral, true)
            .await;
    }

    /// Whether `own` carries `item`, worn or inside what it wears.
    pub(crate) fn carries(&self, own: Serial, item: Serial) -> bool {
        matches!(self.world.item_root(item), Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
    }

    /// Where a forge the player picked stands, or `None` when it picked no forge. A static
    /// is in `facet`, the player's, and must stand on the tile when the shard has the map.
    fn forge_at(&self, facet: Facet, picked: Picked) -> Option<(Facet, Point3D)> {
        match picked {
            Picked::Object(item) => {
                let ItemRoot::Ground { facet, pos, .. } = self.world.item_root(item).ok()? else {
                    return None;
                };
                self.world
                    .item_graphic(item)
                    .is_ok_and(is_forge)
                    .then_some((facet, pos))
            }
            Picked::Ground { pos, graphic } => (is_forge(graphic)
                && self.picked_tile(facet, pos, graphic).is_some())
            .then_some((facet, pos)),
        }
    }

    /// The player picked where to smelt `ore`: a forge in reach makes ingots of it, or burns
    /// half of it away.
    pub(crate) async fn smelt_target(&mut self, session: SessionId, ore: Serial, picked: Picked) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if self.world.dead(own).is_some() {
            return;
        }
        if !self.carries(own, ore) || !self.world.item_graphic(ore).is_ok_and(is_ore) {
            self.tell(session, ORE_TOO_FAR).await;
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let Some((facet, pos)) = self.forge_at(me.facet, picked) else {
            return;
        };
        if facet != me.facet
            || me.pos.x.abs_diff(pos.x) > FORGE_REACH
            || me.pos.y.abs_diff(pos.y) > FORGE_REACH
        {
            self.tell(session, FORGE_TOO_FAR).await;
            return;
        }
        let (Ok(graphic), Ok(pile)) = (self.world.item_graphic(ore), self.world.item_stack(ore))
        else {
            return;
        };
        let amount = pile.amount.max(1);
        let Some((used, ingots)) = smelt_yield(graphic, amount) else {
            self.tell(session, NOT_ENOUGH).await;
            return;
        };
        let Some(pack) = self.worn_backpack(own) else {
            return;
        };
        let (ingot_type, ingot_hue, difficulty) = smelt_output(pile.item_type.as_deref());
        let success = self.use_skill(own, SMELTING, difficulty).await;
        let made = if success {
            if !self.ensure_builtin_type(ingot_type) {
                warn!(ingot_type, "the ingot type could not be defined");
                return;
            }
            let joins = self.stack_to_join_hue(pack, ingot_type, INGOT_GRAPHIC, ingot_hue, ingots);
            let spot = Serial::new(own.raw() ^ (self.tick as u32));
            let at = containers::gump_of(containers::BACKPACK)
                .map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(spot));
            Some(ItemMade {
                item_type: ingot_type.to_string(),
                amount: ingots,
                into: pack,
                joins,
                at,
            })
        } else {
            None
        };
        let lose = if success { used } else { burned(amount) };
        let container = self.world.contained_item(ore).ok().map(|c| c.container);
        let smelted = match self.apply_command(GameCommand::Craft {
            mobile: own,
            used: vec![UnitsTaken {
                pile: ore,
                amount: lose,
            }],
            made,
        }) {
            Ok(smelted) => smelted,
            Err(err) => {
                warn!(%own, ?err, "a smelt failed to apply");
                return;
            }
        };
        if let Some(container) = container {
            self.show_units_used(&[(ore, container)]).await;
        }
        if let Some(stack) = smelted {
            self.show_in_container(pack, stack).await;
        }
        self.send_status(session, own, own).await;
        self.tell(session, if success { SMELTED } else { BURNED })
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_ore_gives_two_ingots_and_small_ore_one_for_two() {
        assert_eq!(smelt_yield(0x19B9, 5), Some((5, 10)));
        assert_eq!(smelt_yield(0x19BA, 5), Some((5, 5)));
        assert_eq!(smelt_yield(0x19B7, 5), Some((4, 2)));
        assert_eq!(smelt_yield(0x19B7, 1), None);
        let max = uo_ecsr::MAX_STACK;
        assert_eq!(smelt_yield(0x19B9, max), Some((max / 2, max - max % 2)));
    }

    #[test]
    fn a_failure_burns_half_the_pile_and_a_lone_ore() {
        assert_eq!(burned(10), 5);
        assert_eq!(burned(7), 4);
        assert_eq!(burned(1), 1);
    }

    #[test]
    fn forges_and_ore_go_by_graphic() {
        assert!(is_forge(0x0FB1) && is_forge(0x197A) && is_forge(0x19A9));
        assert!(!is_forge(0x0FAF));
        assert!(is_ore(0x19B9) && !is_ore(0x1BF2));
    }
}
