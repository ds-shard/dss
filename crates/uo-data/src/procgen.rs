//! Reference procedural generator: seeded fractal value noise turned into UO land and statics.
//!
//! Everything is integer arithmetic (SplitMix64 hashing, 16.16 fixed-point interpolation), so a
//! given seed and [`FractalConfig`] produce bit-identical blocks on every platform, compiler and
//! run, in any request order. Each block is computed from its tile coordinates alone, which is
//! what lets [`crate::ClientData`] stream blocks on demand and cache or evict them freely.

use crate::error::DataError;
use crate::map::{LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range, validate_dimensions};

/// Height units produced by [`FractalTerrain::height`] lie in `0..HEIGHT_RANGE`.
pub const HEIGHT_RANGE: u32 = 1024;
/// Z of every water cell (the sea level of the Britannia maps).
pub const WATER_Z: i8 = -5;

/// Which band of [`FractalConfig`] a height falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Biome {
    /// Below `sea_level`: wet, unwalkable.
    Water,
    /// The beach band just above the sea.
    Sand,
    /// Lowlands, where trees grow.
    Grass,
    /// Above `mountain_level`: steep rock with boulders.
    Rock,
}

/// Tuning of [`FractalTerrain`]. The defaults use classic Britannia tile ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FractalConfig {
    /// Lattice spacing of the coarsest octave, as a power of two (6 = 64 tiles).
    pub base_shift: u8,
    /// Number of octaves; each halves the spacing and the amplitude of the previous one.
    pub octaves: u8,
    /// Heights below this are water.
    pub sea_level: u32,
    /// Heights in `sea_level..sea_level + beach_band` are sand.
    pub beach_band: u32,
    /// Heights at or above this are rock.
    pub mountain_level: u32,
    /// Height units per Z unit on sand and grass.
    pub lowland_divisor: u32,
    /// Height units per Z unit above `mountain_level` (smaller = steeper mountains).
    pub mountain_divisor: u32,
    /// Land tile variants per biome, picked per tile by hash.
    pub water_ids: [u16; 4],
    /// Sand variants.
    pub sand_ids: [u16; 4],
    /// Grass variants.
    pub grass_ids: [u16; 4],
    /// Rock variants.
    pub rock_ids: [u16; 4],
    /// Static tree ids scattered on grass.
    pub tree_ids: [u16; 4],
    /// Static boulder ids scattered on rock.
    pub boulder_ids: [u16; 4],
    /// Trees per thousand grass tiles.
    pub tree_permille: u32,
    /// Boulders per thousand rock tiles.
    pub boulder_permille: u32,
}

impl Default for FractalConfig {
    fn default() -> Self {
        Self {
            base_shift: 6,
            octaves: 4,
            sea_level: 400,
            beach_band: 24,
            mountain_level: 720,
            lowland_divisor: 8,
            mountain_divisor: 4,
            water_ids: [0x00A8, 0x00A9, 0x00AA, 0x00AB],
            sand_ids: [0x0016, 0x0017, 0x0018, 0x0019],
            grass_ids: [0x0003, 0x0004, 0x0005, 0x0006],
            rock_ids: [0x00DC, 0x00DD, 0x00DE, 0x00DF],
            tree_ids: [0x0CCA, 0x0CCB, 0x0CCC, 0x0CCD],
            boulder_ids: [0x1363, 0x1364, 0x1365, 0x1366],
            tree_permille: 30,
            boulder_permille: 20,
        }
    }
}

/// A deterministic, seeded, infinite-resolution terrain generator (see the module docs).
#[derive(Debug, Clone)]
pub struct FractalTerrain {
    seed: u64,
    width: u16,
    height: u16,
    config: FractalConfig,
}

/// Hash salts that keep the independent random streams apart.
const SALT_HEIGHT: u64 = 0x6A09_E667_F3BC_C908;
const SALT_VARIANT: u64 = 0xBB67_AE85_84CA_A73B;
const SALT_SCATTER: u64 = 0x3C6E_F372_FE94_F82B;
const SALT_PICK: u64 = 0xA54F_F53A_5F1D_36F1;

