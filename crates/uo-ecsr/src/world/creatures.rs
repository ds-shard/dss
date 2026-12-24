//! Creatures, pets and mounts (RFC-0019, RFC-0032).

use super::*;

impl EcsrWorld {
    /// Makes `mobile` a creature the shard plays, wandering around `creature.home` (RFC-0019).
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_creature(&mut self, mobile: Serial, creature: Creature) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Creature(creature));
        Ok(())
    }

    /// The home and range of `mobile`, if it is a creature.
    #[must_use]
    pub fn creature(&self, mobile: Serial) -> Option<Creature> {
        let id = self.by_serial.get(&mobile).copied()?;
        self.world.entity_from_id(id).try_get::<&Creature>(|c| *c)
    }

    /// The master of the tamed creature `pet`, if it has one (RFC-0032 §1).
    #[must_use]
    pub fn controlled_by(&self, pet: Serial) -> Option<Serial> {
        let id = self.by_serial.get(&pet).copied()?;
        let target = self
            .world
            .entity_from_id(id)
            .target(ControlledBy::id(), 0)?;
        self.serial_of(target.id())
    }

    /// The standing order of the tamed creature `pet` (RFC-0032 §1).
    #[must_use]
    pub fn pet_order(&self, pet: Serial) -> Option<PetOrder> {
        let id = self.by_serial.get(&pet).copied()?;
        let view = self.world.entity_from_id(id);
        if !view.owns(PetOrder::id()) {
            return None;
        }
        view.try_get::<&PetOrder>(|o| *o)
    }

    /// Every tamed creature with its master, sorted by the creature's serial. Its cost follows
    /// the number of pets, not the number of mobiles.
    #[must_use]
    pub fn pets(&self) -> Vec<(Serial, Serial)> {
        let mut pets = Vec::new();
        self.queries
            .pets
            .each_entity(|entity, serial| pets.push((serial.0, entity.id())));
        let mut out: Vec<_> = pets
            .into_iter()
            .filter_map(|(serial, id)| {
                let master = self
                    .world
                    .entity_from_id(id)
                    .target(ControlledBy::id(), 0)?;
                Some((serial, self.serial_of(master.id())?))
            })
            .collect();
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The creatures `master` has tamed, sorted by serial.
    #[must_use]
    pub fn pets_of(&self, master: Serial) -> Vec<Serial> {
        self.pets()
            .into_iter()
            .filter(|(_, m)| *m == master)
            .map(|(pet, _)| pet)
            .collect()
    }

    /// Makes `master` the master of the creature `creature` (RFC-0032 §1): the exclusive
    /// `(ControlledBy, master)` pair, its fight dropped, and an order to follow its master.
    ///
    /// # Errors
    ///
    /// Returns an error if `creature` is not a living creature, if it already has a master, or
    /// if `master` is not a living mobile other than `creature`.
    pub fn tame(&mut self, creature: Serial, master: Serial) -> Result<(), EcsrError> {
        let id = self.require_mobile(creature)?;
        let master_id = self.require_mobile(master)?;
        if self.creature(creature).is_none() {
            return Err(EcsrError::NotACreature(creature));
        }
        if creature == master {
            return Err(EcsrError::SelfTarget(creature));
        }
        if self.dead(creature).is_some() {
            return Err(EcsrError::Dead(creature));
        }
        if self.dead(master).is_some() {
            return Err(EcsrError::Dead(master));
        }
        if self.controlled_by(creature).is_some() {
            return Err(EcsrError::AlreadyControlled(creature));
        }
        self.set_combatant(creature, None)?;
        self.relate(creature, id, RelationKind::ControlledBy, master_id);
        self.set_component(
            creature,
            id,
            SnapshotComponent::PetOrder(PetOrder::Follow(master)),
        );
        Ok(())
    }

    /// Turns the tamed creature `pet` wild again (RFC-0032 §3): its master and order are
    /// dropped, and so are its fight and the name its master gave it (§6).
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a mobile or has no master.
    pub fn release_pet(&mut self, pet: Serial) -> Result<(), EcsrError> {
        let id = self.require_mobile(pet)?;
        if self.controlled_by(pet).is_none() {
            return Err(EcsrError::NotAPet(pet));
        }
        self.require_out(pet)?;
        self.set_combatant(pet, None)?;
        self.unrelate_all(pet, id, RelationKind::ControlledBy);
        self.remove_component(pet, id, ComponentKind::PetOrder);
        let wild = self.world.entity_from_id(id);
        if let Some(name) = wild.try_get::<&WildName>(|wild| wild.0.clone()) {
            self.set_component(pet, id, SnapshotComponent::Name(Name(name)));
            self.remove_component(pet, id, ComponentKind::WildName);
        }
        Ok(())
    }

    /// Gives the tamed creature `pet` a new standing order (RFC-0032 §3). Returns whether it
    /// changed.
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a mobile or has no master.
    pub fn set_pet_order(&mut self, pet: Serial, order: PetOrder) -> Result<bool, EcsrError> {
        let id = self.require_mobile(pet)?;
        if self.controlled_by(pet).is_none() {
            return Err(EcsrError::NotAPet(pet));
        }
        if self.pet_order(pet) == Some(order) {
            return Ok(false);
        }
        self.set_component(pet, id, SnapshotComponent::PetOrder(order));
        Ok(true)
    }

    /// `master` orders its pet `pet` (RFC-0032 §3): the order is stored, an attack order also
    /// sets the pet's combatant, and stop drops its fight.
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a pet of `master`, if either is dead, or if the attack
    /// target is the pet itself, its master, not a living mobile, or knocked out.
    pub fn order_pet(
        &mut self,
        master: Serial,
        pet: Serial,
        order: PetOrder,
    ) -> Result<(), EcsrError> {
        self.require_mobile(master)?;
        self.require_mobile(pet)?;
        if self.controlled_by(pet) != Some(master) {
            return Err(EcsrError::NotTheMaster { pet, master });
        }
        if self.dead(master).is_some() {
            return Err(EcsrError::Dead(master));
        }
        if self.dead(pet).is_some() {
            return Err(EcsrError::Dead(pet));
        }
        self.require_out(pet)?;
        match order {
            PetOrder::Attack(target) => {
                if target == master {
                    return Err(EcsrError::SelfTarget(master));
                }
                if self.dead(target).is_some() {
                    return Err(EcsrError::Dead(target));
                }
                // A pet executes nobody, so there is no fight with the fallen (RFC-0033 §6.1).
                self.require_awake(target)?;
                self.set_combatant(pet, Some(target))?;
            }
            PetOrder::Stop => self.set_combatant(pet, None)?,
            PetOrder::Follow(target) => {
                self.require_mobile(target)?;
            }
            PetOrder::Guard | PetOrder::Stay => {}
        }
        self.set_pet_order(pet, order)?;
        Ok(())
    }

    /// `master` lets its pet `pet` go wild again (RFC-0032 §3).
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a pet of `master`.
    pub fn release_pet_of(&mut self, master: Serial, pet: Serial) -> Result<(), EcsrError> {
        self.require_mobile(master)?;
        self.require_mobile(pet)?;
        if self.controlled_by(pet) != Some(master) {
            return Err(EcsrError::NotTheMaster { pet, master });
        }
        self.release_pet(pet)
    }

    /// Who rides `mount`, if anyone (RFC-0032 §4).
    #[must_use]
    pub fn ridden_by(&self, mount: Serial) -> Option<Serial> {
        let id = self.lookup_id(mount).ok()?;
        let rider = self.world.entity_from_id(id).target(RiddenBy::id(), 0)?;
        self.serial_of(rider.id())
    }

    /// The mount `rider` rides, if any (RFC-0032 §4).
    #[must_use]
    pub fn mount_of(&self, rider: Serial) -> Option<Serial> {
        self.pets_of(rider)
            .into_iter()
            .find(|&pet| self.ridden_by(pet) == Some(rider))
    }

    /// `rider` mounts its pet `mount` (RFC-0032 §4): the exclusive `(RiddenBy, rider)` pair takes
    /// the mount out of the spatial grid and out of any fight, and the rider wears an item on
    /// [`Layer::Mount`] with the mount's name, hue and [`mount_item`] graphic. Returns that item.
    ///
    /// # Errors
    ///
    /// Returns an error if `mount` is not a living pet of the living `rider` that can be
    /// ridden, or if either already rides or is ridden.
    pub fn mount(&mut self, rider: Serial, mount: Serial) -> Result<Serial, EcsrError> {
        self.require_mobile(rider)?;
        let id = self.require_mobile(mount)?;
        if self.controlled_by(mount) != Some(rider) {
            return Err(EcsrError::NotTheMaster {
                pet: mount,
                master: rider,
            });
        }
        for side in [rider, mount] {
            if self.dead(side).is_some() {
                return Err(EcsrError::Dead(side));
            }
        }
        if self.ridden_by(rider).is_some() {
            return Err(EcsrError::AlreadyMounted(mount));
        }
        self.require_out(mount)?;
        if self.mount_of(rider).is_some()
            || self
                .equipped_items(rider)?
                .iter()
                .any(|&(_, layer)| layer == Layer::Mount)
        {
            return Err(EcsrError::AlreadyMounted(rider));
        }
        for side in [rider, mount] {
            if self.grappled_by(side).is_some() {
                return Err(EcsrError::Grappled(side));
            }
        }
        let it = self.mobile_snapshot(mount)?;
        let graphic = mount_item(it.body).ok_or(EcsrError::NotMountable(mount))?;
        for (attacker, defender) in self.combatants() {
            if attacker == mount || defender == mount {
                self.set_combatant(attacker, None)?;
            }
        }
        self.end_holds_of(rider);
        self.end_holds_of(mount);
        let item = self.spawn_worn(rider, it.name, Layer::Mount, graphic, it.hue)?;
        let rider_id = self.lookup_id(rider)?;
        self.relate(mount, id, RelationKind::RiddenBy, rider_id);
        Ok(item)
    }

    /// `rider` gets off its mount (RFC-0032 §4): the mount item goes, the pair is dropped and
    /// the mount stands on the rider's tile, facing its way. Returns the mount.
    ///
    /// # Errors
    ///
    /// Returns an error if `rider` is not a mobile or rides nothing.
    pub fn dismount(&mut self, rider: Serial) -> Result<Serial, EcsrError> {
        let me = self.mobile_snapshot(rider)?;
        let mount = self.mount_of(rider).ok_or(EcsrError::NotRiding(rider))?;
        let id = self.lookup_id(mount)?;
        let worn: Vec<Serial> = self
            .equipped_items(rider)?
            .into_iter()
            .filter(|&(_, layer)| layer == Layer::Mount)
            .map(|(item, _)| item)
            .collect();
        for item in worn {
            self.despawn_with_contents(item)?;
        }
        self.unrelate_all(mount, id, RelationKind::RiddenBy);
        self.set_component(
            mount,
            id,
            SnapshotComponent::Facing(Facing {
                direction: me.direction,
                running: false,
            }),
        );
        self.set_mobile_position(mount, me.facet, me.pos)?;
        Ok(mount)
    }

    /// Despawns the creature `mobile` with everything it wears, contents first, in serial
    /// order (RFC-0027 §7: a guard whose work is done).
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a creature in this world.
    pub fn despawn_creature(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        self.require_mobile(mobile)?;
        if self.creature(mobile).is_none() {
            return Err(EcsrError::NotACreature(mobile));
        }
        self.despawn_with_worn(mobile)
    }

    /// Every creature, sorted by serial.
    #[must_use]
    pub fn creatures(&self) -> Vec<(Serial, Creature)> {
        let mut out = Vec::new();
        self.queries
            .creatures
            .each(|(serial, creature)| out.push((serial.0, *creature)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }
}
