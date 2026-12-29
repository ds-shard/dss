#![allow(clippy::expect_used)]
use std::collections::BTreeSet;
use std::sync::Arc;

use uo_types::{Direction, Facet};

use super::*;
use crate::client::ClientData;
use crate::dungeon::carving::{RampAxis, sample_from_rects};
use crate::dungeon::corridors::{CorridorAxis, build_z_corridor, clashes_existing_elevation};
use crate::dungeon::manifest::MAX_NARROW_WIDTH;
use crate::dungeon::reach::RectIndex;
use crate::physics::StepOutcome;
use crate::testdata::{StaticDef, TileDataLayout, tiledata_image};
use crate::tiledata::TileFlags;

const CONNECTED_FLOOR_TOML: &str = r#"
floor_id = "crystal_cavern"
reset_mode = "cyclic_regeneration"
dimensions = [512, 512]

[spaces.monument_hall]
x = 224
y = 224
z = 0
width = 64
height = 64
base_light = 6
acoustics_permille = 800
owner_tag = "crown_wardens"

[spaces.east_bladewolves]
x = 304
y = 176
z = 0
width = 64
height = 80
base_light = 18

[spaces.west_gnomes]
x = 64
y = 200
z = -5
width = 64
height = 64
acoustics_permille = 300
base_miasma = 40

[spaces.south_ghouls]
x = 224
y = 352
z = 0
width = 64
height = 64

[spaces.north_goblins]
x = 224
y = 64
z = 2
width = 64
height = 64

[[openings]]
id = "west_shortcut"
from = "monument_hall"
to = "west_gnomes"
kind = "breakable_wall"
material = "stone"
width = 2
sound_transmission_permille = 250
state_pool = ["open", "collapsed", "flooded_miasma"]

[[openings]]
id = "east_run"
from = "monument_hall"
to = "east_bladewolves"
kind = "grate"
material = "iron"
width = 4
sound_transmission_permille = 900
state_pool = ["open", "collapsed"]

[[openings]]
id = "north_shaft"
from = "monument_hall"
to = "north_goblins"
kind = "tunnel"
material = "stone"
width = 3
sound_transmission_permille = 500
state_pool = ["open", "flooded_miasma"]

[[openings]]
id = "south_drop"
from = "monument_hall"
to = "south_ghouls"
kind = "door"
material = "wood"
width = 1
sound_transmission_permille = 600
state_pool = ["open", "collapsed"]

[[portal_slots]]
zone = "east_bladewolves"
candidates = [[312, 180, 0], [340, 215, 0], [328, 224, 0]]

[[portal_slots]]
zone = "west_gnomes"
candidates = [[80, 216, -5], [96, 232, -5]]

[corridors]
branching_density_permille = 650
min_width = 3
max_width = 5
narrow_width = 2
narrow_passage_ratio_permille = 250
shortcut_count = 3
trap_density_permille = 150
"#;

const CONNECTED_FLOOR_REORDERED_TOML: &str = r#"
dimensions = [512, 512]
reset_mode = "cyclic_regeneration"
floor_id = "crystal_cavern"

[corridors]
trap_density_permille = 150
shortcut_count = 3
narrow_passage_ratio_permille = 250
narrow_width = 2
max_width = 5
min_width = 3
branching_density_permille = 650

[[portal_slots]]
candidates = [[96, 232, -5], [80, 216, -5]]
zone = "west_gnomes"

[[portal_slots]]
zone = "east_bladewolves"
candidates = [[328, 224, 0], [312, 180, 0], [340, 215, 0]]

[[openings]]
state_pool = ["collapsed", "open"]
sound_transmission_permille = 600
width = 1
material = "wood"
kind = "door"
to = "south_ghouls"
from = "monument_hall"
id = "south_drop"

[[openings]]
id = "north_shaft"
from = "monument_hall"
to = "north_goblins"
kind = "tunnel"
material = "stone"
width = 3
sound_transmission_permille = 500
state_pool = ["flooded_miasma", "open"]

[[openings]]
id = "east_run"
from = "monument_hall"
to = "east_bladewolves"
kind = "grate"
material = "iron"
width = 4
sound_transmission_permille = 900
state_pool = ["collapsed", "open"]

[[openings]]
id = "west_shortcut"
from = "monument_hall"
to = "west_gnomes"
kind = "breakable_wall"
material = "stone"
width = 2
sound_transmission_permille = 250
state_pool = ["flooded_miasma", "open", "collapsed"]

