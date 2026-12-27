mod blocks;

use std::sync::Arc;

use uo_types::{Facet, Point3D};

use super::*;
use crate::atlas::BuildingPiece;
use crate::client::ClientData;
use crate::physics::StepOutcome;
use crate::testdata::{StaticDef, TileDataLayout, tiledata_image};
use crate::tiledata::TileFlags;

const SEED: u64 = 0x5EED;
/// Expanded nodes allowed for one walk between neighbouring districts.
const LEG_NODES: usize = 40_000;
/// How far past a gate the walk out of the city goes on, in tiles: more than a ruin's side.
const WELL_OUT: u16 = 40;

fn rafdonia(seed: u64) -> Result<RafdoniaTerrain, DataError> {
    let (width, height) = Facet::Felucca.dimensions();
    RafdoniaTerrain::new(seed, width, height)
}

fn fnv(acc: u64, value: u64) -> u64 {
    (acc ^ value).wrapping_mul(0x0000_0100_0000_01B3)
}

fn checksum(terrain: &RafdoniaTerrain, blocks: &[BlockPos]) -> Result<u64, DataError> {
    let mut acc = 0xCBF2_9CE4_8422_2325u64;
    for &pos in blocks {
        for cell in terrain.land_block(pos)?.cells {
            acc = fnv(acc, u64::from(cell.id) << 8 | u64::from(cell.z as u8));
        }
        for tile in terrain.static_block(pos)? {
            acc = fnv(
                acc,
                u64::from(tile.id) << 24
                    | u64::from(tile.x) << 16
                    | u64::from(tile.y) << 8
                    | u64::from(tile.z as u8),
            );
        }
    }
    Ok(acc)
}

/// Every block of the island square, column-major.
fn island_blocks(terrain: &RafdoniaTerrain) -> impl Iterator<Item = BlockPos> {
    let (ox, oy) = terrain.origin();
    let side = ISLAND_SIDE / 8;
    let (bx, by) = (ox / 8, oy / 8);
    (0..side).flat_map(move |x| (0..side).map(move |y| BlockPos::new(bx + x, by + y)))
}

#[test]
fn golden_checksum_pins_cross_platform_output() -> Result<(), DataError> {
    // Integer-only generation: this value must never change across platforms. Update it
    // only on a deliberate generator change (the island moves with it).
    let terrain = rafdonia(SEED)?;
    let blocks: Vec<BlockPos> = island_blocks(&terrain).step_by(97).collect();
    assert_eq!(checksum(&terrain, &blocks)?, GOLDEN);
    // The sample above misses most decks, so the layout gets a golden of its own: the
    // district centres, every bridge rectangle, the plaza, and every block under a deck or
    // the plaza.
    assert_eq!(layout_checksum(&terrain)?, GOLDEN_LAYOUT);
    Ok(())
}

const GOLDEN: u64 = 0x09B1_A218_18D2_1DEC;
const GOLDEN_LAYOUT: u64 = 0xA4D9_F942_27A2_5045;

/// Blocks covering the inclusive facet rectangle `(west, north, east, south)`.
fn blocks_under((west, north, east, south): (u16, u16, u16, u16)) -> Vec<BlockPos> {
    (west / 8..=east / 8)
        .flat_map(|x| (north / 8..=south / 8).map(move |y| BlockPos::new(x, y)))
        .collect()
}

fn layout_checksum(terrain: &RafdoniaTerrain) -> Result<u64, DataError> {
    let mut acc = 0xCBF2_9CE4_8422_2325u64;
    for district in terrain.districts() {
        let (x, y) = district.center;
        acc = fnv(
            acc,
            u64::from(district.id) << 32 | u64::from(x) << 16 | u64::from(y),
        );
    }
    let rect = |acc: u64, (w, n, e, s): (u16, u16, u16, u16)| {
        fnv(
            acc,
            u64::from(w) << 48 | u64::from(n) << 32 | u64::from(e) << 16 | u64::from(s),
        )
    };
    let mut under = Vec::new();
    for bridge in terrain.bridges() {
        let ends = u64::from(bridge.from.unwrap_or(0)) << 8 | u64::from(bridge.to);
        acc = fnv(acc, ends);
        let deck = (bridge.west, bridge.north, bridge.east, bridge.south);
        acc = rect(acc, deck);
        under.extend(blocks_under(deck));
    }
    acc = rect(acc, terrain.plaza_bounds());
    under.extend(blocks_under(terrain.plaza_bounds()));
    under.sort_unstable();
    under.dedup();
    Ok(fnv(acc, checksum(terrain, &under)?))
}

