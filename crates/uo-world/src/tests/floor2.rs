//! The Labyrinth's second floor (RFC-0033 §2.2): the first floor's ways down open an hour into
//! the cycle, whoever takes one stays below after the first floor closes, and the second floor
//! sends them back to the plaza three hours in, before the next cycle's ways down open. The
//! floor's creatures rise as the ways down open, each in a nest of its own, and those left go
//! with the expulsion. All of it replays with no divergence.

use std::collections::{BTreeMap, BTreeSet};

use super::floor1::{boot, living, named, replays, slay_one, ticks};
use super::portals::{ANN, arrivals, both_below, pet_left_at, plaza, run, sent};
use super::*;
use crate::catalog::Place;
use crate::command::CommandRules;
use crate::creatures::{SPAWN_PERIOD, WAKE_RANGE};
use crate::floor2::DESCENTS_OPEN;
use crate::replay::replay;
use crate::{cavern, wilds};
use uo_ecsr::PortalKind;

/// The ways down standing now, with whether each is open.
fn standing_ways(state: &ShardState) -> Vec<(Serial, bool)> {
    let gates = state.world.portal_gates().into_iter();
    gates
        .filter(|(_, gate)| gate.kind == PortalKind::Descent)
        .map(|(way, gate)| (way, gate.open))
        .collect()
}

#[tokio::test]
async fn an_explorer_goes_down_to_the_second_floor_and_is_cast_back_an_hour_later()
-> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let (plaza_facet, at) = state.config.spawn;
    let blue_at = Point3D::new(at.x + 3, at.y, at.z);
    let (first, second) = (
        uo_ecsr::floor_facet(1).ok_or("floor 1")?,
        uo_ecsr::floor_facet(2).ok_or("floor 2")?,
    );
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    let ways = standing_ways(&state);
    assert_eq!(
        ways.len(),
        4,
        "a way down to each region stands with the cycle"
    );
    assert!(
        ways.iter().all(|(_, open)| !open),
        "closed for the first hour"
    );
    both_below(&mut state, ann, bob)?;
    // Log this tick's commands before the clock jumps.
    state.run_tick(0.05).await;

    state.tick = cycle.start_tick + uo_ecsr::DESCENT_OPENS_TICKS - 1;
    let _ = sent(&mut rx);
    state.run_tick(0.05).await;
    assert!(
        standing_ways(&state).iter().all(|(_, open)| *open),
        "an hour in"
    );
    let told = sent(&mut rx).into_iter().filter(|(session, packet)| {
        *session == ANN && format!("{packet:?}").contains(DESCENTS_OPEN)
    });
    assert_eq!(told.count(), 1, "she hears it once");

    let (way, _) = standing_ways(&state)[0];
    let ground = state.world.ground_item(way).map_err(|e| e.to_string())?;
    run(
        &mut state,
        GameCommand::Teleport {
            mobile: ann,
            facet: first,
            to: ground.pos,
        },
    )?;
    let on_way = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let (in_view, items) = (state.others_in_view(&on_way), state.items_in_view(&on_way));
    assert!(
        state.take_portal(ANN, ann, &on_way, &in_view, &items).await,
        "the open way down takes her"
    );
    let below = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    assert_eq!(below.facet, second);
    let landing = wilds::embedded()
        .landing(ground.pos, cycle.start_tick, ann)
        .ok_or("a landing")?;
    assert!(
        below.pos.chebyshev_distance(landing) <= 8,
        "by the landing of the region that way leads to: {:?}",
        below.pos
    );
    // Its master is cast out of the first floor, an hour before the second closes.
    let left = pet_left_at(&mut state, bob, second, landing)?;
    state.run_tick(0.05).await;

    state.tick = cycle.start_tick + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    let place = |state: &ShardState, mobile| {
        let seen = state.world.mobile_snapshot(mobile);
        seen.map(|s| (s.facet, s.pos)).map_err(|e| e.to_string())
    };
    assert_eq!(
        place(&state, bob)?,
        (plaza_facet, blue_at),
        "Bob is cast out"
    );
    assert_eq!(place(&state, ann)?.0, second, "Ann stays below");
    assert_eq!(place(&state, left)?.0, second, "so does Bob's horse");
    state.run_tick(0.05).await;
    let (_, next) = state.world.active_cycle().ok_or("the next cycle")?;
    assert!(next.cycle_id > cycle.cycle_id);
    assert!(
        standing_ways(&state).iter().all(|(_, open)| !open),
        "the next cycle's ways down wait"
    );

    state.tick = cycle.start_tick + uo_ecsr::FLOOR2_EXPULSION_TICKS - 1;
    let _ = sent(&mut rx);
    state.run_tick(0.05).await;
    let feats = sent(&mut rx).into_iter().filter(|(session, packet)| {
        *session == ANN && format!("{packet:?}").contains("Você voltou do Labirinto.")
    });
    assert_eq!(feats.count(), 1, "her first return, from the second floor");
    assert_eq!(
        place(&state, ann)?,
        (plaza_facet, blue_at),
        "three hours in, the second floor casts her back"
    );
    assert_eq!(place(&state, left)?, (plaza_facet, blue_at));
    assert_eq!(state.world.floor_rule(second), None);

    state.tick = next.start_tick + uo_ecsr::DESCENT_OPENS_TICKS - 1;
    state.run_tick(0.05).await;
    assert!(
        standing_ways(&state).iter().all(|(_, open)| *open),
        "the next cycle's ways down open"
    );
    assert_eq!(
        state
            .world
            .floor_rule(second)
            .map(|(_, rule)| rule.expulsion_tick),
        Some(next.start_tick + uo_ecsr::FLOOR2_EXPULSION_TICKS)
    );

    let source = state
        .db
        .as_ref()
        .ok_or("a database")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

