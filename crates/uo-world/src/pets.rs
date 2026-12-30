//! Tamed creatures (RFC-0032 §1, §3): a pet goes where its order sends it, and its master
//! gives orders by speech.
//!
//! The wander planner leaves a pet alone; this one moves it. A pet told to follow someone
//! walks straight towards them, one step every [`creatures::STEP_PERIOD`] ticks, running every
//! [`creatures::RUN_PERIOD`] ticks when it has fallen [`RUN_DISTANCE`] tiles behind, and stops
//! [`FOLLOW_DISTANCE`] tiles from them. A guarding pet, and one whose attack is over, follows
//! its master; a guarding pet also attacks whoever fights its master. A pet waits while the one
//! it follows is out of sight (offline, on another facet or past [`FOLLOW_RANGE`]). A pet that
//! fights is moved by the combat planner. Like the other planners it only decides: the steps
//! are `Move` commands, the guard's attack is `Attack`, and nothing here is saved.
//!
//! A living master's speech orders its pets within [`ORDER_RANGE`]: `all <order>` every one,
//! `<name> <order>` the pets of that name. `follow me`, `come`, `guard`, `guard me`, `stay` and
//! `stop` are given at once (`OrderPet`); `kill`, `attack` and `follow` ask for a target first;
//! `<name> release` lets the pet go (`ReleasePet`). Ordering an attack is the master's attack
//! for the law. No pet attacks someone knocked out (RFC-0043 §3).

use std::collections::{BTreeMap, BTreeSet};

use uo_ecsr::{CombatCmd, CreatureCmd, EcsrWorld, GameCommand, MobileSnapshot, PetOrder};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::{Facet, Point3D, Serial};

use crate::creatures::{self, Step};
use crate::targeting::{Picked, Purpose};
use crate::threat::threat_of;
use crate::words;
use crate::{combat, state::ShardState};

/// How near, in tiles, a pet stays to the one it follows.
pub(crate) const FOLLOW_DISTANCE: u16 = 1;
/// How far behind, in tiles, a pet runs to catch up.
pub(crate) const RUN_DISTANCE: u16 = 4;
/// How far, in tiles, a pet still sees the one it follows.
pub(crate) const FOLLOW_RANGE: u16 = 18;
/// How far, in tiles, a pet hears its master's orders (ModernUO `RangePerception`).
pub(crate) const ORDER_RANGE: u16 = 14;
/// How near its master, in tiles, a pet must stand to go with it through a portal, a rift or
/// the floor's expulsion (ModernUO `BaseCreature.TeleportPets`, range 3).
pub(crate) const TRAVEL_RANGE: u16 = 3;
/// How far, in tiles, a guarding pet sees who fights its master.
pub(crate) const GUARD_RANGE: u16 = 10;

/// Whom a pet with `order` walks after: the one it follows, or its master while it guards or
/// once its attack is over. A pet told to stay or stop stands still.
fn leader(order: PetOrder, master: Serial) -> Option<Serial> {
    match order {
        PetOrder::Follow(target) => Some(target),
        PetOrder::Guard | PetOrder::Attack(_) => Some(master),
        PetOrder::Stay | PetOrder::Stop => None,
    }
}

/// The attacks guarding pets start: each guarding pet that is not fighting turns on the most
/// dangerous mobile (RFC-0051) within [`GUARD_RANGE`] that fights its master. By ascending pet.
pub(crate) fn guard_attacks(content: &crate::Content, world: &EcsrWorld) -> Vec<(Serial, Serial)> {
    let mut attacks = Vec::new();
    for (pet, master) in world.pets() {
        if world.pet_order(pet) != Some(PetOrder::Guard)
            || world.put_away(pet)
            || world.combatant(pet).is_some()
            || world.dead(pet).is_some()
            || world.dead(master).is_some()
        {
            continue;
        }
        let Ok(me) = world.mobile_snapshot(pet) else {
            continue;
        };
        let near = world.mobiles_in_range(me.facet, me.pos, GUARD_RANGE);
        let foes = near.into_iter().filter(|&other| {
            other != pet
                && world.combatant(other) == Some(master)
                && world.dead(other).is_none()
                && world.vitals_of(other).is_ok_and(|vitals| vitals.hits > 0)
        });
        // The lowest serial on a tie.
        let foe = foes.max_by_key(|&foe| (threat_of(content, world, foe), std::cmp::Reverse(foe)));
        if let Some(foe) = foe {
            attacks.push((pet, foe));
        }
    }
    attacks
}

