//! Exchanges: vendors, crafting, gathering and secure trades.

use super::*;

impl EcsrWorld {
    /// `player` trades with a vendor (RFC-0026 §4, §6): the `taken` units leave its stacks (a
    /// stack taken whole is gone) and each of `given` becomes a new stack in `into`. A player
    /// gives gold and gets given; a seller gives given and gets gold. Every stack taken and
    /// `into` must be worn by the player or inside what it wears, bank box included. Nothing
    /// changes unless all of it can be done. Returns the new stacks.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost player, [`EcsrError::NotCarried`] for a stack or
    /// container it does not carry, [`EcsrError::TooFewUnits`] for a stack asked more than it
    /// holds (or taken twice), [`EcsrError::ZeroAmount`] for nothing taken or given,
    /// [`EcsrError::NotAnItemType`] for a new stack no item type names, and the lookup errors.
    pub fn vendor_exchange(
        &mut self,
        player: Serial,
        vendor: Serial,
        taken: &[UnitsTaken],
        into: Serial,
        given: &[NewStack],
    ) -> Result<Vec<Serial>, EcsrError> {
        self.require_mobile(player)?;
        self.require_mobile(vendor)?;
        if self.dead(player).is_some() {
            return Err(EcsrError::Dead(player));
        }
        let carried = |world: &Self, item: Serial| match world.item_root(item)? {
            ItemRoot::Worn { mobile, .. } if mobile == player => Ok(()),
            _ => Err(EcsrError::NotCarried {
                mobile: player,
                item,
            }),
        };
        carried(self, into)?;
        for (i, taking) in taken.iter().enumerate() {
            carried(self, taking.pile)?;
            let owed: u32 = taken[..=i]
                .iter()
                .filter(|p| p.pile == taking.pile)
                .map(|p| u32::from(p.amount))
                .sum();
            if taking.amount == 0 {
                return Err(EcsrError::ZeroAmount);
            }
            if owed > u32::from(self.item_stack(taking.pile)?.amount) {
                return Err(EcsrError::TooFewUnits {
                    item: taking.pile,
                    amount: taking.amount,
                });
            }
        }
        for stack in given {
            if !self.is_spawnable_item(&stack.item_type) {
                return Err(EcsrError::NotAnItemType(stack.item_type.clone()));
            }
            if stack.amount == 0 {
                return Err(EcsrError::ZeroAmount);
            }
        }
        for taking in taken {
            let id = self.require_item(taking.pile)?;
            let left = self.item_stack(taking.pile)?.amount - taking.amount;
            if left == 0 {
                self.despawn(taking.pile)?;
            } else {
                self.set_amount(taking.pile, id, left);
            }
        }
        given
            .iter()
            .map(|stack| self.spawn_item_in(&stack.item_type, into, stack.at, stack.amount, None))
            .collect()
    }

    /// Checks that `owner` carries every pile of `taken` and that each holds the units taken
    /// from it, counting a pile named twice once for both.
    pub(super) fn check_units(
        &self,
        owner: Serial,
        taken: &[(Serial, u16)],
    ) -> Result<(), EcsrError> {
        for (i, &(pile, amount)) in taken.iter().enumerate() {
            match self.item_root(pile)? {
                ItemRoot::Worn { mobile, .. } if mobile == owner => {}
                _ => {
                    return Err(EcsrError::NotCarried {
                        mobile: owner,
                        item: pile,
                    });
                }
            }
            if amount == 0 {
                return Err(EcsrError::ZeroAmount);
            }
            let owed: u32 = taken[..=i]
                .iter()
                .filter(|(p, _)| *p == pile)
                .map(|(_, n)| u32::from(*n))
                .sum();
            if owed > u32::from(self.item_stack(pile)?.amount) {
                return Err(EcsrError::TooFewUnits { item: pile, amount });
            }
        }
        Ok(())
    }

    /// Takes the units [`Self::check_units`] checked; a pile taken whole is gone.
    pub(super) fn take_units(&mut self, taken: &[(Serial, u16)]) -> Result<(), EcsrError> {
        for &(pile, amount) in taken {
            let id = self.require_item(pile)?;
            let left = self.item_stack(pile)?.amount - amount;
            if left == 0 {
                self.despawn(pile)?;
            } else {
                self.set_amount(pile, id, left);
            }
        }
        Ok(())
    }

    /// `mobile` crafts (RFC-0028 §3): `used` units leave its piles (a pile used up whole is
    /// gone) and `made`, when given, goes into a container it carries: joining the stack it
    /// names, as [`Self::gather`] does, or as a new stack. Every pile, the container and the
    /// stack must be worn by the crafter or inside what it wears. Nothing changes unless all
    /// of it can be done. Returns the stack made or joined.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost, [`EcsrError::NotCarried`] for a pile, container or
    /// stack it does not carry, [`EcsrError::TooFewUnits`] for a pile used past what it holds,
    /// [`EcsrError::ZeroAmount`] for an empty use, [`EcsrError::NotAnItemType`] for an item
    /// no type names, [`EcsrError::NotStackable`] for a stack the units cannot join (or one
    /// that is also used), and the lookup errors.
    pub fn craft(
        &mut self,
        mobile: Serial,
        used: &[UnitsTaken],
        made: Option<&ItemMade>,
    ) -> Result<Option<Serial>, EcsrError> {
        self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let taken: Vec<(Serial, u16)> = used.iter().map(|u| (u.pile, u.amount)).collect();
        self.check_units(mobile, &taken)?;
        let joined = made
            .map(|made| {
                self.check_units_made(mobile, &made.item_type, made.amount, made.into, made.joins)
                    .map(|total| made.joins.zip(total))
            })
            .transpose()?;
        if let (Some(made), Some(Some((stack, _)))) = (made, joined) {
            // A stack that is also used up would be gone before the units join it.
            if taken.iter().any(|&(pile, _)| pile == stack) {
                return Err(EcsrError::NotStackable {
                    item: made.into,
                    stack,
                });
            }
        }
        self.take_units(&taken)?;
        made.zip(joined)
            .map(|(made, joined)| {
                self.put_units_made(&made.item_type, made.amount, made.into, joined, made.at)
            })
            .transpose()
    }