[spaces.north_goblins]
height = 64
width = 64
z = 2
y = 64
x = 224

[spaces.south_ghouls]
x = 224
y = 352
z = 0
width = 64
height = 64

[spaces.west_gnomes]
base_miasma = 40
acoustics_permille = 300
height = 64
width = 64
z = -5
y = 200
x = 64

[spaces.east_bladewolves]
base_light = 18
height = 80
width = 64
z = 0
y = 176
x = 304

[spaces.monument_hall]
owner_tag = "crown_wardens"
acoustics_permille = 800
base_light = 6
height = 64
width = 64
z = 0
y = 224
x = 224
"#;

pub(super) fn block_checksum(
    dungeon: &SynthesizedDungeon,
    blocks: &[BlockPos],
) -> Result<u64, DataError> {
    let mut h = Fnv1a64::new();
    for &pos in blocks {
        let land = dungeon.land_block(pos)?;
        for cell in land.cells {
            h.write_u16(cell.id);
            h.write_u8(cell.z as u8);
        }
        let statics = dungeon.static_block(pos)?;
        h.write_u64(statics.len() as u64);
        for tile in statics {
            h.write_u16(tile.id);
            h.write_u8(tile.x);
            h.write_u8(tile.y);
            h.write_u8(tile.z as u8);
            h.write_u16(tile.hue);
        }
    }
    Ok(h.finish())
}

pub(super) fn dungeon_tiledata() -> Vec<u8> {
    let mut statics = Vec::new();
    let wall_flags = (TileFlags::IMPASSABLE | TileFlags::WALL).bits();
    for &id in &palette::WALL_STATIC {
        statics.push(StaticDef::simple(id, wall_flags, 22));
    }
    let static_count = 0x100; // Multiple of 32 covering 0x0082.
    tiledata_image(
        TileDataLayout::Modern,
        |id| {
            if id == palette::VOID_LAND || palette::WATER.contains(&id) {
                (TileFlags::IMPASSABLE.bits(), 0, "void")
            } else {
                (TileFlags::NONE.bits(), 0, "floor")
            }
        },
        &statics,
        static_count,
    )
}

#[test]
fn deterministic_and_request_order_independent() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_a = DungeonManifest::from_toml(CONNECTED_FLOOR_TOML)?;
    let manifest_b = DungeonManifest::from_toml(CONNECTED_FLOOR_REORDERED_TOML)?;
    let mut echo = CycleEchoSummary::default();
    echo.space_mortality.insert("west_gnomes".into(), 17);
    echo.space_mortality.insert("east_bladewolves".into(), 9);

    let d1 = synthesize(&manifest_a, 0xCAFE_BABE, &echo)?;
    let d2 = synthesize(&manifest_b, 0xCAFE_BABE, &echo)?;

    assert_eq!(d1.manifest_hash(), d2.manifest_hash());
    assert_eq!(d1.resolved_openings(), d2.resolved_openings());
    assert_eq!(d1.narrow_passage_rects(), d2.narrow_passage_rects());
    assert_eq!(d1.active_portals(), d2.active_portals());
    assert_eq!(d1.echo_intensity_for("west_gnomes"), 17);
    assert_eq!(d1.echo_intensity_for("north_goblins"), 0);

    let sample_blocks: Vec<BlockPos> = (0..64)
        .flat_map(|x| (0..64).map(move |y| BlockPos::new(x, y)))
        .step_by(19)
        .collect();

    let forward: Vec<u64> = sample_blocks
        .iter()
        .map(|&p| block_checksum(&d1, &[p]))
        .collect::<Result<_, _>>()?;
    let mut reversed: Vec<u64> = sample_blocks
        .iter()
        .rev()
        .map(|&p| block_checksum(&d2, &[p]))
        .collect::<Result<_, _>>()?;
    reversed.reverse();
    assert_eq!(forward, reversed);
    Ok(())
}

#[test]
fn rect_index_samples_every_tile_like_the_full_scan() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(CONNECTED_FLOOR_TOML)?;
    let dungeon = synthesize(&manifest, 7, &CycleEchoSummary::default())?;
    // The floor as it is, and cut short of a whole index cell and through its rects.
    let whole = (dungeon.width, dungeon.height);
    for (width, height) in [whole, (whole.0 - 100, whole.1 - 40)] {
        let index = RectIndex::new(&dungeon.rects, width, height);
        for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
            let scan = sample_from_rects(&dungeon.rects, x, y);
            assert_eq!(index.sample(x, y), scan, "({x}, {y}) of {width}x{height}");
        }
    }
    Ok(())
}

