//! Buildings: what each kind is for, how its rooms are laid out and what stands in them.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::art::{self, Furniture, RoofSet, WallSet};
use super::canvas::{Area, Canvas, Dice, Ground, OUTDOORS, STOREY, Side, Tile, moved};
use super::drawn::{Storey, Turned};
use super::upstairs::Flight;

/// What a building of the city is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildingKind {
    /// Somebody's home.
    House,
    /// A great house with wings, in a garden of its own.
    Manor,
    /// A temple of the Mother of Protection.
    Temple,
    /// A bank.
    Bank,
    /// An Exchange House, where magic stones become gold.
    Exchange,
    /// The hall of the Explorers' Guild.
    Guildhall,
    /// Where the Crown's officers sit.
    TownHall,
    /// A library.
    Library,
    /// An inn, with rooms to let.
    Inn,
    /// A stable.
    Stable,
    /// A smithy: an anvil and a forge.
    Smithy,
    /// The guard's barracks.
    Barracks,
    /// The mages' tower.
    MageTower,
    /// A lighthouse.
    Lighthouse,
    /// A theatre.
    Theatre,
    /// Public baths.
    Baths,
    /// A warehouse.
    Warehouse,
    /// A shop of armor.
    Armorer,
    /// A shop of weapons and tools.
    Weaponsmith,
    /// An apothecary.
    Apothecary,
    /// A shop of what one takes below.
    Provisioner,
    /// A bakery.
    Bakery,
    /// A tavern.
    Tavern,
    /// A tailor.
    Tailor,
    /// A carpenter.
    Carpenter,
}

impl BuildingKind {
    /// Every kind.
    pub const ALL: [Self; 25] = [
        Self::House,
        Self::Manor,
        Self::Temple,
        Self::Bank,
        Self::Exchange,
        Self::Guildhall,
        Self::TownHall,
        Self::Library,
        Self::Inn,
        Self::Stable,
        Self::Smithy,
        Self::Barracks,
        Self::MageTower,
        Self::Lighthouse,
        Self::Theatre,
        Self::Baths,
        Self::Warehouse,
        Self::Armorer,
        Self::Weaponsmith,
        Self::Apothecary,
        Self::Provisioner,
        Self::Bakery,
        Self::Tavern,
        Self::Tailor,
        Self::Carpenter,
    ];

    /// Whether it is a shop, which takes the lot of a house.
    #[must_use]
    pub const fn is_trade(self) -> bool {
        matches!(
            self,
            Self::Armorer
                | Self::Weaponsmith
                | Self::Apothecary
                | Self::Provisioner
                | Self::Bakery
                | Self::Tavern
                | Self::Tailor
                | Self::Carpenter
        )
    }

    /// Whether somebody lives there and nobody is served.
    #[must_use]
    pub const fn is_home(self) -> bool {
        matches!(self, Self::House | Self::Manor)
    }

    /// The sign that hangs by its door, as it is seen from the south.
    const fn sign(self) -> Option<u16> {
        // The client has two graphics of each sign, one a side, from its first sign up.
        let nth = match self {
            Self::House | Self::Manor => return None,
            Self::Library => 0,
            Self::Bakery => 7,
            Self::Tailor => 8,
            Self::MageTower => 12,
            Self::Carpenter => 13,
            Self::Warehouse => 14,
            Self::Inn => 15,
            Self::Stable => 17,
            Self::Armorer => 21,
            Self::Tavern => 23,
            Self::Apothecary => 24,
            Self::Smithy => 25,
            Self::Provisioner => 27,
            Self::Weaponsmith => 34,
            Self::Barracks => 55,
            Self::Exchange => 58,
            Self::Bank => 59,
            Self::Theatre => 60,
            Self::Temple | Self::Guildhall | Self::TownHall | Self::Lighthouse | Self::Baths => 30,
        };
        Some(0x0B95 + 2 * nth + 1)
    }

    /// Tiles of its door.
    const fn door(self) -> i32 {
        match self {
            Self::Temple
            | Self::Guildhall
            | Self::TownHall
            | Self::Library
            | Self::Barracks
            | Self::Theatre
            | Self::Baths
            | Self::Stable
            | Self::Warehouse => 2,
            _ => 1,
        }
    }

    /// Storeys of a public building; `None` where the district says.
    pub(super) const fn storeys(self) -> Option<i32> {
        match self {
            Self::Temple | Self::Guildhall | Self::TownHall | Self::Library | Self::Inn => Some(2),
            Self::Theatre | Self::Barracks | Self::Manor | Self::Exchange | Self::Bank => Some(2),
            Self::Stable | Self::Smithy | Self::Warehouse | Self::Baths => Some(1),
            Self::MageTower => Some(4),
            Self::Lighthouse => Some(5),
            _ => None,
        }
    }

    /// Whether its roof is flat whatever the district builds.
    pub(super) const fn is_tower(self) -> bool {
        matches!(self, Self::MageTower | Self::Lighthouse)
    }

    /// Whether it serves over a counter.
    pub(super) const fn has_counter(self) -> bool {
        self.is_trade() || matches!(self, Self::Bank | Self::Exchange | Self::Inn)
    }

    /// How deep the rooms at its back are and how many, in a building `wide` and `deep`.
    fn back_rooms(self, wide: i32, deep: i32) -> Option<(i32, i32)> {
        let rooms = |least: i32, depth: i32, count: i32| {
            (deep >= least).then_some((depth, count.clamp(1, wide / 4)))
        };
        match self {
            Self::House => rooms(8, (deep * 2 / 5).max(4), if wide >= 9 { 2 } else { 1 }),
            Self::Manor => rooms(9, 4, 3),
            Self::Bank => rooms(11, 4, 1),
            Self::Exchange => rooms(11, 4, 2),
            Self::Guildhall | Self::TownHall | Self::Baths => rooms(12, 5, 3),
            Self::Barracks => rooms(12, 5, 2),
            Self::Inn => rooms(12, 5, wide / 5),
            Self::Library => rooms(14, 5, 2),
            _ if self.is_trade() => rooms(11, 4, 1),
            _ => None,
        }
    }
}

