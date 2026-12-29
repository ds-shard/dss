//! Integration tests for the declarative Crystal Cavern Floor 1 manifest (RFC-0040, RFC-0045).
//!
//! Validates `data/places/crystal_cavern.toml` against the `uo-data` manifest parser,
//! canonical hashing, deterministic synthesis, BIM-lite clash detection (BFS, walk-Z, LOS),
//! Nix-like hermetic `derivation_hash` reproducibility across seeds and cycle echoes, and the
//! time it takes to cross the floor (RFC-0045 §1).

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;

use uo_data::dungeon::{
    CycleEchoSummary, DungeonManifest, MAX_NARROW_WIDTH, ResetMode, SYNTH_SCHEMA_VERSION,
    SpaceSpec, SynthesizedDungeon, TunnelState, synthesize,
};
use uo_data::places::{Body, FloorPlan, Place, Places};
use uo_data::{BlockPos, DataError, TerrainSource};
use uo_types::TileRect;

fn crystal_cavern_manifest() -> Result<DungeonManifest, Box<dyn std::error::Error>> {
    let places = Places::embedded()?;
    let Some(Body::Floor(floor)) = places.get("crystal_cavern").map(Place::body) else {
        return Err("crystal_cavern is missing from data/places".into());
    };
    let FloorPlan::Rock(manifest) = &floor.plan else {
        return Err("crystal_cavern is not a rock floor".into());
    };
    Ok(manifest.clone())
}

/// The floor's side in tiles (RFC-0045 §1).
const FLOOR_SIDE: u16 = 2048;
/// A player's running pace on foot, in milliseconds a tile.
const RUN_MS_PER_TILE: u32 = 200;
/// The owner's rule: 5 to 10 minutes from end to end (RFC-0045 §1).
const CROSSING_MS: std::ops::RangeInclusive<u32> = 300_000..=600_000;
/// How near a player wakes a creature: `uo-world`'s `WAKE_RANGE`.
const WAKE_RANGE: u16 = 24;

const LANDINGS: [&str; 4] = ["nw_landing", "ne_landing", "sw_landing", "se_landing"];
const GREAT_NESTS: [&str; 4] = [
    "north_goblins",
    "east_bladewolves",
    "south_ghouls",
    "west_gnomes",
];
const SPECIES_TAGS: [&str; 4] = [
    "goblin_pack",
    "bladewolf_pack",
    "ghoul_brood",
    "gnome_conclave",
];

/// Pure integer 64-bit FNV-1a checksum over rendered land & static blocks.
fn fnv1a_blocks(dungeon: &SynthesizedDungeon, blocks: &[BlockPos]) -> Result<u64, DataError> {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let prime: u64 = 0x0000_0100_0000_01b3;
    let mix = |hash: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *hash ^= u64::from(b);
            *hash = hash.wrapping_mul(prime);
        }
    };

    for &pos in blocks {
        let land = dungeon.land_block(pos)?;
        for cell in land.cells {
            mix(&mut h, &cell.id.to_le_bytes());
            mix(&mut h, &[cell.z as u8]);
        }
        let statics = dungeon.static_block(pos)?;
        mix(&mut h, &(statics.len() as u64).to_le_bytes());
        for tile in statics {
            mix(&mut h, &tile.id.to_le_bytes());
            mix(&mut h, &[tile.x, tile.y, tile.z as u8]);
            mix(&mut h, &tile.hue.to_le_bytes());
        }
    }
    Ok(h)
}

fn all_blocks(dungeon: &SynthesizedDungeon) -> Vec<BlockPos> {
    let (w, h) = dungeon.dimensions();
    let bw = w / 8;
    let bh = h / 8;
    let mut blocks = Vec::with_capacity(usize::from(bw) * usize::from(bh));
    for bx in 0..bw {
        for by in 0..bh {
            blocks.push(BlockPos::new(bx, by));
        }
    }
    blocks
}

