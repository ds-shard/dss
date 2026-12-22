//! Carried weight and gold (RFC-0025 §2).
//!
//! A mobile carries its body, what it wears but its bank box, everything inside those, and what
//! it holds on the cursor. Every pile weighs its type's weight times its amount, except gold,
//! which weighs a fiftieth of a stone a coin, rounded up per pile (ModernUO's 0.02 a coin), and
//! iron ingots, a tenth of a stone each, rounded up per pile (ModernUO's 0.1). The
//! status bar shows the total and the gold among it; more than the strength allows makes every
//! step cost stamina, and a backpack holds at most [`BACKPACK_MAX_WEIGHT`] stones.

use uo_ecsr::{EcsrWorld, ItemStack};
use uo_types::{Layer, Serial};

use crate::loot::GOLD;
use crate::smelting;

/// What a body weighs on its own, in stones (ModernUO `Mobile.BodyWeight`).
pub(crate) const BODY_WEIGHT: u32 = 14;

/// Stones over the maximum that still walk freely (ModernUO `WeightOverloading`).
const OVERLOAD_ALLOWANCE: u32 = 4;

/// The most a backpack holds, in stones, not counting itself (ModernUO `Backpack.MaxWeight`).
pub(crate) const BACKPACK_MAX_WEIGHT: u32 = 550;

/// How deep [`carried`] looks into containers inside containers.
const MAX_DEPTH: usize = 32;

/// What a mobile carries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Carried {
    /// Stones, the body included.
    pub(crate) weight: u32,
    /// Gold coins among it.
    pub(crate) gold: u32,
}

/// What `mobile` carries: its body, what it wears but its bank box, what that holds, and the
/// item on its cursor. An unknown mobile carries only a body.
pub(crate) fn carried(world: &EcsrWorld, mobile: Serial) -> Carried {
    let mut carried = Carried {
        weight: BODY_WEIGHT,
        gold: 0,
    };
    for (item, layer) in world.equipped_items(mobile).unwrap_or_default() {
        if layer != Layer::Bank {
            add_pile(world, item, &mut carried, 0);
        }
    }
    if let Some(held) = world.held_item(mobile) {
        add_pile(world, held, &mut carried, 0);
    }
    carried
}

/// What `item` weighs with everything inside it.
pub(crate) fn load(world: &EcsrWorld, item: Serial) -> u32 {
    let mut load = Carried::default();
    add_pile(world, item, &mut load, 0);
    load.weight
}

/// The gold coins inside `container`, all the way down (a bank balance).
pub(crate) fn gold_inside(world: &EcsrWorld, container: Serial) -> u32 {
    let mut inside = Carried::default();
    for item in world.items_in_container(container).unwrap_or_default() {
        add_pile(world, item, &mut inside, 1);
    }
    inside.gold
}

/// What the items inside `container` weigh, all the way down, without the container itself.
/// Every gold pile inside `container`, at any depth, with its coins: the piles a purchase
/// pays from, in the order the world lists them.
pub(crate) fn gold_piles(world: &EcsrWorld, container: Serial) -> Vec<(Serial, u16)> {
    let mut piles = Vec::new();
    let mut stack = vec![(container, 0)];
    while let Some((at, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        for item in world.items_in_container(at).unwrap_or_default() {
            if let Ok(pile) = world.item_stack(item)
                && is_gold(&pile)
            {
                piles.push((item, pile.amount.max(1)));
            }
            stack.push((item, depth + 1));
        }
    }
    piles
}

/// The magic stone piles inside `container`, however deep, with their units (RFC-0033 §3.1).
pub(crate) fn stone_piles(world: &EcsrWorld, container: Serial) -> Vec<(Serial, u16)> {
    let mut piles = Vec::new();
    let mut stack = vec![(container, 0)];
    while let Some((at, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        for item in world.items_in_container(at).unwrap_or_default() {
            if world.is_magic_stone(item)
                && let Ok(pile) = world.item_stack(item)
            {
                piles.push((item, pile.amount.max(1)));
            }
            stack.push((item, depth + 1));
        }
    }
    piles.sort_unstable();
    piles
}

pub(crate) fn contents_weight(world: &EcsrWorld, container: Serial) -> u32 {
    let mut inside = Carried::default();
    for item in world.items_in_container(container).unwrap_or_default() {
        add_pile(world, item, &mut inside, 1);
    }
    inside.weight
}

fn add_pile(world: &EcsrWorld, item: Serial, carried: &mut Carried, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    if let Ok(stack) = world.item_stack(item) {
        carried.weight = carried.weight.saturating_add(pile_weight(&stack));
        if is_gold(&stack) {
            carried.gold = carried.gold.saturating_add(u32::from(stack.amount));
        }
    }
    for inner in world.items_in_container(item).unwrap_or_default() {
        add_pile(world, inner, carried, depth + 1);
    }
}

/// What one pile weighs, in stones.
pub(crate) fn pile_weight(stack: &ItemStack) -> u32 {
    let amount = u32::from(stack.amount.max(1));
    if is_gold(stack) {
        (amount * 2).div_ceil(100)
    } else if stack
        .item_type
        .as_deref()
        .is_some_and(|t| t == smelting::INGOT || crate::metal_tiers::tier_for_ingot(t).is_some())
    {
        amount.div_ceil(10)
    } else {
        u32::from(stack.weight) * amount
    }
}

fn is_gold(stack: &ItemStack) -> bool {
    stack.item_type.as_deref() == Some(GOLD)
}

/// The most a mobile with `strength` carries before it is overloaded (ModernUO with Mondain's
/// Legacy: 40 and 3.5 a point).
pub(crate) fn weight_max(strength: u16) -> u32 {
    40 + u32::from(strength) * 7 / 2
}

/// The stamina one step costs a mobile carrying `weight` of `max`, or `None` when it is not
/// overloaded: 5 and one more for every 25 stones past the allowance, twice that running
/// (ModernUO `WeightOverloading.GetStamLoss`, unmounted).
pub(crate) fn overload_loss(weight: u32, max: u32, running: bool) -> Option<u16> {
    let over = weight
        .checked_sub(max + OVERLOAD_ALLOWANCE)
        .filter(|&o| o > 0)?;
    let loss = 5 + over / 25;
    let loss = if running { loss * 2 } else { loss };
    Some(u16::try_from(loss).unwrap_or(u16::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gold_weighs_a_fiftieth_of_a_stone_a_coin_rounded_up() {
        let gold = |amount| ItemStack {
            item_type: Some(GOLD.to_string()),
            graphic: 0x0EED,
            hue: 0,
            amount,
            weight: 0,
        };
        assert_eq!(pile_weight(&gold(1)), 1);
        assert_eq!(pile_weight(&gold(50)), 1);
        assert_eq!(pile_weight(&gold(51)), 2);
        assert_eq!(pile_weight(&gold(1000)), 20);
        let bones = ItemStack {
            item_type: Some("Bone".to_string()),
            graphic: 0x0F7E,
            hue: 0,
            amount: 3,
            weight: 2,
        };
        assert_eq!(pile_weight(&bones), 6);
    }

    #[test]
    fn steps_cost_stamina_only_past_the_allowance() {
        let max = weight_max(45);
        assert_eq!(max, 197);
        assert_eq!(overload_loss(max + 4, max, false), None);
        assert_eq!(overload_loss(max + 5, max, false), Some(5));
        assert_eq!(overload_loss(max + 54, max, false), Some(7));
        assert_eq!(overload_loss(max + 54, max, true), Some(14));
    }
}
