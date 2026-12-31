//! 16x16-tile spatial grid: the index behind range and area-of-interest queries.
//!
//! [`SpatialGrid`] is a pure index. It records *where* every positioned entity is, keyed by
//! facet and cell, so a range query visits only the cells overlapping the search square
//! instead of scanning every entity. [`EcsrWorld`](crate::world::EcsrWorld) owns one grid as a
//! [`SharedGrid`] and Flecs observers keep it in sync with the components that place an
//! entity (`Position`, `(InFacet, _)`, the parent relations, an offline character); nothing
//! else writes to it but a despawn (RFC-0033 §4.2). Entities inside containers or held on a
//! cursor carry no position and are therefore never indexed.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;

use uo_types::{Facet, Point3D, Serial};

/// Side length, in tiles, of one [`SpatialGrid`] cell.
pub const CELL_SIZE: u16 = 16;

/// One 16x16-tile cell of a facet: the key under which entities are bucketed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct GridCell {
    /// Facet the cell belongs to.
    pub facet: Facet,
    /// Cell column: `pos.x / CELL_SIZE`.
    pub x: u16,
    /// Cell row: `pos.y / CELL_SIZE`.
    pub y: u16,
}

impl GridCell {
    /// The cell that contains `pos` in `facet`.
    #[must_use]
    pub const fn of(facet: Facet, pos: Point3D) -> Self {
        Self {
            facet,
            x: pos.x / CELL_SIZE,
            y: pos.y / CELL_SIZE,
        }
    }
}

// `Facet` is not `Ord`, so cells are ordered by numeric facet id, then column, then row.
impl Ord for GridCell {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.facet.id(), self.x, self.y).cmp(&(other.facet.id(), other.x, other.y))
    }
}

impl PartialOrd for GridCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Which range queries an indexed entity answers: mobile-only, item-only, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GridKind {
    /// Carries `MobileTag`.
    Mobile,
    /// Carries `ItemTag`.
    Item,
}

/// What the grid remembers about one indexed entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridEntry {
    /// Mobile or item.
    pub kind: GridKind,
    /// Tile the entity stands on.
    pub pos: Point3D,
}

/// What bars each barred tile of a facet, by its column and row, and the Z each lies at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bars {
    tiles: BTreeMap<(u16, u16), BTreeMap<Serial, i8>>,
    /// How many barred tiles each square of [`BARS_SQUARE`] by as many has. In a city most lines
    /// of sight go by no door, and learn so a square at a time (issue #621).
    squares: BTreeMap<(u16, u16), u16>,
}

/// The side of a square of [`Bars::squares`], in tiles.
const BARS_SQUARE: u16 = 8;

/// The square of [`Bars::squares`] the tile `(x, y)` lies in.
const fn square_of((x, y): (u16, u16)) -> (u16, u16) {
    (x / BARS_SQUARE, y / BARS_SQUARE)
}

/// How high a body stands. Two things that far apart on a tile are on two storeys: a door bars
/// nobody on the one above it.
pub(crate) const BODY_HEIGHT: u8 = 16;

impl Bars {
    /// Whether nothing is barred on this facet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Those of `tiles` that something bars, whatever its Z.
    pub fn barred_among(
        &self,
        tiles: impl IntoIterator<Item = (u16, u16)>,
    ) -> impl Iterator<Item = (u16, u16)> {
        let mut here = None;
        tiles.into_iter().filter(move |&tile| {
            let square = square_of(tile);
            let any = match here {
                Some((known, any)) if known == square => any,
                _ => self.squares.contains_key(&square),
            };
            here = Some((square, any));
            any && self.tiles.contains_key(&tile)
        })
    }

    /// `serial` bars the tile of `at` from now on.
    fn add(&mut self, serial: Serial, at: Point3D) {
        let tile = (at.x, at.y);
        let here = self.tiles.entry(tile).or_default();
        if here.is_empty() {
            *self.squares.entry(square_of(tile)).or_default() += 1;
        }
        here.insert(serial, at.z);
    }