/// Blocks off the island's square skip the noise: they are bare open sea, and the blocks just
/// inside the square are generated.
#[test]
fn open_sea_blocks_are_the_ones_off_the_islands_square() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    let (columns, rows) = terrain.block_dimensions();
    let (ox, oy) = terrain.origin();
    let (west, north) = (ox / 8, oy / 8);
    let (east, south) = (west + ISLAND_SIDE / 8 - 1, north + ISLAND_SIDE / 8 - 1);
    let mut sea = 0;
    for x in [0, west - 1, west, west + 150, east, east + 1, columns - 1] {
        for y in [0, north - 1, north, north + 150, south, south + 1, rows - 1] {
            let pos = BlockPos::new(x, y);
            let inside = (west..=east).contains(&x) && (north..=south).contains(&y);
            let (tx, ty) = pos.origin();
            assert_eq!(terrain.is_open_sea(tx, ty), !inside, "{pos:?}");
            blocks::assert_block_matches_its_zones(&terrain, pos)?;
            sea += u32::from(!inside);
        }
    }
    assert_eq!(sea, 40);
    Ok(())
}

#[test]
fn generation_is_deterministic_and_order_independent() -> Result<(), DataError> {
    let (a, b) = (rafdonia(SEED)?, rafdonia(SEED)?);
    let blocks: Vec<BlockPos> = island_blocks(&a).step_by(331).collect();
    let forward: Vec<u64> = blocks
        .iter()
        .map(|&pos| checksum(&a, &[pos]))
        .collect::<Result<_, _>>()?;
    let mut backward: Vec<u64> = blocks
        .iter()
        .rev()
        .map(|&pos| checksum(&b, &[pos]))
        .collect::<Result<_, _>>()?;
    backward.reverse();
    assert_eq!(forward, backward);
    assert_eq!(a.bridges(), b.bridges());
    let other = rafdonia(SEED + 1)?;
    assert_ne!(checksum(&a, &blocks)?, checksum(&other, &blocks)?);
    Ok(())
}

#[test]
fn other_seeds_build_too() -> Result<(), DataError> {
    for seed in [SEED, 0, 1, 42, 0xDEAD_BEEF, u64::MAX] {
        let terrain = rafdonia(seed)?;
        // Every planned pair finds a crossing: no bridge silently dropped.
        let joined = terrain
            .bridges()
            .iter()
            .filter(|b| b.from.is_some())
            .count();
        assert_eq!(joined, terrain.core.chart().bridges.len(), "seed {seed:#x}");
        assert_gates_cross_their_sides(&terrain);
        // `new` rejects a seed whose plaza is not all district land; check it holds.
        let (w, n, e, s) = terrain.plaza_bounds();
        for y in n..=s {
            for x in w..=e {
                assert_eq!(
                    terrain.zone(x, y),
                    Zone::District(PLAZA_DISTRICT),
                    "seed {seed:#x} ({x}, {y})"
                );
            }
        }
    }
    Ok(())
}

