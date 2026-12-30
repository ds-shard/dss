//! The first floor's creatures (RFC-0043 §5): every rule rises at its full count as a cycle
//! starts, whoever dies or is tamed is not replaced before the next, and neither a restart nor
//! what the last cycle left behind changes that.

use std::collections::BTreeMap;
use std::path::Path;

use super::portals::{ANN, both_below, plaza, run, sent};
use super::*;
use crate::cavern::{self, CLEAR_OF_NESTS};
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::creatures::SPAWN_PERIOD;
use crate::death::Cause;
use crate::floor1::FLOOR1_HOME;
use crate::portals::ARRIVAL_SPREAD;
use crate::replay::replay;

/// Enough ticks for every creature of the floor to rise.
const RISEN: u64 = 40;

/// A rule of the shard's config, in Rafdonia or on the first floor.
fn herd(name: &str, facet: Facet, home: Point3D, count: u16) -> CreatureSpawn {
    CreatureSpawn {
        name: name.to_string(),
        key: key_of(name),
        body: 0x00CD,
        hue: 0,
        temper: Temper::Calm,
        facet,
        home,
        range: 4,
        count,
        loot: Vec::new(),
        stats: None,
        poison: None,
    }
}

/// The shard on the database at `path` as a boot finds it: it plays the plaza, keeps two rabbits
/// in Rafdonia and has a rule of its own on the first floor. Dropping it is a crash.
pub(super) fn boot(path: &Path) -> Result<ShardState, String> {
    let (mut db, recovery) =
        open_db(Some(path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(|e| e.to_string())?;
    let mut config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let far = Point3D::new(FLOOR1_HOME.x + 100, FLOOR1_HOME.y, FLOOR1_HOME.z);
    config.creatures = vec![
        herd("a rabbit", facet, at, 2),
        herd("a cave bat", floor, far, 3),
    ];
    config.labyrinth = Some(LabyrinthPlaza {
        facet,
        blue_at: Point3D::new(at.x + 3, at.y, at.z),
        red_at: Point3D::new(at.x + 6, at.y, at.z),
    });
    let (tx, _rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );
    state.log_out_characters();
    Ok(state)
}

pub(super) async fn ticks(state: &mut ShardState, count: u64) {
    for _ in 0..count {
        state.run_tick(0.05).await;
    }
}

/// How many wild creatures of each name live on `facet`.
pub(super) fn living(state: &ShardState, facet: Facet) -> BTreeMap<String, u16> {
    let mut count = BTreeMap::new();
    for (serial, _) in state.world.creatures() {
        let Ok(creature) = state.world.mobile_snapshot(serial) else {
            continue;
        };
        if creature.facet == facet && state.world.controlled_by(serial).is_none() {
            *count.entry(creature.name).or_default() += 1;
        }
    }
    count
}

/// Every rule of the first floor at its full count, less `gone`.
fn full_but(state: &ShardState, gone: &[(&str, u16)]) -> BTreeMap<String, u16> {
    let floor = uo_ecsr::floor_facet(1);
    let rules = state.config.creatures.iter();
    let mut count = BTreeMap::new();
    for rule in rules.filter(|rule| Some(rule.facet) == floor) {
        *count.entry(rule.name.clone()).or_default() += rule.count;
    }
    // The guardian has a rule in every great nest and rises in one.
    count.insert("the Deathfiend".to_string(), 1);
    for &(name, dead) in gone {
        if let Some(left) = count.get_mut(name) {
            *left -= dead;
        }
    }
    count.retain(|_, left| *left > 0);
    count
}

/// The wild creatures called `name`.
pub(super) fn named(state: &ShardState, name: &str) -> Vec<Serial> {
    let creatures = state
        .world
        .creatures()
        .into_iter()
        .map(|(serial, _)| serial);
    creatures
        .filter(|&serial| {
            let creature = state.world.mobile_snapshot(serial);
            creature.is_ok_and(|c| c.name == name) && state.world.controlled_by(serial).is_none()
        })
        .collect()
}

/// `killer` goes to the first `count` creatures called `name`, and slays each.
async fn slay(
    state: &mut ShardState,
    killer: Serial,
    name: &str,
    count: usize,
) -> Result<(), String> {
    let others = named(state, name).into_iter().filter(|&m| m != killer);
    for prey in others.take(count).collect::<Vec<_>>() {
        slay_one(state, killer, prey).await?;
    }
    Ok(())
}

/// `killer` goes to `prey` and slays it. Returns the corpse.
pub(super) async fn slay_one(
    state: &mut ShardState,
    killer: Serial,
    prey: Serial,
) -> Result<Serial, String> {
    let fallen = state.world.mobile_snapshot(prey);
    let fallen = fallen.map_err(|e| e.to_string())?;
    let creature = state.world.creature(prey);
    let beside = GameCommand::Teleport {
        mobile: killer,
        facet: fallen.facet,
        to: fallen.pos,
    };
    run(state, beside)?;
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: killer,
        defender: prey,
        damage: 10_000,
    });
    let corpse = run(state, blow)?.ok_or("a corpse")?;
    state
        .fall(&fallen, creature, corpse, None, Cause::Blow(killer))
        .await;
    Ok(corpse)
}

