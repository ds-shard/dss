//! Tunnels that cross at different heights (#252): whatever the seed, the floor is built, has no
//! cliff, and a player can walk every declared opening from one room to the other.
#![allow(clippy::expect_used)]
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use uo_types::Facet;

use super::tests::{block_checksum, dungeon_tiledata};
use super::*;
use crate::client::{ClientData, Walker};
use crate::dungeon::heights::steps_apart;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The first draft of floor 1, small enough to build many times.
const FIVE_ROOMS_TOML: &str = include_str!("../../tests/data/five_rooms.toml");

/// The five rooms at other heights, portals included.
fn five_rooms_at(heights: &[(&str, i8)]) -> Result<DungeonManifest, ManifestError> {
    let mut manifest = DungeonManifest::from_toml(FIVE_ROOMS_TOML)?;
    for &(name, z) in heights {
        manifest.spaces.get_mut(name).expect("one of the five").z = z;
        for slot in manifest.portal_slots.iter_mut().filter(|s| s.zone == name) {
            for candidate in &mut slot.candidates {
                candidate[2] = i32::from(z);
            }
        }
    }
    Ok(manifest)
}

fn mourned(space: &str, deaths: u32) -> CycleEchoSummary {
    let mut echo = CycleEchoSummary::default();
    echo.space_mortality.insert(space.into(), deaths);
    echo
}

fn inside(space: &SpaceSpec, (x, y): Tile) -> bool {
    (space.x..space.x + space.width).contains(&x) && (space.y..space.y + space.height).contains(&y)
}

/// What is wrong with the declared openings of `dungeon` once any rubble in them is cleared: a
/// step between two floor tiles higher than [`MAX_STEP_HEIGHT`], or no walk from one room to the
/// other and back that keeps to the opening's own corridor. A room that moved is wrong too.
///
/// Steps and walks are both asked because the walk alone sees no cliff: land is one sloped
/// surface, and the walk rules let a mobile climb it however steep it is.
fn faults(dungeon: SynthesizedDungeon) -> Result<Vec<String>, DataError> {
    let dungeon = Arc::new(dungeon);
    let mut client = ClientData::from_memory(&dungeon_tiledata(), Vec::new())?;
    client.mount(Facet::Felucca, dungeon.clone())?;

    let mut faults = Vec::new();
    for opening in dungeon.resolved_openings() {
        let id = &opening.id;
        let mut tiles = BTreeSet::new();
        for rect in &dungeon.rects[opening.rects.clone()] {
            for y in rect.y0..=rect.y1 {
                tiles.extend((rect.x0..=rect.x1).map(|x| (x, y)));
            }
        }
        for &(x, y) in &tiles {
            let z = client.land(Facet::Felucca, x, y)?.z;
            let mut rooms = dungeon.spaces.values();
            if rooms.any(|room| inside(room, (x, y)) && z != room.z) {
                faults.push(format!("{id}: the room at ({x}, {y}) moved to z {z}"));
            }
            for next in [(x + 1, y), (x, y + 1)] {
                if !tiles.contains(&next) {
                    continue;
                }
                let next_z = client.land(Facet::Felucca, next.0, next.1)?.z;
                if i32::from(z.abs_diff(next_z)) > MAX_STEP_HEIGHT {
                    faults.push(format!("{id}: z {z} at ({x}, {y}), z {next_z} at {next:?}"));
                }
            }
        }
        let mut walker = client.walker(Facet::Felucca)?;
        for (start, end) in [(&opening.from, &opening.to), (&opening.to, &opening.from)] {
            if !walks(
                &mut walker,
                &tiles,
                &dungeon.spaces[start],
                &dungeon.spaces[end],
            )? {
                faults.push(format!("{id}: no walk from {start} to {end}"));
            }
        }
    }
    Ok(faults)
}