/// The gates (the last four bridges, north, east, south, west) each run across their own
/// side of the wall: from the wild outside it, through it, onto the land inside.
fn assert_gates_cross_their_sides(terrain: &RafdoniaTerrain) {
    let (ox, oy) = terrain.origin();
    let (west, north) = (ox + CORE_MIN as u16, oy + CORE_MIN as u16);
    let (east, south) = (west + CORE_SIDE - 1, north + CORE_SIDE - 1);
    let thick = core::WALL_THICKNESS as u16;
    let gates: Vec<&Bridge> = terrain
        .bridges()
        .iter()
        .filter(|b| b.from.is_none())
        .collect();
    assert_eq!(gates.len(), 4, "seed {:#x}", terrain.seed);
    assert!(
        terrain.bridges()[terrain.bridges().len() - 4..]
            .iter()
            .all(|b| b.from.is_none())
    );
    for (index, gate) in gates.into_iter().enumerate() {
        // A north or south gate lies between the corners of its side, and so on.
        let within_x = west < gate.west && gate.east < east;
        let within_y = north < gate.north && gate.south < south;
        let crosses = match index {
            0 => within_x && gate.north < north && gate.south >= north + thick,
            1 => within_y && gate.east > east && gate.west + thick <= east,
            2 => within_x && gate.south > south && gate.north + thick <= south,
            _ => within_y && gate.west < west && gate.east >= west + thick,
        };
        assert!(
            crosses,
            "seed {:#x}: gate {index} (N, E, S, W) does not cross its side: {gate:?}",
            terrain.seed
        );
    }
}

#[test]
fn a_plaza_or_centre_off_its_district_land_is_rejected() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    assert!(terrain.check_landing().is_ok());
    // Slide the plaza district's centre onto a deck: the plaza now covers it.
    let deck = terrain.bridges()[0];
    let mut moved = terrain.clone();
    moved.districts[usize::from(PLAZA_DISTRICT - 1)].center = (deck.west, deck.north);
    assert!(moved.check_landing().is_err());
    // A district centre in the moat.
    let mut wet = terrain;
    let (ox, oy) = wet.origin();
    let moat = (ox + CORE_MIN as u16 + 5, oy + CORE_MIN as u16 + 20);
    assert_eq!(wet.zone(moat.0, moat.1), Zone::Canal);
    wet.districts[5].center = moat;
    assert!(wet.check_landing().is_err());
    Ok(())
}

#[test]
fn rejects_facets_too_small_or_misaligned_and_blocks_off_the_facet() -> Result<(), DataError> {
    assert!(RafdoniaTerrain::new(SEED, 2392, 4096).is_err());
    assert!(RafdoniaTerrain::new(SEED, 4096, 2000).is_err());
    assert!(RafdoniaTerrain::new(SEED, 2404, 2400).is_err());
    let terrain = RafdoniaTerrain::new(SEED, ISLAND_SIDE, ISLAND_SIDE)?;
    assert_eq!(terrain.origin(), (0, 0));
    assert!(terrain.land_block(BlockPos::new(300, 0)).is_err());
    assert!(terrain.static_block(BlockPos::new(0, 300)).is_err());
    Ok(())
}

/// Order of the rings from the wall out to sea.
fn ring(zone: Zone) -> u8 {
    match zone {
        Zone::Wall => 0,
        Zone::Wild => 1,
        Zone::Miasma => 2,
        Zone::Shore => 3,
        Zone::Sea => 4,
        other => panic!("{other:?} outside the walls"),
    }
}

