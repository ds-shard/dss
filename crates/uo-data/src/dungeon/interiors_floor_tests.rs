//! The insides of the chambers on the real first floor (RFC-0040 §2): whatever the cycle, all of
//! it can be walked, and each chamber is the place it was.

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn floor1() -> Result<DungeonManifest, Box<dyn std::error::Error>> {
    let places = crate::places::Places::embedded()?;
    let Some(crate::places::Body::Floor(floor)) =
        places.get("crystal_cavern").map(crate::places::Place::body)
    else {
        return Err("crystal_cavern missing from data/places".into());
    };
    let crate::places::FloorPlan::Rock(manifest) = &floor.plan else {
        return Err("crystal_cavern is not a rock floor".into());
    };
    Ok(manifest.clone())
}

/// A dug floor as a client gets it: how high each tile is that something can stand on,
/// if all that lies about stopped people.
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
                    heights[index(usize::from(thing.x), usize::from(thing.y))] = None;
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

/// A chamber is the same place every cycle, but for the ways cut to that cycle's tunnels; and it
/// is no other chamber of its stamp.
#[test]
fn a_chamber_is_the_same_place_every_cycle() -> TestResult {
    let plan = floor1()?;
    let mut cycles = Vec::new();
    for seed in 0..6 {
        let dungeon = synthesize(&plan, seed, &CycleEchoSummary::default())?;
        cycles.push(Dug::of(&dungeon)?);
    }
    let open = |dug: &Dug, space: &SpaceSpec| -> Vec<bool> {
        let xs = space.x..space.x + space.width;
        let tiles = (space.y..space.y + space.height).flat_map(|y| xs.clone().map(move |x| (x, y)));
        tiles.map(|at| dug.at(at).is_some()).collect()
    };
    let differ = |one: &[bool], other: &[bool]| {
        let differ = one.iter().zip(other).filter(|(one, other)| one != other);
        differ.count() * 100 / one.len()
    };
    let mut looks: Vec<(&String, &SpaceSpec, Vec<bool>)> = Vec::new();
    for (name, space) in &plan.spaces {
        let first = open(&cycles[0], space);
        for cycle in &cycles[1..] {
            let changed = differ(&first, &open(cycle, space));
            assert!(changed <= 10, "{name}: {changed}% of it changed");
        }
        for (other, its, look) in &looks {
            if its.stamp == space.stamp && look.len() == first.len() {
                assert!(differ(look, &first) >= 10, "{name} is {other} again");
            }
        }
        looks.push((name, space, first));
    }
    Ok(())
}
