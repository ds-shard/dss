//! Dragging (RFC-0021): lifting an item into a player's hand and dropping it on the ground,
//! in a container, on a stack or on the body.

use super::*;
use crate::components::{FIXED_WEIGHT, PortalGate};

/// Whether an item stays where it lies, for hands and throws alike: a terrain mark, a corpse, a
/// portal, whose tile is where the Labyrinth sends back whom it expels (RFC-0033 §2.2), a piece of
/// a barrier, or anything of [`FIXED_WEIGHT`].
pub(super) fn is_fixed(item: EntityView<'_>) -> bool {
    item.has(TerrainMark::id())
        || item.has(PortalGate::id())
        || item.owns(Barrier::id())
        || item.owns(Door::id())
        || item.try_get::<&Weight>(|w| w.0) == Some(FIXED_WEIGHT)
        || (item.owns(Body::id()) && item.try_get::<&Body>(|b| b.0) == Some(CORPSE_GRAPHIC))
}

impl EcsrWorld {
    /// Whether nobody can lift `item` from where it lies, however near: a portal, a corpse, an ore
    /// vein.
    #[must_use]
    pub fn stays_put(&self, item: Serial) -> bool {
        let id = self.by_serial.get(&item);
        id.is_none_or(|&id| is_fixed(self.world.entity_from_id(id)))
    }

    /// The item on `mobile`'s cursor, if any.
    #[must_use]
    pub fn held_item(&self, mobile: Serial) -> Option<Serial> {
        let mobile_id = self.by_serial.get(&mobile).copied()?;
        let mut held = None;
        self.queries.held_by.each(mobile_id, |s| held = Some(s.0));
        held
    }

    /// Where a held item came from, if it is on a cursor.
    pub fn lift_origin(&self, item: Serial) -> Result<Option<LiftOrigin>, EcsrError> {
        let id = self.lookup_id(item)?;
        Ok(self.world.entity_from_id(id).try_get::<&LiftOrigin>(|o| *o))
    }

    /// Lifts `item` onto `mobile`'s cursor (client `0x07`).
    ///
    /// The item leaves the ground, its container or its wearer, gains the exclusive
    /// `(HeldBy, mobile)` pair and remembers its [`LiftOrigin`] so the drag can be rolled back.
    /// Nothing changes when the lift is refused.
    pub fn lift_item(&mut self, mobile: Serial, item: Serial) -> Result<LiftOrigin, EcsrError> {
        self.lift_part(mobile, item, None).map(|(origin, _)| origin)
    }