/// What a master's speech asks of its pets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spoken {
    /// "me siga", "venha", "follow me", "come".
    FollowMe,
    /// "siga", "follow": whom is asked with a target.
    Follow,
    /// "proteja", "me proteja", "guard".
    Guard,
    /// "ataque", "mate", "kill": whom is asked with a target.
    Attack,
    /// "fique", "stay".
    Stay,
    /// "pare", "stop".
    Stop,
    /// "fique livre", "release" (only to a pet by name).
    Release,
}

/// The order phrases as [`words::plain`] writes them: to one pet and to all of them.
pub(crate) const PHRASES: &[(Spoken, &[&str])] = &[
    (
        Spoken::FollowMe,
        &[
            "me siga",
            "me sigam",
            "siga-me",
            "sigam-me",
            "vem",
            "venha",
            "venham",
            "follow me",
            "come",
        ],
    ),
    (Spoken::Follow, &["siga", "sigam", "follow"]),
    (
        Spoken::Guard,
        &[
            "me proteja",
            "me protejam",
            "proteja",
            "protejam",
            "me guarde",
            "me guardem",
            "guarde",
            "guardem",
            "guard me",
            "guard",
        ],
    ),
    (
        Spoken::Attack,
        &[
            "ataca", "ataque", "ataquem", "mata", "mate", "matem", "attack", "kill",
        ],
    ),
    (Spoken::Stay, &["fica", "fique", "fiquem", "stay"]),
    (Spoken::Stop, &["pare", "parem", "stop"]),
    (Spoken::Release, &["fique livre", "fica livre", "release"]),
];

/// Reads an order from speech: `None` for every pet (`todos ...`) or the name it starts with, as
/// [`words::plain`] writes it, and the order. Anything else is no order.
pub(crate) fn parse_order(text: &str) -> Option<(Option<String>, Spoken)> {
    let said = words::plain(text.trim());
    // The longest phrase wins: "me siga" over "siga".
    let (_, head, spoken) = PHRASES
        .iter()
        .flat_map(|&(spoken, phrases)| phrases.iter().map(move |&phrase| (phrase, spoken)))
        .filter_map(|(phrase, spoken)| {
            let head = said.strip_suffix(phrase)?;
            (head.is_empty() || head.ends_with(' ')).then_some((phrase.len(), head, spoken))
        })
        .max_by_key(|&(length, _, _)| length)?;
    // "Rex, venha" calls Rex.
    match head.trim_end_matches([' ', ',']) {
        "" => None,
        "todos" | "todas" | "all" => (spoken != Spoken::Release).then_some((None, spoken)),
        name => Some((Some(name.to_string()), spoken)),
    }
}

