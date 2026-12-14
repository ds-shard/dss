//! RFC-0008 invariants 1 and 3 for the fact stream of `EcsrWorld`.
//!
//! A deterministic pseudo-random walk drives every public mutator (valid and invalid calls
//! alike) on a recording world. Invariant 3: each successful mutation emits at least one fact.
//! Invariant 1: a world restored from an earlier snapshot, plus the facts emitted since,
//! reproduces the live world's snapshot exactly.
#![allow(clippy::expect_used)]

use uo_ecsr::{
    Body, Creature, EcsrWorld, Fact, Hue, Name, SkillValue, Skills, SnapshotComponent, Stats,
    Temper, Weight,
};
use uo_types::{Direction, Facet, Layer, Point3D, Serial, SkillLock};

/// Small deterministic generator (64-bit LCG); no `rand` dependency, same walk on every run.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next()).unwrap_or(0) % n.max(1)
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

const FACETS: [Facet; 2] = [Facet::Felucca, Facet::Trammel];
const LAYERS: [Layer; 4] = [Layer::OneHanded, Layer::Shoes, Layer::Ring, Layer::Backpack];
const DIRECTIONS: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::Down,
];
const FACTIONS: [&str; 3] = ["Britain", "Miners", "Shadowlords"];

fn tile(rng: &mut Lcg) -> Point3D {
    // Mostly in bounds, sometimes outside every facet so `OutOfFacet` paths run too.
    let x = if rng.below(20) == 0 {
        u16::MAX - 1
    } else {
        u16::try_from(10 + rng.below(30)).unwrap_or(10)
    };
    let y = u16::try_from(10 + rng.below(30)).unwrap_or(10);
    Point3D { x, y, z: 0 }
}