    /// Lifts `amount` units of the stack `item` (RFC-0025 §1): with fewer units than the stack
    /// holds, `item` keeps its serial and goes on the cursor with `amount` units, and a new item
    /// of the same type and hue with the rest stays where the stack was (as ModernUO's
    /// `LiftItemDupe`, so the client's cursor keeps the serial it asked for). `None`, zero, or
    /// at least the whole stack lifts it all, like [`Self::lift_item`]. A worn item is never
    /// split. Returns where the item came from and the item left behind, if it was split.
    pub fn lift_part(
        &mut self,
        mobile: Serial,
        item: Serial,
        amount: Option<u16>,
    ) -> Result<(LiftOrigin, Option<Serial>), EcsrError> {
        let mobile_id = self.require_mobile(mobile)?;
        let item_id = self.require_item(item)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        if let Some(held) = self.held_item(mobile) {
            return Err(EcsrError::AlreadyHolding { mobile, held });
        }
        let view = self.world.entity_from_id(item_id);
        if is_fixed(view) {
            return Err(EcsrError::NotLiftable(item));
        }
        if view.has((HeldBy::id(), flecs::Wildcard::id())) {
            return Err(EcsrError::ItemAlreadyHeld(item));
        }
        let origin = if let Some(container) = view.target(ContainedIn::id(), 0) {
            LiftOrigin::Container {
                container: self
                    .serial_of(container.id())
                    .ok_or(EcsrError::NotLiftable(item))?,
            }
        } else if let Some(wearer) = view.target(EquippedBy::id(), 0) {
            let layer = view
                .try_get::<&EquipSlot>(|slot| slot.0)
                .ok_or(EcsrError::NotLiftable(item))?;
            LiftOrigin::Equipped {
                mobile: self
                    .serial_of(wearer.id())
                    .ok_or(EcsrError::NotLiftable(item))?,
                layer,
            }
        } else if let Some(pos) = view.try_get::<&Position>(|p| p.0) {
            LiftOrigin::Ground { pos }
        } else {
            return Err(EcsrError::NotLiftable(item));
        };

        let units = view.try_get::<&Amount>(|a| a.0).unwrap_or(1);
        let left = match (amount, origin) {
            (_, LiftOrigin::Equipped { .. }) | (None | Some(0), _) => 0,
            (Some(lifted), _) => units.saturating_sub(lifted),
        };
        let remainder = if left > 0 {
            let remainder = self.split_off(item, item_id, origin, left)?;
            self.set_amount(item, item_id, units - left);
            Some(remainder)
        } else {
            None
        };

        // The ground facet stays on the item through `(InFacet, _)` so a rollback can use it.
        self.unrelate_all(item, item_id, RelationKind::ContainedIn);
        self.unrelate_all(item, item_id, RelationKind::EquippedBy);
        self.remove_component(item, item_id, ComponentKind::EquipSlot);
        self.remove_component(item, item_id, ComponentKind::Position);
        self.relate(item, item_id, RelationKind::HeldBy, mobile_id);
        self.set_component(item, item_id, SnapshotComponent::LiftOrigin(origin));
        Ok((origin, remainder))
    }

    /// Drops the held `item` on the ground (client `0x08` with serial `0xFFFFFFFF` target).
    /// On error the item stays on the cursor; call [`Self::rollback_held_item`] to bounce it.
    pub fn drop_item_on_ground(
        &mut self,
        mobile: Serial,
        item: Serial,
        facet: Facet,
        pos: Point3D,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        self.place_item_on_ground(item, facet, pos)
    }

    /// Drops the held `item` into `container`, at `pos` in its gump when given. Cycles are
    /// refused and the item stays held.
    pub fn drop_item_in_container(
        &mut self,
        mobile: Serial,
        item: Serial,
        container: Serial,
        pos: Option<Point3D>,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        self.put_in_container_at(item, container, pos)
    }

    /// Equips the held `item` on `wearer` at `layer` (client `0x13`). An occupied layer is
    /// refused and the item stays held.
    pub fn drop_item_equip(
        &mut self,
        mobile: Serial,
        item: Serial,
        wearer: Serial,
        layer: Layer,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        self.require_mobile(wearer)?;
        if self
            .equipped_items(wearer)?
            .iter()
            .any(|&(_, taken)| taken == layer)
        {
            return Err(EcsrError::LayerOccupied {
                mobile: wearer,
                layer,
            });
        }
        self.equip_item(item, wearer, layer)
    }

    /// Equips the held `item` on `mobile`'s own `layer` and puts `off`, what it wears that is in
    /// the way, in its backpack: all of it, or nothing when any of it is refused, and then the
    /// item stays held. The caller says what is in the way, for only the shard knows which
    /// weapons take both hands, and whether the backpack bears the weight.
    ///
    /// # Errors
    /// [`EcsrError::NotHolding`] when `item` is not on the cursor, [`EcsrError::NoBackpack`],
    /// [`EcsrError::NotWorn`] for something in `off` that `mobile` does not wear,
    /// [`EcsrError::NotLiftable`] for the backpack itself or what nobody can lift, and
    /// [`EcsrError::LayerOccupied`] when something on `layer` is not in `off`.
    pub fn swap_worn(
        &mut self,
        mobile: Serial,
        item: Serial,
        layer: Layer,
        off: &[Serial],
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        let worn = self.equipped_items(mobile)?;
        let &(pack, _) = worn
            .iter()
            .find(|&&(_, on)| on == Layer::Backpack)
            .ok_or(EcsrError::NoBackpack(mobile))?;
        for &old in off {
            if !worn.iter().any(|&(serial, _)| serial == old) {
                return Err(EcsrError::NotWorn { mobile, item: old });
            }
            if old == pack || self.stays_put(old) {
                return Err(EcsrError::NotLiftable(old));
            }
        }
        if worn
            .iter()
            .any(|&(serial, on)| on == layer && !off.contains(&serial))
        {
            return Err(EcsrError::LayerOccupied { mobile, layer });
        }
        // Nothing past here is refused: a worn backpack is inside nothing, so there is no cycle.
        for &old in off {
            self.put_in_container(old, pack)?;
        }
        self.equip_item(item, mobile, layer)
    }