/// The commands the shard logged since it booted, run again, end in the world it reached.
/// Returns how many there were.
pub(super) fn replays(state: &ShardState) -> Result<usize, String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: state.config.terrain.as_deref(),
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(report.commands)
}

#[tokio::test]
async fn the_dead_of_the_first_floor_rise_only_with_the_next_cycle() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-cycle")?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let mut state = boot(&path)?;
    let rafdonia = state.config.spawn.0;
    let ann = GameCommand::CreateCharacter {
        account: 7,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    };
    let ann = run(&mut state, ann)?.ok_or("Ann")?;
    ticks(&mut state, RISEN).await;
    assert_eq!(living(&state, floor), full_but(&state, &[]));

    slay(&mut state, ann, "a goblin", 2).await?;
    slay(&mut state, ann, "the Deathfiend", 1).await?;
    slay(&mut state, ann, "a cave bat", 1).await?;
    slay(&mut state, ann, "a rabbit", 1).await?;
    let gnome = named(&state, "a gnome")[0];
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: gnome,
    });
    run(&mut state, tame)?;
    let gone = [
        ("a goblin", 2),
        ("the Deathfiend", 1),
        ("a cave bat", 1),
        ("a gnome", 1),
    ];
    ticks(&mut state, 3 * SPAWN_PERIOD).await;
    assert_eq!(living(&state, floor), full_but(&state, &gone), "none came");
    assert_eq!(
        living(&state, rafdonia).get("a rabbit"),
        Some(&2),
        "Rafdonia's rules bring theirs back"
    );
    assert!(replays(&state)? > 0);

    drop(state);
    let mut state = boot(&path)?;
    ticks(&mut state, 3 * SPAWN_PERIOD).await;
    assert_eq!(
        living(&state, floor),
        full_but(&state, &gone),
        "nor does a restart bring them back"
    );

    let left = named(&state, "a goblin");
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, 1).await;
    assert_eq!(state.world.active_cycle(), None, "the floor closed");
    ticks(&mut state, RISEN).await;
    let (_, next) = state.world.active_cycle().ok_or("the next cycle")?;
    assert_eq!(next.cycle_id, cycle.cycle_id + 1);
    assert_eq!(living(&state, floor), full_but(&state, &[]), "all of them");
    assert!(
        left.iter().all(|&old| !state.world.contains(old)),
        "those of the last cycle are not among them"
    );
    assert_eq!(state.world.controlled_by(gnome), Some(ann), "a pet stays");
    assert!(replays(&state)? > 0);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// The floor fills over several ticks: a crash after any of them neither leaves it half empty
