//! Migration bridge from Rafdonia's procedural [`Building`] (`RFC-0040 §4`) to live BIM-lite
//! [`StructurePlan`] entities (`RFC-0065` Cycle 8 / Option 2).
//!
//! Converts every storey's `BuildingPlan` (rooms, walls, doors/windows/archways) and inter-storey
//! `Stairs` into deterministic quantum-grid (`Q = 250 mm`, `TILE_Q = 4`) `StructurePlan` parts
//! using pure integer math and zero floating point.

use std::collections::BTreeMap;

use uo_data::rafdonia::{Beyond, Building, BuildingKind, Filling, STOREY, Wall, WallSide};
use uo_ecsr::{
    BoundarySegment, Enclosure, GameCommand, Permeability, PlannedCell, PlannedPortal,
    PlannedStair, PlannedWall, SpaceCell, StructureCmd, StructurePlan, TILE_Q, VerticalLink,
    WallPortal, WallPortalKind, WallPortalState,
};
use uo_types::{Facet, Point3D};

use crate::HeadlessShard;

/// Assembly IDs matching `blueprints/projection.toml`.
const ASM_EXT_STONE_WALL: u16 = 1;
const ASM_INT_TIMBER_PARTITION: u16 = 2;

/// One Rafdonia city building converted into a placeable BIM-lite [`StructurePlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RafdoniaStructure {
    /// North-west tile origin of the building's bounding box on the facet.
    pub origin: Point3D,
    /// Deterministic BIM-lite structure plan ready for `StructureCmd::RaiseStructure`.
    pub plan: StructurePlan,
    /// Where each wall of `plan` stands on the map, in the same order.
    pub walls: Vec<WallTiles>,
    /// The tile of the first leaf of each portal of `plan` that is a door, in the same order.
    pub doors: Vec<Option<Point3D>>,
}

/// The tiles of the map a wall stands on: a straight run of one storey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallTiles {
    /// The first tile, from the north or the west.
    pub from: (u16, u16),
    /// The last.
    pub to: (u16, u16),
    /// The floor of its storey.
    pub floor: i8,
}

impl WallTiles {
    /// Every tile of it, on the floor of its storey.
    pub fn tiles(self) -> impl Iterator<Item = Point3D> {
        let ((west, north), (east, south)) = (self.from, self.to);
        (north..=south)
            .flat_map(move |y| (west..=east).map(move |x| Point3D::new(x, y, self.floor)))
    }
}

/// Summary of raising converted Rafdonia city buildings into a shard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RafdoniaMigrationReport {
    /// Buildings attempted from the city list.
    pub attempted: usize,
    /// Buildings successfully raised as live `Structure` entities.
    pub raised: usize,
    /// Buildings skipped because they had no valid geometry or overlapped an existing door/building.
    pub skipped: usize,
    /// Total live `SpaceCell` entities created.
    pub total_cells: usize,
    /// Total live `BoundarySegment` entities created.
    pub total_walls: usize,
    /// Total live `WallPortal` entities created.
    pub total_portals: usize,
    /// Total live `VerticalLink` stair entities created.
    pub total_stairs: usize,
}

/// Deterministic 64-bit FNV-1a key for one part of a Rafdonia building.
fn part_key(building_index: usize, tag: u8, ordinal: u32) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in (building_index as u64).to_le_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^= u64::from(tag);
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    for b in ordinal.to_le_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

/// Deterministic 32-byte fingerprint of a converted Rafdonia building plan.
fn plan_fingerprint(
    building_index: usize,
    bounds: (u16, u16, u16, u16),
    counts: [usize; 4],
) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (chunk_idx, chunk) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let seed = part_key(
            building_index,
            0xF0u8.wrapping_add(chunk_idx as u8),
            u32::try_from(counts[chunk_idx]).unwrap_or(u32::MAX)
                ^ (u32::from(bounds.0) << 16)
                ^ u32::from(bounds.1),
        );
        *chunk = seed.to_le_bytes();
    }
    out
}

