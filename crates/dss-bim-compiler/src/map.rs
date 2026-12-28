//! The building as the static map sees it (RFC-0065 §5, cycle 16): classic-client floor, wall,
//! roof and stair pieces, the doors that stand as objects, and the room graph that connects them.
//!
//! A static tile covers a whole tile, so every cell, wall and portal is checked to lie on the
//! `TILE_Q` grid before anything is painted. One source plan produces all three outputs:
//! what is seen ([`StaticPiece`] and [`DoorLeaf`]), what blocks (the same pieces through their
//! classic tile flags) and what is simulated ([`RoomNode`], [`RoomLink`] and [`StairRun`]).

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use crate::building::{Building, Cell, Enclosure, PortalKind, PortalState, TILE_Q, Wall};
use crate::catalog::{MaterialArt, Projection, RoofArt, StairArt, WallArt};

/// Millimetres in one UO Z unit.
pub const Z_MM: i32 = 100;
/// How high the classic stair art stands, in Z units.
const STAIR_ART_HEIGHT_Z: i16 = 5;
/// How far one stair step may climb, in Z units: the art's height plus the walk step.
const STAIR_RISE_Z: i16 = 7;
/// Why a plan cannot be projected onto the static map.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MapError {
    /// The building has no cells at all.
    #[error("the building has no cells")]
    NoCells,
    /// A cell boundary is not on the whole-tile grid.
    #[error("cell/{cell}: {value} Q is off the tile grid ({TILE_Q} Q per tile)")]
    CellOffGrid {
        /// Cell id.
        cell: String,
        /// Offending coordinate.
        value: i32,
    },
    /// A wall end is not on the whole-tile grid.
    #[error("wall {wall}: {value} Q is off the tile grid ({TILE_Q} Q per tile)")]
    WallOffGrid {
        /// Wall path.
        wall: String,
        /// Offending coordinate.
        value: i32,
    },
    /// A portal is not a whole number of tiles wide or starts inside a tile.
    #[error("portal/{portal}: {why}")]
    PortalOffGrid {
        /// Portal id.
        portal: String,
        /// What is off the grid.
        why: String,
    },
    /// A stairwell is not a whole number of tiles wide.
    #[error("stair/{stair}: width {} Q is off the tile grid ({TILE_Q} Q per tile)", i32::from(*.width_q))]
    StairWidthOffGrid {
        /// Stair id.
        stair: String,
        /// Width in quanta.
        width_q: u16,
    },
    /// A measure cannot be expressed in whole UO Z units.
    #[error("{what} = {mm} mm is not a whole number of {Z_MM} mm Z units")]
    OffGridElevation {
        /// What was measured.
        what: String,
        /// Value in millimetres.
        mm: i32,
    },
    /// An elevation does not fit a static tile's Z.
    #[error("{what} = {z} Z is out of range")]
    ElevationOutOfRange {
        /// What was measured.
        what: String,
        /// Value in Z units.
        z: i32,
    },
    /// A level has no cell to take its floor elevation from.
    #[error("level {0} has no cell")]
    MissingLevel(i16),
    /// A wall references a missing wall record.
    #[error("portal/{0}: its wall is not there")]
    MissingWall(String),
    /// A wall cell difference has no compiled wall.
    #[error("level {level}: no wall stands at tile ({x}, {y})")]
    MissingWallTile {
        /// Level.
        level: i16,
        /// Tile x.
        x: i32,
        /// Tile y.
        y: i32,
    },
    /// An assembly number has no name or art.
    #[error("assembly {0} has no art")]
    MissingArt(u16),
    /// An assembly has art of the wrong kind.
    #[error("assembly `{0}` has no {1} art")]
    WrongArtKind(String, &'static str),
    /// The material profile has no floor art.
    #[error("material profile `{0}` has no floor art")]
    MissingFloorArt(String),
    /// Stairs are present but the projection has no stair art.
    #[error("stairs are present but blueprints/projection.toml has no stair art")]
    MissingStairArt,
    /// No straight stair run fits between the two cells.
    #[error("stair/{0}: no {1}-tile straight run fits between its cells")]
    NoStairRoom(String, usize),
    /// Two adjacent cells are on levels a stair cannot join.
    #[error("stair/{0}: cells are not on adjacent storeys")]
    BadStairLevels(String),
}

/// An inclusive rectangle of local tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileArea {
    /// North-west corner, inclusive.
    pub min: [i32; 2],
    /// South-east corner, inclusive.
    pub max: [i32; 2],
}

impl TileArea {
    fn of(cell: &Cell) -> Self {
        Self {
            min: [
                cell.min_q[0].div_euclid(TILE_Q),
                cell.min_q[1].div_euclid(TILE_Q),
            ],
            max: [
                cell.max_q[0].div_euclid(TILE_Q) - 1,
                cell.max_q[1].div_euclid(TILE_Q) - 1,
            ],
        }
    }

    /// Whether `tile` is inside.
    #[must_use]
    pub fn contains(&self, tile: [i32; 2]) -> bool {
        (self.min[0]..=self.max[0]).contains(&tile[0])
            && (self.min[1]..=self.max[1]).contains(&tile[1])
    }

    /// Every tile inside, row by row.
    pub fn tiles(self) -> impl Iterator<Item = [i32; 2]> {
        (self.min[1]..=self.max[1])
            .flat_map(move |y| (self.min[0]..=self.max[0]).map(move |x| [x, y]))
    }
}

/// One classic static tile the map shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StaticPiece {
    /// Tile graphic id.
    pub id: u16,
    /// Local tile coordinates from the building's origin tile.
    pub at: [i32; 2],
    /// Elevation in UO Z units, relative to the origin's ground.
    pub z: i16,
    /// Hue; zero by default.
    pub hue: u16,
}

/// One leaf of a door as the map hangs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoorLeaf {
    /// The portal of the plan it hangs from.
    pub portal: String,
    /// Storey.
    pub level: i16,
    /// Local tile where the leaf stands.
    pub at: [i32; 2],
    /// Elevation in UO Z units.
    pub z: i16,
    /// Whether the wall runs from west to east.
    pub across: bool,
    /// Whether it is the second leaf of a wider doorway.
    pub second: bool,
    /// State when the building is raised.
    pub state: PortalState,
    /// What the leaf is made of.
    pub material: String,
}

