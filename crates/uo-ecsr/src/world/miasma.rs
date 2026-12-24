//! The witch's miasma (RFC-0033 §7 front 15): the antidote that keeps it off a mobile. Where
//! the air is grey and what it does is the shard's to say.

use super::*;
use crate::components::MiasmaProtection;

impl EcsrWorld {
    /// Until when an antidote keeps the miasma off `mobile`, if it ever drank one. The tick may
    /// have passed: the caller compares it with its own.
    #[must_use]
    pub fn miasma_protection(&self, mobile: Serial) -> Option<MiasmaProtection> {
        let view = self.world.entity_from_id(self.require_mobile(mobile).ok()?);
        if !view.owns(MiasmaProtection::id()) {
            return None;
        }
        view.try_get::<&MiasmaProtection>(|p| *p)
    }

    /// `mobile` drinks one unit of `antidote`, which keeps the miasma off it until `until_tick`,
    /// or for longer when an earlier one lasts longer. Nothing changes on a refusal.
    ///
    /// # Errors
    /// An error if `mobile` cannot act, or `antidote` is not an item that can be used up
    /// ([`Self::consume_item`]).
    pub fn drink_miasma_antidote(
        &mut self,
        mobile: Serial,
        antidote: Serial,
        until_tick: u64,
    ) -> Result<(), EcsrError> {
        let id = self.require_standing(mobile)?;
        self.consume_item(antidote)?;
        if self
            .miasma_protection(mobile)
            .is_none_or(|protection| protection.until_tick < until_tick)
        {
            self.set_component(
                mobile,
                id,
                SnapshotComponent::MiasmaProtection(MiasmaProtection { until_tick }),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn until(world: &EcsrWorld, mobile: Serial) -> Option<u64> {
        world
            .miasma_protection(mobile)
            .map(|protection| protection.until_tick)
    }

    #[test]
    fn an_antidote_is_used_up_and_never_shortens_the_last_one() {
        let mut world = EcsrWorld::new();
        let at = Point3D::new(10, 10, 0);
        let ann = world
            .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
            .expect("ann");
        let bottle = |world: &mut EcsrWorld| world.spawn_item("antidote", None, None);
        let (first, second, third) = (
            bottle(&mut world).expect("bottle"),
            bottle(&mut world).expect("bottle"),
            bottle(&mut world).expect("bottle"),
        );
        assert_eq!(until(&world, ann), None);
        for (drunk, until_tick, works_until) in
            [(first, 100, 100), (second, 160, 160), (third, 90, 160)]
        {
            world
                .drink_miasma_antidote(ann, drunk, until_tick)
                .expect("drink");
            assert!(!world.contains(drunk), "the bottle is gone");
            assert_eq!(until(&world, ann), Some(works_until));
        }
        assert_eq!(until(&world, first), None, "no mobile, no protection");
    }

    #[test]
    fn a_refused_drink_neither_empties_the_bottle_nor_protects() {
        let mut world = EcsrWorld::new();
        let at = Point3D::new(10, 10, 0);
        let mut mobile = |name| {
            world
                .spawn_mobile(name, Some("Human"), Facet::Felucca, at, None)
                .expect("mobile")
        };
        let (ann, down, ghost) = (mobile("Ann"), mobile("Bo"), mobile("Cy"));
        world.knock_out(down, None, 1, 10).expect("down");
        world.kill(ghost).expect("dead");
        let bag = world.spawn_item("bag", None, None).expect("bag");
        let bottle = world.spawn_item("antidote", None, None).expect("bottle");
        world.put_in_container(bottle, bag).expect("in the bag");
        let before = world.snapshot();
        for (who, what) in [
            (down, bottle),
            (ghost, bottle),
            (bag, bottle),
            (ann, bag),
            (ann, down),
            (ann, Serial::new(0x7000_0000)),
        ] {
            assert!(world.drink_miasma_antidote(who, what, 100).is_err());
        }
        assert_eq!(world.snapshot(), before);
    }
}
