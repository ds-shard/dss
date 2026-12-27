//! Whole blocks: what they hold is pinned from the generator that worked tile by tile
//! (issue #178), and how long they take can be measured.

use std::hint::black_box;
use std::time::{Duration, Instant};

use super::*;

/// What one seed's island was before blocks were generated whole. A deliberate change of the
/// generator changes these together with [`GOLDEN`].
struct Pin {
    seed: u64,
    facet: (u16, u16),
    /// Every 31st block of the island.
    sample: u64,
    /// Every block of the island.
    whole: u64,
    /// [`RafdoniaTerrain::zone`] and [`RafdoniaTerrain::miasma`] on every 23rd tile.
    points: u64,
}

const FELUCCA: (u16, u16) = (7168, 4096);

const PINS: [Pin; 6] = [
    Pin {
        seed: SEED,
        facet: FELUCCA,
        sample: 0x5666_F58C_C927_4869,
        whole: 0xF03B_A930_03C3_5A88,
        points: 0xB62C_C2E6_CF9A_C691,
    },
    Pin {
        seed: 0,
        facet: FELUCCA,
        sample: 0x4F94_A77B_26B9_B2B2,
        whole: 0x5427_666D_9194_EFAD,
        points: 0xFD60_32AA_FB4A_C2A7,
    },
    Pin {
        seed: 1,
        facet: FELUCCA,
        sample: 0x8EB1_27D1_5890_85AE,
        whole: 0x501F_C874_52F6_EAFF,
        points: 0xC318_8791_BA1D_2840,
    },
    Pin {
        seed: 42,
        facet: (ISLAND_SIDE, ISLAND_SIDE),
        sample: 0x91A8_9B02_84F4_B682,
        whole: 0x7745_03B9_A0A4_B4FA,
        points: 0x9943_78BC_7E72_473C,
    },
    Pin {
        seed: 0xDEAD_BEEF,
        facet: FELUCCA,
        sample: 0xB56F_DBEF_2E7F_AAF4,
        whole: 0x6862_ACD4_7A99_247B,
        points: 0xA2DB_88FE_CBF6_7DAE,
    },
    Pin {
        seed: u64::MAX,
        facet: FELUCCA,
        sample: 0x5E07_7A5A_5573_0215,
        whole: 0x6779_98D7_0C23_A6FE,
        points: 0xECA5_B5FB_052F_ECEA,
    },
];

fn digest(terrain: &RafdoniaTerrain, step: usize) -> Result<u64, DataError> {
    let mut acc = 0xCBF2_9CE4_8422_2325u64;
    for pos in island_blocks(terrain).step_by(step) {
        let land = terrain.land_block(pos)?;
        acc = fnv(acc, u64::from(land.header));
        for cell in land.cells {
            acc = fnv(acc, u64::from(cell.id) << 8 | u64::from(cell.z as u8));
        }
        let statics = terrain.static_block(pos)?;
        acc = fnv(acc, statics.len() as u64);
        for tile in statics {
            let place = u64::from(tile.x) << 16 | u64::from(tile.y) << 8 | u64::from(tile.z as u8);
            acc = fnv(
                acc,
                u64::from(tile.hue) << 40 | u64::from(tile.id) << 24 | place,
            );
        }
    }
    Ok(acc)
}

fn point_digest(terrain: &RafdoniaTerrain) -> u64 {
    let (ox, oy) = terrain.origin();
    let mut acc = 0xCBF2_9CE4_8422_2325u64;
    for x in (0..ISLAND_SIDE).step_by(23) {
        for y in (0..ISLAND_SIDE).step_by(23) {
            let zone = match terrain.zone(ox + x, oy + y) {
                Zone::Sea => 0,
                Zone::Shore => 1,
                Zone::Miasma => 2,
                Zone::Wild => 3,
                Zone::Wall => 4,
                Zone::Canal => 5,
                Zone::Bridge => 6,
                Zone::River => 7,
                Zone::District(id) => 10 + u64::from(id),
            };
            acc = fnv(acc, zone << 8 | u64::from(terrain.miasma(ox + x, oy + y)));
        }
    }
    acc
}

/// Runs `check` on every pin, one thread each.
fn for_every_pin(
    check: impl Fn(&Pin, &RafdoniaTerrain) -> Result<(), DataError> + Sync,
) -> Result<(), DataError> {
    std::thread::scope(|scope| {
        let check = &check;
        let runs: Vec<_> = PINS
            .iter()
            .map(|pin| {
                scope.spawn(move || {
                    let (width, height) = pin.facet;
                    check(pin, &RafdoniaTerrain::new(pin.seed, width, height)?)
                })
            })
            .collect();
        runs.into_iter().try_for_each(|run| match run.join() {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        })
    })
}

#[test]
fn sampled_blocks_are_bit_identical_to_the_tile_by_tile_generator() -> Result<(), DataError> {
    for_every_pin(|pin, terrain| {
        assert_eq!(digest(terrain, 31)?, pin.sample, "seed {:#x}", pin.seed);
        assert_eq!(point_digest(terrain), pin.points, "seed {:#x}", pin.seed);
        Ok(())
    })
}

