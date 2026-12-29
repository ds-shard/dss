//! Projection of a `data/places/` building document into classic UO statics, door leaves,
//! room graph and stair links (RFC-0067 §7).

use std::collections::BTreeMap;

use super::materials::{Materials, WallMaterial};
use super::{Body, Place};
use crate::rafdonia::{RoomUse, STOREY, project_drawing};

/// Elevation rise per stair step (`STOREY / 4 = 5` Z).
const STAIR_RISE: i32 = (STOREY as i32) / 4;
/// Number of steps per flight.
const STAIR_STEPS: i32 = 4;
/// Classic wooden wall sign static id emitted for `S` tiles.
const SIGN_STATIC_ID: u16 = 0x0B95;
/// Maximum Z coordinate a classic UO map can hold.
const MAX_MAP_Z: i32 = 127;

/// A classic UO static piece emitted by projecting a building document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectedStatic {
    /// Local tile offset `[x, y]` from the north-west corner of the drawing.
    pub at: [i32; 2],
    /// Elevation relative to the building's ground Z.
    pub z: i8,
    /// Classic client static graphic id.
    pub id: u16,
    /// Static hue (0 for default).
    pub hue: u16,
}

/// Orientation of a door leaf on a doorway edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorSide {
    /// Leaf sits on the south edge of its tile (east–west wall).
    South,
    /// Leaf sits on the east edge of its tile (north–south wall).
    East,
}

/// A hinged door leaf emitted for a `+` doorway (never for `/` arches).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectedDoor {
    /// Local tile offset `[x, y]`.
    pub at: [i32; 2],
    /// Base elevation relative to the building's ground Z.
    pub z: i8,
    /// Edge on which the door hangs.
    pub side: DoorSide,
}

/// Opening pierced in a projected wall edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallOpeningKind {
    /// Hinged door (`+`).
    Door,
    /// Locked hinged door (`L`).
    LockedDoor,
    /// Barricaded hinged door (`B`).
    Barricade,
    /// Open archway without a leaf (`/`).
    Archway,
    /// Window (`=`).
    Window,
    /// Solid wall carrying a hung sign (`S`).
    Sign,
}

/// One tile-wide wall edge of a projected building (RFC-0067 §7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedWall {
    /// Storey index (`0` = ground).
    pub storey: u8,
    /// Local tile offset `[x, y]` whose south or east edge holds this wall.
    pub at: [i32; 2],
    /// Whether the wall runs along the south edge (`true`) or east edge (`false`).
    pub south_facing: bool,
    /// Room ids on either side (`0` = outdoors).
    pub rooms: [u32; 2],
    /// Material name from `data/places/materials.toml`.
    pub material: String,
    /// Whether this wall faces outdoors (`true`) or separates two interior rooms (`false`).
    pub exterior: bool,
    /// Door, archway or window pierced in this tile edge, if any.
    pub opening: Option<WallOpeningKind>,
}

/// One room on one storey of a projected building.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedRoom {
    /// Storey index (`0` = ground).
    pub storey: u8,
    /// Room number from the plan (`>= 1`).
    pub id: u32,
    /// What the room is for.
    pub usage: RoomUse,
    /// Floor elevation relative to the building's ground Z.
    pub z: i8,
    /// Whether the room is open air / a porch (no roof over it).
    pub open_air: bool,
    /// Bounding box `[min_x, min_y, max_x, max_y]` in local tiles (wall edges included).
    pub bounds: [i32; 4],
    /// Walkable floor tiles belonging to this room.
    pub tiles: Vec<[i32; 2]>,
}

/// A stair flight linking one storey to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectedStair {
    /// Lower storey index (`0` = ground).
    pub from_storey: u8,
    /// Tile just before the first step.
    pub foot: [i32; 2],
    /// Horizontal step direction `dx` (`-1`, `0`, or `1`).
    pub dx: i32,
    /// Horizontal step direction `dy` (`-1`, `0`, or `1`).
    pub dy: i32,
}