/// Maps a Rafdonia wall material name to `(assembly_id, thickness_mm, max_hp, flammability, through)`.
fn wall_physics(material: &str) -> (u16, u16, u16, u16, Permeability) {
    let lower = material.to_ascii_lowercase();
    let timber = ["wood", "timber", "plank", "log"];
    if timber.iter().any(|it| lower.contains(it)) {
        (
            ASM_INT_TIMBER_PARTITION,
            120,
            600,
            650,
            Permeability {
                sight: 0,
                sound: 126,
                gas: 0,
                heat: 588,
            },
        )
    } else {
        (
            ASM_EXT_STONE_WALL,
            250,
            2_400,
            0,
            Permeability {
                sight: 0,
                sound: 13,
                gas: 0,
                heat: 357,
            },
        )
    }
}

/// What the cell of `room` on `storey` is called in the plan of its building.
pub(crate) fn room_name(storey: usize, room: u8) -> String {
    format!("s{storey}_r{room}")
}

/// Whether a wall of `material`, as `city.toml` calls it, burns.
pub(crate) fn burns(material: &str) -> bool {
    let (_, _, _, flammability, _) = wall_physics(material);
    flammability > 0
}

fn door_leaf(exterior: bool) -> Permeability {
    if exterior {
        // Matches `oak_heavy` in `medieval_stone_timber.toml`.
        Permeability {
            sight: 0,
            sound: 50,
            gas: 20,
            heat: 714,
        }
    } else {
        // Matches `pine_light`.
        Permeability {
            sight: 0,
            sound: 200,
            gas: 50,
            heat: 833,
        }
    }
}

fn window_leaf() -> Permeability {
    // Matches `shutter_wood`.
    Permeability {
        sight: 100,
        sound: 316,
        gas: 150,
        heat: 909,
    }
}

fn kind_slug(kind: BuildingKind) -> &'static str {
    match kind {
        BuildingKind::House => "house",
        BuildingKind::Manor => "manor",
        BuildingKind::Temple => "temple",
        BuildingKind::Bank => "bank",
        BuildingKind::Exchange => "exchange",
        BuildingKind::Guildhall => "guildhall",
        BuildingKind::TownHall => "town_hall",
        BuildingKind::Library => "library",
        BuildingKind::Inn => "inn",
        BuildingKind::Stable => "stable",
        BuildingKind::Smithy => "smithy",
        BuildingKind::Barracks => "barracks",
        BuildingKind::MageTower => "mage_tower",
        BuildingKind::Lighthouse => "lighthouse",
        BuildingKind::Theatre => "theatre",
        BuildingKind::Baths => "baths",
        BuildingKind::Warehouse => "warehouse",
        BuildingKind::Armorer => "armorer",
        BuildingKind::Weaponsmith => "weaponsmith",
        BuildingKind::Apothecary => "apothecary",
        BuildingKind::Provisioner => "provisioner",
        BuildingKind::Bakery => "bakery",
        BuildingKind::Tavern => "tavern",
        BuildingKind::Tailor => "tailor",
        BuildingKind::Carpenter => "carpenter",
    }
}

/// Converts a Rafdonia [`Wall`] into local quantum endpoints `(p0_q, p1_q)` relative to `(west, north)`.
fn wall_segment_q(wall: &Wall, west: u16, north: u16) -> Option<([i32; 2], [i32; 2])> {
    let x0 = i32::from(wall.from.0.min(wall.to.0)).checked_sub(i32::from(west))?;
    let y0 = i32::from(wall.from.1.min(wall.to.1)).checked_sub(i32::from(north))?;
    let x1 = i32::from(wall.from.0.max(wall.to.0)).checked_sub(i32::from(west))? + 1;
    let y1 = i32::from(wall.from.1.max(wall.to.1)).checked_sub(i32::from(north))? + 1;
    let (p0, p1) = match wall.side {
        WallSide::North => ([x0 * TILE_Q, y0 * TILE_Q], [x1 * TILE_Q, y0 * TILE_Q]),
        WallSide::South => ([x0 * TILE_Q, y1 * TILE_Q], [x1 * TILE_Q, y1 * TILE_Q]),
        WallSide::West => ([x0 * TILE_Q, y0 * TILE_Q], [x0 * TILE_Q, y1 * TILE_Q]),
        WallSide::East => ([x1 * TILE_Q, y0 * TILE_Q], [x1 * TILE_Q, y1 * TILE_Q]),
    };
    if (p0[0] == p1[0] && p0[1] < p1[1]) || (p0[1] == p1[1] && p0[0] < p1[0]) {
        Some((p0, p1))
    } else {
        None
    }
}