/// A building to raise: everything the layout decided about it.
#[derive(Debug, Clone)]
pub(super) struct Design {
    pub(super) kind: BuildingKind,
    /// Its rooms, walls of the south and east sides included. Those of the north and west
    /// sides stand on the tiles round it.
    pub(super) lot: Area,
    /// Rooms built on at its back.
    pub(super) wing: Option<Area>,
    /// The side its door is on.
    pub(super) front: Side,
    pub(super) storeys: i32,
    pub(super) wall: &'static WallSet,
    /// `None` for a terrace.
    pub(super) roof: Option<&'static RoofSet>,
    pub(super) floor: [u16; 4],
    /// Whether it may have a door at its back.
    pub(super) back_door: bool,
    /// How it is inside, when somebody drew it.
    pub(super) drawn: Option<Arc<Turned>>,
}

/// What a craftsman works at, that the shard has to put there itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fixture {
    /// An anvil.
    Anvil,
    /// A forge.
    Forge,
}

/// A building once its rooms are on the canvas.
#[derive(Debug, Clone)]
pub(super) struct Raised {
    pub(super) design: Design,
    /// From 1, in the district.
    pub(super) number: u32,
    /// The tile just outside its door.
    pub(super) step: Tile,
    /// Where whoever serves there stands.
    pub(super) post: Option<Tile>,
    /// Where its sign hangs, and the sign.
    pub(super) sign: Option<(Tile, u16)>,
    pub(super) fixtures: Vec<(Fixture, Tile)>,
    /// The stairs up from each storey, from the ground.
    pub(super) stairs: Vec<Flight>,
}

/// The room one walks into.
pub(super) const HALL: u32 = 1;
/// The room in the wing; those at the back come after [`HALL`] and before it.
pub(super) const WING: u32 = 15;

impl Design {
    /// The storey `storey` of its drawing, if it was drawn.
    pub(super) fn storey_drawn(&self, storey: i32) -> Option<&Storey> {
        self.drawn.as_ref()?.storeys.get(storey as usize)
    }

    /// The tile a tile of its drawing is.
    pub(super) const fn drawn_tile(&self, (x, y): Tile) -> Tile {
        (self.lot.west - 1 + x, self.lot.north - 1 + y)
    }

    /// Lays the rooms and the doorways it was drawn with on the storey `canvas` is of. Whether it
    /// was drawn.
    pub(super) fn copy_drawing(&self, canvas: &mut Canvas, number: u32) -> bool {
        let Some(storey) = self.storey_drawn(canvas.storey) else {
            return false;
        };
        for &(tile, room) in &storey.rooms {
            canvas.enclose(self.drawn_tile(tile), Canvas::room_of(number, room));
        }
        for &(tile, side) in &storey.doors {
            canvas.open(self.drawn_tile(tile), side);
        }
        true
    }

    /// Tiles along its front, and from its front to its back.
    pub(super) fn size(&self) -> (i32, i32) {
        let (w, h) = (self.lot.width(), self.lot.height());
        if self.front.is_across() {
            (w, h)
        } else {
            (h, w)
        }
    }

    /// The tile `along` its front from the north or the west, and `deep` behind it.
    pub(super) fn at(&self, along: i32, deep: i32) -> Tile {
        let lot = &self.lot;
        match self.front {
            Side::North => (lot.west + along, lot.north + deep),
            Side::South => (lot.west + along, lot.south - deep),
            Side::West => (lot.west + deep, lot.north + along),
            Side::East => (lot.east - deep, lot.north + along),
        }
    }

    const fn back(&self) -> Side {
        match self.front {
            Side::North => Side::South,
            Side::South => Side::North,
            Side::West => Side::East,
            Side::East => Side::West,
        }
    }

    /// The first tile behind its front that no wall stands on.
    pub(super) const fn inside(&self) -> i32 {
        matches!(self.front, Side::South | Side::East) as i32
    }

    /// Every rectangle of rooms, and whether its ridge runs east to west: along the front of
    /// the house, and out from the back of it on a wing.
    fn wings(&self) -> impl Iterator<Item = (Area, bool)> {
        let across = self.front.is_across();
        std::iter::once((self.lot, across)).chain(self.wing.map(|wing| (wing, !across)))
    }

    pub(super) fn all(&self) -> Area {
        self.wing.map_or(self.lot, |wing| {
            Area::new(
                self.lot.west.min(wing.west),
                self.lot.north.min(wing.north),
                self.lot.east.max(wing.east),
                self.lot.south.max(wing.south),
            )
        })
    }
}

/// How high a roof stands over the walls at `tile` of `wing`, and the piece it has there.
fn slope(roof: &RoofSet, wing: Area, east_to_west: bool, (x, y): Tile) -> (i32, u16) {
    let (from_low, from_high, low, high, ridge) = if east_to_west {
        let ends = (y - wing.north, wing.south - y);
        (ends.0, ends.1, roof.north, roof.south, roof.ridge_ew)
    } else {
        let ends = (x - wing.west, wing.east - x);
        (ends.0, ends.1, roof.west, roof.east, roof.ridge_ns)
    };
    let piece = match from_low.cmp(&from_high) {
        std::cmp::Ordering::Less => low,
        std::cmp::Ordering::Equal => ridge,
        std::cmp::Ordering::Greater => high,
    };
    (from_low.min(from_high) * art::ROOF_STEP, piece)
}

/// The tiles of `things` where something goes through the floor of the storey above.
fn through_the_ceiling(things: &[(Tile, i32, u16)]) -> impl Iterator<Item = Tile> {
    let tall = things
        .iter()
        .filter(|(_, _, id)| art::is_taller_than_a_storey(*id));
    tall.map(|&(tile, _, _)| tile)
}