    /// `serial` bars the tile of `at` no longer.
    fn remove(&mut self, serial: Serial, at: Point3D) {
        let tile = (at.x, at.y);
        let Some(here) = self.tiles.get_mut(&tile) else {
            return;
        };
        here.remove(&serial);
        if !here.is_empty() {
            return;
        }
        self.tiles.remove(&tile);
        let square = square_of(tile);
        if let Some(count) = self.squares.get_mut(&square) {
            *count -= 1;
            if *count == 0 {
                self.squares.remove(&square);
            }
        }
    }

    /// What keeps a body from standing at `at`, if anything does: the lowest serial.
    #[must_use]
    pub fn at(&self, at: Point3D) -> Option<Serial> {
        self.between(at, at.z)
    }

    /// What bars the tile of `at` anywhere from its Z to `z`: the lowest serial.
    #[must_use]
    pub fn between(&self, at: Point3D, z: i8) -> Option<Serial> {
        let (low, high) = (at.z.min(z), at.z.max(z));
        let bars = |bar: i8| {
            let near = bar.clamp(low, high);
            bar.abs_diff(near) < BODY_HEIGHT
        };
        let mut here = self.tiles.get(&(at.x, at.y))?.iter();
        here.find(|&(_, &bar)| bars(bar)).map(|(&bar, _)| bar)
    }
}

/// Entities of one cell, sorted by serial.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Cell {
    entries: BTreeMap<Serial, GridEntry>,
}

/// Index of every positioned entity, bucketed by [`GridCell`].
///
/// Insertion, removal and moves are O(log n); a range query costs
/// O(overlapping cells + matches) instead of O(entities).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpatialGrid {
    cells: BTreeMap<GridCell, Cell>,
    cell_of: BTreeMap<Serial, GridCell>,
    /// What bars each barred tile, by its column and row, facet by facet: a floor of the Labyrinth
    /// is searched for ways by the thousand, and does not pay for the doors of the city.
    bars: BTreeMap<u8, Bars>,
    bar_of: BTreeMap<Serial, (u8, Point3D)>,
}

