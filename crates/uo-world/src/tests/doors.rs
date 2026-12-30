//! Doors (RFC-0040 §1): who opens them, who does not, and how they shut.

use super::floor1::{replays, ticks};
use super::portals::{ANN, plaza, run, sent};
use super::*;
use crate::doors::way_round;
use uo_ecsr::Door;
use uo_protocol::TEXT_COMMAND_OPEN_DOOR;

const HERE: Facet = Facet::Felucca;
/// A wall runs from north to south at column 11, with one doorway.
const DOORWAY: Point3D = Point3D::new(11, 20, 0);
const ANN_AT: Point3D = Point3D::new(10, 20, 0);
const INSIDE: Point3D = Point3D::new(14, 20, 0);
const DOOR: Door = Door {
    at: DOORWAY,
    graphic: 0x06B3,
    aside: (0, -1),
};
/// Ticks after which an open door is due to shut.
const STANDS_OPEN: u64 = 200;

/// Ann outside a wall with a shut door, looking at it.
async fn before_a_door() -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String>
{
    let (mut state, rx, ann, bob) = plaza().await?;
    state.config.terrain = Some(walled_terrain(|x, y| x == 11 && y != 20)?);
    state.config.labyrinth = None;
    state.config.doors = vec![DOOR];
    state.open_doors = None;
    for (mobile, to) in [(ann, ANN_AT), (bob, Point3D::new(60, 60, 0))] {
        let facet = HERE;
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }
    ticks(&mut state, 1).await;
    let leaf = state
        .world
        .shut_door_at(HERE, Point3D::new(11, 20, 0))
        .ok_or("a door")?;
    let _ = step(&mut state, ann, Direction::East);
    Ok((state, rx, ann, leaf))
}

fn step(state: &mut ShardState, mobile: Serial, direction: Direction) -> Result<(), String> {
    let step = GameCommand::Move {
        mobile,
        direction,
        running: false,
    };
    run(state, step).map(|_| ())
}

fn heard(packets: &[(SessionId, ServerPacket)]) -> Vec<u16> {
    let sound = |(to, packet): &(SessionId, ServerPacket)| match packet {
        ServerPacket::PlaySound { sound, pos } if *to == ANN && *pos == DOORWAY => Some(*sound),
        _ => None,
    };
    packets.iter().filter_map(sound).collect()
}

#[tokio::test]
async fn a_player_opens_a_door_and_it_shuts_behind_them() -> Result<(), String> {
    let (mut state, mut rx, ann, leaf) = before_a_door().await?;
    assert!(step(&mut state, ann, Direction::East).is_err_and(|why| why.contains("Blocked")));
    sent(&mut rx);
    state.handle_double_click(ANN, leaf, false).await;
    assert!(!state.world.is_barrier(leaf));
    let packets = sent(&mut rx);
    assert_eq!(heard(&packets), [0xEA]);
    let shown = packets
        .iter()
        .any(|(to, packet)| *to == ANN && format!("{packet:?}").contains(&format!("{leaf:?}")));
    assert!(shown, "it swings on her screen: {packets:?}");

    // It stays open while she stands in it, however long.
    step(&mut state, ann, Direction::East)?;
    ticks(&mut state, STANDS_OPEN + 100).await;
    assert!(!state.world.is_barrier(leaf));
    step(&mut state, ann, Direction::East)?;
    ticks(&mut state, 30).await;
    assert!(state.world.is_barrier(leaf), "shut behind her");
    assert_eq!(heard(&sent(&mut rx)), [0xF1]);

    // Opened and shut by hand, and out of reach.
    for shut in [false, true] {
        state.handle_double_click(ANN, leaf, false).await;
        assert_eq!(state.world.is_barrier(leaf), shut);
    }
    let away = GameCommand::Teleport {
        mobile: ann,
        facet: HERE,
        to: INSIDE,
    };
    run(&mut state, away)?;
    state.handle_double_click(ANN, leaf, false).await;
    assert!(state.world.is_barrier(leaf), "too far");
    ticks(&mut state, 1).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// The classic client asks for the door ahead by itself as its player walks into it.
#[tokio::test]
async fn the_clients_own_command_opens_the_door_ahead() -> Result<(), String> {
    let (mut state, _rx, ann, leaf) = before_a_door().await?;
    let open = ClientPacket::TextCommand {
        kind: TEXT_COMMAND_OPEN_DOOR,
        text: String::new(),
    };
    assert!(open.opens_door() && open.used_skill().is_none());
    state.open_the_door_ahead(ANN).await;
    assert!(!state.world.is_barrier(leaf));
    // Once more leaves it open: the client asks at every step.
    state.open_the_door_ahead(ANN).await;
    assert!(!state.world.is_barrier(leaf));
    step(&mut state, ann, Direction::East)
}

fn spawn(state: &mut ShardState, body: u16, at: Point3D) -> Result<Serial, String> {
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "somebody".to_string(),
        key: Some(RuleKey::of("somebody")),
        body,
        hue: 0,
        facet: HERE,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    });
    run(state, spawn)?.ok_or_else(|| "a creature".to_string())
}