/// West, north, east and south of every room and wall of `building`, inclusive. A wing may reach
/// beyond [`Building::bounds`].
pub(crate) fn extent(building: &Building) -> (u16, u16, u16, u16) {
    let rooms = building.storeys().flat_map(|plan| &plan.rooms);
    let rooms = rooms.flat_map(|room| room.floor.iter().map(|&[w, n, e, s]| (w, n, e, s)));
    let walls = building.storeys().flat_map(|plan| &plan.walls);
    let walls = walls.map(|wall| {
        let ((ax, ay), (bx, by)) = (wall.from, wall.to);
        (ax.min(bx), ay.min(by), ax.max(bx), ay.max(by))
    });
    rooms.chain(walls).fold(building.bounds, |all, it| {
        (
            all.0.min(it.0),
            all.1.min(it.1),
            all.2.max(it.2),
            all.3.max(it.3),
        )
    })
}

/// Converts one procedural Rafdonia [`Building`] into a valid, deterministic [`RafdoniaStructure`].
///
/// Returns `None` if the building has no valid rooms or bounding geometry.
#[must_use]
pub fn convert_rafdonia_building(index: usize, building: &Building) -> Option<RafdoniaStructure> {
    let (west, north, _east, _south) = extent(building);
    let storey_h_mm = u32::try_from(i32::from(STOREY) * 100)
        .unwrap_or(2_000)
        .max(2_000);
    let door_head_mm = u16::try_from(storey_h_mm.min(1_900)).unwrap_or(1_900);
    let window_head_mm = u16::try_from(storey_h_mm.min(1_800)).unwrap_or(1_800);
    let enclosure = if matches!(building.kind, BuildingKind::Stable) {
        Enclosure::SemiOpen
    } else {
        Enclosure::Indoor
    };

    let mut cells: Vec<PlannedCell> = Vec::new();
    let mut cell_index: BTreeMap<(usize, u8), u16> = BTreeMap::new();
    let mut first_cell_on_storey: BTreeMap<usize, u16> = BTreeMap::new();

    for (storey_idx, plan) in building.storeys().enumerate() {
        let floor_z_mm = i32::try_from(storey_idx).unwrap_or(0) * i32::from(STOREY) * 100;
        let cutaway_group = u16::try_from(storey_idx + 1).unwrap_or(u16::MAX);
        for room in &plan.rooms {
            let mut rx0 = u16::MAX;
            let mut ry0 = u16::MAX;
            let mut rx1 = 0u16;
            let mut ry1 = 0u16;
            for &[w, n, e, s] in &room.floor {
                rx0 = rx0.min(w);
                ry0 = ry0.min(n);
                rx1 = rx1.max(e);
                ry1 = ry1.max(s);
            }
            if rx0 > rx1 || ry0 > ry1 || rx0 < west || ry0 < north {
                continue;
            }
            let min_q = [
                i32::from(rx0 - west) * TILE_Q,
                i32::from(ry0 - north) * TILE_Q,
            ];
            let max_q = [
                i32::from(rx1 - west + 1) * TILE_Q,
                i32::from(ry1 - north + 1) * TILE_Q,
            ];
            if min_q[0] >= max_q[0] || min_q[1] >= max_q[1] {
                continue;
            }
            let area_mm2 =
                i64::from(max_q[0] - min_q[0]) * i64::from(max_q[1] - min_q[1]) * 250 * 250;
            let vol_dm3 = u32::try_from(area_mm2 * i64::from(storey_h_mm) / 1_000_000)
                .unwrap_or(u32::MAX)
                .max(1);
            let idx = u16::try_from(cells.len()).ok()?;
            cell_index.insert((storey_idx, room.id), idx);
            first_cell_on_storey.entry(storey_idx).or_insert(idx);
            cells.push(PlannedCell {
                key: part_key(index, 1, u32::from(idx)),
                name: room_name(storey_idx, room.id),
                cell: SpaceCell {
                    level: i16::try_from(storey_idx).unwrap_or(i16::MAX),
                    min_q,
                    max_q,
                    floor_z_mm,
                    clear_height_mm: storey_h_mm,
                    volume_dm3: vol_dm3,
                    enclosure,
                    playable: true,
                    cutaway_group,
                },
            });
        }
    }

    if cells.is_empty() {
        return None;
    }

    let mut walls: Vec<PlannedWall> = Vec::new();
    let mut portals: Vec<PlannedPortal> = Vec::new();
    let mut wall_tiles: Vec<WallTiles> = Vec::new();
    let mut doors: Vec<Option<Point3D>> = Vec::new();

    for (storey_idx, plan) in building.storeys().enumerate() {
        let floor = i8::try_from(storey_idx).ok()?.checked_mul(STOREY)?;
        for wall in &plan.walls {
            let Some(&room_cell) = cell_index.get(&(storey_idx, wall.room)) else {
                continue;
            };
            let Some((p0_q, p1_q)) = wall_segment_q(wall, west, north) else {
                continue;
            };
            let (sides, exterior) = match wall.beyond {
                Beyond::Room(other) => match cell_index.get(&(storey_idx, other)) {
                    Some(&other_cell) if other_cell != room_cell => {
                        (vec![room_cell, other_cell], false)
                    }
                    _ => (vec![room_cell], true),
                },
                Beyond::Outdoors | Beyond::Neighbour => (vec![room_cell], true),
            };
            let (assembly, thickness_mm, max_hp, flammability, through) =
                wall_physics(wall.material);
            let wall_idx = u16::try_from(walls.len()).ok()?;
            let Some(wall_len_q) = u16::try_from((p1_q[0] - p0_q[0]) + (p1_q[1] - p0_q[1])).ok()
            else {
                continue;
            };
            let seg = BoundarySegment {
                level: i16::try_from(storey_idx).unwrap_or(i16::MAX),
                p0_q,
                p1_q,
                thickness_mm,
                height_mm: storey_h_mm,
                assembly,
                hp: u32::from(max_hp),
                max_hp: u32::from(max_hp),
                load_bearing: exterior,
                flammability,
                through,
            };
            walls.push(PlannedWall {
                key: part_key(index, 2, u32::from(wall_idx)),
                wall: seg,
                cells: sides,
            });
            wall_tiles.push(WallTiles {
                from: wall.from,
                to: wall.to,
                floor,
            });

            let along_x = matches!(wall.side, WallSide::North | WallSide::South);
            let wall_start_tile = if along_x {
                wall.from.0.min(wall.to.0)
            } else {
                wall.from.1.min(wall.to.1)
            };

            for opening in &wall.openings {
                let (op_start, op_end) = if along_x {
                    (
                        opening.from.0.min(opening.to.0),
                        opening.from.0.max(opening.to.0),
                    )
                } else {
                    (
                        opening.from.1.min(opening.to.1),
                        opening.from.1.max(opening.to.1),
                    )
                };
                if op_start < wall_start_tile {
                    continue;
                }
                let offset_q = u16::try_from(i32::from(op_start - wall_start_tile) * TILE_Q)
                    .unwrap_or(u16::MAX);
                let width_q =
                    u16::try_from(i32::from(op_end - op_start + 1) * TILE_Q).unwrap_or(u16::MAX);
                if width_q == 0 || u32::from(offset_q) + u32::from(width_q) > u32::from(wall_len_q)
                {
                    continue;
                }
                let (kind, state, sill_mm, head_mm, leaf) = match opening.filling {
                    Filling::Door => (
                        WallPortalKind::Door,
                        WallPortalState::Closed,
                        0u16,
                        door_head_mm,
                        door_leaf(exterior),
                    ),
                    Filling::Window => (
                        WallPortalKind::Window,
                        WallPortalState::Open,
                        900u16,
                        window_head_mm,
                        window_leaf(),
                    ),
                    Filling::Nothing => (
                        WallPortalKind::Archway,
                        WallPortalState::Open,
                        0u16,
                        door_head_mm,
                        Permeability {
                            sight: 1_000,
                            sound: 1_000,
                            gas: 1_000,
                            heat: 1_000,
                        },
                    ),
                };
                doors.push(
                    (opening.filling == Filling::Door)
                        .then(|| Point3D::new(opening.from.0, opening.from.1, floor)),
                );
                let p_ord = u32::try_from(portals.len()).unwrap_or(u32::MAX);
                portals.push(PlannedPortal {
                    key: part_key(index, 3, p_ord),
                    name: format!("s{storey_idx}_p{p_ord}"),
                    wall: wall_idx,
                    portal: WallPortal {
                        kind,
                        state,
                        offset_q,
                        width_q,
                        sill_mm,
                        head_mm,
                        leaf,
                    },
                });
            }
        }
    }

    let mut stairs: Vec<PlannedStair> = Vec::new();
    let storey_plans: Vec<_> = building.storeys().collect();
    for (stair_idx, flight) in building.stairs.iter().enumerate() {
        let lower_plan = storey_plans.get(stair_idx);
        let upper_plan = storey_plans.get(stair_idx + 1);
        let from_cell = lower_plan
            .and_then(|p| p.room_at(flight.foot.0, flight.foot.1))
            .and_then(|r| cell_index.get(&(stair_idx, r)).copied())
            .or_else(|| first_cell_on_storey.get(&stair_idx).copied());
        let to_cell = upper_plan
            .and_then(|p| p.room_at(flight.head.0, flight.head.1))
            .and_then(|r| cell_index.get(&(stair_idx + 1, r)).copied())
            .or_else(|| first_cell_on_storey.get(&(stair_idx + 1)).copied());
        if let (Some(from_cell), Some(to_cell)) = (from_cell, to_cell)
            && from_cell != to_cell
        {
            let s_ord = u32::try_from(stairs.len()).unwrap_or(u32::MAX);
            stairs.push(PlannedStair {
                key: part_key(index, 4, s_ord),
                name: format!("stair_{stair_idx}"),
                from_cell,
                to_cell,
                link: VerticalLink {
                    width_q: 4,
                    clear_height_mm: storey_h_mm,
                    through: Permeability {
                        sight: 600,
                        sound: 850,
                        gas: 800,
                        heat: 800,
                    },
                },
            });
        }
    }

    let blueprint = format!("rafdonia_{}_{index}", kind_slug(building.kind));
    let blueprint_hash = plan_fingerprint(
        index,
        building.bounds,
        [cells.len(), walls.len(), portals.len(), stairs.len()],
    );

    Some(RafdoniaStructure {
        origin: Point3D::new(west, north, 0),
        plan: StructurePlan {
            blueprint,
            blueprint_hash,
            cells,
            walls,
            portals,
            walls_on_map: false,
            stairs,
        },
        walls: wall_tiles,
        doors,
    })
}

