//! Every seed's city holds together: whatever stands in it, one walks from a bridge to the
//! square, to every door and up to whoever serves behind it.

use std::collections::{BTreeMap, BTreeSet};

use uo_types::Facet;

use super::art::piece as piece_of;
use super::canvas::{Side, moved};
use super::drawn::Drawing;
use super::*;
use crate::atlas::BuildingPiece;
use crate::places::{Body, Materials, Place, Places};
use crate::rafdonia::RafdoniaTerrain;
use crate::rafdonia::chart::Ward;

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
        let reached = canvas.reach(&[land.core.center_of(id)], within, walks);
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
        assert!(homes >= 20, "{label}: {homes} homes");
        for kind in [BuildingKind::Smithy] {
            for it in plan.buildings.iter().filter(|it| it.design.kind == kind) {
                assert_eq!(it.fixtures.len(), 2, "{label}: a smithy with no forge");
            }
        }
    });
    Ok(())
}

/// The chart's streets, marshes, graveyard and forts are what stands there.
#[test]
fn the_city_keeps_to_the_chart() {
    every_district(|label, id, plan, land| {
        let canvas = &plan.canvas;
        let own = || canvas.area.tiles().filter(|&tile| canvas.is_own(tile));
        let ward = |(x, y): Tile| land.core.ward(x, y);
        for tile in own() {
            let garrison = plan
                .buildings
                .iter()
                .any(|it| it.design.kind == BuildingKind::Barracks && it.design.lot.contains(tile));
            match ward(tile) {
                Ward::Built => {}
                Ward::Fort => assert!(canvas.is_outdoors(tile) || garrison, "{label}: {tile:?}"),
                it => assert!(canvas.is_outdoors(tile), "{label}: {it:?} {tile:?}"),
            }
        }
        let count = |wanted: Ward| own().filter(|&tile| ward(tile) == wanted).count();
        assert!(count(Ward::Street) > 1_000, "{label}");
        assert_eq!(count(Ward::Graves) > 0, id == 13, "{label}");
        // With its two gates shut, nobody gets into a fort.
        let fort = own().find(|&tile| ward(tile) == Ward::Fort);
        assert_eq!(fort.is_some(), [2, 9].contains(&id), "{label}");
        let in_fort = |tile: Tile| ward(tile) == Ward::Fort;
        let gates: Vec<Tile> = own()
            .filter(|&tile| in_fort(tile) && canvas.is_walkable(tile))
            .filter(|&tile| {
                let mut around = Side::ALL.into_iter().map(|side| moved(tile, side, 1));
                around.any(|next| !in_fort(next))
            })
            .collect();
        assert_eq!(gates.len(), if fort.is_some() { 6 } else { 0 }, "{label}");
        let shut = |tile: Tile| canvas.is_walkable(tile) && !gates.contains(&tile);
        let reached = canvas.reach(&[land.core.center_of(id)], canvas.area, shut);
        let inside = canvas.area.tiles().zip(reached);
        let inside = inside.filter(|&(tile, reached)| reached && in_fort(tile));
        assert_eq!(inside.count(), 0, "{label}");
    });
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
            [it.name.is_some() && !it.drawn || open, it.post.is_some()],
            [open; 2],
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

/// The plan of a building says what stands there, storey by storey: its rooms are all its floor,
/// each of its walls is a wall, what opens one is a gap or a window, and one walks from the street,
/// or from the head of the stairs, to every room through the doorways it lists.
#[test]
fn the_plan_of_a_building_is_what_stands() -> Result<(), DataError> {
    for seed in [0x5EED, 1, 24_301] {
        let terrain = rafdonia(seed)?;
        let land = terrain.land();
        let (ox, oy) = terrain.city.origin;
        let here = |(x, y): (u16, u16)| (i32::from(x) - ox, i32::from(y) - oy);
        let (mut uses, mut upstairs) = (BTreeSet::new(), BTreeSet::new());
        for it in terrain.buildings() {
            let drawn = &terrain.city.district(&land, it.district).plan;
            let storeys = std::iter::once(&drawn.canvas).chain(&drawn.above);
            let from = it.stairs.iter().zip(&it.above).map(|(stairs, plan)| {
                let room = plan.room_at(stairs.head.0, stairs.head.1);
                room.map_or(Beyond::Outdoors, Beyond::Room)
            });
            let from = std::iter::once(Beyond::Outdoors).chain(from);
            let plans = std::iter::once(&it.plan).chain(&it.above);
            for ((canvas, plan), from) in storeys.zip(plans).zip(from) {
                let label = format!(
                    "seed {seed:#x} {:?} {:?} storey {}",
                    it.kind, it.bounds, canvas.storey
                );
                let used = plan.rooms.iter().map(|room| room.usage);
                match canvas.storey {
                    0 => uses.extend(used),
                    _ => upstairs.extend(used),
                }
                stands(&label, canvas, plan, it.bounds, here);
                assert_eq!(
                    entered(plan, from).len(),
                    plan.rooms.len() + usize::from(from == Beyond::Outdoors),
                    "{label}: {plan:?}"
                );
            }
        }
        assert_eq!(
            (uses.len(), upstairs.len()),
            (8, 4),
            "{uses:?} {upstairs:?}"
        );
    }
    Ok(())
}

/// What the doorways of `plan` let one get to from `from`.
fn entered(plan: &BuildingPlan, from: Beyond) -> BTreeSet<Beyond> {
    let mut reached = BTreeSet::from([from]);
    loop {
        let before = reached.len();
        for (room, beyond) in plan.doorways() {
            let room = Beyond::Room(room);
            if reached.contains(&room) || reached.contains(&beyond) {
                reached.extend([room, beyond]);
            }
        }
        if reached.len() == before {
            assert!(!reached.contains(&Beyond::Neighbour));
            return reached;
        }
    }
}

/// Checks the rooms and the walls of `plan` against the storey `canvas` is of.
fn stands(
    label: &str,
    canvas: &Canvas,
    plan: &BuildingPlan,
    bounds: (u16, u16, u16, u16),
    here: impl Fn((u16, u16)) -> Tile,
) {
    let mut floor = BTreeSet::new();
    for room in &plan.rooms {
        for &[west, north, east, south] in &room.floor {
            for tile in (north..=south).flat_map(|y| (west..=east).map(move |x| (x, y))) {
                assert!(floor.insert(tile), "{label}: {tile:?} twice");
                assert_eq!(plan.room_at(tile.0, tile.1), Some(room.id), "{label}");
            }
        }
    }
    let of = |&tile: &(u16, u16)| canvas.building(here(tile));
    let numbers: BTreeSet<u32> = floor.iter().map(of).collect();
    assert_eq!(numbers.len(), 1, "{label}");
    let (west, north, east, south) = bounds;
    let lot = (north..=south).flat_map(|y| (west..=east).map(move |x| (x, y)));
    let missed = lot
        .filter(|tile| numbers.contains(&of(tile)) && !floor.contains(tile))
        .count();
    assert_eq!(missed, 0, "{label}: floor in no room");

    for wall in &plan.walls {
        let (from, to) = (here(wall.from), here(wall.to));
        assert!(from.0 == to.0 || from.1 == to.1, "{label}: {wall:?}");
        for tile in Area::new(from.0, from.1, to.0, to.1).tiles() {
            let mut opening = wall.openings.iter().filter(|it| {
                let (a, b) = (here(it.from), here(it.to));
                Area::new(a.0, a.1, b.0, b.1).contains(tile)
            });
            let filling = opening.next().map(|it| it.filling);
            assert!(opening.next().is_none(), "{label}: {wall:?}");
            let gap = matches!(filling, Some(Filling::Nothing | Filling::Door));
            assert_eq!(canvas.is_solid(tile), !gap, "{label}: {tile:?} {wall:?}");
        }
    }
}

/// Every storey of a building has stairs to it, but over a hall as high as the building.
#[test]
fn every_storey_has_stairs_to_it() -> Result<(), DataError> {
    for seed in SEEDS {
        let mut climbed = 0;
        for it in rafdonia(seed)?.buildings() {
            let above = match it.kind {
                BuildingKind::Temple | BuildingKind::Theatre => 0,
                _ => usize::from(it.storeys) - 1,
            };
            assert_eq!([it.above.len(), it.stairs.len()], [above; 2], "{it:?}");
            climbed += usize::from(above > 0);
        }
        assert!(climbed > 500, "{climbed} buildings");
    }
    Ok(())
}

/// A window of the plan is a window on the wall, and the other way round.
#[test]
fn the_windows_of_the_plan_are_the_ones_that_stand() -> Result<(), DataError> {
    let terrain = rafdonia(7)?;
    let land = terrain.land();
    let mut planned = BTreeSet::new();
    for it in terrain.buildings() {
        for (storey, plan) in (0..).zip(std::iter::once(&it.plan).chain(&it.above)) {
            for opening in plan.walls.iter().flat_map(|wall| &wall.openings) {
                if opening.filling == Filling::Window {
                    assert_eq!(opening.from, opening.to);
                    planned.insert((storey * canvas::STOREY as i8, opening.from));
                }
            }
        }
    }
    let windows: BTreeSet<u16> = art::WALLS
        .iter()
        .flat_map(|it| [it.window_south, it.window_east])
        .collect();
    let mut stand = BTreeSet::new();
    for id in 1..=DISTRICT_COUNT as u8 {
        for piece in &terrain.city.district(&land, id).plan.canvas.pieces {
            if windows.contains(&piece.id) {
                stand.insert((piece.z, terrain.city.facet((piece.at.1, piece.at.0))));
            }
        }
    }
    assert!(stand.len() > 5_000);
    assert!(planned.is_subset(&stand));
    // An attic has a window too, and so has the upper half of a high hall.
    let at_ground = |windows: &BTreeSet<(i8, _)>| windows.iter().filter(|it| it.0 == 0).count();
    assert_eq!(at_ground(&planned), at_ground(&stand));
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

/// Every building is somebody's, no two people bear one name, and whoever sleeps in it does so in a
/// room of it.
#[test]
fn everybody_has_a_house_and_a_name_of_their_own() -> Result<(), DataError> {
    let terrain = rafdonia(24_301)?;
    let (mut names, mut homes, mut lived_in, mut slept) = (BTreeSet::new(), 0, 0, 0);
    for it in terrain.buildings() {
        assert!(names.insert(&it.owner.name), "{it:?}");
        assert!(it.owner.name.chars().count() <= 30, "{it:?}");
        let (west, north, east, south) = it.bounds;
        let within =
            |&(x, y): &(u16, u16)| (west..=east).contains(&x) && (north..=south).contains(&y);
        assert!(it.stands.iter().all(within), "{it:?}");
        homes += u32::from(it.kind.is_home());
        lived_in += u32::from(it.kind.is_home() && it.lived_in);
        if let Some((storey, at)) = it.bedside {
            let plan = it.storeys().nth(usize::from(storey));
            let room = plan.and_then(|plan| plan.room_at(at.0, at.1));
            assert!(room.is_some(), "{it:?}");
            slept += u32::from(it.kind.is_home());
        }
    }
    assert!(
        (200..300).contains(&(lived_in * 1_000 / homes)),
        "{lived_in} of {homes}"
    );
    assert!(slept * 10 > homes * 9, "a bed in {slept} of {homes}");
    Ok(())
}

/// How many doors the city has, and that each leaf shuts a tile one walks through.
#[test]
fn every_leaf_shuts_a_doorway() -> Result<(), DataError> {
    let terrain = rafdonia(0x5EED)?;
    let land = terrain.land();
    let (ox, oy) = terrain.city.origin;
    let mut leaves = BTreeSet::new();
    let mut outer = 0;
    for it in terrain.buildings() {
        let canvas = &terrain.city.district(&land, it.district).plan.canvas;
        for leaf in it.plan.leaves() {
            let (x, y) = (i32::from(leaf.at.0) - ox, i32::from(leaf.at.1) - oy);
            assert!(
                canvas.is_opened((x, y)) && canvas.is_walkable((x, y)),
                "{leaf:?}"
            );
            assert!(leaves.insert(leaf.at), "{leaf:?} twice");
        }
        outer += usize::from(it.plan.doorways().any(|(_, to)| to == Beyond::Outdoors));
    }
    assert_eq!(
        outer,
        terrain.buildings().len(),
        "one gets into every building"
    );
    println!("{} leaves", leaves.len());
    assert!(leaves.len() > terrain.buildings().len());
    Ok(())
}

/// A building drawn by hand is there with every seed, with the rooms, the doors and the furniture
/// it was drawn with, whichever way it looks.
#[test]
fn a_drawn_building_stands_as_it_was_drawn() -> Result<(), DataError> {
    let manifest = CityManifest::embedded()?;
    let mut looks = BTreeSet::new();
    for seed in (4..8).chain(SEEDS) {
        let terrain = rafdonia(seed)?;
        let land = terrain.land();
        for id in 1..=DISTRICT_COUNT as u8 {
            let wanted = manifest.drawn_in(id);
            if wanted.is_empty() {
                continue;
            }
            let plan = &terrain.city.district(&land, id).plan;
            let drawn = plan.buildings.iter().filter(|it| it.design.drawn.is_some());
            let drawn: Vec<_> = drawn.collect();
            assert_eq!(drawn.len(), wanted.len(), "seed {seed:#x} district {id}");
            for it in drawn {
                let sheet = it.design.drawn.as_ref();
                looks.insert(it.design.front as u8);
                for storey in sheet.iter().flat_map(|it| (0..).zip(&it.storeys)) {
                    let (nth, storey): (usize, _) = storey;
                    let canvas = match nth {
                        0 => &plan.canvas,
                        _ => &plan.above[nth - 1],
                    };
                    for &(tile, room) in &storey.rooms {
                        let room = Canvas::room_of(it.number, room);
                        assert_eq!(canvas.room(it.design.drawn_tile(tile)), room);
                    }
                    for &(tile, z, id) in &storey.things {
                        let (x, y) = it.design.drawn_tile(tile);
                        let z = (canvas.storey * canvas::STOREY + z) as i8;
                        let piece = Piece { at: (y, x), z, id };
                        assert!(plan.canvas.pieces.contains(&piece), "{piece:?}");
                    }
                }
            }
        }
        let named = |it: &&Building| it.drawn;
        for it in terrain.buildings().iter().filter(named) {
            assert!(it.name.is_some() && it.above.len() == it.stairs.len());
        }
    }
    assert!(looks.len() > 1, "it looks one way with every seed");
    Ok(())
}

/// `CityManifest::embedded()` resolves `Sobrado da Aurora` from `data/places/aurora_house.toml`
/// (RFC-0067 §3), matching `Drawing::of` on every side.
#[test]
fn the_city_resolves_drawn_buildings_from_places() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = CityManifest::embedded()?;
    let places = Places::embedded()?;
    let house = places.get("aurora_house").ok_or("no such document")?;
    let Body::Building(building) = house.body() else {
        return Err("it is no building".into());
    };
    let district = 4;
    let (resolved, looks) = manifest.drawn_in(district)[0];
    assert_eq!(resolved.name, house.name());
    let from_place = Drawing::of(house.name(), building, district);
    assert_eq!(
        (resolved.kind, resolved.size()),
        (from_place.kind, from_place.size())
    );
    let named = |it: &Drawing| {
        let roof = it.roof().flatten().map(|set| set.name);
        (it.wall().map(|set| set.name), roof)
    };
    assert_eq!(named(resolved), named(&from_place));
    for (side, look) in Side::ALL.into_iter().zip(looks) {
        assert_eq!(**look, from_place.turned(side)?, "{side:?}");
    }
    Ok(())
}

/// A bad `[[drawn]]` reference in `city.toml` or a drawing that makes no sense in `data/places/`
/// is refused, with what is wrong and where.
#[test]
fn a_drawing_that_makes_no_sense_is_refused() {
    let good_city = include_str!("../../../../../data/rafdonia/city.toml");
    let at = good_city.find("\n[[drawn]]").unwrap_or(0);
    for (from, to, why) in [
        ("district = 4", "district = 14", "no district 14"),
        (
            "document = \"aurora_house\"",
            "document = \"no_such_house\"",
            "no place document",
        ),
        (
            "document = \"aurora_house\"",
            "document = \"bloody_citadel\"",
            "is not a building",
        ),
    ] {
        let bad = format!(
            "{}{}",
            &good_city[..at],
            good_city[at..].replacen(from, to, 1)
        );
        assert_ne!(bad, good_city, "{from}");
        let Err(err) = CityManifest::from_toml(&bad) else {
            panic!("{to} is let through");
        };
        let err = err.to_string();
        assert!(err.contains(why), "{to}: {err}");
    }

    let good = include_str!("../../../../../data/places/aurora_house.toml");
    for (from, to, why) in [
        (
            "use = \"house\"",
            "use = \"bank\"",
            "building use Bank cannot be drawn",
        ),
        (
            "walls = \"plaster\"",
            "walls = \"jelly\"",
            "nothing is built of jelly",
        ),
        (
            "#w....#....t..#",
            "#w....#....t.#",
            "row 5 is not 15 letters long",
        ),
        ("#w....#....t..#", "#w.........t..#", "has not one number"),
        ("#w....#....t..#", "#w....#.#..t..#", "a wall parts nothing"),
        ("#w....#....t..#", "#w....#....t..e", "a wall is missing"),
        ("#w....#....t..#", "#w....#....e..#", "no `e`"),
        (
            "#..2..#...3...#\n#w",
            "#..4..#...3...#\n#w",
            "what room 4 is for",
        ),
        ("3 = \"kitchen\"", "3 = \"attic\"", "attic"),
        (
            "##+############",
            "###############",
            "no door to the street",
        ),
        (
            "###+######+####\n#f",
            "##########+####\n#f",
            "nobody gets to",
        ),
        ("#n...>>>>....u#", "#n...>>>.....u#", "not four in a row"),
        (
            "#n...>>>>....u#",
            "#n...........u#",
            "stairs go up from every storey",
        ),
        (
            "#n....:::.....#",
            "#n.....:::....#",
            "the stairs come up through",
        ),
        ("#..1...t......#", "#..1@..t......#", "nobody serves"),
        ("#B...a#", "#Bx..a#", "no room for `B`"),
    ] {
        let bad = good.replacen(from, to, 1);
        assert_ne!(bad, good, "{from}");
        let Err(err) = Place::read("aurora_house.toml", &bad) else {
            panic!("{to} is let through");
        };
        let err = err.to_string();
        assert!(err.contains(why), "{to}: {err}");
    }
}

/// Every wall and roof set in `art.rs` exists in `data/places/materials.toml` with the same ids.
#[test]
fn materials_table_matches_city_art() -> Result<(), Box<dyn std::error::Error>> {
    let materials = Materials::embedded()?;
    assert_eq!(materials.walls.len(), super::art::WALLS.len());
    for wall in &super::art::WALLS {
        let entry = materials
            .wall(wall.name)
            .ok_or_else(|| format!("missing wall {}", wall.name))?;
        assert_eq!(entry.south, wall.south, "{}", wall.name);
        assert_eq!(entry.corner, wall.corner, "{}", wall.name);
        assert_eq!(entry.east, wall.east, "{}", wall.name);
        assert_eq!(entry.post, wall.post, "{}", wall.name);
        assert_eq!(entry.window_south, wall.window_south, "{}", wall.name);
        assert_eq!(entry.window_east, wall.window_east, "{}", wall.name);
        assert_eq!(entry.parapet, wall.parapet, "{}", wall.name);
    }
    assert_eq!(materials.roofs.len(), super::art::ROOFS.len());
    for roof in &super::art::ROOFS {
        let entry = materials
            .roof(roof.name)
            .ok_or_else(|| format!("missing roof {}", roof.name))?;
        assert_eq!(entry.north, roof.north, "{}", roof.name);
        assert_eq!(entry.east, roof.east, "{}", roof.name);
        assert_eq!(entry.south, roof.south, "{}", roof.name);
        assert_eq!(entry.west, roof.west, "{}", roof.name);
        assert_eq!(entry.ridge_ns, roof.ridge_ns, "{}", roof.name);
        assert_eq!(entry.ridge_ew, roof.ridge_ew, "{}", roof.name);
    }
    Ok(())
}

/// What the city takes for taller than a storey is what the shard's catalogue says is, and the
/// storey above has it for an obstacle.
#[test]
fn a_chimney_is_in_the_way_upstairs_too() -> Result<(), DataError> {
    let catalogue = crate::matter::Catalogue::embedded()?;
    every_district(|label, _, plan, _| {
        let mut within = plan.canvas.pieces.iter().filter(|piece| {
            let (y, x) = piece.at;
            let number = plan.canvas.building((x, y));
            number > 0 && city_piece(piece.id).is_none()
        });
        let chimney = |piece: &Piece| {
            let Some(shape) = catalogue.piece(piece.id) else {
                panic!("{label}: {piece:?} is in no catalogue");
            };
            let z = i32::from(piece.z).rem_euclid(STOREY as i32);
            shape.form == crate::matter::Form::Solid && z + i32::from(shape.height) > STOREY as i32
        };
        within.all(|piece| {
            let tall = chimney(piece);
            assert_eq!(
                tall,
                art::is_taller_than_a_storey(piece.id),
                "{label}: {piece:?}"
            );
            let (y, x) = piece.at;
            let nth = usize::from(piece.z.unsigned_abs()) / usize::from(STOREY.unsigned_abs());
            if let Some(over) = plan.above.get(nth).filter(|_| tall) {
                assert!(!over.is_walkable((x, y)), "{label}: {piece:?}");
            }
            true
        });
    });
    Ok(())
}
