//! Stables and pets' names (RFC-0032 §5 and §6).
//!
//! A pet in a stable keeps its master and carries the exclusive pair `(pet, StabledBy, keeper)`,
//! the one who looks after it. Like a ridden mount it is out of the spatial grid, so nobody sees,
//! fights or orders it, and nothing that walks the land meets it. If its keeper leaves the world
//! Flecs drops the pair, and the pet stands where it was taken in, still its master's.

use super::*;

/// The most letters a pet's name has (ModernUO `NameVerification.ValidatePetName`).
pub const PET_NAME_MAX: usize = 16;

/// Whether a pet can be called `name`: 1 to [`PET_NAME_MAX`] ASCII letters (ModernUO), and not
/// "all", which in an order means every pet.
#[must_use]
pub fn is_pet_name(name: &str) -> bool {
    (1..=PET_NAME_MAX).contains(&name.len())
        && name.bytes().all(|letter| letter.is_ascii_alphabetic())
        && !name.eq_ignore_ascii_case("all")
}

impl EcsrWorld {
    /// Who keeps `pet` in a stable, if anyone (RFC-0032 §5).
    #[must_use]
    pub fn stabled_by(&self, pet: Serial) -> Option<Serial> {
        let id = self.lookup_id(pet).ok()?;
        let keeper = self.world.entity_from_id(id).target(StabledBy::id(), 0)?;
        self.serial_of(keeper.id())
    }

    /// Whether `mobile` is out of everyone's sight and reach though it is in the world: under
    /// its rider or in a stable.
    #[must_use]
    pub fn put_away(&self, mobile: Serial) -> bool {
        self.ridden_by(mobile).is_some() || self.stabled_by(mobile).is_some()
    }

    /// Refuses a pet that is [put away](Self::put_away).
    pub(super) fn require_out(&self, mobile: Serial) -> Result<(), EcsrError> {
        if self.ridden_by(mobile).is_some() {
            return Err(EcsrError::AlreadyMounted(mobile));
        }
        if self.stabled_by(mobile).is_some() {
            return Err(EcsrError::Stabled(mobile));
        }
        Ok(())
    }

    /// The pets of `master` that are with it, ridden or not, and not in a stable: the ones that
    /// count against how many it can lead. Sorted by serial.
    #[must_use]
    pub fn followers_of(&self, master: Serial) -> Vec<Serial> {
        let mut pets = self.pets_of(master);
        pets.retain(|&pet| self.stabled_by(pet).is_none());
        pets
    }

    /// The pets of `master` in a stable, sorted by serial.
    #[must_use]
    pub fn stabled_pets_of(&self, master: Serial) -> Vec<Serial> {
        let mut pets = self.pets_of(master);
        pets.retain(|&pet| self.stabled_by(pet).is_some());
        pets
    }

    /// The living pet `pet` of `master`, on its feet, that is not put away.
    fn require_pet_out(&self, master: Serial, pet: Serial) -> Result<Entity, EcsrError> {
        self.require_standing(master)?;
        let id = self.require_mobile(pet)?;
        if self.controlled_by(pet) != Some(master) {
            return Err(EcsrError::NotTheMaster { pet, master });
        }
        if self.dead(pet).is_some() {
            return Err(EcsrError::Dead(pet));
        }
        self.require_out(pet)?;
        Ok(id)
    }

    /// Whether something lies in a container `pet` wears, such as a pack horse's pack.
    #[must_use]
    pub fn pet_is_loaded(&self, pet: Serial) -> bool {
        self.equipped_items(pet).is_ok_and(|worn| {
            worn.into_iter().any(|(item, _)| {
                self.items_in_container(item)
                    .is_ok_and(|items| !items.is_empty())
            })
        })
    }

    /// `keeper` takes in `pet` for its master (RFC-0032 §5), who pays `fee` magic stones as the
    /// units `paid`: the pet leaves the grid and every fight, is let go of and is cured. Nothing
    /// changes on a refusal.
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a living pet of `master` that is out, unloaded and not
    /// fighting, if `master` cannot act, if `keeper` is another's pet, dead or either of them, or
    /// if the piles are not `master`'s magic stones adding up to `fee`.
    pub fn stable_pet(
        &mut self,
        master: Serial,
        pet: Serial,
        keeper: Serial,
        fee: u32,
        paid: &[UnitsTaken],
    ) -> Result<(), EcsrError> {
        let id = self.require_pet_out(master, pet)?;
        let keeper_id = self.require_mobile(keeper)?;
        if keeper == pet || keeper == master {
            return Err(EcsrError::SelfTarget(keeper));
        }
        if self.dead(keeper).is_some() {
            return Err(EcsrError::Dead(keeper));
        }
        if self.controlled_by(keeper).is_some() {
            return Err(EcsrError::AlreadyControlled(keeper));
        }
        if self.combatant(pet).is_some() {
            return Err(EcsrError::PetFighting(pet));
        }
        if self.pet_is_loaded(pet) {
            return Err(EcsrError::PetLoaded(pet));
        }
        self.take_stones(master, fee, paid)?;
        for (attacker, defender) in self.combatants() {
            if defender == pet {
                self.set_combatant(attacker, None)?;
            }
        }
        self.end_holds_of(pet);
        self.cure(pet)?;
        self.relate(pet, id, RelationKind::StabledBy, keeper_id);
        Ok(())
    }

