//! Tamed creatures (RFC-0032 §1): a pet goes where its order sends it.
//!
//! The wander planner leaves a pet alone; this one moves it. A pet told to follow someone
//! (its master, once tamed) walks straight towards them, one step every
//! [`creatures::STEP_PERIOD`] ticks, running every [`creatures::RUN_PERIOD`] ticks when it has
//! fallen [`RUN_DISTANCE`] tiles behind, and stops [`FOLLOW_DISTANCE`] tiles from them. It
//! waits while the one it follows is out of sight (offline, on another facet or past
//! [`FOLLOW_RANGE`]). A pet that fights is moved by the combat planner. Like the other
//! planners it only decides: the steps are `Move` commands, and nothing here is saved.

use std::collections::BTreeMap;

use uo_ecsr::{EcsrWorld, PetOrder};
use uo_types::Serial;

use crate::combat;
use crate::creatures::{self, Step};

/// How near, in tiles, a pet stays to the one it follows.
pub(crate) const FOLLOW_DISTANCE: u16 = 1;
/// How far behind, in tiles, a pet runs to catch up.
pub(crate) const RUN_DISTANCE: u16 = 4;
/// How far, in tiles, a pet still sees the one it follows.
pub(crate) const FOLLOW_RANGE: u16 = 18;

/// The pet planner: when each walking pet steps next, by serial.
#[derive(Debug, Default)]
pub(crate) struct Pets {
    next_step: BTreeMap<Serial, u64>,
}

impl Pets {
    /// The steps due at `tick`, one per pet at most, by ascending serial.
    pub(crate) fn due(&mut self, world: &EcsrWorld, tick: u64) -> Vec<Step> {
        let pets = world.pets();
        self.next_step
            .retain(|serial, _| pets.binary_search_by_key(serial, |(pet, _)| *pet).is_ok());
        let mut steps = Vec::new();
        for (pet, _master) in pets {
            if world.combatant(pet).is_some() || world.dead(pet).is_some() {
                continue;
            }
            let Some(PetOrder::Follow(target)) = world.pet_order(pet) else {
                self.next_step.remove(&pet);
                continue;
            };
            let Ok(me) = world.mobile_snapshot(pet) else {
                continue;
            };
            if world.vitals_of(pet).is_ok_and(|vitals| vitals.hits == 0) {
                continue;
            }
            // An offline character keeps its place but leaves the spatial grid.
            let in_sight = world
                .mobiles_in_range(me.facet, me.pos, FOLLOW_RANGE)
                .contains(&target);
            let Some(them) = world
                .mobile_snapshot(target)
                .ok()
                .filter(|_| in_sight && target != pet)
            else {
                self.next_step.remove(&pet);
                continue;
            };
            let distance = them.pos.chebyshev_distance(me.pos);
            if distance <= FOLLOW_DISTANCE {
                self.next_step.remove(&pet);
                continue;
            }
            let next = self.next_step.entry(pet).or_insert(tick);
            if tick < *next {
                continue;
            }
            let running = distance >= RUN_DISTANCE;
            *next = tick
                + if running {
                    creatures::RUN_PERIOD
                } else {
                    creatures::STEP_PERIOD
                };
            if let Some(direction) = combat::toward(me.pos, them.pos) {
                steps.push(Step {
                    mobile: pet,
                    direction,
                    running,
                });
            }
        }
        steps
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_ecsr::{Creature, Temper};
    use uo_types::{Direction, Facet, Point3D};

    fn world_with_pet(gap: u16) -> (EcsrWorld, Serial, Serial) {
        let mut world = EcsrWorld::new();
        let home = Point3D::new(100, 100, 0);
        let ann = world
            .spawn_mobile("Ann".to_string(), None, Facet::Felucca, home, None)
            .expect("Ann");
        let dog = world
            .spawn_mobile(
                "a dog".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100 + gap, 100, 0),
                Some(0x00D9),
            )
            .expect("dog");
        world
            .set_creature(
                dog,
                Creature {
                    home,
                    range: 4,
                    temper: Temper::Calm,
                    damage: None,
                },
            )
            .expect("dog is a creature");
        world.tame(dog, ann).expect("Ann tames the dog");
        (world, ann, dog)
    }

    #[test]
    fn a_pet_walks_to_its_master_and_runs_when_far_behind() {
        let (world, _ann, dog) = world_with_pet(3);
        let mut pets = Pets::default();
        assert_eq!(
            pets.due(&world, 10),
            vec![Step {
                mobile: dog,
                direction: Direction::West,
                running: false,
            }]
        );
        assert!(
            pets.due(&world, 11).is_empty(),
            "it walks every step period"
        );
        assert_eq!(pets.due(&world, 10 + creatures::STEP_PERIOD).len(), 1);

        let (world, _ann, dog) = world_with_pet(6);
        let mut pets = Pets::default();
        assert_eq!(
            pets.due(&world, 10),
            vec![Step {
                mobile: dog,
                direction: Direction::West,
                running: true,
            }]
        );
    }

    #[test]
    fn a_pet_next_to_its_master_or_told_to_stay_does_not_move() {
        let (world, _ann, _dog) = world_with_pet(1);
        assert!(Pets::default().due(&world, 10).is_empty());

        let (mut world, _ann, dog) = world_with_pet(5);
        world
            .set_pet_order(dog, PetOrder::Stay)
            .expect("the dog is a pet");
        assert!(Pets::default().due(&world, 10).is_empty());
    }

    #[test]
    fn a_pet_waits_while_its_master_is_out_of_sight() {
        let (world, _ann, _dog) = world_with_pet(FOLLOW_RANGE + 1);
        assert!(Pets::default().due(&world, 10).is_empty());
    }
}
