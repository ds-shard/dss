//! The first floor's creatures (RFC-0043 §5): every rule rises at its full count as a cycle
//! starts, whoever dies or is tamed is not replaced before the next, and neither a restart nor
//! what the last cycle left behind changes that.

use std::collections::BTreeMap;
use std::path::Path;

use super::portals::{ANN, both_below, plaza, run, sent};
use super::*;
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::creatures::SPAWN_PERIOD;
use crate::floor1::FLOOR1_HOME;
use crate::replay::replay;

/// A rule of the shard's config, in Rafdonia or on the first floor.
fn herd(name: &str, facet: Facet, home: Point3D, count: u16) -> CreatureSpawn {
    CreatureSpawn {
        name: name.to_string(),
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
fn living(state: &ShardState, facet: Facet) -> BTreeMap<String, u16> {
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
    let mut count: BTreeMap<_, _> = rules
        .filter(|rule| Some(rule.facet) == floor)
        .map(|rule| (rule.name.clone(), rule.count))
        .collect();
    for &(name, dead) in gone {
        if let Some(left) = count.get_mut(name) {
            *left -= dead;
        }
    }
    count.retain(|_, left| *left > 0);
    count
}

/// The wild creatures called `name`.
fn named(state: &ShardState, name: &str) -> Vec<Serial> {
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
        let fallen = state.world.mobile_snapshot(prey);
        let fallen = fallen.map_err(|e| e.to_string())?;
        let creature = state.world.creature(prey);
        let beside = GameCommand::Teleport {
            mobile: killer,
            facet: fallen.facet,
            to: fallen.pos,
        };
        run(state, beside)?;
        let blow = GameCommand::Strike {
            attacker: killer,
            defender: prey,
            damage: 10_000,
        };
        let corpse = run(state, blow)?.ok_or("a corpse")?;
        state
            .fall(&fallen, creature, corpse, None, Some(killer))
            .await;
    }
    Ok(())
}

/// The commands the shard logged since it booted, run again, end in the world it reached.
/// Returns how many there were.
pub(super) fn replays(state: &ShardState) -> Result<usize, String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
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
    ticks(&mut state, 5).await;
    assert_eq!(living(&state, floor), full_but(&state, &[]));

    slay(&mut state, ann, "a goblin", 2).await?;
    slay(&mut state, ann, "the Deathfiend", 1).await?;
    slay(&mut state, ann, "a cave bat", 1).await?;
    slay(&mut state, ann, "a rabbit", 1).await?;
    let gnome = named(&state, "a gnome")[0];
    let tame = GameCommand::Tame {
        tamer: ann,
        creature: gnome,
    };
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
    ticks(&mut state, 5).await;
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
    let near = Point3D::new(FLOOR1_HOME.x + 2, FLOOR1_HOME.y, FLOOR1_HOME.z);
    let stray = GameCommand::SpawnCreature {
        name: "a stray".to_string(),
        body: 0x00CD,
        hue: 0,
        facet: floor,
        at: near,
        home: near,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    };
    let stray = run(&mut state, stray)?.ok_or("a stray")?;
    let healer = GameCommand::SpawnNpc {
        name: "Mara the healer".to_string(),
        body: 0x0191,
        hue: 0x83EA,
        facet: floor,
        at: near,
        home: near,
        range: 0,
        outfit: default_outfit(0x0191),
    };
    let healer = run(&mut state, healer)?.ok_or("a healer")?;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    state.run_tick(0.05).await;
    assert!(state.world.contains(stray), "the expulsion leaves it there");
    let below = GameCommand::Teleport {
        mobile: ann,
        facet: floor,
        to: FLOOR1_HOME,
    };
    run(&mut state, below)?;
    sent(&mut rx);

    ticks(&mut state, 5).await;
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
    let ann = GameCommand::CreateCharacter {
        account: 7,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    };
    let ann = run(&mut state, ann)?.ok_or("Ann")?;
    ticks(&mut state, 5).await;
    let fiend = *named(&state, "the Deathfiend")
        .first()
        .ok_or("the Deathfiend")?;
    let fallen = state
        .world
        .mobile_snapshot(fiend)
        .map_err(|e| e.to_string())?;
    let creature = state.world.creature(fiend);
    let beside = GameCommand::Teleport {
        mobile: ann,
        facet: fallen.facet,
        to: fallen.pos,
    };
    run(&mut state, beside)?;
    let blow = GameCommand::Strike {
        attacker: ann,
        defender: fiend,
        damage: 10_000,
    };
    let corpse = run(&mut state, blow)?.ok_or("a corpse")?;
    state.fall(&fallen, creature, corpse, None, Some(ann)).await;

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
