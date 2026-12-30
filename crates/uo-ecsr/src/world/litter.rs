//! What players leave on the ground (RFC-0021 §6): the time each thing has left, in the order they
//! are due, and what is kept for good.
//!
//! The time is a component, [`Litter`], so it is saved and logged. The order is an index beside the
//! world, as the spatial grid is: an observer keeps it, so a restore, a fact and a mutator all
//! leave the same one, and nothing scans the items.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::components::{FragmentStone, Litter};

/// The items with a [`Litter`], by the tick they are due.
#[derive(Debug, Default, PartialEq, Eq)]
struct Dues {
    of: BTreeMap<Serial, u64>,
    in_order: BTreeSet<(u64, Serial)>,
}

impl Dues {
    fn set(&mut self, item: Serial, due: Option<u64>) {
        let before = match due {
            Some(due) => self.of.insert(item, due),
            None => self.of.remove(&item),
        };
        if let Some(before) = before {
            self.in_order.remove(&(before, item));
        }
        if let Some(due) = due {
            self.in_order.insert((due, item));
        }
    }
}

/// The world's [`Dues`], shared with the observers that keep them.
#[derive(Debug, Default, Clone)]
pub(crate) struct SharedDues(Rc<RefCell<Dues>>);

/// Registers the observers that keep the order of what is due.
pub(super) fn observe_litter(world: &World) -> SharedDues {
    let dues = SharedDues::default();
    let kept = dues.clone();
    world
        .observer::<flecs::OnSet, (&SerialComponent, &Litter)>()
        .each(move |(serial, litter)| {
            kept.0.borrow_mut().set(serial.0, Some(litter.until_tick));
        });
    let kept = dues.clone();
    world
        .observer::<flecs::OnRemove, ()>()
        .with(Litter::id())
        .each_entity(move |view, ()| {
            if let Some(serial) = view.try_get::<&SerialComponent>(|s| s.0) {
                kept.0.borrow_mut().set(serial, None);
            }
        });
    dues
}

impl EcsrWorld {
    /// The tick at which `item` goes, if a player left it on the ground. One on a cursor keeps the
    /// time it had, for a drop that is refused puts it back.
    #[must_use]
    pub fn litter_until(&self, item: Serial) -> Option<u64> {
        self.dues.0.borrow().of.get(&item).copied()
    }

    /// The first `most` items whose time is up at tick `now`, those due first before the others,
    /// and of one tick by serial. One on a cursor is not among them until it is back on the
    /// ground, nor is one that is kept for good and that nobody can lift any more, for as long as
    /// it is both: it takes nobody's place.
    #[must_use]
    pub fn litter_due(&self, now: u64, most: usize) -> Vec<Serial> {
        let dues = self.dues.0.borrow();
        let due = dues.in_order.iter().take_while(|&&(due, _)| due <= now);
        due.map(|&(_, item)| item)
            .filter(|&item| self.grid.contains(item))
            .filter(|&item| !(self.stays_put(item) && self.keeps_for_good(item)))
            .take(most)
            .collect()
    }