/// nor raises anyone twice, and whoever died in the meantime stays dead.
#[tokio::test]
async fn a_restart_while_the_floor_fills_loses_and_repeats_nobody() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    for ran in 0..=4 {
        let (dir, path) = temp_db(&format!("floor1-fill-{ran}"))?;
        let mut state = boot(&path)?;
        ticks(&mut state, 1).await;
        let risen: u16 = living(&state, floor).values().sum();
        assert!(risen > 0, "they rise as the cycle starts");
        assert_ne!(living(&state, floor), full_but(&state, &[]), "a few a tick");
        let mut gone = Vec::new();
        if ran > 0 {
            let killer = named(&state, "a goblin")[0];
            slay(&mut state, killer, "a goblin", 1).await?;
            gone.push(("a goblin", 1));
            ticks(&mut state, ran).await;
        }
        drop(state);
        let mut state = boot(&path)?;
        ticks(&mut state, 2 * SPAWN_PERIOD).await;
        assert_eq!(
            living(&state, floor),
            full_but(&state, &gone),
            "after {ran} ticks more"
        );
        replays(&state)?;
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok(())
}

/// Whoever is on the floor as a cycle starts sees what the last one left go and the new ones
/// come. The people the shard keeps at a post there stay.
#[tokio::test]
async fn a_new_cycle_is_seen_by_whoever_is_already_below() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let nest = cavern::embedded()
        .nests("goblin_pack")
        .next()
        .ok_or("a nest")?;
    let nest = nest.middle;
    let near = Point3D::new(nest.x + 2, nest.y, nest.z);
    let stray = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a stray".to_string(),
        key: None,
        body: 0x00CD,
        hue: 0,
        facet: floor,
        at: near,
        home: near,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    });
    let stray = run(&mut state, stray)?.ok_or("a stray")?;
    let healer = GameCommand::Creature(CreatureCmd::SpawnNpc {
        name: "Mara the healer".to_string(),
        key: Some(RuleKey::of("mara_the_healer")),
        body: 0x0191,
        hue: 0x83EA,
        facet: floor,
        at: near,
        home: near,
        range: 0,
        outfit: default_outfit(0x0191),
    });
    let healer = run(&mut state, healer)?.ok_or("a healer")?;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    state.run_tick(0.05).await;
    assert!(state.world.contains(stray), "the expulsion leaves it there");
    let below = GameCommand::Teleport {
        mobile: ann,
        facet: floor,
        to: nest,
    };
    run(&mut state, below)?;
    sent(&mut rx);

    ticks(&mut state, RISEN).await;
    let shown = sent(&mut rx);
    assert!(!state.world.contains(stray));
    assert!(
        shown.contains(&(ANN, ServerPacket::RemoveEntity { serial: stray })),
        "she sees it go"
    );
    assert!(state.world.contains(healer), "a person is no stray");
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    let around = state.others_in_view(&me);
    let risen: Vec<Serial> = around.into_iter().filter(|&m| m != healer).collect();
    assert!(!risen.is_empty(), "someone rose around her");
    for creature in risen {
        assert!(
            shown.iter().any(|(to, packet)| *to == ANN
                && matches!(packet, ServerPacket::MobileIncoming { serial, .. } if *serial == creature)),
            "she sees {creature} come"
        );
    }
    Ok(())
}

/// The first floor's loot is the catalog's (`data/labyrinth/floors_1_2.toml`): the Deathfiend's
/// corpse holds its magic stones and, always, its horn, a monster part the shard defines from
/// the catalog when the first one drops.
#[tokio::test]
async fn the_deathfiends_corpse_holds_the_catalogs_loot() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-loot")?;
    let mut state = boot(&path)?;
    ticks(&mut state, RISEN).await;
    let fiend = named(&state, "the Deathfiend");
    let killer = named(&state, "a goblin")[0];
    let corpse = slay_one(&mut state, killer, fiend[0]).await?;

    let held = |item_type: &str| -> u16 {
        state
            .world
            .items_in_container(corpse)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| state.world.item_stack(item).ok())
            .filter(|stack| stack.item_type.as_deref() == Some(item_type))
            .map(|stack| stack.amount)
            .sum()
    };
    assert!((40..=60).contains(&held(crate::floor1::MAGIC_STONE)));
    assert_eq!(held("DeathfiendHorn"), 1);
    // The tick writes what the kill logged.
    ticks(&mut state, 1).await;
    assert!(replays(&state)? > 0);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// On the floor's own map every creature rises on a tile of a nest of its species, the guardian