/// Every way down has its lower end where it leads to, and whoever steps onto it goes back up
/// beside that same way, as often as she likes until the first floor closes (RFC-0045 §4).
#[tokio::test]
async fn whoever_went_down_comes_back_up_beside_the_same_way() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let (first, second) = (
        uo_ecsr::floor_facet(1).ok_or("floor 1")?,
        uo_ecsr::floor_facet(2).ok_or("floor 2")?,
    );
    let place = |state: &ShardState, mobile| {
        let seen = state.world.mobile_snapshot(mobile);
        seen.map(|s| (s.facet, s.pos)).map_err(|e| e.to_string())
    };
    let stands = |state: &ShardState, portal| {
        let ground = state.world.ground_item(portal);
        ground.map(|g| (g.facet, g.pos)).map_err(|e| e.to_string())
    };
    let ends = |state: &ShardState| state.world.portals_of(PortalKind::Ascent);
    let open = |state: &ShardState, end| state.world.portal_gate(end).is_some_and(|g| g.open);
    both_below(&mut state, ann, bob)?;
    let stood: Vec<_> = ends(&state)
        .into_iter()
        .map(|end| stands(&state, end))
        .collect::<Result<_, _>>()?;
    let landings: Vec<_> = wilds::embedded()
        .landings()
        .map(|at| (second, at))
        .collect();
    assert_eq!(stood, landings, "one wherever a way down leads");
    assert!(ends(&state).iter().all(|&end| !open(&state, end)), "closed");

    // Log this tick's commands before the clock jumps.
    ticks(&mut state, 1).await;
    let cycle = open_ways(&mut state).await?;
    assert!(ends(&state).iter().all(|&end| open(&state, end)));
    for (way, _) in standing_ways(&state) {
        let (_, above) = stands(&state, way)?;
        let landing = wilds::embedded()
            .landing(above, cycle.start_tick, ann)
            .ok_or("a landing")?;
        for (floor, on, arrives, near) in [
            (first, above, second, landing),
            (second, landing, first, above),
        ] {
            let to = GameCommand::Teleport {
                mobile: ann,
                facet: floor,
                to: on,
            };
            run(&mut state, to)?;
            let at = state.world.mobile_snapshot(ann);
            let at = at.map_err(|e| e.to_string())?;
            let (in_view, items) = (state.others_in_view(&at), state.items_in_view(&at));
            let _ = sent(&mut rx);
            assert!(state.take_portal(ANN, ann, &at, &in_view, &items).await);
            let (facet, pos) = place(&state, ann)?;
            assert_eq!(facet, arrives);
            assert!(
                pos.chebyshev_distance(near) <= crate::portals::ARRIVAL_SPREAD,
                "{pos:?} is not by {near:?}"
            );
        }
        let told = sent(&mut rx).into_iter().filter(|(session, packet)| {
            *session == ANN && format!("{packet:?}").contains("You go back up")
        });
        assert_eq!(told.count(), 1);
        ticks(&mut state, 1).await;
    }

    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, 1).await;
    assert_eq!(
        place(&state, ann)?.0,
        state.config.spawn.0,
        "cast out above"
    );
    ticks(&mut state, 1).await;
    let next = ends(&state);
    assert_eq!(next.len(), landings.len(), "the next cycle's alone stand");
    assert!(next.iter().all(|&end| !open(&state, end)), "and wait");
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Whoever takes a way down can walk from wherever it may arrive to the middle of that landing,
/// in all four regions.
#[test]
fn every_arrival_on_the_second_floor_can_be_left() -> Result<(), String> {
    use crate::portals::ARRIVAL_SPREAD;
    let floor = uo_ecsr::floor_facet(2).ok_or("floor 2")?;
    for terrain in floor_lands()? {
        for landing in wilds::embedded().landings() {
            let ground = terrain.walk_height(floor, landing.x, landing.y, landing.z);
            assert_eq!(ground.map_err(|e| e.to_string())?, Some(landing.z));
            let (drawn, stuck) = arrivals(&terrain, floor, landing, ARRIVAL_SPREAD)?;
            assert_eq!(
                stuck,
                [],
                "of {drawn} tiles by {landing:?}, these cannot be left"
            );
            assert_eq!(drawn, 17 * 17, "nothing stands on a landing");
        }
    }
    Ok(())
}

