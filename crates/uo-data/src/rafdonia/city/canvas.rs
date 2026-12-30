//! What a district is drawn on: its ground, its rooms and what stands on every tile.

use std::collections::VecDeque;

use crate::procgen::hash;

/// A tile of the walled core.
pub(super) type Tile = (i32, i32);

/// Inclusive rectangle of core tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Area {
    pub(super) west: i32,
    pub(super) north: i32,
    pub(super) east: i32,
    pub(super) south: i32,
}

impl Area {
    pub(super) const fn new(west: i32, north: i32, east: i32, south: i32) -> Self {
        Self {
            west,
            north,
            east,
            south,
        }
    }

    /// The square of `half` tiles round `(x, y)`.
    pub(super) const fn around((x, y): Tile, half: i32) -> Self {
        Self::new(x - half, y - half, x + half, y + half)
    }

    pub(super) const fn width(&self) -> i32 {
        self.east - self.west + 1
    }

    pub(super) const fn height(&self) -> i32 {
        self.south - self.north + 1
    }

    pub(super) fn short_side(&self) -> i32 {
        self.width().min(self.height())
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }

    pub(super) fn contains(&self, (x, y): Tile) -> bool {
        (self.west..=self.east).contains(&x) && (self.north..=self.south).contains(&y)
    }

    pub(super) const fn middle(&self) -> Tile {
        (
            (self.west + self.east).div_euclid(2),
            (self.north + self.south).div_euclid(2),
        )
    }

    /// The rectangle `by` tiles bigger on every side, or smaller when `by` is negative.
    pub(super) const fn grown(&self, by: i32) -> Self {
        Self::new(
            self.west - by,
            self.north - by,
            self.east + by,
            self.south + by,
        )
    }

    /// The smallest rectangle that holds this one and `tile`.
    pub(super) fn with(&self, (x, y): Tile) -> Self {
        Self::new(
            self.west.min(x),
            self.north.min(y),
            self.east.max(x),
            self.south.max(y),
        )
    }

    pub(super) fn meet(&self, other: &Self) -> Self {
        Self::new(
            self.west.max(other.west),
            self.north.max(other.north),
            self.east.min(other.east),
            self.south.min(other.south),
        )
    }

    pub(super) fn tiles(self) -> impl Iterator<Item = Tile> {
        (self.north..=self.south).flat_map(move |y| (self.west..=self.east).map(move |x| (x, y)))
    }

    /// The tiles of its edge.
    pub(super) fn rim(self) -> impl Iterator<Item = Tile> {
        self.tiles().filter(move |&(x, y)| {
            x == self.west || x == self.east || y == self.north || y == self.south
        })
    }
}

/// A run of rolls drawn from one place of the city: the same place always rolls the same.
#[derive(Debug, Clone)]
pub(super) struct Dice {
    seed: u64,
    place: u64,
    rolled: u64,
}

impl Dice {
    pub(super) fn new(seed: u64, salt: u64, (x, y): Tile) -> Self {
        Self {
            seed: seed ^ salt,
            place: (x as u32 as u64) << 32 | u64::from(y as u32),
            rolled: 0,
        }
    }

    fn roll(&mut self) -> u64 {
        self.rolled += 1;
        hash(self.seed, SALT_DICE, self.place, self.rolled)
    }

    /// `0..sides`; 0 when there are no sides.
    pub(super) fn below(&mut self, sides: i32) -> i32 {
        let sides = sides.max(1) as u64;
        (self.roll() % sides) as i32
    }

    /// `least..=most`.
    pub(super) fn range(&mut self, least: i32, most: i32) -> i32 {
        least + self.below(most - least + 1)
    }

    pub(super) fn chance(&mut self, permille: u64) -> bool {
        self.roll() % 1000 < permille
    }

    /// One of `among`, which is not empty.
    pub(super) fn pick<T: Copy>(&mut self, among: &[T]) -> T {
        among[self.below(among.len() as i32) as usize]
    }

    /// `among` in another order.
    pub(super) fn shuffle<T>(&mut self, among: &mut [T]) {
        for last in (1..among.len()).rev() {
            among.swap(last, self.below(last as i32 + 1) as usize);
        }
    }
}

const SALT_DICE: u64 = 0x3C6E_F372_FE94_F82B;

/// What the ground of a tile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Ground {
    #[default]
    Cobbles,
    Flagstone,
    Dirt,
    Grass,
    /// A pond, a pool: nobody walks there.
    Water,
}