impl Raised {
    /// Lays the rooms of `design` on the canvas and opens its doors.
    pub(super) fn lay_out(
        canvas: &mut Canvas,
        design: Design,
        number: u32,
        dice: &mut Dice,
    ) -> Self {
        if design.copy_drawing(canvas, number) {
            let step = design.drawn.as_ref().map(|it| design.drawn_tile(it.step));
            let step = step.unwrap_or_else(|| design.lot.middle());
            return Self::standing(canvas, design, number, step);
        }
        let (wide, deep) = design.size();
        let of = |room: u32| Canvas::room_of(number, room);
        for tile in design.lot.tiles() {
            canvas.enclose(tile, of(HALL));
        }
        for tile in design.wing.into_iter().flat_map(Area::tiles) {
            canvas.enclose(tile, of(WING));
        }
        let mut rooms = vec![HALL];
        if let Some((depth, count)) = design.kind.back_rooms(wide, deep) {
            for along in 0..wide {
                let room = HALL + 1 + (along * count / wide) as u32;
                for behind in deep - depth..deep {
                    canvas.enclose(design.at(along, behind), of(room));
                }
            }
            rooms.extend((0..count as u32).map(|room| HALL + 1 + room));
        }
        design.mark_gables(canvas);

        let middle = wide / 2;
        let door = match design.kind {
            BuildingKind::House => dice.range(2, wide - 3),
            _ if design.kind.has_counter() => 2,
            _ => middle,
        };
        let entrance = (0..wide).map(|by| {
            let step = (by + 1) / 2 * if by % 2 == 0 { 1 } else { -1 };
            design.at((door + step).rem_euclid(wide), 0)
        });
        let entrance = entrance
            .into_iter()
            .find(|&tile| canvas.can_open(tile, design.front))
            .unwrap_or_else(|| design.at(door, 0));
        canvas.open(entrance, design.front);
        if design.kind.door() == 2 {
            let (x, y) = entrance;
            let beside = if design.front.is_across() {
                (x + 1, y)
            } else {
                (x, y + 1)
            };
            if canvas.can_open(beside, design.front) {
                canvas.open(beside, design.front);
            }
        }
        join(canvas, &design, number, &rooms, dice);
        if design.back_door {
            let last = rooms.last().map_or(HALL, |&room| room);
            back_door(canvas, &design, of(last), dice);
        }
        let step = moved(entrance, design.front, 1);
        Self::standing(canvas, design, number, step)
    }

    /// The building `design` is of, with its door before `step`.
    fn standing(canvas: &Canvas, design: Design, number: u32, step: Tile) -> Self {
        let mut raised = Self {
            design,
            number,
            step,
            post: None,
            sign: None,
            fixtures: Vec::new(),
            stairs: Vec::new(),
        };
        raised.hang_sign(canvas);
        raised
    }

    /// Hangs the sign beside the door, out of its way.
    fn hang_sign(&mut self, canvas: &Canvas) {
        let Some(sign) = self.design.kind.sign() else {
            return;
        };
        let across = self.design.front.is_across();
        let (x, y) = self.step;
        let beside = [1, -1, 2, -2, 3].map(|by| if across { (x + by, y) } else { (x, y + by) });
        let place = beside
            .into_iter()
            .find(|&tile| canvas.is_own(tile) && canvas.is_outdoors(tile) && !canvas.is_kept(tile));
        // On a side that looks east or west the sign is the other of the pair.
        self.sign = place.map(|tile| (tile, if across { sign } else { sign - 1 }));
    }

    /// Whether `tile` is one of its own.
    pub(super) fn owns(&self, canvas: &Canvas, tile: Tile) -> bool {
        canvas.building(tile) == self.number
    }

    /// Its floors, one a storey, and what it is covered with.
    pub(super) fn cover(&self, canvas: &mut Canvas, dice: &mut Dice) {
        let design = &self.design;
        let top = design.storeys * STOREY;
        let own: Vec<Tile> = design
            .all()
            .tiles()
            .filter(|&tile| self.owns(canvas, tile))
            .collect();
        for &tile in &own {
            if canvas.ground(tile) != Ground::Water {
                canvas.put(tile, 0, dice.pick(&design.floor));
            }
            for storey in 1..design.storeys {
                if self.has_floor(storey, tile) {
                    let floor = dice.pick(&self.floor_above());
                    canvas.put(tile, storey * STOREY, floor);
                }
            }
            let Some(roof) = design.roof else {
                canvas.put(tile, top, art::FLOOR_ABOVE);
                continue;
            };
            let over = design.wings().filter(|(wing, _)| {
                // A wing's roof runs on into the house's until the house's is higher.
                wing.contains(tile) || (*wing != design.lot && self.runs_on(*wing, tile))
            });
            let highest = over
                .map(|(wing, ridge)| {
                    let span = self.stretched(wing);
                    slope(roof, span, ridge, tile)
                })
                .max_by_key(|&(z, _)| z);
            if let Some((z, piece)) = highest {
                canvas.put(tile, top + z, piece);
            }
        }
        if design.roof.is_none() {
            self.edge_with_parapet(canvas, top);
        } else {
            self.fill_gables(canvas, top);
        }
        if design.kind == BuildingKind::Lighthouse {
            canvas.put(design.lot.middle(), top, 0x0E31);
        }
    }

    /// The wing's rectangle taken as far as the front of the house.
    fn stretched(&self, wing: Area) -> Area {
        let lot = self.design.lot;
        if wing == lot {
            return wing;
        }
        match self.design.front {
            Side::North => Area {
                north: lot.north,
                ..wing
            },
            Side::South => Area {
                south: lot.south,
                ..wing
            },
            Side::West => Area {
                west: lot.west,
                ..wing
            },
            Side::East => Area {
                east: lot.east,
                ..wing
            },
        }
    }

    /// Whether `tile` is in the back half of the house, in line with the wing.
    fn runs_on(&self, wing: Area, tile: Tile) -> bool {
        let (lot, middle) = (self.design.lot, self.design.lot.middle());
        let behind = match self.design.front {
            Side::North => tile.1 > middle.1,
            Side::South => tile.1 <= middle.1,
            Side::West => tile.0 > middle.0,
            Side::East => tile.0 <= middle.0,
        };
        lot.contains(tile) && behind && self.stretched(wing).contains(tile)
    }

    /// Low walls round a flat roof.
    fn edge_with_parapet(&self, canvas: &mut Canvas, top: i32) {
        let [south, corner, east, post] = self.design.wall.parapet;
        let pieces: Vec<(Tile, u16)> = {
            let inside = |tile: Tile| u32::from(self.owns(canvas, tile));
            let around = self.design.all().grown(1).tiles();
            around
                .filter_map(|tile| {
                    let (x, y) = tile;
                    let piece = match canvas.walls(tile, inside) {
                        (true, true) => corner,
                        (true, false) => south,
                        (false, true) => east,
                        (false, false) => {
                            return (inside(tile) != inside((x + 1, y + 1)))
                                .then_some((tile, post));
                        }
                    };
                    Some((tile, piece))
                })
                .collect()
        };
        for (tile, piece) in pieces {
            canvas.put(tile, top, piece);
        }
    }