/// Wherever a cycle draws the ways down, there is floor to stand on them, and to step off. The
/// synthesis of the cavern checks that each nest can be walked to (RFC-0040 §2).
#[test]
fn the_ways_down_stand_on_the_floor_of_a_nest() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let nests: Vec<Point3D> = cavern::embedded()
        .lodes()
        .iter()
        .map(|nest| nest.middle)
        .collect();
    for terrain in floor_lands()? {
        for start_tick in 0..40 {
            for way in wilds::embedded().ways_down(start_tick) {
                assert!(nests.contains(&way), "{way:?}");
                let ground = terrain.walk_height(floor, way.x, way.y, way.z);
                assert_eq!(ground.map_err(|e| e.to_string())?, Some(way.z), "{way:?}");
                let (drawn, stuck) = arrivals(&terrain, floor, way, 2)?;
                assert_eq!((drawn, stuck), (25, Vec::new()), "around {way:?}");
            }
        }
    }
    Ok(())
}

/// Enough ticks for every creature of the floor to rise.
const RISEN: u64 = 40;

/// The floor's creatures as the catalog counts them, less `gone`.
fn full_but(gone: &[(&str, u16)]) -> BTreeMap<String, u16> {
    let species = crate::Content::test_embedded()
        .catalog
        .creatures_of(2, Place::Floor);
    let count = species.map(|species| {
        let dead = gone.iter().filter(|(name, _)| *name == species.name());
        let dead: u16 = dead.map(|(_, dead)| dead).sum();
        (species.name().to_string(), species.count() - dead)
    });
    count.filter(|(_, left)| *left > 0).collect()
}

/// Runs the tick on which the ways down of the running cycle open.
async fn open_ways(state: &mut ShardState) -> Result<uo_ecsr::LabyrinthCycle, String> {
    if state.world.active_cycle().is_none() {
        ticks(state, 1).await;
    }
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.tick = cycle.start_tick + uo_ecsr::DESCENT_OPENS_TICKS - 1;
    ticks(state, 1).await;
    Ok(cycle)
}