    /// `item`, which lies on the ground, goes at `until_tick` from now on (RFC-0021 §6).
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`], [`EcsrError::NotOnGround`], or [`EcsrError::NotLiftable`] for what
    /// nobody could have put there; nothing changes then.
    pub fn leave_as_litter(&mut self, item: Serial, until_tick: u64) -> Result<(), EcsrError> {
        let id = self.require_item(item)?;
        if !self.grid.contains(item) {
            return Err(EcsrError::NotOnGround(item));
        }
        if self.stays_put(item) {
            return Err(EcsrError::NotLiftable(item));
        }
        self.set_component(item, id, SnapshotComponent::Litter(Litter { until_tick }));
        Ok(())
    }

    /// The time of `item`, which a player left on the ground, is up at tick `now`: it goes, with
    /// everything in it.
    ///
    /// # Errors
    /// [`EcsrError::NotDue`] for one that nobody left or that has time left,
    /// [`EcsrError::NotOnGround`], or [`EcsrError::KeptForGood`]; nothing changes then.
    pub fn decay_litter(&mut self, item: Serial, now: u64) -> Result<(), EcsrError> {
        self.require_item(item)?;
        if self.litter_until(item).is_none_or(|due| now < due) {
            return Err(EcsrError::NotDue(item));
        }
        if !self.grid.contains(item) {
            return Err(EcsrError::NotOnGround(item));
        }
        if self.keeps_for_good(item) {
            return Err(EcsrError::KeptForGood(item));
        }
        self.despawn_with_contents(item)
    }

    /// Whether `item` never decays, or holds something that does not: a document or its seal, a
    /// chronicle, a fragment stone, what backs a claim or is claimed, what issued a document, and
    /// what is entangled with something else. Each is evidence (RFC-0033 §3.2), or another entity
    /// depends on it.
    #[must_use]
    pub fn keeps_for_good(&self, item: Serial) -> bool {
        let Some(&id) = self.by_serial.get(&item) else {
            return false;
        };
        let view = self.world.entity_from_id(id);
        view.owns(ClaimRecord::id())
            || view.owns(AuthoritySeal::id())
            || view.owns(ChronicleEntry::id())
            || view.owns(FragmentStone::id())
            || view.has((BackedBy::id(), flecs::Wildcard::ID))
            || view.has((IssuedBy::id(), flecs::Wildcard::ID))
            || view.has((EntangledWith::id(), flecs::Wildcard::ID))
            || self.world.count((BackedBy::id(), id)) > 0
            || self.world.count((IssuedBy::id(), id)) > 0
            || self
                .items_in_container(item)
                .is_ok_and(|held| held.into_iter().any(|inner| self.keeps_for_good(inner)))
    }

    /// How many items `item` is, with everything in it.
    #[must_use]
    pub fn count_with_contents(&self, item: Serial) -> usize {
        let held = self.items_in_container(item).unwrap_or_default();
        1 + held
            .into_iter()
            .map(|inner| self.count_with_contents(inner))
            .sum::<usize>()
    }

    /// Notes that `item`, which `mobile` had, landed at its feet because its place is gone. What a
    /// creature had is nobody's litter.
    pub(crate) fn note_fallen_at_feet(&mut self, mobile: Serial, item: Serial) {
        if self.creature(mobile).is_none() {
            self.fallen_at_feet.push(item);
        }
    }

    /// What landed at the feet of a person who had it, because the place it was lifted from, or
    /// the container it was in, is gone, since this was last asked.
    pub fn take_fallen_at_feet(&mut self) -> Vec<Serial> {
        std::mem::take(&mut self.fallen_at_feet)
    }

    /// What comes out of `container`, which breaks on the ground, has the time that it had left:
    /// it would have gone with it. One on a cursor passes nothing on: its time may be over, and
    /// was only kept for a drop that is refused.
    pub(crate) fn spill_as_litter(&mut self, container: Serial, item: Serial) {
        if self.grid.contains(container)
            && let Some(until_tick) = self.litter_until(container)
        {
            // Refused for what stays put, which nobody could have put in there.
            let _ = self.leave_as_litter(item, until_tick);
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const F: Facet = Facet::Felucca;
    const HERE: Point3D = Point3D::new(100, 100, 0);
    const BAG: u16 = 0x0E75;

    fn on_ground(w: &mut EcsrWorld) -> Serial {
        w.spawn_ground_item("IronLongsword", F, HERE, 1, None)
            .expect("an item")
    }

    /// The order computed from the components: what the observers must keep the index equal to.
    fn derived(w: &EcsrWorld) -> Dues {
        let mut dues = Dues::default();
        for (&serial, &id) in &w.by_serial {
            let litter = w.world.entity_from_id(id).try_get::<&Litter>(|l| *l);
            dues.set(serial, litter.map(|litter| litter.until_tick));
        }
        dues
    }

    fn check(w: &EcsrWorld) {
        assert_eq!(*w.dues.0.borrow(), derived(w), "the live order");
        let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
        assert_eq!(*restored.dues.0.borrow(), derived(w), "the restored order");
    }

    #[test]
    fn what_is_due_comes_in_order_and_goes_with_what_it_holds() {
        let mut w = EcsrWorld::new();
        let (late, soon, bag) = (
            on_ground(&mut w),
            on_ground(&mut w),
            w.spawn_item("bag", None, Some(BAG)).expect("a bag"),
        );
        w.place_item_on_ground(bag, F, HERE).expect("down");
        let inside = on_ground(&mut w);
        w.put_in_container(inside, bag).expect("in the bag");
        let placed = on_ground(&mut w);
        for (item, until) in [(late, 30), (soon, 10), (bag, 20)] {
            w.leave_as_litter(item, until).expect("left");
        }
        check(&w);

        assert!(w.litter_due(9, 9).is_empty());
        assert_eq!(w.litter_due(30, 9), [soon, bag, late]);
        assert_eq!(w.litter_due(30, 2), [soon, bag]);
        assert_eq!(w.decay_litter(bag, 19), Err(EcsrError::NotDue(bag)));
        assert_eq!(w.decay_litter(placed, 99), Err(EcsrError::NotDue(placed)));
        w.decay_litter(bag, 20).expect("its time is up");
        assert!(!w.contains(bag) && !w.contains(inside));
        check(&w);
        w.leave_as_litter(soon, 40).expect("anew");
        assert_eq!(w.litter_due(99, 9), [late, soon]);
        w.despawn(soon).expect("gone");
        check(&w);
    }

    /// The time belongs to the ground: a hand keeps it for a drop that is refused, whatever else
    /// takes the item ends it, and the rest of a pile goes on with it.
    #[test]
    fn an_item_keeps_its_time_only_while_it_may_go_back_to_the_ground() {
        let mut w = EcsrWorld::new();
        let ann = w
            .spawn_mobile("Ann", Some("Human"), F, HERE, None)
            .expect("Ann");
        let pack = w.spawn_item("pack", None, Some(BAG)).expect("a pack");
        w.equip_item(pack, ann, Layer::Backpack).expect("worn");
        let pile = w
            .spawn_ground_item("IronLongsword", F, HERE, 5, None)
            .expect("a pile");
        w.leave_as_litter(pile, 10).expect("left");

        let (_, rest) = w.lift_part(ann, pile, Some(2)).expect("lifted");
        let rest = rest.expect("three stay");
        assert_eq!(w.litter_until(rest), Some(10), "the rest is as old");
        assert_eq!(w.litter_due(10, 9), [rest], "not from a hand");
        assert_eq!(w.decay_litter(pile, 10), Err(EcsrError::NotOnGround(pile)));
        w.rollback_held_item(ann).expect("back");
        assert_eq!(w.litter_due(10, 9), [pile, rest]);
        check(&w);

        w.lift_item(ann, pile).expect("lifted");
        w.drop_item_in_container(ann, pile, pack, None)
            .expect("in the pack");
        w.lift_item(ann, rest).expect("lifted");
        w.drop_item_equip(ann, rest, ann, Layer::OneHanded)
            .expect("in hand");
        assert_eq!((w.litter_until(pile), w.litter_until(rest)), (None, None));
        let refused = w.leave_as_litter(pile, 10);
        assert_eq!(refused, Err(EcsrError::NotOnGround(pile)));
        check(&w);
    }

    /// Documents, evidence and what others depend on do not decay, nor does the bag they are in.
    #[test]
    fn what_is_evidence_or_depended_on_is_kept() {
        let mut w = EcsrWorld::new();
        let ann = w
            .spawn_mobile("Ann", Some("Human"), F, HERE, None)
            .expect("Ann");
        let mut items = Vec::new();
        for _ in 0..6 {
            items.push(on_ground(&mut w));
        }
        let [claimed, issuer, one, other, stone, plain] = items[..] else {
            unreachable!("six items")
        };
        let claim = ClaimRecord {
            subject: claimed,
            beneficiary: ann,
            obligation_amount: 5,
            claim_label: "sword".to_string(),
            revoked: false,
        };
        let on = DocumentPlacement::Ground {
            facet: F,
            pos: HERE,
        };
        let deed = w
            .issue_document(issuer, Some("deed"), "deed", claim, on)
            .expect("a deed");
        w.entangle_entities(one, other).expect("entangled");
        let charge = FragmentStone {
            charges: 1,
            lookback_ticks: 1,
        };
        w.set_fragment_stone(stone, charge).expect("a stone");
        assert_eq!(w.claims_backing(claimed), Ok(vec![deed]));

        for kept in [claimed, issuer, one, other, stone, deed] {
            assert!(w.keeps_for_good(kept), "{kept}");
            w.leave_as_litter(kept, 1).expect("left");
            assert_eq!(w.decay_litter(kept, 1), Err(EcsrError::KeptForGood(kept)));
        }
        let bag = w.spawn_item("bag", None, Some(BAG)).expect("a bag");
        w.place_item_on_ground(bag, F, HERE).expect("down");
        w.leave_as_litter(bag, 1).expect("left");
        assert!(!w.keeps_for_good(plain) && !w.keeps_for_good(bag));
        w.put_in_container(deed, bag).expect("in the bag");
        assert_eq!(w.decay_litter(bag, 1), Err(EcsrError::KeptForGood(bag)));
        assert!(w.contains(deed));
    }

    #[test]
    fn what_stays_put_is_nobodys_litter() {
        let mut w = EcsrWorld::new();
        let ann = w
            .spawn_mobile("Ann", Some("Human"), F, HERE, None)
            .expect("Ann");
        let corpse = w.kill(ann).expect("a corpse");
        let refused = w.leave_as_litter(corpse, 1);
        assert_eq!(refused, Err(EcsrError::NotLiftable(corpse)));
    }
}
