//! The insides of the chambers on the real first floor (RFC-0040 §6): whatever the cycle, all of
//! it can be walked, and no two cycles look alike.

use super::*;
use crate::dungeon::interiors::stops;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn floor1() -> Result<DungeonManifest, ManifestError> {
    let plan = include_str!("../../../../data/floors/floor1_crystal_cavern.toml");
    DungeonManifest::from_toml(plan)
}

/// A dug floor as a client gets it: how high each tile is that something can stand on.
struct Dug {
    width: usize,
    heights: Vec<Option<i8>>,
}

impl Dug {
    fn of(dungeon: &SynthesizedDungeon) -> Result<Self, DataError> {
        let (width, height) = dungeon.dimensions();
        let (width, height) = (usize::from(width), usize::from(height));
        let mut heights = vec![None; width * height];
        let side = LAND_BLOCK_SIDE as usize;
        for by in 0..height / side {
            for bx in 0..width / side {
                let pos = BlockPos::new(bx as u16, by as u16);
                let index = |x: usize, y: usize| (by * side + y) * width + bx * side + x;
                for (at, cell) in dungeon.land_block(pos)?.cells.iter().enumerate() {
                    let closed = cell.id == palette::VOID_LAND || palette::WATER.contains(&cell.id);
                    heights[index(at % side, at / side)] = (!closed).then_some(cell.z);
                }
                for thing in dungeon.static_block(pos)? {
                    if stops(thing.id) {
                        heights[index(usize::from(thing.x), usize::from(thing.y))] = None;
                    }
                }
            }
        }
        Ok(Self { width, heights })
    }

    fn at(&self, (x, y): (u16, u16)) -> Option<i8> {
        self.heights[usize::from(y) * self.width + usize::from(x)]
    }

    /// Bars the tunnels that fell in.
    fn bar(&mut self, dungeon: &SynthesizedDungeon) {
        for (x, y, _) in dungeon.falls().into_iter().flat_map(|fall| fall.tiles) {
            self.heights[usize::from(y) * self.width + usize::from(x)] = None;
        }
    }

    /// Which tiles one can walk to from `start`.
    fn walked_from(&self, start: (u16, u16)) -> Vec<bool> {
        let start = usize::from(start.1) * self.width + usize::from(start.0);
        let mut seen = vec![false; self.heights.len()];
        let mut next = vec![start];
        seen[start] = true;
        while let Some(at) = next.pop() {
            let around = [at - 1, at + 1, at - self.width, at + self.width];
            for beside in around {
                if let (Some(a), Some(b)) = (self.heights[at], self.heights[beside])
                    && (i32::from(a) - i32::from(b)).abs() <= MAX_STEP_HEIGHT
                    && !std::mem::replace(&mut seen[beside], true)
                {
                    next.push(beside);
                }
            }
        }
        seen
    }
}

#[test]
fn all_of_the_floor_can_be_walked_whatever_the_cycle() -> TestResult {
    let plan = floor1()?;
    for seed in 0..10 {
        let dungeon = synthesize(&plan, seed, &CycleEchoSummary::default())?;
        let mut dug = Dug::of(&dungeon)?;
        let open = dug.heights.iter().flatten().count();
        let monument = space_center(&plan.spaces["monument_hall"]);
        let walked = dug.walked_from(monument).into_iter().filter(|&it| it);
        assert_eq!(walked.count(), open, "seed {seed}");
        for slot in &plan.portal_slots {
            for at in slot.candidate_points().unwrap_or_default() {
                assert_eq!(dug.at((at.x, at.y)), Some(at.z), "seed {seed}: {at:?}");
            }
        }
        // Whatever fell in, there is a way round it to every chamber.
        dug.bar(&dungeon);
        let walked = dug.walked_from(monument);
        for (name, space) in &plan.spaces {
            let (x, y) = space_center(space);
            let at = usize::from(y) * dug.width + usize::from(x);
            assert!(walked[at], "seed {seed}: no way to {name}");
        }
    }
    Ok(())
}

/// Of the tiles of the chambers, how many are open in one of two cycles and not in the other.
#[test]
fn no_two_cycles_have_the_same_chambers() -> TestResult {
    let plan = floor1()?;
    let mut cycles = Vec::new();
    for seed in 0..6 {
        let dungeon = synthesize(&plan, seed, &CycleEchoSummary::default())?;
        cycles.push(Dug::of(&dungeon)?);
    }
    let halls = plan
        .spaces
        .iter()
        .filter(|(name, _)| *name != "monument_hall");
    for (name, space) in halls {
        let xs = space.x..space.x + space.width;
        let tiles = xs.flat_map(|x| (space.y..space.y + space.height).map(move |y| (x, y)));
        let tiles: Vec<(u16, u16)> = tiles.collect();
        for (nth, one) in cycles.iter().enumerate() {
            for other in &cycles[nth + 1..] {
                let differ = tiles
                    .iter()
                    .filter(|&&at| one.at(at).is_some() != other.at(at).is_some());
                let differ = differ.count() * 100 / tiles.len();
                assert!(differ >= 10, "{name}: only {differ}% of it changed");
            }
        }
    }
    Ok(())
}