/// A whole cycle of the floor: empty until its ways down open, then filled over a few ticks,
/// through a crash too; whoever dies leaves the catalog's loot and stays dead; the first floor's
/// expulsion changes nothing below; the floor's own empties it, and it fills again.
#[tokio::test]
async fn the_second_floor_fills_as_its_ways_open_and_empties_with_its_expulsion()
-> Result<(), String> {
    let (dir, path) = temp_db("floor2-cycle")?;
    let floor = uo_ecsr::floor_facet(2).ok_or("floor 2")?;
    let mut state = boot(&path)?;
    let ann = GameCommand::CreateCharacter {
        account: 7,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    };
    let ann = run(&mut state, ann)?.ok_or("Ann")?;
    state.enlist_explorer(ann);
    ticks(&mut state, SPAWN_PERIOD + 1).await;
    assert_eq!(living(&state, floor), BTreeMap::new(), "the ways are shut");

    let cycle = open_ways(&mut state).await?;
    ticks(&mut state, 4).await;
    let risen: u16 = living(&state, floor).values().sum();
    assert_eq!(risen, 32, "a few a tick");
    let prey = named(&state, "a goblin swordsman")[0];
    slay_one(&mut state, ann, prey).await?;
    ticks(&mut state, 1).await;
    drop(state);
    let mut state = boot(&path)?;
    ticks(&mut state, RISEN).await;
    let gone = [("a goblin swordsman", 1)];
    assert_eq!(living(&state, floor), full_but(&gone), "a crash or not");
    assert_eq!(full_but(&[]).values().sum::<u16>(), 229, "RFC-0045 §3");

    let dullahan = named(&state, "the Dullahan")[0];
    let corpse = slay_one(&mut state, ann, dullahan).await?;
    let held = |item_type: &str| -> u16 {
        let items = state.world.items_in_container(corpse).unwrap_or_default();
        items
            .into_iter()
            .filter_map(|item| state.world.item_stack(item).ok())
            .filter(|stack| stack.item_type.as_deref() == Some(item_type))
            .map(|stack| stack.amount)
            .sum()
    };
    assert!((120..=180).contains(&held(crate::floor1::MAGIC_STONE)));
    assert_eq!(held("DullahanPlate"), 1);
    let told = state.bestiary_lines(ann);
    assert!(
        told.iter()
            .any(|line| line.contains("the Dullahan") && line.contains("killed one")),
        "the kill counts for its essence: {told:?}"
    );
    let wolf = named(&state, "a dire blade wolf")[0];
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: wolf,
    });
    run(&mut state, tame)?;
    let gone = [
        ("a goblin swordsman", 1),
        ("the Dullahan", 1),
        ("a dire blade wolf", 1),
    ];
    ticks(&mut state, 2 * SPAWN_PERIOD).await;
    assert_eq!(living(&state, floor), full_but(&gone), "none came back");

    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, RISEN).await;
    assert_eq!(living(&state, floor), full_but(&gone), "floor 1 closed");
    let old = named(&state, "a kobold");
    state.tick = cycle.start_tick + uo_ecsr::FLOOR2_EXPULSION_TICKS - 1;
    ticks(&mut state, 1).await;
    assert_eq!(living(&state, floor), BTreeMap::new(), "all gone");
    let kept = state
        .world
        .mobile_snapshot(wolf)
        .map_err(|e| e.to_string())?;
    assert_ne!(kept.facet, floor, "her wolf went up");
    let next = open_ways(&mut state).await?;
    assert_eq!(next.cycle_id, cycle.cycle_id + 1);
    ticks(&mut state, RISEN).await;
    assert_eq!(living(&state, floor), full_but(&[]));
    assert!(old.iter().all(|&old| !state.world.contains(old)));
    assert!(replays(&state)? > 0);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// On the floor's own map every creature rises on a tile of a nest of its species, which is in
/// its species' region, and nobody where explorers arrive.
#[tokio::test]
async fn every_creature_of_the_second_floor_rises_in_a_nest_of_its_own() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(2).ok_or("floor 2")?;
    for terrain in floor_lands()? {
        let (mut state, _rx, ..) = plaza().await?;
        state.config.terrain = Some(terrain.clone());
        open_ways(&mut state).await?;
        ticks(&mut state, RISEN).await;
        assert_eq!(living(&state, floor), full_but(&[]));
        let mut tiles = BTreeSet::new();
        for species in crate::Content::test_embedded()
            .catalog
            .creatures_of(2, Place::Floor)
        {
            let nests: Vec<_> = wilds::embedded()
                .nests(species.nest.as_deref().ok_or("a nest")?)
                .collect();
            for creature in named(&state, species.name()) {
                let creature = state.world.mobile_snapshot(creature);
                let at = creature.map_err(|e| e.to_string())?.pos;
                let inside = |nest: &&cavern::Chamber| {
                    at.chebyshev_distance(nest.middle) <= nest.reach.into()
                };
                assert_eq!(nests.iter().filter(inside).count(), 1, "{at:?}");
                tiles.insert((at.x, at.y));
            }
        }
        // A few draws fall on one tile; more would be creatures sent to the middle of a nest.
        assert!(tiles.len() >= 224, "{} tiles for 229", tiles.len());
        for landing in wilds::embedded().landings() {
            let near = state.world.mobiles_in_range(floor, landing, WAKE_RANGE);
            assert_eq!(near, [], "someone waits by {landing:?}");
        }
    }
    Ok(())
}
