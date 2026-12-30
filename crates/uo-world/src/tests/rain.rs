//! Rain puts out fires in the open, and none under a roof (RFC-0067, Emenda 5).

use super::city_fire::{HERE, Scene, in_a_house};
use super::floor1::{replays, ticks};
use super::portals::run;
use super::*;
use crate::weather::{self, STAGE_TICKS};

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