#[test]
fn rings_run_from_the_walls_out_to_sea() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    let (ox, oy) = terrain.origin();
    let (fw, fh) = terrain.dimensions();
    for (x, y) in [(0, 0), (fw - 1, 0), (0, fh - 1), (fw - 1, fh - 1)] {
        assert_eq!(terrain.zone(x, y), Zone::Sea);
        assert_eq!(terrain.miasma(x, y), u8::MAX);
    }
    // Rays from the outer face of the wall, through the middle of each side and along
    // the diagonals, to the island's edge: wall, wild, grey, beach, sea, never back.
    let (lo, hi) = (CORE_MIN as u16, (CORE_MIN + core::SIDE - 1) as u16);
    let mid = CENTER as u16;
    let rays: [((u16, u16), (i32, i32)); 8] = [
        ((mid, lo), (0, -1)),
        ((hi, mid), (1, 0)),
        ((mid, hi), (0, 1)),
        ((lo, mid), (-1, 0)),
        ((lo, lo), (-1, -1)),
        ((hi, lo), (1, -1)),
        ((hi, hi), (1, 1)),
        ((lo, hi), (-1, 1)),
    ];
    for ((mut sx, mut sy), (dx, dy)) in rays {
        // Start on the wall itself, not on a gate.
        while terrain.zone(ox + sx, oy + sy) != Zone::Wall {
            (sx, sy) = (
                sx + 8 * dy.unsigned_abs() as u16,
                sy + 8 * dx.unsigned_abs() as u16,
            );
        }
        let mut seen = [0usize; 5];
        let mut last = 0;
        let (mut x, mut y) = (i32::from(sx), i32::from(sy));
        while (0..i32::from(ISLAND_SIDE)).contains(&x) && (0..i32::from(ISLAND_SIDE)).contains(&y) {
            let (fx, fy) = (ox + x as u16, oy + y as u16);
            let zone = terrain.zone(fx, fy);
            if matches!(zone, Zone::Bridge | Zone::River) {
                // A gate's apron, or a river on its way to the sea: before the grey, it is part
                // of the wild ring.
                let wild = zone == Zone::River && terrain.miasma(fx, fy) < MIASMA_GREY_THRESHOLD;
                seen[1] += usize::from(wild);
                (x, y) = (x + dx, y + dy);
                continue;
            }
            let rank = ring(zone);
            assert!(
                rank >= last,
                "ray from ({sx}, {sy}) went back to {zone:?} at ({x}, {y})"
            );
            let miasma = terrain.miasma(fx, fy);
            match zone {
                Zone::Wall | Zone::Wild => assert!(miasma < MIASMA_GREY_THRESHOLD),
                Zone::Miasma => assert!(miasma >= MIASMA_GREY_THRESHOLD),
                _ => {}
            }
            seen[usize::from(rank)] += 1;
            last = rank;
            (x, y) = (x + dx, y + dy);
        }
        assert_eq!(seen[0], 1, "starts on the wall's outer face: {seen:?}");
        assert!(seen[1] >= 50, "a wide wild ring: {seen:?}");
        assert!(seen[2] >= 20, "a grey perimeter: {seen:?}");
        assert!(
            seen[3] >= 4 && seen[4] >= 1,
            "a beach and the sea: {seen:?}"
        );
    }
    Ok(())
}

#[test]
fn miasma_stays_out_of_the_walls_and_swells_at_bipron() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    let (ox, oy) = terrain.origin();
    let at = |(x, y): (i32, i32)| (ox + x as u16, oy + y as u16);
    // No miasma anywhere inside the walls or on the ring just outside them.
    for k in (0..core::SIDE + 2 * 40).step_by(7) {
        for (x, y) in [
            (CORE_MIN - 40 + k, CORE_MIN - 40),
            (CORE_MIN - 40 + k, CORE_MIN + core::SIDE + 39),
            (CORE_MIN - 40, CORE_MIN - 40 + k),
            (CORE_MIN + core::SIDE + 39, CORE_MIN - 40 + k),
        ] {
            let (fx, fy) = at((x, y));
            assert_eq!(terrain.miasma(fx, fy), 0, "({x}, {y})");
        }
    }
    let (px, py) = at((CENTER, CENTER));
    assert_eq!(terrain.miasma(px, py), 0);
    // 250 tiles inland from Bipron the ground is grey; at the same distance from the
    // centre on the mirrored side it is wild.
    let inland = (890, 2007);
    let mirror = (i32::from(ISLAND_SIDE) - inland.0, inland.1);
    let (ix, iy) = at(inland);
    let (mx, my) = at(mirror);
    assert_eq!(terrain.zone(ix, iy), Zone::Miasma);
    assert_eq!(terrain.zone(mx, my), Zone::Wild);
    let (bx, by) = at(BIPRON);
    assert_eq!(terrain.miasma(bx, by), u8::MAX);
    // A cell takes the miasma of its middle tile.
    let cell = BlockPos::of_tile(ix, iy);
    let (cx, cy) = cell.origin();
    assert_eq!(terrain.cell_miasma(cell), terrain.miasma(cx + 4, cy + 4));
    assert!(terrain.cell_miasma(cell) >= MIASMA_GREY_THRESHOLD);
    assert_eq!(terrain.cell_miasma(BlockPos::new(0, 0)), u8::MAX);
    Ok(())
}

