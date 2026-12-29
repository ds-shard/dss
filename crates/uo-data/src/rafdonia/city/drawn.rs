//! Buildings drawn by hand from `data/places/` documents (RFC-0067 §3), a letter a tile: where
//! each room is, each door, each piece of furniture and the stairs.
//!
//! A drawing has its walls on tiles of their own, as a plan on paper does. The door to the street
//! is at the bottom; the city turns the drawing to look at whatever street it gets, so it is read
//! once for each side ([`Drawing::turned`]) and refused when it makes no sense on any of them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::art::{self, Furniture, RoofSet, WallSet};
use super::building::{BuildingKind, HALL, WING};
use super::canvas::{Side, Tile, moved};
use super::plan::RoomUse;
use super::upstairs::Flight;
use crate::places::{self, Building};

/// A building from a `data/places/` document, placed in a district of the city.
#[derive(Debug, Clone)]
pub(super) struct Drawing {
    pub(super) name: String,
    pub(super) kind: BuildingKind,
    /// The number of the district it stands in.
    pub(super) district: u8,
    /// What it is built of, and roofed with; the district's when it does not say.
    walls: Option<String>,
    roof: Option<String>,
    storeys: Vec<Sheet>,
}

/// One storey of a drawing.
#[derive(Debug, Clone)]
struct Sheet {
    /// What each room is for, by the number it has in the plan.
    rooms: BTreeMap<String, RoomUse>,
    plan: String,
}

/// A storey read: every tile is counted from the north-west corner of the drawing, whose first
/// column and first row are the walls outside the rooms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Storey {
    /// The room of every tile of the building, walls of the south and east sides included.
    pub(super) rooms: Vec<(Tile, u32)>,
    pub(super) uses: BTreeMap<u32, RoomUse>,
    /// The doorways, each from a tile to the one beside it.
    pub(super) doors: Vec<(Tile, Side)>,
    /// What stands in the rooms, each piece with its tile, its Z and its id.
    pub(super) things: Vec<(Tile, i32, u16)>,
    /// Where whoever serves stands.
    pub(super) post: Option<Tile>,
}

/// A drawing turned to look at one side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Turned {
    pub(super) name: String,
    pub(super) storeys: Vec<Storey>,
    /// The stairs up from each storey but the last.
    pub(super) stairs: Vec<Flight>,
    /// The tile just outside its door.
    pub(super) step: Tile,
}

const WALL: char = '#';
const DOOR: char = '+';
const SHAFT: char = ':';
const POST: char = '@';
/// The steps of the stairs, by the way they go up, each a quarter turn clockwise from the last.
const ARROWS: [(char, Side); 4] = [
    ('^', Side::North),
    ('>', Side::East),
    ('v', Side::South),
    ('<', Side::West),
];

/// What a letter stands for.
#[derive(Clone, Copy)]
enum Thing {
    Furniture(Furniture),
    Counter,
    Table,
    Stool,
}

fn thing(letter: char) -> Option<Thing> {
    Some(Thing::Furniture(match letter {
        'a' => art::ARMOIRE,
        'b' => art::BED,
        'B' => art::WIDE_BED,
        'c' => art::CANDELABRA,
        'd' => art::DRAWERS,
        'f' => art::FIREPLACE,
        'g' => art::BARREL,
        'k' => art::BOOKCASE,
        'l' => art::LOOM,
        'm' => art::DRESS_FORM,
        'n' => art::BENCH,
        'o' => art::OVEN,
        'p' => art::POTTED,
        's' => art::SHELF,
        'u' => art::VASE,
        'w' => art::WRITING_TABLE,
        'x' => art::CRATE,
        'y' => art::SPINNING_WHEEL,
        'z' => art::SACK,
        'r' => return Some(Thing::Counter),
        't' => return Some(Thing::Table),
        'q' => return Some(Thing::Stool),
        _ => return None,
    }))
}

/// The letters of a plan, row by row.
#[derive(Debug, Clone)]
struct Grid {
    wide: i32,
    deep: i32,
    cells: Vec<char>,
}