/// SplitMix64 finaliser: a bijective 64-bit mixer.
pub(crate) const fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Hash of `(seed, salt, x, y)`: the one source of randomness of every generator.
pub(crate) const fn hash(seed: u64, salt: u64, x: u64, y: u64) -> u64 {
    let h = mix64(seed ^ salt);
    let h = mix64(h ^ x);
    mix64(h ^ y.wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// Quintic-free smoothstep `3t² - 2t³` on 16.16 fixed point (`t` in `0..=65536`).
const fn fade(t: u64) -> u64 {
    (t * t * (3 * 65536 - 2 * t)) >> 32
}

/// Linear interpolation of `a..b` (both `0..=65535`) at fixed-point `t`.
const fn lerp(a: i64, b: i64, t: i64) -> i64 {
    a + (((b - a) * t) >> 16)
}

/// A sum of noise values of total amplitude `weight` (`total / weight` is in `0..=65535`),
/// scaled to `0..HEIGHT_RANGE`.
const fn scale(total: i64, weight: i64) -> u32 {
    (((total / weight) * HEIGHT_RANGE as i64) >> 16) as u32
}

/// One cell of an octave's lattice: the noise at its corners, `(west, east)` on each side.
struct LatticeCell {
    shift: u8,
    top: (i64, i64),
    bottom: (i64, i64),
}

impl LatticeCell {
    /// How far coordinate `v` lies across the cell, smoothed, in 16.16 fixed point.
    fn fade(&self, v: u32) -> i64 {
        let mask = (1u32 << self.shift) - 1;
        fade((u64::from(v & mask) << 16) >> self.shift) as i64
    }

    /// The noise on the top and bottom sides of the cell at column `x`.
    fn column(&self, x: u32) -> (i64, i64) {
        let tx = self.fade(x);
        (
            lerp(self.top.0, self.top.1, tx),
            lerp(self.bottom.0, self.bottom.1, tx),
        )
    }
}

impl FractalTerrain {
    /// A `width`x`height`-tile facet generated from `seed` with the default configuration.
    ///
    /// # Errors
    /// A dimension is zero or not a multiple of 8.
    pub fn new(seed: u64, width: u16, height: u16) -> Result<Self, DataError> {
        Self::with_config(seed, width, height, FractalConfig::default())
    }

    /// Like [`FractalTerrain::new`] with an explicit configuration.
    ///
    /// # Errors
    /// A dimension is zero or not a multiple of 8, or the configuration is unusable (no
    /// octave, a zero divisor or a spacing above 2^16 tiles).
    pub fn with_config(
        seed: u64,
        width: u16,
        height: u16,
        config: FractalConfig,
    ) -> Result<Self, DataError> {
        let terrain = Self {
            seed,
            width,
            height,
            config,
        };
        validate_dimensions(&terrain)?;
        let c = &terrain.config;
        if c.octaves == 0
            || c.base_shift > 16
            || c.octaves > c.base_shift + 1
            || c.lowland_divisor == 0
            || c.mountain_divisor == 0
        {
            return Err(DataError::Malformed {
                what: format!("unusable fractal terrain configuration: {c:?}"),
            });
        }
        Ok(terrain)
    }

    /// The seed this generator was built from.
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// The configuration in use.
    #[must_use]
    pub fn config(&self) -> &FractalConfig {
        &self.config
    }

    /// Value noise in `0..=65535` at tile `(x, y)` for lattice spacing `1 << shift`.
    fn value_noise(&self, octave: u64, x: u32, y: u32, shift: u8) -> i64 {
        let cell = self.lattice_cell(octave, x, y, shift);
        let (top, bottom) = cell.column(x);
        lerp(top, bottom, cell.fade(y))
    }

    /// The lattice cell tile `(x, y)` lies in, for lattice spacing `1 << shift`.
    fn lattice_cell(&self, octave: u64, x: u32, y: u32, shift: u8) -> LatticeCell {
        let (ix, iy) = (u64::from(x >> shift), u64::from(y >> shift));
        let salt = SALT_HEIGHT.wrapping_add(octave);
        let corner = |cx: u64, cy: u64| (hash(self.seed, salt, cx, cy) >> 48) as i64;
        LatticeCell {
            shift,
            top: (corner(ix, iy), corner(ix + 1, iy)),
            bottom: (corner(ix, iy + 1), corner(ix + 1, iy + 1)),
        }
    }

    /// Fractal height of tile `(x, y)`, in `0..HEIGHT_RANGE`. Defined for every coordinate,
    /// including those outside the facet, so neighbouring generators can tile seamlessly.
    #[must_use]
    pub fn height(&self, x: u32, y: u32) -> u32 {
        // Amplitudes halve per octave and sum to just under HEIGHT_RANGE.
        let mut total: i64 = 0;
        let mut amplitude: i64 = i64::from(HEIGHT_RANGE / 2);
        let mut weight: i64 = 0;
        for octave in 0..self.config.octaves {
            let shift = self.config.base_shift - octave;
            total += self.value_noise(u64::from(octave), x, y, shift) * amplitude;
            weight += amplitude;
            amplitude = (amplitude / 2).max(1);
        }
        scale(total, weight)
    }

    /// [`Self::height`] of every tile of the 8x8 block whose north-west tile is `(ox, oy)`
    /// (multiples of 8), in cell order. A block lies in one lattice cell of every octave at
    /// least 8 tiles wide, so its four corners are hashed once instead of once per tile.
    pub(crate) fn block_heights(&self, ox: u32, oy: u32) -> [u32; LAND_CELLS] {
        const SIDE: usize = LAND_BLOCK_SIDE as usize;
        debug_assert!([ox, oy].iter().all(|o| o.is_multiple_of(LAND_BLOCK_SIDE)));
        let mut totals = [0i64; LAND_CELLS];
        let mut amplitude: i64 = i64::from(HEIGHT_RANGE / 2);
        let mut weight: i64 = 0;
        for octave in 0..self.config.octaves {
            let shift = self.config.base_shift - octave;
            if (1 << shift) < LAND_BLOCK_SIDE {
                for (index, total) in totals.iter_mut().enumerate() {
                    let (x, y) = (ox + (index % SIDE) as u32, oy + (index / SIDE) as u32);
                    *total += self.value_noise(u64::from(octave), x, y, shift) * amplitude;
                }
            } else {
                let cell = self.lattice_cell(u64::from(octave), ox, oy, shift);
                let columns: [(i64, i64); SIDE] =
                    std::array::from_fn(|x| cell.column(ox + x as u32));
                for (y, row) in totals.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
                    let ty = cell.fade(oy + y as u32);
                    for (total, (top, bottom)) in row.iter_mut().zip(columns) {
                        *total += lerp(top, bottom, ty) * amplitude;
                    }
                }
            }
            weight += amplitude;
            amplitude = (amplitude / 2).max(1);
        }
        totals.map(|total| scale(total, weight))
    }

    /// Biome of a height.
    #[must_use]
    pub fn biome(&self, height: u32) -> Biome {
        let c = &self.config;
        if height < c.sea_level {
            Biome::Water
        } else if height < c.sea_level + c.beach_band {
            Biome::Sand
        } else if height < c.mountain_level {
            Biome::Grass
        } else {
            Biome::Rock
        }
    }

    /// Land cell of tile `(x, y)`.
    #[must_use]
    pub fn land_cell(&self, x: u32, y: u32) -> LandCell {
        self.land_at(x, y, self.height(x, y))
    }

    /// Land cell of tile `(x, y)` whose height is already known.
    fn land_at(&self, x: u32, y: u32, height: u32) -> LandCell {
        let c = &self.config;
        let biome = self.biome(height);
        let variant = (hash(self.seed, SALT_VARIANT, u64::from(x), u64::from(y)) & 3) as usize;
        let lowland = |h: u32| h.saturating_sub(c.sea_level) / c.lowland_divisor;
        let (ids, z) = match biome {
            Biome::Water => (&c.water_ids, i32::from(WATER_Z)),
            Biome::Sand => (&c.sand_ids, lowland(height) as i32),
            Biome::Grass => (&c.grass_ids, lowland(height) as i32),
            Biome::Rock => (
                &c.rock_ids,
                (lowland(c.mountain_level) + (height - c.mountain_level) / c.mountain_divisor)
                    as i32,
            ),
        };
        LandCell {
            id: ids[variant],
            z: z.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8,
        }
    }

    /// The static scattered on tile `(x, y)`, if any, given its height and land cell.
    fn scatter(&self, x: u32, y: u32, height: u32, land: LandCell) -> Option<StaticTile> {
        let c = &self.config;
        let (ids, permille) = match self.biome(height) {
            Biome::Grass => (&c.tree_ids, c.tree_permille),
            Biome::Rock => (&c.boulder_ids, c.boulder_permille),
            Biome::Water | Biome::Sand => return None,
        };
        let roll = hash(self.seed, SALT_SCATTER, u64::from(x), u64::from(y)) % 1000;
        if roll >= u64::from(permille) {
            return None;
        }
        let pick = (hash(self.seed, SALT_PICK, u64::from(x), u64::from(y)) & 3) as usize;
        Some(StaticTile {
            id: ids[pick],
            x: (x % LAND_BLOCK_SIDE) as u8,
            y: (y % LAND_BLOCK_SIDE) as u8,
            z: land.z,
            hue: 0,
        })
    }

    fn check(&self, pos: BlockPos) -> Result<(u32, u32), DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        let (x, y) = pos.origin();
        Ok((u32::from(x), u32::from(y)))
    }
}