/// Converts and raises Rafdonia city buildings into `shard` on `facet`.
///
/// Respects the RFC-0065 invariant ("one doorway, one state"): any building whose footprint
/// overlaps an already-placed structure or city `Door` is counted in `skipped` without aborting.
pub fn raise_rafdonia_structures(
    shard: &mut HeadlessShard,
    buildings: &[Building],
    facet: Facet,
    limit: Option<usize>,
) -> RafdoniaMigrationReport {
    let mut report = RafdoniaMigrationReport::default();
    let cap = limit.unwrap_or(buildings.len()).min(buildings.len());
    for (idx, building) in buildings.iter().take(cap).enumerate() {
        report.attempted += 1;
        let Some(converted) = convert_rafdonia_building(idx, building) else {
            report.skipped += 1;
            continue;
        };
        let cmd = GameCommand::Structure(StructureCmd::RaiseStructure {
            facet,
            origin: converted.origin,
            rotation: 0,
            plan: converted.plan,
        });
        match shard.apply_command(cmd) {
            Ok(Some(serial)) => {
                report.raised += 1;
                if let Some(s) = shard.world().structure(serial) {
                    report.total_cells += s.cells.len();
                    report.total_walls += s.walls.len();
                    report.total_portals += s.portals.len();
                    report.total_stairs += s.stairs.len();
                }
            }
            Ok(None) | Err(_) => {
                report.skipped += 1;
            }
        }
    }
    report
}