#[test]
fn seed_and_echo_reshape_corridors_while_preserving_anchor_spaces()
-> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(CONNECTED_FLOOR_TOML)?;
    let base_echo = CycleEchoSummary::default();
    let mut heavy_echo = CycleEchoSummary::default();
    heavy_echo
        .space_mortality
        .insert("east_bladewolves".into(), 200);
    heavy_echo
        .opening_states
        .insert("west_shortcut".into(), TunnelState::FloodedMiasma);

    let d_a = synthesize(&manifest, 100, &base_echo)?;
    let d_b = synthesize(&manifest, 101, &base_echo)?;
    let d_c = synthesize(&manifest, 100, &heavy_echo)?;

    assert_ne!(base_echo.echo_hash(), heavy_echo.echo_hash());

    let blocks: Vec<BlockPos> = (0..64)
        .flat_map(|x| (0..64).map(move |y| BlockPos::new(x, y)))
        .collect();
    let h_a = block_checksum(&d_a, &blocks)?;
    let h_b = block_checksum(&d_b, &blocks)?;
    let h_c = block_checksum(&d_c, &blocks)?;
    assert_ne!(
        h_a, h_b,
        "different cycle_seed must produce a different floor"
    );
    assert_ne!(
        h_a, h_c,
        "different echo_summary must produce a different floor"
    );

    // Explicit echo override honored.
    let west_c = d_c
        .resolved_openings()
        .iter()
        .find(|o| o.id == "west_shortcut")
        .expect("west_shortcut exists");
    assert_eq!(west_c.state, TunnelState::FloodedMiasma);

    // Anchor space interiors remain untouched and identical across cycles.
    for (name, space) in &manifest.spaces {
        let (cx, cy) = space_center(space);
        assert_eq!(d_a.spaces()[name], *space);
        assert_eq!(d_b.spaces()[name], *space);
        assert_eq!(d_a.sample_tile(cx, cy).map(|s| s.z), Some(space.z));
        assert_eq!(d_b.sample_tile(cx, cy).map(|s| s.z), Some(space.z));
        assert_eq!(d_c.sample_tile(cx, cy).map(|s| s.z), Some(space.z));
    }
    Ok(())
}

/// Whether whoever stands on `(x, y)` is in a narrow passage: nothing wider leads over it.
fn is_narrow(rects: &[CarvedRect], x: u16, y: u16) -> bool {
    let mut over = rects.iter().filter(|rect| rect.contains(x, y)).peekable();
    over.peek().is_some() && over.all(|rect| rect.is_narrow)
}

#[test]
fn narrow_passage_rects_emitted_for_width_at_most_two() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(CONNECTED_FLOOR_TOML)?;
    let dungeon = synthesize(&manifest, 7, &CycleEchoSummary::default())?;

    let west = dungeon
        .resolved_openings()
        .iter()
        .find(|o| o.id == "west_shortcut")
        .expect("west_shortcut");
    assert!(west.is_narrow_passage);
    assert_eq!(west.width, 2);

    let south = dungeon
        .resolved_openings()
        .iter()
        .find(|o| o.id == "south_drop")
        .expect("south_drop");
    assert!(south.is_narrow_passage);
    assert_eq!(south.width, 1);

    let east = dungeon
        .resolved_openings()
        .iter()
        .find(|o| o.id == "east_run")
        .expect("east_run");
    assert!(!east.is_narrow_passage);
    assert_eq!(east.width, 4);

    let narrow_rects = dungeon.narrow_passage_rects();
    let leads_over = |opening: &ResolvedOpening| {
        let (x0, y0, x1, y1) = opening.corridor_rect.expect("a corridor");
        let over = |&&(left, top, right, bottom): &&Bounds| {
            left >= x0 && top >= y0 && right <= x1 && bottom <= y1
        };
        narrow_rects.iter().filter(over).count()
    };
    assert!(leads_over(west) > 0);
    assert!(leads_over(south) > 0);
    assert_eq!(leads_over(east), 0);

    // Just the tiles where one stands in a narrow passage, and no tile of a room.
    let mut narrow = 0;
    for (x, y) in (0..512).flat_map(|x| (0..512).map(move |y| (x, y))) {
        let within = |&(x0, y0, x1, y1): &Bounds| (x0..=x1).contains(&x) && (y0..=y1).contains(&y);
        let is_narrow = is_narrow(&dungeon.rects, x, y);
        assert_eq!(narrow_rects.iter().any(within), is_narrow, "({x},{y})");
        narrow += u32::from(is_narrow);
    }
    assert!(narrow > 0);

    for (x0, y0, x1, y1) in narrow_rects {
        let minor = (x1 - x0 + 1).min(y1 - y0 + 1);
        assert!(
            minor <= u16::from(MAX_NARROW_WIDTH),
            "narrow rect ({x0},{y0})-({x1},{y1}) has minor axis {minor} > {MAX_NARROW_WIDTH}"
        );
    }
    Ok(())
}

