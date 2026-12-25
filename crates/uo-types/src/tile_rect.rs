//! A rectangle of tiles.

/// A rectangle of tiles, its edges included.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileRect {
    /// Westernmost X coordinate.
    pub min_x: u16,
    /// Northernmost Y coordinate.
    pub min_y: u16,
    /// Easternmost X coordinate.
    pub max_x: u16,
    /// Southernmost Y coordinate.
    pub max_y: u16,
}

impl TileRect {
    /// The rectangle with these two opposite corners, whichever they are.
    #[must_use]
    pub const fn new(x1: u16, y1: u16, x2: u16, y2: u16) -> Self {
        let (min_x, max_x) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
        let (min_y, max_y) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };
        Self {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    /// The rectangle whose west, north, east and south edges are `edges`. `None` when two are the
    /// wrong way round.
    #[must_use]
    pub const fn from_edges([west, north, east, south]: [u16; 4]) -> Option<Self> {
        if west > east || north > south {
            return None;
        }
        Some(Self::new(west, north, east, south))
    }

    /// Its west, north, east and south edges.
    #[must_use]
    pub const fn edges(self) -> [u16; 4] {
        [self.min_x, self.min_y, self.max_x, self.max_y]
    }

    /// Whether the tile `(x, y)` lies in it.
    #[must_use]
    pub const fn contains(self, x: u16, y: u16) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    /// Whether a tile of it lies in `other` or right beside one of it, not across a corner: one
    /// steps straight from one to the other.
    #[must_use]
    pub const fn touches(self, other: Self) -> bool {
        // How far apart they lie along each axis: 0 where they share a column or a row.
        let across = gap(self.min_x, self.max_x, other.min_x, other.max_x);
        let along = gap(self.min_y, self.max_y, other.min_y, other.max_y);
        across + along <= 1
    }
}

/// The steps from the span `a_min..=a_max` to `b_min..=b_max`; 0 where they overlap.
const fn gap(a_min: u16, a_max: u16, b_min: u16, b_max: u16) -> u32 {
    if b_min > a_max {
        (b_min - a_max) as u32
    } else if a_min > b_max {
        (a_min - b_max) as u32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rectangle_holds_its_edges_and_touches_what_one_steps_to_from_it() {
        let room = TileRect::new(20, 30, 10, 15);
        assert_eq!(room.edges(), [10, 15, 20, 30]);
        assert_eq!(TileRect::from_edges(room.edges()), Some(room));
        assert_eq!(TileRect::from_edges([20, 15, 10, 30]), None);
        assert!(room.contains(10, 30) && !room.contains(9, 30) && !room.contains(10, 31));

        let touches = |x1, y1, x2, y2| {
            let other = TileRect::new(x1, y1, x2, y2);
            assert_eq!(room.touches(other), other.touches(room));
            room.touches(other)
        };
        assert!(touches(15, 20, 40, 22), "through its edge");
        assert!(touches(12, 16, 13, 17), "within it");
        assert!(touches(21, 20, 40, 22), "beside it");
        assert!(!touches(22, 20, 40, 22), "a wall between");
        assert!(!touches(21, 31, 40, 40), "across a corner");
        assert!(touches(0, 0, u16::MAX, u16::MAX));
        assert!(!touches(u16::MAX, u16::MAX, u16::MAX, u16::MAX));
    }
}