impl SpatialGrid {
    /// Creates an empty grid.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cells: BTreeMap::new(),
            cell_of: BTreeMap::new(),
            bars: BTreeMap::new(),
            bar_of: BTreeMap::new(),
        }
    }

    /// Number of indexed entities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cell_of.len()
    }

    /// `true` when no entity is indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cell_of.is_empty()
    }

    /// Number of cells holding at least one entity. Cells are pruned when they empty out.
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// Indexes (or moves) `serial` to `pos` in `facet`. Calling this for an entity already in
    /// the same cell only refreshes its entry.
    pub fn insert(&mut self, serial: Serial, kind: GridKind, facet: Facet, pos: Point3D) {
        let cell = GridCell::of(facet, pos);
        if self.cell_of.get(&serial) != Some(&cell) {
            self.remove(serial);
            self.cell_of.insert(serial, cell);
        }
        self.cells
            .entry(cell)
            .or_default()
            .entries
            .insert(serial, GridEntry { kind, pos });
    }

    /// Removes `serial` from the grid. Returns `true` if it was indexed.
    pub fn remove(&mut self, serial: Serial) -> bool {
        let Some(cell) = self.cell_of.remove(&serial) else {
            return false;
        };
        let mut prune = false;
        if let Some(bucket) = self.cells.get_mut(&cell) {
            bucket.entries.remove(&serial);
            prune = bucket.entries.is_empty();
        }
        if prune {
            self.cells.remove(&cell);
        }
        true
    }

    /// `serial` bars the tile at `place`, or none.
    pub fn bar(&mut self, serial: Serial, place: Option<(Facet, Point3D)>) {
        let place = place.map(|(facet, at)| (facet.id(), at));
        let was = match place {
            Some(place) => self.bar_of.insert(serial, place),
            None => self.bar_of.remove(&serial),
        };
        if was == place {
            return;
        }
        if let Some((facet, at)) = was
            && let Some(bars) = self.bars.get_mut(&facet)
        {
            bars.remove(serial, at);
            if bars.is_empty() {
                self.bars.remove(&facet);
            }
        }
        if let Some((facet, at)) = place {
            self.bars.entry(facet).or_default().add(serial, at);
        }
    }

    /// See [`Bars::at`].
    #[must_use]
    pub fn bar_at(&self, facet: Facet, at: Point3D) -> Option<Serial> {
        self.bars.get(&facet.id())?.at(at)
    }

    /// The barred tiles of `facet`, by column, then by row.
    pub fn bars(&self, facet: Facet) -> impl Iterator<Item = (u16, u16)> + '_ {
        let here = self.bars.get(&facet.id()).into_iter();
        here.flat_map(|bars| bars.tiles.keys().copied())
    }

    /// Returns `true` if `serial` is indexed.
    #[must_use]
    pub fn contains(&self, serial: Serial) -> bool {
        self.cell_of.contains_key(&serial)
    }

    /// Cell `serial` is indexed in, if any.
    #[must_use]
    pub fn cell_of(&self, serial: Serial) -> Option<GridCell> {
        self.cell_of.get(&serial).copied()
    }

    /// Kind and tile of `serial`, if it is indexed.
    #[must_use]
    pub fn entry_of(&self, serial: Serial) -> Option<GridEntry> {
        let cell = self.cell_of.get(&serial)?;
        self.cells.get(cell)?.entries.get(&serial).copied()
    }

    /// Every indexed entity with its entry, ordered by cell, then by serial.
    pub fn iter(&self) -> impl Iterator<Item = (Serial, GridEntry)> + '_ {
        self.cells
            .values()
            .flat_map(|bucket| bucket.entries.iter())
            .map(|(&serial, &entry)| (serial, entry))
    }

    /// Mobiles within Chebyshev `range` tiles of `center` in `facet`, sorted by serial.
    #[must_use]
    pub fn mobiles_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.query(facet, center, range, Some(GridKind::Mobile))
    }

    /// Items within Chebyshev `range` tiles of `center` in `facet`, sorted by serial.
    #[must_use]
    pub fn items_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.query(facet, center, range, Some(GridKind::Item))
    }

    /// Mobiles and items within Chebyshev `range` tiles of `center` in `facet`, sorted by serial.
    #[must_use]
    pub fn entities_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.query(facet, center, range, None)
    }

    /// Collects entities of `kind` (`None` = every kind) inside the search square.
    fn query(
        &self,
        facet: Facet,
        center: Point3D,
        range: u16,
        kind: Option<GridKind>,
    ) -> Vec<Serial> {
        let mut out = Vec::new();
        let mut visit = |bucket: &Cell| {
            for (&serial, &entry) in &bucket.entries {
                let wanted = kind.is_none_or(|k| k == entry.kind);
                if wanted && entry.pos.chebyshev_distance(center) <= range {
                    out.push(serial);
                }
            }
        };
        let (x0, y0, x1, y1) = covering_rect(center, range);

        // Probe the rectangle cell by cell while it is small; for huge ranges walk the
        // facet's occupied cells once instead of touching millions of empty cells.
        let rect_cells = usize::from(x1 - x0 + 1) * usize::from(y1 - y0 + 1);
        if rect_cells <= self.cells.len() {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    if let Some(bucket) = self.cells.get(&GridCell { facet, x, y }) {
                        visit(bucket);
                    }
                }
            }
        } else {
            let first = GridCell { facet, x: 0, y: 0 };
            let last = GridCell {
                facet,
                x: u16::MAX,
                y: u16::MAX,
            };
            for (cell, bucket) in self.cells.range(first..=last) {
                if (x0..=x1).contains(&cell.x) && (y0..=y1).contains(&cell.y) {
                    visit(bucket);
                }
            }
        }
        out.sort_unstable();
        out
    }
}

/// The world's [`SpatialGrid`], shared with the Flecs observers that keep it current.
///
/// Readers get the same answers as from a [`SpatialGrid`]; each call borrows the grid only for
/// its own duration, so a caller can mutate the world while it walks a result. Writes happen
/// only inside observer callbacks and a despawn, never while a read is in progress (the world
/// is single-threaded and no read calls back into Flecs).
#[derive(Default)]
pub struct SharedGrid(Rc<RefCell<SpatialGrid>>);

