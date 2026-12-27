//! Stacks (RFC-0025 §1): which items stack, and which stack a drop joins.
//!
//! Whether a graphic stacks is the client's own tile data (the `Generic` flag that ClassicUO and
//! ModernUO read as stackable). Without tile data the shard knows only gold coins. The decision
//! is made here, before the command: `LiftItem` carries the units lifted and `DropItem` names
//! the stack it joins, so a replay never asks the tile data again (RFC-0008).

use uo_ecsr::{DropTarget, ItemRoot, ItemStack, MAX_STACK, MobileSnapshot};
use uo_types::{Layer, Serial};

use crate::state::ShardState;

/// The three gold coin graphics a client draws for one, a few and many coins.
const GOLD_COINS: [u16; 3] = [0x0EED, 0x0EEE, 0x0EEF];

/// `(x, y)` of a `0x08` drop that names no spot: the item was dropped on a container's icon (a
/// backpack on the paperdoll, a closed bag), not inside its open gump.
const NO_SPOT: (u16, u16) = (0xFFFF, 0xFFFF);

impl ShardState {
    /// Whether items with `graphic` stack.
    pub(crate) fn stackable(&self, graphic: u16) -> bool {
        match self.config.terrain.as_deref() {
            Some(data) => data
                .tiledata()
                .static_tile(graphic)
                .is_some_and(|tile| tile.flags.stackable()),
            None => GOLD_COINS.contains(&graphic),
        }
    }

    /// Whether the held stack `held` may join the item `stack`: an instance of the same item
    /// type with the same hue, not on a cursor, and at most [`MAX_STACK`] units together.
    fn joins(&self, held: &ItemStack, stack: Serial) -> bool {
        let Ok(other) = self.world.item_stack(stack) else {
            return false;
        };
        held.item_type.is_some()
            && held.item_type == other.item_type
            && held.hue == other.hue
            && !matches!(self.world.item_root(stack), Ok(ItemRoot::Held { .. }))
            && u32::from(held.amount) + u32::from(other.amount) <= u32::from(MAX_STACK)
    }

    /// The stack a `0x08` drop of the held `item` on `target` at `(x, y)` joins, if any: the
    /// item it was dropped on, when that is a matching stack in reach; or, dropped on the
    /// player (its backpack) or on a container's icon, the first matching stack inside, as
    /// ModernUO's `Container.TryDropItem`. A drop at a spot inside an open gump never merges.
    pub(crate) fn stack_drop_target(
        &self,
        actor: &MobileSnapshot,
        item: Serial,
        target: Serial,
        (x, y): (u16, u16),
    ) -> Option<DropTarget> {
        let held = self.world.item_stack(item).ok()?;
        if !self.stackable(held.graphic) {
            return None;
        }
        if target.is_item()
            && target != item
            && self.reach(actor, target).is_ok()
            && self.joins(&held, target)
        {
            return Some(DropTarget::Stack { stack: target });
        }
        let container = if target == actor.serial {
            self.world
                .worn_items(actor.serial)
                .ok()?
                .into_iter()
                .find(|worn| worn.layer == Layer::Backpack)?
                .serial
        } else if (x, y) == NO_SPOT && self.reachable_container(actor.serial, target).is_some() {
            target
        } else {
            return None;
        };
        let stack = self
            .world
            .items_in_container(container)
            .ok()?
            .into_iter()
            .find(|&other| other != item && self.joins(&held, other))?;
        Some(DropTarget::Stack { stack })
    }
}