/// Something that stands on a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Piece {
    /// Row and column, core tiles: the order the blocks are read in.
    pub(super) at: (i32, i32),
    pub(super) z: i8,
    pub(super) id: u16,
}

/// Z a storey rises by.
pub(super) const STOREY: i32 = 20;

/// No room: outdoors.
pub(super) const OUTDOORS: u32 = 0;
/// Rooms a building may have.
const ROOMS: u32 = 16;

const OWN: u8 = 1;
const SOLID: u8 = 1 << 1;
const KEPT: u8 = 1 << 2;
const OPEN_SOUTH: u8 = 1 << 3;
const OPEN_EAST: u8 = 1 << 4;
/// A gable stands over this wall: a door here would open under it.
const GABLE: u8 = 1 << 5;

/// The four ways a building or a wall looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    North,
    East,
    South,
    West,
}

impl Side {
    pub(super) const ALL: [Self; 4] = [Self::North, Self::East, Self::South, Self::West];

    pub(super) const fn step(self) -> Tile {
        match self {
            Self::North => (0, -1),
            Self::East => (1, 0),
            Self::South => (0, 1),
            Self::West => (-1, 0),
        }
    }

    pub(super) const fn is_across(self) -> bool {
        matches!(self, Self::North | Self::South)
    }
}

pub(super) fn moved((x, y): Tile, side: Side, by: i32) -> Tile {
    let (dx, dy) = side.step();
    (x + dx * by, y + dy * by)
}

/// A district being drawn. Tiles outside its rectangle are nobody's.
#[derive(Debug, Clone)]
pub(super) struct Canvas {
    pub(super) area: Area,
    /// The storey it is of, 0 for the ground.
    pub(super) storey: i32,
    flags: Vec<u8>,
    ground: Vec<Ground>,
    /// The room of each tile: the building's number times [`ROOMS`] plus the room's, or
    /// [`OUTDOORS`].
    rooms: Vec<u32>,
    /// Tiles from here to the nearest that is not the district's, at most 255.
    shore: Vec<u8>,
    pub(super) pieces: Vec<Piece>,
    /// The storey over it, while it is furnished: what is taller than a storey goes through.
    pub(super) over: Option<Box<Canvas>>,
}

impl Canvas {
    /// The district whose tiles are the ones `own` says, all inside `area`.
    pub(super) fn new(area: Area, own: impl Fn(Tile) -> bool) -> Self {
        // One tile more all round, so that every tile of the district has its neighbours.
        let area = area.grown(1);
        let size = (area.width() * area.height()) as usize;
        let mut canvas = Self {
            area,
            storey: 0,
            flags: vec![0; size],
            ground: vec![Ground::default(); size],
            rooms: vec![OUTDOORS; size],
            shore: vec![0; size],
            pieces: Vec::new(),
            over: None,
        };
        for (index, tile) in area.tiles().enumerate() {
            if own(tile) {
                canvas.flags[index] = OWN;
            }
        }
        canvas.sound_the_shore();
        canvas
    }

    /// The storey `storey` of the buildings that `have` it, by number, over the rooms they have
    /// here. Everything round them is outdoors, and nobody's. `None` when none has it.
    pub(super) fn above(&self, storey: i32, have: impl Fn(u32) -> bool) -> Option<Self> {
        let inside = |&tile: &Tile| {
            let number = self.building(tile);
            number > 0 && have(number)
        };
        let area = self.area.tiles().filter(inside).fold(None, |area, tile| {
            let (x, y) = tile;
            let here = Area::new(x, y, x, y);
            Some(area.map_or(here, |area: Area| area.with(tile)))
        });
        // Room for the walls of the north and the west, and one more round them.
        let area = area?.grown(2);
        let size = (area.width() * area.height()) as usize;
        let mut above = Self {
            area,
            storey,
            flags: vec![0; size],
            ground: vec![Ground::default(); size],
            rooms: vec![OUTDOORS; size],
            shore: Vec::new(),
            pieces: Vec::new(),
            over: None,
        };
        for (index, tile) in area.tiles().enumerate() {
            if inside(&tile) {
                above.flags[index] = OWN;
                above.rooms[index] = self.room(tile);
            }
        }
        Some(above)
    }

