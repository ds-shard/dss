//! The storeys above the ground (RFC-0040 §4): the stairs that go up to them, how they are divided
//! and what stands there.
//!
//! A storey has the walls of the one below it, so what stands on a wall is a wall. Stairs run
//! straight up along a wall, a step a tile, and there is no floor over the last three of them,
//! where one's head goes through it.

use super::art;
use super::building::Where::Anywhere;
use super::building::{BuildingKind, HALL, Raised, WING, case, join, wall_in};
use super::canvas::{Canvas, Dice, STOREY, Side, Tile, moved};
use super::plan::RoomUse;

/// Steps from a storey to the next.
const STEPS: i32 = 4;
/// Z a step rises by.
const RISE: i32 = STOREY / STEPS;

/// The stairs from a storey to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Flight {
    /// The tile one goes up from.
    pub(super) foot: Tile,
    /// The way one walks up.
    pub(super) up: Side,
}

impl Flight {
    /// The tiles of the steps, from the lowest.
    pub(super) fn steps(self) -> impl Iterator<Item = Tile> {
        (1..=STEPS).map(move |step| moved(self.foot, self.up, step))
    }

    /// Where there is no floor above.
    pub(super) fn shaft(self) -> impl Iterator<Item = Tile> {
        self.steps().skip(1)
    }

    /// The tile of the storey above one gets to.
    pub(super) fn head(self) -> Tile {
        moved(self.foot, self.up, STEPS + 1)
    }
}

impl BuildingKind {
    /// Whether its hall is as high as the building, with no storey over it.
    pub(super) const fn is_lofty(self) -> bool {
        matches!(self, Self::Temple | Self::Theatre)
    }

    /// What the room `id` of the storey `storey` is for, as it is furnished. `alone` is whether
    /// it is the only one there.
    pub(super) const fn usage_above(self, storey: i32, id: u32, alone: bool) -> RoomUse {
        match self {
            Self::Lighthouse if storey > 1 => RoomUse::Store,
            Self::MageTower if storey != 2 => RoomUse::Study,
            Self::Library | Self::Guildhall | Self::TownHall | Self::Bank | Self::Exchange => {
                RoomUse::Study
            }
            Self::Barracks => RoomUse::Bedroom,
            // Whoever keeps a shop lives over it.
            _ if id == HALL && !alone => RoomUse::Hall,
            _ => RoomUse::Bedroom,
        }
    }
}

/// Divides the storeys above the ground, stands their walls and puts in the stairs. The storeys,
/// from the first above the ground.
pub(super) fn raise(
    ground: &mut Canvas,
    buildings: &mut [Raised],
    dice: impl Fn(Tile) -> Dice,
) -> Vec<Canvas> {
    let mut above: Vec<Canvas> = Vec::new();
    for storey in 1.. {
        let has = |it: &&Raised| it.design.storeys > storey;
        let tall = |number: u32| has(&&buildings[number as usize - 1]);
        // A small house may have no room for the stairs unless the storey is all one room.
        let mut undivided: Vec<u32> = Vec::new();
        let raised = loop {
            let Some(mut canvas) = ground.above(storey, tall) else {
                break None;
            };
            for it in buildings.iter().filter(has) {
                let whole = undivided.contains(&it.number);
                it.divide(&mut canvas, whole, &mut dice(it.design.at(0, storey)));
            }
            wall_in(&mut canvas, buildings);
            let below = above.last().unwrap_or(&*ground);
            let ways: Vec<(u32, Option<Flight>)> = buildings
                .iter()
                .filter(|it| has(it) && !it.design.kind.is_lofty() && it.is_reached(storey - 1))
                .map(|it| {
                    let mut dice = dice(it.design.at(1, storey));
                    (it.number, it.way_up(below, &canvas, &mut dice))
                })
                .collect();
            let shut = ways.iter().filter(|(_, way)| way.is_none());
            let shut: Vec<u32> = shut.map(|&(number, _)| number).collect();
            if shut.is_empty() || !undivided.is_empty() {
                break Some((canvas, ways));
            }
            undivided = shut;
        };
        let Some((mut canvas, ways)) = raised else {
            break;
        };
        let below = above.last_mut().unwrap_or(&mut *ground);
        for (number, way) in ways {
            if let Some(flight) = way {
                build(flight, below, &mut canvas);
                buildings[number as usize - 1].stairs.push(flight);
            }
        }
        above.push(canvas);
    }
    above
}