impl TerrainSource for FractalTerrain {
    fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    fn catalogue(&self) -> Result<Option<&'static crate::matter::Catalogue>, DataError> {
        crate::matter::Catalogue::embedded().map(Some)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        let (ox, oy) = self.check(pos)?;
        let mut cells = [LandCell::ZERO; LAND_CELLS];
        for (index, cell) in cells.iter_mut().enumerate() {
            let (lx, ly) = (
                index as u32 % LAND_BLOCK_SIDE,
                index as u32 / LAND_BLOCK_SIDE,
            );
            *cell = self.land_cell(ox + lx, oy + ly);
        }
        Ok(LandBlock { header: 0, cells })
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        let (ox, oy) = self.check(pos)?;
        let mut tiles = Vec::new();
        for index in 0..LAND_CELLS as u32 {
            let (x, y) = (ox + index % LAND_BLOCK_SIDE, oy + index / LAND_BLOCK_SIDE);
            let height = self.height(x, y);
            if let Some(tile) = self.scatter(x, y, height, self.land_at(x, y, height)) {
                tiles.push(tile);
            }
        }
        Ok(tiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv(acc: u64, value: u64) -> u64 {
        (acc ^ value).wrapping_mul(0x0000_0100_0000_01B3)
    }

    fn checksum(terrain: &FractalTerrain, blocks: &[BlockPos]) -> Result<u64, DataError> {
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

    #[test]
    fn generation_is_deterministic_and_order_independent() -> Result<(), DataError> {
        let a = FractalTerrain::new(42, 256, 256)?;
        let b = FractalTerrain::new(42, 256, 256)?;
        let forward: Vec<BlockPos> = (0..32).map(|i| BlockPos::new(i, 31 - i)).collect();
        let first: Vec<u64> = forward
            .iter()
            .map(|&pos| checksum(&a, &[pos]))
            .collect::<Result<_, _>>()?;
        let mut second: Vec<u64> = forward
            .iter()
            .rev()
            .map(|&pos| checksum(&b, &[pos]))
            .collect::<Result<_, _>>()?;
        second.reverse();
        assert_eq!(first, second);
        // A different seed is a different world.
        let c = FractalTerrain::new(43, 256, 256)?;
        assert_ne!(checksum(&a, &forward)?, checksum(&c, &forward)?);
        Ok(())
    }

    #[test]
    fn golden_checksum_pins_cross_platform_output() -> Result<(), DataError> {
        // Integer-only generation: this value must never change across platforms. Update it
        // only on a deliberate generator change (exported maps change with it).
        let terrain = FractalTerrain::new(0x5EED, 512, 512)?;
        let blocks: Vec<BlockPos> = (0..64)
            .flat_map(|x| (0..64).map(move |y| BlockPos::new(x, y)))
            .step_by(37)
            .collect();
        assert_eq!(checksum(&terrain, &blocks)?, GOLDEN);
        Ok(())
    }

    const GOLDEN: u64 = 0x7BD9_F975_9332_DA1B;

    #[test]
    fn heights_span_every_biome_and_stay_in_range() -> Result<(), DataError> {
        let terrain = FractalTerrain::new(7, 512, 512)?;
        let mut seen = [false; 4];
        for y in (0..512).step_by(3) {
            for x in (0..512).step_by(3) {
                let h = terrain.height(x, y);
                assert!(h < HEIGHT_RANGE);
                seen[terrain.biome(h) as usize] = true;
            }
        }
        assert_eq!(seen, [true; 4], "water, sand, grass and rock all appear");
        let statics: usize = (0..64)
            .map(|x| terrain.static_block(BlockPos::new(x, x)).map(|s| s.len()))
            .sum::<Result<usize, _>>()?;
        assert!(statics > 0, "trees and boulders are scattered");
        Ok(())
    }

    /// Octaves finer than a block (spacing 4, 2 and 1) take the tile by tile path.
    #[test]
    fn heights_of_a_block_are_the_heights_of_its_tiles() -> Result<(), DataError> {
        for (base_shift, octaves) in [(9, 3), (7, 3), (6, 4), (3, 1), (3, 4), (0, 1), (16, 17)] {
            let config = FractalConfig {
                base_shift,
                octaves,
                ..FractalConfig::default()
            };
            let terrain = FractalTerrain::with_config(11, 512, 512, config)?;
            for (ox, oy) in [(0, 0), (8, 0), (504, 256), (120, 392), (65528, 65528)] {
                let block = terrain.block_heights(ox, oy);
                for (index, height) in (0u32..).zip(block) {
                    let (x, y) = (ox + index % 8, oy + index / 8);
                    assert_eq!(height, terrain.height(x, y), "{base_shift} ({x}, {y})");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_bad_sizes_blocks_and_configs() {
        assert!(FractalTerrain::new(1, 0, 8).is_err());
        assert!(FractalTerrain::new(1, 12, 8).is_err());
        let Ok(terrain) = FractalTerrain::new(1, 16, 16) else {
            panic!("valid size");
        };
        assert!(terrain.land_block(BlockPos::new(2, 0)).is_err());
        assert!(terrain.static_block(BlockPos::new(0, 2)).is_err());
        let config = FractalConfig {
            octaves: 0,
            ..FractalConfig::default()
        };
        assert!(FractalTerrain::with_config(1, 16, 16, config).is_err());
    }
}