impl SharedGrid {
    /// Creates an empty grid.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Another handle on the same grid, for an observer closure.
    pub(crate) fn share(&self) -> Self {
        Self(Rc::clone(&self.0))
    }

    /// Runs `f` on the grid for writing.
    pub(crate) fn update<R>(&self, f: impl FnOnce(&mut SpatialGrid) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }

    /// A copy of the whole grid as it is now.
    #[must_use]
    pub fn to_grid(&self) -> SpatialGrid {
        self.0.borrow().clone()
    }

    /// See [`SpatialGrid::len`].
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// See [`SpatialGrid::is_empty`].
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    /// See [`SpatialGrid::cell_count`].
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.0.borrow().cell_count()
    }

    /// See [`SpatialGrid::contains`].
    #[must_use]
    pub fn contains(&self, serial: Serial) -> bool {
        self.0.borrow().contains(serial)
    }

    /// See [`SpatialGrid::bar_at`].
    #[must_use]
    pub fn bar_at(&self, facet: Facet, at: Point3D) -> Option<Serial> {
        self.0.borrow().bar_at(facet, at)
    }

    /// What `look` makes of the bars of `facet`, for whoever asks about many tiles at once.
    pub fn with_bars<R>(&self, facet: Facet, look: impl FnOnce(&Bars) -> R) -> R {
        let grid = self.0.borrow();
        let none = Bars::default();
        look(grid.bars.get(&facet.id()).unwrap_or(&none))
    }

    /// See [`SpatialGrid::bars`].
    #[must_use]
    pub fn bars(&self, facet: Facet) -> BTreeSet<(u16, u16)> {
        self.0.borrow().bars(facet).collect()
    }

    /// See [`SpatialGrid::cell_of`].
    #[must_use]
    pub fn cell_of(&self, serial: Serial) -> Option<GridCell> {
        self.0.borrow().cell_of(serial)
    }

    /// See [`SpatialGrid::entry_of`].
    #[must_use]
    pub fn entry_of(&self, serial: Serial) -> Option<GridEntry> {
        self.0.borrow().entry_of(serial)
    }

    /// See [`SpatialGrid::mobiles_in_range`].
    #[must_use]
    pub fn mobiles_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.0.borrow().mobiles_in_range(facet, center, range)
    }

    /// See [`SpatialGrid::items_in_range`].
    #[must_use]
    pub fn items_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.0.borrow().items_in_range(facet, center, range)
    }

    /// See [`SpatialGrid::entities_in_range`].
    #[must_use]
    pub fn entities_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.0.borrow().entities_in_range(facet, center, range)
    }
}

impl PartialEq for SharedGrid {
    fn eq(&self, other: &Self) -> bool {
        *self.0.borrow() == *other.0.borrow()
    }
}

impl Eq for SharedGrid {}

impl fmt::Debug for SharedGrid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.borrow().fmt(f)
    }
}

