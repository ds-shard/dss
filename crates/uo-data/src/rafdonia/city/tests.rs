//! Every seed's city holds together: whatever stands in it, one walks from a bridge to the
//! square, to every door and up to whoever serves behind it.

use std::collections::{BTreeMap, BTreeSet};

use uo_types::Facet;

use super::art::piece as piece_of;
use super::canvas::{Side, moved};
use super::*;
use crate::atlas::BuildingPiece;
use crate::rafdonia::RafdoniaTerrain;

const SEEDS: [u64; 6] = [0x5EED, 1, 2, 3, 0xDEAD_BEEF, u64::MAX];

fn rafdonia(seed: u64) -> Result<RafdoniaTerrain, DataError> {
    let (width, height) = Facet::Felucca.dimensions();
    RafdoniaTerrain::new(seed, width, height)
}

/// Runs `check` on every district of every seed, a thread a seed.
fn every_district(check: impl Fn(&str, u8, &Plan, &Land<'_>) + Sync) {
    std::thread::scope(|threads| {
        for seed in SEEDS {
            let check = &check;
            threads.spawn(move || {
                let terrain = match rafdonia(seed) {
                    Ok(terrain) => terrain,
                    Err(err) => panic!("seed {seed:#x}: {err}"),
                };
                let land = terrain.land();
                for id in 1..=DISTRICT_COUNT as u8 {
                    let district = terrain.city.district(&land, id);
                    let label = format!("seed {seed:#x} district {id}");
                    check(&label, id, &district.plan, &land);
                }
            });
        }
    });
}

/// The canvas knows of everything that may stop someone, so what it calls walkable is.
#[test]
fn nothing_stands_where_the_plan_says_one_can_walk() {
    every_district(|label, _, plan, _| {
        for piece in &plan.canvas.pieces {
            let (y, x) = piece.at;
            assert!(
                plan.canvas.is_own((x, y)),
                "{label}: {piece:?} off its land"
            );
            if piece.z < 20 && !art::is_underfoot(piece.id) {
                assert!(plan.canvas.is_solid((x, y)), "{label}: {piece:?}");
            }
        }
    });
}

#[test]
fn every_door_every_counter_and_every_bridge_is_one_walk_from_the_square() {
    every_district(|label, id, plan, land| {
        let canvas = &plan.canvas;
        let within = canvas.area;
        // One goes round by a deck where it cuts a corner of the land off.
        let deck = |tile: Tile| {
            let on = |&(w, n, e, s): &(i32, i32, i32, i32)| Area::new(w, n, e, s).contains(tile);
            land.decks.iter().any(on)
        };
        let walks = |tile: Tile| canvas.is_walkable(tile) || deck(tile);
        let reached = canvas.reach(&[land.core.seed_of(id)], within, walks);
        let at = |(x, y): Tile| {
            reached[((y - within.north) * within.width() + x - within.west) as usize]
        };
        for it in &plan.buildings {
            let (kind, lot) = (it.design.kind, it.design.lot);
            assert!(
                at(it.step),
                "{label}: the door of {kind:?} at {:?}",
                it.step
            );
            for tile in lot
                .tiles()
                .chain(it.design.wing.into_iter().flat_map(Area::tiles))
            {
                assert!(
                    !walks(tile) || at(tile),
                    "{label}: {kind:?} is cut at {tile:?}"
                );
            }
            assert_eq!(
                it.post.is_some(),
                !kind.is_home(),
                "{label}: {kind:?} {lot:?}"
            );
            // Who serves is reached over the counter or round it.
            assert!(
                it.post.is_none_or(at),
                "{label}: {kind:?} {lot:?} {:?}",
                it.post
            );
        }
        // Everything a deck lands on.
        let mut landings = 0;
        for &(west, north, east, south) in &land.decks {
            for tile in Area::new(west, north, east, south).tiles() {
                for side in Side::ALL {
                    let next = moved(tile, side, 1);
                    if canvas.is_own(next) {
                        landings += 1;
                        assert!(at(next), "{label}: the bridge lands on {next:?}");
                    }
                }
            }
        }
        assert!(landings > 0, "{label} has no bridge");
        // Squares, gardens and streets: next to nothing is shut in.
        let open = within
            .tiles()
            .filter(|&tile| walks(tile) && canvas.is_outdoors(tile));
        let (shut, all) = open.fold((0, 0), |(shut, all), tile| {
            (shut + u32::from(!at(tile)), all + 1)
        });
        assert!(
            shut * 100 < all,
            "{label}: {shut} of {all} tiles are shut in"
        );
    });
}

/// The manifest's buildings are all there, whatever land the seed gives a district.
#[test]
fn every_district_has_what_the_manifest_asks_of_it() -> Result<(), DataError> {
    let manifest = CityManifest::embedded()?;
    every_district(|label, id, plan, _| {
        let spec = &manifest.districts[usize::from(id) - 1];
        let mut wanted: Vec<BuildingKind> =
            spec.public.iter().chain(&spec.trades).copied().collect();
        let built = plan.buildings.iter().map(|it| it.design.kind);
        let mut built: Vec<BuildingKind> = built.filter(|kind| !kind.is_home()).collect();
        wanted.sort_unstable();
        built.sort_unstable();
        assert_eq!(built, wanted, "{label}");
        let homes = plan.buildings.len() - built.len();
        assert!(homes >= 25, "{label}: {homes} homes");
        for kind in [BuildingKind::Smithy] {
            for it in plan.buildings.iter().filter(|it| it.design.kind == kind) {
                assert_eq!(it.fixtures.len(), 2, "{label}: a smithy with no forge");
            }
        }
    });
    Ok(())
}

/// The way through a doorway is clear from the ground to over one's head.
#[test]
fn no_wall_or_gable_hangs_in_a_doorway() {
    every_district(|label, _, plan, _| {
        let canvas = &plan.canvas;
        for piece in &plan.canvas.pieces {
            let (y, x) = piece.at;
            if canvas.is_opened((x, y)) && piece.z < 20 {
                let floor = matches!(piece_of(piece.id), Some(BuildingPiece::Floor(_)));
                assert!(floor && piece.z == 0, "{label}: {piece:?}");
            }
        }
    });
}

#[test]
fn the_city_is_the_same_every_time_and_another_with_another_seed() -> Result<(), DataError> {
    let (a, b, other) = (rafdonia(1)?, rafdonia(1)?, rafdonia(2)?);
    // Asked for in another order.
    let place = (3000, 2000);
    let pos = crate::terrain::BlockPos::new(place.0 / 8, place.1 / 8);
    let early = crate::terrain::TerrainSource::static_block(&b, pos)?;
    assert_eq!(a.buildings(), b.buildings());
    assert_eq!(a.places(), b.places());
    assert_eq!(crate::terrain::TerrainSource::static_block(&a, pos)?, early);
    let shapes = |terrain: &RafdoniaTerrain| -> BTreeSet<_> {
        terrain.buildings().iter().map(|it| it.bounds).collect()
    };
    let (ours, theirs) = (shapes(&a), shapes(&other));
    let shared = ours.intersection(&theirs).count();
    assert!(
        shared * 20 < ours.len(),
        "{shared} of {} the same",
        ours.len()
    );
    Ok(())
}

#[test]
fn whoever_serves_has_a_name_and_a_sign_to_be_found_by() -> Result<(), DataError> {
    let terrain = rafdonia(0x5EED)?;
    let mut signs: BTreeMap<&str, u32> = BTreeMap::new();
    for it in terrain.buildings() {
        let open = !it.kind.is_home();
        assert_eq!(
            [it.name.is_some(), it.keeper.is_some(), it.post.is_some()],
            [open; 3],
            "{it:?}"
        );
        let (west, north, east, south) = it.bounds;
        let inside =
            |(x, y): (u16, u16)| (west..=east).contains(&x) && (north..=south).contains(&y);
        assert!(it.post.is_none_or(inside), "{it:?}");
        assert_eq!(terrain.district_at(it.door.0, it.door.1), Some(it.district));
        *signs.entry(it.name.as_deref().unwrap_or("")).or_default() += 1;
    }
    signs.remove("");
    let twice: Vec<_> = signs.iter().filter(|(_, count)| **count > 1).collect();
    assert!(twice.is_empty(), "two places share a name: {twice:?}");
    assert!(signs.len() > 80, "{} places to go", signs.len());
    assert_eq!(terrain.district_name(1), "Kardon");
    assert_eq!(terrain.district_name(0), "");
    Ok(())
}

#[test]
fn a_manifest_that_makes_no_sense_is_refused() {
    let good = include_str!("../../../../../data/rafdonia/city.toml");
    assert!(CityManifest::from_toml(good).is_ok());
    for (from, to, why) in [
        (
            "character = \"court\"",
            "character = \"courts\"",
            "no character",
        ),
        (
            "walls = [\"white_marble\"",
            "walls = [\"jelly\"",
            "unknown walls",
        ),
        (
            "roofs = [\"slate\", \"terrace\"",
            "roofs = [\"straw\", \"terrace\"",
            "unknown roofs",
        ),
        ("blocks = [32, 46]", "blocks = [12, 46]", "blocks"),
        (
            "trades = [\"armorer\", \"weaponsmith\"",
            "trades = [\"bank\", \"weaponsmith\"",
            "no trade",
        ),
        ("size = [20, 26]", "size = [20, 90]", "no size"),
        ("name = \"Noumtree\"", "name = \"Kardon\"", "two districts"),
        ("[[districts]] # 13", "[[district]]", "unknown field"),
    ] {
        let bad = good.replacen(from, to, 1);
        assert_ne!(bad, good, "{from}");
        let Err(err) = CityManifest::from_toml(&bad) else {
            panic!("{to} is let through");
        };
        let err = err.to_string();
        assert!(err.contains(why), "{to}: {err}");
    }
}

/// A client reads so many statics of a block and no more ([`crate::live`]).
#[test]
fn a_client_reads_every_block_of_the_city_whole() -> Result<(), DataError> {
    let terrain = rafdonia(1)?;
    let (ox, oy) = terrain.origin();
    let (west, north, side) = ((ox + 600) / 8, (oy + 600) / 8, super::super::CORE_SIDE / 8);
    let mut most = 0;
    for x in west..west + side {
        for y in north..north + side {
            let pos = crate::terrain::BlockPos::new(x, y);
            most = most.max(crate::live::LiveBlock::of(&terrain, pos)?.statics.len());
        }
    }
    assert!(most > 0);
    Ok(())
}
