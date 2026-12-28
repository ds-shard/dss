//! Path finding: the walk a mobile can take from one tile to another, by the same rules
//! as a single step ([`ClientData::resolve_step`]).
//!
//! A* over tiles, 8 directions, one step costs 1 (a diagonal takes as long as a cardinal
//! step in UO), Chebyshev distance as the estimate. A node is a tile *and* a Z, so a bridge
//! over a road and the road under it are different places. Diagonal steps that would slide
//! along a wall are not taken: the cardinal step they slide into is tried on its own.
//!
//! Terrain only: mobiles and items are world state and are not seen here. The
//! search is deterministic: ties are broken by estimate, then by coordinates, never by
//! insertion order or hashing.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use uo_types::{Direction, Facet, Point3D};

use crate::client::ClientData;
use crate::error::DataError;
use crate::physics::MOBILE_HEIGHT;

/// A node budget for one search: enough to walk round a house. A search costs about 3 µs
/// per expanded node in a release build (measured on open ground with walls), so this
/// budget is about 3 ms, all of it spent when the goal cannot be reached. Searches for
/// many mobiles belong off the tick or under a per-tick budget.
pub const DEFAULT_PATH_NODES: usize = 1024;

/// A place in the search: tile and Z.
type Node = (u16, u16, i8);

fn node(p: Point3D) -> Node {
    (p.x, p.y, p.z)
}

/// Chebyshev distance in the XY plane: never more than the steps still needed.
fn estimate(from: Node, to: Point3D) -> u32 {
    u32::from(from.0.abs_diff(to.x).max(from.1.abs_diff(to.y)))
}

/// Whether `at` is the goal: the same tile, on the same floor (less than a mobile's height
/// apart, so the floor above or below does not count).
fn arrived(at: Node, goal: Point3D) -> bool {
    at.0 == goal.x && at.1 == goal.y && (i32::from(at.2) - i32::from(goal.z)).abs() < MOBILE_HEIGHT
}

impl ClientData {
    /// The directions a mobile standing at `from` walks to reach `to`, shortest first, or
    /// `None` when no walk is found within `max_nodes` expanded nodes.
    ///
    /// Each returned direction, fed to [`Self::resolve_step`] from the previous position,
    /// is stepped exactly as requested (no slides). The goal is reached on its tile at any
    /// Z less than [`MOBILE_HEIGHT`] from `to.z`. `from == to` gives an empty walk.
    ///
    /// # Errors
    /// Unknown facet or malformed data. A start or goal off the map is simply not found.
    pub fn find_path(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
        max_nodes: usize,
    ) -> Result<Option<Vec<Direction>>, DataError> {
        self.find_path_around(facet, from, to, max_nodes, |_| false)
    }

    /// [`Self::find_path`] to no place that is `barred`: something the map does not know of
    /// stands there.
    ///
    /// # Errors
    /// As [`Self::find_path`].
    pub fn find_path_around(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
        max_nodes: usize,
        barred: impl Fn(Point3D) -> bool,
    ) -> Result<Option<Vec<Direction>>, DataError> {
        self.find_path_around_steps(facet, from, to, max_nodes, |_, dest| barred(dest))
    }

    /// [`Self::find_path`] taking no step for which `barred_step(here, next)` holds: handles both
    /// tile barriers and thin edges between tiles such as BIM-lite walls.
    ///
    /// # Errors
    /// As [`Self::find_path`].
    pub fn find_path_around_steps(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
        max_nodes: usize,
        barred_step: impl Fn(Point3D, Point3D) -> bool,
    ) -> Result<Option<Vec<Direction>>, DataError> {
        let mut walker = self.walker(facet)?;
        if !walker.contains(from.x, from.y) || !walker.contains(to.x, to.y) {
            return Ok(None);
        }
        let start = node(from);
        if arrived(start, to) {
            return Ok(Some(Vec::new()));
        }
        let mut cost: BTreeMap<Node, u32> = BTreeMap::new();
        let mut came_from: BTreeMap<Node, (Node, Direction)> = BTreeMap::new();
        // Smallest total first, then smallest estimate, then by coordinates.
        let mut open: BinaryHeap<Reverse<(u32, u32, Node)>> = BinaryHeap::new();
        cost.insert(start, 0);
        open.push(Reverse((estimate(start, to), estimate(start, to), start)));
        let mut expanded = 0usize;

        while let Some(Reverse((total, left, at))) = open.pop() {
            let spent = cost.get(&at).copied().unwrap_or(u32::MAX);
            if total.saturating_sub(left) > spent {
                continue; // A cheaper way here was already expanded.
            }
            if arrived(at, to) {
                return Ok(Some(walk_back(&came_from, start, at)));
            }
            expanded += 1;
            if expanded > max_nodes {
                return Ok(None);
            }
            let here = Point3D::new(at.0, at.1, at.2);
            let landed = walker.steps(here)?;
            for (direction, position) in Direction::ALL.into_iter().zip(landed) {
                let Some(position) = position.filter(|&next| !barred_step(here, next)) else {
                    continue;
                };
                let next = node(position);
                let next_cost = spent + 1;
                if cost.get(&next).is_some_and(|&c| c <= next_cost) {
                    continue;
                }
                cost.insert(next, next_cost);
                came_from.insert(next, (at, direction));
                let left = estimate(next, to);
                open.push(Reverse((next_cost + left, left, next)));
            }
        }
        Ok(None)
    }
}