/// One room in the plan's tile graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomNode {
    /// Cell id.
    pub cell: String,
    /// Storey.
    pub level: i16,
    /// Floor boundaries in quanta, as compiled.
    pub min_q: [i32; 2],
    /// Other floor corner in quanta.
    pub max_q: [i32; 2],
    /// Covered tiles, inclusive.
    pub tiles: TileArea,
    /// Floor elevation relative to the origin ground.
    pub floor_z: i16,
    /// Floor elevation in millimetres.
    pub floor_z_mm: i32,
    /// Floor-to-ceiling height in millimetres.
    pub clear_height_mm: u32,
    /// How shut off from the weather it is.
    pub enclosure: Enclosure,
    /// Whether one is meant to walk into it.
    pub playable: bool,
    /// Tags of the cell.
    pub tags: Vec<String>,
    /// Cutaway group of the cell.
    pub cutaway_group: u16,
}

/// How two sides of the room graph are joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomLinkKind {
    /// Through a door, archway or window.
    Portal {
        /// Portal id.
        id: String,
        /// Kind.
        kind: PortalKind,
        /// Default state.
        state: PortalState,
    },
    /// Up or down a stair.
    Stair {
        /// Stair id.
        id: String,
    },
}

/// One edge of the room graph. `sides[0]` is the first cell named by the blueprint, or outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomLink {
    /// The two cells, by their index in [`BuildingMap::rooms`]; `None` is outside.
    pub sides: [Option<u16>; 2],
    /// Tiles the link passes through.
    pub tiles: Vec<[i32; 2]>,
    /// What kind of link it is.
    pub kind: RoomLinkKind,
}

/// The way one climbs a static stair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StepDirection {
    /// Toward smaller y.
    North,
    /// Toward larger x.
    East,
    /// Toward larger y.
    South,
    /// Toward smaller x.
    West,
}

impl StepDirection {
    /// The tile delta of one step.
    pub const fn delta(self) -> [i32; 2] {
        match self {
            Self::North => [0, -1],
            Self::East => [1, 0],
            Self::South => [0, 1],
            Self::West => [-1, 0],
        }
    }

    const fn art(self, stairs: &StairArt) -> u16 {
        match self {
            Self::North => stairs.north,
            Self::East => stairs.east,
            Self::South => stairs.south,
            Self::West => stairs.west,
        }
    }
}

/// One vertical stairwell with a place on the map and a route through it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StairRun {
    /// Stair id.
    pub id: String,
    /// Lower cell index.
    pub from_cell: u16,
    /// Upper cell index.
    pub to_cell: u16,
    /// Lower storey.
    pub from_level: i16,
    /// Upper storey.
    pub to_level: i16,
    /// Foot tiles on the lower storey.
    pub foot: Vec<[i32; 2]>,
    /// Step tiles, in climbing order.
    pub steps: Vec<[i32; 2]>,
    /// Head tiles on the upper storey.
    pub head: Vec<[i32; 2]>,
    /// Direction it climbs.
    pub direction: StepDirection,
    /// Stairwell width in quanta.
    pub width_q: u16,
}

/// The building projected onto the static map and the room graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildingMap {
    /// Local tile bounds, inclusive, covering every static, door and room.
    pub bounds: TileArea,
    /// Static pieces, ordered by tile, elevation and id.
    pub statics: Vec<StaticPiece>,
    /// Door leaves, ordered by storey and tile.
    pub doors: Vec<DoorLeaf>,
    /// Rooms, in the order of [`Building::cells`].
    pub rooms: Vec<RoomNode>,
    /// Edges of the room graph.
    pub links: Vec<RoomLink>,
    /// Stairs with their map placement.
    pub stairs: Vec<StairRun>,
}

fn z_of_mm(mm: i32, what: impl FnOnce() -> String) -> Result<i16, MapError> {
    if mm.rem_euclid(Z_MM) != 0 {
        return Err(MapError::OffGridElevation { what: what(), mm });
    }
    i16::try_from(mm / Z_MM).map_err(|_| MapError::ElevationOutOfRange {
        what: what(),
        z: mm / Z_MM,
    })
}

fn level_floor_z_mm(building: &Building, level: i16) -> Result<i32, MapError> {
    building
        .cells
        .iter()
        .find(|cell| cell.level == level)
        .map(|cell| cell.floor_z_mm)
        .ok_or(MapError::MissingLevel(level))
}

fn art_of<'a>(
    building: &Building,
    projection: &'a Projection,
    assembly: u16,
) -> Result<&'a MaterialArt, MapError> {
    let name = building
        .assemblies
        .iter()
        .find(|(number, _)| *number == assembly)
        .map(|(_, name)| name.as_str())
        .ok_or(MapError::MissingArt(assembly))?;
    projection
        .materials
        .get(name)
        .ok_or(MapError::MissingArt(assembly))
}

fn wall_art_of(
    building: &Building,
    projection: &Projection,
    assembly: u16,
) -> Result<WallArt, MapError> {
    let name = building
        .assemblies
        .iter()
        .find(|(number, _)| *number == assembly)
        .map(|(_, name)| name.clone())
        .unwrap_or_default();
    art_of(building, projection, assembly)?
        .wall()
        .ok_or(MapError::WrongArtKind(name, "wall"))
}

fn roof_art_of(
    building: &Building,
    projection: &Projection,
    assembly: u16,
) -> Result<RoofArt, MapError> {
    let name = building
        .assemblies
        .iter()
        .find(|(number, _)| *number == assembly)
        .map(|(_, name)| name.clone())
        .unwrap_or_default();
    art_of(building, projection, assembly)?
        .roof()
        .ok_or(MapError::WrongArtKind(name, "roof"))
}

