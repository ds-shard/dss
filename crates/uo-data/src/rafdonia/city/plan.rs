//! The plan of a building (RFC-0040 §4): its rooms, the walls that bound them and what opens each
//! wall.
//!
//! The parts and how they hang together are those of IFC 4.3, the standard of building models. A
//! room is an `IfcSpace`; a wall bounds it (`IfcRelSpaceBoundary`, second level: a wall ends where
//! what lies beyond it changes); an opening is a void in one wall (`IfcOpeningElement`), and
//! something may fill it (`IfcRelFillsElement`). Rooms and doorways are also the cells and the
//! ways between them of `IndoorGML`, so [`BuildingPlan::doorways`] is the graph one walks by.
//!
//! Each storey one gets to has a plan of its own.

use serde::{Deserialize, Serialize};

use super::building::{BuildingKind, Raised, has_window};
use super::canvas::{Canvas, OUTDOORS, Side, Tile, moved};

/// What a room is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomUse {
    /// Where one comes in: the living room of a home, the hall of a public building.
    Hall,
    /// Where one is served over a counter.
    Shop,
    /// Where people sleep.
    Bedroom,
    /// Where food is made.
    Kitchen,
    /// Where one reads and writes.
    Study,
    /// Where goods and valuables are kept.
    Store,
    /// Where a craft is worked at, behind the shop.
    Workroom,
    /// Where bathers change.
    ChangingRoom,
}

impl RoomUse {
    /// Whether one goes in only by leave.
    #[must_use]
    pub const fn is_private(self) -> bool {
        !matches!(self, Self::Hall | Self::Shop | Self::Kitchen)
    }
}

/// A room, by its number in the building.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Room {
    /// Its number, 1 for the room one walks into.
    pub id: u8,
    /// What it is for.
    #[serde(rename = "use")]
    pub usage: RoomUse,
    /// Its floor in pieces: west, north, east and south of each, inclusive. The walls of its
    /// south and east sides stand on it, those of the other two on the tiles beside it.
    pub floor: Vec<[u16; 4]>,
}

/// What lies on the other side of a wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Beyond {
    /// Another room of the building.
    Room(u8),
    /// The building next door.
    Neighbour,
    /// The open air.
    Outdoors,
}

/// The side of a room a wall stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WallSide {
    /// Its north side.
    North,
    /// Its east side.
    East,
    /// Its south side.
    South,
    /// Its west side.
    West,
}

/// What fills an opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Filling {
    /// Nothing: one walks through.
    Nothing,
    /// A door, with a leaf to a tile: one walks through while it is open.
    Door,
    /// A window.
    Window,
}

/// A void in a wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WallOpening {
    /// The first tile of the wall it takes.
    pub from: (u16, u16),
    /// The last.
    pub to: (u16, u16),
    /// What fills it.
    pub filling: Filling,
}

/// A straight wall between a room and one thing beyond it. A wall between two rooms of the
/// building is there once, as the wall of the one with the lower number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Wall {
    /// The room it bounds.
    pub room: u8,
    /// Which side of that room it stands on.
    pub side: WallSide,
    /// What lies beyond it.
    pub beyond: Beyond,
    /// The first tile it stands on, from the north or the west.
    pub from: (u16, u16),
    /// The last.
    pub to: (u16, u16),
    /// What it is built of, as `city.toml` calls it.
    pub material: &'static str,
    /// What opens it.
    pub openings: Vec<WallOpening>,
}

/// The leaf of a door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf {
    /// The tile of the wall it shuts.
    pub at: (u16, u16),
    /// Whether the wall runs from west to east.
    pub across: bool,
    /// Whether it is the second leaf of a pair, to the east or the south of the first.
    pub second: bool,
}

/// The rooms of a building and the walls between them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuildingPlan {
    /// Its rooms, by number.
    pub rooms: Vec<Room>,
    /// Its walls, by room, then by side.
    pub walls: Vec<Wall>,
}

impl BuildingPlan {
    /// Every doorway: the room it opens and what one walks into. A wall with two has two.
    pub fn doorways(&self) -> impl Iterator<Item = (u8, Beyond)> {
        self.walls.iter().flat_map(|wall| {
            let ways = wall.openings.iter();
            let ways = ways.filter(|it| it.filling != Filling::Window);
            ways.map(|_| (wall.room, wall.beyond))
        })
    }