    /// Drops the held `item` onto the stack `stack` (RFC-0025 §1): the stack takes its units, wear
    /// and all, and the held item is despawned. Both must be instances of the same item type with the same
    /// hue, hold at most [`MAX_STACK`] units together, and `stack` must not be on a cursor.
    /// On error the item stays on the cursor.
    pub fn drop_item_on_stack(
        &mut self,
        mobile: Serial,
        item: Serial,
        stack: Serial,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        let stack_id = self.require_item(stack)?;
        let item_id = self.require_item(item)?;
        let mismatch = EcsrError::NotStackable { item, stack };
        let held = self.world.entity_from_id(item_id);
        let target = self.world.entity_from_id(stack_id);
        if item == stack || target.has((HeldBy::id(), flecs::Wildcard::id())) {
            return Err(mismatch);
        }
        let item_type = self.prefab_name_of(held);
        if item_type.is_none() || item_type != self.prefab_name_of(target) {
            return Err(mismatch);
        }
        let hue = |view: EntityView<'_>| view.try_get::<&Hue>(|h| h.0).unwrap_or(0);
        if hue(held) != hue(target) {
            return Err(mismatch);
        }
        let units = |view: EntityView<'_>| u32::from(view.try_get::<&Amount>(|a| a.0).unwrap_or(1));
        let total = units(held) + units(target);
        let total = u16::try_from(total)
            .ok()
            .filter(|&total| total <= MAX_STACK)
            .ok_or(mismatch)?;
        let joining = held.try_get::<&Amount>(|a| a.0).unwrap_or(1);
        self.mix_into_pile(stack, stack_id, joining, self.state_or_whole(item_id));
        self.set_amount(stack, stack_id, total);
        self.despawn(item)
    }