fn walk_back(
    came_from: &BTreeMap<Node, (Node, Direction)>,
    start: Node,
    end: Node,
) -> Vec<Direction> {
    let mut walk = Vec::new();
    let mut at = end;
    while at != start {
        let Some(&(previous, direction)) = came_from.get(&at) else {
            break;
        };
        walk.push(direction);
        at = previous;
    }
    walk.reverse();
    walk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TileFlags;
    use crate::client::FacetImages;
    use crate::physics::StepOutcome;
    use crate::testdata::{MapGrid, StaticDef, StaticsGrid, TileDataLayout, tiledata_image};

    const GRASS: u16 = 3;
    const WALL: u16 = 1;
    const FLOOR: u16 = 2;
    const STAIR: u16 = 5;

    fn data(map: &MapGrid, statics: &StaticsGrid) -> ClientData {
        let td = tiledata_image(
            TileDataLayout::Modern,
            |_| (0, 0, "grass"),
            &[
                StaticDef::simple(WALL, (TileFlags::IMPASSABLE | TileFlags::WALL).bits(), 20),
                StaticDef::simple(FLOOR, TileFlags::SURFACE.bits(), 0),
                StaticDef::simple(STAIR, (TileFlags::SURFACE | TileFlags::BRIDGE).bits(), 4),
            ],
            32,
        );
        let (staidx, statics) = statics.to_images();
        let images = FacetImages {
            facet: Facet::Felucca,
            width: map.width as u16,
            height: map.height as u16,
            map: map.to_image(),
            staidx,
            statics,
        };
        match ClientData::from_memory(&td, vec![images]) {
            Ok(data) => data,
            Err(err) => panic!("fixture must load: {err}"),
        }
    }

    fn find(d: &ClientData, from: Point3D, to: Point3D) -> Option<Vec<Direction>> {
        match d.find_path(Facet::Felucca, from, to, DEFAULT_PATH_NODES) {
            Ok(path) => path,
            Err(err) => panic!("search must run: {err}"),
        }
    }

    /// Walks `path` with the single-step rules and returns where it ends.
    fn replay(d: &ClientData, from: Point3D, path: &[Direction]) -> Point3D {
        let mut at = from;
        for &direction in path {
            match d.resolve_step(Facet::Felucca, at, direction) {
                Ok(StepOutcome::Stepped {
                    position,
                    direction: walked,
                }) => {
                    assert_eq!(walked, direction, "no slides in a found walk");
                    at = position;
                }
                other => panic!("step {direction:?} from {at:?} must land, got {other:?}"),
            }
        }
        at
    }

    #[test]
    fn the_walker_agrees_with_single_steps() -> Result<(), DataError> {
        let mut map = MapGrid::flat(16, 16, GRASS, 0);
        for x in 0..16 {
            map.set(x, 12, GRASS, 30); // a cliff
        }
        let mut statics = StaticsGrid::new(16, 16);
        statics.add(5, 4, WALL, 0);
        statics.add(7, 7, STAIR, 0);
        statics.add(8, 7, FLOOR, 2);
        statics.add(3, 9, WALL, 0);
        let d = data(&map, &statics);
        let mut walker = d.walker(Facet::Felucca)?;
        for x in 0..16 {
            for y in 0..16 {
                let Some(z) = d.top_z(Facet::Felucca, x, y)? else {
                    continue;
                };
                let at = Point3D::new(x, y, z);
                let landed = walker.steps(at)?;
                for (direction, got) in Direction::ALL.into_iter().zip(landed) {
                    let want = match d.resolve_step(Facet::Felucca, at, direction)? {
                        StepOutcome::Stepped {
                            position,
                            direction: walked,
                        } if walked == direction => Some(position),
                        _ => None,
                    };
                    assert_eq!(got, want, "{at:?} {direction:?}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn open_ground_takes_the_chebyshev_number_of_steps() {
        let d = data(&MapGrid::flat(32, 32, GRASS, 0), &StaticsGrid::new(32, 32));
        let (from, to) = (Point3D::new(2, 3, 0), Point3D::new(12, 7, 0));
        let path = find(&d, from, to).unwrap_or_else(|| panic!("open ground"));
        assert_eq!(path.len(), 10);
        assert_eq!(replay(&d, from, &path), to);
        assert_eq!(find(&d, from, from), Some(Vec::new()));
    }

    #[test]
    fn walls_are_walked_around_without_cutting_corners() {
        let map = MapGrid::flat(32, 32, GRASS, 0);
        let mut statics = StaticsGrid::new(32, 32);
        // A wall along x = 10 from y = 0 to y = 20; the way round is south of it.
        for y in 0..=20 {
            statics.add(10, y, WALL, 0);
        }
        let d = data(&map, &statics);
        let (from, to) = (Point3D::new(5, 5, 0), Point3D::new(15, 5, 0));
        let path = find(&d, from, to).unwrap_or_else(|| panic!("there is a way round"));
        assert_eq!(replay(&d, from, &path), to);
        // Down to y = 21 and back up is 16 rows each way at least; x needs 10.
        assert!(
            path.len() >= 32,
            "went through the wall: {} steps",
            path.len()
        );
        // Same input, same walk.
        assert_eq!(find(&d, from, to), Some(path));
    }

    #[test]
    fn stairs_lead_to_a_floor_and_the_floor_is_a_different_place() {
        let map = MapGrid::flat(32, 32, GRASS, 0);
        let mut statics = StaticsGrid::new(32, 32);
        // Stairs at x = 6 and 7 (walk Z 2, then 4), then a floor at Z 4 from x = 8.
        statics.add(6, 5, STAIR, 0);
        statics.add(7, 5, STAIR, 2);
        for x in 8..14 {
            for y in 3..8 {
                statics.add(x, y, FLOOR, 4);
            }
        }
        let d = data(&map, &statics);
        let from = Point3D::new(3, 5, 0);
        let to = Point3D::new(12, 5, 4);
        let path = find(&d, from, to).unwrap_or_else(|| panic!("up the stairs"));
        assert_eq!(replay(&d, from, &path), to);
    }

    #[test]
    fn a_bridge_and_the_road_under_it_are_different_places() {
        let map = MapGrid::flat(32, 16, GRASS, 0);
        let mut statics = StaticsGrid::new(32, 16);
        // A deck at Z 20 over x = 2..=12 on row 10, with room to stand under it.
        for x in 2..=12 {
            statics.add(x, 10, FLOOR, 20);
        }
        // Walls beside and behind the road under the deck, so the way out is under it.
        for x in 1..=12 {
            statics.add(x, 9, WALL, 0);
            statics.add(x, 11, WALL, 0);
        }
        statics.add(1, 10, WALL, 0);
        // A ramp east of it: walk Z 20 at x = 13 down to walk Z 2 at x = 22.
        for k in 0..10u8 {
            statics.add(22 - usize::from(k), 10, STAIR, (2 * k) as i8);
        }
        let d = data(&map, &statics);
        let from = Point3D::new(3, 10, 0);
        let to = Point3D::new(3, 10, 20);
        let path = find(&d, from, to).unwrap_or_else(|| panic!("round by the ramp"));
        assert_eq!(replay(&d, from, &path), to);
        // Out to the foot of the ramp and back over the deck: the same tiles twice.
        assert!(path.len() >= 36, "took {} steps", path.len());
        let mut at = from;
        let mut seen = Vec::new();
        for &direction in &path {
            if let Ok(StepOutcome::Stepped { position, .. }) =
                d.resolve_step(Facet::Felucca, at, direction)
            {
                at = position;
                seen.push(position);
            }
        }
        let both =
            seen.contains(&Point3D::new(8, 10, 0)) && seen.contains(&Point3D::new(8, 10, 20));
        assert!(both, "tile (8, 10) walked on both levels: {seen:?}");
    }

    #[test]
    fn an_enclosed_goal_is_not_found_and_the_budget_is_kept() {
        let map = MapGrid::flat(32, 32, GRASS, 0);
        let mut statics = StaticsGrid::new(32, 32);
        for i in 10..=14 {
            statics.add(i, 10, WALL, 0);
            statics.add(i, 14, WALL, 0);
            statics.add(10, i, WALL, 0);
            statics.add(14, i, WALL, 0);
        }
        let d = data(&map, &statics);
        let from = Point3D::new(2, 2, 0);
        assert_eq!(find(&d, from, Point3D::new(12, 12, 0)), None);
        // A reachable goal past the budget is not found either.
        let far = Point3D::new(30, 30, 0);
        assert_eq!(d.find_path(Facet::Felucca, from, far, 5).ok(), Some(None));
        // Off the map is never reached; an unknown facet is an error.
        let off = Point3D::new(40, 2, 0);
        assert_eq!(find(&d, from, off), None);
        assert_eq!(find(&d, off, off), None);
        assert!(d.find_path(Facet::Trammel, from, far, 5).is_err());
    }
}