impl Grid {
    fn read(plan: &str) -> Result<Self, String> {
        let rows = plan.trim().lines();
        let rows: Vec<Vec<char>> = rows.map(|it| it.trim().chars().collect()).collect();
        let wide = rows.first().map_or(0, Vec::len);
        if let Some(row) = rows.iter().position(|row| row.len() != wide) {
            return Err(format!("row {} is not {wide} letters long", row + 1));
        }
        Ok(Self {
            wide: wide as i32,
            deep: rows.len() as i32,
            cells: rows.concat(),
        })
    }

    /// The letter at `tile`; a space past the edge.
    fn at(&self, (x, y): Tile) -> char {
        if (0..self.wide).contains(&x) && (0..self.deep).contains(&y) {
            self.cells[(y * self.wide + x) as usize]
        } else {
            ' '
        }
    }

    fn tiles(&self) -> impl Iterator<Item = Tile> + use<> {
        let wide = self.wide;
        (0..self.deep).flat_map(move |y| (0..wide).map(move |x| (x, y)))
    }

    /// The drawing a quarter turn clockwise.
    fn turned(&self) -> Self {
        let (wide, deep) = (self.deep, self.wide);
        let turn = |letter: char| {
            let arrow = ARROWS.iter().position(|it| it.0 == letter);
            arrow.map_or(letter, |nth| ARROWS[(nth + 1) % 4].0)
        };
        let tiles = (0..deep).flat_map(|y| (0..wide).map(move |x| (x, y)));
        let cells = tiles.map(|(x, y)| turn(self.at((y, self.deep - 1 - x))));
        Self {
            wide,
            deep,
            cells: cells.collect(),
        }
    }

    fn is_wall(&self, tile: Tile) -> bool {
        matches!(self.at(tile), WALL | DOOR)
    }

    /// Whether `tile` is inside the walls.
    fn is_floor(&self, tile: Tile) -> bool {
        self.at(tile) != ' ' && !self.is_wall(tile)
    }

    fn up(&self, tile: Tile) -> Option<Side> {
        let letter = self.at(tile);
        ARROWS.iter().find(|it| it.0 == letter).map(|it| it.1)
    }
}

/// Whether a building kind may be written as a hand-drawn plan.
const fn is_drawable(kind: BuildingKind) -> bool {
    kind.is_home()
        || kind.is_trade()
        || matches!(
            kind,
            BuildingKind::Smithy
                | BuildingKind::Inn
                | BuildingKind::Temple
                | BuildingKind::Barracks
        )
}

impl Drawing {
    /// What the document of a building draws (RFC-0067), for a district to put up.
    pub(super) fn of(name: &str, building: &Building, district: u8) -> Self {
        let sheet = |storey: &places::Storey| Sheet {
            rooms: storey.spaces.clone(),
            plan: storey.plain(),
        };
        Self {
            name: name.to_string(),
            kind: building.usage,
            district,
            walls: Some(building.walls.clone()),
            roof: Some(building.roof.clone()),
            storeys: building.storeys.iter().map(sheet).collect(),
        }
    }