#[test]
fn districts_are_islands_that_only_bridges_join() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    // Base zones of the whole core (no bridges): 0 water, 0xFF wall, else the district.
    let side = core::SIDE as usize;
    let mut grid = vec![0u8; side * side];
    for y in 0..side {
        for x in 0..side {
            grid[y * side + x] = match terrain.core.zone(x as i32, y as i32) {
                Zone::Canal => 0,
                Zone::Wall => 0xFF,
                Zone::District(d) => d,
                other => panic!("{other:?} inside the walls"),
            };
        }
    }
    let mut area = [0usize; DISTRICT_COUNT + 1];
    for y in 0..side {
        for x in 0..side {
            let here = grid[y * side + x];
            if here == 0 || here == 0xFF {
                continue;
            }
            area[usize::from(here)] += 1;
            for (dx, dy) in [(1, 0), (0, 1), (1, 1), (1, usize::MAX)] {
                let (nx, ny) = (x.wrapping_add(dx), y.wrapping_add(dy));
                if nx >= side || ny >= side {
                    continue;
                }
                let next = grid[ny * side + nx];
                assert!(
                    next == here || next == 0,
                    "district {here} touches {next:#x} at core ({x}, {y})"
                );
            }
        }
    }
    for district in terrain.districts() {
        assert!(area[usize::from(district.id)] > 10_000, "{district:?}");
        let (x, y) = district.center;
        assert_eq!(terrain.zone(x, y), Zone::District(district.id));
    }
    let (w, n, e, s) = terrain.plaza_bounds();
    for y in n..=s {
        for x in w..=e {
            assert_eq!(terrain.zone(x, y), Zone::District(PLAZA_DISTRICT));
        }
    }
    let plaza = terrain.plaza();
    assert_eq!((plaza.x, plaza.y), terrain.districts()[0].center);
    // A deck covers only the two banks it joins and the water (or wall) between them.
    for bridge in terrain.bridges() {
        for y in bridge.north..=bridge.south {
            for x in bridge.west..=bridge.east {
                let (lx, ly) = terrain.local(x, y);
                match terrain.base_zone(lx, ly) {
                    Zone::Canal | Zone::Wall => {}
                    Zone::Wild => assert_eq!(bridge.from, None, "{bridge:?}"),
                    Zone::District(d) => assert!(d == bridge.to || Some(d) == bridge.from),
                    other => panic!("{bridge:?} over {other:?}"),
                }
                assert_eq!(terrain.zone(x, y), Zone::Bridge);
            }
        }
    }
    Ok(())
}

/// The roads join the four gates to one another over the hills and the rivers, none of them too
/// steep and every river with a ford where they meet it.
#[test]
fn one_goes_round_the_city_by_road_from_gate_to_gate() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    let data = client_data(terrain.clone())?;
    let (ox, oy) = terrain.origin();
    let place = |(x, y): (u16, u16)| -> Result<Point3D, DataError> {
        let z = data.top_z(Facet::Felucca, ox + x, oy + y)?;
        Ok(Point3D::new(ox + x, oy + y, z.unwrap_or(0)))
    };
    // North gate, the ford of the Beberibe, the hills, west gate, the fords of the Capibaribe
    // and the Tejipió, Bipron's road, the ford of the estuary, south gate.
    let stages = [
        (1279, 596),
        (1240, 468),
        (1000, 416),
        (680, 520),
        (500, 740),
        (440, 1000),
        (440, 1238),
        (466, 1400),
        (440, 1640),
        (640, 1956),
        (800, 2009),
        (980, 2060),
        (1210, 2060),
        (1300, 1930),
        (1300, 1806),
    ];
    for leg in stages.windows(2) {
        let (from, to) = (place(leg[0])?, place(leg[1])?);
        let path = data.find_path(Facet::Felucca, from, to, LEG_NODES)?;
        let path = path.map(|path| path.len());
        let far = usize::from(from.chebyshev_distance(to));
        assert!(
            path.is_some_and(|steps| steps < far * 3 / 2 + 20),
            "{leg:?}: {path:?} steps for {far}"
        );
    }
    Ok(())
}