fn echo_variants() -> Vec<(&'static str, CycleEchoSummary)> {
    let empty = CycleEchoSummary::default();

    let mut heavy_south_mortality = CycleEchoSummary::default();
    heavy_south_mortality
        .space_mortality
        .insert("south_ghouls".into(), 250);

    let mut east_hotspot = CycleEchoSummary::default();
    east_hotspot
        .space_mortality
        .insert("east_bladewolves".into(), 400);
    east_hotspot
        .opening_states
        .insert("west_shortcut".into(), TunnelState::FloodedMiasma);

    let mut west_shortcut_collapsed = CycleEchoSummary::default();
    west_shortcut_collapsed
        .opening_states
        .insert("west_shortcut".into(), TunnelState::Collapsed);

    let mut north_and_south_miasma = CycleEchoSummary::default();
    north_and_south_miasma
        .space_mortality
        .insert("north_goblins".into(), 80);
    north_and_south_miasma
        .space_mortality
        .insert("south_ghouls".into(), 120);
    north_and_south_miasma
        .opening_states
        .insert("north_gallery".into(), TunnelState::FloodedMiasma);
    north_and_south_miasma
        .opening_states
        .insert("south_crypt_door".into(), TunnelState::FloodedMiasma);

    vec![
        ("empty", empty),
        ("heavy_south_mortality", heavy_south_mortality),
        ("east_hotspot", east_hotspot),
        ("west_shortcut_collapsed", west_shortcut_collapsed),
        ("north_and_south_miasma", north_and_south_miasma),
    ]
}