fn check_grid(building: &Building) -> Result<(), MapError> {
    for cell in &building.cells {
        for value in [cell.min_q[0], cell.min_q[1], cell.max_q[0], cell.max_q[1]] {
            if value.rem_euclid(TILE_Q) != 0 {
                return Err(MapError::CellOffGrid {
                    cell: cell.id.clone(),
                    value,
                });
            }
        }
    }
    for wall in &building.walls {
        for value in [wall.p0_q[0], wall.p0_q[1], wall.p1_q[0], wall.p1_q[1]] {
            if value.rem_euclid(TILE_Q) != 0 {
                return Err(MapError::WallOffGrid {
                    wall: wall.path(),
                    value,
                });
            }
        }
    }
    for portal in &building.portals {
        let width = i32::from(portal.width_q);
        if width.rem_euclid(TILE_Q) != 0 {
            return Err(MapError::PortalOffGrid {
                portal: portal.id.clone(),
                why: format!("width {width} Q is not a multiple of {TILE_Q} Q"),
            });
        }
        if i32::from(portal.offset_q).rem_euclid(TILE_Q) != 0 {
            return Err(MapError::PortalOffGrid {
                portal: portal.id.clone(),
                why: format!(
                    "offset {} Q is not on a tile edge (multiple of {TILE_Q} Q)",
                    portal.offset_q
                ),
            });
        }
    }
    for stair in &building.stairs {
        if i32::from(stair.width_q).rem_euclid(TILE_Q) != 0 || stair.width_q == 0 {
            return Err(MapError::StairWidthOffGrid {
                stair: stair.id.clone(),
                width_q: stair.width_q,
            });
        }
    }
    Ok(())
}

fn portal_tiles(
    building: &Building,
    portal: &crate::building::Portal,
) -> Result<Vec<[i32; 2]>, MapError> {
    let wall = building
        .walls
        .get(usize::from(portal.wall))
        .ok_or_else(|| MapError::MissingWall(portal.id.clone()))?;
    let along_x = wall.along_x();
    let start_along = if along_x { wall.p0_q[0] } else { wall.p0_q[1] };
    let start_tile = (start_along + i32::from(portal.offset_q)).div_euclid(TILE_Q);
    let width_tiles = i32::from(portal.width_q).div_euclid(TILE_Q);
    let fixed = if along_x {
        wall.p0_q[1].div_euclid(TILE_Q) - 1
    } else {
        wall.p0_q[0].div_euclid(TILE_Q) - 1
    };
    Ok((0..width_tiles)
        .map(|nth| {
            if along_x {
                [start_tile + nth, fixed]
            } else {
                [fixed, start_tile + nth]
            }
        })
        .collect())
}

