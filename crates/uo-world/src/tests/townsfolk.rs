//! The city's shops and public buildings are kept: whoever serves there stands behind the
//! counter, under the roof, and sells what exists.

use std::collections::BTreeSet;
use std::sync::Arc;

use uo_data::RafdoniaTerrain;
use uo_data::rafdonia::BuildingKind;

use super::*;
use crate::plaza::play_rafdonia_plaza;

fn island() -> Result<Arc<RafdoniaTerrain>, String> {
    let (width, height) = Facet::Felucca.dimensions();
    let island = RafdoniaTerrain::new(42, width, height).map_err(|e| e.to_string())?;
    Ok(Arc::new(island))
}

pub(super) fn played(island: Option<Arc<RafdoniaTerrain>>) -> ShardConfig {
    let plaza = island.as_ref().map_or(super::plaza::PLAZA, |it| it.plaza());
    let mut config = ShardConfig {
        rafdonia: island,
        ..ShardConfig::default()
    };
    play_rafdonia_plaza(&mut config, plaza);
    config
}

#[test]
fn every_public_door_has_somebody_behind_it_and_a_sign() -> Result<(), String> {
    let island = island()?;
    let (config, alone) = (played(Some(Arc::clone(&island))), played(None));
    let open: Vec<_> = island
        .buildings()
        .iter()
        .filter(|it| !it.kind.is_home())
        .collect();
    // The plaza's own people come first and keep their posts.
    let (plaza, city) = config.npcs.split_at(alone.npcs.len());
    assert_eq!(plaza.len(), alone.npcs.len());
    assert!(
        plaza
            .iter()
            .zip(&alone.npcs)
            .all(|(a, b)| (&a.name, &a.key) == (&b.name, &b.key))
    );
    let (homes, city): (Vec<_>, Vec<_>) =
        (city.iter()).partition(|npc| npc.key.as_str() == "city_resident");
    assert_eq!(city.len(), open.len());
    let all = island.buildings().len() - open.len();
    let share = homes.len() * 1_000 / all;
    assert!((200..300).contains(&share), "{share} in 1000 homes");
    let mut taken = BTreeSet::new();
    for npc in &config.npcs {
        assert!(
            taken.insert((npc.home.x, npc.home.y)),
            "{} shares a post",
            npc.name
        );
    }
    for (npc, building) in city.iter().zip(&open) {
        assert_eq!(
            Some((npc.home.x, npc.home.y)),
            building.post,
            "{}",
            npc.name
        );
        assert!(!plaza.iter().any(|it| it.key == npc.key), "{}", npc.name);
        let sells = building.kind.is_trade();
        assert_eq!(!npc.sells.is_empty(), sells, "{}", npc.name);
        let sign = building.name.as_deref().ok_or("a name")?;
        let hung = config.item_types.iter().any(|it| it.name == sign);
        assert!(hung, "{sign} has no sign");
    }
    // Every service the shard has a role for is somewhere in the city.
    for &role in NpcRole::ALL {
        if role != NpcRole::Healer {
            let kept = city.iter().any(|npc| npc.role == Some(role));
            assert!(kept, "nobody in the city is {}", role.as_str());
        }
    }
    for smithy in open.iter().filter(|it| it.kind == BuildingKind::Smithy) {
        for &(_, (x, y)) in &smithy.fixtures {
            let stands = config.items.iter().any(|it| (it.at.x, it.at.y) == (x, y));
            assert!(stands, "{smithy:?}");
        }
    }
    Ok(())
}