    /// Fills the walls up to the roof at the ends one can see, with a window in the attic of a
    /// tall one.
    fn fill_gables(&self, canvas: &mut Canvas, top: i32) {
        let Some(roof) = self.design.roof else { return };
        let wall = self.design.wall;
        let wings: Vec<(Area, bool)> = self.design.wings().collect();
        for (wing, ridge) in wings {
            for tile in gable_end(wing, ridge) {
                let (up, _) = slope(roof, wing, ridge, tile);
                let next = moved(tile, if ridge { Side::East } else { Side::South }, 1);
                // Over a door somebody drew under the gable of a low house there is none.
                let door = self.design.storeys == 1 && canvas.is_opened(tile);
                if up == 0 || door || self.owns(canvas, next) {
                    continue;
                }
                let attic = up >= 3 * art::ROOF_STEP && {
                    let (x, y) = tile;
                    let (north, west) = (y - wing.north, x - wing.west);
                    let along = if ridge {
                        (north, wing.height())
                    } else {
                        (west, wing.width())
                    };
                    along.0 == along.1 / 2
                };
                let id = match (ridge, attic) {
                    (true, false) => wall.east,
                    (true, true) => wall.window_east,
                    (false, false) => wall.south,
                    (false, true) => wall.window_south,
                };
                canvas.put(tile, top - STOREY + up, id);
            }
        }
    }
}

/// The tiles under the gable one can see of a roof over `wing`: its east end when the ridge runs
/// east to west, its south end when it runs north to south.
fn gable_end(wing: Area, ridge_east_to_west: bool) -> impl Iterator<Item = Tile> {
    let end = if ridge_east_to_west {
        Area {
            west: wing.east,
            ..wing
        }
    } else {
        Area {
            north: wing.south,
            ..wing
        }
    };
    end.tiles()
}

impl Design {
    /// Keeps doors out from under a gable of a house of one storey.
    fn mark_gables(&self, canvas: &mut Canvas) {
        if self.storeys > 1 || self.roof.is_none() {
            return;
        }
        for (wing, ridge) in self.wings() {
            let side = if ridge { Side::East } else { Side::South };
            for tile in gable_end(wing, ridge) {
                // Where the wing runs into the house there is no gable to see.
                if canvas.building(moved(tile, side, 1)) != canvas.building(tile) {
                    canvas.mark_gable(tile);
                }
            }
        }
    }
}

/// Opens a doorway from every room of a building at the back to the hall, and from the one of its
/// wing to any of `rooms`. A room that has no wall to open is part of the one it touches.
pub(super) fn join(
    canvas: &mut Canvas,
    design: &Design,
    number: u32,
    rooms: &[u32],
    dice: &mut Dice,
) {
    let of = |room: u32| Canvas::room_of(number, room);
    let hall = of(HALL);
    for &room in &rooms[1..] {
        if !connect(canvas, design, of(room), |next| next == hall, dice) {
            repaint(canvas, design, of(room), hall);
        }
    }
    if design.wing.is_some() {
        let own = |next: u32| rooms.iter().any(|&room| next == of(room));
        if !connect(canvas, design, of(WING), own, dice) {
            let edge = design.wing.into_iter().flat_map(|wing| wing.grown(1).rim());
            let beside = edge.map(|tile| canvas.room(tile)).find(|&room| own(room));
            repaint(canvas, design, of(WING), beside.unwrap_or(hall));
        }
    }
}

/// Opens a doorway between `room` and one that `to` says. Whether there was a wall to open.
fn connect(
    canvas: &mut Canvas,
    design: &Design,
    room: u32,
    to: impl Fn(u32) -> bool,
    dice: &mut Dice,
) -> bool {
    let inside = design
        .all()
        .tiles()
        .filter(|&tile| canvas.room(tile) == room);
    let ways: Vec<(Tile, Side)> = inside
        .flat_map(|tile| Side::ALL.map(|side| (tile, side)))
        .filter(|&(tile, side)| {
            to(canvas.room(moved(tile, side, 1)))
                && canvas.can_open(tile, side)
                // A tile of the way in must not be the one a wall stands on.
                && clear_beyond(canvas, tile, side)
        })
        .collect();
    if ways.is_empty() {
        return false;
    }
    let (tile, side) = dice.pick(&ways);
    canvas.open(tile, side);
    true
}

/// Whether one can go on two tiles each way through the doorway from `tile` to `side`: no wall
/// stands across.
fn clear_beyond(canvas: &Canvas, tile: Tile, side: Side) -> bool {
    let stands = |tile: Tile| {
        let (south, east) = canvas.walls(tile, |tile| canvas.room(tile));
        let (x, y) = tile;
        south || east || canvas.room(tile) != canvas.room((x + 1, y + 1))
    };
    let (near, far) = (tile, moved(tile, side, 1));
    // The wall that opens stands on one of the two; the other must be bare, and so must the
    // tile past the one it stands on.
    match side {
        Side::South | Side::East => !stands(far) && !stands(moved(near, side, -1)),
        Side::North | Side::West => !stands(near) && !stands(moved(far, side, 1)),
    }
}

/// Opens a door at the back of the house, when what lies behind it is the district's own open
/// ground.
fn back_door(canvas: &mut Canvas, design: &Design, room: u32, dice: &mut Dice) {
    let side = design.back();
    let ways: Vec<Tile> = design
        .all()
        .tiles()
        .filter(|&tile| canvas.room(tile) == room)
        .filter(|&tile| {
            (1..=2).all(|by| {
                let behind = moved(tile, side, by);
                canvas.is_own(behind) && canvas.is_outdoors(behind)
            }) && canvas.can_open(tile, side)
                && clear_beyond(canvas, tile, side)
        })
        .collect();
    if !ways.is_empty() {
        canvas.open(dice.pick(&ways), side);
    }
}

fn repaint(canvas: &mut Canvas, design: &Design, room: u32, with: u32) {
    for tile in design.all().tiles() {
        if canvas.room(tile) == room {
            canvas.enclose(tile, with);
        }
    }
}