#[test]
fn parses_crystal_cavern_manifest_and_validates_bim_structure()
-> Result<(), Box<dyn std::error::Error>> {
    let manifest = crystal_cavern_manifest()?;
    assert_eq!(manifest.floor_id, "crystal_cavern");
    assert_eq!(manifest.reset_mode, ResetMode::CyclicRegeneration);
    assert_eq!(manifest.dimensions, [FLOOR_SIDE, FLOOR_SIDE]);

    // One cavern of 25 chambers: the hub, the great nests, and the rest (RFC-0045 §1).
    assert_eq!(manifest.spaces.len(), 25);
    for name in ["monument_hall"].into_iter().chain(GREAT_NESTS) {
        let space = manifest
            .spaces
            .get(name)
            .ok_or_else(|| format!("missing anchor space `{name}`"))?;
        assert!(
            space.owner_tag.is_some(),
            "space `{name}` should declare an owner_tag"
        );
    }
    for (name, space) in &manifest.spaces {
        assert!(space.stamp.is_some(), "space `{name}` should pin a stamp");
        // Keep generous margin from map borders so perimeter walls never clip.
        assert!(space.x >= 16 && space.y >= 16);
        assert!(space.x + space.width <= FLOOR_SIDE - 16);
        assert!(space.y + space.height <= FLOOR_SIDE - 16);
    }

    // Each species nests in four chambers (RFC-0045 §3).
    for species in SPECIES_TAGS {
        let nests = manifest
            .spaces
            .values()
            .filter(|space| space.owner_tag.as_deref() == Some(species))
            .count();
        assert_eq!(nests, 4, "nests of `{species}`");
    }

    // Anchor spaces must not overlap each other.
    let space_list: Vec<_> = manifest.spaces.iter().collect();
    for (i, (na, sa)) in space_list.iter().enumerate() {
        for (nb, sb) in space_list.iter().skip(i + 1) {
            let disjoint = sa.x + sa.width <= sb.x
                || sb.x + sb.width <= sa.x
                || sa.y + sa.height <= sb.y
                || sb.y + sb.height <= sa.y;
            assert!(disjoint, "anchor spaces `{na}` and `{nb}` overlap");
        }
    }

    // Required switchable west_shortcut opening (open, collapsed, flooded_miasma; NarrowPassage).
    let west = manifest
        .openings
        .iter()
        .find(|o| o.id == "west_shortcut")
        .ok_or("missing `west_shortcut` opening")?;
    assert!(west.is_narrow_passage());
    assert_eq!(west.width, 2);
    assert!(west.state_pool.contains(&TunnelState::Open));
    assert!(west.state_pool.contains(&TunnelState::Collapsed));
    assert!(west.state_pool.contains(&TunnelState::FloodedMiasma));

    // Must cover NarrowPassage (width <= 2), standard openings (width >= 3), and multiple materials.
    let has_narrow = manifest.openings.iter().any(|o| o.is_narrow_passage());
    let has_wide = manifest.openings.iter().any(|o| !o.is_narrow_passage());
    let materials: BTreeSet<&str> = manifest
        .openings
        .iter()
        .map(|o| o.material.as_str())
        .collect();
    assert!(has_narrow);
    assert!(has_wide);
    assert!(materials.contains("stone"));
    assert!(materials.contains("iron"));
    assert!(materials.contains("wood"));

    // Portal slots cover the landings, the hub and the great nests, each candidate safely
    // inside its space at floor Z.
    let zones: BTreeSet<&str> = manifest
        .portal_slots
        .iter()
        .map(|slot| slot.zone.as_str())
        .collect();
    let expected_zones: BTreeSet<&str> = LANDINGS
        .into_iter()
        .chain(["monument_hall"])
        .chain(GREAT_NESTS)
        .collect();
    assert_eq!(zones, expected_zones);
    assert_eq!(manifest.portal_slots.len(), expected_zones.len());
    for slot in &manifest.portal_slots {
        let space = &manifest.spaces[&slot.zone];
        let pts = slot
            .candidate_points()
            .ok_or_else(|| format!("invalid portal points in zone `{}`", slot.zone))?;
        assert!(!pts.is_empty());
        for pt in pts {
            assert!(
                pt.x > space.x
                    && pt.x < space.x + space.width - 1
                    && pt.y > space.y
                    && pt.y < space.y + space.height - 1,
                "portal {pt:?} outside interior of `{}`",
                slot.zone
            );
            assert_eq!(pt.z, space.z);
        }
    }

    // Nobody lands within waking range of a nest (RFC-0045 §3).
    for slot in &manifest.portal_slots {
        if !LANDINGS.contains(&slot.zone.as_str()) {
            continue;
        }
        let points = slot.candidate_points().ok_or("invalid landing points")?;
        for (name, nest) in &manifest.spaces {
            let tag = nest.owner_tag.as_deref();
            if !tag.is_some_and(|tag| SPECIES_TAGS.contains(&tag)) {
                continue;
            }
            for pt in &points {
                let dx = nest.x.saturating_sub(pt.x);
                let dx = dx.max(pt.x.saturating_sub(nest.x + nest.width - 1));
                let dy = nest.y.saturating_sub(pt.y);
                let dy = dy.max(pt.y.saturating_sub(nest.y + nest.height - 1));
                assert!(
                    dx.max(dy) > WAKE_RANGE,
                    "landing {pt:?} wakes the nest `{name}`"
                );
            }
        }
    }

    // Corridor grammar matches RFC-0040 (widths 3..=5, narrow_width <= 2).
    assert_eq!(manifest.corridors.min_width, 3);
    assert_eq!(manifest.corridors.max_width, 5);
    assert!(manifest.corridors.narrow_width >= 1);
    assert!(manifest.corridors.narrow_width <= MAX_NARROW_WIDTH);

    // Canonical manifest_hash is order-independent across opening, pool, slot, and candidate order.
    let mut reordered = manifest.clone();
    reordered.openings.reverse();
    for opening in &mut reordered.openings {
        opening.state_pool.reverse();
    }
    reordered.portal_slots.reverse();
    for slot in &mut reordered.portal_slots {
        slot.candidates.reverse();
    }
    assert_eq!(manifest.manifest_hash(), reordered.manifest_hash());

    // Pin the canonical manifest hash; update intentionally when the TOML changes.
    assert_eq!(manifest.manifest_hash(), 0x63c8_5539_0902_1a27);
    Ok(())
}

// Twenty seeds under every echo, in four tests so they run side by side.

#[test]
fn synthesizes_cleanly_with_seeds_0_to_4() -> Result<(), Box<dyn std::error::Error>> {
    synthesizes_cleanly(0..5)
}

#[test]
fn synthesizes_cleanly_with_seeds_5_to_9() -> Result<(), Box<dyn std::error::Error>> {
    synthesizes_cleanly(5..10)
}