    /// The walls it asks for.
    pub(super) fn wall(&self) -> Option<&'static WallSet> {
        let name = self.walls.as_ref()?;
        art::WALLS.iter().find(|set| set.name == name)
    }

    /// The roof it asks for, `None` inside for a terrace.
    pub(super) fn roof(&self) -> Option<Option<&'static RoofSet>> {
        let name = self.roof.as_ref()?;
        Some(art::ROOFS.iter().find(|set| set.name == name))
    }

    /// Tiles along its front, and from its front to its back.
    pub(super) fn size(&self) -> (i32, i32) {
        let grid = self
            .storeys
            .first()
            .and_then(|it| Grid::read(&it.plan).ok());
        grid.map_or((0, 0), |grid| (grid.wide - 1, grid.deep - 1))
    }

    /// The drawing as it is when its door looks to `front`.
    ///
    /// # Errors
    /// What makes no sense in it, and where.
    pub(super) fn turned(&self, front: Side) -> Result<Turned, String> {
        let known = [
            (&self.walls, self.wall().is_some()),
            (&self.roof, self.roof().is_some_and(|it| it.is_some())),
        ];
        for (name, found) in known {
            if let Some(name) = name
                && !found
                && name != "terrace"
            {
                return Err(format!("nothing is built of {name}"));
            }
        }
        if !is_drawable(self.kind) {
            return Err(format!("building use {:?} cannot be drawn", self.kind));
        }
        let quarters = match front {
            Side::South => 0,
            Side::West => 1,
            Side::North => 2,
            Side::East => 3,
        };
        let mut read = Turned {
            name: self.name.clone(),
            storeys: Vec::new(),
            stairs: Vec::new(),
            step: (0, 0),
        };
        let mut size = None;
        for (nth, sheet) in self.storeys.iter().enumerate() {
            let within = |why: String| format!("storey {nth}: {why}");
            let mut grid = Grid::read(&sheet.plan).map_err(within)?;
            for _ in 0..quarters {
                grid = grid.turned();
            }
            let sides = 7..=25;
            if !sides.contains(&grid.wide) || !sides.contains(&grid.deep) {
                return Err(within("not 7 to 25 letters each way".to_string()));
            }
            if *size.get_or_insert((grid.wide, grid.deep)) != (grid.wide, grid.deep) {
                return Err(within("not as big as the ground floor".to_string()));
            }
            let last = nth + 1 == self.storeys.len();
            let serves = nth == 0 && self.kind.is_trade();
            let reader = Reader {
                grid,
                below: read.stairs.last().copied(),
            };
            reader
                .storey(sheet, front, (last, serves), &mut read)
                .map_err(within)?;
        }
        if read.storeys.is_empty() {
            return Err("no storeys".to_string());
        }
        Ok(read)
    }
}

/// One rotated storey ready for projection to statics or a structure plan.
#[derive(Debug, Clone)]
pub(crate) struct DrawnStorey {
    /// Original characters (`=`, `/`, `#`, `+`, `:`, `^>v<`, etc.) rotated to face the street.
    pub(crate) raw_grid: Vec<char>,
    /// Room id of every tile belonging to the building (`0` = outdoors).
    pub(crate) rooms: BTreeMap<Tile, u32>,
    /// Floor tiles (excluding walls and empty shaft tiles).
    pub(crate) floors: BTreeSet<Tile>,
    /// What each room number is for.
    pub(crate) uses: BTreeMap<u32, RoomUse>,
    /// Doorway/archway tiles and whether they face south (`true`) or east (`false`).
    pub(crate) doors: Vec<(Tile, bool)>,
    /// Furniture items placed in rooms `(tile, z_offset, static_id)`.
    pub(crate) things: Vec<(Tile, i32, u16)>,
}

/// A rotated, validated building drawing ready for projection.
#[derive(Debug, Clone)]
pub(crate) struct DrawnPlan {
    pub(crate) wide: i32,
    pub(crate) deep: i32,
    /// Street tile right outside the front door.
    pub(crate) step: Tile,
    pub(crate) storeys: Vec<DrawnStorey>,
    /// Stairs from each storey to the next: `(foot_x, foot_y, dx, dy)`.
    pub(crate) stairs: Vec<(i32, i32, i32, i32)>,
}

/// Reads and rotates a `data/places/` building document for projection (RFC-0067 §3, §7).
///
/// # Errors
/// Returns a message describing what is wrong with the drawing.
pub(crate) fn project_drawing(
    name: &str,
    building: &Building,
    rotation: u8,
) -> Result<DrawnPlan, String> {
    let front = match rotation {
        0 => Side::South,
        1 => Side::West,
        2 => Side::North,
        3 => Side::East,
        _ => return Err(format!("{rotation} is no number of quarter turns")),
    };
    let quarters = match front {
        Side::South => 0,
        Side::West => 1,
        Side::North => 2,
        Side::East => 3,
    };
    let drawing = Drawing::of(name, building, 1);
    let turned = drawing.turned(front)?;
    let mut wide = 0;
    let mut deep = 0;
    let mut storeys = Vec::with_capacity(turned.storeys.len());
    for (src, storey) in building.storeys.iter().zip(turned.storeys) {
        let mut raw = Grid::read(&src.plan)?;
        for _ in 0..quarters {
            raw = raw.turned();
        }
        wide = raw.wide;
        deep = raw.deep;
        let floors: BTreeSet<Tile> = raw
            .tiles()
            .filter(|&tile| raw.is_floor(tile) && raw.at(tile) != SHAFT)
            .collect();
        let doors = storey
            .doors
            .into_iter()
            .map(|(tile, side)| (tile, side == Side::South))
            .collect();
        let rooms = storey.rooms.into_iter().collect();
        storeys.push(DrawnStorey {
            raw_grid: raw.cells,
            rooms,
            floors,
            uses: storey.uses,
            doors,
            things: storey.things,
        });
    }
    let stairs = turned
        .stairs
        .into_iter()
        .map(|flight| {
            let (dx, dy) = moved((0, 0), flight.up, 1);
            (flight.foot.0, flight.foot.1, dx, dy)
        })
        .collect();
    Ok(DrawnPlan {
        wide,
        deep,
        step: turned.step,
        storeys,
        stairs,
    })
}