/// Projects `building` onto the static tile grid with `projection`'s material art.
///
/// # Errors
/// The plan is off the whole-tile grid, a material has no art, or a stair has no room.
pub fn project(building: &Building, projection: &Projection) -> Result<BuildingMap, MapError> {
    if building.cells.is_empty() {
        return Err(MapError::NoCells);
    }
    check_grid(building)?;
    let floor_art = projection
        .floors
        .get(&building.profile)
        .ok_or_else(|| MapError::MissingFloorArt(building.profile.clone()))?;

    // Tile occupancy per storey: which cell owns each floor tile.
    let mut occupancy: BTreeMap<i16, BTreeMap<[i32; 2], usize>> = BTreeMap::new();
    for (nth, cell) in building.cells.iter().enumerate() {
        for tile in TileArea::of(cell).tiles() {
            occupancy.entry(cell.level).or_default().insert(tile, nth);
        }
    }

    // Compiled walls indexed by the tile whose south or east edge they stand on.
    let mut south_wall: BTreeMap<(i16, i32, i32), usize> = BTreeMap::new();
    let mut east_wall: BTreeMap<(i16, i32, i32), usize> = BTreeMap::new();
    for (nth, wall) in building.walls.iter().enumerate() {
        if wall.along_x() {
            let row = wall.p0_q[1].div_euclid(TILE_Q) - 1;
            let from = wall.p0_q[0].div_euclid(TILE_Q);
            let to = wall.p1_q[0].div_euclid(TILE_Q);
            for x in from..to {
                south_wall.insert((wall.level, x, row), nth);
            }
        } else {
            let column = wall.p0_q[0].div_euclid(TILE_Q) - 1;
            let from = wall.p0_q[1].div_euclid(TILE_Q);
            let to = wall.p1_q[1].div_euclid(TILE_Q);
            for y in from..to {
                east_wall.insert((wall.level, column, y), nth);
            }
        }
    }

    let mut statics: Vec<StaticPiece> = Vec::new();
    let mut doors: Vec<DoorLeaf> = Vec::new();
    let mut portal_links: Vec<RoomLink> = Vec::new();
    // Door and archway tiles skip their wall piece; window tiles keep it.
    let mut open_tiles: BTreeMap<i16, BTreeSet<[i32; 2]>> = BTreeMap::new();
    let mut window_south: BTreeSet<(i16, [i32; 2])> = BTreeSet::new();
    let mut window_east: BTreeSet<(i16, [i32; 2])> = BTreeSet::new();
    let mut portal_tiles_by_level: BTreeMap<i16, BTreeSet<[i32; 2]>> = BTreeMap::new();

    for portal in &building.portals {
        let tiles = portal_tiles(building, portal)?;
        let wall = building
            .walls
            .get(usize::from(portal.wall))
            .ok_or_else(|| MapError::MissingWall(portal.id.clone()))?;
        let along_x = wall.along_x();
        let level = wall.level;
        let floor_z_mm = level_floor_z_mm(building, level)?;
        let z = z_of_mm(floor_z_mm, || format!("portal/{}", portal.id))?;
        match portal.kind {
            PortalKind::Door | PortalKind::Archway => {
                let open = open_tiles.entry(level).or_default();
                open.extend(tiles.iter().copied());
            }
            PortalKind::Window => {
                let set = if along_x {
                    &mut window_south
                } else {
                    &mut window_east
                };
                for &tile in &tiles {
                    set.insert((level, tile));
                }
            }
        }
        let all = portal_tiles_by_level.entry(level).or_default();
        all.extend(tiles.iter().copied());
        if portal.kind == PortalKind::Door {
            for (nth, &tile) in tiles.iter().enumerate() {
                doors.push(DoorLeaf {
                    portal: portal.id.clone(),
                    level,
                    at: tile,
                    z,
                    across: along_x,
                    second: nth > 0,
                    state: portal.state,
                    material: portal.material.clone(),
                });
            }
        }
        portal_links.push(RoomLink {
            sides: portal.sides,
            tiles,
            kind: RoomLinkKind::Portal {
                id: portal.id.clone(),
                kind: portal.kind,
                state: portal.state,
            },
        });
    }

    // Walls: every tile whose south or east edge separates two rooms, or a room from outside.
    let mut wall_tiles: BTreeMap<i16, BTreeSet<[i32; 2]>> = BTreeMap::new();
    let levels: BTreeSet<i16> = building.cells.iter().map(|cell| cell.level).collect();
    for &level in &levels {
        let Some(grid) = occupancy.get(&level) else {
            continue;
        };
        let cells: Vec<&Cell> = building
            .cells
            .iter()
            .filter(|cell| cell.level == level)
            .collect();
        let Some(first) = cells.first() else {
            continue;
        };
        let mut min_x = TileArea::of(first).min[0];
        let mut min_y = TileArea::of(first).min[1];
        let mut max_x = TileArea::of(first).max[0];
        let mut max_y = TileArea::of(first).max[1];
        for cell in &cells[1..] {
            let area = TileArea::of(cell);
            min_x = min_x.min(area.min[0]);
            min_y = min_y.min(area.min[1]);
            max_x = max_x.max(area.max[0]);
            max_y = max_y.max(area.max[1]);
        }
        let z = z_of_mm(level_floor_z_mm(building, level)?, || {
            format!("level/{level}")
        })?;
        let empty = BTreeSet::new();
        let opened = open_tiles.get(&level).unwrap_or(&empty);
        let room_at = |x: i32, y: i32| grid.get(&[x, y]).copied();
        for y in min_y - 1..=max_y {
            for x in min_x - 1..=max_x {
                if opened.contains(&[x, y]) {
                    continue;
                }
                let here = room_at(x, y);
                let south_diff = here != room_at(x, y + 1);
                let east_diff = here != room_at(x + 1, y);
                if !south_diff && !east_diff && here == room_at(x + 1, y + 1) {
                    continue;
                }
                let wall_index = if south_diff {
                    south_wall
                        .get(&(level, x, y))
                        .copied()
                        .ok_or(MapError::MissingWallTile { level, x, y })?
                } else if east_diff {
                    east_wall
                        .get(&(level, x, y))
                        .copied()
                        .ok_or(MapError::MissingWallTile { level, x, y })?
                } else {
                    let corner = [(x + 1) * TILE_Q, (y + 1) * TILE_Q];
                    building
                        .walls
                        .iter()
                        .position(|wall| {
                            wall.level == level && (wall.p0_q == corner || wall.p1_q == corner)
                        })
                        .ok_or(MapError::MissingWallTile { level, x, y })?
                };
                let wall: &Wall = &building.walls[wall_index];
                let art = wall_art_of(building, projection, wall.assembly)?;
                let id = match (south_diff, east_diff) {
                    (true, true) => art.corner,
                    (true, false) => {
                        if window_south.contains(&(level, [x, y])) {
                            art.window_south
                        } else {
                            art.south
                        }
                    }
                    (false, true) => {
                        if window_east.contains(&(level, [x, y])) {
                            art.window_east
                        } else {
                            art.east
                        }
                    }
                    (false, false) => art.post,
                };
                statics.push(StaticPiece {
                    id,
                    at: [x, y],
                    z,
                    hue: 0,
                });
                wall_tiles.entry(level).or_default().insert([x, y]);
            }
        }
    }

    // Stairs: find a straight run, climb it with the classic step art, and open the floor over
    // every step after the first (as the city does).
    let stair_art = if building.stairs.is_empty() {
        None
    } else {
        Some(
            projection
                .stairs
                .as_ref()
                .ok_or(MapError::MissingStairArt)?,
        )
    };
    let mut stair_runs: Vec<StairRun> = Vec::new();
    let mut stair_links: Vec<RoomLink> = Vec::new();
    let mut shaft_holes: BTreeSet<(i16, [i32; 2])> = BTreeSet::new();
    let mut used: BTreeSet<(i16, [i32; 2])> = BTreeSet::new();
    for stair in &building.stairs {
        let art = stair_art.ok_or(MapError::MissingStairArt)?;
        let from_idx = usize::from(stair.from_cell);
        let to_idx = usize::from(stair.to_cell);
        let lower = building
            .cells
            .get(from_idx)
            .ok_or_else(|| MapError::NoStairRoom(stair.id.clone(), 0))?;
        let upper = building
            .cells
            .get(to_idx)
            .ok_or_else(|| MapError::NoStairRoom(stair.id.clone(), 0))?;
        if upper.level != lower.level + 1 {
            return Err(MapError::BadStairLevels(stair.id.clone()));
        }
        let rise_mm = upper.floor_z_mm - lower.floor_z_mm;
        if rise_mm <= 0 {
            return Err(MapError::BadStairLevels(stair.id.clone()));
        }
        let lower_z = z_of_mm(lower.floor_z_mm, || format!("cell/{}", lower.id))?;
        let rise_z = z_of_mm(rise_mm, || format!("stair/{}", stair.id))?;
        let steps =
            usize::from(rise_z.unsigned_abs()).div_ceil(usize::from(STAIR_RISE_Z.unsigned_abs()));
        let run_len = steps + 2;
        let width_tiles = usize::try_from(i32::from(stair.width_q).div_euclid(TILE_Q))
            .unwrap_or(0)
            .max(1);
        let lower_area = TileArea::of(lower);
        let upper_area = TileArea::of(upper);
        let empty_walls = BTreeSet::new();
        let empty_portals = BTreeSet::new();
        let low_walls = wall_tiles.get(&lower.level).unwrap_or(&empty_walls);
        let high_walls = wall_tiles.get(&upper.level).unwrap_or(&empty_walls);
        let low_portals = portal_tiles_by_level
            .get(&lower.level)
            .unwrap_or(&empty_portals);
        let high_portals = portal_tiles_by_level
            .get(&upper.level)
            .unwrap_or(&empty_portals);

        struct Candidate {
            key: (usize, usize, i16, i32, i32, i32),
            direction: StepDirection,
            foot: Vec<[i32; 2]>,
            steps: Vec<Vec<[i32; 2]>>,
            head: Vec<[i32; 2]>,
            tiles: Vec<[i32; 2]>,
        }
        let mut best: Option<Candidate> = None;
        let directions = [
            StepDirection::East,
            StepDirection::West,
            StepDirection::South,
            StepDirection::North,
        ];
        for (dir_nth, &direction) in directions.iter().enumerate() {
            let delta = direction.delta();
            let lateral = if delta[1] == 0 { [0, 1] } else { [1, 0] };
            for foot_y in lower_area.min[1]..=lower_area.max[1] {
                for foot_x in lower_area.min[0]..=lower_area.max[0] {
                    let mut foot = Vec::new();
                    let mut step_layers: Vec<Vec<[i32; 2]>> = Vec::new();
                    let mut head = Vec::new();
                    let mut valid = true;
                    for side in 0..i32::try_from(width_tiles).unwrap_or(1) {
                        let off = [foot_x + lateral[0] * side, foot_y + lateral[1] * side];
                        let foot_tile = off;
                        if !lower_area.contains(foot_tile)
                            || low_walls.contains(&foot_tile)
                            || low_portals.contains(&foot_tile)
                            || used.contains(&(lower.level, foot_tile))
                        {
                            valid = false;
                            break;
                        }
                        foot.push(foot_tile);
                        for k in 0..steps {
                            let distance = i32::try_from(k + 1).unwrap_or(1);
                            let tile = [off[0] + delta[0] * distance, off[1] + delta[1] * distance];
                            if !lower_area.contains(tile)
                                || low_walls.contains(&tile)
                                || low_portals.contains(&tile)
                                || high_walls.contains(&tile)
                                || used.contains(&(lower.level, tile))
                            {
                                valid = false;
                                break;
                            }
                            if step_layers.len() <= k {
                                step_layers.push(Vec::new());
                            }
                            if let Some(layer) = step_layers.get_mut(k) {
                                layer.push(tile);
                            }
                        }
                        if !valid {
                            break;
                        }
                        let head_distance = i32::try_from(run_len - 1).unwrap_or(1);
                        let head_tile = [
                            off[0] + delta[0] * head_distance,
                            off[1] + delta[1] * head_distance,
                        ];
                        if !upper_area.contains(head_tile)
                            || high_walls.contains(&head_tile)
                            || high_portals.contains(&head_tile)
                            || used.contains(&(upper.level, head_tile))
                        {
                            valid = false;
                            break;
                        }
                        head.push(head_tile);
                    }
                    if !valid {
                        continue;
                    }
                    let mut tiles = Vec::new();
                    tiles.extend(foot.iter().copied());
                    tiles.extend(step_layers.iter().flatten().copied());
                    tiles.extend(head.iter().copied());
                    let near = |set: &BTreeSet<[i32; 2]>, tile: [i32; 2]| {
                        let around = [
                            [tile[0] + 1, tile[1]],
                            [tile[0] - 1, tile[1]],
                            [tile[0], tile[1] + 1],
                            [tile[0], tile[1] - 1],
                        ];
                        around.iter().filter(|other| set.contains(*other)).count()
                    };
                    let mut cost = 0usize;
                    for &tile in &foot {
                        cost += near(low_portals, tile);
                    }
                    for layer in &step_layers {
                        for &tile in layer {
                            cost += near(low_portals, tile);
                            cost += near(high_portals, tile);
                        }
                    }
                    for &tile in &head {
                        cost += near(high_portals, tile);
                    }
                    let key = (
                        cost,
                        dir_nth,
                        i16::try_from(foot_y).unwrap_or(i16::MAX),
                        foot_x,
                        foot_y,
                        direction as i32,
                    );
                    if best.as_ref().is_none_or(|it| key < it.key) {
                        best = Some(Candidate {
                            key,
                            direction,
                            foot,
                            steps: step_layers,
                            head,
                            tiles,
                        });
                    }
                }
            }
        }
        let Some(chosen) = best else {
            return Err(MapError::NoStairRoom(stair.id.clone(), run_len));
        };
        let step_id = chosen.direction.art(art);
        for (k, layer) in chosen.steps.iter().enumerate() {
            let rise = i16::try_from(k)
                .ok()
                .and_then(|k| k.checked_mul(STAIR_RISE_Z))
                .ok_or_else(|| MapError::ElevationOutOfRange {
                    what: format!("stair/{}", stair.id),
                    z: i32::from(lower_z) + i32::from(k as i16) * i32::from(STAIR_RISE_Z),
                })?;
            let base_z =
                lower_z
                    .checked_add(rise)
                    .ok_or_else(|| MapError::ElevationOutOfRange {
                        what: format!("stair/{}", stair.id),
                        z: i32::from(lower_z) + i32::from(rise),
                    })?;
            for &tile in layer {
                statics.push(StaticPiece {
                    id: step_id,
                    at: tile,
                    z: base_z,
                    hue: 0,
                });
                let mut block_z = base_z.checked_sub(STAIR_ART_HEIGHT_Z);
                while let Some(at_z) = block_z
                    && at_z >= lower_z
                {
                    statics.push(StaticPiece {
                        id: art.block,
                        at: tile,
                        z: at_z,
                        hue: 0,
                    });
                    block_z = at_z.checked_sub(STAIR_ART_HEIGHT_Z);
                }
                if k >= 1 {
                    shaft_holes.insert((upper.level, tile));
                }
            }
        }
        let mut all_tiles = chosen.tiles.clone();
        all_tiles.sort_unstable();
        all_tiles.dedup();
        for &tile in &chosen.foot {
            used.insert((lower.level, tile));
        }
        for layer in &chosen.steps {
            for &tile in layer {
                used.insert((lower.level, tile));
            }
        }
        for &tile in &chosen.head {
            used.insert((upper.level, tile));
        }
        let mut steps_flat = Vec::new();
        for layer in &chosen.steps {
            steps_flat.extend(layer.iter().copied());
        }
        stair_links.push(RoomLink {
            sides: [Some(stair.from_cell), Some(stair.to_cell)],
            tiles: all_tiles,
            kind: RoomLinkKind::Stair {
                id: stair.id.clone(),
            },
        });
        stair_runs.push(StairRun {
            id: stair.id.clone(),
            from_cell: stair.from_cell,
            to_cell: stair.to_cell,
            from_level: lower.level,
            to_level: upper.level,
            foot: chosen.foot,
            steps: steps_flat,
            head: chosen.head,
            direction: chosen.direction,
            width_q: stair.width_q,
        });
    }

    // Floors, once the stairwells have opened their shafts.
    let lowest = building
        .cells
        .iter()
        .map(|cell| cell.level)
        .min()
        .ok_or(MapError::NoCells)?;
    for cell in &building.cells {
        let variants = if cell.level == lowest {
            &floor_art.ground
        } else {
            &floor_art.upper
        };
        let len = i32::try_from(variants.len()).unwrap_or(1).max(1);
        let z = z_of_mm(cell.floor_z_mm, || format!("cell/{}", cell.id))?;
        for tile in TileArea::of(cell).tiles() {
            if shaft_holes.contains(&(cell.level, tile)) {
                continue;
            }
            let pick = usize::try_from((tile[0] + tile[1]).rem_euclid(len)).unwrap_or(0);
            let Some(&id) = variants.get(pick) else {
                continue;
            };
            statics.push(StaticPiece {
                id,
                at: tile,
                z,
                hue: 0,
            });
        }
    }

    // Roofs: only over the highest cell covering each tile.
    let mut top_by_tile: BTreeMap<[i32; 2], usize> = BTreeMap::new();
    for (nth, cell) in building.cells.iter().enumerate() {
        for tile in TileArea::of(cell).tiles() {
            let keep_existing = top_by_tile
                .get(&tile)
                .is_some_and(|&other| building.cells[other].floor_z_mm >= cell.floor_z_mm);
            if !keep_existing {
                top_by_tile.insert(tile, nth);
            }
        }
    }
    for (tile, nth) in top_by_tile {
        let cell = &building.cells[nth];
        let Some(cover) = cell.cover else {
            continue;
        };
        let art = roof_art_of(building, projection, cover)?;
        let area = TileArea::of(cell);
        let width = area.max[0] - area.min[0] + 1;
        let height = area.max[1] - area.min[1] + 1;
        let id = if width >= height {
            let north = tile[1] - area.min[1];
            let south = area.max[1] - tile[1];
            match north.cmp(&south) {
                std::cmp::Ordering::Less => art.north,
                std::cmp::Ordering::Equal => art.ridge_ew,
                std::cmp::Ordering::Greater => art.south,
            }
        } else {
            let west = tile[0] - area.min[0];
            let east = area.max[0] - tile[0];
            match west.cmp(&east) {
                std::cmp::Ordering::Less => art.west,
                std::cmp::Ordering::Equal => art.ridge_ns,
                std::cmp::Ordering::Greater => art.east,
            }
        };
        let top_mm = cell
            .floor_z_mm
            .checked_add(i32::try_from(cell.clear_height_mm).map_err(|_| {
                MapError::ElevationOutOfRange {
                    what: format!("cell/{}", cell.id),
                    z: i32::try_from(cell.clear_height_mm).unwrap_or(i32::MAX),
                }
            })?);
        let Some(top_mm) = top_mm else {
            return Err(MapError::ElevationOutOfRange {
                what: format!("cell/{}", cell.id),
                z: i32::MAX,
            });
        };
        let z = z_of_mm(top_mm, || format!("cell/{} roof", cell.id))?;
        statics.push(StaticPiece {
            id,
            at: tile,
            z,
            hue: 0,
        });
    }

    statics.sort_by_key(|piece| (piece.at[1], piece.at[0], piece.z, piece.id));
    doors.sort_by_key(|door| (door.level, door.at[1], door.at[0], door.second));

    let rooms: Vec<RoomNode> = building
        .cells
        .iter()
        .map(|cell| -> Result<RoomNode, MapError> {
            Ok(RoomNode {
                cell: cell.id.clone(),
                level: cell.level,
                min_q: cell.min_q,
                max_q: cell.max_q,
                tiles: TileArea::of(cell),
                floor_z: z_of_mm(cell.floor_z_mm, || format!("cell/{}", cell.id))?,
                floor_z_mm: cell.floor_z_mm,
                clear_height_mm: cell.clear_height_mm,
                enclosure: cell.enclosure,
                playable: cell.playable,
                tags: cell.tags.clone(),
                cutaway_group: cell.cutaway_group,
            })
        })
        .collect::<Result<_, _>>()?;

    let mut links = portal_links;
    links.append(&mut stair_links);

    let mut bounds = TileArea {
        min: [i32::MAX, i32::MAX],
        max: [i32::MIN, i32::MIN],
    };
    let mut grow = |tile: [i32; 2]| {
        bounds.min[0] = bounds.min[0].min(tile[0]);
        bounds.min[1] = bounds.min[1].min(tile[1]);
        bounds.max[0] = bounds.max[0].max(tile[0]);
        bounds.max[1] = bounds.max[1].max(tile[1]);
    };
    for room in &rooms {
        for tile in room.tiles.tiles() {
            grow(tile);
        }
    }
    for piece in &statics {
        grow(piece.at);
    }
    for door in &doors {
        grow(door.at);
    }

    Ok(BuildingMap {
        bounds,
        statics,
        doors,
        rooms,
        links,
        stairs: stair_runs,
    })
}

