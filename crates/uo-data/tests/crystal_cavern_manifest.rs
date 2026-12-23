//! Integration tests for the declarative Crystal Cavern Floor 1 manifest (RFC-0040, #206).
//!
//! Validates `data/floors/floor1_crystal_cavern.toml` against the `uo-data` manifest parser,
//! canonical hashing, deterministic synthesis, BIM-lite clash detection (BFS, walk-Z, LOS),
//! and Nix-like hermetic `derivation_hash` reproducibility across seeds and cycle echoes.

use std::collections::BTreeSet;

use uo_data::dungeon::{
    CycleEchoSummary, DungeonManifest, MAX_NARROW_WIDTH, ResetMode, SYNTH_SCHEMA_VERSION,
    SynthesizedDungeon, TunnelState, synthesize,
};
use uo_data::{BlockPos, DataError, TerrainSource};

const CRYSTAL_CAVERN_TOML: &str = include_str!("../../../data/floors/floor1_crystal_cavern.toml");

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
    let manifest = DungeonManifest::from_toml(CRYSTAL_CAVERN_TOML)?;
    assert_eq!(manifest.floor_id, "crystal_cavern");
    assert_eq!(manifest.reset_mode, ResetMode::CyclicRegeneration);
    assert_eq!(manifest.dimensions, [512, 512]);

    // Central hub + 4 cardinal enclaves (RFC-0033 §3.3 / RFC-0040).
    let expected_spaces = [
        "monument_hall",
        "north_goblins",
        "east_bladewolves",
        "south_ghouls",
        "west_gnomes",
    ];
    assert_eq!(manifest.spaces.len(), expected_spaces.len());
    for name in expected_spaces {
        let space = manifest
            .spaces
            .get(name)
            .ok_or_else(|| format!("missing anchor space `{name}`"))?;
        assert!(space.stamp.is_some(), "space `{name}` should pin a stamp");
        assert!(
            space.owner_tag.is_some(),
            "space `{name}` should declare an owner_tag"
        );
        // Keep generous margin from map borders so perimeter walls never clip.
        assert!(space.x >= 16 && space.y >= 16);
        assert!(space.x + space.width <= 496 && space.y + space.height <= 496);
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

    // Portal slots cover all 5 zones, each candidate safely inside its space at floor Z.
    assert_eq!(manifest.portal_slots.len(), expected_spaces.len());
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

    // Corridor grammar matches issue #206 (widths 3..=5, narrow_width <= 2).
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
    assert_eq!(manifest.manifest_hash(), 0xae32_6e51_dd45_131d);
    Ok(())
}

#[test]
fn synthesizes_cleanly_across_seed_sweep_and_echo_variants()
-> Result<(), Box<dyn std::error::Error>> {
    let manifest = DungeonManifest::from_toml(CRYSTAL_CAVERN_TOML)?;
    let variants = echo_variants();

    for seed in 0u64..20 {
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
    let manifest = DungeonManifest::from_toml(CRYSTAL_CAVERN_TOML)?;
    let empty_echo = CycleEchoSummary::default();
    let mut south_echo = CycleEchoSummary::default();
    south_echo
        .space_mortality
        .insert("south_ghouls".into(), 250);
    let mut miasma_echo = CycleEchoSummary::default();
    miasma_echo
        .opening_states
        .insert("west_shortcut".into(), TunnelState::FloodedMiasma);

    assert_eq!(SYNTH_SCHEMA_VERSION, 2);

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
