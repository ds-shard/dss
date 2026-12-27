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

fn played(island: Option<Arc<RafdoniaTerrain>>) -> ShardConfig {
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
    assert_eq!(city.len(), open.len());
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
        for shift in config.routines.iter().flat_map(|it| &it.shifts) {
            let way = land.find_path(Facet::Felucca, plaza, shift.at, 1_024);
            let way = way.map_err(|e| e.to_string())?;
            assert!(way.is_some(), "seed {seed}: no way to {:?}", shift.at);
        }
    }
    Ok(())
}