/// Checks the document of a building by the rules of a drawing, whichever way it looks.
///
/// # Errors
/// What makes no sense in it, and where.
pub(crate) fn check_drawing(building: &Building) -> Result<(), String> {
    if let Some(name) = &building.inner_walls
        && !art::WALLS.iter().any(|set| set.name == name)
    {
        return Err(format!("nothing is built of {name}"));
    }
    let drawing = Drawing::of("", building, 1);
    // As it was drawn first, so that what is wrong is told of the drawing as it is read.
    drawing.turned(Side::South)?;
    for side in [Side::West, Side::North, Side::East] {
        let read = drawing.turned(side);
        read.map_err(|why| format!("turned to the {side:?}: {why}"))?;
    }
    Ok(())
}

/// A storey being read.
struct Reader {
    grid: Grid,
    /// The stairs one comes up by.
    below: Option<Flight>,
}

impl Reader {
    /// Reads the storey into `read`: whether it is the `last`, and whether somebody `serves` there.
    fn storey(
        &self,
        sheet: &Sheet,
        front: Side,
        (last, serves): (bool, bool),
        read: &mut Turned,
    ) -> Result<(), String> {
        let grid = &self.grid;
        let mut storey = Storey::default();
        let rooms = self.rooms(sheet, &mut storey)?;
        let of = |tile: Tile| rooms.get(&tile).copied().unwrap_or(0);

        let mut entrance = None;
        for tile in grid.tiles().filter(|&tile| grid.at(tile) == DOOR) {
            let sides = [Side::South, Side::East].map(|side| (side, moved(tile, side, 1)));
            let mut ways = sides.into_iter().filter(|it| of(it.1) != of(tile));
            let (Some((side, next)), None) = (ways.next(), ways.next()) else {
                return Err(format!("no way through the door at {tile:?}"));
            };
            storey.doors.push((tile, side));
            let (out, inside) = match (of(tile), of(next)) {
                (0, room) => (tile, room),
                (room, 0) => (next, room),
                _ => continue,
            };
            let looks = if out == tile {
                [Side::North, Side::West][usize::from(!side.is_across())]
            } else {
                side
            };
            if self.below.is_some() {
                return Err(format!("the door at {tile:?} opens on nothing"));
            }
            if looks == front && inside == HALL {
                entrance.get_or_insert((out, moved(out, looks, -1), looks));
            }
        }
        let from = match (self.below, entrance) {
            (Some(flight), _) => flight.head(),
            // The wall may stand on the tile inside, and then the room starts one further.
            (None, Some((step, inside, looks))) => {
                read.step = step;
                if grid.is_wall(inside) {
                    moved(inside, looks, -1)
                } else {
                    inside
                }
            }
            (None, None) => return Err("no door to the street from room 1, at the bottom".into()),
        };

        let flight = self.flight()?;
        if flight.is_some() == last {
            return Err("stairs go up from every storey but the last".to_string());
        }
        let shaft: BTreeSet<Tile> = self.below.into_iter().flat_map(Flight::shaft).collect();
        let drawn = grid.tiles().filter(|&tile| grid.at(tile) == SHAFT);
        if drawn.collect::<BTreeSet<_>>() != shaft {
            let shaft: Vec<Tile> = shaft.into_iter().collect();
            return Err(format!("the stairs come up through {shaft:?}, marked `:`"));
        }

        let mut taken: BTreeSet<Tile> = grid
            .tiles()
            .filter(|&tile| grid.at(tile) == SHAFT || grid.up(tile).is_some())
            .collect();
        let ends = self.below.map(Flight::head).into_iter();
        let ends: Vec<Tile> = ends.chain(flight.map(|flight| flight.foot)).collect();
        for tile in grid.tiles() {
            match grid.at(tile) {
                POST if storey.post.is_none() && serves => storey.post = Some(tile),
                POST => return Err(format!("nobody serves at {tile:?}")),
                letter if letter.is_ascii_alphabetic() && grid.up(tile).is_none() => {
                    let what =
                        thing(letter).ok_or_else(|| format!("no `{letter}`, at {tile:?}"))?;
                    let free = |to: Tile| {
                        let bare = matches!(grid.at(to), '.' | '0'..='9');
                        to == tile
                            || (bare
                                && of(to) == of(tile)
                                && !taken.contains(&to)
                                && !ends.contains(&to))
                    };
                    let pieces = self
                        .place(what, tile, free)
                        .ok_or_else(|| format!("no room for `{letter}` at {tile:?}"))?;
                    taken.extend(pieces.iter().map(|it| it.0));
                    storey.things.extend(pieces);
                }
                _ => {}
            }
        }
        if serves != storey.post.is_some() {
            return Err("whoever serves stands at one `@`".to_string());
        }
        self.reached(from, &taken)?;
        if ends.iter().any(|&end| !grid.is_floor(end)) {
            return Err("stairs that lead into a wall".to_string());
        }
        read.stairs.extend(flight);
        read.storeys.push(storey);
        Ok(())
    }

