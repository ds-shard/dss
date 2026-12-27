//! UOHD v1 sub-tile movement (RFC-0031 §1–§3, accepted slice): a 22×22 grid of fine units
//! inside each tile, the shard's mode, and the step arithmetic the client predicts with.
//!
//! One fine unit is one screen pixel on the 44×44 tile diamond. A spot inside a tile is an
//! offset `x, y` in `-11..=10` from the tile centre. Everything here is integer arithmetic,
//! so a step resolves the same on every machine (RFC-0008).

use crate::Direction;

/// Fine units across one tile.
pub const FINE_UNITS_PER_TILE: u8 = 22;

/// Half a tile, the sub-tile step GUO sends ("Prefer sub-tile walking").
pub const FINE_HALF_TILE: u8 = FINE_UNITS_PER_TILE / 2;

/// Fine facings, clockwise from north; the legacy direction is `facing >> 1`.
pub const FINE_FACINGS: u8 = 16;

/// How the shard speaks UOHD v1, for every game session (`uohd` in `uo-server.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UohdMode {
    /// Classic framing; vanilla ClassicUO, notatree-cuo and GUO play as before.
    #[default]
    Off,
    /// UOHD v1 framing, and the policy allows whole-tile steps only.
    WholeTiles,
    /// UOHD v1 framing, and the policy allows sub-tile steps of 1 to 22 units.
    SubTiles,
}

impl UohdMode {
    /// Whether sessions use the UOHD v1 packet layouts.
    #[must_use]
    pub const fn enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// Whether the movement policy allows steps shorter than a tile.
    #[must_use]
    pub const fn sub_tiles(self) -> bool {
        matches!(self, Self::SubTiles)
    }

    /// Parses the config spelling: `off`, `whole-tiles` or `sub-tiles`.
    #[must_use]
    pub fn from_config(text: &str) -> Option<Self> {
        match text {
            "off" => Some(Self::Off),
            "whole-tiles" => Some(Self::WholeTiles),
            "sub-tiles" => Some(Self::SubTiles),
            _ => None,
        }
    }
}

/// A spot inside a tile, in fine units from its centre; each axis in `-11..=10`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SubTile {
    /// East-west offset.
    pub x: i8,
    /// North-south offset.
    pub y: i8,
}

impl SubTile {
    /// The tile centre, where every teleport and login puts a mobile.
    pub const CENTRE: Self = Self { x: 0, y: 0 };

    /// Whether both offsets lie inside the tile.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        axis_valid(self.x) && axis_valid(self.y)
    }
}

const fn axis_valid(offset: i8) -> bool {
    offset >= -(FINE_HALF_TILE as i8) && offset < FINE_HALF_TILE as i8
}

/// The fine facing of a legacy direction (even facings only).
#[must_use]
pub const fn fine_facing(direction: Direction) -> u8 {
    direction as u8 * 2
}

/// Moves one axis by `delta` fine units (`|delta| <= 22`) from `offset`, as GUO's
/// `UohdMovement.AdvanceAxis` does: the tile change (`-1`, `0` or `+1`) and the new offset.
#[must_use]
pub const fn advance_axis(offset: i8, delta: i8) -> (i8, i8) {
    let next = offset as i16 + delta as i16;
    let half = FINE_HALF_TILE as i16;
    let units = FINE_UNITS_PER_TILE as i16;
    if next >= half {
        (1, (next - units) as i8)
    } else if next < -half {
        (-1, (next + units) as i8)
    } else {
        (0, next as i8)
    }
}

/// Where a step of `units` (1 to 22) toward `direction` from `from` lands: the tile change on
/// each axis and the new spot. A diagonal step moves `units` on both axes, so it can cross
/// only one tile edge and change the tile toward a cardinal direction.
#[must_use]
pub const fn fine_step(from: SubTile, direction: Direction, units: u8) -> ((i8, i8), SubTile) {
    let (dx, dy) = direction.delta();
    let step = units as i8;
    let (tx, x) = advance_axis(from.x, dx * step);
    let (ty, y) = advance_axis(from.y, dy * step);
    ((tx, ty), SubTile { x, y })
}

/// The direction of a one-tile change `(dx, dy)`, or `None` when the tile stays.
#[must_use]
pub const fn direction_of(delta: (i8, i8)) -> Option<Direction> {
    Some(match delta {
        (0, -1) => Direction::North,
        (1, -1) => Direction::Right,
        (1, 0) => Direction::East,
        (1, 1) => Direction::Down,
        (0, 1) => Direction::South,
        (-1, 1) => Direction::Left,
        (-1, 0) => Direction::West,
        (-1, -1) => Direction::Up,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_steps_cross_the_tile_edge_like_guo() {
        // From the centre, east 11 reaches the edge and wraps to -11 on the next tile.
        assert_eq!(advance_axis(0, 11), (1, -11));
        assert_eq!(advance_axis(-11, 11), (0, 0));
        assert_eq!(advance_axis(0, -11), (0, -11));
        assert_eq!(advance_axis(-11, -11), (-1, 0));
        // A whole tile keeps the offset.
        assert_eq!(advance_axis(5, 22), (1, 5));
        assert_eq!(advance_axis(-11, -22), (-1, -11));
    }

    #[test]
    fn a_diagonal_step_can_cross_one_edge() {
        let from = SubTile { x: -11, y: 0 };
        let (tiles, to) = fine_step(from, Direction::Right, 11);
        assert_eq!(tiles, (0, 0), "x reaches the centre, y the north edge");
        assert_eq!(to, SubTile { x: 0, y: -11 });
        let (tiles, to) = fine_step(to, Direction::Right, 11);
        assert_eq!(tiles, (1, -1), "both edges at once");
        assert_eq!(to, SubTile { x: -11, y: 0 });
        let (tiles, _) = fine_step(SubTile { x: 0, y: -11 }, Direction::Right, 11);
        assert_eq!(direction_of(tiles), Some(Direction::Right));
        let (tiles, _) = fine_step(SubTile { x: 0, y: 0 }, Direction::Right, 11);
        assert_eq!(direction_of(tiles), Some(Direction::East));
    }

    #[test]
    fn every_step_lands_inside_a_tile() {
        for x in -11..=10_i8 {
            for units in 1..=FINE_UNITS_PER_TILE {
                for direction in 0..8 {
                    let (direction, _) = Direction::from_wire(direction);
                    let (tiles, to) = fine_step(SubTile { x, y: -1 - x }, direction, units);
                    assert!(to.is_valid(), "{x} {units} {direction:?} -> {to:?}");
                    assert!(tiles.0.abs() <= 1 && tiles.1.abs() <= 1);
                }
            }
        }
    }

    #[test]
    fn config_spellings() {
        assert_eq!(UohdMode::from_config("sub-tiles"), Some(UohdMode::SubTiles));
        assert_eq!(
            UohdMode::from_config("whole-tiles"),
            Some(UohdMode::WholeTiles)
        );
        assert_eq!(UohdMode::from_config("off"), Some(UohdMode::Off));
        assert_eq!(UohdMode::from_config("on"), None);
        assert!(!UohdMode::Off.enabled());
        assert!(UohdMode::WholeTiles.enabled() && !UohdMode::WholeTiles.sub_tiles());
        assert_eq!(fine_facing(Direction::West), 12);
    }
}