/// Whether the shard's own steps lead from `start` to `end` over `tiles` alone.
fn walks(
    walker: &mut Walker<'_>,
    tiles: &BTreeSet<Tile>,
    start: &SpaceSpec,
    end: &SpaceSpec,
) -> Result<bool, DataError> {
    let Some(&door) = tiles.iter().find(|&&tile| inside(start, tile)) else {
        return Ok(false);
    };
    let from = Point3D::new(door.0, door.1, start.z);
    let mut seen = BTreeSet::from([(from.x, from.y, from.z)]);
    let mut queue = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        if inside(end, (at.x, at.y)) {
            return Ok(true);
        }
        for next in walker.steps(at)?.into_iter().flatten() {
            if tiles.contains(&(next.x, next.y)) && seen.insert((next.x, next.y, next.z)) {
                queue.push_back(next);
            }
        }
    }
    Ok(false)
}

/// What fails under each of `seeds`.
fn sweep(
    manifest: &DungeonManifest,
    seeds: impl IntoIterator<Item = u64>,
    echo: &CycleEchoSummary,
) -> Result<Vec<String>, DataError> {
    let mut failed = Vec::new();
    for seed in seeds {
        match synthesize(manifest, seed, echo) {
            Err(err) => failed.push(format!("seed {seed}: {err}")),
            Ok(dungeon) => {
                let faults = faults(dungeon)?;
                failed.extend(faults.iter().map(|fault| format!("seed {seed}: {fault}")));
            }
        }
    }
    Ok(failed)
}

/// A floor of `size` tiles a side with square rooms `r0`, `r1`, ... at `(x, y, z)`, `side` tiles
/// wide, and `openings` as `(from, to, width)`.
fn floor(
    size: u16,
    side: u16,
    rooms: &[(u16, u16, i8)],
    openings: &[(usize, usize, u8)],
    extras: u16,
) -> Result<DungeonManifest, ManifestError> {
    let mut toml = format!(
        "floor_id = \"test\"\nreset_mode = \"cyclic_regeneration\"\ndimensions = [{size}, {size}]\n"
    );
    for (i, (x, y, z)) in rooms.iter().enumerate() {
        toml +=
            &format!("[spaces.r{i}]\nx = {x}\ny = {y}\nz = {z}\nwidth = {side}\nheight = {side}\n");
    }
    for (from, to, width) in openings {
        toml += &format!(
            "[[openings]]\nid = \"r{from}_r{to}\"\nfrom = \"r{from}\"\nto = \"r{to}\"\n\
             material = \"stone\"\nwidth = {width}\n\
             state_pool = [\"open\", \"collapsed\", \"flooded_miasma\"]\n"
        );
    }
    toml += &format!(
        "[corridors]\nbranching_density_permille = {}\nmin_width = 1\nmax_width = 4\n\
         narrow_width = 1\nnarrow_passage_ratio_permille = 400\nshortcut_count = {extras}\n\
         trap_density_permille = 0\n",
        if extras > 0 { 900 } else { 0 }
    );
    DungeonManifest::from_toml(&toml)
}

/// Nine rooms in a square, `heights` row by row, each opened to those beside it and to the ones
/// that face it across the floor.
fn nine_rooms(heights: [i8; 9], extras: u16) -> Result<DungeonManifest, ManifestError> {
    let rooms: Vec<(u16, u16, i8)> = (0u16..9)
        .zip(heights)
        .map(|(i, z)| (8 + 28 * (i % 3), 8 + 28 * (i / 3), z))
        .collect();
    let openings: Vec<(usize, usize, u8)> = (0..9)
        .flat_map(|a| (a + 1..9).map(move |b| (a, b)))
        .filter(|(a, b)| (a + b) % 2 == 1 || b - a > 5)
        .map(|(a, b)| (a, b, 1 + ((a + b) % 4) as u8))
        .collect();
    floor(88, 12, &rooms, &openings, extras)
}

/// The heights floor 1 was first drawn with; seed 2 after many deaths in the south is where
/// the cliff was found.
#[test]
fn every_opening_is_walkable_when_rooms_lie_six_apart() -> TestResult {
    let manifest = five_rooms_at(&[
        ("north_goblins", 2),
        ("south_ghouls", -4),
        ("west_gnomes", -4),
    ])?;
    let mut failed = sweep(&manifest, 0..12, &CycleEchoSummary::default())?;
    failed.extend(sweep(&manifest, [2], &mourned("south_ghouls", 250))?);
    assert!(
        failed.is_empty(),
        "{}:\n{}",
        failed.len(),
        failed.join("\n")
    );
    Ok(())
}