/// A giant fits no narrow passage (RFC-0041 §1), and whoever comes down has no way out but on:
/// whatever fell in, it can walk from the Monument Hall over all of the first floor that is not
/// narrow. Seeds 1, 6 and 10 are among those that need a tunnel dug out for it.
#[test]
fn a_giant_reaches_every_room_of_the_first_floor() -> Result<(), Box<dyn std::error::Error>> {
    let places = crate::places::Places::embedded()?;
    let Some(crate::places::Body::Floor(floor)) =
        places.get("crystal_cavern").map(crate::places::Place::body)
    else {
        return Err("crystal_cavern missing from data/places".into());
    };
    let crate::places::FloorPlan::Rock(plan) = &floor.plan else {
        return Err("crystal_cavern is not a rock floor".into());
    };
    let plan = plan.clone();
    let hall = space_center(&plan.spaces["monument_hall"]);
    for seed in 1..=12 {
        let floor = synthesize(&plan, seed, &CycleEchoSummary::default())?;
        // Every tile there is, but those of the narrow passages, walked one by one.
        let mut ahead = vec![false; usize::from(floor.width) * usize::from(floor.height)];
        let at = |x: u16, y: u16| usize::from(y) * usize::from(floor.width) + usize::from(x);
        for rect in floor.rects.iter().filter(|rect| rect.kind.is_walkable()) {
            for (x, y) in (rect.x0..=rect.x1).flat_map(|x| (rect.y0..=rect.y1).map(move |y| (x, y)))
            {
                ahead[at(x, y)] = true;
            }
        }
        for (x0, y0, x1, y1) in floor.narrow_passage_rects() {
            for (x, y) in (x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (x, y))) {
                ahead[at(x, y)] = false;
            }
        }
        let mut ends = vec![hall];
        while let Some((x, y)) = ends.pop() {
            if std::mem::take(&mut ahead[at(x, y)]) {
                // No room or tunnel reaches the edge of the floor.
                ends.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
            }
        }
        let cut_off = ahead.iter().position(|&left| left);
        assert_eq!(cut_off, None, "seed {seed}: a tile no giant gets to");
    }
    Ok(())
}

/// Where the plan has only narrow ways to a room, it is dug as it is.
#[test]
fn a_room_only_narrow_ways_lead_to_is_no_error() -> Result<(), Box<dyn std::error::Error>> {
    let mut plan = DungeonManifest::from_toml(CONNECTED_FLOOR_TOML)?;
    for opening in &mut plan.openings {
        opening.width = 1;
    }
    for seed in 0..8 {
        synthesize(&plan, seed, &CycleEchoSummary::default())?;
    }
    Ok(())
}

#[test]
fn clash_detection_rejects_collapsed_isolation() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(
        r#"
floor_id = "isolated_test"
reset_mode = "cyclic_regeneration"
dimensions = [128, 128]

[spaces.monument_hall]
x = 16
y = 16
z = 0
width = 32
height = 32

[spaces.east_vault]
x = 72
y = 16
z = 0
width = 32
height = 32

[[openings]]
id = "only_bridge"
from = "monument_hall"
to = "east_vault"
kind = "tunnel"
material = "stone"
width = 3
state_pool = ["collapsed"]

[corridors]
branching_density_permille = 0
min_width = 3
max_width = 4
narrow_width = 2
narrow_passage_ratio_permille = 0
shortcut_count = 0
trap_density_permille = 0
"#,
    )?;
    let err = synthesize(&manifest, 1, &CycleEchoSummary::default())
        .expect_err("isolated space must fail synthesis");
    assert!(
        matches!(err, SynthError::DisconnectedSpace { ref space, .. } if space == "east_vault"),
        "unexpected error: {err}"
    );

    // Also test explicit echo override collapsing an otherwise multi-state opening.
    let mut multi = manifest;
    multi.openings[0].state_pool = vec![TunnelState::Open, TunnelState::Collapsed];
    let mut echo = CycleEchoSummary::default();
    echo.opening_states
        .insert("only_bridge".into(), TunnelState::Collapsed);
    let err = synthesize(&multi, 1, &echo).expect_err("echo-collapsed sole bridge must fail");
    assert!(
        matches!(err, SynthError::DisconnectedSpace { ref space, .. } if space == "east_vault"),
        "unexpected error: {err}"
    );
    Ok(())
}

