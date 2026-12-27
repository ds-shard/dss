//! Observers that keep derived indexes current (RFC-0033 §4.2).
//!
//! An observer here only maintains an index that lives outside the world's facts (the
//! [`SpatialGrid`]); it never sets a component, adds a relation or records a fact. Whatever
//! changes the world (a mutator, `apply_fact`, `from_snapshot`) therefore leaves the same
//! index, and a replay rebuilds it exactly (RFC-0008).
//!
//! An entity is in the grid when it is a mobile or an item with a `Position` and an
//! `(InFacet, _)`, is not inside a container, worn, held or ridden, and is not an offline
//! character. Each of those inputs has an observer that re-derives the entity's entry. Flecs
//! fires `OnRemove` while the component is still readable, so a removal is judged as if the
//! removed component were already gone ([`Gone`]). A despawn fires `OnRemove` for every
//! component of a still-readable entity, so [`EcsrWorld`](super::EcsrWorld) drops the entry
//! itself once the entity is destroyed.

use std::collections::BTreeMap;
use std::rc::Rc;

use flecs_ecs::prelude::*;
use uo_types::{Facet, Point3D};

use crate::components::{
    Barrier, ContainedIn, EquippedBy, HeldBy, InFacet, ItemTag, MobileTag, PlayerCharacter,
    Position, RiddenBy, SerialComponent, StabledBy,
};
use crate::spatial::{GridKind, SharedGrid};

/// What the event that woke an observer takes away from the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gone {
    /// Nothing: a component was set or a relation added.
    Nothing,
    /// Its `Position`.
    Position,
    /// Its `(InFacet, _)`.
    Facet,
    /// Its `(ContainedIn, _)`.
    ContainedIn,
    /// Its `(EquippedBy, _)`.
    EquippedBy,
    /// Its `(HeldBy, _)`.
    HeldBy,
    /// Its `(RiddenBy, _)`.
    RiddenBy,
    /// Its `(StabledBy, _)`.
    StabledBy,
    /// Its `PlayerCharacter`.
    Character,
    /// Its `Barrier`.
    Barrier,
}

/// Facet entities and the facets they stand for.
pub(super) type Facets = Rc<[(Entity, Facet)]>;