/// Complete static projection of a building document (RFC-0067 §7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedBuilding {
    /// Document id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Total drawing size `[width, depth]` in tiles.
    pub size: [i32; 2],
    /// Street tile just outside the front door.
    pub step: [i32; 2],
    /// Classic statics (floors, walls, windows, stairs, furniture, roof).
    pub statics: Vec<ProjectedStatic>,
    /// Hinged door leaves (`+` doorways; `/` arches have no leaf).
    pub doors: Vec<ProjectedDoor>,
    /// Room graph grouped by storey.
    pub rooms: Vec<ProjectedRoom>,
    /// Tile-wide wall edges with material and opening metadata.
    pub walls: Vec<ProjectedWall>,
    /// Stair flights connecting adjacent storeys.
    pub stairs: Vec<ProjectedStair>,
}

impl Place {
    /// Projects a `building` document rotated `rotation` quarter turns clockwise (`0..=3`) into
    /// classic UO statics, doors, rooms and stairs using `materials`.
    ///
    /// # Errors
    /// Returns a message if this document is not a building, `rotation > 3`, a material is missing
    /// from `materials`, the drawing is invalid, or the roof rises past map Z `127`.
    pub fn project_building(
        &self,
        materials: &Materials,
        rotation: u8,
    ) -> Result<ProjectedBuilding, String> {
        let Body::Building(building) = self.body() else {
            return Err(format!("`{}` is not a building document", self.id()));
        };
        let outer = materials
            .wall(&building.walls)
            .ok_or_else(|| format!("unknown wall material `{}`", building.walls))?;
        let inner_name = building.inner_walls.as_deref().unwrap_or(&building.walls);
        let inner = materials
            .wall(inner_name)
            .ok_or_else(|| format!("unknown inner wall material `{inner_name}`"))?;
        let roof = materials
            .roof(&building.roof)
            .ok_or_else(|| format!("unknown roof material `{}`", building.roof))?;

        let plan = project_drawing(self.name(), building, rotation)?;
        let storeys_len = i32::try_from(plan.storeys.len()).map_err(|_| "too many storeys")?;
        let roof_base = storeys_len * i32::from(STOREY);
        let roof_span = (plan.wide.min(plan.deep) / 2) * 3;
        if roof_base + roof_span > MAX_MAP_Z {
            return Err(format!(
                "building `{}` reaches Z {}, above map ceiling {MAX_MAP_Z}",
                self.id(),
                roof_base + roof_span
            ));
        }

        let mut statics = Vec::new();
        let mut doors = Vec::new();
        let mut rooms = Vec::new();
        let mut walls = Vec::new();
        let mut stairs = Vec::new();

        for (s_idx, storey) in plan.storeys.iter().enumerate() {
            let src_storey = &building.storeys[s_idx];
            let base_z = i32::try_from(s_idx).map_err(|_| "too many storeys")? * i32::from(STOREY);
            let base_z_i8 = i8::try_from(base_z).map_err(|_| "storey z out of range")?;
            let storey_u8 = u8::try_from(s_idx).map_err(|_| "too many storeys")?;

            let room_of =
                |x: i32, y: i32| -> u32 { storey.rooms.get(&(x, y)).copied().unwrap_or(0) };
            let raw_at = |x: i32, y: i32| -> char {
                if (0..plan.wide).contains(&x) && (0..plan.deep).contains(&y) {
                    storey.raw_grid[(y * plan.wide + x) as usize]
                } else {
                    ' '
                }
            };
            let door_map: BTreeMap<(i32, i32), bool> = storey.doors.iter().copied().collect();

            // 1. Floor tiles (excluding empty shaft tiles) and room grouping.
            let mut by_room: BTreeMap<u32, Vec<[i32; 2]>> = BTreeMap::new();
            let floor_set = if s_idx == 0 {
                &materials.floors.ground
            } else {
                &materials.floors.upper
            };
            for &(x, y) in storey.floors.iter().chain(door_map.keys()) {
                let variant = (x.abs() + y.abs()) as usize % floor_set.len();
                statics.push(ProjectedStatic {
                    at: [x, y],
                    z: base_z_i8,
                    id: floor_set[variant],
                    hue: 0,
                });
                let room_id = room_of(x, y);
                if room_id > 0 && storey.floors.contains(&(x, y)) {
                    by_room.entry(room_id).or_default().push([x, y]);
                }
            }
            for (room_id, usage) in &storey.uses {
                let open_air = src_storey.open_air.contains(room_id);
                let (mut rx0, mut ry0, mut rx1, mut ry1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
                for (&(tx, ty), &rid) in &storey.rooms {
                    if rid == *room_id {
                        rx0 = rx0.min(tx);
                        ry0 = ry0.min(ty);
                        rx1 = rx1.max(tx);
                        ry1 = ry1.max(ty);
                    }
                }
                rooms.push(ProjectedRoom {
                    storey: storey_u8,
                    id: *room_id,
                    usage: *usage,
                    z: base_z_i8,
                    open_air,
                    bounds: [rx0, ry0, rx1, ry1],
                    tiles: by_room.remove(room_id).unwrap_or_default(),
                });
            }

            // 2. Walls, windows, posts and doorways on south/east edges of each tile.
            for y in 0..plan.deep {
                for x in 0..plan.wide {
                    let here = room_of(x, y);
                    let south_room = room_of(x, y + 1);
                    let east_room = room_of(x + 1, y);
                    let diag_room = room_of(x + 1, y + 1);
                    let south_diff = here != south_room;
                    let east_diff = here != east_room;
                    let diag_diff = here != diag_room;
                    if !south_diff && !east_diff && !diag_diff {
                        continue;
                    }
                    let ch = raw_at(x, y);
                    let is_window = ch == '=';
                    let is_sign = ch == 'S';
                    let door_dir = door_map.get(&(x, y)).copied();
                    let is_arch = ch == '/';

                    if let Some(south_facing) = door_dir {
                        let other = if south_facing { south_room } else { east_room };
                        let exterior = here == 0 || other == 0;
                        let opening_kind = match ch {
                            '/' => WallOpeningKind::Archway,
                            'L' => WallOpeningKind::LockedDoor,
                            'X' => WallOpeningKind::Barricade,
                            _ => WallOpeningKind::Door,
                        };
                        walls.push(ProjectedWall {
                            storey: storey_u8,
                            at: [x, y],
                            south_facing,
                            rooms: [here, other],
                            material: if exterior {
                                building.walls.clone()
                            } else {
                                inner_name.to_string()
                            },
                            exterior,
                            opening: Some(opening_kind),
                        });
                        if !is_arch {
                            doors.push(ProjectedDoor {
                                at: [x, y],
                                z: base_z_i8,
                                side: if south_facing {
                                    DoorSide::South
                                } else {
                                    DoorSide::East
                                },
                            });
                        }
                        // Leave doorway edge open so mobiles walk straight through.
                        continue;
                    }

                    let edge_opening = if is_window {
                        Some(WallOpeningKind::Window)
                    } else if is_sign {
                        Some(WallOpeningKind::Sign)
                    } else {
                        None
                    };
                    if south_diff {
                        let exterior = here == 0 || south_room == 0;
                        walls.push(ProjectedWall {
                            storey: storey_u8,
                            at: [x, y],
                            south_facing: true,
                            rooms: [here, south_room],
                            material: if exterior {
                                building.walls.clone()
                            } else {
                                inner_name.to_string()
                            },
                            exterior,
                            opening: edge_opening,
                        });
                    }
                    if east_diff {
                        let exterior = here == 0 || east_room == 0;
                        walls.push(ProjectedWall {
                            storey: storey_u8,
                            at: [x, y],
                            south_facing: false,
                            rooms: [here, east_room],
                            material: if exterior {
                                building.walls.clone()
                            } else {
                                inner_name.to_string()
                            },
                            exterior,
                            opening: edge_opening,
                        });
                    }

                    let mat = |a: u32, b: u32| -> &WallMaterial {
                        if a == 0 || b == 0 { outer } else { inner }
                    };
                    let id = match (south_diff, east_diff) {
                        (true, true) => mat(here, south_room.min(east_room)).corner,
                        (true, false) => {
                            let m = mat(here, south_room);
                            if is_window { m.window_south } else { m.south }
                        }
                        (false, true) => {
                            let m = mat(here, east_room);
                            if is_window { m.window_east } else { m.east }
                        }
                        (false, false) => mat(here, diag_room).post,
                    };
                    statics.push(ProjectedStatic {
                        at: [x, y],
                        z: base_z_i8,
                        id,
                        hue: 0,
                    });
                    if is_sign {
                        let sign_z =
                            i8::try_from(base_z + 12).map_err(|_| "sign z out of range")?;
                        statics.push(ProjectedStatic {
                            at: [x, y],
                            z: sign_z,
                            id: SIGN_STATIC_ID,
                            hue: 0,
                        });
                    }
                }
            }

            // 3. Furniture.
            for &(tile, dz, id) in &storey.things {
                let z = i8::try_from(base_z + dz).map_err(|_| "furniture z out of range")?;
                statics.push(ProjectedStatic {
                    at: [tile.0, tile.1],
                    z,
                    id,
                    hue: 0,
                });
            }

            // 4. Stairs going up from this storey.
            if let Some(&(fx, fy, dx, dy)) = plan.stairs.get(s_idx) {
                let step_id = match (dx, dy) {
                    (0, -1) => materials.stairs.north,
                    (-1, 0) => materials.stairs.west,
                    (0, 1) => materials.stairs.south,
                    _ => materials.stairs.east,
                };
                for step in 0..STAIR_STEPS {
                    let sx = fx + dx * (step + 1);
                    let sy = fy + dy * (step + 1);
                    for block in 0..step {
                        let bz = i8::try_from(base_z + block * STAIR_RISE)
                            .map_err(|_| "stair block z out of range")?;
                        statics.push(ProjectedStatic {
                            at: [sx, sy],
                            z: bz,
                            id: materials.stairs.block,
                            hue: 0,
                        });
                    }
                    let sz = i8::try_from(base_z + step * STAIR_RISE)
                        .map_err(|_| "stair step z out of range")?;
                    statics.push(ProjectedStatic {
                        at: [sx, sy],
                        z: sz,
                        id: step_id,
                        hue: 0,
                    });
                }
                stairs.push(ProjectedStair {
                    from_storey: storey_u8,
                    foot: [fx, fy],
                    dx,
                    dy,
                });
            }
        }

        // 5. Roof over non-open-air tiles of the top storey.
        if let Some((top_idx, top)) = plan.storeys.iter().enumerate().next_back() {
            let src_top = &building.storeys[top_idx];
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, 0, 0);
            let mut roofed = Vec::new();
            for &(x, y) in &top.floors {
                let room_id = top.rooms.get(&(x, y)).copied().unwrap_or(0);
                if src_top.open_air.contains(&room_id) {
                    continue;
                }
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                roofed.push((x, y));
            }
            let east_to_west = (max_x - min_x) >= (max_y - min_y);
            for (x, y) in roofed {
                let (from_low, from_high, low, high, ridge) = if east_to_west {
                    (y - min_y, max_y - y, roof.north, roof.south, roof.ridge_ew)
                } else {
                    (x - min_x, max_x - x, roof.west, roof.east, roof.ridge_ns)
                };
                let piece = match from_low.cmp(&from_high) {
                    std::cmp::Ordering::Less => low,
                    std::cmp::Ordering::Equal => ridge,
                    std::cmp::Ordering::Greater => high,
                };
                let z = i8::try_from(roof_base + from_low.min(from_high) * 3)
                    .map_err(|_| "roof z out of range")?;
                statics.push(ProjectedStatic {
                    at: [x, y],
                    z,
                    id: piece,
                    hue: 0,
                });
            }
        }

        Ok(ProjectedBuilding {
            id: self.id().to_string(),
            name: self.name().to_string(),
            size: [plan.wide, plan.deep],
            step: [plan.step.0, plan.step.1],
            statics,
            doors,
            rooms,
            walls,
            stairs,
        })
    }
}