    /// The room of every tile, walls included, with 0 for outdoors, once the walls of the drawing
    /// are found to be just where two of them meet.
    fn rooms(&self, sheet: &Sheet, storey: &mut Storey) -> Result<BTreeMap<Tile, u32>, String> {
        let grid = &self.grid;
        let mut rooms: BTreeMap<Tile, u32> = BTreeMap::new();
        for start in grid.tiles().filter(|&tile| grid.is_floor(tile)) {
            if rooms.contains_key(&start) {
                continue;
            }
            let mut room = BTreeSet::from([start]);
            let mut queue = VecDeque::from([start]);
            while let Some(tile) = queue.pop_front() {
                for side in Side::ALL {
                    let next = moved(tile, side, 1);
                    if grid.is_floor(next) && room.insert(next) {
                        queue.push_back(next);
                    }
                }
            }
            let numbers = room.iter().filter_map(|&tile| grid.at(tile).to_digit(10));
            let numbers: BTreeSet<u32> = numbers.collect();
            let mut numbers = numbers.into_iter();
            let (Some(number), None) = (numbers.next(), numbers.next()) else {
                return Err(format!("the room at {start:?} has not one number"));
            };
            let usage = sheet.rooms.get(&number.to_string());
            let Some(&usage) = usage.filter(|_| (HALL..WING).contains(&number)) else {
                return Err(format!("nothing says what room {number} is for"));
            };
            if storey.uses.insert(number, usage).is_some() {
                return Err(format!("two rooms are number {number}"));
            }
            rooms.extend(room.into_iter().map(|tile| (tile, number)));
        }
        if storey.uses.len() != sheet.rooms.len() || !storey.uses.contains_key(&HALL) {
            return Err("not every room it speaks of is drawn, or none is number 1".to_string());
        }
        // A wall stands on the south or the east side of the room it is of.
        let floors = rooms.clone();
        for (x, y) in grid.tiles().filter(|&(x, y)| x > 0 && y > 0) {
            if grid.is_floor((x, y)) {
                continue;
            }
            let beside = [(x, y - 1), (x - 1, y), (x - 1, y - 1)];
            let Some(&room) = beside.iter().find_map(|tile| floors.get(tile)) else {
                return Err(format!("the wall at {:?} is of no room", (x, y)));
            };
            rooms.insert((x, y), room);
        }
        let of = |tile: Tile| rooms.get(&tile).copied().unwrap_or(0);
        for (x, y) in grid.tiles() {
            let next = [(x + 1, y), (x, y + 1), (x + 1, y + 1)];
            let stands = next.iter().any(|&tile| of(tile) != of((x, y)));
            if stands != grid.is_wall((x, y)) {
                let what = if stands {
                    "a wall is missing"
                } else {
                    "a wall parts nothing"
                };
                return Err(format!("{what} at {:?}", (x, y)));
            }
        }
        storey.rooms = rooms.iter().map(|(&tile, &room)| (tile, room)).collect();
        Ok(rooms)
    }