#[test]
fn synthesizes_cleanly_with_seeds_10_to_14() -> Result<(), Box<dyn std::error::Error>> {
    synthesizes_cleanly(10..15)
}

#[test]
fn synthesizes_cleanly_with_seeds_15_to_19() -> Result<(), Box<dyn std::error::Error>> {
    synthesizes_cleanly(15..20)
}

fn area(chamber: &SpaceSpec) -> TileRect {
    let SpaceSpec {
        x,
        y,
        width,
        height,
        ..
    } = *chamber;
    TileRect::new(x, y, x + width - 1, y + height - 1)
}

/// Whoever stands anywhere on the floor stands in a chamber or a tunnel that has a name.
#[test]
fn the_chambers_and_the_corridors_are_the_whole_floor() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = crystal_cavern_manifest()?;
    let dungeon = synthesize(&manifest, 3, &CycleEchoSummary::default())?;
    let mut named = vec![false; usize::from(FLOOR_SIDE) * usize::from(FLOOR_SIDE)];
    let chambers = manifest.spaces.values().map(area);
    for piece in chambers.chain(dungeon.corridors().flat_map(|it| it.floor)) {
        for y in piece.min_y..=piece.max_y {
            let row = usize::from(y) * usize::from(FLOOR_SIDE);
            named[row + usize::from(piece.min_x)..=row + usize::from(piece.max_x)].fill(true);
        }
    }
    // Nobody stands where a tunnel fell in, though its floor is there.
    for (x, y, _) in dungeon.falls().into_iter().flat_map(|fall| fall.tiles) {
        named[usize::from(y) * usize::from(FLOOR_SIDE) + usize::from(x)] = false;
    }
    let open = open_tiles(&dungeon)?;
    let nameless = open
        .iter()
        .zip(&named)
        .filter(|(open, named)| **open && !**named);
    assert_eq!(nameless.count(), 0);
    let names: BTreeSet<String> = dungeon.corridors().map(|it| it.name).collect();
    assert_eq!(names.len(), dungeon.corridors().count(), "each its own");
    assert!(names.len() > manifest.openings.len());
    Ok(())
}

fn synthesizes_cleanly(seeds: Range<u64>) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = crystal_cavern_manifest()?;
    let variants = echo_variants();

    for seed in seeds {
        for (label, echo) in &variants {
            let dungeon = synthesize(&manifest, seed, echo)
                .map_err(|err| format!("synthesis failed for seed={seed}, echo={label}: {err}"))?;

            assert_eq!(dungeon.manifest_hash(), manifest.manifest_hash());
            assert_eq!(dungeon.cycle_seed(), seed);
            assert_eq!(dungeon.spaces(), &manifest.spaces);

            // Active portals must exist for every zone and match a declared candidate.
            assert_eq!(dungeon.active_portals().len(), manifest.portal_slots.len());
            for slot in &manifest.portal_slots {
                let chosen = dungeon.active_portals()[&slot.zone];
                let candidates = slot
                    .candidate_points()
                    .ok_or_else(|| format!("invalid portal slot `{}`", slot.zone))?;
                assert!(
                    candidates.contains(&chosen),
                    "chosen portal {chosen:?} not in slot `{}`",
                    slot.zone
                );
            }

            // Resolved openings preserve NarrowPassage flags and honor explicit echo overrides.
            assert_eq!(dungeon.resolved_openings().len(), manifest.openings.len());
            for opening in dungeon.resolved_openings() {
                assert_eq!(opening.is_narrow_passage, opening.width <= MAX_NARROW_WIDTH);
                if let Some(&forced) = echo.opening_states.get(&opening.id) {
                    assert_eq!(
                        opening.state, forced,
                        "echo override not honored for `{}` on seed={seed}, echo={label}",
                        opening.id
                    );
                }
            }

            // Each opening's corridor leads from one of its chambers to the other.
            for (opening, corridor) in dungeon.resolved_openings().iter().zip(dungeon.corridors()) {
                assert_eq!(opening.id, corridor.name);
                for end in [&opening.from, &opening.to] {
                    let chamber = area(&manifest.spaces[end]);
                    assert!(
                        corridor.floor.iter().any(|&piece| chamber.touches(piece)),
                        "`{}` does not reach `{end}` on seed={seed}, echo={label}",
                        opening.id
                    );
                }
            }

            // NarrowPassage rects are strictly ordered and satisfy width <= MAX_NARROW_WIDTH.
            let narrow_rects = dungeon.narrow_passage_rects();
            assert!(!narrow_rects.is_empty());
            for (x0, y0, x1, y1) in narrow_rects {
                assert!(x0 <= x1 && y0 <= y1);
                let minor = (x1 - x0 + 1).min(y1 - y0 + 1);
                assert!(minor <= u16::from(MAX_NARROW_WIDTH));
            }
        }
    }
    Ok(())
}

