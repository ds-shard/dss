//! What a blacksmith does to worn metal gear (RFC-0043 §4): its lost integrity comes back for
//! magic stones, in one step.

use uo_types::Serial;

use super::EcsrWorld;
use super::explorers::DungeonRefusal;
use crate::command::UnitsTaken;
use crate::components::repair_fee;
use crate::snapshot::SnapshotComponent;
use crate::world::{EcsrError, ItemRoot};

impl EcsrWorld {
    /// How much integrity the metal `item` has lost; `None` for what is not metal.
    #[must_use]
    pub fn metal_wear(&self, item: Serial) -> Option<u16> {
        let props = self.material_props(item).ok().flatten()?;
        if !props.is_metal() {
            return None;
        }
        // Gear nothing ever touched has no state of its own yet.
        let state = self.material_state(item).ok().flatten();
        Some(state.map_or(0, |state| {
            props.max_integrity.saturating_sub(state.integrity)
        }))
    }

    /// Mends the metal `item` that `owner` wears or carries: all its integrity comes back for
    /// `fee` magic stones, [`repair_fee`] of what it lost, taken as the units `paid`. Nothing
    /// changes on a refusal.
    ///
    /// # Errors
    /// An error if `owner` cannot act or does not carry `item`, it is not metal or is whole,
    /// the fee is another, or the piles are not `owner`'s magic stones adding up to it.
    pub fn repair_gear(
        &mut self,
        owner: Serial,
        item: Serial,
        fee: u32,
        paid: &[UnitsTaken],
    ) -> Result<(), EcsrError> {
        self.require_standing(owner)?;
        match self.item_root(item)? {
            ItemRoot::Worn { mobile, .. } if mobile == owner => {}
            _ => {
                return Err(EcsrError::NotCarried {
                    mobile: owner,
                    item,
                });
            }
        }
        let lost = self
            .metal_wear(item)
            .ok_or(DungeonRefusal::NotMetal(item))?;
        let (Some(mut state), 1..) = (self.material_state(item)?, lost) else {
            return Err(DungeonRefusal::NotWorn(item).into());
        };
        let price = repair_fee(lost);
        if fee != price {
            return Err(DungeonRefusal::RepairFee {
                item,
                fee: price,
                asked: fee,
            }
            .into());
        }
        self.take_stones(owner, fee, paid)?;
        state.integrity = state.integrity.saturating_add(lost);
        let id = self.lookup_id(item)?;
        self.set_component(item, id, SnapshotComponent::MaterialState(state));
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::{Body, MagicStone, MaterialProps, MaterialState};
    use uo_types::{Facet, Layer, Point3D};

    const STEEL: MaterialProps = MaterialProps {
        flammability: 0,
        conductivity: 850,
        brittleness: 200,
        buoyancy: 60,
        porosity: 20,
        thermal_resistance: 780,
        max_integrity: 350,
    };

    #[test]
    fn a_smith_asks_a_stone_for_each_fifty_points() {
        for (lost, fee) in [(0, 0), (1, 1), (50, 1), (51, 2), (350, 7), (950, 19)] {
            assert_eq!(repair_fee(lost), fee, "{lost}");
        }
    }

    /// Whatever is refused changes nothing, and the facts of a repair rebuild the same world.
    #[test]
    fn worn_gear_is_whole_again_once_paid_for() {
        let mut world = EcsrWorld::new();
        let at = Point3D::new(100, 100, 0);
        let mut person = |name: &str| {
            let mobile = world
                .spawn_mobile(name, Some("Human"), Facet::Felucca, at, None)
                .expect("spawn");
            let pack = world.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
            world
                .equip_item(pack, mobile, Layer::Backpack)
                .expect("equip");
            (mobile, pack)
        };
        let ((ann, pack), (_, bob_pack)) = (person("Ann"), person("Bob"));
        let stone = SnapshotComponent::MagicStone(MagicStone { grade: 9 });
        world
            .define_item_type("Stone", &[SnapshotComponent::Body(Body(0x1F19)), stone])
            .expect("type");
        let spot = Point3D::new(60, 80, 0);
        let stones = world
            .gather(ann, "Stone", 10, pack, None, spot)
            .expect("stones");
        let mut gear = |props: MaterialProps, pack: Serial, integrity: u16| {
            let item = world.spawn_item("Gear", None, Some(0x0F5E)).expect("gear");
            world.put_in_container(item, pack).expect("in the pack");
            world.set_material_props(item, props).expect("props");
            let state = MaterialState {
                integrity,
                ..MaterialState::for_props(&props)
            };
            world.set_material_state(item, state).expect("state");
            item
        };
        let sword = gear(STEEL, pack, 249);
        let whole = gear(STEEL, pack, 350);
        let hers = gear(STEEL, bob_pack, 249);
        let wood = MaterialProps {
            flammability: 500,
            ..STEEL
        };
        let club = gear(wood, pack, 1);
        assert_eq!(world.metal_wear(sword), Some(101));
        assert_eq!(world.metal_wear(whole), Some(0));
        assert_eq!(world.metal_wear(club), None);

        world.set_fact_recording(true);
        let before = world.snapshot();
        let pay = |amount: u16| {
            vec![UnitsTaken {
                pile: stones,
                amount,
            }]
        };
        let another = |asked: u32| DungeonRefusal::RepairFee {
            item: sword,
            fee: 3,
            asked,
        };
        let short = DungeonRefusal::StonesShort { paid: 2, fee: 3 };
        let not_carried = EcsrError::NotCarried {
            mobile: ann,
            item: hers,
        };
        for (item, fee, paid, why) in [
            (sword, 0, Vec::new(), another(0).into()),
            (sword, 2, pay(2), another(2).into()),
            (sword, 3, pay(2), short.into()),
            (whole, 0, Vec::new(), DungeonRefusal::NotWorn(whole).into()),
            (hers, 3, pay(3), not_carried),
            (club, 7, pay(7), DungeonRefusal::NotMetal(club).into()),
        ] {
            assert_eq!(world.repair_gear(ann, item, fee, &paid), Err(why));
        }
        assert_eq!(world.snapshot(), before);
        assert_eq!(world.drain_facts(), Vec::new());

        world
            .repair_gear(ann, sword, 3, &pay(3))
            .expect("paid in full");
        assert_eq!(world.metal_wear(sword), Some(0));
        assert_eq!(world.item_stack(stones).map(|s| s.amount), Ok(7));
        let mut replayed = EcsrWorld::from_snapshot(&before).expect("restore");
        for fact in world.drain_facts() {
            replayed.apply_fact(&fact).expect("fact");
        }
        assert_eq!(replayed.snapshot(), world.snapshot());
    }
}