    /// Every leaf of every door.
    pub fn leaves(&self) -> impl Iterator<Item = Leaf> {
        self.walls.iter().flat_map(|wall| {
            let across = matches!(wall.side, WallSide::North | WallSide::South);
            let doors = wall.openings.iter();
            let doors = doors.filter(|it| it.filling == Filling::Door);
            doors.flat_map(move |it| {
                let ((west, north), (east, south)) = (it.from, it.to);
                let tiles = (north..=south).flat_map(move |y| (west..=east).map(move |x| (x, y)));
                tiles.map(move |at| Leaf {
                    at,
                    across,
                    second: at != it.from,
                })
            })
        })
    }

    /// The number of the room `(x, y)` lies in.
    #[must_use]
    pub fn room_at(&self, x: u16, y: u16) -> Option<u8> {
        let holds = |&[west, north, east, south]: &[u16; 4]| {
            (west..=east).contains(&x) && (north..=south).contains(&y)
        };
        let mut rooms = self.rooms.iter();
        rooms
            .find(|room| room.floor.iter().any(holds))
            .map(|room| room.id)
    }
}

impl BuildingKind {
    /// What the room `id` is for, as it is furnished.
    const fn usage(self, id: u8) -> RoomUse {
        match (self, id) {
            (Self::Lighthouse | Self::Warehouse, _) => RoomUse::Store,
            (Self::House | Self::Manor, 3) => RoomUse::Kitchen,
            (Self::Manor, 4) => RoomUse::Study,
            (Self::MageTower, _) | (Self::Library | Self::Guildhall | Self::TownHall, 2..) => {
                RoomUse::Study
            }
            (Self::Baths, 2..) => RoomUse::ChangingRoom,
            (Self::House | Self::Manor | Self::Inn | Self::Barracks, 2..) => RoomUse::Bedroom,
            (Self::Bakery | Self::Tavern, 2..) => RoomUse::Kitchen,
            (Self::Tailor | Self::Apothecary, 2..) => RoomUse::Workroom,
            (_, 2..) => RoomUse::Store,
            _ if self.has_counter() => RoomUse::Shop,
            _ => RoomUse::Hall,
        }
    }

    /// Whether the way between the room `id` and what lies beyond it has a door. A stable and a
    /// smithy stand open to the street, and a kitchen to the room it is reached from.
    fn shuts(self, id: u8, beyond: Beyond, usage: impl Fn(u8) -> RoomUse) -> bool {
        match beyond {
            Beyond::Outdoors => !matches!(self, Self::Stable | Self::Smithy),
            Beyond::Neighbour => false,
            Beyond::Room(other) => usage(id).is_private() || usage(other).is_private(),
        }
    }
}

/// A tile's worth of wall.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stretch {
    room: u8,
    side: WallSide,
    beyond: Beyond,
    /// The tile it stands on.
    on: Tile,
    material: &'static str,
    /// `None` where the wall is whole.
    open: Option<Filling>,
}