/// Puts in the stairs of `flight` from the storey `below` to `above`.
fn build(flight: Flight, below: &mut Canvas, above: &mut Canvas) {
    for (tile, base) in flight.steps().zip(0..) {
        for block in 0..base {
            below.put(tile, block * RISE, art::STAIR_BLOCK);
        }
        below.put(tile, base * RISE, art::stair(flight.up));
        below.make_solid(tile);
    }
    below.keep(flight.foot);
    for tile in flight.shaft() {
        above.make_solid(tile);
    }
    above.keep(flight.head());
    above.keep(moved(flight.foot, flight.up, 1));
}

impl Raised {
    /// The rooms the building has on the storey of `canvas`, by number.
    fn rooms(&self, canvas: &Canvas) -> Vec<u32> {
        let tiles = self.design.all().tiles();
        let own = tiles.filter(|&tile| self.owns(canvas, tile));
        let mut rooms: Vec<u32> = own
            .map(|tile| canvas.room(tile) - Canvas::room_of(self.number, 0))
            .collect();
        rooms.sort_unstable();
        rooms.dedup();
        rooms
    }

    /// Whether one can get to the storey `storey`.
    pub(super) fn is_reached(&self, storey: i32) -> bool {
        storey <= self.stairs.len() as i32
    }

    /// Whether the storey `storey` has a floor on `tile`.
    pub(super) fn has_floor(&self, storey: i32, tile: Tile) -> bool {
        let below = self.stairs.get(storey as usize - 1);
        !self.design.kind.is_lofty()
            && below.is_none_or(|flight| flight.shaft().all(|gone| gone != tile))
    }

    /// What the storeys above are floored with.
    pub(super) const fn floor_above(&self) -> [u16; 4] {
        match self.design.kind {
            BuildingKind::MageTower | BuildingKind::Lighthouse => art::FLOOR_PAVERS,
            BuildingKind::Manor | BuildingKind::TownHall | BuildingKind::Guildhall => {
                art::FLOOR_DARK_WOOD
            }
            _ => art::FLOOR_LIGHT_WOOD,
        }
    }

    /// Divides the storey of `canvas` as the one below is, or not at all when it is to be `whole`.
    fn divide(&self, canvas: &mut Canvas, whole: bool, dice: &mut Dice) {
        if self.design.copy_drawing(canvas, self.number) {
            return;
        }
        let hall = Canvas::room_of(self.number, HALL);
        for tile in self.design.all().tiles() {
            if !self.owns(canvas, tile) {
                continue;
            }
            if whole {
                canvas.enclose(tile, hall);
            }
            if self.design.kind.is_lofty() {
                canvas.make_solid(tile);
            }
        }
        let mut rooms = self.rooms(canvas);
        rooms.retain(|&room| room != WING);
        if !whole && !self.design.kind.is_lofty() {
            join(canvas, &self.design, self.number, &rooms, dice);
        }
    }