/// `cargo test -p uo-data --release every_block_of_six -- --ignored` (seconds in release).
#[test]
#[ignore = "generates six whole islands; run it in release after touching the generator"]
fn every_block_of_six_islands_is_bit_identical() -> Result<(), DataError> {
    for_every_pin(|pin, terrain| {
        assert_eq!(digest(terrain, 1)?, pin.whole, "seed {:#x}", pin.seed);
        Ok(())
    })
}

/// Blocks are generated whole and [`RafdoniaTerrain::zone`] answers for one tile: the two
/// must agree on every tile.
pub(super) fn assert_block_matches_its_zones(
    terrain: &RafdoniaTerrain,
    pos: BlockPos,
) -> Result<(), DataError> {
    let (ox, oy) = pos.origin();
    let (w, n, e, s) = terrain.plaza_bounds();
    let mut statics = terrain.static_block(pos)?.into_iter().peekable();
    for (index, cell) in (0u16..).zip(terrain.land_block(pos)?.cells) {
        let (x, y) = (ox + index % 8, oy + index / 8);
        let (lx, ly) = terrain.local(x, y);
        let plaza = (w..=e).contains(&x) && (n..=s).contains(&y);
        let ground: &[&[u16; 4]] = match terrain.base_zone(lx, ly) {
            Zone::Sea | Zone::Canal | Zone::River => &[&palette::WATER],
            Zone::Shore => &[&palette::SAND],
            // Roads go through the grey, and their fords are sand.
            Zone::Miasma => &[&palette::ASH, &palette::DIRT, &palette::SAND],
            Zone::Wild => &[
                &palette::DIRT,
                &palette::GRASS,
                &palette::FOREST,
                &palette::SAND,
            ],
            Zone::District(_) if plaza => &[&palette::FLAGSTONE, &palette::GRASS],
            Zone::District(_) if terrain.zone(x, y) != Zone::Bridge => &[
                &palette::COBBLES,
                &palette::FLAGSTONE,
                &palette::DIRT,
                &palette::GRASS,
                &palette::WATER,
            ],
            Zone::District(_) | Zone::Wall | Zone::Bridge => &[&palette::COBBLES],
        };
        assert!(
            ground.iter().any(|ids| ids.contains(&cell.id)),
            "({x}, {y}): {cell:?}"
        );
        let place = ((index % 8) as u8, (index / 8) as u8);
        if let Zone::District(_) = terrain.zone(x, y) {
            // What the city stands there is its own tests' to check.
            while statics.next_if(|item| (item.x, item.y) == place).is_some() {}
            continue;
        }
        let item = statics.next_if(|item| (item.x, item.y) == place);
        let id = item.map(|item| item.id);
        let fits = match terrain.zone(x, y) {
            Zone::Bridge => id.is_some_and(|id| palette::DECK.contains(&id)),
            Zone::Wall => id.is_some_and(|id| palette::WALL.contains(&id)),
            Zone::Wild => id.is_none_or(|id| {
                [
                    palette::BOULDERS,
                    palette::HERBS,
                    palette::TREES,
                    palette::RUINS,
                    palette::PALMS,
                    palette::RUSHES,
                ]
                .iter()
                .any(|ids| ids.contains(&id))
            }),
            // The reefs.
            Zone::Sea => id.is_none_or(|id| palette::BOULDERS.contains(&id)),
            _ => id.is_none(),
        };
        assert!(fits, "({x}, {y}) {:?}: {item:?}", terrain.zone(x, y));
    }
    assert_eq!(statics.next(), None, "{pos:?}: out of order");
    Ok(())
}

#[test]
fn every_tile_of_a_block_is_what_its_zone_says() -> Result<(), DataError> {
    let terrain = rafdonia(3)?;
    island_blocks(&terrain)
        .step_by(41)
        .try_for_each(|pos| assert_block_matches_its_zones(&terrain, pos))
}

/// Time per block, the best of nine rounds over one block in seven:
/// `cargo test -p uo-data --release block_times -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn block_times() -> Result<(), DataError> {
    let terrain = rafdonia(SEED)?;
    let (city, ring): (Vec<BlockPos>, Vec<BlockPos>) =
        island_blocks(&terrain).step_by(7).partition(|pos| {
            let (x, y) = pos.origin();
            let (lx, ly) = terrain.local(x, y);
            in_core(lx, ly)
        });
    println!("ns per block      land   statics");
    for (name, blocks) in [("city", &city), ("outside the city", &ring)] {
        let mut best = [Duration::MAX; 2];
        for _ in 0..9 {
            let start = Instant::now();
            for &pos in blocks {
                black_box(terrain.land_block(pos)?);
            }
            best[0] = best[0].min(start.elapsed());
            let start = Instant::now();
            for &pos in blocks {
                black_box(terrain.static_block(pos)?);
            }
            best[1] = best[1].min(start.elapsed());
        }
        let per_block = best.map(|time| time.as_nanos() / blocks.len() as u128);
        println!("{name:<16} {:>5}   {:>7}", per_block[0], per_block[1]);
    }
    Ok(())
}