/// The plan of `raised` on the storey `canvas` is of, once every wall of the district stands. `facet` turns a tile of the
/// canvas into one of the facet.
pub(super) fn of(
    canvas: &Canvas,
    buildings: &[Raised],
    raised: &Raised,
    facet: impl Fn(Tile) -> (u16, u16),
) -> BuildingPlan {
    let number = raised.number;
    let own = |tile: Tile| {
        (canvas.building(tile) == number)
            .then(|| (canvas.room(tile) - Canvas::room_of(number, 0)) as u8)
    };
    let mut tiles: Vec<(u8, Tile)> = raised
        .design
        .all()
        .tiles()
        .filter_map(|tile| Some((own(tile)?, tile)))
        .collect();
    tiles.sort_by_key(|&(room, (x, y))| (room, y, x));

    let alone = tiles.first().map(|it| it.0) == tiles.last().map(|it| it.0);
    let drawn = raised.design.storey_drawn(canvas.storey);
    let usage = |id: u8| match (drawn, canvas.storey) {
        (Some(storey), _) => storey.uses[&u32::from(id)],
        (None, 0) => raised.design.kind.usage(id),
        (None, storey) => raised.design.kind.usage_above(storey, u32::from(id), alone),
    };
    let mut rooms: Vec<Room> = Vec::new();
    for &(id, tile) in &tiles {
        if rooms.last().is_none_or(|room| room.id != id) {
            rooms.push(Room {
                id,
                usage: usage(id),
                floor: Vec::new(),
            });
        }
        if let Some(room) = rooms.last_mut() {
            let (x, y) = facet(tile);
            match room.floor.last_mut() {
                Some([_, _, east, south]) if *south == y && *east + 1 == x => *east = x,
                _ => room.floor.push([x, y, x, y]),
            }
        }
    }
    for room in &mut rooms {
        room.floor = stacked(&room.floor);
    }

    let mut stretches = Vec::new();
    for &(room, tile) in &tiles {
        for (side, looks) in [
            (Side::North, WallSide::North),
            (Side::East, WallSide::East),
            (Side::South, WallSide::South),
            (Side::West, WallSide::West),
        ] {
            let next = moved(tile, side, 1);
            let beyond = match own(next) {
                Some(other) if other <= room => continue,
                Some(other) => Beyond::Room(other),
                None if canvas.room(next) == OUTDOORS => Beyond::Outdoors,
                None => Beyond::Neighbour,
            };
            let on = match side {
                Side::North | Side::West => next,
                Side::South | Side::East => tile,
            };
            let window = || beyond == Beyond::Outdoors && has_window(canvas, on, side.is_across());
            let open = if canvas.is_open(tile, side) {
                let door = raised.design.kind.shuts(room, beyond, usage);
                Some(if door {
                    Filling::Door
                } else {
                    Filling::Nothing
                })
            } else {
                window().then_some(Filling::Window)
            };
            let (x, y) = on;
            let around = [on, (x + 1, y), (x, y + 1), (x + 1, y + 1)];
            let owner = around.into_iter().map(|tile| canvas.building(tile));
            let owner = owner.into_iter().find(|&it| it > 0).unwrap_or(number);
            stretches.push(Stretch {
                room,
                side: looks,
                beyond,
                on,
                material: buildings[owner as usize - 1].design.wall.name,
                open,
            });
        }
    }
    stretches.sort_by_key(|it| {
        let (x, y) = it.on;
        let (line, along) = match it.side {
            WallSide::North | WallSide::South => (y, x),
            WallSide::East | WallSide::West => (x, y),
        };
        (it.room, it.side, line, along)
    });
    let mut walls: Vec<Wall> = Vec::new();
    let mut last: Option<Stretch> = None;
    for it in stretches {
        let at = facet(it.on);
        let goes_on = |last: &Stretch| {
            let step = match it.side {
                WallSide::North | WallSide::South => (1, 0),
                WallSide::East | WallSide::West => (0, 1),
            };
            (last.on.0 + step.0, last.on.1 + step.1) == it.on
                && (last.room, last.side, last.beyond, last.material)
                    == (it.room, it.side, it.beyond, it.material)
        };
        let before = last.filter(goes_on);
        if before.is_none() {
            walls.push(Wall {
                room: it.room,
                side: it.side,
                beyond: it.beyond,
                from: at,
                to: at,
                material: it.material,
                openings: Vec::new(),
            });
        }
        if let Some(wall) = walls.last_mut() {
            wall.to = at;
            if let Some(filling) = it.open {
                let same = before.is_some_and(|last| last.open == it.open);
                match wall.openings.last_mut() {
                    Some(opening) if same => opening.to = at,
                    _ => wall.openings.push(WallOpening {
                        from: at,
                        to: at,
                        filling,
                    }),
                }
            }
        }
        last = Some(it);
    }
    BuildingPlan { rooms, walls }
}

/// Rows of floor, each one piece on top of another as wide where they lie so.
fn stacked(rows: &[[u16; 4]]) -> Vec<[u16; 4]> {
    let mut pieces: Vec<[u16; 4]> = Vec::new();
    for &[west, north, east, south] in rows {
        let above = pieces
            .iter_mut()
            .find(|it| (it[0], it[2]) == (west, east) && it[3] + 1 == north);
        match above {
            Some(piece) => piece[3] = south,
            None => pieces.push([west, north, east, south]),
        }
    }
    pieces
}