/// Client data whose tiledata gives the palette the flags of the real client.
fn client_data(terrain: RafdoniaTerrain) -> Result<ClientData, DataError> {
    let land_flags = |id: u16| {
        let flags = if palette::WATER.contains(&id) {
            (TileFlags::IMPASSABLE | TileFlags::WET).bits()
        } else {
            0
        };
        (flags, 0, "")
    };
    let mut statics = Vec::new();
    let solid = (TileFlags::IMPASSABLE | TileFlags::WALL).bits();
    statics.extend(palette::WALL.map(|id| StaticDef::simple(id, solid, 20)));
    statics.extend(palette::DECK.map(|id| StaticDef::simple(id, TileFlags::SURFACE.bits(), 0)));
    statics
        .extend(palette::TREES.map(|id| StaticDef::simple(id, TileFlags::IMPASSABLE.bits(), 20)));
    statics
        .extend(palette::BOULDERS.map(|id| StaticDef::simple(id, TileFlags::IMPASSABLE.bits(), 3)));
    statics.extend(palette::HERBS.map(|id| StaticDef::simple(id, 0, 1)));
    statics
        .extend(palette::PALMS.map(|id| StaticDef::simple(id, TileFlags::IMPASSABLE.bits(), 20)));
    statics.extend(palette::RUINS.map(|id| StaticDef::simple(id, solid, 3)));
    // In the city, as if everything but a floor and a flower bed stopped people.
    let known: Vec<u16> = statics.iter().map(|def| def.id).collect();
    for (id, (stops, on)) in terrain.city.static_ids(&terrain.land()) {
        if !known.contains(&id) {
            let (flags, height) = match (stops, city_piece(id)) {
                (_, Some(BuildingPiece::Roof { .. } | BuildingPiece::Floor(_))) => {
                    (TileFlags::SURFACE.bits(), 0)
                }
                (_, Some(BuildingPiece::Stair(step))) => {
                    let bridge = if step { TileFlags::BRIDGE.bits() } else { 0 };
                    (TileFlags::SURFACE.bits() | bridge, 5)
                }
                (true, Some(_)) => (solid, 20),
                // What stands on something else does not reach the storey above either.
                (true, None) => (solid, 20 - on),
                (false, _) => (0, 1),
            };
            statics.push(StaticDef::simple(id, flags, height));
        }
    }
    let tiledata = tiledata_image(TileDataLayout::Modern, land_flags, &statics, 0x3000);
    let mut data = ClientData::from_memory(&tiledata, Vec::new())?;
    data.mount(Facet::Felucca, Arc::new(terrain))?;
    Ok(data)
}

/// One walks from the street up to every room of every storey, and down again.
#[test]
fn one_goes_up_to_every_room_and_down_again() -> Result<(), DataError> {
    let terrain = rafdonia(0x5EED)?;
    let data = client_data(terrain.clone())?;
    let walks = |from: Point3D, to: Point3D| -> Result<bool, DataError> {
        Ok(data.find_path(Facet::Felucca, from, to, 3_000)?.is_some())
    };
    let mut rooms = 0;
    for it in terrain.buildings() {
        let street = Point3D::new(it.door.0, it.door.1, 0);
        for (storey, plan) in (1..).zip(&it.above) {
            for room in &plan.rooms {
                let label = format!("{:?} {:?} storey {storey} {room:?}", it.kind, it.bounds);
                let tiles = room.floor.iter().flat_map(|&[west, north, east, south]| {
                    (north..=south).flat_map(move |y| (west..=east).map(move |x| (x, y)))
                });
                let mut there = None;
                for (x, y) in tiles {
                    let to = Point3D::new(x, y, 20 * storey);
                    // Its walls and the stairwell are of the room too.
                    let stands = data.rest_z(Facet::Felucca, x, y, to.z)? == Some(to.z);
                    if stands && walks(street, to)? {
                        there = Some(to);
                        break;
                    }
                }
                let Some(there) = there else {
                    panic!("no way up: {label}");
                };
                assert!(walks(there, street)?, "no way down: {label}");
                let below = Point3D::new(there.x, there.y, there.z - 20);
                let through = data.mobiles_see(Facet::Felucca, below, there)?;
                assert!(!through, "seen through the floor: {label}");
                rooms += 1;
            }
        }
    }
    assert!(rooms > 1_000, "{rooms} rooms");
    Ok(())
}