#[tokio::test]
async fn a_person_walks_in_and_a_beast_waits_outside() -> Result<(), String> {
    let (mut state, _rx, _ann, leaf) = before_a_door().await?;
    let near = Point3D::new(8, 22, 0);
    let (person, dog) = (
        spawn(&mut state, 0x0190, near)?,
        spawn(&mut state, 0x00D9, near)?,
    );
    let terrain = state.config.terrain.clone().ok_or("a land")?;
    let way = |state: &ShardState, who| {
        let ends = (near, INSIDE);
        way_round(&state.world, &terrain, (HERE, Some(who)), ends, 4_096)
    };
    assert!(way(&state, person).is_some());
    let through = way(&state, dog);
    assert!(through.is_none_or(|way| way.len() > 20), "not by the door");

    for who in [person, dog] {
        state.wander.keep_to(who, INSIDE, 0, state.tick);
    }
    let mut opened = false;
    for _ in 0..200 {
        ticks(&mut state, 1).await;
        opened |= !state.world.is_barrier(leaf);
        let (_, at) = state.world.entity_tile(person).map_err(|e| e.to_string())?;
        if at == INSIDE {
            break;
        }
    }
    let (_, at) = state.world.entity_tile(person).map_err(|e| e.to_string())?;
    assert_eq!(at, INSIDE);
    assert!(opened, "through the door");
    Ok(())
}

/// Every building of the city has its doors, they hang once, and behind them everyone at a post
/// can still be reached on foot.
#[tokio::test]
async fn the_doors_of_the_city_hang_once() -> Result<(), String> {
    let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let (mut state, _rx, ann, _) = plaza().await?;
    let mut config = ShardConfig {
        rafdonia: Some(island),
        ..ShardConfig::default()
    };
    let at = config.rafdonia.as_ref().ok_or("an island")?.plaza();
    crate::plaza::play_rafdonia_plaza(&mut config, at);
    state.config.terrain = Some(land);
    state.config.doors = config.doors;
    state.open_doors = None;
    let before = state.world.snapshot().entities.len();
    let started = std::time::Instant::now();
    ticks(&mut state, 1).await;
    let hung = started.elapsed();
    let doors = state.world.doors(HERE);
    println!(
        "{} doors in {hung:?}, {before} entities before",
        doors.len()
    );
    assert_eq!(doors.len(), state.config.doors.len());
    assert!(doors.len() > 3_000);
    state.open_doors = None;
    ticks(&mut state, 1).await;
    assert_eq!(state.world.doors(HERE), doors, "none is hung anew");

    let terrain = state.config.terrain.clone().ok_or("a land")?;
    let mut shut_out = 0;
    for npc in config.npcs.iter().step_by(40) {
        let ends = (
            crate::creatures::snapped(Some(&terrain), HERE, at),
            npc.home,
        );
        let way = |who| way_round(&state.world, &terrain, (HERE, who), ends, 200_000);
        assert!(way(Some(ann)).is_some(), "{} is shut in", npc.name);
        shut_out += u32::from(way(None).is_none());
    }
    assert!(shut_out > 0, "a beast is kept out of somewhere");

    // One gets to a bedroom upstairs through its door, and a beast does not.
    let island = config.rafdonia.as_ref().ok_or("an island")?;
    let house = island.buildings().iter().find_map(|it| {
        let above = it.above.first()?;
        let leaf = above.leaves().next()?;
        Some((it.door, leaf.at))
    });
    let (street, leaf) = house.ok_or("a house with rooms upstairs")?;
    let street = Point3D::new(street.0, street.1, 0);
    let doorway = Point3D::new(leaf.0, leaf.1, uo_data::rafdonia::STOREY);
    assert!(state.world.shut_door_at(HERE, doorway).is_some());
    let ends = (
        crate::creatures::snapped(Some(&terrain), HERE, street),
        doorway,
    );
    let way = |who| way_round(&state.world, &terrain, (HERE, who), ends, 20_000);
    assert!(way(Some(ann)).is_some(), "up to {doorway:?}");
    assert!(way(None).is_none());
    Ok(())
}

#[tokio::test]
async fn a_doors_first_context_option_is_abrir_then_fechar() -> Result<(), String> {
    let (mut state, mut rx, _ann, leaf) = before_a_door().await?;
    state.sessions.entry(ANN).or_default().capabilities = uo_types::Capabilities::MENU_TEXT;

    let first_entry = |packets: &[(SessionId, ServerPacket)]| {
        packets.iter().find_map(|(to, packet)| match packet {
            ServerPacket::TextMenu(menu) if *to == ANN => menu.entries.first().cloned(),
            _ => None,
        })
    };

    // Shut door: first option is Abrir (and hinted as `first`).
    sent(&mut rx);
    state.handle_menu_request(ANN, leaf).await;
    let open_entry = first_entry(&sent(&mut rx)).ok_or("a menu for the shut door")?;
    assert_eq!(open_entry.label, "Abrir");
    assert!(open_entry.hint.first, "Abrir must be the default action");

    // Picking Abrir opens the door.
    state.handle_menu_pick(ANN, leaf, open_entry.index).await;
    assert!(!state.world.is_barrier(leaf), "door should now be open");

    // Open door: first option is Fechar (and hinted as `first`).
    sent(&mut rx);
    state.handle_menu_request(ANN, leaf).await;
    let close_entry = first_entry(&sent(&mut rx)).ok_or("a menu for the open door")?;
    assert_eq!(close_entry.label, "Fechar");
    assert!(close_entry.hint.first, "Fechar must be the default action");

    // Picking Fechar shuts the door again.
    state.handle_menu_pick(ANN, leaf, close_entry.index).await;
    assert!(state.world.is_barrier(leaf), "door should now be shut");
    Ok(())
}