#[test]
fn hermetic_reproducibility_and_derivation_hash_invariants()
-> Result<(), Box<dyn std::error::Error>> {
    let manifest = crystal_cavern_manifest()?;
    let empty_echo = CycleEchoSummary::default();
    let mut south_echo = CycleEchoSummary::default();
    south_echo
        .space_mortality
        .insert("south_ghouls".into(), 250);
    let mut miasma_echo = CycleEchoSummary::default();
    miasma_echo
        .opening_states
        .insert("west_shortcut".into(), TunnelState::FloodedMiasma);

    assert_eq!(SYNTH_SCHEMA_VERSION, 6);

    let d1 = synthesize(&manifest, 42, &empty_echo)?;
    let d2 = synthesize(&manifest, 42, &empty_echo)?;
    let d_seed = synthesize(&manifest, 43, &empty_echo)?;
    let d_mortality = synthesize(&manifest, 42, &south_echo)?;
    let d_override = synthesize(&manifest, 42, &miasma_echo)?;

    // Identical inputs -> identical derivation_hash, metadata, and blocks regardless of query order.
    assert_eq!(d1.derivation_hash(), d2.derivation_hash());
    assert_eq!(d1.resolved_openings(), d2.resolved_openings());
    assert_eq!(d1.narrow_passage_rects(), d2.narrow_passage_rects());
    assert_eq!(d1.active_portals(), d2.active_portals());

    let blocks = all_blocks(&d1);
    let sample: Vec<BlockPos> = blocks.iter().copied().step_by(7).collect();
    let forward: Vec<u64> = sample
        .iter()
        .map(|&p| fnv1a_blocks(&d1, &[p]))
        .collect::<Result<_, _>>()?;
    let mut reversed: Vec<u64> = sample
        .iter()
        .rev()
        .map(|&p| fnv1a_blocks(&d2, &[p]))
        .collect::<Result<_, _>>()?;
    reversed.reverse();
    assert_eq!(forward, reversed);

    // Full-floor bit-identical checksum on same inputs; distinct on different seed or echo.
    let h1 = fnv1a_blocks(&d1, &blocks)?;
    let h2 = fnv1a_blocks(&d2, &blocks)?;
    let h_seed = fnv1a_blocks(&d_seed, &blocks)?;
    let h_mortality = fnv1a_blocks(&d_mortality, &blocks)?;
    let h_override = fnv1a_blocks(&d_override, &blocks)?;

    assert_eq!(h1, h2);
    assert_ne!(d1.derivation_hash(), d_seed.derivation_hash());
    assert_ne!(d1.derivation_hash(), d_mortality.derivation_hash());
    assert_ne!(d1.derivation_hash(), d_override.derivation_hash());
    assert_ne!(h1, h_seed);
    assert_ne!(h1, h_mortality);
    assert_ne!(h1, h_override);

    // Anchor space centers stay at exact declared floor Z across all variations.
    for space in manifest.spaces.values() {
        let cx = space.x + space.width / 2;
        let cy = space.y + space.height / 2;
        let bp = BlockPos::of_tile(cx, cy);
        let cell_idx = usize::from(cy % 8) * 8 + usize::from(cx % 8);
        for d in [&d1, &d_seed, &d_mortality, &d_override] {
            let block = d.land_block(bp)?;
            assert_eq!(block.cells[cell_idx].z, space.z);
        }
    }

    Ok(())
}