/// The digest was taken from the generator as it was before it levelled tunnels: none of the
/// five rooms lies more than a step above another, so not one tile may move.
#[test]
fn the_five_rooms_are_generated_as_before() -> TestResult {
    let manifest = DungeonManifest::from_toml(FIVE_ROOMS_TOML)?;
    assert_eq!(floor_digest(&manifest)?, 0x96e4_866b_9c26_aa35);
    Ok(())
}

/// Digest of all that a floor gives the shard over many cycles: every block, opening, narrow
/// passage and portal.
fn floor_digest(manifest: &DungeonManifest) -> Result<u64, Box<dyn std::error::Error>> {
    let blocks: Vec<BlockPos> = (0..64)
        .flat_map(|x| (0..64).map(move |y| BlockPos::new(x, y)))
        .collect();
    let mut digest = Fnv1a64::new();
    for echo in [CycleEchoSummary::default(), mourned("south_ghouls", 250)] {
        for seed in 0..32 {
            let floor = synthesize(manifest, seed, &echo)?;
            digest.write_u64(block_checksum(&floor, &blocks)?);
            for opening in floor.resolved_openings() {
                digest.write_str(&opening.id);
                digest.write_u8(opening.state.tag());
                let (x0, y0, x1, y1) = opening.corridor_rect.expect("a corridor");
                for side in [x0, y0, x1, y1] {
                    digest.write_u16(side);
                }
            }
            for (x, y, z) in floor.falls().into_iter().flat_map(|fall| fall.tiles) {
                digest.write_u16(x);
                digest.write_u16(y);
                digest.write_u16(u16::from(z.cast_unsigned()));
            }
            for (x0, y0, x1, y1) in floor.narrow_passage_rects() {
                for side in [x0, y0, x1, y1] {
                    digest.write_u16(side);
                }
            }
            for (zone, portal) in floor.active_portals() {
                digest.write_str(zone);
                digest.write_u16(portal.x);
                digest.write_u16(portal.y);
                digest.write_u8(portal.z as u8);
            }
        }
    }
    Ok(digest.finish())
}

#[test]
fn every_opening_is_walkable_on_a_crowded_uneven_floor() -> TestResult {
    let manifest = nine_rooms([0, 12, -12, 9, -9, 6, -6, 12, -12], 6)?;
    let failed = sweep(&manifest, 0..16, &CycleEchoSummary::default())?;
    assert!(
        failed.is_empty(),
        "{}:\n{}",
        failed.len(),
        failed.join("\n")
    );
    Ok(())
}

/// The rooms `r0` and `r2` have no opening between them and are 9 steps apart for a climb of 20;
/// under seeds 0 and 2 a shortcut joins them. The floor does without it.
#[test]
fn a_shortcut_never_costs_the_floor() -> TestResult {
    let rooms = [(8, 8, 20), (28, 8, 5), (8, 28, 0)];
    let manifest = floor(48, 12, &rooms, &[(0, 1, 2), (1, 2, 1)], 6)?;
    let failed = sweep(&manifest, 0..8, &CycleEchoSummary::default())?;
    assert!(
        failed.is_empty(),
        "{}:\n{}",
        failed.len(),
        failed.join("\n")
    );
    let mut without = Vec::new();
    for seed in 0..8 {
        if synthesize(&manifest, seed, &CycleEchoSummary::default())?.dropped_extras() {
            without.push(seed);
        }
    }
    assert_eq!(without, [0, 2]);
    Ok(())
}

/// The opening runs through a third room, too high to reach in the 9 steps to it. No ramp
/// mends that, so the floor is refused whatever state the tunnel is in.
#[test]
fn refuses_an_opening_through_a_room_too_high_to_reach() -> TestResult {
    let manifest = floor(
        64,
        12,
        &[(8, 8, 0), (28, 8, 20), (48, 8, 0)],
        &[(0, 2, 3)],
        0,
    )?;
    for seed in 0..8 {
        let err = synthesize(&manifest, seed, &CycleEchoSummary::default())
            .expect_err("a room 20 up in 9 steps");
        assert_eq!(
            err.to_string(),
            "openings `r0_r2` join space `r1` (z=20) to `r0` (z=0) in 9 steps, but a step climbs \
             at most 2"
        );
    }
    Ok(())
}

