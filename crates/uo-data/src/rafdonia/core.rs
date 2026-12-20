//! The walled core: thirteen districts on islands cut by rivers and canals, after the
//! silhouette of Recife (a flat city of rivers, canals and bridges).
//!
//! Districts are the Voronoi cells of thirteen seeds laid out by hand (with a small seeded
//! jitter) in a domain-warped plane, so their borders meander. Every border is water: a
//! narrow canal between districts of the same bank, a wide river between banks. A moat
//! runs inside the wall all round. Bridges are planned once, when the generator is built
//! (see [`super::RafdoniaTerrain::new`]), so every tile query stays a pure function.

use crate::error::DataError;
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
        for a in 0..super::DISTRICT_COUNT {
            for b in 0..super::DISTRICT_COUNT {
                let half = if LAYOUT[a].2 == LAYOUT[b].2 {
                    CANAL_HALF
                } else {
                    RIVER_HALF
                };
                water[a][b] = 2 * distance(seeds[a], seeds[b]) * half;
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
        let edge = x.min(y).min(SIDE - 1 - x).min(SIDE - 1 - y);
        if edge < WALL_THICKNESS {
            return Zone::Wall;
        }
        if edge < INNER {
            return Zone::Canal;
        }
        let (px, py) = self.warped(x, y);
        let squared = |(sx, sy): (i32, i32)| {
            let (dx, dy) = (i64::from(px - sx), i64::from(py - sy));
            dx * dx + dy * dy
        };
        let mut nearest = 0;
        let mut best = i64::MAX;
        for (index, &seed) in self.seeds.iter().enumerate() {
            let d = squared(seed);
            if d < best {
                best = d;
                nearest = index;
            }
        }
        for (index, &seed) in self.seeds.iter().enumerate() {
            if index != nearest && squared(seed) - best < self.water[nearest][index] {
                return Zone::Canal;
            }
        }
        Zone::District(nearest as u8 + 1)
    }

    /// `(x, y)` displaced by the warp noise.
    fn warped(&self, x: i32, y: i32) -> (i32, i32) {
        let (fx, fy) = (self.origin.0 + x as u32, self.origin.1 + y as u32);
        let shift =
            |noise: &FractalTerrain| ((i64::from(noise.height(fx, fy)) - 512) * WARP / 512) as i32;
        (x + shift(&self.warp_x), y + shift(&self.warp_y))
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

/// Euclidean distance, rounded down.
pub(super) fn distance(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    (dx * dx + dy * dy).unsigned_abs().isqrt() as i64
}