    /// `master` takes its pet `pet` out of the stable it is in (RFC-0032 §5): it stands on its
    /// master's tile and follows.
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a pet of `master` in a stable, or `master` cannot act.
    pub fn claim_pet(&mut self, master: Serial, pet: Serial) -> Result<(), EcsrError> {
        self.require_standing(master)?;
        let id = self.require_mobile(pet)?;
        if self.controlled_by(pet) != Some(master) {
            return Err(EcsrError::NotTheMaster { pet, master });
        }
        if self.stabled_by(pet).is_none() {
            return Err(EcsrError::NotStabled(pet));
        }
        let me = self.mobile_snapshot(master)?;
        self.set_mobile_position(pet, me.facet, me.pos)?;
        self.unrelate_all(pet, id, RelationKind::StabledBy);
        self.set_pet_order(pet, PetOrder::Follow(master))?;
        Ok(())
    }

    /// `master` calls its pet `pet` by `name` (RFC-0032 §6).
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a living pet of `master` that is out, if `master` cannot
    /// act, or if `name` is not [a pet's name](is_pet_name).
    pub fn rename_pet(&mut self, master: Serial, pet: Serial, name: &str) -> Result<(), EcsrError> {
        let id = self.require_pet_out(master, pet)?;
        if !is_pet_name(name) {
            return Err(EcsrError::NotAPetName(name.to_string()));
        }
        let renamed = self.world.entity_from_id(id).owns(WildName::id());
        if !renamed && let Some(wild) = self.entity_name(pet) {
            self.set_component(pet, id, SnapshotComponent::WildName(WildName(wild)));
        }
        self.set_component(pet, id, SnapshotComponent::Name(Name(name.to_string())));
        Ok(())
    }

