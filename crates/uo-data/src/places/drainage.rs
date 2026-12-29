//! Deterministic integer D8 surface drainage run offline when generating landscapes
//! (RFC-0067 Emenda 1 §4).
//!
//! Computes steepest-descent flow direction and upslope flow accumulation purely in integers so
//! creeks, road fords, and marshes are baked once into static map tiles at zero runtime cost.

/// Eight neighbor offsets `(dx, dy)` in clockwise order starting north (N, NE, E, SE, S, SW, W, NW).
pub const D8_OFFSETS: [(i32, i32); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

/// Integer slope weight per direction: `10` for cardinals, `7` for diagonals (approx. `10 / sqrt(2)`).
const D8_WEIGHTS: [i64; 8] = [10, 7, 10, 7, 10, 7, 10, 7];

/// Derived surface hydrology for a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HydrologyKind {
    /// Insufficient upslope flow to hold surface water.
    Dry,
    /// Moving water running downslope toward a lower neighbor.
    Creek,
    /// A creek crossing a road tile.
    Ford,
    /// Pooled water in a local sink or flat basin with no lower outflow.
    Marsh,
}

/// Result of running integer D8 drainage over a rectangular elevation grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrainageGrid {
    width: usize,
    height: usize,
    flow_dir: Vec<Option<u8>>,
    accumulation: Vec<u32>,
}

impl DrainageGrid {
    /// Runs deterministic integer D8 flow direction and accumulation across `elevations`
    /// (row-major, length `width * height`).
    #[must_use]
    pub fn from_elevations(width: usize, height: usize, elevations: &[i32]) -> Self {
        let count = width.saturating_mul(height);
        assert_eq!(
            elevations.len(),
            count,
            "elevation slice length must equal width * height"
        );
        let mut flow_dir = vec![None; count];

        for y in 0..height {
            for x in 0..width {
                let idx = y * width + x;
                let elev = i64::from(elevations[idx]);
                let mut best_score = 0_i64;
                let mut best_dir = None;

                for (dir, &(dx, dy)) in D8_OFFSETS.iter().enumerate() {
                    let nx = i64::from(x as i32) + i64::from(dx);
                    let ny = i64::from(y as i32) + i64::from(dy);
                    if nx < 0 || ny < 0 || nx >= width as i64 || ny >= height as i64 {
                        continue;
                    }
                    let n_idx = ny as usize * width + nx as usize;
                    let drop = elev - i64::from(elevations[n_idx]);
                    if drop <= 0 {
                        continue;
                    }
                    let score = drop.saturating_mul(D8_WEIGHTS[dir]);
                    // Strict `>` keeps tie-breaking deterministic in fixed D8_OFFSETS order.
                    if score > best_score {
                        best_score = score;
                        best_dir = Some(dir as u8);
                    }
                }
                flow_dir[idx] = best_dir;
            }
        }

        // Propagate accumulation from highest elevation to lowest so every cell receives all
        // upslope contributors in a single deterministic pass.
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_unstable_by(|&a, &b| elevations[b].cmp(&elevations[a]).then_with(|| a.cmp(&b)));

        let mut accumulation = vec![1_u32; count];
        for idx in order {
            let Some(dir) = flow_dir[idx] else {
                continue;
            };
            let (dx, dy) = D8_OFFSETS[usize::from(dir)];
            let x = (idx % width) as i32 + dx;
            let y = (idx / width) as i32 + dy;
            if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                let n_idx = y as usize * width + x as usize;
                accumulation[n_idx] = accumulation[n_idx].saturating_add(accumulation[idx]);
            }
        }

        Self {
            width,
            height,
            flow_dir,
            accumulation,
        }
    }

    /// Returns the downstream D8 direction index (`0..8`) for `(x, y)`, or `None` for a sink or
    /// out-of-bounds cell.
    #[must_use]
    pub fn flow_dir(&self, x: usize, y: usize) -> Option<u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.flow_dir[y * self.width + x]
    }

    /// Returns the upslope cell count draining through `(x, y)` (at least `1` inside bounds).
    #[must_use]
    pub fn accumulation(&self, x: usize, y: usize) -> u32 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.accumulation[y * self.width + x]
    }

    /// Classifies the hydrology at `(x, y)` given whether a road crosses it and the minimum
    /// accumulation threshold for flowing water.
    #[must_use]
    pub fn classify(
        &self,
        x: usize,
        y: usize,
        is_road: bool,
        creek_threshold: u32,
    ) -> HydrologyKind {
        if self.accumulation(x, y) < creek_threshold {
            return HydrologyKind::Dry;
        }
        if is_road {
            return HydrologyKind::Ford;
        }
        if self.flow_dir(x, y).is_none() {
            HydrologyKind::Marsh
        } else {
            HydrologyKind::Creek
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sloped_valley_forms_deterministic_creek_ford_and_marsh() {
        // 5x5 V-shaped valley sloping north-to-south (y=0..4) into a closed basin at (2, 4).
        let elevations = [
            12, 10, 8, 10, 12, // y = 0
            11, 9, 7, 9, 11, // y = 1
            10, 8, 6, 8, 10, // y = 2
            9, 7, 5, 7, 9, // y = 3
            8, 6, 2, 6, 8, // y = 4 (sink at (2, 4))
        ];
        let grid = DrainageGrid::from_elevations(5, 5, &elevations);
        let again = DrainageGrid::from_elevations(5, 5, &elevations);
        assert_eq!(grid, again, "D8 drainage must be bit-for-bit deterministic");

        // All cells drain into the sink at (2, 4).
        assert_eq!(grid.accumulation(2, 4), 25);
        assert_eq!(grid.flow_dir(2, 4), None);

        // Channel cells flow south (dir 4).
        assert_eq!(grid.flow_dir(2, 0), Some(4));
        assert_eq!(grid.flow_dir(2, 2), Some(4));
        assert!(grid.accumulation(2, 2) > grid.accumulation(2, 0));

        // Classification: dry on ridge, creek mid-valley, ford where road crosses, marsh in sink.
        assert_eq!(grid.classify(0, 0, false, 6), HydrologyKind::Dry);
        assert_eq!(grid.classify(2, 2, false, 6), HydrologyKind::Creek);
        assert_eq!(grid.classify(2, 2, true, 6), HydrologyKind::Ford);
        assert_eq!(grid.classify(2, 4, false, 6), HydrologyKind::Marsh);
    }
}