/// With a roof and a storey over it, a post is still the shop's floor, and so is where what is
/// dropped there comes to rest.
#[test]
fn whoever_keeps_a_shop_stands_on_its_floor_and_not_on_its_roof() -> Result<(), String> {
    let (data, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let config = played(Some(Arc::clone(&island)));
    let mut roofed = 0;
    for npc in &config.npcs {
        let snapped = crate::creatures::snapped(Some(&data), npc.facet, npc.home);
        assert_eq!(snapped, npc.home, "{}", npc.name);
        let top = data.top_z(npc.facet, npc.home.x, npc.home.y);
        roofed += u32::from(top.map_err(|e| e.to_string())?.is_some_and(|z| z > 0));
    }
    assert!(roofed >= 40, "{roofed} posts are under a roof");
    Ok(())
}

/// The plaza's own people go to the inn and to where they sleep (`routines.rs`), whatever the
/// city's edges are dressed with.
#[test]
fn nothing_stands_where_the_townsfolk_eat_and_sleep() -> Result<(), String> {
    for seed in [42, 7, 24_301] {
        let stand_in = crate::stand_in::stand_in_rafdonia(seed);
        let (land, island) = stand_in.map_err(|e| e.to_string())?;
        let plaza = island.plaza();
        let config = played(Some(island));
        assert!(!config.routines.is_empty());
        let of_the_plaza = config.routines.iter().filter(|it| it.home.is_none());
        for shift in of_the_plaza.flat_map(|it| &it.shifts) {
            let way = land.find_path(Facet::Felucca, plaza, shift.at, 1_024);
            let way = way.map_err(|e| e.to_string())?;
            assert!(way.is_some(), "seed {seed}: no way to {:?}", shift.at);
        }
    }
    Ok(())
}

/// Whoever lives in the city gets on foot, through doors and up stairs, to every place of its day,
/// and is never sent into a wall.
#[tokio::test]
async fn the_people_of_the_city_walk_their_day() -> Result<(), String> {
    let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let (mut state, _rx, ann, _) = super::portals::plaza().await?;
    let config = played(Some(island));
    state.config.terrain = Some(Arc::clone(&land));
    state.config.doors.clone_from(&config.doors);
    state.hang_doors();
    let (mut days, mut upstairs, mut walks, mut far) = (0, 0, 0, Vec::new());
    for day in config.routines.iter().filter(|it| it.home.is_some()) {
        let home = day.home.ok_or("a home")?;
        days += 1;
        for shift in &day.shifts {
            let rests = land.rest_z(Facet::Felucca, shift.at.x, shift.at.y, shift.at.z);
            assert_eq!(rests.ok().flatten(), Some(shift.at.z), "{day:?}");
            upstairs += u32::from(shift.at.z > 0);
            walks += 2;
            let walker = (Facet::Felucca, Some(ann));
            let nodes = crate::creatures::ERRAND_PATH_NODES;
            for way in [(home, shift.at), (shift.at, home)] {
                if crate::doors::way_round(&state.world, &land, walker, way, nodes).is_none() {
                    far.push((shift.activity, way));
                }
            }
        }
    }
    assert!(days > 400 && upstairs > 100, "{days} {upstairs}");
    // Whoever finds none stays where it is, and is there once nobody looks on.
    assert!(far.len() * 100 < walks, "{} of {walks}: {far:?}", far.len());
    Ok(())
}

/// At night somebody of the city goes up to its bed while a player looks on, and comes down in the
/// morning.
#[tokio::test]
async fn somebody_goes_up_to_bed_at_night() -> Result<(), String> {
    let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let (mut state, _rx, ann, _) = super::portals::plaza().await?;
    let config = played(Some(island));
    let up = |it: &&crate::routines::Routine| it.shifts.iter().any(|shift| shift.at.z > 0);
    let day = config.routines.iter().find(up).ok_or("a bed upstairs")?;
    let (home, bed) = (day.home.ok_or("a home")?, day.shifts[0]);
    let post = |npc: &&NpcSpawn| npc.home == home;
    state.config.npcs = config.npcs.iter().filter(post).cloned().collect();
    state.config.routines = vec![day.clone()];
    state.config.terrain = Some(land);
    state.config.doors.clone_from(&config.doors);
    state.config.labyrinth = None;
    state.config.creatures = Vec::new();
    state.open_doors = None;
    let beside = Point3D::new(home.x, home.y, 0);
    let (facet, mobile) = (Facet::Felucca, ann);
    let go = GameCommand::Teleport {
        mobile,
        facet,
        to: beside,
    };
    super::portals::run(&mut state, go)?;
    let hour = |state: &ShardState| crate::sky::time_at(state.tick, facet, home.x).0;
    let mut slept = false;
    for _ in 0..24 * 60 * 100 {
        state.run_tick(0.05).await;
        let Some(&(npc, _)) = crate::npcs::at_their_posts(&state.world, &state.config.npcs).first()
        else {
            continue;
        };
        let at = state
            .world
            .mobile_snapshot(npc)
            .map_err(|e| e.to_string())?
            .pos;
        if at == bed.at {
            slept = true;
            assert!(state.is_asleep(npc));
        } else if slept && at == home {
            assert!((5..10).contains(&hour(&state)), "up at {}", hour(&state));
            return Ok(());
        }
    }
    Err(format!("slept: {slept}"))
}