/// in one great nest, and nobody where explorers arrive or by the monument (RFC-0045 §3).
#[tokio::test]
async fn every_creature_rises_in_a_nest_of_its_own() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let owners = [
        ("a goblin", "goblin_pack"),
        ("a gnome", "gnome_conclave"),
        ("a ghoul", "ghoul_brood"),
        ("a blade wolf", "bladewolf_pack"),
    ];
    for terrain in floor_lands()? {
        let (mut state, _rx, ..) = plaza().await?;
        let mut lairs = std::collections::BTreeSet::new();
        for _ in 0..3 {
            if let Some((_, cycle)) = state.world.active_cycle() {
                state.tick = cycle.floor1_expulsion_tick - 1;
            }
            state.config.terrain = Some(terrain.clone());
            ticks(&mut state, RISEN).await;
            let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
            assert_eq!(living(&state, floor), full_but(&state, &[]));

            let mut tiles = std::collections::BTreeSet::new();
            for (name, owner) in owners {
                let risen = named(&state, name);
                let mut held = 0;
                for nest in cavern::embedded().nests(owner) {
                    let inside = risen.iter().filter(|&&creature| {
                        let there = state.world.mobile_snapshot(creature);
                        there.is_ok_and(|c| {
                            c.pos.chebyshev_distance(nest.middle) <= u16::from(nest.reach)
                        })
                    });
                    let inside = inside.count();
                    assert_eq!(inside, risen.len() / 4, "{name} at {:?}", nest.middle);
                    held += inside;
                }
                assert_eq!(held, risen.len(), "{name}");
                for creature in risen {
                    let there = state.world.mobile_snapshot(creature);
                    let at = there.map_err(|e| e.to_string())?.pos;
                    tiles.insert((at.x, at.y));
                }
            }
            // A few draws fall on one tile; more would be creatures sent to the middle of a nest.
            assert!(tiles.len() >= 224, "{} tiles for 228", tiles.len());

            let [guardian] = named(&state, "the Deathfiend")[..] else {
                return Err("one guardian".to_string());
            };
            let guardian = state.world.creature(guardian).ok_or("its creature")?;
            let lair = cavern::embedded().lair(cycle.start_tick).ok_or("a lair")?;
            assert_eq!(
                (guardian.home.x, guardian.home.y),
                (lair.middle.x, lair.middle.y)
            );
            lairs.insert((lair.middle.x, lair.middle.y));

            for leader in (0..64).map(Serial::new) {
                let landing = state.landing(cycle.start_tick, leader);
                let at = state.arrival(leader, floor, landing, ARRIVAL_SPREAD);
                let near = state.world.mobiles_in_range(floor, at, CLEAR_OF_NESTS);
                assert_eq!(near, [], "someone waits by {at:?}");
            }
            let hall = state.world.mobiles_in_range(floor, FLOOR1_HOME, 64);
            assert_eq!(hall, [], "someone is in the Monument Hall");
        }
        assert!(lairs.len() > 1, "the guardian moves house: {lairs:?}");
    }
    Ok(())
}

/// `name` comes to `at` on `facet`, falls there to `killer` until it is dead for good, and is
/// deleted.
pub(super) async fn lose(
    state: &mut ShardState,
    killer: Serial,
    (account, name): (u64, &str),
    facet: Facet,
    at: Point3D,
) -> Result<(), String> {
    let explorer = GameCommand::CreateCharacter {
        account,
        slot: 0,
        name: name.to_string(),
        look: None,
    };
    let mobile = run(state, explorer)?.ok_or("an explorer")?;
    state.enlist_explorer(mobile);
    for mobile in [mobile, killer] {
        let to = at;
        run(state, GameCommand::Teleport { mobile, facet, to })?;
    }
    while state.world.permadead(mobile).is_none() {
        let blow = GameCommand::Combat(CombatCmd::Strike {
            attacker: killer,
            defender: mobile,
            damage: 10_000,
        });
        run(state, blow)?;
        if state.world.downed(mobile).is_some() {
            let rescuer = killer;
            run(
                state,
                GameCommand::Combat(CombatCmd::ReviveDowned { mobile, rescuer }),
            )?;
        }
    }
    run(state, GameCommand::LogOut { mobile })?;
    run(state, GameCommand::DeleteCharacter { mobile })?;
    Ok(())
}