/// The magic bytes of a `.dssmap` snapshot.
const MAP_MAGIC: &[u8; 6] = b"DSSMAP";
/// The current `.dssmap` format version.
pub const MAP_VERSION: u16 = 1;
const MAP_HASH: usize = 32;

/// Why bytes are no `.dssmap`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MapSnapshotError {
    /// They are something else, or of another version.
    #[error("no .dssmap of version {MAP_VERSION}")]
    Format,
    /// They are not what the hash at their end was made of.
    #[error("its bytes are not those its hash is of")]
    Damaged,
    /// They end too soon, run too long, or hold a value there is not.
    #[error("{0}")]
    Content(&'static str),
}

/// Encodes `map` into a deterministic `.dssmap` snapshot ending in its BLAKE3 hash.
#[must_use]
pub fn encode(map: &BuildingMap) -> Vec<u8> {
    let mut out = MapOut(MAP_MAGIC.to_vec());
    out.bytes(&MAP_VERSION.to_le_bytes());
    out.point(map.bounds.min);
    out.point(map.bounds.max);
    out.list(&map.statics, |out, piece| {
        out.bytes(&piece.id.to_le_bytes());
        out.point(piece.at);
        out.bytes(&piece.z.to_le_bytes());
        out.bytes(&piece.hue.to_le_bytes());
    });
    out.list(&map.doors, |out, door| {
        out.text(&door.portal);
        out.bytes(&door.level.to_le_bytes());
        out.point(door.at);
        out.bytes(&door.z.to_le_bytes());
        out.truth(door.across);
        out.truth(door.second);
        out.byte(portal_state_byte(door.state));
        out.text(&door.material);
    });
    out.list(&map.rooms, |out, room| {
        out.text(&room.cell);
        out.bytes(&room.level.to_le_bytes());
        out.point(room.min_q);
        out.point(room.max_q);
        out.point(room.tiles.min);
        out.point(room.tiles.max);
        out.bytes(&room.floor_z.to_le_bytes());
        out.bytes(&room.floor_z_mm.to_le_bytes());
        out.bytes(&room.clear_height_mm.to_le_bytes());
        out.byte(match room.enclosure {
            Enclosure::Indoor => 0,
            Enclosure::SemiOpen => 1,
            Enclosure::Outdoor => 2,
        });
        out.truth(room.playable);
        out.list(&room.tags, |out, tag| out.text(tag));
        out.bytes(&room.cutaway_group.to_le_bytes());
    });
    out.list(&map.links, |out, link| {
        for side in link.sides {
            match side {
                None => out.byte(0),
                Some(nth) => {
                    out.byte(1);
                    out.bytes(&nth.to_le_bytes());
                }
            }
        }
        out.list(&link.tiles, |out, tile| out.point(*tile));
        match &link.kind {
            RoomLinkKind::Portal { id, kind, state } => {
                out.byte(0);
                out.text(id);
                out.byte(match kind {
                    PortalKind::Door => 0,
                    PortalKind::Window => 1,
                    PortalKind::Archway => 2,
                });
                out.byte(portal_state_byte(*state));
            }
            RoomLinkKind::Stair { id } => {
                out.byte(1);
                out.text(id);
            }
        }
    });
    out.list(&map.stairs, |out, stair| {
        out.text(&stair.id);
        out.bytes(&stair.from_cell.to_le_bytes());
        out.bytes(&stair.to_cell.to_le_bytes());
        out.bytes(&stair.from_level.to_le_bytes());
        out.bytes(&stair.to_level.to_le_bytes());
        out.list(&stair.foot, |out, tile| out.point(*tile));
        out.list(&stair.steps, |out, tile| out.point(*tile));
        out.list(&stair.head, |out, tile| out.point(*tile));
        out.byte(match stair.direction {
            StepDirection::North => 0,
            StepDirection::East => 1,
            StepDirection::South => 2,
            StepDirection::West => 3,
        });
        out.bytes(&stair.width_q.to_le_bytes());
    });
    let hash = blake3::hash(&out.0);
    out.bytes(hash.as_bytes());
    out.0
}