/// Runs one random mutation. Returns whether it succeeded and must therefore have emitted.
fn step(
    w: &mut EcsrWorld,
    rng: &mut Lcg,
    mobiles: &mut Vec<Serial>,
    items: &mut Vec<Serial>,
) -> bool {
    let any = |rng: &mut Lcg, list: &[Serial]| -> Serial {
        if list.is_empty() || rng.below(25) == 0 {
            Serial::new(0x3FFF_0000) // unknown serial
        } else {
            list[rng.below(list.len())]
        }
    };
    let mobile = any(rng, mobiles);
    let mobile2 = any(rng, mobiles);
    let item = any(rng, items);
    let item2 = any(rng, items);
    match rng.below(29) {
        0 => {
            let prefab = rng.pick(&[None, Some("Human"), Some("NoSuchPrefab")]);
            let body = rng.pick(&[None, Some(0x0009u16)]);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            let serial = w
                .spawn_mobile("Mob", prefab, facet, pos, body)
                .expect("spawn mobile");
            mobiles.push(serial);
            true
        }
        1 => {
            let prefab = rng.pick(&[None, Some("IronLongsword")]);
            let gfx = rng.pick(&[None, Some(0x0E75u16)]);
            let serial = w.spawn_item("Thing", prefab, gfx).expect("spawn item");
            items.push(serial);
            true
        }
        2 => {
            let target = if rng.below(2) == 0 { mobile } else { item };
            let ok = w.despawn(target).is_ok();
            if ok {
                mobiles.retain(|&s| s != target);
                items.retain(|&s| s != target);
            }
            ok
        }
        3 => w.put_in_container(item, item2).is_ok(),
        4 => {
            let layer = rng.pick(&LAYERS);
            w.equip_item(item, mobile, layer).is_ok()
        }
        5 => w.set_hostile(mobile, mobile2).is_ok(),
        6 => {
            let faction = rng.pick(&FACTIONS);
            w.join_faction(mobile, faction).is_ok()
        }
        7 => {
            let active = rng.below(2) == 0;
            w.set_war_mode(mobile, active).is_ok()
        }
        8 => {
            let dir = rng.pick(&DIRECTIONS);
            let running = rng.below(2) == 0;
            w.move_mobile(mobile, dir, running).is_ok()
        }
        9 => {
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            w.place_item_on_ground(item, facet, pos).is_ok()
        }
        10 => {
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            w.set_mobile_position(mobile, facet, pos).is_ok()
        }
        11 => w.lift_item(mobile, item).is_ok(),
        12 => {
            let held = w.held_item(mobile).unwrap_or(item);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            w.drop_item_on_ground(mobile, held, facet, pos).is_ok()
        }
        13 => {
            let held = w.held_item(mobile).unwrap_or(item);
            w.drop_item_in_container(mobile, held, item2).is_ok()
        }
        14 => {
            let held = w.held_item(mobile).unwrap_or(item);
            let layer = rng.pick(&LAYERS);
            w.drop_item_equip(mobile, held, mobile2, layer).is_ok()
        }
        15 => matches!(w.rollback_held_item(mobile), Ok(Some(_))),
        16 => {
            let account = u64::try_from(rng.below(3)).unwrap_or(0);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            match w.spawn_character(account, 0, "Hero", facet, pos) {
                Ok(serial) => {
                    mobiles.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
        17 => {
            // Only a change of state is a mutation; asking for the current one changes nothing.
            let online = rng.below(2) == 0;
            let changes = w
                .player_character(mobile)
                .is_some_and(|c| c.online != online);
            w.set_character_online(mobile, online).is_ok() && changes
        }
        18 => {
            // Skill ids past the last skill (57) are refused.
            let skill = u8::try_from(rng.below(60)).unwrap_or(0);
            let lock = rng.pick(&SkillLock::ALL);
            w.set_skill_lock(mobile, skill, lock).is_ok()
        }
        19 => {
            let body = rng.pick(&[0x0190u16, 0x0191, 0x00C9]);
            let hue = rng.pick(&[0u16, 0x0021]);
            w.set_body(mobile, body, hue).is_ok()
        }
        20 => {
            let v = u16::try_from(10 + rng.below(90)).unwrap_or(10);
            let stats = Stats {
                str_val: v,
                dex_val: 100 - v,
                int_val: 25,
            };
            w.set_stats(mobile, stats).is_ok()
        }
        21 => {
            let mut skills = Skills::default();
            let id = rng.below(skills.0.len());
            skills.0[id] = SkillValue {
                base: u16::try_from(rng.below(1000)).unwrap_or(0),
                lock: rng.pick(&SkillLock::ALL),
            };
            w.set_skills(mobile, skills).is_ok()
        }
        22 => {
            let layer = rng.pick(&LAYERS);
            match w.spawn_worn(mobile, "Robe", layer, 0x1F03, 0x0021) {
                Ok(serial) => {
                    items.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
        23 => {
            let worn: Vec<Serial> = w
                .worn_items(mobile)
                .map(|worn| worn.iter().map(|i| i.serial).collect())
                .unwrap_or_default();
            let ok = w.delete_character(mobile).is_ok();
            if ok {
                mobiles.retain(|&s| s != mobile);
                items.retain(|s| !worn.contains(s) && w.contains(*s));
            }
            ok
        }
        24 => {
            let creature = Creature {
                home: tile(rng),
                range: u8::try_from(rng.below(8)).unwrap_or(0),
                temper: rng.pick(&[Temper::Calm, Temper::Timid]),
            };
            w.set_creature(mobile, creature).is_ok()
        }
        25 | 26 => {
            // Item types, seeded prefabs included: a redefinition may drop components.
            let name = rng.pick(&["Gold", "Gem", "IronLongsword", "Human"]);
            let mut look = vec![SnapshotComponent::Body(Body(rng.pick(&[0x0EED, 0x0F26])))];
            if rng.below(2) == 0 {
                look.push(SnapshotComponent::Name(Name("a thing".into())));
            }
            if rng.below(2) == 0 {
                look.push(SnapshotComponent::Hue(Hue(rng.pick(&[0, 0x35]))));
            }
            if rng.below(3) == 0 {
                look.push(SnapshotComponent::Weight(Weight(1)));
            }
            let before = w.prefab_definition(name);
            let ok = if rng.below(4) == 0 {
                w.define_prefab(name, &look).is_ok()
            } else {
                w.define_item_type(name, &look).is_ok()
            };
            ok && w.prefab_definition(name) != before
        }
        27 => {
            let name = rng.pick(&["Gold", "Gem", "IronLongsword", "Human", "Nothing"]);
            let facet = rng.pick(&FACETS);
            let pos = tile(rng);
            let amount = rng.pick(&[0u16, 1, 50]);
            let hue = rng.pick(&[None, Some(0u16), Some(0x35)]);
            match w.spawn_ground_item(name, facet, pos, amount, hue) {
                Ok(serial) => {
                    items.push(serial);
                    true
                }
                Err(_) => false,
            }
        }
        _ => {
            // Only a new faction is a mutation; an existing one changes nothing.
            let name = rng.pick(&["Guild", "Britain"]);
            let new = !w.snapshot().factions.iter().any(|f| f == name);
            w.ensure_faction(name);
            new
        }
    }
}

/// Asserts that `other` reads exactly like `live`, snapshot and every query alike.
fn assert_same_world(live: &EcsrWorld, other: &EcsrWorld, what: &str) {
    assert_eq!(other.snapshot(), live.snapshot(), "{what}: snapshot");
    assert_eq!(other.grid(), live.grid(), "{what}: spatial grid");
    let (want, got) = (live.query_view(), other.query_view());
    if want != got {
        let first = want
            .lines()
            .zip(got.lines())
            .find(|(a, b)| a != b)
            .map_or_else(String::new, |(a, b)| format!("\n live: {a}\n {what}: {b}"));
        panic!("{what}: a query reads differently{first}");
    }
}

fn replay(from: &uo_ecsr::WorldSnapshot, facts: &[Fact]) -> EcsrWorld {
    let mut restored = EcsrWorld::from_snapshot(from).expect("restore checkpoint");
    for fact in facts {
        restored.apply_fact(fact).expect("apply fact");
    }
    restored
}

#[test]
fn facts_replay_to_the_live_snapshot() {
    for seed in [1_u64, 7, 42, 2026, 31_337, 65_521] {
        let mut rng = Lcg(seed);
        let mut w = EcsrWorld::new();
        let (mut mobiles, mut items) = (Vec::new(), Vec::new());

        // State before the first checkpoint is never recorded.
        for _ in 0..40 {
            step(&mut w, &mut rng, &mut mobiles, &mut items);
        }
        let checkpoint_a = w.snapshot();
        w.set_fact_recording(true);
        assert!(w.is_recording_facts());

        let mut since_a = Vec::new();
        let mut since_b = Vec::new();
        let mut checkpoint_b = None;
        for n in 0..600 {
            let succeeded = step(&mut w, &mut rng, &mut mobiles, &mut items);
            let facts = w.drain_facts();
            if succeeded {
                assert!(
                    !facts.is_empty(),
                    "seed {seed}, step {n}: a successful mutation emitted no fact (invariant 3)"
                );
            }
            since_a.extend(facts.iter().cloned());
            if checkpoint_b.is_some() {
                since_b.extend(facts);
            }
            if n == 300 {
                checkpoint_b = Some(w.snapshot());
            }
        }

        assert_same_world(
            &w,
            &replay(&checkpoint_a, &since_a),
            &format!("seed {seed}, facts from A"),
        );
        let checkpoint_b = checkpoint_b.expect("mid checkpoint");
        assert_same_world(
            &w,
            &replay(&checkpoint_b, &since_b),
            &format!("seed {seed}, facts from B"),
        );
        assert_same_world(
            &w,
            &EcsrWorld::from_snapshot(&w.snapshot()).expect("restore"),
            &format!("seed {seed}, restored snapshot"),
        );

        // The replayed world keeps allocating after the live world's last serial.
        let mut replayed = replay(&checkpoint_a, &since_a);
        let next = replayed.spawn_item("After", None, None).expect("alloc");
        assert!(items.iter().all(|&s| s.raw() < next.raw()));
    }
}

#[test]
fn recording_is_opt_in_and_apply_never_records() {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile(
            "Hero",
            Some("Human"),
            Facet::Trammel,
            Point3D { x: 5, y: 5, z: 0 },
            None,
        )
        .expect("spawn");
    assert!(!w.is_recording_facts());
    assert!(w.drain_facts().is_empty(), "nothing recorded while off");

    w.set_fact_recording(true);
    w.set_war_mode(hero, true).expect("war");
    let facts = w.drain_facts();
    assert_eq!(facts.len(), 1);
    assert!(w.drain_facts().is_empty(), "drain empties the buffer");

    let snapshot = w.snapshot();
    let mut restored = EcsrWorld::from_snapshot(&snapshot).expect("restore");
    assert!(
        !restored.is_recording_facts(),
        "a restored world does not record"
    );
    restored.set_fact_recording(true);
    restored.apply_fact(&facts[0]).expect("idempotent set");
    assert!(
        restored.drain_facts().is_empty(),
        "applying a fact emits nothing"
    );

    // Invalid facts are refused without touching the world.
    let before = restored.snapshot();
    assert!(
        restored
            .apply_fact(&Fact::Spawn {
                serial: hero,
                mobile: true,
                prefab: None,
            })
            .is_err(),
        "spawn of a live serial"
    );
    assert!(
        restored
            .apply_fact(&Fact::Despawn {
                serial: Serial::new(0x0000_7777),
            })
            .is_err(),
        "despawn of an unknown serial"
    );
    assert!(
        restored
            .apply_fact(&Fact::ReserveSerial {
                serial: Serial::new(0),
            })
            .is_err(),
        "reserve of a serial outside both ranges"
    );
    assert_eq!(restored.snapshot(), before);
}

/// A reserved serial is never handed out again, though no entity carries it.
#[test]
fn a_reserved_serial_moves_the_allocator_past_it() {
    let mut world = EcsrWorld::new();
    let reserved = Serial::new(0x0000_0005);
    world
        .apply_fact(&Fact::ReserveSerial { serial: reserved })
        .expect("reserve");
    assert!(!world.contains(reserved), "no entity is spawned");
    assert_eq!(world.snapshot().cursors.next_mobile, 0x0000_0006);

    let next = world
        .spawn_mobile("Next", None, Facet::Felucca, Point3D::new(1, 1, 0), None)
        .expect("spawn");
    assert_eq!(next, Serial::new(0x0000_0006));

    // Reserving an older serial moves nothing back.
    world
        .apply_fact(&Fact::ReserveSerial {
            serial: Serial::new(0x0000_0002),
        })
        .expect("reserve");
    assert_eq!(world.snapshot().cursors.next_mobile, 0x0000_0007);
}

#[test]
fn an_offline_character_is_saved_but_not_seen() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D { x: 20, y: 20, z: 0 };
    let hero = w
        .spawn_character(7, 0, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    assert!(w.mobiles_in_range(Facet::Felucca, pos, 5).is_empty());
    assert_eq!(w.characters_of(7), [(0, hero)]);
    assert!(w.characters_of(8).is_empty());

    w.set_character_online(hero, true).expect("log in");
    assert_eq!(w.mobiles_in_range(Facet::Felucca, pos, 5), [hero]);
    w.move_mobile(hero, Direction::East, false).expect("turn");
    w.move_mobile(hero, Direction::East, false).expect("step");
    w.set_character_online(hero, false).expect("log out");
    assert!(w.mobiles_in_range(Facet::Felucca, pos, 5).is_empty());

    // The binding and the last position survive a save and a replay of the facts.
    let saved = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
    assert_eq!(saved.characters(), w.characters());
    assert!(saved.mobiles_in_range(Facet::Felucca, pos, 5).is_empty());
    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
    let at = replayed.mobile_snapshot(hero).expect("hero").pos;
    assert_eq!(at, Point3D { x: 21, y: 20, z: 0 });

    // A mobile that is not a character cannot log in.
    let npc = w
        .spawn_mobile("Guard", Some("Human"), Facet::Felucca, pos, None)
        .expect("spawn");
    assert!(w.set_character_online(npc, true).is_err());
}

#[test]
fn a_dressed_character_replays_and_is_deleted_with_its_clothes() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D { x: 20, y: 20, z: 0 };
    let hero = w
        .spawn_character(7, 1, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    w.set_body(hero, 0x0191, 0x83F4).expect("body");
    w.set_stats(
        hero,
        uo_ecsr::Stats {
            str_val: 60,
            dex_val: 20,
            int_val: 10,
        },
    )
    .expect("stats");
    let hair = w
        .spawn_worn(hero, "Hair", Layer::Hair, 0x203B, 1120)
        .expect("hair");
    let shirt = w
        .spawn_worn(hero, "Shirt", Layer::Shirt, 0x1517, 0x30)
        .expect("shirt");
    let ring = w.spawn_item("Ring", None, None).expect("ring");
    w.put_in_container(ring, shirt).expect("in the shirt");

    let worn = w.worn_items(hero).expect("worn");
    assert_eq!(
        worn.iter()
            .map(|i| (i.serial, i.layer, i.graphic, i.hue))
            .collect::<Vec<_>>(),
        [
            (shirt, Layer::Shirt, 0x1517, 0x30),
            (hair, Layer::Hair, 0x203B, 1120)
        ]
    );
    let snap = w.mobile_snapshot(hero).expect("hero");
    assert_eq!((snap.body, snap.hue), (0x0191, 0x83F4));

    // An online character stays; an offline one goes with what it wears and holds.
    w.set_character_online(hero, true).expect("log in");
    assert!(w.delete_character(hero).is_err());
    w.set_character_online(hero, false).expect("log out");
    w.delete_character(hero).expect("delete");
    for gone in [hero, hair, shirt, ring] {
        assert!(!w.contains(gone), "{gone} is gone");
    }
    assert!(w.characters_of(7).is_empty());

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
}

#[test]
fn skills_and_their_locks_replay() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let pos = Point3D { x: 20, y: 20, z: 0 };
    let hero = w
        .spawn_character(7, 0, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    assert_eq!(
        w.skills_of(hero).expect("skills"),
        uo_ecsr::Skills::default(),
        "a mobile without skills of its own has every skill at 0.0, free to rise"
    );

    let mut skills = uo_ecsr::Skills::default();
    skills.0[1].base = 500;
    skills.0[25].base = 300;
    w.set_skills(hero, skills).expect("skills");
    w.set_skill_lock(hero, 25, SkillLock::Locked).expect("lock");
    w.set_skill_lock(hero, 40, SkillLock::Down).expect("lock");
    assert!(
        w.set_skill_lock(hero, 58, SkillLock::Up).is_err(),
        "no skill 58"
    );
    let item = w.spawn_item("Thing", None, None).expect("item");
    assert!(
        w.set_skill_lock(item, 1, SkillLock::Up).is_err(),
        "items have no skills"
    );

    let now = w.skills_of(hero).expect("skills");
    assert_eq!(
        now.get(1).map(|s| (s.base, s.lock)),
        Some((500, SkillLock::Up))
    );
    assert_eq!(
        now.get(25).map(|s| (s.base, s.lock)),
        Some((300, SkillLock::Locked))
    );
    assert_eq!(
        now.get(40).map(|s| (s.base, s.lock)),
        Some((0, SkillLock::Down))
    );
    assert_eq!(now.get(58), None);
    assert_eq!(now.total(), 800);

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
}

#[test]
fn creatures_replay_and_are_listed_by_serial() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let home = Point3D { x: 30, y: 30, z: 0 };
    let player = w
        .spawn_mobile("Ann", None, Facet::Felucca, home, None)
        .expect("player");
    let rabbit = w
        .spawn_mobile("a rabbit", None, Facet::Felucca, home, Some(0x00CD))
        .expect("rabbit");
    let bird = w
        .spawn_mobile("a bird", None, Facet::Felucca, home, Some(0x0006))
        .expect("bird");
    let wanders = uo_ecsr::Creature {
        home,
        range: 5,
        temper: uo_ecsr::Temper::Calm,
    };
    w.set_creature(bird, wanders).expect("bird is a mobile");
    w.set_creature(
        rabbit,
        uo_ecsr::Creature {
            range: 3,
            temper: uo_ecsr::Temper::Timid,
            ..wanders
        },
    )
    .expect("rabbit is a mobile");
    let item = w.spawn_item("Thing", None, None).expect("item");
    assert!(w.set_creature(item, wanders).is_err(), "items never wander");

    assert_eq!(w.creature(player), None, "a player is not a creature");
    assert_eq!(w.creature(bird), Some(wanders));
    assert_eq!(
        w.creatures(),
        vec![
            (
                rabbit,
                uo_ecsr::Creature {
                    range: 3,
                    temper: uo_ecsr::Temper::Timid,
                    ..wanders
                }
            ),
            (bird, wanders)
        ]
    );

    let replayed = replay(&start, &w.drain_facts());
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert_eq!(replayed.creatures(), w.creatures());
}

#[test]
fn a_deletion_replayed_after_a_restore_despawns_in_the_same_order() {
    let mut w = EcsrWorld::new();
    let pos = Point3D { x: 30, y: 30, z: 0 };
    let hero = w
        .spawn_character(9, 0, "Hero", Facet::Felucca, pos)
        .expect("spawn character");
    // Worn in an order that differs from serial order, with two items in a pack.
    let shirt = w
        .spawn_worn(hero, "Shirt", Layer::Shirt, 0x1517, 0x30)
        .expect("shirt");
    w.spawn_worn(hero, "Hair", Layer::Hair, 0x203B, 1120)
        .expect("hair");
    w.spawn_worn(hero, "Pants", Layer::Pants, 0x1539, 0x40)
        .expect("pants");
    for name in ["Gem", "Coin"] {
        let item = w.spawn_item(name, None, None).expect("item");
        w.put_in_container(item, shirt).expect("in the shirt");
    }
    let before = w.snapshot();

    w.set_fact_recording(true);
    w.delete_character(hero).expect("live delete");
    let live = w.drain_facts();

    let mut restored = EcsrWorld::from_snapshot(&before).expect("restore");
    restored.set_fact_recording(true);
    restored.delete_character(hero).expect("replayed delete");
    assert_eq!(restored.drain_facts(), live);
    assert_eq!(restored.snapshot(), w.snapshot());
}

fn gold_coin(graphic: u16) -> Vec<uo_ecsr::SnapshotComponent> {
    use uo_ecsr::SnapshotComponent as C;
    vec![
        C::Weight(uo_ecsr::Weight(0)),
        C::Name(uo_ecsr::Name("gold coin".into())),
        C::Body(uo_ecsr::Body(graphic)),
        C::Hue(uo_ecsr::Hue(0)),
    ]
}

#[test]
fn ground_items_share_their_type_until_they_set_their_own() {
    use uo_ecsr::SnapshotComponent as C;
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();
    let here = Point3D::new(100, 100, 5);

    w.define_prefab("GoldCoin", &gold_coin(0x0EED))
        .expect("define gold");
    let single = w
        .spawn_ground_item("GoldCoin", Facet::Felucca, here, 1, Some(0))
        .expect("one coin");
    let pile = w
        .spawn_ground_item("GoldCoin", Facet::Felucca, here, 50, Some(0x0035))
        .expect("a pile");

    // The single coin owns only its place; the pile also owns its amount and its hue.
    let owned = |serial| {
        w.snapshot()
            .entities
            .into_iter()
            .find(|e| e.serial == serial)
            .expect("snapped")
            .components
    };
    assert_eq!(owned(single), vec![C::Position(uo_ecsr::Position(here))]);
    assert_eq!(
        owned(pile),
        vec![
            C::Amount(uo_ecsr::Amount(50)),
            C::Hue(uo_ecsr::Hue(0x0035)),
            C::Position(uo_ecsr::Position(here)),
        ]
    );
    let coin = w.ground_item(single).expect("on the ground");
    assert_eq!(
        (coin.item_type.as_deref(), coin.name.as_str(), coin.graphic),
        (Some("GoldCoin"), "gold coin", 0x0EED)
    );
    assert_eq!(
        (coin.amount, coin.hue, coin.facet, coin.pos),
        (1, 0, Facet::Felucca, here)
    );
    let pile_view = w.ground_item(pile).expect("on the ground");
    assert_eq!((pile_view.amount, pile_view.hue), (50, 0x0035));

    // Redefining the type changes every coin that shares it, and the change replays.
    w.define_prefab("GoldCoin", &gold_coin(0x0EEE))
        .expect("redefine gold");
    assert_eq!(w.ground_item(single).expect("coin").graphic, 0x0EEE);
    assert_eq!(w.ground_item(pile).expect("pile").graphic, 0x0EEE);

    // Redefining it as it already is records nothing.
    let facts = w.drain_facts();
    w.define_prefab("GoldCoin", &gold_coin(0x0EEE))
        .expect("same definition");
    assert!(w.drain_facts().is_empty());

    let replayed = replay(&start, &facts);
    assert_eq!(replayed.snapshot(), w.snapshot());
    assert_eq!(replayed.ground_item(pile), w.ground_item(pile));
    let restored = EcsrWorld::from_snapshot(&w.snapshot()).expect("restore");
    assert_eq!(restored.ground_item(single), w.ground_item(single));
}

#[test]
fn a_bad_item_type_or_ground_item_changes_nothing() {
    use uo_ecsr::{EcsrError, SnapshotComponent as C};
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let here = Point3D::new(100, 100, 5);

    for name in ["", "9Lives", "gold coin", "Prefab::Gold", &"A".repeat(65)] {
        assert!(matches!(
            w.define_prefab(name, &gold_coin(0x0EED)),
            Err(EcsrError::InvalidPrefab(_))
        ));
    }
    let mut twice = gold_coin(0x0EED);
    twice.push(C::Body(uo_ecsr::Body(1)));
    assert!(matches!(
        w.define_prefab("Gold", &twice),
        Err(EcsrError::InvalidPrefab(_))
    ));
    let mut placed = gold_coin(0x0EED);
    placed.push(C::Position(uo_ecsr::Position(here)));
    assert!(matches!(
        w.define_prefab("Gold", &placed),
        Err(EcsrError::InvalidPrefab(_))
    ));
    assert_eq!(
        w.spawn_ground_item("Gold", Facet::Felucca, here, 1, None),
        Err(EcsrError::UnknownPrefab("Gold".into()))
    );
    assert!(w.drain_facts().is_empty(), "refusals record nothing");

    w.define_prefab("Gold", &gold_coin(0x0EED)).expect("define");
    w.drain_facts();
    assert_eq!(
        w.spawn_ground_item("Gold", Facet::Felucca, here, 0, None),
        Err(EcsrError::ZeroAmount)
    );
    assert!(matches!(
        w.spawn_ground_item("Gold", Facet::Felucca, Point3D::new(60_000, 1, 0), 1, None),
        Err(EcsrError::OutOfFacet { .. })
    ));
    assert!(w.drain_facts().is_empty(), "refusals record nothing");

    let mut stacked = gold_coin(0x0EED);
    stacked.push(C::Amount(uo_ecsr::Amount(50)));
    assert!(matches!(
        w.define_prefab("Gold", &stacked),
        Err(EcsrError::InvalidPrefab(_))
    ));
    // An item type never takes over a prefab that owns more than an item's look.
    assert_eq!(
        w.define_item_type("Human", &gold_coin(0x0EED)),
        Err(EcsrError::NotAnItemType("Human".into()))
    );
    assert!(matches!(
        w.define_item_type("Gold", &[C::Stats(uo_ecsr::Stats::default())]),
        Err(EcsrError::InvalidPrefab(_))
    ));
    assert_eq!(
        w.spawn_ground_item("Human", Facet::Felucca, here, 1, None),
        Err(EcsrError::NotAnItemType("Human".into()))
    );
    assert!(w.drain_facts().is_empty(), "refusals record nothing");

    let bad = Fact::DefinePrefab {
        name: "bad name".into(),
        components: Vec::new(),
    };
    assert!(matches!(w.apply_fact(&bad), Err(EcsrError::InvalidFact(_))));
}

#[test]
fn a_redefined_seeded_prefab_keeps_its_definition_through_a_snapshot() {
    use uo_ecsr::SnapshotComponent as C;
    let mut w = EcsrWorld::new();
    w.define_item_type("IronLongsword", &[C::Body(uo_ecsr::Body(0x0F5E))])
        .expect("redefine");
    let snapshot = w.snapshot();
    let restored = EcsrWorld::from_snapshot(&snapshot).expect("restore");
    assert_eq!(
        restored.prefab_definition("IronLongsword"),
        Some(vec![C::Body(uo_ecsr::Body(0x0F5E))])
    );
    assert_eq!(restored.snapshot(), snapshot);
}

#[test]
fn a_human_shares_its_look_and_copies_its_stats() {
    use uo_ecsr::SnapshotComponent as C;
    let mut w = EcsrWorld::new();
    let ann = w
        .spawn_mobile(
            "Ann",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(5, 5, 0),
            None,
        )
        .expect("ann");
    let owned = w
        .snapshot()
        .entities
        .into_iter()
        .find(|e| e.serial == ann)
        .expect("snapped")
        .components;
    assert!(!owned.iter().any(|c| matches!(c, C::Body(_) | C::Hue(_))));
    assert!(owned.iter().any(|c| matches!(c, C::Stats(_))));
    assert_eq!(w.mobile_snapshot(ann).expect("ann").body, 0x0190);
}