#[test]
fn clash_detection_rejects_unreachable_portal() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(
        r#"
floor_id = "bad_portal"
reset_mode = "cyclic_regeneration"
dimensions = [128, 128]

[spaces.monument_hall]
x = 16
y = 16
z = 0
width = 32
height = 32

[[portal_slots]]
zone = "monument_hall"
candidates = [[100, 100, 0]]

[corridors]
branching_density_permille = 0
min_width = 3
max_width = 4
narrow_width = 2
narrow_passage_ratio_permille = 0
shortcut_count = 0
trap_density_permille = 0
"#,
    )?;
    let err = synthesize(&manifest, 1, &CycleEchoSummary::default())
        .expect_err("unreachable portal must fail synthesis");
    assert!(
        matches!(err, SynthError::DisconnectedPortal { ref zone, .. } if zone == "monument_hall"),
        "unexpected error: {err}"
    );
    Ok(())
}

#[test]
fn fallback_promotes_unforced_collapsed_opening_to_keep_floor_connected()
-> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(
        r#"
floor_id = "fallback_test"
reset_mode = "cyclic_regeneration"
dimensions = [128, 128]

[spaces.monument_hall]
x = 16
y = 16
z = 0
width = 32
height = 32

[spaces.east_vault]
x = 72
y = 16
z = 0
width = 32
height = 32

[[openings]]
id = "sole_tunnel"
from = "monument_hall"
to = "east_vault"
kind = "tunnel"
material = "stone"
width = 3
state_pool = ["open", "collapsed"]

[corridors]
branching_density_permille = 0
min_width = 3
max_width = 4
narrow_width = 2
narrow_passage_ratio_permille = 0
shortcut_count = 0
trap_density_permille = 0
"#,
    )?;
    // Across 16 seeds, several naturally roll Collapsed and must be promoted to Open.
    for seed in 0..16 {
        let dungeon = synthesize(&manifest, seed, &CycleEchoSummary::default())?;
        let opening = &dungeon.resolved_openings()[0];
        assert_eq!(opening.state, TunnelState::Open);
    }
    Ok(())
}

#[test]
fn walk_z_and_los_validated_through_client_data() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(CONNECTED_FLOOR_TOML)?;
    let dungeon = Arc::new(synthesize(&manifest, 42, &CycleEchoSummary::default())?);

    let mut client = ClientData::from_memory(&dungeon_tiledata(), Vec::new())?;
    client.mount(Facet::Felucca, dungeon.clone())?;

    // Check every anchor room: stepping inside succeeds and eye-to-eye LOS is clear,
    // while stepping into the surrounding perimeter wall fails.
    for space in manifest.spaces.values() {
        let (cx, cy) = space_center(space);
        let center = Point3D::new(cx, cy, space.z);
        let step = client.resolve_step(Facet::Felucca, center, Direction::East)?;
        assert!(step.is_stepped(), "expected walkable step inside space");

        let far = Point3D::new(cx + 10, cy, space.z);
        assert!(client.mobiles_see(Facet::Felucca, center, far)?);

        let edge = Point3D::new(space.x, cy, space.z);
        let west = client.resolve_step(Facet::Felucca, edge, Direction::West)?;
        // Either blocked by perimeter wall or enters an open corridor on the west edge.
        if let StepOutcome::Stepped { position, .. } = west {
            assert!(
                (i32::from(position.z) - i32::from(space.z)).abs() <= MAX_STEP_HEIGHT,
                "corridor exit step exceeded MAX_STEP_HEIGHT"
            );
        }
    }

    // Verify a mobile can walk continuously across a ramped corridor connecting z=0 to z=-5.
    let mut echo = CycleEchoSummary::default();
    echo.opening_states
        .insert("west_shortcut".into(), TunnelState::Open);
    let ramped = Arc::new(synthesize(&manifest, 42, &echo)?);
    client.mount(Facet::Felucca, ramped.clone())?;

    let west = &manifest.spaces["west_gnomes"];
    let hub = &manifest.spaces["monument_hall"];
    let path = client.find_path(
        Facet::Felucca,
        Point3D::new(hub.x + 1, hub.y + hub.height / 2, hub.z),
        Point3D::new(west.x + west.width - 2, west.y + west.height / 2, west.z),
        20_000,
    )?;
    assert!(
        path.is_some(),
        "A* path must exist between monument_hall (z=0) and west_gnomes (z=-5)"
    );
    Ok(())
}

