//! Smelting (basic parity front 15, RFC-0028 §4): iron ore into ingots at a forge.
//!
//! Double-clicking ore the player carries asks for a target (`0x6C`, ground allowed). Picking
//! a forge within [`FORGE_REACH`] tiles, a forge item or a forge static, checks Mining from
//! 25 to 75 (ModernUO's iron difficulty of 50, give or take 25). A success turns the whole pile
//! into ingots in the backpack, two for each large ore; a failure burns half the pile away.
//! Either is one logged `EconomyCmd::Craft`: the ore leaves its pile and the ingots, on a
//! success, join a stack of ingots in the backpack or make a new one. Smelting takes no time,
//! as in ModernUO.
//!
//! The rules are ModernUO's (`Ore.cs`); combining two piles of ore is not done yet. Steel, which
//! no ore gives, is made of iron ingots in [`crate::alloys`].

use tracing::warn;
use uo_ecsr::{EconomyCmd, GameCommand, ItemMade, ItemRoot, UnitsTaken};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::{Facet, Point3D, Serial};

use crate::gains::Difficulty;
use crate::items::ItemType;
use crate::metal_tiers::MetalTierSpec;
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
    "Escolha a forja onde fundir o minério, ou outra pilha de minério para juntar a esta.";
/// Cliloc 501976.
const ORE_TOO_FAR: &str = "O minério está longe demais.";
/// What the player hears when the forge is out of reach.
const FORGE_TOO_FAR: &str = "Isso está longe demais.";
/// Cliloc 501987.
const NOT_ENOUGH: &str = "Esta pilha não tem metal suficiente para um lingote.";
/// Cliloc 501988.
const SMELTED: &str = "Você funde o minério, tira as impurezas e guarda o metal na mochila.";
/// Cliloc 501990.
const BURNED: &str = "Você queima as impurezas, mas sobra menos metal que preste.";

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
        return tier_output(crate::metal_tiers::spec_for(tier));
    }
    (INGOT, 0, SMELT_DIFFICULTY)
}

/// The ingot item type, hue and difficulty of making ingots of a metal tier.
pub(crate) fn tier_output(spec: &MetalTierSpec) -> (&'static str, u16, Difficulty) {
    let (min, max) = (spec.min_skill_tenths, spec.max_skill_tenths);
    let max = max.max(min.saturating_add(1));
    (spec.ingot_type, spec.hue, Difficulty::Range { min, max })
}

/// Whether `graphic` is a pile of ingots, of whatever metal.
pub(crate) const fn is_ingot(graphic: u16) -> bool {
    graphic == INGOT_GRAPHIC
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
        if !self.at_forge(session, own, picked).await {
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
        let (ingot_type, hue, difficulty) = smelt_output(pile.item_type.as_deref());
        let success = self.use_skill(own, SMELTING, difficulty).await;
        let lose = if success { used } else { burned(amount) };
        let ore = UnitsTaken {
            pile: ore,
            amount: lose,
        };
        let made = success.then_some((ingot_type, hue, ingots));
        if self.pour(session, own, vec![ore], made).await {
            self.tell(session, if success { SMELTED } else { BURNED })
                .await;
        }
    }

    /// Whether the player picked a forge in its reach. It hears when the forge is too far.
    pub(crate) async fn at_forge(
        &mut self,
        session: SessionId,
        own: Serial,
        picked: Picked,
    ) -> bool {
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return false;
        };
        let Some((facet, pos)) = self.forge_at(me.facet, picked) else {
            return false;
        };
        if facet != me.facet
            || me.pos.x.abs_diff(pos.x) > FORGE_REACH
            || me.pos.y.abs_diff(pos.y) > FORGE_REACH
        {
            self.tell(session, FORGE_TOO_FAR).await;
            return false;
        }
        true
    }

    /// `own` uses up `used` at the forge and puts `made` in its backpack: a type of ingot, its hue
    /// and how many. Both are one logged `Craft`. Returns whether it was done.
    pub(crate) async fn pour(
        &mut self,
        session: SessionId,
        own: Serial,
        used: Vec<UnitsTaken>,
        made: Option<(&str, u16, u16)>,
    ) -> bool {
        let Some(pack) = self.worn_backpack(own) else {
            return false;
        };
        let made = match made {
            Some((ingot_type, _, _)) if !self.ensure_builtin_type(ingot_type) => {
                warn!(ingot_type, "the ingot type could not be defined");
                return false;
            }
            Some((ingot_type, hue, amount)) => {
                let spot = Serial::new(own.raw() ^ (self.tick as u32));
                Some(ItemMade {
                    item_type: ingot_type.to_string(),
                    amount,
                    into: pack,
                    joins: self.stack_to_join_hue(pack, ingot_type, INGOT_GRAPHIC, hue, amount),
                    at: containers::gump_of(containers::BACKPACK)
                        .map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(spot)),
                })
            }
            None => None,
        };
        self.craft_in_place(session, own, used, made).await
    }

    /// `own` uses up `used` and has `made` instead, by one logged `Craft`, and whoever looks into
    /// where they lie sees it. Returns whether it was done.
    pub(crate) async fn craft_in_place(
        &mut self,
        session: SessionId,
        own: Serial,
        used: Vec<UnitsTaken>,
        made: Option<ItemMade>,
    ) -> bool {
        let into = made.as_ref().map(|it| it.into);
        let within = |taken: &UnitsTaken| {
            let inside = self.world.contained_item(taken.pile).ok()?;
            Some((taken.pile, inside.container))
        };
        let piles: Vec<_> = used.iter().filter_map(within).collect();
        let craft = GameCommand::Economy(EconomyCmd::Craft {
            mobile: own,
            used,
            made,
        });
        let stack = match self.apply_command(craft) {
            Ok(stack) => stack,
            Err(err) => {
                warn!(%own, ?err, "a craft failed to apply");
                return false;
            }
        };
        self.show_units_used(&piles).await;
        if let Some((into, stack)) = into.zip(stack) {
            self.show_in_container(into, stack).await;
        }
        self.send_status(session, own, own).await;
        true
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
        assert!(is_ingot(0x1BF2) && !is_ingot(0x19B9));
    }
}