/// Rooms 9 steps apart: a climb of 18 is built under every seed, one of 19 is refused when the
/// manifest is read.
#[test]
fn refuses_an_opening_too_short_for_its_climb() -> TestResult {
    let two_rooms = |z| floor(48, 12, &[(8, 8, 0), (28, 8, z)], &[(0, 1, 3)], 0);
    let failed = sweep(&two_rooms(18)?, 0..8, &CycleEchoSummary::default())?;
    assert!(
        failed.is_empty(),
        "{}:\n{}",
        failed.len(),
        failed.join("\n")
    );

    let err = two_rooms(19).expect_err("a climb of 19 in 9 steps");
    assert_eq!(
        err.to_string(),
        "opening `r0_r1` joins space `r0` (z=0) to `r1` (z=19), 9 steps apart, but a step climbs \
         at most 2"
    );
    Ok(())
}

/// The corridor's middle leg can run along the side of `r0`, which makes the walk shorter than
/// the way between the doorways. Refused at once, not under half of the seeds.
#[test]
fn refuses_a_climb_that_only_some_seeds_could_hold() {
    let err = floor(48, 12, &[(8, 8, 0), (22, 16, 12)], &[(0, 1, 1)], 0)
        .expect_err("a climb of 12 between rooms 3 steps apart");
    assert!(matches!(
        err,
        ManifestError::OpeningTooSteep { steps: 3, .. }
    ));
}

/// Rooms side by side have no tunnel to ramp between them. The walk from the hub checks only the
/// steps to tiles that it has not reached yet, so it misses a cliff whose two sides it reaches at
/// the same time.
#[test]
fn refuses_rooms_that_touch_at_heights_a_step_cannot_climb() -> TestResult {
    let rooms = |z| {
        let rooms = [(8, 8, 0), (20, 8, z), (32, 8, 0)];
        floor(64, 12, &rooms, &[(0, 2, 3)], 0)
    };
    let err = rooms(3).expect_err("a drop of 3 between two rooms");
    assert_eq!(
        err.to_string(),
        "spaces `r0` (z=0) and `r1` (z=3) touch, but a step climbs at most 2"
    );
    // Apart, or a step lower, they are fine.
    synthesize(&rooms(2)?, 0, &CycleEchoSummary::default())?;
    floor(64, 12, &[(8, 8, 0), (21, 21, 9)], &[], 0)?;
    Ok(())
}

#[test]
fn rooms_in_the_corners_of_the_largest_floor_are_counted_apart() -> TestResult {
    let manifest = floor(65_528, 12, &[(0, 0, 0), (65_516, 65_516, 0)], &[], 0)?;
    let (a, b) = (&manifest.spaces["r0"], &manifest.spaces["r1"]);
    assert_eq!(steps_apart(a, b), 2 * (65_516 - 11));
    Ok(())
}

/// Two rooms anywhere on the floor, touching and overlapping ones too, with the steepest climb
/// the manifest may ask for: no seed may refuse what the manifest was allowed.
#[test]
fn two_rooms_a_manifest_may_join_are_joined_under_every_seed() -> TestResult {
    let mut roll = SplitMix64::new(252);
    for _ in 0..40 {
        let mut at = || 2 + roll.next_range(40) as u16;
        let rooms = [(at(), at(), 0), (at(), at(), 0)];
        let width = 1 + roll.next_range(5) as u8;
        let mut manifest = floor(56, 12, &rooms, &[(0, 1, width)], 0)?;
        let climbs = |z: &i8| {
            manifest.spaces.get_mut("r1").expect("a room").z = *z;
            manifest.validate().is_ok()
        };
        let z = (0..=i8::MAX).rev().find(climbs).expect("level ground");
        for seed in 0..12 {
            synthesize(&manifest, seed, &CycleEchoSummary::default())
                .map_err(|err| format!("{rooms:?} width {width} z {z} seed {seed}: {err}"))?;
        }
    }
    Ok(())
}