/// Registers the observers that keep `grid` in step with the world (RFC-0033 §4.2).
pub(super) fn observe_grid(world: &World, grid: &SharedGrid, facets: &BTreeMap<Facet, Entity>) {
    let facets: Facets = facets.iter().map(|(&facet, &id)| (id, facet)).collect();
    let watch = |gone: Gone| {
        let grid = grid.share();
        let facets = Rc::clone(&facets);
        move |view: EntityView<'_>, (): ()| sync(&grid, view, &facets, gone)
    };

    world
        .observer::<flecs::OnSet, ()>()
        .with(Position::id())
        .each_entity(watch(Gone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with(Position::id())
        .each_entity(watch(Gone::Position));
    world
        .observer::<flecs::OnSet, ()>()
        .with(PlayerCharacter::id())
        .each_entity(watch(Gone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with(PlayerCharacter::id())
        .each_entity(watch(Gone::Character));
    world
        .observer::<flecs::OnAdd, ()>()
        .with(MobileTag::id())
        .each_entity(watch(Gone::Nothing));
    world
        .observer::<flecs::OnAdd, ()>()
        .with(ItemTag::id())
        .each_entity(watch(Gone::Nothing));
    world
        .observer::<flecs::OnAdd, ()>()
        .with(Barrier::id())
        .each_entity(watch(Gone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with(Barrier::id())
        .each_entity(watch(Gone::Barrier));
    macro_rules! relation {
        ($relation:ty, $gone:expr) => {
            world
                .observer::<flecs::OnAdd, ()>()
                .with((<$relation>::id(), flecs::Wildcard::ID))
                .each_entity(watch(Gone::Nothing));
            world
                .observer::<flecs::OnRemove, ()>()
                .with((<$relation>::id(), flecs::Wildcard::ID))
                .each_entity(watch($gone));
        };
    }
    relation!(InFacet, Gone::Facet);
    relation!(ContainedIn, Gone::ContainedIn);
    relation!(EquippedBy, Gone::EquippedBy);
    relation!(HeldBy, Gone::HeldBy);
    relation!(RiddenBy, Gone::RiddenBy);
    relation!(StabledBy, Gone::StabledBy);
}

/// Re-derives `view`'s grid entry, as if `gone` were already removed.
fn sync(grid: &SharedGrid, view: EntityView<'_>, facets: &[(Entity, Facet)], gone: Gone) {
    let Some(serial) = view.try_get::<&SerialComponent>(|s| s.0) else {
        return;
    };
    let entry = placement(view, facets, gone);
    let bars = gone != Gone::Barrier && view.owns(Barrier::id());
    let barred = entry.filter(|_| bars);
    grid.update(|grid| {
        grid.bar(serial, barred.map(|(_, facet, pos)| (facet, pos)));
        match entry {
            Some((kind, facet, pos)) => grid.insert(serial, kind, facet, pos),
            None => {
                grid.remove(serial);
            }
        }
    });
}

/// Where `view` belongs in the grid, if anywhere, as if `gone` were already removed.
fn placement(
    view: EntityView<'_>,
    facets: &[(Entity, Facet)],
    gone: Gone,
) -> Option<(GridKind, Facet, Point3D)> {
    let kept = |removed: Gone, has: bool| gone != removed && has;
    if kept(
        Gone::ContainedIn,
        view.has((ContainedIn::id(), flecs::Wildcard::ID)),
    ) || kept(
        Gone::EquippedBy,
        view.has((EquippedBy::id(), flecs::Wildcard::ID)),
    ) || kept(Gone::HeldBy, view.has((HeldBy::id(), flecs::Wildcard::ID)))
        || kept(
            Gone::RiddenBy,
            view.has((RiddenBy::id(), flecs::Wildcard::ID)),
        )
        || kept(
            Gone::StabledBy,
            view.has((StabledBy::id(), flecs::Wildcard::ID)),
        )
        || (gone != Gone::Character
            && view
                .try_get::<&PlayerCharacter>(|c| !c.online)
                .unwrap_or(false))
    {
        return None;
    }
    let kind = if view.has(MobileTag::id()) {
        GridKind::Mobile
    } else if view.has(ItemTag::id()) {
        GridKind::Item
    } else {
        return None;
    };
    if matches!(gone, Gone::Position | Gone::Facet) {
        return None;
    }
    let pos = view.try_get::<&Position>(|p| p.0)?;
    let target = view.target(InFacet::id(), 0)?.id();
    let facet = facets
        .iter()
        .find_map(|&(id, facet)| (id == target).then_some(facet))?;
    Some((kind, facet, pos))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use flecs_ecs::prelude::*;
    use uo_types::{Direction, Facet, Layer, Point3D, Serial};

    use crate::components::{
        ContainedIn, Creature, EquippedBy, HeldBy, InFacet, ItemTag, MobileTag, PlayerCharacter,
        Position, RiddenBy, StabledBy, Temper,
    };
    use crate::spatial::{GridKind, SpatialGrid};
    use crate::world::EcsrWorld;

    /// The grid computed from scratch, by a scan written apart from the observers: what the
    /// observers must keep the live grid equal to after every change.
    fn derived(w: &EcsrWorld) -> SpatialGrid {
        let mut grid = SpatialGrid::new();
        for (&serial, &id) in &w.by_serial {
            let view = w.world.entity_from_id(id);
            let away = view.has((ContainedIn::id(), flecs::Wildcard::ID))
                || view.has((EquippedBy::id(), flecs::Wildcard::ID))
                || view.has((HeldBy::id(), flecs::Wildcard::ID))
                || view.has((RiddenBy::id(), flecs::Wildcard::ID))
                || view.has((StabledBy::id(), flecs::Wildcard::ID))
                || view
                    .try_get::<&PlayerCharacter>(|c| !c.online)
                    .unwrap_or(false);
            let kind = if view.has(MobileTag::id()) {
                GridKind::Mobile
            } else if view.has(ItemTag::id()) {
                GridKind::Item
            } else {
                continue;
            };
            let facet = view.target(InFacet::id(), 0).and_then(|target| {
                w.facets
                    .iter()
                    .find_map(|(&facet, &fid)| (fid == target.id()).then_some(facet))
            });
            if let (false, Some(facet), Some(pos)) =
                (away, facet, view.try_get::<&Position>(|p| p.0))
            {
                grid.insert(serial, kind, facet, pos);
            }
        }
        grid
    }

    /// A removal alone is judged as if the component were gone: Flecs fires `OnRemove`
    /// while it is still readable, and no later event would correct the entry.
    #[test]
    fn a_removal_alone_moves_an_entity_out_of_or_into_the_grid() {
        let mut w = EcsrWorld::new();
        let here = Point3D::new(20, 20, 0);
        let rider = w
            .spawn_mobile("rider", None, Facet::Felucca, here, None)
            .expect("rider");
        let horse = w
            .spawn_mobile("horse", None, Facet::Felucca, here, Some(0x00C8))
            .expect("horse");
        let (rider_id, horse_id) = (w.by_serial[&rider], w.by_serial[&horse]);

        w.world
            .entity_from_id(horse_id)
            .add((RiddenBy::id(), rider_id));
        assert!(!w.grid().contains(horse), "ridden: out");
        w.world
            .entity_from_id(horse_id)
            .remove((RiddenBy::id(), rider_id));
        assert!(w.grid().contains(horse), "no longer ridden: back in");

        w.world.entity_from_id(horse_id).remove(Position::id());
        assert!(!w.grid().contains(horse), "no position: out");

        let facet = w.facets[&Facet::Felucca];
        w.world
            .entity_from_id(rider_id)
            .remove((InFacet::id(), facet));
        assert!(!w.grid().contains(rider), "no facet: out");
        assert_eq!(w.grid().to_grid(), derived(&w));

        // A despawn removes every component of a still-readable entity: the `OnRemove` of
        // `RiddenBy` alone would put a ridden horse back in.
        let horse = w
            .spawn_mobile("horse", None, Facet::Felucca, here, Some(0x00C8))
            .expect("horse");
        let walker = w
            .spawn_mobile("walker", None, Facet::Felucca, here, None)
            .expect("walker");
        let (horse_id, walker_id) = (w.by_serial[&horse], w.by_serial[&walker]);
        w.world
            .entity_from_id(horse_id)
            .add((RiddenBy::id(), walker_id));
        w.despawn(horse).expect("despawn");
        assert!(!w.grid().contains(horse), "despawned: out");
        assert_eq!(w.grid().to_grid(), derived(&w));
    }

    /// A world rebuilt from a snapshot indexes exactly what the live world does, with no
    /// pass of its own over the entities: ground mobiles and items in, contained, worn, held
    /// and ridden ones and offline characters out.
    #[test]
    fn a_restored_world_indexes_what_the_live_one_does() {
        let mut w = EcsrWorld::new();
        let here = Point3D::new(30, 30, 0);
        let f = Facet::Felucca;
        let walker = w
            .spawn_mobile("walker", None, f, here, None)
            .expect("walker");
        let rider = w.spawn_mobile("rider", None, f, here, None).expect("rider");
        let horse = w
            .spawn_mobile("horse", None, f, here, Some(0x00C8))
            .expect("horse");
        let calm = Creature {
            home: here,
            range: 5,
            temper: Temper::Calm,
            damage: None,
        };
        w.set_creature(horse, calm).expect("creature");
        w.tame(horse, rider).expect("tame");
        let mount_item = w.mount(rider, horse).expect("mount");
        let away = w.spawn_character(1, 0, "away", f, here).expect("character");
        let chest = w
            .spawn_ground_item("IronLongsword", f, here, 1, None)
            .expect("chest");
        let inside = w
            .spawn_ground_item("IronLongsword", f, here, 1, None)
            .expect("inside");
        w.put_in_container(inside, chest).expect("contain");
        let worn = w
            .spawn_ground_item("IronLongsword", f, here, 1, None)
            .expect("worn");
        w.equip_item(worn, walker, Layer::OneHanded).expect("equip");
        let held = w
            .spawn_ground_item("IronLongsword", f, here, 1, None)
            .expect("held");
        w.lift_item(walker, held).expect("lift");

        for (serial, indexed) in [
            (walker, true),
            (rider, true),
            (chest, true),
            (horse, false),
            (mount_item, false),
            (away, false),
            (inside, false),
            (worn, false),
            (held, false),
        ] {
            assert_eq!(w.grid().contains(serial), indexed, "live: {serial}");
        }
        let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
        assert_eq!(restored.grid(), w.grid());
        assert_eq!(restored.grid().len(), 3);
        assert_eq!(restored.grid().to_grid(), derived(&restored));
    }

    /// Despawning a rider without dismounting it first lets its horse go: Flecs drops the
    /// `(RiddenBy, rider)` pair, and the horse is back in the grid. With one `sync_grid` call
    /// per mutator, the horse stayed out of the grid until a restore indexed it; every caller
    /// (`delete_character`, `leave_world`) dismounts first to avoid that.
    #[test]
    fn a_horse_whose_rider_is_despawned_is_back_in_the_grid() {
        let mut w = EcsrWorld::new();
        let here = Point3D::new(30, 30, 0);
        let rider = w
            .spawn_mobile("rider", None, Facet::Felucca, here, None)
            .expect("rider");
        let horse = w
            .spawn_mobile("horse", None, Facet::Felucca, here, Some(0x00C8))
            .expect("horse");
        let calm = Creature {
            home: here,
            range: 5,
            temper: Temper::Calm,
            damage: None,
        };
        w.set_creature(horse, calm).expect("creature");
        w.tame(horse, rider).expect("tame");
        w.mount(rider, horse).expect("mount");
        assert!(!w.grid().contains(horse));

        w.despawn(rider).expect("despawn");
        assert_eq!(w.ridden_by(horse), None);
        assert!(w.grid().contains(horse), "the horse stays behind, in view");
        let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
        assert_eq!(restored.grid(), w.grid());
    }

    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(self.0 >> 33).unwrap_or(0) % n.max(1)
        }

        fn pick<T: Copy>(&mut self, of: &[T]) -> T {
            of[self.below(of.len())]
        }
    }

    const FACETS: [Facet; 2] = [Facet::Felucca, Facet::Trammel];
    const LAYERS: [Layer; 3] = [Layer::OneHanded, Layer::Helm, Layer::Backpack];

    /// Every change that moves an entity into, around or out of the grid, at random: after
    /// each one the observed grid equals the grid derived from scratch, and a restore of the
    /// world reads the same grid.
    #[test]
    fn observers_keep_the_grid_equal_to_a_scan() {
        for seed in [3_u64, 11, 2026] {
            let mut rng = Lcg(seed);
            let mut w = EcsrWorld::new();
            let (mut mobiles, mut items) = (Vec::<Serial>::new(), Vec::<Serial>::new());
            for step in 0..600 {
                let tile = |rng: &mut Lcg| {
                    let x = u16::try_from(10 + rng.below(40)).unwrap_or(10);
                    let y = u16::try_from(10 + rng.below(40)).unwrap_or(10);
                    Point3D::new(x, y, 0)
                };
                let any = |rng: &mut Lcg, list: &[Serial]| {
                    if list.is_empty() {
                        Serial::new(0x3FFF_0000)
                    } else {
                        list[rng.below(list.len())]
                    }
                };
                let (mobile, mobile2) = (any(&mut rng, &mobiles), any(&mut rng, &mobiles));
                let (item, item2) = (any(&mut rng, &items), any(&mut rng, &items));
                let facet = rng.pick(&FACETS);
                let pos = tile(&mut rng);
                match rng.below(17) {
                    0 => {
                        let body = rng.pick(&[None, Some(0x00C8_u16)]);
                        if let Ok(s) = w.spawn_mobile("m", None, facet, pos, body) {
                            mobiles.push(s);
                        }
                    }
                    1 => {
                        let slot = u8::try_from(rng.below(5)).unwrap_or(0);
                        if let Ok(s) = w.spawn_character(1, slot, "c", facet, pos) {
                            mobiles.push(s);
                        }
                    }
                    2 => {
                        if let Ok(s) = w.spawn_ground_item("IronLongsword", facet, pos, 1, None) {
                            items.push(s);
                        }
                    }
                    3 => {
                        if let Ok(s) = w.spawn_item("bag", None, Some(0x0E75)) {
                            items.push(s);
                        }
                    }
                    4 => {
                        let _ = w.put_in_container(item, item2);
                    }
                    5 => {
                        let _ = w.equip_item(item, mobile, rng.pick(&LAYERS));
                    }
                    6 => {
                        let _ = w.lift_item(mobile, item);
                    }
                    7 => {
                        let _ = w.drop_item_on_ground(mobile, item, facet, pos);
                    }
                    8 => {
                        let _ = w.drop_item_in_container(mobile, item, item2, None);
                    }
                    9 => {
                        let _ = w.rollback_held_item(mobile);
                    }
                    10 => {
                        let dir = rng.pick(&[Direction::North, Direction::East, Direction::South]);
                        let _ = w.move_mobile(mobile, dir, false);
                    }
                    11 => {
                        let _ = w.set_mobile_position(mobile, facet, pos);
                    }
                    12 => {
                        let _ = w.set_character_online(mobile, rng.below(2) == 0);
                    }
                    13 => {
                        let _ = w.place_item_on_ground(item, facet, pos);
                    }
                    14 => {
                        let calm = Creature {
                            home: pos,
                            range: 5,
                            temper: Temper::Calm,
                            damage: None,
                        };
                        if w.set_creature(mobile2, calm).is_ok() && w.tame(mobile2, mobile).is_ok()
                        {
                            let _ = w.mount(mobile, mobile2);
                        }
                        let _ = w.dismount(mobile);
                    }
                    15 => {
                        if let Ok(corpse) = w.kill(mobile) {
                            items.push(corpse);
                        }
                    }
                    _ => {
                        let target = if rng.below(2) == 0 { mobile } else { item };
                        let _ = w.despawn(target);
                    }
                }
                mobiles.retain(|&s| w.contains(s));
                items.retain(|&s| w.contains(s));
                assert_eq!(
                    w.grid().to_grid(),
                    derived(&w),
                    "seed {seed}, step {step}: the observed grid drifted from a scan"
                );
                if step % 100 == 99 {
                    let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
                    assert_eq!(
                        restored.grid(),
                        w.grid(),
                        "seed {seed}, step {step}: restore"
                    );
                }
            }
            assert!(
                !w.grid().is_empty(),
                "seed {seed}: the walk placed something"
            );
        }
    }
}