/// Walks from `from` to `to` by the walk rules and returns the zones stepped on.
fn walk(
    data: &ClientData,
    terrain: &RafdoniaTerrain,
    from: Point3D,
    to: Point3D,
) -> Result<Vec<Zone>, DataError> {
    match try_walk(data, terrain, from, to)? {
        Some(zones) => Ok(zones),
        None => panic!("no walk from {from:?} to {to:?} within {LEG_NODES} nodes"),
    }
}

/// [`walk`], or `None` when there is no way within [`LEG_NODES`].
fn try_walk(
    data: &ClientData,
    terrain: &RafdoniaTerrain,
    from: Point3D,
    to: Point3D,
) -> Result<Option<Vec<Zone>>, DataError> {
    let Some(path) = data.find_path(Facet::Felucca, from, to, LEG_NODES)? else {
        return Ok(None);
    };
    let mut at = from;
    let mut zones = vec![terrain.zone(at.x, at.y)];
    for direction in path {
        match data.resolve_step(Facet::Felucca, at, direction)? {
            StepOutcome::Stepped {
                position,
                direction: walked,
            } if walked == direction => {
                at = position;
            }
            other => panic!("step {direction:?} from {at:?}: {other:?}"),
        }
        zones.push(terrain.zone(at.x, at.y));
    }
    assert_eq!((at.x, at.y), (to.x, to.y));
    Ok(Some(zones))
}

/// Every change of district along `zones` crosses a bridge, and nothing but districts
/// and bridges is stepped on.
fn assert_crossings_on_bridges(zones: &[Zone]) {
    let mut last = None;
    let mut on_bridge = false;
    for &zone in zones {
        match zone {
            Zone::Bridge => on_bridge = true,
            Zone::District(d) => {
                if last.is_some_and(|l| l != d) {
                    assert!(on_bridge, "left district {last:?} for {d} without a bridge");
                }
                last = Some(d);
                on_bridge = false;
            }
            other => panic!("stepped on {other:?} between districts"),
        }
    }
}

#[test]
fn every_district_is_walked_to_from_the_plaza_only_over_bridges() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    let data = client_data(terrain.clone())?;
    let center = |id: u8| {
        let (x, y) = terrain.districts()[usize::from(id - 1)].center;
        Point3D::new(x, y, 0)
    };
    // Breadth first from the plaza: each district is walked to from one already reached,
    // so the walks chain into a walk from the plaza to every district.
    let mut reached = vec![PLAZA_DISTRICT];
    let mut next = 0;
    while next < reached.len() {
        let from = reached[next];
        next += 1;
        for bridge in terrain.bridges() {
            let Some(a) = bridge.from else { continue };
            let to = match (a == from, bridge.to == from) {
                (true, _) => bridge.to,
                (_, true) => a,
                _ => continue,
            };
            if reached.contains(&to) {
                continue;
            }
            let zones = walk(&data, &terrain, center(from), center(to))?;
            assert!(zones.contains(&Zone::Bridge));
            assert_crossings_on_bridges(&zones);
            reached.push(to);
        }
    }
    assert_eq!(reached.len(), DISTRICT_COUNT);
    assert_eq!(walk_out_of_every_gate(&data, &terrain)?, 4);
    Ok(())
}