#[test]
fn collapsed_and_miasma_states_emit_expected_tiles_and_statics()
-> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(
        r#"
floor_id = "states_test"
reset_mode = "cyclic_regeneration"
dimensions = [128, 128]

[spaces.monument_hall]
x = 16
y = 16
z = 0
width = 32
height = 32

[spaces.east_wing]
x = 72
y = 16
z = 0
width = 32
height = 32

[[openings]]
id = "south_miasma"
from = "monument_hall"
to = "east_wing"
kind = "tunnel"
material = "stone"
width = 3
state_pool = ["flooded_miasma"]

[[openings]]
id = "north_collapsed"
from = "monument_hall"
to = "east_wing"
kind = "tunnel"
material = "stone"
width = 3
state_pool = ["collapsed"]

[corridors]
branching_density_permille = 0
min_width = 3
max_width = 4
narrow_width = 2
narrow_passage_ratio_permille = 0
shortcut_count = 0
trap_density_permille = 0
"#,
    )?;
    let mut echo = CycleEchoSummary::default();
    echo.opening_states
        .insert("south_miasma".into(), TunnelState::FloodedMiasma);
    echo.opening_states
        .insert("north_collapsed".into(), TunnelState::Collapsed);
    let dungeon = Arc::new(synthesize(&manifest, 3, &echo)?);
    let mut client = ClientData::from_memory(&dungeon_tiledata(), Vec::new())?;
    client.mount(Facet::Felucca, dungeon.clone())?;

    let mut saw_miasma = false;
    for y in 16..48 {
        for x in 48..72 {
            let land = client.land(Facet::Felucca, x, y)?;
            if palette::MIASMA_FLOOR.contains(&land.id) {
                saw_miasma = true;
            }
        }
    }
    assert!(
        saw_miasma,
        "FloodedMiasma corridor must emit miasma floor tiles"
    );
    // Three tiles of the length of the other fell in, all across, and its floor lies under them.
    let falls = dungeon.falls();
    let [fall] = falls.as_slice() else {
        return Err(format!("one fall: {falls:?}").into());
    };
    assert_eq!(
        (fall.opening.as_str(), fall.material.as_str()),
        ("north_collapsed", "stone")
    );
    let (columns, rows): (BTreeSet<u16>, BTreeSet<u16>) =
        fall.tiles.iter().map(|&(x, y, _)| (x, y)).unzip();
    assert_eq!(fall.tiles.len(), 9);
    assert_eq!((columns.len(), rows.len()), (3, 3));
    for &(x, y, z) in &fall.tiles {
        assert!(palette::STONE_FLOOR.contains(&client.land(Facet::Felucca, x, y)?.id));
        assert_eq!(client.top_z(Facet::Felucca, x, y)?, Some(z), "({x},{y})");
    }
    Ok(())
}