const fn portal_state_byte(state: PortalState) -> u8 {
    match state {
        PortalState::Open => 0,
        PortalState::Closed => 1,
        PortalState::Locked => 2,
        PortalState::Barricaded => 3,
    }
}

fn portal_state_of(byte: u8) -> Result<PortalState, MapSnapshotError> {
    match byte {
        0 => Ok(PortalState::Open),
        1 => Ok(PortalState::Closed),
        2 => Ok(PortalState::Locked),
        3 => Ok(PortalState::Barricaded),
        _ => Err(MapSnapshotError::Content(
            "a state of a portal there is not",
        )),
    }
}

/// The hash a `.dssmap` ends in, which names the map.
///
/// # Errors
/// The bytes are no `.dssmap`, or not whole.
pub fn hash(bytes: &[u8]) -> Result<[u8; MAP_HASH], MapSnapshotError> {
    let (rest, hash) = bytes
        .split_last_chunk::<MAP_HASH>()
        .ok_or(MapSnapshotError::Format)?;
    let after_magic = rest
        .strip_prefix(MAP_MAGIC)
        .ok_or(MapSnapshotError::Format)?;
    let (version, _) = after_magic
        .split_first_chunk::<2>()
        .ok_or(MapSnapshotError::Format)?;
    if u16::from_le_bytes(*version) != MAP_VERSION {
        return Err(MapSnapshotError::Format);
    }
    if blake3::hash(rest).as_bytes() != hash {
        return Err(MapSnapshotError::Damaged);
    }
    Ok(*hash)
}

