//! Movement physics: the Z a mobile lands on when it steps, and whether it fits there.
//!
//! This is a faithful port of the UOnyx resolvers (`uo_data.c`: `load_walk_objects`,
//! `calculate_new_z`, `try_direction`, `uo_data_resolve_step`, `uo_data_top_z`,
//! `uo_data_walk_height`). Everything here is pure: callers describe a tile with a list of
//! [`WalkObject`]s (see [`crate::ClientData`]) and no I/O takes place.

use uo_types::{Direction, Point3D};

use crate::matter::Body;

/// Largest height a single step may climb.
pub const MAX_STEP_HEIGHT: i32 = 2;
/// Vertical room a mobile needs above the surface it stands on.
pub const MOBILE_HEIGHT: i32 = 16;
/// How high above its feet a leaping mobile draws them up: what ends below that is leapt over.
pub const LEAP_CLEARANCE: i32 = 10;

/// The object occupies space a mobile cannot share.
const WALK_BLOCK: u8 = Body::BLOCK;
/// The object can be stood on at full height.
const WALK_SURFACE: u8 = Body::SURFACE;
/// The object can be stood on at half its height (stairs, raised floors).
const WALK_BRIDGE: u8 = Body::BRIDGE;

/// Result of trying to walk one tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    /// The step was taken. `direction` differs from the requested one when a diagonal step
    /// was blocked at a corner and the mobile slid along the open side instead.
    Stepped {
        /// Tile and Z the mobile now stands on.
        position: Point3D,
        /// Direction actually walked.
        direction: Direction,
    },
    /// The step was refused: the target is off the map, offers no surface within stepping
    /// height, or lacks the headroom a mobile needs.
    Blocked,
}

impl StepOutcome {
    /// The landing position, or `None` when the step was blocked.
    #[must_use]
    pub fn position(&self) -> Option<Point3D> {
        match self {
            Self::Stepped { position, .. } => Some(*position),
            Self::Blocked => None,
        }
    }

    /// Whether the step was taken.
    #[must_use]
    pub fn is_stepped(&self) -> bool {
        matches!(self, Self::Stepped { .. })
    }

    /// Whether the step was refused.
    #[must_use]
    pub fn is_blocked(&self) -> bool {
        matches!(self, Self::Blocked)
    }
}

/// Everything about one tile that matters to movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WalkObject {
    flags: u8,
    base_z: i32,
    walk_z: i32,
    height: i32,
    corners: [i32; 4],
}

impl WalkObject {
    /// The land of a tile. `corners` are the heights of the neighbouring tiles in the order
    /// `[north-west, north-east, south-east, south-west]`; `walkable` is `false` for
    /// impassable or wet land.
    pub(crate) fn land(corners: [i32; 4], walkable: bool) -> Self {
        let min_z = corners.iter().copied().fold(corners[0], i32::min);
        let average_z = land_average_z(&corners);
        Self {
            flags: WALK_BLOCK
                | if walkable {
                    WALK_SURFACE | WALK_BRIDGE
                } else {
                    0
                },
            base_z: min_z,
            walk_z: average_z,
            height: average_z - min_z,
            corners,
        }
    }

    /// The land of a tile that has none ([`crate::LandCell::is_void`]): nothing to stand on, and
    /// nothing in the way.
    pub(crate) const fn void() -> Self {
        Self {
            flags: 0,
            base_z: 0,
            walk_z: 0,
            height: 0,
            corners: [0; 4],
        }
    }

    /// A thing resting at `base_z`.
    pub(crate) fn piece(base_z: i32, body: Body) -> Self {
        let mut height = i32::from(body.height);
        // A mobile cannot walk through a solid thing even when it has no height.
        if body.has(Body::SOLID) && height == 0 {
            height = MOBILE_HEIGHT;
        }
        let stood_on = if body.has(Body::BRIDGE) {
            height / 2
        } else {
            height
        };
        Self {
            flags: body.walk_bits(),
            base_z,
            walk_z: base_z + stood_on,
            height,
            corners: [0; 4],
        }
    }

    /// Whether a mobile can stand on the object.
    pub(crate) fn is_walkable(&self) -> bool {
        self.flags & (WALK_SURFACE | WALK_BRIDGE) != 0
    }
}

/// Height of the land edge a step in `direction` leaves through: the average of the two
/// corners of that edge for cardinal steps, the single corner for diagonal ones.
#[must_use]
pub fn land_direction_z(corners: &[i32; 4], direction: Direction) -> i32 {
    let direction = direction as u8;
    let half = usize::from(direction >> 1);
    let first = (half + 1) & 3;
    if direction & 1 != 0 {
        corners[first]
    } else {
        (corners[first] + corners[half]) / 2
    }
}

/// Average height of a tile: the mean of the two corners whose diagonal varies least.
#[must_use]
pub fn land_average_z(corners: &[i32; 4]) -> i32 {
    if (corners[0] - corners[2]).abs() <= (corners[1] - corners[3]).abs() {
        (corners[0] + corners[2]) / 2
    } else {
        (corners[1] + corners[3]) / 2
    }
}

/// Whether the objects on a tile leave a mobile standing at `floor_z` without room. A thing ends
/// where it is stood on, so a stair ends halfway up: the client says so too, and a flight is laid
/// with each step on the middle of the block under it.
fn headroom_blocked(objects: &[WalkObject], floor_z: i32, skip: usize) -> bool {
    objects.iter().enumerate().any(|(index, other)| {
        index != skip
            && other.flags & WALK_BLOCK != 0
            && other.base_z < floor_z + MOBILE_HEIGHT
            && other.walk_z > floor_z
    })
}