/// Stands the walls of every building of the canvas, on its storey.
pub(super) fn wall_in(canvas: &mut Canvas, buildings: &[Raised]) {
    let mut stands = Vec::new();
    for tile in canvas.area.grown(-1).tiles() {
        let (x, y) = tile;
        let around = [tile, (x + 1, y), (x, y + 1), (x + 1, y + 1)];
        let number = around.into_iter().map(|tile| canvas.building(tile));
        let Some(number) = number.into_iter().find(|&number| number > 0) else {
            continue;
        };
        let room = |tile: Tile| canvas.room(tile);
        let wall = buildings[number as usize - 1].design.wall;
        let id = match canvas.walls(tile, room) {
            _ if canvas.is_opened(tile) => continue,
            (true, true) => wall.corner,
            (south, east) if south || east => {
                let next = if south { (x, y + 1) } else { (x + 1, y) };
                let outside = room(tile) == OUTDOORS || room(next) == OUTDOORS;
                let window = outside && has_window(canvas, tile, south);
                match (south, window) {
                    (true, false) => wall.south,
                    (true, true) => wall.window_south,
                    (false, false) => wall.east,
                    (false, true) => wall.window_east,
                }
            }
            _ if room(tile) != room((x + 1, y + 1)) => wall.post,
            _ => continue,
        };
        stands.push((tile, id));
    }
    for (tile, id) in stands {
        canvas.put(tile, 0, id);
        canvas.make_solid(tile);
    }
}

/// Whether the wall on `tile` has a window: every third one along a straight run, clear of the
/// doors and the corners.
pub(super) fn has_window(canvas: &Canvas, (x, y): Tile, south: bool) -> bool {
    let (along, beside) = if south {
        (x, [(x - 1, y), (x + 1, y)])
    } else {
        (y, [(x, y - 1), (x, y + 1)])
    };
    let room = |tile: Tile| canvas.room(tile);
    let here = canvas.walls((x, y), room);
    along.rem_euclid(3) == 1
        && beside
            .iter()
            .all(|&tile| canvas.walls(tile, room) == here && !canvas.is_opened(tile))
}

/// Which side of the counter something goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Where {
    Anywhere,
    /// With whoever serves.
    Behind,
    /// With whoever is served.
    Before,
}

use Where::{Anywhere, Before, Behind};