    /// Whoever is leaving the world for good keeps no pet: those it left in a stable are sold,
    /// gone with whatever they wear, and the others go wild.
    pub(super) fn leave_pets_of(&mut self, master: Serial) -> Result<(), EcsrError> {
        for pet in self.pets_of(master) {
            if self.stabled_by(pet).is_some() {
                self.despawn_creature(pet)?;
            } else {
                self.release_pet(pet)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::MagicStone;

    const AT: Point3D = Point3D {
        x: 100,
        y: 100,
        z: 0,
    };
    const PACK_HORSE: u16 = 0x0123;

    /// Ann with ten magic stones and a pack horse, Bob, a stablemaster, and a goblin.
    struct Yard {
        world: EcsrWorld,
        ann: Serial,
        bob: Serial,
        keeper: Serial,
        goblin: Serial,
        horse: Serial,
        horse_pack: Serial,
        stones: Serial,
    }

    fn yard() -> Yard {
        let mut world = EcsrWorld::new();
        let mut person = |name: &str, body: Option<u16>| {
            world
                .spawn_mobile(name, Some("Human"), Facet::Felucca, AT, body)
                .expect("spawn")
        };
        let (ann, bob, keeper) = (
            person("Ann", None),
            person("Bob", None),
            person("Hugo", None),
        );
        let (goblin, horse) = (
            person("a goblin", Some(0x11)),
            person("a pack horse", Some(PACK_HORSE)),
        );
        for creature in [goblin, horse] {
            let wild = Creature {
                home: AT,
                range: 4,
                temper: crate::components::Temper::Calm,
                damage: None,
            };
            world.set_creature(creature, wild).expect("a creature");
        }
        let mut pack = |mobile: Serial| {
            let pack = world.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
            world
                .equip_item(pack, mobile, Layer::Backpack)
                .expect("equip");
            pack
        };
        let (ann_pack, horse_pack) = (pack(ann), pack(horse));
        let stone = SnapshotComponent::MagicStone(MagicStone { grade: 9 });
        world
            .define_item_type("Stone", &[SnapshotComponent::Body(Body(0x1F19)), stone])
            .expect("type");
        let spot = Point3D::new(60, 80, 0);
        let stones = world
            .gather(ann, "Stone", 10, ann_pack, None, spot)
            .expect("stones");
        world.tame(horse, ann).expect("tame");
        Yard {
            world,
            ann,
            bob,
            keeper,
            goblin,
            horse,
            horse_pack,
            stones,
        }
    }

    impl Yard {
        fn pay(&self, amount: u16) -> [UnitsTaken; 1] {
            [UnitsTaken {
                pile: self.stones,
                amount,
            }]
        }

        /// Stables the horse with the goblin on it and poison in it, for 2 stones.
        fn stable(&mut self) {
            self.world
                .set_combatant(self.goblin, Some(self.horse))
                .expect("the goblin attacks");
            self.world.poison(self.horse, 1).expect("poison");
            let paid = self.pay(2);
            self.world
                .stable_pet(self.ann, self.horse, self.keeper, 2, &paid)
                .expect("taken in");
        }
    }

    /// Records facts and checks that they rebuild the world from where it started.
    fn assert_replays(world: &mut EcsrWorld, before: &WorldSnapshot) {
        let mut replayed = EcsrWorld::from_snapshot(before).expect("restore");
        for fact in world.drain_facts() {
            replayed.apply_fact(&fact).expect("apply");
        }
        assert_eq!(replayed.snapshot(), world.snapshot());
        assert_eq!(replayed.grid(), world.grid());
    }

    #[test]
    fn a_pet_in_a_stable_keeps_its_master_and_leaves_the_land() {
        let mut yard = yard();
        yard.world.set_fact_recording(true);
        let before = yard.world.snapshot();
        yard.stable();
        let (ann, horse) = (yard.ann, yard.horse);
        let world = &mut yard.world;

        assert_eq!(world.stabled_by(horse), Some(yard.keeper));
        assert_eq!(world.controlled_by(horse), Some(ann));
        assert_eq!(world.stabled_pets_of(ann), [horse]);
        assert!(world.followers_of(ann).is_empty(), "it follows nobody");
        assert!(!world.grid().contains(horse), "nobody meets it");
        assert_eq!(world.combatant(yard.goblin), None, "its foe lost it");
        assert_eq!(world.poison_of(horse), None, "its keeper cured it");
        assert_eq!(world.item_stack(yard.stones).expect("stones").amount, 8);

        let stabled = Err(EcsrError::Stabled(horse));
        assert_eq!(world.set_combatant(yard.goblin, Some(horse)), stabled);
        assert_eq!(world.order_pet(ann, horse, PetOrder::Guard), stabled);
        assert_eq!(world.release_pet_of(ann, horse), stabled);
        assert_eq!(world.rename_pet(ann, horse, "Biscuit"), stabled);
        assert_eq!(world.grapple(yard.bob, horse), stabled);
        let shoved = world.shove_target(yard.bob, horse, Direction::East);
        assert_eq!(shoved.map(|_| ()), stabled);
        assert_eq!(world.stable_pet(ann, horse, yard.keeper, 0, &[]), stabled);

        world
            .set_mobile_position(ann, Facet::Felucca, Point3D::new(140, 90, 0))
            .expect("Ann walks");
        assert!(world.claim_pet(yard.bob, horse).is_err(), "it is not Bob's");
        world.claim_pet(ann, horse).expect("Ann takes it back");
        let it = world.mobile_snapshot(horse).expect("the horse");
        assert_eq!(it.pos, Point3D::new(140, 90, 0), "it stands by her");
        assert!(world.grid().contains(horse));
        assert_eq!(world.pet_order(horse), Some(PetOrder::Follow(ann)));
        assert_eq!(world.followers_of(ann), [horse]);
        let again = world.claim_pet(ann, horse);
        assert_eq!(again, Err(EcsrError::NotStabled(horse)));
        assert_replays(world, &before);
    }

    #[test]
    fn a_stable_refuses_what_it_cannot_keep_and_takes_nothing() {
        let mut yard = yard();
        let (ann, bob, horse, keeper) = (yard.ann, yard.bob, yard.horse, yard.keeper);
        let (two, three) = (yard.pay(2), yard.pay(3));
        let goblin = yard.goblin;
        let world = &mut yard.world;
        let hay = world.spawn_item("hay", None, None).expect("hay");
        world
            .put_in_container(hay, yard.horse_pack)
            .expect("loaded");
        let before = world.snapshot();
        let loaded = world.stable_pet(ann, horse, keeper, 2, &two);
        assert_eq!(loaded, Err(EcsrError::PetLoaded(horse)));
        assert_eq!(world.snapshot(), before);
        world.despawn(hay).expect("unloaded");

        world
            .set_combatant(horse, Some(goblin))
            .expect("the horse fights");
        let before = world.snapshot();
        let fighting = world.stable_pet(ann, horse, keeper, 2, &two);
        assert_eq!(fighting, Err(EcsrError::PetFighting(horse)));
        assert_eq!(world.snapshot(), before);
        world.set_combatant(horse, None).expect("it stops");

        let before = world.snapshot();
        for (master, pet, by, fee, paid) in [
            (bob, horse, keeper, 2, &two[..]),
            (ann, goblin, keeper, 2, &two[..]),
            (ann, horse, horse, 2, &two[..]),
            (ann, horse, ann, 2, &two[..]),
            (ann, horse, keeper, 2, &three[..]),
            (ann, horse, keeper, 2, &[]),
        ] {
            assert!(world.stable_pet(master, pet, by, fee, paid).is_err());
        }
        assert_eq!(world.snapshot(), before, "nothing was taken");
    }

    #[test]
    fn a_pet_is_called_by_a_few_letters() {
        for name in ["Biscuit", "x", "ABCDEFGHIJKLMNOP"] {
            assert!(is_pet_name(name), "{name}");
        }
        for name in [
            "",
            "a horse",
            "Bob2",
            "all",
            "ALL",
            "Ação",
            "ABCDEFGHIJKLMNOPQ",
        ] {
            assert!(!is_pet_name(name), "{name}");
        }
        let mut yard = yard();
        let world = &mut yard.world;
        world.set_fact_recording(true);
        let before = world.snapshot();
        assert!(world.rename_pet(yard.bob, yard.horse, "Biscuit").is_err());
        assert_eq!(
            world.rename_pet(yard.ann, yard.horse, "a horse"),
            Err(EcsrError::NotAPetName("a horse".to_string()))
        );
        assert_eq!(world.snapshot(), before);
        world
            .rename_pet(yard.ann, yard.horse, "Biscuit")
            .expect("named");
        world
            .rename_pet(yard.ann, yard.horse, "Dusk")
            .expect("named again");
        assert_eq!(world.entity_name(yard.horse).as_deref(), Some("Dusk"));
        assert_replays(world, &before);

        // Wild again, it is one of its herd, whether she lets it go or leaves the world.
        let mut left = EcsrWorld::from_snapshot(&world.snapshot()).expect("a copy");
        left.leave_world(yard.ann).expect("Ann is gone");
        let before = world.snapshot();
        world.release_pet_of(yard.ann, yard.horse).expect("let go");
        assert_replays(world, &before);
        for world in [world, &left] {
            assert_eq!(world.controlled_by(yard.horse), None);
            assert_eq!(world.pet_order(yard.horse), None);
            let name = world.entity_name(yard.horse);
            assert_eq!(name.as_deref(), Some("a pack horse"));
        }
    }

    /// Bob holds what he took out of the horse's pack while Ann stables it, by then empty. It
    /// does not follow the horse in, where nobody could reach it.
    #[test]
    fn what_was_lifted_from_a_pack_does_not_go_back_into_a_stable() {
        let mut yard = yard();
        yard.world
            .put_in_container(yard.stones, yard.horse_pack)
            .expect("loaded");
        yard.world.lift_item(yard.bob, yard.stones).expect("lifted");
        yard.world
            .stable_pet(yard.ann, yard.horse, yard.keeper, 0, &[])
            .expect("taken in, its pack empty");
        yard.world.set_fact_recording(true);
        let before = yard.world.snapshot();
        let back = yard.world.rollback_held_item(yard.bob);
        assert_eq!(back, Ok(Some(yard.stones)));
        let feet = ItemRoot::Ground {
            item: yard.stones,
            facet: Facet::Felucca,
            pos: AT,
        };
        assert_eq!(yard.world.item_root(yard.stones), Ok(feet), "by Bob");
        assert_replays(&mut yard.world, &before);
    }

    /// Without its keeper the pet stands where it was taken in. Without its master nobody could
    /// ever claim it, so it goes with them.
    #[test]
    fn a_stable_holds_no_pet_that_nobody_can_claim() {
        let mut yard = yard();
        yard.stable();
        yard.world.despawn(yard.keeper).expect("the keeper is gone");
        assert_eq!(yard.world.stabled_by(yard.horse), None);
        assert!(yard.world.grid().contains(yard.horse));
        assert_eq!(yard.world.controlled_by(yard.horse), Some(yard.ann));

        let mut yard = self::yard();
        yard.world.set_fact_recording(true);
        let before = yard.world.snapshot();
        yard.stable();
        yard.world.leave_world(yard.ann).expect("Ann is gone");
        assert!(!yard.world.contains(yard.horse), "sold");
        assert!(!yard.world.contains(yard.horse_pack));
        assert_replays(&mut yard.world, &before);
    }
}
