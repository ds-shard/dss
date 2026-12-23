//! The walled core: thirteen districts on islands cut by rivers and canals, after the
//! silhouette of Recife (a flat city of rivers, canals and bridges).
//!
//! Districts are the Voronoi cells of thirteen seeds laid out by hand (with a small seeded
//! jitter) in a domain-warped plane, so their borders meander. Every border is water: a
//! narrow canal between districts of the same bank, a wide river between banks. A moat
//! runs inside the wall all round. Bridges are planned once, when the generator is built
//! (see [`super::RafdoniaTerrain::new`]), so every tile query stays a pure function.

use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS};
use crate::procgen::{FractalConfig, FractalTerrain, hash};

use super::Zone;

/// Side of the walled core, in tiles.
pub(super) const SIDE: i32 = 1200;
/// Thickness of the city wall on the outer edge of the core.
pub(super) const WALL_THICKNESS: i32 = 2;
/// Width of the moat inside the wall.
const MOAT_WIDTH: i32 = 12;
/// Districts start this far inside the core edge.
const INNER: i32 = WALL_THICKNESS + MOAT_WIDTH;
/// Half width of a canal between two districts of the same bank.
const CANAL_HALF: i64 = 2;
/// Half width of a river between two banks.
const RIVER_HALF: i64 = 6;
/// Largest displacement of the domain warp that makes borders meander.
const WARP: i64 = 40;
/// Largest seeded displacement of a district seed from its place in [`LAYOUT`].
const JITTER: i64 = 24;
/// A bridge joins two districts only when no third seed comes this much closer to the
/// middle of the two seeds than they are (so the two share a long stretch of water there).
const GABRIEL_MARGIN: i64 = 40;
/// Districts whose seeds are farther apart than this get no bridge of their own.
const MAX_BRIDGE_REACH: i64 = 480;

const SALT_JITTER: u64 = 0x510E_527F_ADE6_82D1;
const SALT_WARP_X: u64 = 0x9B05_688C_2B3E_6C1F;
const SALT_WARP_Y: u64 = 0x1F83_D9AB_FB41_BD6B;

/// Banks of the city: borders between banks are rivers, borders inside a bank canals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bank {
    /// The island between the rivers (Santo Antônio, São José).
    Island,
    /// The old harbour island to the east (Recife Antigo).
    Harbour,
    /// North and west of the main river (Boa Vista, the upstream districts).
    North,
    /// East of the northern river (towards Olinda).
    East,
    /// South of the main river.
    South,
}

/// Seed of each district in core coordinates, with its bank. District `n` is entry `n - 1`;
/// district 1 holds the Dimensional Plaza.
const LAYOUT: [(i32, i32, Bank); super::DISTRICT_COUNT] = [
    (600, 600, Bank::Island),
    (800, 760, Bank::Island),
    (1010, 560, Bank::Harbour),
    (560, 350, Bank::North),
    (320, 240, Bank::North),
    (190, 560, Bank::North),
    (390, 570, Bank::North),
    (860, 200, Bank::East),
    (1060, 280, Bank::East),
    (330, 870, Bank::South),
    (580, 1030, Bank::South),
    (870, 1030, Bank::South),
    (1060, 830, Bank::South),
];

/// The district layout of one seed.
#[derive(Debug, Clone)]
pub(super) struct Core {
    /// Seed of each district, core coordinates.
    seeds: [(i32, i32); super::DISTRICT_COUNT],
    /// `2 * |a - b| * half_width(a, b)`: a point is water when its squared distance to
    /// the second seed exceeds that to the nearest by less than this.
    water: [[i64; super::DISTRICT_COUNT]; super::DISTRICT_COUNT],
    /// The largest entry of `water`.
    widest: i64,
    warp_x: FractalTerrain,
    warp_y: FractalTerrain,
    /// Facet coordinates of core `(0, 0)`, where the warp noise is sampled.
    origin: (u32, u32),
}