/// A collapsed tunnel of the first floor can be walked from both ends up to where it fell in, and
/// not past it: no other room or tunnel touches the fall, so nothing leads around it on the spot.
#[test]
fn a_fallen_tunnel_is_blocked_all_across() -> Result<(), Box<dyn std::error::Error>> {
    let places = crate::places::Places::embedded()?;
    let Some(crate::places::Body::Floor(floor)) =
        places.get("crystal_cavern").map(crate::places::Place::body)
    else {
        return Err("crystal_cavern missing from data/places".into());
    };
    let crate::places::FloorPlan::Rock(plan) = &floor.plan else {
        return Err("crystal_cavern is not a rock floor".into());
    };
    let plan = plan.clone();
    let mut falls = 0;
    for seed in 1..=12 {
        let floor = synthesize(&plan, seed, &CycleEchoSummary::default())?;
        for (nth, fall) in floor.falls().into_iter().enumerate() {
            falls += 1;
            let mut openings = floor.resolved_openings().iter();
            let opening = openings.find(|opening| opening.id == fall.opening);
            let opening = opening.ok_or("its opening")?;
            assert_eq!(opening.state, TunnelState::Collapsed);
            let across = usize::from(opening.width);
            assert_eq!(fall.tiles.len(), 3 * across, "seed {seed}, fall {nth}");
            // All around it lie its own tunnel, before and after it, and rock.
            let fallen: BTreeSet<(u16, u16)> = fall.tiles.iter().map(|&(x, y, _)| (x, y)).collect();
            let around = |&(x, y): &(u16, u16)| [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
            let mut beside: BTreeSet<(u16, u16)> = fallen.iter().flat_map(around).collect();
            beside.retain(|&(x, y)| {
                !fallen.contains(&(x, y))
                    && floor
                        .sample_tile(x, y)
                        .is_some_and(|cell| cell.kind.is_walkable())
            });
            assert_eq!(beside.len(), 2 * across, "seed {seed}: {}", fall.opening);
            let own = |&(x, y): &(u16, u16)| {
                let own = &floor.rects[opening.rects.clone()];
                own.iter().any(|rect| rect.contains(x, y))
            };
            assert!(beside.iter().all(own));
        }
    }
    assert!(falls > 20, "{falls}");
    Ok(())
}

#[test]
fn derivation_hash_tracks_manifest_seed_and_echo_deterministically()
-> Result<(), Box<dyn std::error::Error>> {
    let manifest_a = DungeonManifest::from_toml(CONNECTED_FLOOR_TOML)?;
    let manifest_b = DungeonManifest::from_toml(CONNECTED_FLOOR_REORDERED_TOML)?;
    let mut manifest_renamed = manifest_a.clone();
    manifest_renamed.floor_id = "crystal_cavern_alt".into();

    let echo_base = CycleEchoSummary::default();
    let mut echo_mortality = CycleEchoSummary::default();
    echo_mortality
        .space_mortality
        .insert("west_gnomes".into(), 5);
    let mut echo_override = CycleEchoSummary::default();
    echo_override
        .opening_states
        .insert("west_shortcut".into(), TunnelState::Open);

    let d1 = synthesize(&manifest_a, 777, &echo_base)?;
    let d2 = synthesize(&manifest_b, 777, &echo_base)?;
    let d_manifest = synthesize(&manifest_renamed, 777, &echo_base)?;
    let d_seed = synthesize(&manifest_a, 778, &echo_base)?;
    let d_echo_mortality = synthesize(&manifest_a, 777, &echo_mortality)?;
    let d_echo_override = synthesize(&manifest_a, 777, &echo_override)?;

    assert_eq!(SYNTH_SCHEMA_VERSION, 6);
    assert_eq!(d1.derivation_hash(), d2.derivation_hash());
    assert_ne!(d1.derivation_hash(), d_manifest.derivation_hash());
    assert_ne!(d1.derivation_hash(), d_seed.derivation_hash());
    assert_ne!(d1.derivation_hash(), d_echo_mortality.derivation_hash());
    assert_ne!(d1.derivation_hash(), d_echo_override.derivation_hash());
    assert_eq!(
        d1.derivation_hash(),
        compute_derivation_hash(d1.manifest_hash(), 777, echo_base.echo_hash())
    );
    Ok(())
}

#[test]
fn border_touching_spaces_never_invert_corridor_rects() -> Result<(), Box<dyn std::error::Error>> {
    // Spaces placed flush against every edge (x=0, y=0, x=63, y=63) with width 1..=2 openings.
    let manifest = DungeonManifest::from_toml(
        r#"
floor_id = "border_edge_test"
reset_mode = "cyclic_regeneration"
dimensions = [64, 64]

[spaces.monument_hall]
x = 24
y = 24
z = 0
width = 16
height = 16

[spaces.nw_corner]
x = 0
y = 0
z = 0
width = 4
height = 4

[spaces.ne_corner]
x = 60
y = 0
z = 0
width = 4
height = 4

[spaces.sw_corner]
x = 0
y = 60
z = 0
width = 4
height = 4

[spaces.se_corner]
x = 60
y = 60
z = 0
width = 4
height = 4

[[openings]]
id = "to_nw"
from = "monument_hall"
to = "nw_corner"
kind = "tunnel"
material = "stone"
width = 1
state_pool = ["open"]

[[openings]]
id = "to_ne"
from = "monument_hall"
to = "ne_corner"
kind = "tunnel"
material = "stone"
width = 2
state_pool = ["open"]

[[openings]]
id = "to_sw"
from = "monument_hall"
to = "sw_corner"
kind = "tunnel"
material = "stone"
width = 2
state_pool = ["open"]

[[openings]]
id = "to_se"
from = "monument_hall"
to = "se_corner"
kind = "tunnel"
material = "stone"
width = 1
state_pool = ["open"]

[corridors]
branching_density_permille = 1000
min_width = 1
max_width = 2
narrow_width = 1
narrow_passage_ratio_permille = 500
shortcut_count = 4
trap_density_permille = 0
"#,
    )?;

    // Directly exercise make_h / make_v clamping on extreme edge coordinates.
    for w in 1u8..=4 {
        for (ax, ay, bx, by) in [
            (0, 0, 0, 10),
            (63, 0, 63, 10),
            (0, 63, 10, 63),
            (63, 63, 50, 63),
        ] {
            let segs = build_z_corridor(
                ax,
                ay,
                0,
                bx,
                by,
                0,
                w,
                RectKind::CorridorFloor,
                CorridorAxis::Horizontal,
                0,
                64,
                64,
            );
            for seg in segs {
                assert!(seg.x0 <= seg.x1, "inverted x: {seg:?}");
                assert!(seg.y0 <= seg.y1, "inverted y: {seg:?}");
            }
        }
    }

    // Full synthesis succeeds without panic/underflow and produces strictly ordered rects.
    let dungeon = synthesize(&manifest, 11, &CycleEchoSummary::default())?;
    for rect in dungeon.narrow_passage_rects() {
        assert!(
            rect.0 <= rect.2 && rect.1 <= rect.3,
            "inverted rect {rect:?}"
        );
    }
    for opening in dungeon.resolved_openings() {
        if let Some((x0, y0, x1, y1)) = opening.corridor_rect {
            assert!(
                x0 <= x1 && y0 <= y1,
                "inverted opening rect {:?}",
                opening.corridor_rect
            );
        }
    }
    Ok(())
}

#[test]
fn clashes_existing_elevation_detects_four_adjacent_cliff() {
    let raised_space = CarvedRect {
        x0: 20,
        y0: 20,
        x1: 30,
        y1: 30,
        kind: RectKind::AnchorFloor,
        axis: RampAxis::Flat,
        ramp_start: 20,
        ramp_end: 30,
        z0: 6,
        z1: 6,
        is_narrow: false,
    };
    // 4-adjacent on the east side (x0 = 31 == raised_space.x1 + 1), non-overlapping, z = 0.
    let adjacent_flat = CarvedRect {
        x0: 31,
        y0: 22,
        x1: 40,
        y1: 24,
        kind: RectKind::CorridorFloor,
        axis: RampAxis::Flat,
        ramp_start: 31,
        ramp_end: 40,
        z0: 0,
        z1: 0,
        is_narrow: false,
    };
    assert!(
        clashes_existing_elevation(&[adjacent_flat], &[raised_space]),
        "non-overlapping 4-adjacent seam with dz=6 must clash"
    );

    // 4-adjacent on the south side (y0 = 31 == raised_space.y1 + 1), z = 5 (dz = 1 <= MAX_STEP_HEIGHT).
    let adjacent_gentle = CarvedRect {
        x0: 22,
        y0: 31,
        x1: 24,
        y1: 40,
        kind: RectKind::CorridorFloor,
        axis: RampAxis::Flat,
        ramp_start: 31,
        ramp_end: 40,
        z0: 5,
        z1: 5,
        is_narrow: false,
    };
    assert!(
        !clashes_existing_elevation(&[adjacent_gentle], &[raised_space]),
        "4-adjacent seam with dz=1 must not clash"
    );

    // Two anchor spaces at z=0 and z=6 plus a 4-adjacent shortcut running past the raised space.
    let manifest = DungeonManifest::from_toml(
        r#"
floor_id = "adjacent_clash_test"
reset_mode = "cyclic_regeneration"
dimensions = [128, 128]

[spaces.monument_hall]
x = 16
y = 16
z = 0
width = 24
height = 24

[spaces.high_platform]
x = 56
y = 16
z = 6
width = 24
height = 24

[[openings]]
id = "gentle_ramp"
from = "monument_hall"
to = "high_platform"
kind = "tunnel"
material = "stone"
width = 3
state_pool = ["open"]

[corridors]
branching_density_permille = 800
min_width = 2
max_width = 4
narrow_width = 2
narrow_passage_ratio_permille = 300
shortcut_count = 6
trap_density_permille = 0
"#,
    )
    .expect("valid manifest");
    // Every seed must synthesize cleanly without failing bfs_walkable due to an adjacent branch/shortcut.
    for seed in 0..8 {
        if let Err(err) = synthesize(&manifest, seed, &CycleEchoSummary::default()) {
            panic!("seed {seed} should skip clashing adjacent shortcuts/branches, got: {err}");
        }
    }
}