/// Tiles a mobile can surely stand on: carved floor with nothing on it that did not fall in, row
/// by row.
fn open_tiles(dungeon: &SynthesizedDungeon) -> Result<Vec<bool>, DataError> {
    const VOID_LAND: u16 = 0x0002;
    const WATER: std::ops::RangeInclusive<u16> = 0x00A8..=0x00AB;
    let side = usize::from(FLOOR_SIDE);
    let mut open = vec![false; side * side];
    for pos in all_blocks(dungeon) {
        let (ox, oy) = pos.origin();
        let at = |x: usize, y: usize| (usize::from(oy) + y) * side + usize::from(ox) + x;
        for (i, cell) in dungeon.land_block(pos)?.cells.iter().enumerate() {
            open[at(i % 8, i / 8)] = cell.id != VOID_LAND && !WATER.contains(&cell.id);
        }
        for tile in dungeon.static_block(pos)? {
            open[at(usize::from(tile.x), usize::from(tile.y))] = false;
        }
    }
    for (x, y, _) in dungeon.falls().into_iter().flat_map(|fall| fall.tiles) {
        open[usize::from(y) * side + usize::from(x)] = false;
    }
    Ok(open)
}

/// Fewest steps from one open tile to another: 8 directions, no cutting corners.
fn steps_between(open: &[bool], from: (u16, u16), to: (u16, u16)) -> Option<u32> {
    let side = usize::from(FLOOR_SIDE);
    let at = |(x, y): (u16, u16)| usize::from(y) * side + usize::from(x);
    let mut steps = vec![u32::MAX; open.len()];
    let mut queue = VecDeque::from([at(from)]);
    steps[at(from)] = 0;
    while let Some(here) = queue.pop_front() {
        if here == at(to) {
            return Some(steps[here]);
        }
        // The floor's edge is always wall, so a neighbour never leaves the grid.
        let (west, east, north, south) = (here - 1, here + 1, here - side, here + side);
        for (next, beside) in [
            (west, [west, west]),
            (east, [east, east]),
            (north, [north, north]),
            (south, [south, south]),
            (north - 1, [north, west]),
            (north + 1, [north, east]),
            (south - 1, [south, west]),
            (south + 1, [south, east]),
        ] {
            if open[next] && beside.iter().all(|&b| open[b]) && steps[next] == u32::MAX {
                steps[next] = steps[here] + 1;
                queue.push_back(next);
            }
        }
    }
    None
}

#[test]
fn crossing_the_cavern_takes_five_to_ten_minutes() -> Result<(), Box<dyn std::error::Error>> {
    // Nothing in the way: one tile a step, in a straight line or a diagonal.
    let straight = u32::from(FLOOR_SIDE) * RUN_MS_PER_TILE;
    assert!(CROSSING_MS.contains(&straight), "{straight} ms");

    // Through the tunnels, from the west wall of the westmost chamber to the east wall of the
    // eastmost one, whatever the cycle made of them.
    let manifest = crystal_cavern_manifest()?;
    let west = &manifest.spaces["west_gnomes"];
    let east = &manifest.spaces["east_bladewolves"];
    for seed in 0u64..4 {
        let dungeon = synthesize(&manifest, seed, &CycleEchoSummary::default())?;
        let open = open_tiles(&dungeon)?;
        let is_open =
            |&(x, y): &(u16, u16)| open[usize::from(y) * usize::from(FLOOR_SIDE) + usize::from(x)];
        let along = |chamber: &SpaceSpec| {
            let y = chamber.y + chamber.height / 2;
            (chamber.x..chamber.x + chamber.width).map(move |x| (x, y))
        };
        let from = along(west).find(is_open).ok_or("rock from wall to wall")?;
        let to = along(east)
            .rev()
            .find(is_open)
            .ok_or("rock from wall to wall")?;
        let steps = steps_between(&open, from, to).ok_or("no way across")?;
        let took = steps * RUN_MS_PER_TILE;
        assert!(CROSSING_MS.contains(&took), "seed {seed}: {took} ms");
    }
    Ok(())
}