/// Inclusive cell rectangle covering the square of Chebyshev `range` around `center`.
fn covering_rect(center: Point3D, range: u16) -> (u16, u16, u16, u16) {
    let lo_x = center.x.saturating_sub(range) / CELL_SIZE;
    let lo_y = center.y.saturating_sub(range) / CELL_SIZE;
    let hi = |value: u16| (u32::from(value) + u32::from(range)).min(u32::from(u16::MAX));
    let hi_x = (hi(center.x) / u32::from(CELL_SIZE)) as u16;
    let hi_y = (hi(center.y) / u32::from(CELL_SIZE)) as u16;
    (lo_x, lo_y, hi_x, hi_y)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const F: Facet = Facet::Felucca;
    const T: Facet = Facet::Trammel;

    #[test]
    fn cells_are_16_tiles_wide() {
        assert_eq!(CELL_SIZE, 16);
        assert_eq!(
            GridCell::of(F, Point3D::new(0, 0, 0)),
            GridCell {
                facet: F,
                x: 0,
                y: 0
            }
        );
        assert_eq!(
            GridCell::of(F, Point3D::new(15, 15, 0)),
            GridCell {
                facet: F,
                x: 0,
                y: 0
            }
        );
        assert_eq!(
            GridCell::of(F, Point3D::new(16, 15, 0)),
            GridCell {
                facet: F,
                x: 1,
                y: 0
            }
        );
        assert_eq!(
            GridCell::of(F, Point3D::new(15, 16, 0)),
            GridCell {
                facet: F,
                x: 0,
                y: 1
            }
        );
        assert_eq!(GridCell::of(F, Point3D::new(u16::MAX, u16::MAX, 0)).x, 4095);
    }

    #[test]
    fn cells_order_by_facet_then_column_then_row() {
        let mut cells = vec![
            GridCell::of(F, Point3D::new(16, 0, 0)),
            GridCell::of(F, Point3D::new(0, 16, 0)),
            GridCell::of(T, Point3D::new(0, 0, 0)),
            GridCell::of(F, Point3D::new(0, 0, 0)),
        ];
        cells.sort_unstable();
        assert_eq!(
            cells,
            vec![
                GridCell {
                    facet: F,
                    x: 0,
                    y: 0
                },
                GridCell {
                    facet: F,
                    x: 0,
                    y: 1
                },
                GridCell {
                    facet: F,
                    x: 1,
                    y: 0
                },
                GridCell {
                    facet: T,
                    x: 0,
                    y: 0
                },
            ]
        );
    }

    #[test]
    fn range_query_crosses_cell_borders_and_is_sorted() {
        let mut grid = SpatialGrid::new();
        let a = Serial::new(0x4000_0005);
        let b = Serial::new(0x4000_0002);
        let c = Serial::new(0x4000_0009);
        let d = Serial::new(0x4000_0001);
        let far = Serial::new(0x4000_0003);
        // Four entities in the four cells around the (16, 16) corner, one just too far.
        grid.insert(a, GridKind::Item, F, Point3D::new(15, 15, 0));
        grid.insert(b, GridKind::Item, F, Point3D::new(16, 15, 0));
        grid.insert(c, GridKind::Item, F, Point3D::new(15, 16, 0));
        grid.insert(d, GridKind::Item, F, Point3D::new(17, 17, 0));
        grid.insert(far, GridKind::Item, F, Point3D::new(18, 18, 0));

        let center = Point3D::new(15, 15, 0);
        assert_eq!(grid.items_in_range(F, center, 2), vec![d, b, a, c]);
        assert_eq!(grid.items_in_range(F, center, 0), vec![a]);
        assert_eq!(
            grid.items_in_range(F, center, u16::MAX),
            vec![d, b, far, a, c]
        );
    }

    #[test]
    fn range_query_is_scoped_to_one_facet() {
        let mut grid = SpatialGrid::new();
        let felucca = Serial::new(7);
        let trammel = Serial::new(8);
        grid.insert(felucca, GridKind::Mobile, F, Point3D::new(100, 100, 0));
        grid.insert(trammel, GridKind::Mobile, T, Point3D::new(100, 100, 0));

        let center = Point3D::new(100, 100, 0);
        assert_eq!(grid.mobiles_in_range(F, center, 5), vec![felucca]);
        assert_eq!(grid.mobiles_in_range(T, center, 5), vec![trammel]);
        assert!(
            grid.mobiles_in_range(Facet::Malas, center, u16::MAX)
                .is_empty()
        );
    }

    #[test]
    fn range_query_filters_by_kind() {
        let mut grid = SpatialGrid::new();
        let mobile = Serial::new(1);
        let item = Serial::new(0x4000_0001);
        grid.insert(mobile, GridKind::Mobile, F, Point3D::new(10, 10, 0));
        grid.insert(item, GridKind::Item, F, Point3D::new(10, 10, 0));
        let center = Point3D::new(10, 10, 0);

        assert_eq!(grid.mobiles_in_range(F, center, 1), vec![mobile]);
        assert_eq!(grid.items_in_range(F, center, 1), vec![item]);
        assert_eq!(grid.entities_in_range(F, center, 1), vec![mobile, item]);
    }

    #[test]
    fn range_uses_chebyshev_distance_and_ignores_z() {
        let mut grid = SpatialGrid::new();
        let diagonal = Serial::new(1);
        let outside = Serial::new(2);
        let high = Serial::new(3);
        grid.insert(diagonal, GridKind::Mobile, F, Point3D::new(7, 7, 0));
        grid.insert(outside, GridKind::Mobile, F, Point3D::new(8, 8, 0));
        grid.insert(high, GridKind::Mobile, F, Point3D::new(5, 5, 100));
        let center = Point3D::new(5, 5, -100);

        assert_eq!(grid.mobiles_in_range(F, center, 2), vec![diagonal, high]);
    }

    #[test]
    fn insert_moves_entity_between_cells_and_prunes_empty_ones() {
        let mut grid = SpatialGrid::new();
        let serial = Serial::new(0x4000_0001);
        grid.insert(serial, GridKind::Item, F, Point3D::new(15, 15, 0));
        assert_eq!(grid.len(), 1);
        assert_eq!(grid.cell_count(), 1);
        assert_eq!(
            grid.cell_of(serial),
            Some(GridCell {
                facet: F,
                x: 0,
                y: 0
            })
        );

        // Same cell: the entry refreshes, nothing moves.
        grid.insert(serial, GridKind::Item, F, Point3D::new(1, 1, 3));
        assert_eq!(
            grid.cell_of(serial),
            Some(GridCell {
                facet: F,
                x: 0,
                y: 0
            })
        );
        assert_eq!(
            grid.entry_of(serial).map(|e| e.pos),
            Some(Point3D::new(1, 1, 3))
        );

        grid.insert(serial, GridKind::Item, T, Point3D::new(200, 300, 0));
        assert_eq!(grid.len(), 1);
        assert_eq!(grid.cell_count(), 1);
        assert_eq!(
            grid.cell_of(serial),
            Some(GridCell {
                facet: T,
                x: 12,
                y: 18
            })
        );
        assert!(
            grid.items_in_range(F, Point3D::new(0, 0, 0), u16::MAX)
                .is_empty()
        );
    }

    #[test]
    fn remove_drops_entity_and_prunes_its_cell() {
        let mut grid = SpatialGrid::new();
        let a = Serial::new(1);
        let b = Serial::new(2);
        let c = Serial::new(3);
        grid.insert(a, GridKind::Mobile, F, Point3D::new(0, 0, 0));
        grid.insert(b, GridKind::Mobile, F, Point3D::new(1, 0, 0));
        grid.insert(c, GridKind::Mobile, F, Point3D::new(64, 0, 0));
        assert_eq!(grid.cell_count(), 2);

        assert!(grid.remove(b));
        assert!(!grid.remove(b));
        assert!(!grid.contains(b));
        assert_eq!(grid.entry_of(b), None);
        assert_eq!(grid.cell_count(), 2);

        assert!(grid.remove(a));
        assert_eq!(grid.cell_count(), 1);
        assert_eq!(
            grid.iter().collect::<Vec<_>>(),
            vec![(
                c,
                GridEntry {
                    kind: GridKind::Mobile,
                    pos: Point3D::new(64, 0, 0)
                }
            )]
        );
        assert!(grid.remove(c));
        assert!(grid.is_empty());
        assert_eq!(grid.cell_count(), 0);
    }

    #[test]
    fn huge_range_on_sparse_grid_matches_bruteforce() {
        let mut grid = SpatialGrid::new();
        let center = Point3D::new(3000, 2000, 0);
        let mut expected = Vec::new();
        for i in 0..50u16 {
            let serial = Serial::new(u32::from(i) + 1);
            let pos = Point3D::new(i * 131 % 7000, i * 977 % 4000, 0);
            grid.insert(serial, GridKind::Mobile, F, pos);
            grid.insert(
                Serial::new(0x4000_0000 + u32::from(i)),
                GridKind::Item,
                T,
                pos,
            );
            if pos.chebyshev_distance(center) <= 4000 {
                expected.push(serial);
            }
        }
        expected.sort_unstable();

        // The rectangle covers ~165k cells but only ~100 are occupied: the sparse path runs.
        assert_eq!(grid.mobiles_in_range(F, center, 4000), expected);
        let all = grid.mobiles_in_range(F, Point3D::new(0, 0, 0), u16::MAX);
        assert_eq!(all.len(), 50);
        assert!(all.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn iter_walks_cells_in_order() {
        let mut grid = SpatialGrid::new();
        grid.insert(Serial::new(9), GridKind::Item, F, Point3D::new(0, 16, 0));
        grid.insert(Serial::new(4), GridKind::Item, F, Point3D::new(0, 0, 0));
        grid.insert(Serial::new(7), GridKind::Item, F, Point3D::new(16, 0, 0));
        grid.insert(Serial::new(1), GridKind::Item, F, Point3D::new(1, 0, 0));
        grid.insert(Serial::new(2), GridKind::Item, T, Point3D::new(0, 0, 0));

        let visited: Vec<GridCell> = grid
            .iter()
            .map(|(serial, _)| grid.cell_of(serial).expect("indexed"))
            .collect();
        assert_eq!(
            visited,
            vec![
                GridCell {
                    facet: F,
                    x: 0,
                    y: 0
                },
                GridCell {
                    facet: F,
                    x: 0,
                    y: 0
                },
                GridCell {
                    facet: F,
                    x: 0,
                    y: 1
                },
                GridCell {
                    facet: F,
                    x: 1,
                    y: 0
                },
                GridCell {
                    facet: T,
                    x: 0,
                    y: 0
                },
            ]
        );
        let serials: Vec<Serial> = grid.iter().map(|(serial, _)| serial).collect();
        assert_eq!(
            serials,
            vec![
                Serial::new(1),
                Serial::new(4),
                Serial::new(9),
                Serial::new(7),
                Serial::new(2)
            ]
        );
        assert_eq!(grid.iter().count(), grid.len());
    }

    #[test]
    fn covering_rect_handles_origin_edges_and_overflow() {
        assert_eq!(covering_rect(Point3D::new(0, 0, 0), 0), (0, 0, 0, 0));
        assert_eq!(covering_rect(Point3D::new(15, 31, 0), 1), (0, 1, 1, 2));
        assert_eq!(
            covering_rect(Point3D::new(u16::MAX, u16::MAX, 0), u16::MAX),
            (0, 0, 4095, 4095)
        );
        assert_eq!(
            covering_rect(Point3D::new(65535, 65535, 0), 1),
            (4095, 4095, 4095, 4095)
        );
    }

    /// Going by a square at a time finds the barred tiles that asking for each finds, however they
    /// came and went.
    #[test]
    fn a_line_finds_its_bars_by_their_squares() {
        let mut grid = SpatialGrid::default();
        let place = |n: u32, step: u32| {
            let along = |by: u32| ((n * by + step * 5) % 40) as u16;
            Point3D::new(along(7), along(11), 0)
        };
        let line = || (0..40).flat_map(|x| (0..40).map(move |y| (x, y)));
        for step in 0..6 {
            for n in 0..60 {
                // A third of them leaves, or comes back, at each step.
                let bars = (n + step) % 3 != 0;
                grid.bar(Serial(n + 1), bars.then(|| (F, place(n, step))));
            }
            let expected: Vec<_> = line()
                .filter(|&(x, y)| {
                    let at = |n| place(n, step);
                    (0..60).any(|n| (n + step) % 3 != 0 && (at(n).x, at(n).y) == (x, y))
                })
                .collect();
            assert!(!expected.is_empty());
            let bars = &grid.bars[&F.id()];
            assert_eq!(bars.barred_among(line()).collect::<Vec<_>>(), expected);
        }
        for n in 0..60 {
            grid.bar(Serial(n + 1), None);
        }
        assert!(grid.bars.is_empty());
    }
}
