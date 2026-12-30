//! Town guards (RFC-0027): called by a "guards" shout in a guarded area, they appear on the
//! criminal, kill it with one blow and leave once they have no one to fight.
//!
//! A guard is a creature with [`Temper::Guard`]: spawned, dressed and sent to attack through
//! logged commands (`SpawnCreature`, `GiveWornItem`, `Attack`), and dismissed through
//! `DespawnCreature`, so a replay sees the same guards come and go. When each guard leaves is
//! planner state, never saved: at boot every guard already in the world gets a full
//! [`GUARD_LINGER`].

use std::collections::BTreeMap;

use tracing::warn;
use uo_ecsr::MobileSnapshot;
use uo_ecsr::{CombatCmd, CreatureCmd, EcsrWorld, GameCommand, Temper};
use uo_types::{Facet, Layer, Point3D, Serial};

use crate::combat::MELEE_REACH;
use crate::law;
use crate::state::ShardState;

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
    GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: GUARD_NAME.to_string(),
        // Its temper says what it is.
        key: None,
        body: GUARD_BODY,
        hue: GUARD_HUE,
        facet,
        at,
        home: at,
        range: 0,
        temper: Temper::Guard,
        // A guard's blow takes every hit left (`combat`, RFC-0027), so it needs no stats of its own.
        stats: None,
    })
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

    /// Whether a guard is at `target` already: it fights it and has it within its reach. One who
    /// got away from its guard gets another, which comes onto its tile and strikes at once.
    fn hold(&self, world: &EcsrWorld, target: Serial) -> bool {
        let Some((facet, at)) = world.entity_placement(target) else {
            return false;
        };
        self.on_duty.keys().any(|&guard| {
            world.combatant(guard) == Some(target)
                && world.entity_placement(guard).is_some_and(|(there, pos)| {
                    there == facet && pos.chebyshev_distance(at) <= MELEE_REACH
                })
        })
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

impl ShardState {
    /// Whether guards that `caller` calls now near `mobile` would come for it (ModernUO
    /// `IsGuardCandidate`): a living criminal whose crime in a guarded area is fresh, or,
    /// inside a guarded area, a murderer, each seen at it by `caller`, someone the law holds a
    /// charge against, or an aggressive creature. Never a guard.
    pub(crate) fn guard_candidate(&self, caller: Serial, mobile: Serial) -> bool {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return false;
        };
        let alive = self.world.dead(mobile).is_none()
            && self
                .world
                .vitals_of(mobile)
                .is_ok_and(|vitals| vitals.hits > 0);
        if !alive
            || is_guard(&self.world, mobile)
            || law::is_labyrinth_facet(&self.world, snapshot.facet)
        {
            return false;
        }
        if self.law.is_callable(mobile, self.tick)
            && self.law.knows_criminal(caller, mobile, self.tick)
        {
            return true;
        }
        self.always_callable(caller, &snapshot)
            || (self.law.is_charged(mobile, self.tick)
                && law::guarded(&self.config.guarded, snapshot.facet, snapshot.pos))
    }

    /// Whether `caller` can call guards on `mobile` for as long as it stays in a guarded area:
    /// someone it saw murder, or an aggressive creature, there. Never inside the Labyrinth (RFC-0033 inv. 5).
    pub(crate) fn always_callable(&self, caller: Serial, mobile: &MobileSnapshot) -> bool {
        !law::is_labyrinth_facet(&self.world, mobile.facet)
            && law::guarded(&self.config.guarded, mobile.facet, mobile.pos)
            && (law::knows_murderer(&self.world, caller, mobile.serial)
                || self
                    .world
                    .creature(mobile.serial)
                    .is_some_and(|creature| creature.temper == Temper::Aggressive))
    }

    /// `caller` shouted "guards" (RFC-0027). Alive and in a guarded area outside the Labyrinth,
    /// it brings a guard onto every guard candidate within [`law::GUARD_CALL_RANGE`] tiles
    /// ([`Self::guard_candidate`]), by serial, unless one is at it already or it is hidden: a
    /// guard finds nobody it cannot see, and what the law holds against it stands.
    pub(crate) async fn call_guards(&mut self, caller: Serial) {
        let Ok(me) = self.world.mobile_snapshot(caller) else {
            return;
        };
        if self.world.dead(caller).is_some()
            || law::is_labyrinth_facet(&self.world, me.facet)
            || !law::guarded(&self.config.guarded, me.facet, me.pos)
        {
            return;
        }
        let candidates: Vec<Serial> = self
            .world
            .mobiles_in_range(me.facet, me.pos, law::GUARD_CALL_RANGE)
            .into_iter()
            .filter(|&mobile| self.guard_candidate(caller, mobile))
            .filter(|&mobile| self.world.hidden(mobile).is_none())
            .filter(|&mobile| !self.guards.hold(&self.world, mobile))
            .collect();
        for target in candidates {
            self.law.called(target);
            self.dispatch_guard(target).await;
            self.tell_guards_cannot_be_called(target).await;
        }
    }

    /// Brings a guard onto `target`'s tile, dressed in plate with a halberd, shows it, and
    /// sets it on `target` (`SpawnCreature`, `GiveWornItem`, `Attack`).
    pub(crate) async fn dispatch_guard(&mut self, target: Serial) {
        let Ok(prey) = self.world.mobile_snapshot(target) else {
            return;
        };
        let Ok(Some(guard)) = self.apply_command(spawn_command(prey.facet, prey.pos)) else {
            warn!(%target, "no guard could be brought");
            return;
        };
        for command in dress_commands(guard) {
            if let Err(rejection) = self.apply_command(command) {
                warn!(%guard, ?rejection, "guard not dressed");
            }
        }
        self.guards.arrived(guard);
        self.announce_arrival(guard).await;
        if let Err(rejection) = self.apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: guard,
            target: Some(target),
        })) {
            warn!(%guard, %target, ?rejection, "guard did not attack");
        }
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
            content: crate::Content::test_embedded(),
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