    /// `mobile` gathers `amount` units of `item_type` into `into`, a container it carries
    /// (gathering, RFC-0028 §2): they join `joins`, a stack of the same type and hue directly
    /// inside a container the mobile carries, when one is given; otherwise they make a new
    /// stack at `at` in `into`. The shard picked the stack and the spot, so a replay neither
    /// looks nor rolls. Returns the stack the units are in.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost, [`EcsrError::NotCarried`] for a container or stack it
    /// does not carry, [`EcsrError::ZeroAmount`], [`EcsrError::NotAnItemType`] for a type that
    /// names no item type, [`EcsrError::NotStackable`] for a stack of another type or hue or
    /// one that would grow past [`MAX_STACK`], and the lookup errors, all before anything
    /// changes.
    pub fn gather(
        &mut self,
        mobile: Serial,
        item_type: &str,
        amount: u16,
        into: Serial,
        joins: Option<Serial>,
        at: Point3D,
    ) -> Result<Serial, EcsrError> {
        self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let total = self.check_units_made(mobile, item_type, amount, into, joins)?;
        self.put_units_made(item_type, amount, into, joins.zip(total), at)
    }

    /// Checks that `amount` units of `item_type` can go into `into`, a container `mobile`
    /// carries, joining `joins` when given: a carried stack of the same type and plain hue,
    /// directly in a container, with room. Returns the stack's new amount when it joins one.
    pub(super) fn check_units_made(
        &self,
        mobile: Serial,
        item_type: &str,
        amount: u16,
        into: Serial,
        joins: Option<Serial>,
    ) -> Result<Option<u16>, EcsrError> {
        if amount == 0 {
            return Err(EcsrError::ZeroAmount);
        }
        if !self.is_spawnable_item(item_type) {
            return Err(EcsrError::NotAnItemType(item_type.to_string()));
        }
        let carried = |world: &Self, item: Serial| match world.item_root(item)? {
            ItemRoot::Worn { mobile: wearer, .. } if wearer == mobile => Ok(()),
            _ => Err(EcsrError::NotCarried { mobile, item }),
        };
        carried(self, into)?;
        let Some(stack) = joins else {
            return Ok(None);
        };
        carried(self, stack)?;
        let mismatch = EcsrError::NotStackable { item: into, stack };
        let pile = self.item_stack(stack)?;
        let type_hue = self.prefabs.get(item_type).map_or(0, |&id| {
            self.world
                .entity_from_id(id)
                .try_get::<&Hue>(|h| h.0)
                .unwrap_or(0)
        });
        if pile.item_type.as_deref() != Some(item_type)
            || pile.hue != type_hue
            || self.contained_item(stack).is_err()
        {
            return Err(mismatch);
        }
        let total = u32::from(pile.amount) + u32::from(amount);
        u16::try_from(total)
            .ok()
            .filter(|&total| total <= MAX_STACK)
            .map(Some)
            .ok_or(mismatch)
    }

    /// Puts what [`Self::check_units_made`] checked: the stack and its new amount, or a new
    /// stack at `at`. Returns the stack.
    pub(super) fn put_units_made(
        &mut self,
        item_type: &str,
        amount: u16,
        into: Serial,
        joined: Option<(Serial, u16)>,
        at: Point3D,
    ) -> Result<Serial, EcsrError> {
        match joined {
            Some((stack, total)) => {
                let id = self.require_item(stack)?;
                let whole = self
                    .world
                    .entity_from_id(id)
                    .try_get::<&MaterialProps>(MaterialState::for_props);
                self.mix_into_pile(stack, id, amount, whole);
                self.set_amount(stack, id, total);
                Ok(stack)
            }
            None => self.spawn_item_in(item_type, into, at, amount, None),
        }
    }

    /// Completes a secure trade (RFC-0030 §1): every item `first` gives goes into `second`'s
    /// pack and every item `second` gives goes into `first`'s, each keeping its spot. Both
    /// players must be alive, each pack worn by its player, and each item given carried by its
    /// giver and given once. Nothing changes unless all of it can be done.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost, [`EcsrError::NotCarried`] for a pack or an item its
    /// side does not carry (or an item given twice), and the lookup errors.
    pub fn trade(&mut self, first: &TradeSide, second: &TradeSide) -> Result<(), EcsrError> {
        let mut given = BTreeSet::new();
        for side in [first, second] {
            self.require_mobile(side.mobile)?;
            if self.dead(side.mobile).is_some() {
                return Err(EcsrError::Dead(side.mobile));
            }
            for (i, &item) in std::iter::once(&side.pack).chain(&side.gives).enumerate() {
                let carried = matches!(
                    self.item_root(item)?,
                    ItemRoot::Worn { mobile, .. } if mobile == side.mobile
                );
                let a_pack = item == first.pack || item == second.pack;
                if !carried || (i > 0 && (a_pack || !given.insert(item))) {
                    return Err(EcsrError::NotCarried {
                        mobile: side.mobile,
                        item,
                    });
                }
            }
        }
        for (giver, taker) in [(first, second), (second, first)] {
            for &item in &giver.gives {
                let spot = self.contained_item(item).ok().and_then(|held| held.pos);
                self.put_in_container_at(item, taker.pack, spot)?;
            }
        }
        Ok(())
    }
}