    /// Where the stairs go: along a wall, and nowhere that cuts a storey in two.
    fn way_up(&self, below: &Canvas, above: &Canvas, dice: &mut Dice) -> Option<Flight> {
        if let Some(drawn) = &self.design.drawn {
            let flight = drawn.stairs.get(below.storey as usize)?;
            return Some(Flight {
                foot: self.design.drawn_tile(flight.foot),
                ..*flight
            });
        }
        let hall = Canvas::room_of(self.number, HALL);
        let (wide, _) = self.design.size();
        let behind = self.design.inside() + 5;
        // Whoever is served does not go up, and whoever serves is not walled in.
        let shop = below.storey == 0 && self.design.kind.has_counter();
        let served: Vec<Tile> = (0..behind)
            .flat_map(|deep| (0..wide).map(move |along| (along, deep)))
            .map(|(along, deep)| self.design.at(along, deep))
            .filter(|_| shop)
            .collect();
        // A tile kept clear for a door, with one more between them: it is needed only where there is
        // no other place.
        let spare = |tile: Tile| {
            let door = |side: Side| below.is_opened(moved(tile, side, 1));
            !below.is_opened(tile) && !Side::ALL.into_iter().any(door)
        };
        let fits = |flight: &Flight| {
            let room = below.room(flight.foot);
            let landing = above.room(flight.head());
            self.owns(below, flight.foot)
                && self.owns(above, flight.head())
                && below.is_walkable(flight.foot)
                && above.is_walkable(flight.head())
                && flight.steps().all(|tile| {
                    below.room(tile) == room
                        && below.is_walkable(tile)
                        && (!below.is_kept(tile) || spare(tile))
                        && !served.contains(&tile)
                        && above.is_walkable(tile)
                })
                && flight
                    .shaft()
                    .all(|tile| above.room(tile) == landing && !above.is_kept(tile))
        };
        // Along a wall of the north or the west one sees them from where one looks.
        let along = |flight: &Flight| {
            let shut = |side: Side| {
                let mut beside = flight.steps().map(|tile| moved(tile, side, 1));
                let room = below.room(flight.foot);
                beside.all(|tile| below.room(tile) != room || !below.is_walkable(tile))
            };
            let (seen, hidden) = if flight.up.is_across() {
                (Side::West, Side::East)
            } else {
                (Side::North, Side::South)
            };
            match (shut(seen), shut(hidden)) {
                (true, _) => 0,
                (false, true) => 1,
                _ => 2,
            }
        };
        let tiles = self.design.all().tiles();
        let mut ways: Vec<Flight> = tiles
            .flat_map(|foot| Side::ALL.map(|up| Flight { foot, up }))
            .filter(fits)
            .collect();
        dice.shuffle(&mut ways);
        ways.sort_by_key(|flight| {
            let spares = flight.steps().filter(|&tile| below.is_kept(tile)).count();
            (spares, along(flight), below.room(flight.foot) != hall)
        });
        ways.into_iter().find(|flight| {
            let (steps, shaft): (Vec<Tile>, Vec<Tile>) =
                (flight.steps().collect(), flight.shaft().collect());
            self.is_all_reached(below, &steps)
                && self.is_reached_from(&[flight.head()], above, &shaft)
        })
    }

    /// Furnishes the storey `canvas` is of, if one gets there.
    pub(super) fn furnish_above(&self, canvas: &mut Canvas, dice: &mut Dice) {
        let shut = !self.is_reached(canvas.storey) || self.design.kind.is_lofty();
        if shut || self.copy_furniture(canvas) {
            return;
        }
        let rooms = self.rooms(canvas);
        let kind = self.design.kind;
        for &room in &rooms {
            match kind.usage_above(canvas.storey, room, rooms.len() == 1) {
                RoomUse::Bedroom => {
                    let (bed, beds) = match kind {
                        BuildingKind::Barracks => (art::BED, 5),
                        BuildingKind::Manor => (art::WIDE_BED, 1),
                        BuildingKind::Inn if rooms.len() == 1 => (art::BED, 4),
                        _ if room == HALL => (art::WIDE_BED, 1),
                        _ => (art::BED, 1),
                    };
                    let sleep = [(bed, beds), (art::DRAWERS, 1), (art::ARMOIRE, 1)];
                    self.fill(canvas, dice, room, Anywhere, &sleep);
                    let extra = [art::VASE, art::BENCH, art::CANDELABRA, art::WRITING_TABLE];
                    let extra = [(dice.pick(&extra), 1)];
                    self.fill(canvas, dice, room, Anywhere, &extra);
                }
                RoomUse::Study => {
                    if kind == BuildingKind::Library && room == HALL {
                        let (_, deep) = self.design.size();
                        let first = self.design.inside() + 2;
                        self.set_rows(canvas, first, deep, 3, case(self.design.front));
                    }
                    let study = [
                        (art::BOOKCASE, 4),
                        (art::WRITING_TABLE, 1),
                        (art::CANDELABRA, 1),
                        (art::VASE, 1),
                    ];
                    self.fill(canvas, dice, room, Anywhere, &study);
                }
                RoomUse::Store => {
                    let store = [(art::CRATE, 3), (art::BARREL, 2), (art::SACK, 1)];
                    self.fill(canvas, dice, room, Anywhere, &store);
                }
                _ => {
                    let own = Canvas::room_of(self.number, room);
                    let tiles = self.design.all().tiles();
                    let more = tiles.filter(|&tile| canvas.room(tile) == own).count() as i32 / 50;
                    self.set_tables(canvas, dice, 1 + more);
                    let sit = [art::SPINNING_WHEEL, art::BOOKCASE, art::SHELF, art::DRESSER];
                    let sit = [
                        (dice.pick(&sit), 1 + more),
                        (art::BENCH, 1 + more),
                        (art::POTTED, 1),
                    ];
                    self.fill(canvas, dice, room, Anywhere, &sit);
                }
            }
        }
    }
}