/// Decodes a `.dssmap` snapshot.
///
/// # Errors
/// The bytes are no `.dssmap`, damaged, or say what no map is.
pub fn decode(bytes: &[u8]) -> Result<BuildingMap, MapSnapshotError> {
    let (rest, hash) = bytes
        .split_last_chunk::<MAP_HASH>()
        .ok_or(MapSnapshotError::Format)?;
    let after_magic = rest
        .strip_prefix(MAP_MAGIC)
        .ok_or(MapSnapshotError::Format)?;
    let (version, content) = after_magic
        .split_first_chunk::<2>()
        .ok_or(MapSnapshotError::Format)?;
    if u16::from_le_bytes(*version) != MAP_VERSION {
        return Err(MapSnapshotError::Format);
    }
    if blake3::hash(rest).as_bytes() != hash {
        return Err(MapSnapshotError::Damaged);
    }
    let mut from = MapIn(content);
    let bounds = TileArea {
        min: from.point()?,
        max: from.point()?,
    };
    let statics = from.list(|from| {
        Ok(StaticPiece {
            id: from.u16()?,
            at: from.point()?,
            z: from.i16()?,
            hue: from.u16()?,
        })
    })?;
    let doors = from.list(|from| {
        Ok(DoorLeaf {
            portal: from.text()?,
            level: from.i16()?,
            at: from.point()?,
            z: from.i16()?,
            across: from.truth()?,
            second: from.truth()?,
            state: portal_state_of(from.byte()?)?,
            material: from.text()?,
        })
    })?;
    let rooms = from.list(|from| {
        Ok(RoomNode {
            cell: from.text()?,
            level: from.i16()?,
            min_q: from.point()?,
            max_q: from.point()?,
            tiles: TileArea {
                min: from.point()?,
                max: from.point()?,
            },
            floor_z: from.i16()?,
            floor_z_mm: from.i32()?,
            clear_height_mm: from.u32()?,
            enclosure: match from.byte()? {
                0 => Enclosure::Indoor,
                1 => Enclosure::SemiOpen,
                2 => Enclosure::Outdoor,
                _ => return Err(MapSnapshotError::Content("an enclosure there is not")),
            },
            playable: from.truth()?,
            tags: from.list(MapIn::text)?,
            cutaway_group: from.u16()?,
        })
    })?;
    let links = from.list(|from| {
        let sides = [from.maybe_u16()?, from.maybe_u16()?];
        let tiles = from.list(MapIn::point)?;
        let kind = match from.byte()? {
            0 => RoomLinkKind::Portal {
                id: from.text()?,
                kind: match from.byte()? {
                    0 => PortalKind::Door,
                    1 => PortalKind::Window,
                    2 => PortalKind::Archway,
                    _ => return Err(MapSnapshotError::Content("a kind of portal there is not")),
                },
                state: portal_state_of(from.byte()?)?,
            },
            1 => RoomLinkKind::Stair { id: from.text()? },
            _ => return Err(MapSnapshotError::Content("a kind of link there is not")),
        };
        Ok(RoomLink { sides, tiles, kind })
    })?;
    let stairs = from.list(|from| {
        Ok(StairRun {
            id: from.text()?,
            from_cell: from.u16()?,
            to_cell: from.u16()?,
            from_level: from.i16()?,
            to_level: from.i16()?,
            foot: from.list(MapIn::point)?,
            steps: from.list(MapIn::point)?,
            head: from.list(MapIn::point)?,
            direction: match from.byte()? {
                0 => StepDirection::North,
                1 => StepDirection::East,
                2 => StepDirection::South,
                3 => StepDirection::West,
                _ => return Err(MapSnapshotError::Content("a stair direction there is not")),
            },
            width_q: from.u16()?,
        })
    })?;
    if !from.0.is_empty() {
        return Err(MapSnapshotError::Content("something is left over"));
    }
    let cell_side = |side: Option<u16>| side.is_none_or(|nth| usize::from(nth) < rooms.len());
    if !links.iter().flat_map(|link| link.sides).all(cell_side)
        || !stairs.iter().all(|stair| {
            usize::from(stair.from_cell) < rooms.len() && usize::from(stair.to_cell) < rooms.len()
        })
    {
        return Err(MapSnapshotError::Content(
            "a part of it joins what is not there",
        ));
    }
    Ok(BuildingMap {
        bounds,
        statics,
        doors,
        rooms,
        links,
        stairs,
    })
}

