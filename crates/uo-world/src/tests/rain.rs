//! Rain and roofs: it puts out fires in the open and none indoors (RFC-0067, Emenda 5), and a
//! player indoors is not sent it (RFC-0024 §3).

use super::city_fire::{HERE, Scene, in_a_house};
use super::floor1::{replays, ticks};
use uo_data::rafdonia::{Filling, WallSide};

use super::portals::{ANN, run, sent};
use super::*;
use crate::weather::{self, STAGE_TICKS, STOP_WEATHER};

/// The first tick of a stage in which it pours over `at`, with the next one still to come.
fn downpour(at: Point3D) -> Result<u64, String> {
    let mut stages = (1..200_000).map(|stage| stage * STAGE_TICKS);
    let pours = |tick: &u64| weather::at(*tick, HERE, at).is_some_and(|it| it.density >= 70);
    stages.find(pours).ok_or_else(|| "no storm".to_string())
}

/// How many ticks a chest burns at `at` once it pours there, if `falls`; the sky is dry otherwise.
async fn burns_for(scene: &mut Scene, at: Point3D, falls: bool) -> Result<u32, String> {
    let state = &mut scene.state;
    state.config.sky.weather = falls;
    state.tick = downpour(at)?;
    let chest = scene.light(at)?;
    let state = &mut scene.state;
    for lasted in 0..400 {
        let burning = state.world.material_state(chest).ok().flatten();
        if burning.is_none_or(|it| !it.ignited) {
            return Ok(lasted);
        }
        ticks(state, 1).await;
    }
    Err("it burns on".to_string())
}

/// A tile of the street with nothing over it, well away from the house.
fn street(scene: &Scene) -> Point3D {
    let (_, at) = scene.state.config.spawn;
    Point3D::new(at.x, at.y + 10, at.z)
}

#[tokio::test]
async fn a_fire_in_the_open_goes_out_sooner_in_the_rain() -> Result<(), String> {
    let mut dry = in_a_house(false, 1).await?;
    let at = street(&dry);
    let on_a_dry_day = burns_for(&mut dry, at, false).await?;

    let mut wet = in_a_house(false, 1).await?;
    let in_the_rain = burns_for(&mut wet, at, true).await?;
    assert!(in_the_rain * 3 < on_a_dry_day * 2);
    let left = wet.state.world.hot_matter();
    assert_eq!(left.len(), 1, "the chest is left, and hot");
    // It cools and dries, and then nothing is wetted any more though it still pours.
    ticks(&mut wet.state, 200).await;
    assert!(!wet.state.world.has_active_chemistry());
    replays(&wet.state)?;
    Ok(())
}

#[tokio::test]
async fn a_fire_under_a_roof_burns_as_on_a_dry_day() -> Result<(), String> {
    // Where clients are not told of the land no house wakes, and only the map knows of the roof.
    for wakes in [true, false] {
        let mut lasted = Vec::new();
        for falls in [false, true] {
            let mut scene = in_a_house(false, 1).await?;
            scene.state.config.live_map = wakes;
            assert!(!scene.state.world.has_structures(), "the house is asleep");
            let hearth = scene.hearth;
            lasted.push(burns_for(&mut scene, hearth, falls).await?);
            assert_eq!(scene.state.world.has_structures(), wakes);
        }
        assert_eq!(lasted[0], lasted[1], "wakes: {wakes}");
    }
    Ok(())
}

/// What is cold is left alone, however near the fire, and so is the ground.
#[tokio::test]
async fn rain_wets_only_what_is_hot() -> Result<(), String> {
    let mut scene = in_a_house(false, 1).await?;
    let at = street(&scene);
    let page = GameCommand::SpawnItem {
        item_type: "parchment".to_string(),
        facet: HERE,
        at: Point3D::new(at.x + 5, at.y, at.z),
        amount: 1,
        hue: None,
    };
    let page = run(&mut scene.state, page)?.ok_or("a page")?;
    burns_for(&mut scene, at, true).await?;
    let state = scene.state.world.material_state(page).ok().flatten();
    assert!(state.is_none_or(|it| it.wetness == 0));
    let marks = scene.state.world.marks_at(HERE, at);
    let puddle = |mark: &uo_ecsr::TerrainMark| mark.mark_kind == uo_ecsr::MarkKind::Puddle;
    assert!(!marks.iter().any(|(_, mark)| puddle(mark)));
    Ok(())
}