/// Walks from `from` to the tile `ahead` tiles past the outer end of gate `index` (N, E, S,
/// W): on the middle lane of the deck or, where a tree or boulder is in the way, on the lane
/// nearest to it that can be reached. `None` is a gate shut across its whole width.
fn walk_past_the_gate(
    data: &ClientData,
    terrain: &RafdoniaTerrain,
    from: Point3D,
    (gate, index): (&Bridge, usize),
    ahead: u16,
) -> Result<Option<(Point3D, Vec<Zone>)>, DataError> {
    let (mx, my) = ((gate.west + gate.east) / 2, (gate.north + gate.south) / 2);
    for lane in [0i16, -1, 1, -2, 2] {
        let (x, y) = match index {
            0 => (mx.wrapping_add_signed(lane), gate.north - ahead),
            1 => (gate.east + ahead, my.wrapping_add_signed(lane)),
            2 => (mx.wrapping_add_signed(lane), gate.south + ahead),
            _ => (gate.west - ahead, my.wrapping_add_signed(lane)),
        };
        let Some(z) = data.top_z(Facet::Felucca, x, y)? else {
            continue;
        };
        let to = Point3D::new(x, y, z);
        if let Some(zones) = try_walk(data, terrain, from, to)? {
            return Ok(Some((to, zones)));
        }
    }
    Ok(None)
}

/// Walks out through each gate: from the centre of the district it lands in to the outer end
/// of its deck, two tiles past it, and on to [`WELL_OUT`] tiles past it, so a gate that opens
/// into a pocket (a ruin, a ring of trees) is caught too. Returns the gates walked.
fn walk_out_of_every_gate(
    data: &ClientData,
    terrain: &RafdoniaTerrain,
) -> Result<usize, DataError> {
    assert_gates_cross_their_sides(terrain);
    let gates = terrain.bridges().iter().filter(|b| b.from.is_none());
    let mut walked = 0;
    for (index, gate) in gates.enumerate() {
        let name = format!("seed {:#x} gate {index} (N, E, S, W)", terrain.seed);
        let (x, y) = terrain.districts()[usize::from(gate.to - 1)].center;
        let mut at = Point3D::new(x, y, 0);
        let mut zones = Vec::new();
        for ahead in [0, 2, WELL_OUT] {
            let Some((to, stepped)) = walk_past_the_gate(data, terrain, at, (gate, index), ahead)?
            else {
                panic!("{name}: no way {ahead} tiles past its outer end: {gate:?}");
            };
            let beyond = if ahead == 0 { Zone::Bridge } else { Zone::Wild };
            assert_eq!(terrain.zone(to.x, to.y), beyond, "{name}: {to:?}");
            zones.extend(stepped);
            at = to;
        }
        let first_wild = zones
            .iter()
            .position(|&z| z == Zone::Wild)
            .unwrap_or(zones.len());
        assert!(zones[..first_wild].contains(&Zone::Bridge), "{name}");
        assert!(!zones.contains(&Zone::Canal), "{name}");
        walked += 1;
    }
    Ok(walked)
}

/// Builds each seed's island and walks out of its four gates, one thread per seed.
fn assert_gates_lead_out(seeds: &[u64]) -> Result<(), DataError> {
    let walked: Vec<Result<usize, DataError>> = std::thread::scope(|scope| {
        let walks: Vec<_> = seeds
            .iter()
            .map(|&seed| {
                scope.spawn(move || {
                    let terrain = rafdonia(seed)?;
                    walk_out_of_every_gate(&client_data(terrain.clone())?, &terrain)
                })
            })
            .collect();
        walks
            .into_iter()
            .map(|walk| match walk.join() {
                Ok(gates) => gates,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });
    for gates in walked {
        assert_eq!(gates?, 4);
    }
    Ok(())
}

/// `0x5EED` is walked by `every_district_is_walked_to_from_the_plaza_only_over_bridges`.
#[test]
fn every_gate_of_other_seeds_leads_out_into_the_wild() -> Result<(), DataError> {
    assert_gates_lead_out(&[0, 1, 42, 0xDEAD_BEEF, u64::MAX])
}

/// The same walk over many more seeds, too slow for the unit suite. Run it after a change to
/// the generator: `cargo test -p uo-data --release many_more_seeds -- --ignored`.
#[test]
#[ignore = "walks the gates of 200 seeds; run it after changing the generator"]
fn every_gate_of_many_more_seeds_leads_out() -> Result<(), DataError> {
    let seeds: Vec<u64> = (0..200).map(|n| hash(SEED, 0, n, 0)).collect();
    seeds.chunks(4).try_for_each(assert_gates_lead_out)
}
