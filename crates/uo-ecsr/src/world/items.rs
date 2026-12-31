//! Items (RFC-0021): spawning them, where they are (ground, container, worn), stacks and
//! amounts.

use super::*;
use crate::components::Litter;

impl EcsrWorld {
    /// Spawns an Item inheriting from an optional `IsA` prefab (e.g., `"IronLongsword"`).
    pub fn spawn_item(
        &mut self,
        name: impl Into<String>,
        prefab_name: Option<&str>,
        graphic_override: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, prefab_name);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        if let Some(gfx) = graphic_override {
            self.set_component(serial, id, SnapshotComponent::Body(Body(gfx)));
        }
        self.init_material_state_if_applicable(serial, id);
        Ok(serial)
    }

    /// Spawns an instance of item type `prefab` lying on the ground at `pos` (RFC-0021). The
    /// item owns only what differs from its type: its place, an `Amount` above 1, and a `hue`
    /// other than the type's.
    ///
    /// # Errors
    /// [`EcsrError::UnknownPrefab`], [`EcsrError::NotAnItemType`], [`EcsrError::ZeroAmount`]
    /// or [`EcsrError::OutOfFacet`], all before anything changes.
    pub fn spawn_ground_item(
        &mut self,
        prefab: &str,
        facet: Facet,
        pos: Point3D,
        amount: u16,
        hue: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let &prefab_id = self
            .prefabs
            .get(prefab)
            .ok_or_else(|| EcsrError::UnknownPrefab(prefab.to_string()))?;
        if !self.is_spawnable_item(prefab) {
            return Err(EcsrError::NotAnItemType(prefab.to_string()));
        }
        if amount == 0 {
            return Err(EcsrError::ZeroAmount);
        }
        let facet_id = self.facet_entity(facet, pos)?;
        let type_hue = self
            .world
            .entity_from_id(prefab_id)
            .try_get::<&Hue>(|h| h.0)
            .unwrap_or(0);
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(prefab));
        if amount != 1 {
            self.set_component(serial, id, SnapshotComponent::Amount(Amount(amount)));
        }
        if let Some(hue) = hue.filter(|&hue| hue != type_hue) {
            self.set_component(serial, id, SnapshotComponent::Hue(Hue(hue)));
        }
        self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        self.relate(serial, id, RelationKind::InFacet, facet_id);
        self.init_material_state_if_applicable(serial, id);
        Ok(serial)
    }

    /// Spawns an instance of item type `prefab` inside `container`, at `pos` in its gump
    /// (loot, RFC-0023 §8). Like [`Self::spawn_ground_item`], the item owns only what differs
    /// from its type: its spot, an `Amount` above 1, and a `hue` other than the type's.
    ///
    /// # Errors
    /// [`EcsrError::UnknownPrefab`], [`EcsrError::NotAnItemType`], [`EcsrError::ZeroAmount`],
    /// or [`EcsrError::NotAnItem`] when `container` is not an item, all before anything
    /// changes.
    pub fn spawn_item_in(
        &mut self,
        prefab: &str,
        container: Serial,
        pos: Point3D,
        amount: u16,
        hue: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let &prefab_id = self
            .prefabs
            .get(prefab)
            .ok_or_else(|| EcsrError::UnknownPrefab(prefab.to_string()))?;
        if !self.is_spawnable_item(prefab) {
            return Err(EcsrError::NotAnItemType(prefab.to_string()));
        }
        if amount == 0 {
            return Err(EcsrError::ZeroAmount);
        }
        let container_id = self.require_item(container)?;
        let type_hue = self
            .world
            .entity_from_id(prefab_id)
            .try_get::<&Hue>(|h| h.0)
            .unwrap_or(0);
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(prefab));
        if amount != 1 {
            self.set_component(serial, id, SnapshotComponent::Amount(Amount(amount)));
        }
        if let Some(hue) = hue.filter(|&hue| hue != type_hue) {
            self.set_component(serial, id, SnapshotComponent::Hue(Hue(hue)));
        }
        self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        self.relate(serial, id, RelationKind::ContainedIn, container_id);
        self.init_material_state_if_applicable(serial, id);
        Ok(serial)
    }

    /// `item` as a stack: its type, look, units and weight, wherever it is.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial.
    pub fn item_stack(&self, item: Serial) -> Result<ItemStack, EcsrError> {
        let view = self.world.entity_from_id(self.require_item(item)?);
        Ok(ItemStack {
            item_type: self.prefab_name_of(view),
            graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
            hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            amount: view.try_get::<&Amount>(|a| a.0).unwrap_or(1),
            weight: view.try_get::<&Weight>(|w| w.0).unwrap_or(0),
        })
    }

    /// What a client needs to draw `item` lying on the ground.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial, and [`EcsrError::NotOnGround`]
    /// for an item in a container, worn, held or not placed.
    pub fn ground_item(&self, item: Serial) -> Result<GroundItemSnapshot, EcsrError> {
        let id = self.require_item(item)?;
        if !self.grid.contains(item) {
            return Err(EcsrError::NotOnGround(item));
        }
        let view = self.world.entity_from_id(id);
        let pos = view
            .try_get::<&Position>(|p| p.0)
            .ok_or(EcsrError::NotOnGround(item))?;
        let facet = self
            .facet_of_entity(id)
            .ok_or(EcsrError::NotOnGround(item))?;
        Ok(GroundItemSnapshot {
            serial: item,
            item_type: self.prefab_name_of(view),
            name: view.try_get::<&Name>(|n| n.0.clone()).unwrap_or_default(),
            graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
            hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            amount: view.try_get::<&Amount>(|a| a.0).unwrap_or(1),
            facet,
            pos,
        })
    }

    /// Despawns an entity and removes its `Serial` from the bi-directional index.
    ///
    /// A mobile holding an item first has the drag rolled back, so nothing is lost.
    pub fn despawn(&mut self, serial: Serial) -> Result<(), EcsrError> {
        self.lookup_id(serial)?;
        self.end_holds_of(serial);
        if self.held_item(serial).is_some() {
            self.rollback_held_item(serial)?;
        }
        self.despawn_entity(serial)?;
        self.record(Fact::Despawn { serial });
        Ok(())
    }

    /// Places `item` inside `container` using the `(ContainedIn, container)` relationship,
    /// rejecting cycles (`A in A` or `A in B in A`).
    pub fn put_in_container(&mut self, item: Serial, container: Serial) -> Result<(), EcsrError> {
        self.put_in_container_at(item, container, None)
    }

    /// Places `item` inside `container` like [`Self::put_in_container`], at `pos` in the
    /// container's gump when given. A contained item keeps that spot as its `Position`, which
    /// means gump pixels there (it has no `InFacet`, so the grid never reads it as a tile).
    pub fn put_in_container_at(
        &mut self,
        item: Serial,
        container: Serial,
        pos: Option<Point3D>,
    ) -> Result<(), EcsrError> {
        let item_id = self.lookup_id(item)?;
        let container_id = self.lookup_id(container)?;

        if item_id == container_id || self.is_ancestor_container(item_id, container_id) {
            return Err(EcsrError::ContainmentCycle { item, container });
        }

        self.detach(item, item_id);
        self.relate(item, item_id, RelationKind::ContainedIn, container_id);
        if let Some(pos) = pos {
            self.set_component(item, item_id, SnapshotComponent::Position(Position(pos)));
        }
        Ok(())
    }

    /// Equips `item` onto `mobile` at `layer` using `(EquippedBy, mobile)` + `EquipSlot(layer)`.
    pub fn equip_item(
        &mut self,
        item: Serial,
        mobile: Serial,
        layer: Layer,
    ) -> Result<(), EcsrError> {
        let item_id = self.lookup_id(item)?;
        let mobile_id = self.lookup_id(mobile)?;

        self.detach(item, item_id);
        self.relate(item, item_id, RelationKind::EquippedBy, mobile_id);
        self.set_component(
            item,
            item_id,
            SnapshotComponent::EquipSlot(EquipSlot(layer)),
        );
        Ok(())
    }

    /// The items directly `(ContainedIn, container)`, sorted by serial (never storage order,
    /// which a restore or a replay can change).
    pub fn items_in_container(&self, container: Serial) -> Result<Vec<Serial>, EcsrError> {
        let container_id = self.lookup_id(container)?;
        let mut results = Vec::new();
        self.queries
            .contained_in
            .each(&self.world, container_id, |s| results.push(s.0));
        results.sort_unstable();
        Ok(results)
    }

    /// The `(item, layer)` pairs `(EquippedBy, mobile)`, sorted by serial (never storage order,
    /// which a restore or a replay can change).
    pub fn equipped_items(&self, mobile: Serial) -> Result<Vec<(Serial, Layer)>, EcsrError> {
        let mobile_id = self.lookup_id(mobile)?;
        let mut results = Vec::new();
        self.queries
            .equipped_by
            .each(&self.world, mobile_id, |(s, slot)| {
                results.push((s.0, slot.0))
            });
        results.sort_unstable_by_key(|&(serial, _)| serial);
        Ok(results)
    }

    /// The items `corpse` still wears (RFC-0023 §6), each with its layer, in serial order: what
    /// its mobile wore when it died and nobody has taken since. They lie in the corpse with the
    /// `EquipSlot` they were worn at; lifting one takes the slot away.
    ///
    /// # Errors
    /// An error if `corpse` is not an entity.
    pub fn corpse_clothing(&self, corpse: Serial) -> Result<Vec<(Serial, Layer)>, EcsrError> {
        let corpse_id = self.lookup_id(corpse)?;
        let mut results = Vec::new();
        self.queries
            .slots_contained_in
            .each(&self.world, corpse_id, |(s, slot)| {
                results.push((s.0, slot.0))
            });
        results.sort_unstable_by_key(|&(serial, _)| serial);
        Ok(results)
    }

    /// What a client needs to draw `item` inside its container.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial, and
    /// [`EcsrError::NotInContainer`] for an item no container holds.
    pub fn contained_item(&self, item: Serial) -> Result<ContainedItemSnapshot, EcsrError> {
        let id = self.require_item(item)?;
        let view = self.world.entity_from_id(id);
        let container = view
            .target(ContainedIn::id(), 0)
            .and_then(|container| self.serial_of(container.id()))
            .ok_or(EcsrError::NotInContainer(item))?;
        Ok(ContainedItemSnapshot {
            serial: item,
            container,
            graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
            hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            amount: view.try_get::<&Amount>(|a| a.0).unwrap_or(1),
            pos: view.try_get::<&Position>(|p| p.0),
        })
    }

    /// Where the chain of containers holding `item` ends: on the ground, on a wearer (a
    /// backpack) or on a cursor. An item no container holds is its own root.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial.
    pub fn item_root(&self, item: Serial) -> Result<ItemRoot, EcsrError> {
        let mut id = self.require_item(item)?;
        let mut outermost = item;
        for _ in 0..MAX_CONTAINER_DEPTH {
            let view = self.world.entity_from_id(id);
            if let Some(container) = view.target(ContainedIn::id(), 0) {
                id = container.id();
                outermost = self.serial_of(id).ok_or(EcsrError::NotAnItem(item))?;
                continue;
            }
            if let Some(mobile) = view
                .target(EquippedBy::id(), 0)
                .and_then(|wearer| self.serial_of(wearer.id()))
            {
                return Ok(ItemRoot::Worn {
                    item: outermost,
                    mobile,
                });
            }
            if let Some(mobile) = view
                .target(HeldBy::id(), 0)
                .and_then(|holder| self.serial_of(holder.id()))
            {
                return Ok(ItemRoot::Held { mobile });
            }
            return Ok(
                match (self.facet_of_entity(id), view.try_get::<&Position>(|p| p.0)) {
                    (Some(facet), Some(pos)) => ItemRoot::Ground {
                        item: outermost,
                        facet,
                        pos,
                    },
                    _ => ItemRoot::Nowhere,
                },
            );
        }
        Ok(ItemRoot::Nowhere)
    }

    /// What `mobile` wears, sorted by layer then serial.
    pub fn worn_items(&self, mobile: Serial) -> Result<Vec<WornItem>, EcsrError> {
        let mut worn = Vec::new();
        for (serial, layer) in self.equipped_items(mobile)? {
            let view = self.world.entity_from_id(self.lookup_id(serial)?);
            worn.push(WornItem {
                serial,
                layer,
                graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
                hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            });
        }
        worn.sort_by_key(|w| (w.layer.to_wire(), w.serial));
        Ok(worn)
    }

    /// The graphic an item is drawn with, wherever it is (ground, container, worn or held).
    ///
    /// # Errors
    ///
    /// Returns an error if `item` is not an item in this world.
    pub fn item_graphic(&self, item: Serial) -> Result<u16, EcsrError> {
        let id = self.require_item(item)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&Body>(|b| b.0)
            .unwrap_or(0))
    }

    /// Despawns `item` and, first, everything inside it, in serial order.
    pub(super) fn despawn_with_contents(&mut self, item: Serial) -> Result<(), EcsrError> {
        for inner in self.items_in_container(item)? {
            self.despawn_with_contents(inner)?;
        }
        self.despawn(item)
    }

    /// Whether an entity with `serial` is alive in this world.
    #[must_use]
    pub fn contains(&self, serial: Serial) -> bool {
        self.by_serial.contains_key(&serial)
    }

    /// Queries all ground items in `facet` within Chebyshev `range` tiles of `center`.
    #[must_use]
    pub fn items_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.grid.items_in_range(facet, center, range)
    }

    /// Units in `item`'s stack: its own `Amount`, else 1.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial.
    pub fn amount_of(&self, item: Serial) -> Result<u16, EcsrError> {
        let id = self.require_item(item)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&Amount>(|a| a.0)
            .unwrap_or(1))
    }

    /// Uses up one unit of `item` (RFC-0021, a bandage or a potion used): a stack loses one,
    /// and the last unit is despawned. Returns the units left (0 when it is gone).
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial, and [`EcsrError::NotEmpty`]
    /// for an item that holds others (a container is never used up with its contents).
    pub fn consume_item(&mut self, item: Serial) -> Result<u16, EcsrError> {
        let id = self.require_item(item)?;
        if !self.items_in_container(item)?.is_empty() {
            return Err(EcsrError::NotEmpty(item));
        }
        let amount = self.amount_of(item)?;
        if amount <= 1 {
            self.despawn(item)?;
            return Ok(0);
        }
        let left = amount - 1;
        if left == 1 {
            self.remove_component(item, id, ComponentKind::Amount);
        } else {
            self.set_component(item, id, SnapshotComponent::Amount(Amount(left)));
        }
        Ok(left)
    }

    /// Places `item` on the ground at `pos` in `facet`, detaching it from any container,
    /// equipment slot or cursor. What has a time left there keeps it ([`Self::litter_until`]).
    pub fn place_item_on_ground(
        &mut self,
        item: Serial,
        facet: Facet,
        pos: Point3D,
    ) -> Result<(), EcsrError> {
        let item_id = self.require_item(item)?;
        let facet_id = self.facet_entity(facet, pos)?;
        let until_tick = self.litter_until(item);
        self.detach(item, item_id);
        self.set_component(item, item_id, SnapshotComponent::Position(Position(pos)));
        self.relate(item, item_id, RelationKind::InFacet, facet_id);
        if let Some(until_tick) = until_tick {
            self.set_component(
                item,
                item_id,
                SnapshotComponent::Litter(Litter { until_tick }),
            );
        }
        Ok(())
    }

    /// Sets the units of a stack: one unit owns no `Amount` (RFC-0021 §2).
    pub(super) fn set_amount(&mut self, serial: Serial, id: Entity, amount: u16) {
        if amount == 1 {
            self.remove_component(serial, id, ComponentKind::Amount);
        } else {
            self.set_component(serial, id, SnapshotComponent::Amount(Amount(amount)));
        }
    }

    /// Leaves a new item with `units` units of `item`'s type, hue and state where `item` lies (on
    /// the ground or in its container, at its spot), for a partial lift.
    pub(super) fn split_off(
        &mut self,
        item: Serial,
        item_id: Entity,
        origin: LiftOrigin,
        units: u16,
    ) -> Result<Serial, EcsrError> {
        let view = self.world.entity_from_id(item_id);
        let prefab = self
            .prefab_name_of(view)
            .ok_or(EcsrError::NotLiftable(item))?;
        let own_hue = view
            .owns(Hue::id())
            .then(|| view.try_get::<&Hue>(|h| h.0))
            .flatten();
        let pos = view.try_get::<&Position>(|p| p.0);
        let state = view.try_get::<&MaterialState>(|state| *state);
        let place = match origin {
            LiftOrigin::Container { container } => Some(self.lookup_id(container)?),
            LiftOrigin::Ground { .. } => view.target(InFacet::id(), 0).map(|facet| facet.id()),
            LiftOrigin::Equipped { .. } => None,
        }
        .ok_or(EcsrError::NotLiftable(item))?;
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(&prefab));
        self.set_amount(serial, id, units);
        if let Some(hue) = own_hue {
            self.set_component(serial, id, SnapshotComponent::Hue(Hue(hue)));
        }
        if let Some(pos) = pos {
            self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        }
        let relation = if matches!(origin, LiftOrigin::Container { .. }) {
            RelationKind::ContainedIn
        } else {
            RelationKind::InFacet
        };
        self.relate(serial, id, relation, place);
        if let Some(state) = state {
            self.set_component(serial, id, SnapshotComponent::MaterialState(state));
        }
        if let Some(until_tick) = self.litter_until(item) {
            self.set_component(serial, id, SnapshotComponent::Litter(Litter { until_tick }));
        }
        self.init_material_state_if_applicable(serial, id);
        Ok(serial)
    }

    /// Destroys a physical item entity, despawning it from the world and cleaning up all
    /// relationships pointing to or from it (such as `BackedBy`, `IssuedBy`, `ContainedIn`,
    /// `EquippedBy`, `HeldBy`), emitting `Fact::Despawn`.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] or [`EcsrError::NotAnItem`] if `item` is not a live item.
    pub fn destroy_item(&mut self, item: Serial) -> Result<(), EcsrError> {
        self.require_item(item)?;
        self.despawn(item)
    }

    /// Equips `item` onto `wearer` at `layer` on behalf of `mobile`.
    ///
    /// If `mobile` currently holds `item` on its cursor, performs [`Self::drop_item_equip`];
    /// otherwise validates that `mobile` and `wearer` are mobiles, `item` is not held by
    /// anyone else, and `layer` is free on `wearer`, then equips it.
    pub fn equip_item_as(
        &mut self,
        mobile: Serial,
        item: Serial,
        wearer: Serial,
        layer: Layer,
    ) -> Result<(), EcsrError> {
        if self.held_item(mobile) == Some(item) {
            return self.drop_item_equip(mobile, item, wearer, layer);
        }
        self.require_mobile(mobile)?;
        let item_id = self.require_item(item)?;
        self.require_mobile(wearer)?;
        if self
            .world
            .entity_from_id(item_id)
            .has((HeldBy::id(), flecs::Wildcard::id()))
        {
            return Err(EcsrError::ItemAlreadyHeld(item));
        }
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

    pub(super) fn is_ancestor_container(
        &self,
        candidate_ancestor: Entity,
        mut current: Entity,
    ) -> bool {
        let mut hops = 0usize;
        while hops < MAX_CONTAINER_DEPTH {
            let Some(parent) = self
                .world
                .entity_from_id(current)
                .target(ContainedIn::id(), 0)
            else {
                return false;
            };
            if parent.id() == candidate_ancestor {
                return true;
            }
            current = parent.id();
            hops += 1;
        }
        false
    }
}