    /// Fills `shore` with chessboard distances, in two sweeps.
    fn sound_the_shore(&mut self) {
        let (w, h) = (self.area.width(), self.area.height());
        let at = |x: i32, y: i32| (y * w + x) as usize;
        let near = |shore: &[u8], x: i32, y: i32, around: [Tile; 4]| {
            let of = |(dx, dy): Tile| {
                let (x, y) = (x + dx, y + dy);
                let inside = (0..w).contains(&x) && (0..h).contains(&y);
                if inside { shore[at(x, y)] } else { 0 }
            };
            around.into_iter().map(of).min().unwrap_or(0)
        };
        for y in 0..h {
            for x in 0..w {
                if self.flags[at(x, y)] & OWN != 0 {
                    let behind = near(&self.shore, x, y, [(-1, 0), (-1, -1), (0, -1), (1, -1)]);
                    self.shore[at(x, y)] = behind.saturating_add(1);
                }
            }
        }
        for y in (0..h).rev() {
            for x in (0..w).rev() {
                let ahead = near(&self.shore, x, y, [(1, 0), (1, 1), (0, 1), (-1, 1)]);
                let here = &mut self.shore[at(x, y)];
                *here = (*here).min(ahead.saturating_add(1));
            }
        }
    }

    fn index(&self, tile: Tile) -> Option<usize> {
        self.area.contains(tile).then(|| {
            ((tile.1 - self.area.north) * self.area.width() + tile.0 - self.area.west) as usize
        })
    }

    fn has(&self, tile: Tile, flag: u8) -> bool {
        self.index(tile)
            .is_some_and(|index| self.flags[index] & flag != 0)
    }

    fn set(&mut self, tile: Tile, flag: u8) {
        if let Some(index) = self.index(tile) {
            self.flags[index] |= flag;
        }
    }

    pub(super) fn is_own(&self, tile: Tile) -> bool {
        self.has(tile, OWN)
    }

    /// Chessboard distance to the nearest tile that is not the district's.
    pub(super) fn shore(&self, tile: Tile) -> i32 {
        self.index(tile)
            .and_then(|index| self.shore.get(index))
            .map_or(0, |&shore| i32::from(shore))
    }

    pub(super) fn is_solid(&self, tile: Tile) -> bool {
        self.has(tile, SOLID)
    }

    pub(super) fn make_solid(&mut self, tile: Tile) {
        self.set(tile, SOLID);
    }

    /// Whether the way over this tile has to stay clear.
    pub(super) fn is_kept(&self, tile: Tile) -> bool {
        self.has(tile, KEPT)
    }

    pub(super) fn keep(&mut self, tile: Tile) {
        self.set(tile, KEPT);
    }

    pub(super) fn ground(&self, tile: Tile) -> Ground {
        self.index(tile)
            .map_or(Ground::default(), |index| self.ground[index])
    }

    /// Lays `ground` on the district's own land.
    pub(super) fn lay(&mut self, tile: Tile, ground: Ground) {
        if self.is_own(tile)
            && let Some(index) = self.index(tile)
        {
            self.ground[index] = ground;
        }
    }

    pub(super) fn room(&self, tile: Tile) -> u32 {
        self.index(tile).map_or(OUTDOORS, |index| self.rooms[index])
    }

    /// The number of the building on a tile, from 1; 0 outdoors.
    pub(super) fn building(&self, tile: Tile) -> u32 {
        self.room(tile) / ROOMS
    }

    pub(super) const fn room_of(building: u32, room: u32) -> u32 {
        building * ROOMS + room
    }

    pub(super) fn enclose(&mut self, tile: Tile, room: u32) {
        if let Some(index) = self.index(tile) {
            self.rooms[index] = room;
        }
    }

    pub(super) fn is_outdoors(&self, tile: Tile) -> bool {
        self.room(tile) == OUTDOORS
    }

    /// Whether something may be put outdoors on this tile without standing in a way.
    pub(super) fn is_free(&self, tile: Tile) -> bool {
        self.is_own(tile)
            && self.is_outdoors(tile)
            && !self.has(tile, SOLID | KEPT)
            && self.ground(tile) != Ground::Water
    }

    /// Puts something `z` over the floor of the storey.
    pub(super) fn put(&mut self, (x, y): Tile, z: i32, id: u16) {
        self.pieces.push(Piece {
            at: (y, x),
            z: (self.storey * STOREY + z) as i8,
            id,
        });
    }

    /// Puts something nobody walks through.
    pub(super) fn stand(&mut self, tile: Tile, id: u16) {
        self.put(tile, 0, id);
        self.make_solid(tile);
    }