/// Where explorers died for good, the next cycle has ghouls of its own beside the floor's
/// (RFC-0040 §3): three for each, twelve at most in a chamber, for that cycle alone.
#[tokio::test]
async fn ghouls_rise_where_the_last_cycle_lost_explorers() -> Result<(), String> {
    let (dir, path) = temp_db("floor1-echo")?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let mut state = boot(&path)?;
    let rafdonia = state.config.spawn;
    ticks(&mut state, RISEN).await;
    let nests: Vec<Point3D> = state
        .config
        .creatures
        .iter()
        .map(|rule| rule.home)
        .collect();
    let mut quiet = cavern::embedded()
        .lodes()
        .iter()
        .filter(|c| !nests.contains(&c.middle));
    let one = *quiet.next().ok_or("a chamber nobody owns")?;
    let many = *quiet.next().ok_or("another")?;
    let beside = |at: Point3D| Point3D::new(at.x + 9, at.y - 7, at.z);
    let killer = named(&state, "a rabbit")[0];
    lose(&mut state, killer, (1, "Ann"), floor, beside(one.middle)).await?;
    for (account, name) in [(2, "Bob"), (3, "Cid"), (4, "Dee"), (5, "Eve"), (6, "Fay")] {
        lose(
            &mut state,
            killer,
            (account, name),
            floor,
            beside(many.middle),
        )
        .await?;
    }
    lose(&mut state, killer, (7, "Gil"), floor, crate::rift::CITADEL).await?;
    lose(&mut state, killer, (8, "Hal"), rafdonia.0, rafdonia.1).await?;
    assert_eq!(living(&state, floor), full_but(&state, &[]), "not yet");
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    assert_eq!(cycle.fallen.len(), 7, "all but the one above");
    // The deaths themselves, run again, leave the same places with the cycle.
    ticks(&mut state, 1).await;
    assert!(replays(&state)? > 0);

    // The shard stops while the next cycle's creatures are still rising.
    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, 4).await;
    assert_ne!(living(&state, floor), full_but(&state, &[]), "a few a tick");
    drop(state);
    let mut state = boot(&path)?;
    ticks(&mut state, RISEN).await;
    let mut with_echo = full_but(&state, &[]);
    *with_echo.entry("a ghoul".to_string()).or_default() += 3 + 12;
    assert_eq!(living(&state, floor), with_echo);
    let by = |state: &ShardState, home: Point3D| {
        let ghouls = named(state, "a ghoul").into_iter();
        let lives = |&ghoul: &Serial| {
            let creature = state.world.creature(ghoul);
            creature.is_some_and(|c| (c.home.x, c.home.y) == (home.x, home.y))
        };
        ghouls.filter(lives).collect::<Vec<_>>()
    };
    assert_eq!(by(&state, one.middle).len(), 3);
    assert_eq!(by(&state, many.middle).len(), 12);

    // They are ghouls like the others: they leave magic stones.
    let ghoul = by(&state, one.middle)[0];
    let killer = named(&state, "a goblin")[0];
    let corpse = slay_one(&mut state, killer, ghoul).await?;
    let held = state.world.items_in_container(corpse);
    assert!(!held.map_err(|e| e.to_string())?.is_empty());
    ticks(&mut state, 1).await;
    assert!(replays(&state)? > 0);

    // Nobody died in that cycle, so the next has only the floor's own.
    let (_, cycle) = state.world.active_cycle().ok_or("the second cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, 1 + RISEN).await;
    assert_eq!(living(&state, floor), full_but(&state, &[]));
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// Wherever an echo may raise ghouls, and a pet may be put, there is floor to stand on.
#[test]
fn every_chamber_of_an_echo_has_floor_in_its_middle() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    assert_eq!(
        crate::Content::test_embedded().echo_rules.len(),
        cavern::embedded().lodes().len()
    );
    for land in floor_lands()? {
        for chamber in cavern::embedded().lodes() {
            let at = chamber.middle;
            let top = land.top_z(floor, at.x, at.y).map_err(|e| e.to_string())?;
            assert!(top.is_some(), "{at:?}");
        }
    }
    Ok(())
}