impl Raised {
    /// Puts in the counter, whoever serves and the furniture.
    pub(super) fn furnish(&mut self, canvas: &mut Canvas, dice: &mut Dice) {
        use BuildingKind as Kind;
        if self.copy_furniture(canvas) {
            let post = self.design.storey_drawn(0).and_then(|it| it.post);
            self.post = post.map(|tile| self.design.drawn_tile(tile));
            return;
        }
        let (wide, deep) = self.design.size();
        let inside = self.design.inside();
        let kind = self.design.kind;
        let counter = kind.has_counter().then_some(inside + 3);
        if let Some(counter) = counter {
            self.set_counter(canvas, counter, wide, dice);
        } else if !kind.is_home() {
            self.take_post(canvas, wide, deep);
        }
        let back = HALL + 1;
        let kitchen = HALL + 2;
        match kind {
            Kind::House | Kind::Manor => {
                let split = canvas.building(self.design.at(1, deep - 2)) == self.number
                    && canvas.room(self.design.at(wide / 2, deep - 2))
                        != Canvas::room_of(self.number, HALL);
                let bedroom = if split { back } else { HALL };
                let bed = if wide >= 9 { art::WIDE_BED } else { art::BED };
                self.fill(
                    canvas,
                    dice,
                    bedroom,
                    Anywhere,
                    &[(bed, 1), (art::ARMOIRE, 1)],
                );
                self.fill(canvas, dice, bedroom, Anywhere, &[(art::DRAWERS, 1)]);
                self.fill(canvas, dice, HALL, Anywhere, &[(art::FIREPLACE, 1)]);
                self.set_tables(canvas, dice, 1 + i32::from(kind == Kind::Manor));
                let extra = [art::SHELF, art::DRESSER, art::BENCH, art::SPINNING_WHEEL];
                let extra = [(dice.pick(&extra), 1), (dice.pick(&PLANTS), 1)];
                self.fill(canvas, dice, HALL, Anywhere, &extra);
                let cook = [
                    (art::OVEN, 1),
                    (art::SHELF, 1),
                    (art::SACK, 1),
                    (art::BARREL, 1),
                ];
                self.fill(canvas, dice, kitchen, Anywhere, &cook);
                let study = [(art::BOOKCASE, 3), (art::WRITING_TABLE, 1), (art::VASE, 1)];
                self.fill(canvas, dice, HALL + 3, Anywhere, &study);
                self.fill(
                    canvas,
                    dice,
                    WING,
                    Anywhere,
                    &[(art::BED, 1), (art::DRAWERS, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    WING,
                    Anywhere,
                    &[(dice.clone().pick(&STORES), 2)],
                );
            }
            Kind::Temple => {
                self.set_altar(canvas, wide, deep);
                self.set_rows(canvas, inside + 3, deep - 6, 2, pew(self.design.front));
                let holy = [(art::ANKH, 1), (art::CANDELABRA, 4), (art::VASE, 2)];
                self.fill(canvas, dice, HALL, Anywhere, &holy);
            }
            Kind::Bank | Kind::Exchange => {
                let office = [(art::BOOKCASE, 2), (art::DRAWERS, 2), (art::CANDELABRA, 1)];
                self.fill(canvas, dice, HALL, Behind, &office);
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Before,
                    &[(art::BENCH, 2), (art::POTTED, 2)],
                );
                let vault = [(art::CRATE, 3), (art::ARMOIRE, 2), (art::WRITING_TABLE, 1)];
                self.fill(canvas, dice, back, Anywhere, &vault);
                self.fill(canvas, dice, kitchen, Anywhere, &vault);
            }
            Kind::Guildhall | Kind::TownHall => {
                self.set_long_table(canvas, wide, deep);
                let hall = [
                    (art::STATUE_INDOORS, 2),
                    (art::CANDELABRA, 3),
                    (art::BENCH, 3),
                ];
                self.fill(canvas, dice, HALL, Anywhere, &hall);
                for room in back..back + 3 {
                    let office = [(art::BOOKCASE, 3), (art::WRITING_TABLE, 1), (art::VASE, 1)];
                    self.fill(canvas, dice, room, Anywhere, &office);
                }
            }
            Kind::Library => {
                self.set_rows(canvas, inside + 2, deep, 3, case(self.design.front));
                let hall = [
                    (art::BOOKCASE, 9),
                    (art::WRITING_TABLE, 2),
                    (art::CANDELABRA, 2),
                ];
                self.fill(canvas, dice, HALL, Anywhere, &hall);
                self.fill(canvas, dice, back, Anywhere, &[(art::BOOKCASE, 6)]);
                self.fill(canvas, dice, kitchen, Anywhere, &[(art::BOOKCASE, 6)]);
            }
            Kind::Inn => {
                self.set_tables(canvas, dice, 3);
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Anywhere,
                    &[(art::FIREPLACE, 1), (art::POTTED, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Behind,
                    &[(art::BARREL, 3), (art::SHELF, 2)],
                );
                for room in back..WING {
                    self.fill(
                        canvas,
                        dice,
                        room,
                        Anywhere,
                        &[(art::BED, 1), (art::DRAWERS, 1)],
                    );
                }
            }
            Kind::Stable => {
                let stalls = [
                    (art::TROUGH, 3),
                    (art::HAY, 7),
                    (art::BARREL, 1),
                    (art::SACK, 2),
                ];
                self.fill(canvas, dice, HALL, Anywhere, &stalls);
            }
            Kind::Smithy => {
                self.set_forge(canvas, dice);
                let work = [
                    (art::BARREL, 2),
                    (art::CRATE, 3),
                    (art::SHELF, 1),
                    (art::SACK, 1),
                ];
                self.fill(canvas, dice, HALL, Anywhere, &work);
            }
            Kind::Barracks => {
                self.set_tables(canvas, dice, 3);
                let hall = [(art::ARMOIRE, 3), (art::BENCH, 3), (art::BARREL, 1)];
                self.fill(canvas, dice, HALL, Anywhere, &hall);
                self.fill(
                    canvas,
                    dice,
                    back,
                    Anywhere,
                    &[(art::BED, 4), (art::DRAWERS, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    kitchen,
                    Anywhere,
                    &[(art::BED, 4), (art::DRAWERS, 1)],
                );
            }
            Kind::MageTower => {
                let study = [
                    (art::BOOKCASE, 6),
                    (art::WRITING_TABLE, 1),
                    (art::BRAZIER, 2),
                ];
                self.fill(canvas, dice, HALL, Anywhere, &study);
            }
            Kind::Lighthouse => {
                let store = [(art::BARREL, 3), (art::CRATE, 2), (art::BED, 1)];
                self.fill(canvas, dice, HALL, Anywhere, &store);
            }
            Kind::Theatre => {
                self.set_rows(canvas, inside + 3, deep - 6, 2, pew(self.design.front));
                let stage = [
                    (art::CANDELABRA, 4),
                    (art::DRESS_FORM, 2),
                    (art::STATUE_INDOORS, 2),
                ];
                self.fill(canvas, dice, HALL, Anywhere, &stage);
            }
            Kind::Baths => {
                let hall = [(art::POTTED, 5), (art::BENCH, 4), (art::VASE, 2)];
                self.fill(canvas, dice, HALL, Anywhere, &hall);
                for room in back..back + 3 {
                    self.fill(
                        canvas,
                        dice,
                        room,
                        Anywhere,
                        &[(art::BENCH, 2), (art::ARMOIRE, 1)],
                    );
                }
            }
            Kind::Warehouse => {
                self.stack(canvas, wide, deep, dice);
                let store = [(art::CRATE, 6), (art::BARREL, 5), (art::SACK, 3)];
                self.fill(canvas, dice, HALL, Anywhere, &store);
            }
            Kind::Tavern => {
                self.set_tables(canvas, dice, 2);
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Behind,
                    &[(art::BARREL, 3), (art::SHELF, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Before,
                    &[(art::BENCH, 1), (art::POTTED, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    back,
                    Anywhere,
                    &[(art::BARREL, 4), (art::OVEN, 1)],
                );
            }
            Kind::Bakery => {
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Behind,
                    &[(art::OVEN, 1), (art::SACK, 2)],
                );
                self.fill(
                    canvas,
                    dice,
                    back,
                    Anywhere,
                    &[(art::OVEN, 1), (art::SACK, 3)],
                );
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Before,
                    &[(art::BENCH, 1), (art::POTTED, 1)],
                );
            }
            Kind::Tailor => {
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Behind,
                    &[(art::LOOM, 1), (art::SPINNING_WHEEL, 1)],
                );
                self.fill(canvas, dice, HALL, Before, &[(art::DRESS_FORM, 2)]);
                self.fill(
                    canvas,
                    dice,
                    back,
                    Anywhere,
                    &[(art::LOOM, 1), (art::ARMOIRE, 2)],
                );
            }
            Kind::Apothecary => {
                self.fill(canvas, dice, HALL, Behind, &[(art::SHELF, 4)]);
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Before,
                    &[(art::POTTED, 2), (art::BENCH, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    back,
                    Anywhere,
                    &[(art::BED, 1), (art::SHELF, 3)],
                );
            }
            Kind::Armorer | Kind::Weaponsmith => {
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Behind,
                    &[(art::ARMOIRE, 2), (art::CRATE, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Before,
                    &[(art::DRESS_FORM, 1), (art::BARREL, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    back,
                    Anywhere,
                    &[(art::CRATE, 4), (art::BARREL, 1)],
                );
            }
            Kind::Provisioner | Kind::Carpenter => {
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Behind,
                    &[(art::SHELF, 2), (art::CRATE, 2)],
                );
                self.fill(
                    canvas,
                    dice,
                    HALL,
                    Before,
                    &[(art::BARREL, 2), (art::SACK, 1)],
                );
                self.fill(
                    canvas,
                    dice,
                    back,
                    Anywhere,
                    &[(art::CRATE, 4), (art::BARREL, 2)],
                );
            }
        }
    }

    /// Puts in what the storey `canvas` is of was drawn with. Whether it was drawn.
    pub(super) fn copy_furniture(&self, canvas: &mut Canvas) -> bool {
        let Some(storey) = self.design.storey_drawn(canvas.storey) else {
            return false;
        };
        for &(tile, z, id) in &storey.things {
            let tile = self.design.drawn_tile(tile);
            canvas.put(tile, z, id);
            canvas.make_solid(tile);
        }
        for tile in through_the_ceiling(&storey.things) {
            if let Some(over) = &mut canvas.over {
                over.make_solid(self.design.drawn_tile(tile));
            }
        }
        true
    }

    /// Lays the pool of the baths, before its floor goes down.
    pub(super) fn dig_pool(&self, canvas: &mut Canvas) {
        if self.design.kind != BuildingKind::Baths {
            return;
        }
        let (wide, deep) = self.design.size();
        for along in 3..wide - 4 {
            for behind in 4..deep - 8 {
                let tile = self.design.at(along, behind);
                canvas.lay(tile, Ground::Water);
            }
        }
    }

    /// Whether every tile of the storey `canvas` is of, in this building, that one could stand on
    /// can be walked to from where one gets to it, with `also` taken: from the door, or from the
    /// head of the stairs.
    pub(super) fn is_all_reached(&self, canvas: &Canvas, also: &[Tile]) -> bool {
        let back = self.design.back();
        let door = [moved(self.step, back, 1), moved(self.step, back, 2)];
        let below = usize::try_from(canvas.storey - 1).ok();
        match below.and_then(|below| self.stairs.get(below)) {
            Some(stairs) => self.is_reached_from(&[stairs.head()], canvas, also),
            None => self.is_reached_from(&door, canvas, also),
        }
    }

    /// [`Self::is_all_reached`], for whoever gets to the storey at `from`.
    pub(super) fn is_reached_from(&self, from: &[Tile], canvas: &Canvas, also: &[Tile]) -> bool {
        let within = self.design.all().grown(1);
        let stands = |tile: Tile| canvas.is_walkable(tile) && !also.contains(&tile);
        let inside = |tile: Tile| {
            stands(tile)
                && (self.owns(canvas, tile) || (canvas.is_opened(tile) && canvas.is_kept(tile)))
        };
        let reached = canvas.reach(from, within, inside);
        within
            .tiles()
            .zip(reached)
            .all(|(tile, reached)| reached || !self.owns(canvas, tile) || !stands(tile))
    }

    /// Puts something on those tiles, unless it would stand in a way or outside `room`.
    fn try_put(&self, canvas: &mut Canvas, room: u32, things: &[(Tile, i32, u16)]) -> bool {
        let tiles: Vec<Tile> = things.iter().map(|&(tile, _, _)| tile).collect();
        let bare = |&tile: &Tile| {
            canvas.is_walkable(tile) && !canvas.is_kept(tile) && canvas.room(tile) == room
        };
        if !tiles.iter().all(bare) || !self.is_all_reached(canvas, &tiles) {
            return false;
        }
        if let Some(over) = &mut canvas.over {
            let mut through: Vec<Tile> = through_the_ceiling(things).collect();
            through.retain(|&tile| self.owns(over, tile) && over.is_walkable(tile));
            let shuts = through.iter().any(|&tile| over.is_kept(tile))
                || !self.is_all_reached(over, &through);
            if !through.is_empty() && self.is_reached(over.storey) && shuts {
                return false;
            }
            for tile in through {
                over.make_solid(tile);
            }
        }
        for &(tile, z, id) in things {
            canvas.put(tile, z, id);
            canvas.make_solid(tile);
        }
        true
    }

    /// Stands furniture against the north and the west walls of `room`, each as many times as it
    /// says while there is somewhere to put it.
    pub(super) fn fill(
        &self,
        canvas: &mut Canvas,
        dice: &mut Dice,
        room: u32,
        place: Where,
        wanted: &[(Furniture, i32)],
    ) {
        let room = Canvas::room_of(self.number, room);
        let counter = self.design.inside() + 3;
        let (_, deep) = self.design.size();
        let depth = |tile: Tile| {
            let (x, y) = self.design.at(0, 0);
            if self.design.front.is_across() {
                (tile.1 - y).abs()
            } else {
                (tile.0 - x).abs()
            }
        };
        let mut spots: Vec<(Tile, bool)> = Vec::new();
        for tile in self.design.all().tiles() {
            let allowed = match place {
                Anywhere => true,
                Behind => (counter + 1..deep).contains(&depth(tile)),
                Before => depth(tile) < counter,
            };
            if canvas.room(tile) != room || !allowed {
                continue;
            }
            let (x, y) = tile;
            if canvas.room((x, y - 1)) != room {
                spots.push((tile, true));
            }
            if canvas.room((x - 1, y)) != room {
                spots.push((tile, false));
            }
        }
        for &(furniture, count) in wanted {
            dice.shuffle(&mut spots);
            let mut left = count;
            for &((x, y), north) in &spots {
                if left == 0 {
                    break;
                }
                let of = if north {
                    furniture.north
                } else {
                    furniture.west
                };
                let things: Vec<(Tile, i32, u16)> = dice
                    .pick(of)
                    .iter()
                    .map(|&(dx, dy, z, id)| {
                        ((x + i32::from(dx), y + i32::from(dy)), i32::from(z), id)
                    })
                    .collect();
                left -= i32::from(self.try_put(canvas, room, &things));
            }
        }
    }

    /// The counter across the shop, open at its far end, with its wares on it and whoever serves
    /// behind the middle of it.
    fn set_counter(&mut self, canvas: &mut Canvas, behind: i32, wide: i32, dice: &mut Dice) {
        let hall = Canvas::room_of(self.number, HALL);
        let clear = |canvas: &Canvas, along: i32, behind: i32| {
            let tile = self.design.at(along, behind);
            canvas.room(tile) == hall && canvas.is_walkable(tile)
        };
        let free: Vec<i32> = (0..wide)
            .filter(|&along| clear(canvas, along, behind))
            .collect();
        let Some((&gap, rest)) = free.split_last() else {
            return;
        };
        let post = self.design.at(wide / 2 - 1, behind + 1);
        for past in [behind - 1, behind, behind + 1] {
            canvas.keep(self.design.at(gap, past));
        }
        let id = if self.design.front.is_across() {
            art::COUNTER_EW
        } else {
            art::COUNTER_NS
        };
        let goods: &[u16] = match self.design.kind {
            BuildingKind::Bakery => &art::BREADS,
            BuildingKind::Tavern | BuildingKind::Inn => &art::MUGS,
            BuildingKind::Tailor => &art::CLOTHS,
            BuildingKind::Provisioner => &art::GROCERIES,
            BuildingKind::Apothecary => &art::BOTTLES,
            _ => &[],
        };
        for &along in rest {
            let tile = self.design.at(along, behind);
            if self.try_put(canvas, hall, &[(tile, 0, id)]) && !goods.is_empty() && dice.chance(600)
            {
                canvas.put(tile, i32::from(art::COUNTER_Z), dice.pick(goods));
            }
        }
        canvas.keep(post);
        self.post = Some(post);
    }

    /// Where whoever serves stands in a building with no counter: in its middle.
    fn take_post(&mut self, canvas: &mut Canvas, wide: i32, deep: i32) {
        let hall = Canvas::room_of(self.number, HALL);
        let far = match self.design.kind {
            BuildingKind::Temple | BuildingKind::Theatre => deep - 4,
            BuildingKind::Baths => 2 + self.design.inside(),
            _ => deep / 2,
        };
        let tile = (0..far)
            .map(|less| self.design.at(wide / 2 - 1, far - less))
            .find(|&tile| canvas.room(tile) == hall && canvas.is_walkable(tile));
        if let Some(tile) = tile {
            canvas.keep(tile);
            self.post = Some(tile);
        }
    }

    /// Small tables with stools on two sides.
    pub(super) fn set_tables(&self, canvas: &mut Canvas, dice: &mut Dice, count: i32) {
        let hall = Canvas::room_of(self.number, HALL);
        let mut spots: Vec<Tile> = self.design.lot.tiles().collect();
        dice.shuffle(&mut spots);
        let mut left = count;
        for (x, y) in spots {
            if left == 0 {
                break;
            }
            let (table, stool) = (dice.pick(&art::TABLES), dice.pick(&art::STOOLS));
            let set = if dice.chance(500) {
                [(x - 1, y), (x + 1, y)]
            } else {
                [(x, y - 1), (x, y + 1)]
            };
            let things = [((x, y), 0, table), (set[0], 0, stool), (set[1], 0, stool)];
            if self.try_put(canvas, hall, &things) {
                let on = if self.design.kind.is_home() {
                    0x0993
                } else {
                    dice.pick(&art::MUGS)
                };
                canvas.put((x, y), 6, on);
                left -= 1;
            }
        }
    }

    /// A long table down the middle of the hall, with a bench on each side.
    pub(super) fn set_long_table(&self, canvas: &mut Canvas, wide: i32, deep: i32) {
        let hall = Canvas::room_of(self.number, HALL);
        let bench = pew(self.design.front);
        for along in 3..wide / 2 - 2 {
            for (behind, id) in [(3, bench), (4, table_run(self.design.front)), (5, bench)] {
                if behind + 3 < deep {
                    let tile = self.design.at(along, behind + self.design.inside());
                    self.try_put(canvas, hall, &[(tile, 0, id)]);
                }
            }
        }
    }

    /// Rows of `id` across the hall from `first` to `last`, `every` so many tiles, with an aisle
    /// down the middle and one along each wall.
    pub(super) fn set_rows(&self, canvas: &mut Canvas, first: i32, last: i32, every: i32, id: u16) {
        let hall = Canvas::room_of(self.number, HALL);
        let (wide, _) = self.design.size();
        let middle = wide / 2;
        for behind in (first..last).step_by(every as usize) {
            for along in 2..wide - 3 {
                if (middle - 1..=middle + 1).contains(&along) {
                    continue;
                }
                self.try_put(canvas, hall, &[(self.design.at(along, behind), 0, id)]);
            }
        }
    }

    fn set_altar(&self, canvas: &mut Canvas, wide: i32, deep: i32) {
        let hall = Canvas::room_of(self.number, HALL);
        for along in [wide / 2 - 1, wide / 2] {
            let tile = self.design.at(along, deep - 3);
            self.try_put(canvas, hall, &[(tile, 0, art::ALTAR)]);
        }
    }

    /// The anvil and the forge of a smithy, a step apart and beside the smith.
    fn set_forge(&mut self, canvas: &mut Canvas, dice: &mut Dice) {
        let hall = Canvas::room_of(self.number, HALL);
        let Some((x, y)) = self.post else { return };
        let mut spots: Vec<(Tile, Tile)> = Vec::new();
        for (dx, dy) in [(2, 0), (-2, 0), (0, 2), (0, -2)] {
            let middle = (x + dx, y + dy);
            let ends = if dx == 0 {
                [(middle.0 - 1, middle.1), (middle.0 + 1, middle.1)]
            } else {
                [(middle.0, middle.1 - 1), (middle.0, middle.1 + 1)]
            };
            spots.push((ends[0], ends[1]));
        }
        dice.shuffle(&mut spots);
        for (anvil, forge) in spots {
            let bare = |tile: Tile| {
                canvas.is_walkable(tile) && !canvas.is_kept(tile) && canvas.room(tile) == hall
            };
            if bare(anvil) && bare(forge) && self.is_all_reached(canvas, &[anvil, forge]) {
                canvas.make_solid(anvil);
                canvas.make_solid(forge);
                self.fixtures = vec![(Fixture::Anvil, anvil), (Fixture::Forge, forge)];
                return;
            }
        }
    }

    /// Islands of crates in the middle of a warehouse, two high here and there.
    fn stack(&self, canvas: &mut Canvas, wide: i32, deep: i32, dice: &mut Dice) {
        let hall = Canvas::room_of(self.number, HALL);
        for along in (3..wide - 3).filter(|along| along % 4 != 2) {
            for behind in (3..deep - 3).filter(|behind| behind % 4 != 2) {
                if dice.chance(300) {
                    continue;
                }
                let tile = self.design.at(along, behind);
                let id = dice.pick(&[0x0E3C, 0x0E3D, 0x0E3E, 0x0E3F]);
                if self.try_put(canvas, hall, &[(tile, 0, id)]) && dice.chance(350) {
                    canvas.put(tile, 5, id);
                }
            }
        }
    }
}

const PLANTS: [Furniture; 2] = [art::POTTED, art::VASE];
const STORES: [Furniture; 4] = [art::BARREL, art::CRATE, art::SACK, art::SHELF];

/// A bench that runs along the front of the building.
const fn pew(front: Side) -> u16 {
    if front.is_across() { 0x0B2D } else { 0x0B2C }
}

/// A bookcase one walks round, its back to the north or to the west.
pub(super) const fn case(front: Side) -> u16 {
    if front.is_across() { 0x0A97 } else { 0x0A99 }
}

const fn table_run(front: Side) -> u16 {
    if front.is_across() {
        art::COUNTER_EW
    } else {
        art::COUNTER_NS
    }
}