    /// Puts the item on `mobile`'s cursor back where it was lifted from (`0x27` LiftReject,
    /// invalid drop, or disconnect). Returns the item, or `None` when nothing was held.
    ///
    /// If the origin is gone (container deleted, layer taken meanwhile) or on a mobile that is
    /// put away, where nobody could reach it, the item lands at the holder's feet instead, so a
    /// rollback never loses or duplicates an item.
    pub fn rollback_held_item(&mut self, mobile: Serial) -> Result<Option<Serial>, EcsrError> {
        let mobile_id = self.require_mobile(mobile)?;
        let Some(item) = self.held_item(mobile) else {
            return Ok(None);
        };
        let item_id = self.lookup_id(item)?;
        let origin = self
            .world
            .entity_from_id(item_id)
            .try_get::<&LiftOrigin>(|o| *o);
        let item_facet = self.facet_of_entity(item_id);

        let restored = match origin {
            Some(LiftOrigin::Container { container }) => {
                let root = self.item_root(container);
                !matches!(root, Ok(ItemRoot::Worn { mobile, .. }) if self.put_away(mobile))
                    && self.put_in_container(item, container).is_ok()
            }
            Some(LiftOrigin::Equipped {
                mobile: wearer,
                layer,
            }) => {
                let free = self
                    .equipped_items(wearer)
                    .is_ok_and(|worn| worn.iter().all(|&(_, taken)| taken != layer));
                free && self.equip_item(item, wearer, layer).is_ok()
            }
            Some(LiftOrigin::Ground { pos }) => {
                item_facet.is_some_and(|facet| self.place_item_on_ground(item, facet, pos).is_ok())
            }
            None => false,
        };
        if !restored {
            let holder = self.world.entity_from_id(mobile_id);
            let pos = holder.try_get::<&Position>(|p| p.0).unwrap_or_default();
            let facet = self.facet_of_entity(mobile_id).unwrap_or(Facet::Felucca);
            self.place_item_on_ground(item, facet, pos)?;
        }
        Ok(Some(item))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// Ann with a backpack, a sword and a shield on, and a halberd on her cursor.
    fn armed() -> (EcsrWorld, Serial, [Serial; 4]) {
        let mut w = EcsrWorld::new();
        let at = Point3D::new(50, 50, 0);
        let ann = w
            .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
            .expect("ann");
        let mut made = [("pack", 0x0E75), ("sword", 0x0F5E), ("shield", 0x1B7A)]
            .map(|(name, graphic)| w.spawn_item(name, None, Some(graphic)).expect(name))
            .into_iter();
        let mut wear = |layer| {
            let item = made.next().expect("one each");
            w.equip_item(item, ann, layer).expect("worn");
            item
        };
        let pack = wear(Layer::Backpack);
        let sword = wear(Layer::OneHanded);
        let shield = wear(Layer::TwoHanded);
        let halberd = w
            .spawn_item("halberd", None, Some(0x143E))
            .expect("halberd");
        w.put_in_container(halberd, pack).expect("carried");
        w.lift_item(ann, halberd).expect("lifted");
        (w, ann, [pack, sword, shield, halberd])
    }

    #[test]
    fn what_is_in_the_way_goes_into_the_backpack() {
        let (mut w, ann, [pack, sword, shield, halberd]) = armed();
        w.swap_worn(ann, halberd, Layer::TwoHanded, &[sword, shield])
            .expect("swapped");
        assert_eq!(
            w.equipped_items(ann),
            Ok(vec![(pack, Layer::Backpack), (halberd, Layer::TwoHanded)])
        );
        assert_eq!(w.items_in_container(pack), Ok(vec![sword, shield]));
        assert_eq!(w.held_item(ann), None);
    }

    #[test]
    fn a_refused_swap_moves_nothing() {
        let (mut w, ann, [pack, sword, shield, halberd]) = armed();
        let before = w.snapshot();
        let both = Layer::TwoHanded;
        for (item, layer, off, why) in [
            // What can come off comes first: it must stay on all the same.
            (
                halberd,
                both,
                vec![shield, halberd],
                EcsrError::NotWorn {
                    mobile: ann,
                    item: halberd,
                },
            ),
            (
                halberd,
                both,
                vec![shield, pack],
                EcsrError::NotLiftable(pack),
            ),
            (
                halberd,
                both,
                vec![sword],
                EcsrError::LayerOccupied {
                    mobile: ann,
                    layer: both,
                },
            ),
            (
                sword,
                both,
                vec![shield],
                EcsrError::NotHolding {
                    mobile: ann,
                    item: sword,
                },
            ),
        ] {
            assert_eq!(w.swap_worn(ann, item, layer, &off), Err(why));
            assert_eq!(w.snapshot(), before);
        }

        let stuck = SnapshotComponent::Weight(Weight(FIXED_WEIGHT));
        let id = w.lookup_id(sword).expect("the sword");
        w.set_component(sword, id, stuck);
        let before = w.snapshot();
        let refused = w.swap_worn(ann, halberd, both, &[shield, sword]);
        assert_eq!(refused, Err(EcsrError::NotLiftable(sword)));
        assert_eq!(w.snapshot(), before);

        w.despawn(pack).expect("no backpack");
        let before = w.snapshot();
        let refused = w.swap_worn(ann, halberd, both, &[shield]);
        assert_eq!(refused, Err(EcsrError::NoBackpack(ann)));
        assert_eq!(w.snapshot(), before);
    }
}