/// Whether a mobile that leaps from `feet_z` passes over the tile `objects` describe: nothing
/// solid stands between its drawn-up feet and its head. The land, which comes first, is solid all
/// the way down; where there is none ([`WalkObject::void`]) nothing is.
pub(crate) fn leap_clears(objects: &[WalkObject], feet_z: i32) -> bool {
    !objects.iter().enumerate().any(|(index, object)| {
        object.flags & WALK_BLOCK != 0
            && (index == 0 || object.base_z < feet_z + MOBILE_HEIGHT)
            && object.base_z + object.height > feet_z + LEAP_CLEARANCE
    })
}

/// The Z a mobile standing at `current_z` lands on when it steps onto the tile described by
/// `target`, or `None` when the tile cannot be entered. `current` describes the tile the mobile
/// leaves and `direction` the step.
pub(crate) fn calculate_new_z(
    current: &[WalkObject],
    target: &[WalkObject],
    current_z: i32,
    direction: Direction,
) -> Option<i32> {
    // Highest surface the step may reach: one step above the mobile, or higher when the
    // mobile leaves across a slope or from a stair.
    let mut max_z = current_z + MAX_STEP_HEIGHT;
    for (index, object) in current.iter().enumerate() {
        if index == 0
            && object.walk_z <= current_z
            && object
                .corners
                .iter()
                .any(|&corner| corner != object.corners[0])
        {
            let top = land_direction_z(&object.corners, direction) + MAX_STEP_HEIGHT;
            max_z = max_z.max(top);
        }
        if object.flags & WALK_BRIDGE == 0 || object.walk_z != current_z {
            continue;
        }
        max_z = max_z.max(object.base_z + object.height + MAX_STEP_HEIGHT);
    }

    let mut best: Option<i32> = None;
    for (index, candidate) in target.iter().enumerate() {
        if !candidate.is_walkable()
            || !(i8::MIN as i32..=i8::MAX as i32).contains(&candidate.walk_z)
        {
            continue;
        }
        // Stairs are entered from their base, everything else from the height it is stood on.
        let reachable = if candidate.flags & WALK_BRIDGE != 0 {
            candidate.base_z <= max_z
        } else {
            candidate.walk_z <= max_z
        };
        if !reachable || headroom_blocked(target, candidate.walk_z, index) {
            continue;
        }
        let better = match best {
            None => true,
            Some(best_z) => {
                (candidate.walk_z - current_z).abs() < (best_z - current_z).abs()
                    || ((candidate.walk_z - current_z).abs() == (best_z - current_z).abs()
                        && candidate.walk_z < best_z)
            }
        };
        if better {
            best = Some(candidate.walk_z);
        }
    }
    best
}

/// Highest surface on a tile that a mobile can stand on, or `None` when there is none.
pub(crate) fn top_z(objects: &[WalkObject]) -> Option<i32> {
    let mut highest: Option<i32> = None;
    for (index, candidate) in objects.iter().enumerate() {
        if !candidate.is_walkable()
            || !(i8::MIN as i32..=i8::MAX as i32).contains(&candidate.walk_z)
        {
            continue;
        }
        if highest.is_some_and(|highest| candidate.walk_z <= highest)
            || headroom_blocked(objects, candidate.walk_z, index)
        {
            continue;
        }
        highest = Some(candidate.walk_z);
    }
    highest
}

/// Surface a mobile falling onto a tile from `current_z` would land on: the highest walkable
/// surface within one step of `current_z` that has headroom, or `None` when there is none.
pub(crate) fn walk_height(objects: &[WalkObject], current_z: i32) -> Option<i32> {
    objects
        .iter()
        .enumerate()
        .filter(|(_, candidate)| {
            candidate.is_walkable()
                && (i8::MIN as i32..=i8::MAX as i32).contains(&candidate.walk_z)
                && (candidate.walk_z - current_z).abs() <= MAX_STEP_HEIGHT
        })
        .filter(|&(index, candidate)| !headroom_blocked(objects, candidate.walk_z, index))
        .map(|(_, candidate)| candidate.walk_z)
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matter::{Form, Shape};

    /// The flight every house of Rafdonia has, with the heights the client gives its art: blocks
    /// 10 high, stood on at 5, and steps 5 high.
    #[test]
    fn a_flight_of_stairs_on_blocks_is_climbed_and_come_down() {
        let step = |z, height| {
            let form = Form::Step;
            WalkObject::piece(z, Shape { form, height }.into())
        };
        let flat = || vec![WalkObject::land([0; 4], true)];
        let mut tiles = vec![flat()];
        for rise in 0..4 {
            let mut tile = flat();
            tile.extend((0..rise).map(|block| step(block * 5, 10)));
            tile.push(step(rise * 5, 5));
            tiles.push(tile);
        }
        let floor = Shape {
            form: Form::Slab,
            height: 0,
        };
        tiles.push(vec![
            WalkObject::land([0; 4], true),
            WalkObject::piece(20, floor.into()),
        ]);

        let (mut z, mut way) = (0, vec![0]);
        for pair in tiles.windows(2) {
            let Some(next) = calculate_new_z(&pair[0], &pair[1], z, Direction::East) else {
                panic!("stopped at {z} after {way:?}");
            };
            z = next;
            way.push(z);
        }
        assert_eq!(way, [0, 2, 7, 12, 17, 20]);
        for pair in tiles.windows(2).rev() {
            let Some(next) = calculate_new_z(&pair[1], &pair[0], z, Direction::West) else {
                panic!("cannot come down from {z}");
            };
            way.pop();
            z = next;
            assert_eq!(Some(&z), way.last());
        }
    }
}