    /// The stairs up from here: four arrows in a row.
    fn flight(&self) -> Result<Option<Flight>, String> {
        let grid = &self.grid;
        let steps: BTreeSet<Tile> = grid.tiles().filter(|&it| grid.up(it).is_some()).collect();
        let Some(&first) = steps.first() else {
            return Ok(None);
        };
        let Some(up) = grid.up(first) else {
            return Ok(None);
        };
        let lowest = steps
            .iter()
            .copied()
            .find(|&tile| !steps.contains(&moved(tile, up, -1)))
            .unwrap_or(first);
        let flight = Flight {
            foot: moved(lowest, up, -1),
            up,
        };
        let whole: BTreeSet<Tile> = flight.steps().collect();
        if whole != steps || steps.iter().any(|&tile| grid.up(tile) != Some(up)) {
            return Err(format!("the stairs at {first:?} are not four in a row"));
        }
        Ok(Some(flight))
    }

    /// The pieces of `what`, one of them on `tile` and the others where it is `free`: with its
    /// back to a wall of the north or of the west, if it has one there.
    fn place(
        &self,
        what: Thing,
        tile: Tile,
        free: impl Fn(Tile) -> bool,
    ) -> Option<Vec<(Tile, i32, u16)>> {
        let (x, y) = tile;
        let nth = (x + y) as usize;
        let furniture = match what {
            Thing::Furniture(it) => it,
            Thing::Counter => {
                let along = [(x - 1, y), (x + 1, y)];
                let across = along.iter().any(|&beside| self.grid.at(beside) == 'r');
                let id = if across {
                    art::COUNTER_EW
                } else {
                    art::COUNTER_NS
                };
                return Some(vec![(tile, 0, id)]);
            }
            Thing::Table => return Some(vec![(tile, 0, art::TABLES[nth % art::TABLES.len()])]),
            Thing::Stool => return Some(vec![(tile, 0, art::STOOLS[nth % art::STOOLS.len()])]),
        };
        let north = self.grid.is_wall((x, y - 1)) || !self.grid.is_wall((x - 1, y));
        let sets = if north {
            [furniture.north, furniture.west]
        } else {
            [furniture.west, furniture.north]
        };
        sets.into_iter().find_map(|set| {
            let one = set[nth % set.len()];
            one.iter().find_map(|&(ax, ay, _, _)| {
                let pieces: Vec<(Tile, i32, u16)> = one
                    .iter()
                    .map(|&(dx, dy, z, id)| {
                        let at = (x + i32::from(dx - ax), y + i32::from(dy - ay));
                        (at, i32::from(z), id)
                    })
                    .collect();
                pieces.iter().all(|it| free(it.0)).then_some(pieces)
            })
        })
    }

    /// Checks that one walks `from` where one comes in to every tile of floor that nothing has
    /// `taken`.
    fn reached(&self, from: Tile, taken: &BTreeSet<Tile>) -> Result<(), String> {
        let grid = &self.grid;
        let walks =
            |tile: Tile| grid.at(tile) == DOOR || (grid.is_floor(tile) && !taken.contains(&tile));
        let mut reached = BTreeSet::from([from]);
        let mut queue = VecDeque::from([from]);
        while let Some(tile) = queue.pop_front() {
            for side in Side::ALL {
                let next = moved(tile, side, 1);
                if walks(next) && reached.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        let mut floor = grid.tiles().filter(|&it| grid.is_floor(it) && walks(it));
        match floor.find(|tile| !walks(from) || !reached.contains(tile)) {
            Some(tile) => Err(format!("nobody gets to {tile:?}")),
            None => Ok(()),
        }
    }
}