    /// The tile and the flag of the wall between `from` and its neighbour to `side`: a wall
    /// stands on the south or the east edge of the more northern or western of the two.
    fn edge(from: Tile, side: Side) -> (Tile, u8) {
        match side {
            Side::North => (moved(from, side, 1), OPEN_SOUTH),
            Side::South => (from, OPEN_SOUTH),
            Side::West => (moved(from, side, 1), OPEN_EAST),
            Side::East => (from, OPEN_EAST),
        }
    }

    /// Whether the wall between `from` and its neighbour to `side` can have a doorway: it is a
    /// wall, no other stands on its tile, and there is no gable on it.
    pub(super) fn can_open(&self, from: Tile, side: Side) -> bool {
        let to = moved(from, side, 1);
        let (tile, flag) = Self::edge(from, side);
        let (x, y) = tile;
        let other = if flag == OPEN_SOUTH {
            (x + 1, y)
        } else {
            (x, y + 1)
        };
        self.room(from) != self.room(to)
            && self.room(tile) == self.room(other)
            && !self.has(tile, GABLE)
    }

    /// Opens a doorway there and keeps the way through it clear.
    pub(super) fn open(&mut self, from: Tile, side: Side) {
        let (tile, flag) = Self::edge(from, side);
        self.set(tile, flag);
        for by in -1..=2 {
            self.keep(moved(from, side, by));
        }
    }

    pub(super) fn mark_gable(&mut self, tile: Tile) {
        self.set(tile, GABLE);
    }

    /// Whether a wall stands on the south and on the east edge of `tile`, where rooms are what
    /// `room` says.
    pub(super) fn walls(&self, tile: Tile, room: impl Fn(Tile) -> u32) -> (bool, bool) {
        let (x, y) = tile;
        let here = room(tile);
        (here != room((x, y + 1)), here != room((x + 1, y)))
    }

    /// Whether there is a doorway between `from` and its neighbour to `side`.
    pub(super) fn is_open(&self, from: Tile, side: Side) -> bool {
        let (tile, flag) = Self::edge(from, side);
        self.has(tile, flag)
    }

    pub(super) fn is_opened(&self, tile: Tile) -> bool {
        self.has(tile, OPEN_SOUTH | OPEN_EAST)
    }

    /// The tiles of `within` that `walks` lets one reach from `from`, going north, east, south
    /// and west. As many answers as `within` has tiles, row by row.
    pub(super) fn reach(
        &self,
        from: &[Tile],
        within: Area,
        walks: impl Fn(Tile) -> bool,
    ) -> Vec<bool> {
        let at = |(x, y): Tile| ((y - within.north) * within.width() + x - within.west) as usize;
        let mut reached = vec![false; (within.width() * within.height()).max(0) as usize];
        let mut queue = VecDeque::new();
        for &tile in from {
            if within.contains(tile) && walks(tile) && !reached[at(tile)] {
                reached[at(tile)] = true;
                queue.push_back(tile);
            }
        }
        while let Some(tile) = queue.pop_front() {
            for side in Side::ALL {
                let next = moved(tile, side, 1);
                if within.contains(next) && !reached[at(next)] && walks(next) {
                    reached[at(next)] = true;
                    queue.push_back(next);
                }
            }
        }
        reached
    }

    /// Whether one can stand on a tile of the district.
    pub(super) fn is_walkable(&self, tile: Tile) -> bool {
        self.is_own(tile) && !self.is_solid(tile) && self.ground(tile) != Ground::Water
    }
}

/// The biggest rectangle of `within` whose every tile `fits`, by area; the first of them in
/// reading order.
pub(super) fn biggest(within: Area, fits: impl Fn(Tile) -> bool) -> Option<Area> {
    let mut runs = vec![0; within.width().max(0) as usize];
    let mut best: Option<Area> = None;
    let size = |area: &Area| area.width() * area.height();
    for y in within.north..=within.south {
        // Columns still open to the right, each with the west end a rectangle of its height has.
        let mut open: Vec<(i32, i32)> = Vec::new();
        for column in 0..=within.width() {
            let tall = if column < within.width() {
                let run = &mut runs[column as usize];
                *run = if fits((within.west + column, y)) {
                    *run + 1
                } else {
                    0
                };
                *run
            } else {
                0
            };
            let mut start = column;
            while let Some(&(west, height)) = open.last() {
                if height < tall {
                    break;
                }
                open.pop();
                start = west;
                let found = Area::new(
                    within.west + west,
                    y - height + 1,
                    within.west + column - 1,
                    y,
                );
                if height > 0 && best.as_ref().is_none_or(|best| size(&found) > size(best)) {
                    best = Some(found);
                }
            }
            open.push((start, tall));
        }
    }
    best
}