/// Ann in the street before a doorway in the south wall of a house, while it pours. The doorway,
/// too, and what reaches her client from here on.
async fn before_a_house_in_the_rain() -> Result<(Scene, Point3D), String> {
    let mut scene = in_a_house(false, 1).await?;
    let state = &mut scene.state;
    let land = state.config.terrain.clone().ok_or("a land")?;
    let island = state.config.rafdonia.clone().ok_or("an island")?;
    let clear = |x: u16, y: u16| land.rest_z(HERE, x, y, 0).ok().flatten() == Some(0);
    let doorway = island.buildings().iter().find_map(|it| {
        let south = it.plan.walls.iter().filter(|it| it.side == WallSide::South);
        let mut ways = south.flat_map(|wall| wall.openings.iter().map(move |way| (wall, way)));
        ways.find_map(|(wall, way)| {
            let (x, y) = way.from;
            let within = |south: u16| it.plan.room_at(x, y + south) == Some(wall.room);
            let walks = way.filling == Filling::Door && it.plan.room_at(x, y + 1).is_none();
            let inside = it.plan.room_at(x, y - 1) == Some(wall.room);
            let way_in = (y - 2..=y + 2).all(|y| clear(x, y)) && clear(x + 1, y + 1);
            (walks && inside && way_in && !within(2)).then_some(Point3D::new(x, y, 0))
        })
    });
    let doorway = doorway.ok_or("no such house")?;
    let go = GameCommand::Teleport {
        mobile: scene.ann,
        facet: HERE,
        to: Point3D::new(doorway.x, doorway.y + 2, 0),
    };
    run(state, go)?;
    state.tick = downpour(doorway)?;
    ticks(state, 1).await;
    assert_eq!(weather_told(&mut scene), [0], "it rains on her");
    Ok((scene, doorway))
}

/// The kinds of weather Ann's client was sent since the last time.
fn weather_told(scene: &mut Scene) -> Vec<u8> {
    let packets = sent(&mut scene.rx).into_iter();
    packets
        .filter_map(|(to, packet)| match packet {
            ServerPacket::SetWeather { kind, .. } if to == ANN => Some(kind),
            _ => None,
        })
        .collect()
}

/// Ann's client asks for `steps` steps that way, a walking pace apart.
async fn walks(scene: &mut Scene, direction: Direction, steps: usize) -> Result<Point3D, String> {
    let state = &mut scene.state;
    let place = |state: &ShardState| state.world.mobile_snapshot(scene.ann);
    for _ in 0..steps {
        let from = place(state).map_err(|e| e.to_string())?;
        for _ in 0..if from.direction == direction { 1 } else { 2 } {
            let sequence = state.sessions.entry(ANN).or_default().expected_move_seq;
            let ask = state.handle_move_request(ANN, direction, false, sequence.raw());
            ask.await;
        }
        let there = place(state).map_err(|e| e.to_string())?.pos;
        if there == from.pos {
            return Err(format!("no step {direction:?} from {there:?}"));
        }
        ticks(state, 8).await;
    }
    Ok(place(state).map_err(|e| e.to_string())?.pos)
}

/// It rains on whoever stands in the street and not on whoever is in a house of the city, asleep
/// as it is, and each is told once (#693).
#[tokio::test]
async fn the_rain_stops_for_a_player_who_goes_indoors() -> Result<(), String> {
    let (mut scene, doorway) = before_a_house_in_the_rain().await?;
    let inside = walks(&mut scene, Direction::North, 4).await?;
    assert_eq!(inside, Point3D::new(doorway.x, doorway.y - 2, 0));
    ticks(&mut scene.state, 20).await;
    assert!(!scene.state.world.has_structures(), "the house is asleep");
    assert_eq!(weather_told(&mut scene), [STOP_WEATHER]);

    walks(&mut scene, Direction::South, 4).await?;
    ticks(&mut scene.state, 20).await;
    assert_eq!(weather_told(&mut scene), [0], "and it rains on her again");
    Ok(())
}

/// Whoever goes in and out of a doorway, or along the wall of a house, is told nothing.
#[tokio::test]
async fn the_rain_does_not_flicker_in_a_doorway() -> Result<(), String> {
    let (mut scene, _) = before_a_house_in_the_rain().await?;
    walks(&mut scene, Direction::North, 1).await?;
    for direction in [Direction::East, Direction::West] {
        walks(&mut scene, direction, 1).await?;
    }
    for _ in 0..6 {
        walks(&mut scene, Direction::North, 1).await?;
        // Also while a stage of the storm begins.
        scene.state.next_weather_check = scene.state.tick;
        ticks(&mut scene.state, 1).await;
        walks(&mut scene, Direction::South, 1).await?;
    }
    ticks(&mut scene.state, 20).await;
    let told = weather_told(&mut scene);
    assert!(told.is_empty(), "{told:?}");
    Ok(())
}
