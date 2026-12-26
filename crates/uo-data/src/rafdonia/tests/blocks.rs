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
        sample: 0x5279_231D_36F3_51B1,
        whole: 0xB5A0_8C70_C3E8_C09D,
        points: 0xF53B_05BA_FCBC_8191,
    },
    Pin {
        seed: 0,
        facet: FELUCCA,
        sample: 0x9D57_3C60_294F_2B05,
        whole: 0xA1E8_9B80_559C_09E7,
        points: 0xBB98_A04E_FC78_0BA7,
    },
    Pin {
        seed: 1,
        facet: FELUCCA,
        sample: 0x2F10_D41D_977E_9A84,
        whole: 0x24FD_7233_941C_3358,
        points: 0x2392_7A15_5D82_AE40,
    },
    Pin {
        seed: 42,
        facet: (ISLAND_SIDE, ISLAND_SIDE),
        sample: 0x7FCC_2C72_815A_C310,
        whole: 0xEEB6_97FF_D373_E122,
        points: 0xCF8D_7702_8FB0_233C,
    },
    Pin {
        seed: 0xDEAD_BEEF,
        facet: FELUCCA,
        sample: 0x58DA_62D9_D159_28C8,
        whole: 0x2300_02D5_777F_713B,
        points: 0x2B6E_0B75_D6D1_1AAE,
    },
    Pin {
        seed: u64::MAX,
        facet: FELUCCA,
        sample: 0x99B4_5B4D_D36D_2FC2,
        whole: 0x7342_AD8C_AF27_1C59,
        points: 0x8167_3ADF_7C8E_44EA,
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
            Zone::Sea | Zone::Canal => &[&palette::WATER],
            Zone::Shore => &[&palette::SAND],
            Zone::Miasma => &[&palette::ASH],
            Zone::Wild => &[&palette::DIRT, &palette::GRASS, &palette::FOREST],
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
                ]
                .iter()
                .any(|ids| ids.contains(&id))
            }),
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