impl Core {
    /// The layout for `seed`, with core `(0, 0)` at facet `origin` on a `width`x`height`
    /// facet (the size the noise generators are built for).
    pub(super) fn new(
        seed: u64,
        origin: (u32, u32),
        width: u16,
        height: u16,
    ) -> Result<Self, DataError> {
        let mut seeds = [(0, 0); super::DISTRICT_COUNT];
        for (index, (slot, &(x, y, _))) in seeds.iter_mut().zip(LAYOUT.iter()).enumerate() {
            let h = hash(seed, SALT_JITTER, index as u64, 0);
            let jitter = |bits: u64| ((bits % (2 * JITTER as u64 + 1)) as i64 - JITTER) as i32;
            *slot = (x + jitter(h & 0xFFFF), y + jitter(h >> 32));
        }
        let mut water = [[0; super::DISTRICT_COUNT]; super::DISTRICT_COUNT];
        let mut widest = 0;
        for a in 0..super::DISTRICT_COUNT {
            for b in 0..super::DISTRICT_COUNT {
                let half = if LAYOUT[a].2 == LAYOUT[b].2 {
                    CANAL_HALF
                } else {
                    RIVER_HALF
                };
                water[a][b] = 2 * distance(seeds[a], seeds[b]) * half;
                widest = widest.max(water[a][b]);
            }
        }
        let noise = |salt: u64| {
            let config = FractalConfig {
                base_shift: 7,
                octaves: 2,
                ..FractalConfig::default()
            };
            FractalTerrain::with_config(seed ^ salt, width, height, config)
        };
        Ok(Self {
            seeds,
            water,
            widest,
            warp_x: noise(SALT_WARP_X)?,
            warp_y: noise(SALT_WARP_Y)?,
            origin,
        })
    }

    /// Seed of district `id` (1-based), core coordinates.
    pub(super) fn seed_of(&self, id: u8) -> (i32, i32) {
        self.seeds[usize::from(id - 1)]
    }

    /// What lies at core tile `(x, y)` (`0..SIDE` on both axes), bridges aside.
    pub(super) fn zone(&self, x: i32, y: i32) -> Zone {
        rim(x, y).unwrap_or_else(|| {
            let (fx, fy) = self.facet(x, y);
            let (dx, dy) = (
                warp(self.warp_x.height(fx, fy)),
                warp(self.warp_y.height(fx, fy)),
            );
            self.inner_zone((x + dx, y + dy), &ALL)
        })
    }

    /// [`Self::zone`] of every tile of the 8x8 block whose north-west tile is core `(x, y)`,
    /// in cell order.
    pub(super) fn block_zones(&self, x: i32, y: i32) -> [Zone; LAND_CELLS] {
        let side = LAND_BLOCK_SIDE as i32;
        let (fx, fy) = self.facet(x, y);
        let (dx, dy) = (
            self.warp_x.block_heights(fx, fy),
            self.warp_y.block_heights(fx, fy),
        );
        let tile = |cell: usize| (x + cell as i32 % side, y + cell as i32 / side);
        let points: [(i32, i32); LAND_CELLS] = std::array::from_fn(|cell| {
            let (x, y) = tile(cell);
            (x + warp(dx[cell]), y + warp(dy[cell]))
        });
        let mut near = ALL;
        let near = self.near(&points, &mut near);
        std::array::from_fn(|cell| {
            let (x, y) = tile(cell);
            rim(x, y).unwrap_or_else(|| self.inner_zone(points[cell], near))
        })
    }

    /// The district or water at warped point `point` inside the moat, looking only at the
    /// districts (indices, ascending) of `among`.
    fn inner_zone(&self, point: (i32, i32), among: &[usize]) -> Zone {
        let mut nearest = 0;
        let mut best = i64::MAX;
        for &index in among {
            let d = squared(point, self.seeds[index]);
            if d < best {
                best = d;
                nearest = index;
            }
        }
        let wet = among.iter().any(|&index| {
            index != nearest
                && squared(point, self.seeds[index]) - best < self.water[nearest][index]
        });
        if wet {
            Zone::Canal
        } else {
            Zone::District(nearest as u8 + 1)
        }
    }