/// Whether the pet called `name` answers to `called` (as [`words::plain`] writes it): its whole
/// name, or its name without the article it starts with.
pub(crate) fn answers_to(name: &str, called: &str) -> bool {
    let name = words::plain(name);
    name == called || words::without_article(&name) == words::without_article(called)
}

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
        for (pet, master) in pets {
            if world.combatant(pet).is_some() || world.dead(pet).is_some() || world.put_away(pet) {
                continue;
            }
            let Some(target) = world.pet_order(pet).and_then(|order| leader(order, master)) else {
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

impl ShardState {
    /// `master` just walked through a portal from `from`: the pets beside it go with it, except
    /// one that somebody holds, which takes no step (RFC-0041 §3). That one stays where it is, in
    /// the hold, and its master hears so.
    pub(crate) async fn lead_pets(&mut self, master: Serial, from: (Facet, Point3D)) {
        let Ok(now) = self.world.mobile_snapshot(master) else {
            return;
        };
        for pet in self.pets_beside(master, from) {
            if self.world.grappled_by(pet.serial).is_some() {
                let why = format!("Alguém segura {}, que fica para trás.", pet.name);
                self.tell_mobile(master, &why).await;
                continue;
            }
            self.send_pet(&pet, now.facet, now.pos).await;
        }
    }

    /// `master` was just put somewhere else from `from` (the floor's expulsion, a new offering at
    /// the monument, ground that is no more): the pets beside it go with it, out of any hold, as
    /// their master is.
    pub(crate) async fn bring_pets(&mut self, master: Serial, from: (Facet, Point3D)) {
        let Ok(now) = self.world.mobile_snapshot(master) else {
            return;
        };
        for pet in self.pets_beside(master, from) {
            self.send_pet(&pet, now.facet, now.pos).await;
        }
    }

    /// `master`'s living pets that follow or guard it within [`TRAVEL_RANGE`] of `from`, where it
    /// stood until now. A ridden mount is not among them: it goes as the rider's mount item.
    fn pets_beside(&self, master: Serial, from: (Facet, Point3D)) -> Vec<MobileSnapshot> {
        let beside = |&pet: &Serial| {
            let order = self.world.pet_order(pet);
            order.and_then(|order| leader(order, master)) == Some(master)
                && !self.world.put_away(pet)
                && self.world.dead(pet).is_none()
        };
        let pets = self.world.pets_of(master).into_iter().filter(beside);
        pets.filter_map(|pet| self.world.mobile_snapshot(pet).ok())
            .filter(|it| it.facet == from.0 && it.pos.chebyshev_distance(from.1) <= TRAVEL_RANGE)
            .collect()
    }

    /// The floor on `floor` just closed: every living pet still on it goes to `to` on
    /// `to_facet`, where its players went (logged `Teleport`s). [`Self::bring_pets`] took those
    /// beside their master; these were told to stay, were out of its reach, or have a master
    /// who is logged out or on another floor, and nobody could come back for them.
    pub(crate) async fn cast_out_pets(&mut self, floor: Facet, to_facet: Facet, to: Point3D) {
        for (pet, _) in self.world.pets() {
            let Ok(before) = self.world.mobile_snapshot(pet) else {
                continue;
            };
            if before.facet != floor || self.world.put_away(pet) || self.world.dead(pet).is_some() {
                continue;
            }
            self.send_pet(&before, to_facet, to).await;
        }
    }

    /// Every living pet of `master` that has nothing to stand on comes to its side: no order
    /// would reach it, and it could not take a step ([`Self::over_nothing`]).
    pub(crate) async fn pull_out_pets(&mut self, master: Serial) {
        let Ok(now) = self.world.mobile_snapshot(master) else {
            return;
        };
        for pet in self.world.pets_of(master) {
            if self.world.put_away(pet)
                || self.world.dead(pet).is_some()
                || self.over_nothing(pet).is_none()
            {
                continue;
            }
            if let Ok(before) = self.world.mobile_snapshot(pet) {
                self.send_pet(&before, now.facet, now.pos).await;
            }
        }
    }

    /// Puts the pet that stands as `before` at `to` on `facet` (a logged `Teleport`), and shows
    /// the change to whoever saw it go or sees it come. Its fight stays behind: a pet with a foe
    /// on another map follows nobody, and two pets cast out together would go on with theirs on
    /// the plaza, a crime there.
    async fn send_pet(&mut self, before: &MobileSnapshot, facet: Facet, to: Point3D) {
        let mobile = before.serial;
        let saw: BTreeSet<SessionId> = self.sessions_seeing(before).into_iter().collect();
        let go = GameCommand::Teleport { mobile, facet, to };
        if self.apply_command(go).is_ok() {
            if self.world.combatant(mobile).is_some() {
                let target = None;
                let _ =
                    self.apply_command(GameCommand::Combat(CombatCmd::Attack { mobile, target }));
            }
            self.show_change(mobile, &saw).await;
        }
    }

    /// `master`'s pets that hear its speech: living, on its facet within [`ORDER_RANGE`], and
    /// all of them or those answering to `name`. By ascending serial.
    pub(crate) fn pets_hearing(&self, master: Serial, name: Option<&str>) -> Vec<Serial> {
        let Ok(me) = self.world.mobile_snapshot(master) else {
            return Vec::new();
        };
        self.world
            .pets_of(master)
            .into_iter()
            .filter(|&pet| {
                self.world.dead(pet).is_none()
                    && !self.world.put_away(pet)
                    && self.world.mobile_snapshot(pet).is_ok_and(|it| {
                        it.facet == me.facet
                            && it.pos.chebyshev_distance(me.pos) <= ORDER_RANGE
                            && name.is_none_or(|name| answers_to(&it.name, name))
                    })
            })
            .collect()
    }

    /// `master` orders `pets` (RFC-0032 §3), which obey at once or once it picks a target. It told
    /// `one` of them, or all in earshot.
    pub(crate) async fn order_pets(
        &mut self,
        session: SessionId,
        master: Serial,
        pets: Vec<Serial>,
        one: bool,
        spoken: Spoken,
    ) {
        let Some(&first) = pets.first() else {
            return;
        };
        let order = match spoken {
            Spoken::FollowMe => PetOrder::Follow(master),
            Spoken::Guard => PetOrder::Guard,
            Spoken::Stay => PetOrder::Stay,
            Spoken::Stop => PetOrder::Stop,
            Spoken::Release => {
                let released: std::collections::BTreeSet<Serial> = pets
                    .into_iter()
                    .filter(|&pet| {
                        self.apply_command(GameCommand::Creature(CreatureCmd::ReleasePet {
                            master,
                            pet,
                        }))
                        .is_ok()
                    })
                    .collect();
                self.refresh_notoriety(&released).await;
                return;
            }
            Spoken::Follow | Spoken::Attack => {
                let attack = spoken == Spoken::Attack;
                let pet = one.then_some(first);
                let flags = if attack {
                    TargetFlags::Harmful
                } else {
                    TargetFlags::Neutral
                };
                self.ask_target(session, Purpose::PetOrder { attack, pet }, flags, false)
                    .await;
                return;
            }
        };
        for pet in pets {
            let _ = self.apply_command(GameCommand::Creature(CreatureCmd::OrderPet {
                master,
                pet,
                order,
            }));
        }
    }

    /// The master picked whom its pets follow or attack: `pet` alone, or every pet in earshot
    /// when it spoke to all of them.
    pub(crate) async fn pet_order_target(
        &mut self,
        session: SessionId,
        attack: bool,
        pet: Option<Serial>,
        picked: Picked,
    ) {
        let Some(&master) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        if self.world.dead(master).is_some() || self.world.mobile_snapshot(target).is_err() {
            return;
        }
        let pets = match pet {
            Some(pet) => self
                .pets_hearing(master, None)
                .into_iter()
                .filter(|&p| p == pet)
                .collect(),
            None => self.pets_hearing(master, None),
        };
        let order = if attack {
            PetOrder::Attack(target)
        } else {
            PetOrder::Follow(target)
        };
        if attack && self.world.downed(target).is_some() {
            self.tell(session, "Your pets leave alone whoever is knocked out.")
                .await;
            return;
        }
        let mut obeyed = false;
        for pet in pets {
            if pet == target {
                continue;
            }
            obeyed |= self
                .apply_command(GameCommand::Creature(CreatureCmd::OrderPet {
                    master,
                    pet,
                    order,
                }))
                .is_ok();
        }
        if attack && obeyed {
            self.harm(master, target).await;
        }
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
    fn a_guarding_pet_and_one_whose_attack_is_over_follow_their_master() {
        let (mut world, ann, dog) = world_with_pet(3);
        world
            .set_pet_order(dog, PetOrder::Guard)
            .expect("the dog is a pet");
        assert_eq!(Pets::default().due(&world, 10).len(), 1);
        world
            .set_pet_order(dog, PetOrder::Attack(ann))
            .expect("the dog is a pet");
        assert_eq!(Pets::default().due(&world, 10).len(), 1);
        world
            .set_pet_order(dog, PetOrder::Stop)
            .expect("the dog is a pet");
        assert!(Pets::default().due(&world, 10).is_empty());
    }

    #[test]
    fn a_guarding_pet_attacks_whoever_fights_its_master() {
        let (mut world, ann, dog) = world_with_pet(1);
        let bob = world
            .spawn_mobile(
                "Bob".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(102, 100, 0),
                None,
            )
            .expect("Bob");
        world
            .set_combatant(bob, Some(ann))
            .expect("Bob attacks Ann");
        assert!(
            guard_attacks(crate::Content::test_embedded(), &world).is_empty(),
            "the dog only follows"
        );
        world
            .set_pet_order(dog, PetOrder::Guard)
            .expect("the dog is a pet");
        assert_eq!(
            guard_attacks(crate::Content::test_embedded(), &world),
            vec![(dog, bob)]
        );
        world
            .set_combatant(dog, Some(bob))
            .expect("the dog fights Bob");
        assert!(
            guard_attacks(crate::Content::test_embedded(), &world).is_empty(),
            "it already fights"
        );
    }

    #[test]
    fn speech_orders_name_all_pets_or_one_by_name() {
        for (text, spoken) in [
            ("Todos me sigam", Spoken::FollowMe),
            ("todos venham", Spoken::FollowMe),
            ("todos sigam", Spoken::Follow),
            ("todas me protejam", Spoken::Guard),
            ("todos ataquem", Spoken::Attack),
            ("todos fiquem", Spoken::Stay),
            ("todos parem", Spoken::Stop),
        ] {
            assert_eq!(parse_order(text), Some((None, spoken)), "{text}");
        }
        assert_eq!(
            parse_order("Trovão me siga"),
            Some((Some("trovao".to_string()), Spoken::FollowMe))
        );
        assert_eq!(
            parse_order("Rex, fique livre"),
            Some((Some("rex".to_string()), Spoken::Release)),
            "the longest phrase wins"
        );
        assert_eq!(parse_order("todos vão embora"), None);
        assert_eq!(parse_order("todos fiquem livres"), None);
        assert!(answers_to("Trovão", "trovao"));
        assert!(answers_to("um cavalo", "cavalo"));
        assert!(answers_to("uma lhama de carga", "lhama de carga"));
        assert_eq!(parse_order("all follow me"), Some((None, Spoken::FollowMe)));
        assert_eq!(parse_order("All Come"), Some((None, Spoken::FollowMe)));
        assert_eq!(parse_order("all follow"), Some((None, Spoken::Follow)));
        assert_eq!(parse_order("all guard me"), Some((None, Spoken::Guard)));
        assert_eq!(parse_order("all kill"), Some((None, Spoken::Attack)));
        assert_eq!(
            parse_order(" Rex attack "),
            Some((Some("rex".to_string()), Spoken::Attack))
        );
        assert_eq!(
            parse_order("a horse release"),
            Some((Some("a horse".to_string()), Spoken::Release))
        );
        assert_eq!(parse_order("all release"), None, "release names one pet");
        assert_eq!(parse_order("stay"), None, "an order names its pets");
        assert_eq!(parse_order("all unstoppable"), None);
        assert_eq!(parse_order("hello there"), None);
        assert!(answers_to("a horse", "horse"));
        assert!(answers_to("an ostard", "an ostard"));
        assert!(answers_to("Rex", "rex"));
        assert!(!answers_to("a horse", "dog"));
    }

    #[test]
    fn a_pet_waits_while_its_master_is_out_of_sight() {
        let (world, _ann, _dog) = world_with_pet(FOLLOW_RANGE + 1);
        assert!(Pets::default().due(&world, 10).is_empty());
    }
}