struct MapOut(Vec<u8>);

impl MapOut {
    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn byte(&mut self, byte: u8) {
        self.0.push(byte);
    }

    fn truth(&mut self, value: bool) {
        self.byte(u8::from(value));
    }

    fn point(&mut self, [x, y]: [i32; 2]) {
        self.bytes(&x.to_le_bytes());
        self.bytes(&y.to_le_bytes());
    }

    fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        let count = u32::try_from(items.len()).unwrap_or(u32::MAX);
        self.bytes(&count.to_le_bytes());
        for item in items {
            each(self, item);
        }
    }

    fn text(&mut self, text: &str) {
        self.list(text.as_bytes(), |out, &byte| out.byte(byte));
    }
}

struct MapIn<'a>(&'a [u8]);

impl MapIn<'_> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], MapSnapshotError> {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(MapSnapshotError::Content("it ends too soon"))?;
        self.0 = rest;
        Ok(*head)
    }

    fn byte(&mut self) -> Result<u8, MapSnapshotError> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn truth(&mut self) -> Result<bool, MapSnapshotError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(MapSnapshotError::Content("neither yes nor no")),
        }
    }

    fn u16(&mut self) -> Result<u16, MapSnapshotError> {
        self.array().map(u16::from_le_bytes)
    }

    fn i16(&mut self) -> Result<i16, MapSnapshotError> {
        self.array().map(i16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, MapSnapshotError> {
        self.array().map(u32::from_le_bytes)
    }

    fn i32(&mut self) -> Result<i32, MapSnapshotError> {
        self.array().map(i32::from_le_bytes)
    }

    fn point(&mut self) -> Result<[i32; 2], MapSnapshotError> {
        Ok([self.i32()?, self.i32()?])
    }

    fn maybe_u16(&mut self) -> Result<Option<u16>, MapSnapshotError> {
        match self.byte()? {
            0 => Ok(None),
            1 => Ok(Some(self.u16()?)),
            _ => Err(MapSnapshotError::Content("neither yes nor no")),
        }
    }

    fn list<T>(
        &mut self,
        mut each: impl FnMut(&mut Self) -> Result<T, MapSnapshotError>,
    ) -> Result<Vec<T>, MapSnapshotError> {
        let count = self.u32()?;
        (0..count).map(|_| each(self)).collect()
    }

    fn text(&mut self) -> Result<String, MapSnapshotError> {
        let bytes = self.list(Self::byte)?;
        String::from_utf8(bytes).map_err(|_| MapSnapshotError::Content("a text that is none"))
    }
}