    /// The districts that matter to [`Self::inner_zone`] at any of `points`, written to the
    /// front of `found`. One seed is within `best` (squared) of every point, so a seed that is
    /// nowhere closer than `best` plus the widest water is neither the nearest nor makes water.
    fn near<'a>(
        &self,
        points: &[(i32, i32)],
        found: &'a mut [usize; super::DISTRICT_COUNT],
    ) -> &'a [usize] {
        let (mut low, mut high) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for &(x, y) in points {
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x), high.1.max(y));
        }
        let closest = |(sx, sy): (i32, i32)| {
            squared((sx.clamp(low.0, high.0), sy.clamp(low.1, high.1)), (sx, sy))
        };
        let farthest = |(sx, sy): (i32, i32)| {
            let corner = |s: i32, low: i32, high: i32| if s - low > high - s { low } else { high };
            squared(
                (corner(sx, low.0, high.0), corner(sy, low.1, high.1)),
                (sx, sy),
            )
        };
        let best = self.seeds.iter().map(|&seed| farthest(seed));
        let reach = best.fold(i64::MAX, i64::min).saturating_add(self.widest);
        let mut count = 0;
        for (index, &seed) in self.seeds.iter().enumerate() {
            if closest(seed) < reach {
                found[count] = index;
                count += 1;
            }
        }
        &found[..count]
    }

    /// Facet tile of core tile `(x, y)`, where the warp noise is sampled.
    fn facet(&self, x: i32, y: i32) -> (u32, u32) {
        (self.origin.0 + x as u32, self.origin.1 + y as u32)
    }

    /// Pairs of districts `(a, b)`, `a < b`, that get a bridge: the edges of the Gabriel
    /// graph of the seeds (no third seed inside the circle on `a`-`b`, with a margin), up to
    /// [`MAX_BRIDGE_REACH`] long. The Gabriel graph contains the minimum spanning tree, so
    /// without the limits it always joins every district.
    pub(super) fn bridge_pairs(&self) -> Vec<(u8, u8)> {
        let mut pairs = Vec::new();
        for a in 0..super::DISTRICT_COUNT {
            for b in a + 1..super::DISTRICT_COUNT {
                let (sa, sb) = (self.seeds[a], self.seeds[b]);
                if distance(sa, sb) > MAX_BRIDGE_REACH {
                    continue;
                }
                let middle = ((sa.0 + sb.0) / 2, (sa.1 + sb.1) / 2);
                let radius = distance(middle, sa);
                let clear = (0..super::DISTRICT_COUNT)
                    .filter(|&c| c != a && c != b)
                    .all(|c| distance(middle, self.seeds[c]) >= radius + GABRIEL_MARGIN);
                if clear {
                    pairs.push((a as u8 + 1, b as u8 + 1));
                }
            }
        }
        pairs
    }
}

/// Every district, as an index into the layout.
const ALL: [usize; super::DISTRICT_COUNT] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

/// The wall or the moat at core tile `(x, y)`, or `None` inside them.
fn rim(x: i32, y: i32) -> Option<Zone> {
    if on_wall(x, y) {
        return Some(Zone::Wall);
    }
    (edge(x, y) < INNER).then_some(Zone::Canal)
}

/// Whether core tile `(x, y)` is part of the city wall.
pub(super) fn on_wall(x: i32, y: i32) -> bool {
    edge(x, y) < WALL_THICKNESS
}

/// Tiles between core tile `(x, y)` and the outer edge of the core.
fn edge(x: i32, y: i32) -> i32 {
    x.min(y).min(SIDE - 1 - x).min(SIDE - 1 - y)
}

/// Displacement of a tile on one axis by its warp noise.
fn warp(height: u32) -> i32 {
    ((i64::from(height) - 512) * WARP / 512) as i32
}

/// Squared distance.
fn squared(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    dx * dx + dy * dy
}

/// Euclidean distance, rounded down.
pub(super) fn distance(a: (i32, i32), b: (i32, i32)) -> i64 {
    squared(a, b).unsigned_abs().isqrt() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block looks only at the districts [`Core::near`] keeps. Those left out must not
    /// matter at the corners of a block, nor at a lone tile, where the bound has no slack.
    #[test]
    fn the_districts_left_out_never_matter() -> Result<(), DataError> {
        let mut alone = 0;
        for seed in [0x5EED, 0, 1] {
            let core = Core::new(seed, (0, 0), 2400, 2400)?;
            let mut check = |points: &[(i32, i32)]| {
                let mut found = ALL;
                let near = core.near(points, &mut found);
                alone += u32::from(near.len() == 1);
                for &point in points {
                    assert_eq!(
                        core.inner_zone(point, near),
                        core.inner_zone(point, &ALL),
                        "seed {seed:#x} {point:?}: {near:?}"
                    );
                }
            };
            for x in (0..SIDE).step_by(8) {
                for y in (0..SIDE).step_by(8) {
                    check(&[(x, y), (x + 7, y), (x, y + 7), (x + 7, y + 7)]);
                    check(&[(x, y)]);
                }
            }
        }
        assert!(alone > 0, "some blocks lie deep in one district");
        Ok(())
    }
}
