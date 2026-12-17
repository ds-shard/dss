//! Town guards (RFC-0027): called by a "guards" shout in a guarded area, they appear on the
//! criminal, kill it with one blow and leave once they have no one to fight.
//!
//! A guard is a creature with [`Temper::Guard`]: spawned, dressed and sent to attack through
//! logged commands (`SpawnCreature`, `GiveWornItem`, `Attack`), and dismissed through
//! `DespawnCreature`, so a replay sees the same guards come and go. When each guard leaves is
//! planner state, never saved: at boot every guard already in the world gets a full
//! [`GUARD_LINGER`].

use std::collections::BTreeMap;

use uo_ecsr::{EcsrWorld, GameCommand, Temper};
use uo_types::{Facet, Layer, Point3D, Serial};

/// Ticks a guard stays with no one to fight before it leaves: 10 seconds.
pub(crate) const GUARD_LINGER: u64 = 200;
/// What a guard is called.
pub(crate) const GUARD_NAME: &str = "a guard";
/// A guard's body: a man.
const GUARD_BODY: u16 = 0x0190;
/// A guard's skin hue.
const GUARD_HUE: u16 = 0x83EA;
/// What a guard wears: full platemail and a halberd.
const GUARD_GEAR: [(Layer, u16); 7] = [
    (Layer::InnerTorso, 0x1415),
    (Layer::Pants, 0x1411),
    (Layer::Arms, 0x1410),
    (Layer::Gloves, 0x1414),
    (Layer::Neck, 0x1413),
    (Layer::Helm, 0x1412),
    (Layer::TwoHanded, 0x143E),
];

/// The command that brings a guard onto `at`, on `facet`. It stays where it stands.
pub(crate) fn spawn_command(facet: Facet, at: Point3D) -> GameCommand {
    GameCommand::SpawnCreature {
        name: GUARD_NAME.to_string(),
        body: GUARD_BODY,
        hue: GUARD_HUE,
        facet,
        at,
        home: at,
        range: 0,
        temper: Temper::Guard,
        // A guard's blow takes every hit left (`combat`, RFC-0027), so it needs no stats of its own.
        stats: None,
    }
}

/// The commands that dress `guard` in its plate and halberd.
pub(crate) fn dress_commands(guard: Serial) -> Vec<GameCommand> {
    GUARD_GEAR
        .into_iter()
        .map(|(layer, graphic)| GameCommand::GiveWornItem {
            mobile: guard,
            layer,
            graphic,
            hue: 0,
        })
        .collect()
}

/// Whether `mobile` is a guard.
pub(crate) fn is_guard(world: &EcsrWorld, mobile: Serial) -> bool {
    world
        .creature(mobile)
        .is_some_and(|creature| creature.temper == Temper::Guard)
}

/// The guard planner: the guards on duty, each with the tick it leaves at once it has no one
/// to fight (`None` while it fights).
#[derive(Debug, Default)]
pub(crate) struct Guards {
    on_duty: BTreeMap<Serial, Option<u64>>,
    /// Whether the guards already in the world (from a save) are on duty.
    found: bool,
}

impl Guards {
    /// `guard` arrived to fight.
    pub(crate) fn arrived(&mut self, guard: Serial) {
        self.on_duty.insert(guard, None);
    }

    /// The guards that leave at `tick`, by serial: each one with no combatant for
    /// [`GUARD_LINGER`] ticks, and each one gone already is forgotten. The first call puts
    /// the guards already in the world on duty.
    pub(crate) fn dismissed(&mut self, world: &EcsrWorld, tick: u64) -> Vec<Serial> {
        if !self.found {
            self.found = true;
            for (mobile, creature) in world.creatures() {
                if creature.temper == Temper::Guard {
                    self.on_duty.entry(mobile).or_insert(None);
                }
            }
        }
        let mut leaving = Vec::new();
        self.on_duty.retain(|&guard, leaves| {
            if !world.contains(guard) {
                return false;
            }
            if world.combatant(guard).is_some() {
                *leaves = None;
                return true;
            }
            let at = *leaves.get_or_insert(tick + GUARD_LINGER);
            if tick >= at {
                leaving.push(guard);
                return false;
            }
            true
        });
        leaving
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::command::{self, CommandRules};

    fn run(world: &mut EcsrWorld, command: &GameCommand) -> Option<Serial> {
        let rules = CommandRules {
            terrain: None,
            spawn: (Facet::Felucca, Point3D::new(1, 1, 0)),
            tick: 0,
        };
        command::execute(world, rules, command).expect("applied")
    }

    #[test]
    fn a_guard_is_dressed_and_leaves_after_it_stops_fighting() {
        let mut world = EcsrWorld::new();
        let at = Point3D::new(1495, 1629, 10);
        let thief = world
            .spawn_mobile("Thief", None, Facet::Felucca, at, Some(0x190))
            .expect("thief");
        let guard = run(&mut world, &spawn_command(Facet::Felucca, at)).expect("a guard");
        for dress in dress_commands(guard) {
            run(&mut world, &dress);
        }
        assert!(is_guard(&world, guard));
        assert_eq!(world.worn_items(guard).expect("worn").len(), 7);
        world.set_combatant(guard, Some(thief)).expect("attack");

        let mut guards = Guards::default();
        guards.arrived(guard);
        assert!(guards.dismissed(&world, 0).is_empty(), "it fights");
        world.set_combatant(guard, None).expect("done");
        assert!(guards.dismissed(&world, 10).is_empty());
        assert!(guards.dismissed(&world, 10 + GUARD_LINGER - 1).is_empty());
        assert_eq!(guards.dismissed(&world, 10 + GUARD_LINGER), vec![guard]);
        assert!(guards.dismissed(&world, 10 + GUARD_LINGER).is_empty());
    }

    #[test]
    fn guards_from_a_save_are_put_on_duty() {
        let mut world = EcsrWorld::new();
        let guard = run(
            &mut world,
            &spawn_command(Facet::Felucca, Point3D::new(1495, 1629, 10)),
        )
        .expect("a guard");
        let mut guards = Guards::default();
        assert!(guards.dismissed(&world, 100).is_empty());
        assert_eq!(guards.dismissed(&world, 100 + GUARD_LINGER), vec![guard]);
    }
}
