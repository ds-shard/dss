//! Buildings of rooms on the shard (RFC-0065 §4): a compiled blueprint becomes the command that
//! raises it, and the rooms whose walls broke find out how far they are still shut off.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use dss_bim_compiler::{
    Blueprint, Enclosure as BuiltEnclosure, Library, PortalKind, PortalState, Transmission,
    snapshot::{self, SnapshotError},
};
use uo_ecsr::{
    BoundarySegment, EcsrError, EcsrWorld, Enclosure, GameCommand, Permeability, PlannedCell,
    PlannedPortal, PlannedStair, PlannedWall, SpaceCell, Structure, StructureCmd, StructurePlan,
    StructurePortal, TILE_Q, VerticalLink, WallPortal, WallPortalKind, WallPortalState,
};
use uo_net::SessionId;
use uo_protocol::{
    BimCell, BimCellAtmosphere, BimEnclosure, BimPortal, BimPortalKind, BimPortalState, BimStair,
    BimStructureMessage, BimWall, ServerPacket,
};
use uo_types::{Capabilities, Facet, Point3D, Serial, TileRect};

use crate::DEFAULT_AOI_RANGE;
use crate::config::StructureSource;
use crate::doors;
use crate::interactions::{AheadAction, AheadActionHandler, UseTarget, UseTargetHandler};
use crate::spatial::SpatialQuery;
use crate::state::ShardState;

/// Sound effects when a BIM-lite door or shutter swings open or shut.
const PORTAL_OPEN_SOUND: u16 = 0x00EA;
const PORTAL_CLOSE_SOUND: u16 = 0x00F1;

/// Compiles a blueprint TOML file (`blueprints/buildings/<id>.toml`) with its default parameters
/// and `seed` into `.dssbim` bytes for [`crate::StructurePlacement`]. The library is the nearest
/// directory above the file that has a `projection.toml`.
///
/// # Errors
/// The file cannot be read, has no library above it, does not parse, or its findings refuse it.
pub fn compile_blueprint(path: &Path, seed: u64) -> Result<Vec<u8>, String> {
    let named = path.display();
    let text = std::fs::read_to_string(path).map_err(|err| format!("{named}: {err}"))?;
    let source = Blueprint::parse(&text).map_err(|err| format!("{named}: {err}"))?;
    let directory = path
        .canonicalize()
        .map_err(|err| format!("{named}: {err}"))?
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("projection.toml").is_file())
        .ok_or_else(|| format!("{named}: no projection.toml above it"))?
        .to_path_buf();
    let library = Library::open(&directory)?;
    let compiled = library.compile(&source, &BTreeMap::new(), seed)?;
    let building = compiled.sound().map_err(|findings| {
        let lines: Vec<_> = findings.iter().map(ToString::to_string).collect();
        format!("{named} is wrong:\n{}", lines.join("\n"))
    })?;
    Ok(snapshot::encode(&building))
}

/// The tiles a compiled `.dssbim` occupies when raised at `origin`, turned `rotation` quarters
/// clockwise.
///
/// # Errors
/// The bytes are not a snapshot, the rotation is not `0..=3`, or the turned plan reaches off the
/// map's unsigned tiles.
pub fn structure_footprint(
    compiled: &[u8],
    origin: Point3D,
    rotation: u8,
) -> Result<TileRect, String> {
    if rotation > 3 {
        return Err(format!("{rotation} is no number of quarter turns"));
    }
    let building = snapshot::decode(compiled).map_err(|err| err.to_string())?;
    let corner = [i32::from(origin.x) * TILE_Q, i32::from(origin.y) * TILE_Q];
    let turn = |[x, y]: [i32; 2]| match rotation {
        0 => [corner[0] + x, corner[1] + y],
        1 => [corner[0] - y, corner[1] + x],
        2 => [corner[0] - x, corner[1] - y],
        _ => [corner[0] + y, corner[1] - x],
    };
    let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
    for cell in &building.cells {
        let a = turn(cell.min_q);
        let b = turn(cell.max_q);
        let min = [a[0].min(b[0]), a[1].min(b[1])];
        let max = [a[0].max(b[0]), a[1].max(b[1])];
        low = [low[0].min(min[0]), low[1].min(min[1])];
        high = [high[0].max(max[0]), high[1].max(max[1])];
    }
    let ([Ok(west), Ok(north)], [Ok(east), Ok(south)]) = (
        low.map(|it| u16::try_from(it.div_euclid(TILE_Q))),
        high.map(|it| u16::try_from((it - 1).div_euclid(TILE_Q))),
    ) else {
        return Err("some of it lies off the map".to_owned());
    };
    Ok(TileRect::new(west, north, east, south))
}

/// The id of the blueprint compiled `.dssbim` bytes came from, when they decode.
#[must_use]
pub fn structure_name(compiled: &[u8]) -> Option<String> {
    snapshot::decode(compiled).ok().map(|it| it.id)
}

/// Deterministic 64-bit part key combining a building meaning hash, part tag, and ordinal.
const fn place_part_key(meaning: u64, tag: u8, ordinal: u32) -> u64 {
    let key = ((tag as u64) << 48) | ((ordinal as u64) << 16) | (meaning & 0xffff);
    if key == 0 { 1 } else { key }
}

/// Deterministic 32-byte fingerprint derived from a place document's id and canonical meaning.
fn place_blueprint_hash(id: &str, meaning: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (chunk_idx, chunk) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let mut h = 0xcbf2_9ce4_8422_2325u64
            ^ meaning
            ^ ((chunk_idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        for b in id.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        *chunk = h.to_le_bytes();
    }
    out
}

/// Converts a `data/places/` building document and material table into a [`StructurePlan`]
/// aligned with the city's tile grid and `STOREY = 20` Z convention (RFC-0067 §3, §4, §7).
///
/// # Errors
/// Returns a message if `place` is not a building, fails validation, or references an unknown
/// material.
pub fn place_to_structure_plan(
    place: &uo_data::places::Place,
    materials: &uo_data::places::Materials,
) -> Result<StructurePlan, String> {
    let projected = place.project_building(materials, 0)?;
    let storey_h_mm = u32::try_from(i32::from(uo_data::rafdonia::STOREY) * 100)
        .unwrap_or(2_000)
        .max(2_000);
    let door_head_mm = u16::try_from(storey_h_mm.min(1_900)).unwrap_or(1_900);
    let window_head_mm = u16::try_from(storey_h_mm.min(1_800)).unwrap_or(1_800);
    let meaning = place.meaning();

    let mut cells = Vec::with_capacity(projected.rooms.len());
    let mut cell_index: BTreeMap<(u8, u32), u16> = BTreeMap::new();
    let mut first_cell_on_storey: BTreeMap<u8, u16> = BTreeMap::new();

    for room in &projected.rooms {
        let [rx0, ry0, rx1, ry1] = room.bounds;
        if rx0 > rx1 || ry0 > ry1 {
            return Err(format!(
                "building `{}` room {} (storey {}) has empty bounds",
                projected.id, room.id, room.storey
            ));
        }
        let min_q = [rx0 * TILE_Q, ry0 * TILE_Q];
        let max_q = [(rx1 + 1) * TILE_Q, (ry1 + 1) * TILE_Q];
        let area_mm2 = i64::from(max_q[0] - min_q[0]) * i64::from(max_q[1] - min_q[1]) * 250 * 250;
        let volume_dm3 = u32::try_from(area_mm2 * i64::from(storey_h_mm) / 1_000_000)
            .unwrap_or(u32::MAX)
            .max(1);
        let idx = u16::try_from(cells.len()).map_err(|_| "too many rooms".to_owned())?;
        cell_index.insert((room.storey, room.id), idx);
        first_cell_on_storey.entry(room.storey).or_insert(idx);
        cells.push(PlannedCell {
            key: place_part_key(meaning, 1, u32::from(idx)),
            name: format!("s{}_r{}", room.storey, room.id),
            cell: SpaceCell {
                level: i16::from(room.storey),
                min_q,
                max_q,
                floor_z_mm: i32::from(room.storey) * i32::from(uo_data::rafdonia::STOREY) * 100,
                clear_height_mm: storey_h_mm,
                volume_dm3,
                enclosure: if room.open_air {
                    Enclosure::SemiOpen
                } else {
                    Enclosure::Indoor
                },
                playable: true,
                cutaway_group: u16::from(room.storey) + 1,
            },
        });
    }

    let mut walls = Vec::with_capacity(projected.walls.len());
    let mut portals = Vec::new();
    for w in &projected.walls {
        let Some(mat) = materials.wall(&w.material) else {
            return Err(format!("unknown wall material `{}`", w.material));
        };
        let mut sides = Vec::with_capacity(2);
        for rid in w.rooms {
            if rid == 0 {
                continue;
            }
            if let Some(&idx) = cell_index.get(&(w.storey, rid))
                && !sides.contains(&idx)
            {
                sides.push(idx);
            }
        }
        if sides.is_empty() {
            continue;
        }
        let [x, y] = w.at;
        let (p0_q, p1_q) = if w.south_facing {
            (
                [x * TILE_Q, (y + 1) * TILE_Q],
                [(x + 1) * TILE_Q, (y + 1) * TILE_Q],
            )
        } else {
            (
                [(x + 1) * TILE_Q, y * TILE_Q],
                [(x + 1) * TILE_Q, (y + 1) * TILE_Q],
            )
        };
        let wall_idx = u16::try_from(walls.len()).map_err(|_| "too many walls".to_owned())?;
        walls.push(PlannedWall {
            key: place_part_key(meaning, 2, u32::from(wall_idx)),
            wall: BoundarySegment {
                level: i16::from(w.storey),
                p0_q,
                p1_q,
                thickness_mm: 250,
                height_mm: storey_h_mm,
                assembly: if w.exterior { 1 } else { 2 },
                hp: mat.max_integrity,
                max_hp: mat.max_integrity,
                load_bearing: mat.load_bearing,
                flammability: mat.flammability,
                through: Permeability {
                    sight: 0,
                    sound: 1_000u16.saturating_sub(mat.sound_attenuation_permille),
                    gas: 0,
                    heat: 1_000u16.saturating_sub(mat.thermal_resistance),
                },
            },
            cells: sides,
        });
        if let Some(opening) = w.opening {
            let portal_spec = match opening {
                uo_data::places::WallOpeningKind::Door => Some((
                    WallPortalKind::Door,
                    WallPortalState::Closed,
                    0u16,
                    door_head_mm,
                    Permeability {
                        sight: 0,
                        sound: if w.exterior { 50 } else { 200 },
                        gas: if w.exterior { 20 } else { 50 },
                        heat: if w.exterior { 714 } else { 833 },
                    },
                )),
                uo_data::places::WallOpeningKind::LockedDoor => Some((
                    WallPortalKind::Door,
                    WallPortalState::Locked,
                    0u16,
                    door_head_mm,
                    Permeability {
                        sight: 0,
                        sound: if w.exterior { 50 } else { 200 },
                        gas: if w.exterior { 20 } else { 50 },
                        heat: if w.exterior { 714 } else { 833 },
                    },
                )),
                uo_data::places::WallOpeningKind::Barricade => Some((
                    WallPortalKind::Door,
                    WallPortalState::Barricaded,
                    0u16,
                    door_head_mm,
                    Permeability {
                        sight: 100,
                        sound: 300,
                        gas: 200,
                        heat: 800,
                    },
                )),
                uo_data::places::WallOpeningKind::Archway => Some((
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
                )),
                uo_data::places::WallOpeningKind::Window => Some((
                    WallPortalKind::Window,
                    WallPortalState::Open,
                    900u16,
                    window_head_mm,
                    Permeability {
                        sight: 1_000,
                        sound: 800,
                        gas: 800,
                        heat: 909,
                    },
                )),
                // A sign hangs on a solid wall and opens no portal.
                uo_data::places::WallOpeningKind::Sign => None,
            };
            if let Some((kind, state, sill_mm, head_mm, leaf)) = portal_spec {
                let p_ord =
                    u32::try_from(portals.len()).map_err(|_| "too many portals".to_owned())?;
                portals.push(PlannedPortal {
                    key: place_part_key(meaning, 3, p_ord),
                    name: format!("s{}_p{p_ord}", w.storey),
                    wall: wall_idx,
                    portal: WallPortal {
                        kind,
                        state,
                        offset_q: 0,
                        width_q: u16::try_from(TILE_Q).unwrap_or(4),
                        sill_mm,
                        head_mm,
                        leaf,
                    },
                });
            }
        }
    }

    let mut stairs = Vec::with_capacity(projected.stairs.len());
    for (s_idx, stair) in projected.stairs.iter().enumerate() {
        let lower_room = projected
            .rooms
            .iter()
            .find(|r| r.storey == stair.from_storey && r.tiles.contains(&stair.foot))
            .map(|r| r.id);
        let head = [stair.foot[0] + stair.dx * 5, stair.foot[1] + stair.dy * 5];
        let upper_storey = stair.from_storey.saturating_add(1);
        let upper_room = projected
            .rooms
            .iter()
            .find(|r| r.storey == upper_storey && r.tiles.contains(&head))
            .map(|r| r.id);
        let from_cell = lower_room
            .and_then(|rid| cell_index.get(&(stair.from_storey, rid)).copied())
            .or_else(|| first_cell_on_storey.get(&stair.from_storey).copied());
        let to_cell = upper_room
            .and_then(|rid| cell_index.get(&(upper_storey, rid)).copied())
            .or_else(|| first_cell_on_storey.get(&upper_storey).copied());
        if let (Some(from_cell), Some(to_cell)) = (from_cell, to_cell)
            && from_cell != to_cell
        {
            let s_ord = u32::try_from(s_idx).map_err(|_| "too many stairs".to_owned())?;
            stairs.push(PlannedStair {
                key: place_part_key(meaning, 4, s_ord),
                name: format!("stair_{s_idx}"),
                from_cell,
                to_cell,
                link: VerticalLink {
                    width_q: u16::try_from(TILE_Q).unwrap_or(4),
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

    Ok(StructurePlan {
        blueprint: projected.id.clone(),
        blueprint_hash: place_blueprint_hash(&projected.id, meaning),
        cells,
        walls,
        portals,
        walls_on_map: false,
        stairs,
    })
}

/// Compiles an embedded `data/places/` building document by id into a [`StructurePlan`].
///
/// # Errors
/// Returns a message if the id is unknown, is not a building, or fails validation.
pub fn compile_place(id: &str) -> Result<StructurePlan, String> {
    let materials = uo_data::places::Materials::embedded().map_err(|err| err.to_string())?;
    let places = uo_data::places::Places::embedded().map_err(|err| err.to_string())?;
    let place = places
        .get(id)
        .ok_or_else(|| format!("unknown place document `{id}`"))?;
    place_to_structure_plan(place, &materials)
}

/// Reads and compiles a `data/places/` building TOML file from disk into a [`StructurePlan`].
///
/// # Errors
/// Returns a message if the file cannot be read, fails to parse or validate, or is not a building.
pub fn compile_place_file(path: &Path) -> Result<StructurePlan, String> {
    let named = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|err| format!("{named}: {err}"))?;
    let place = uo_data::places::Place::read(&named, &text).map_err(|err| err.to_string())?;
    let materials = uo_data::places::Materials::embedded().map_err(|err| err.to_string())?;
    place_to_structure_plan(&place, &materials)
}

/// The tiles a [`StructurePlan`] occupies when raised at `origin`, turned `rotation` quarters
/// clockwise.
///
/// # Errors
/// Returns a message if `rotation > 3`, the plan has no cells, or it reaches off the map.
pub fn plan_footprint(
    plan: &StructurePlan,
    origin: Point3D,
    rotation: u8,
) -> Result<TileRect, String> {
    if rotation > 3 {
        return Err(format!("{rotation} is no number of quarter turns"));
    }
    if plan.cells.is_empty() {
        return Err("building has no rooms".to_owned());
    }
    let corner = [i32::from(origin.x) * TILE_Q, i32::from(origin.y) * TILE_Q];
    let turn = |[x, y]: [i32; 2]| match rotation {
        0 => [corner[0] + x, corner[1] + y],
        1 => [corner[0] - y, corner[1] + x],
        2 => [corner[0] - x, corner[1] - y],
        _ => [corner[0] + y, corner[1] - x],
    };
    let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
    for cell in &plan.cells {
        let a = turn(cell.cell.min_q);
        let b = turn(cell.cell.max_q);
        let min = [a[0].min(b[0]), a[1].min(b[1])];
        let max = [a[0].max(b[0]), a[1].max(b[1])];
        low = [low[0].min(min[0]), low[1].min(min[1])];
        high = [high[0].max(max[0]), high[1].max(max[1])];
    }
    let ([Ok(west), Ok(north)], [Ok(east), Ok(south)]) = (
        low.map(|it| u16::try_from(it.div_euclid(TILE_Q))),
        high.map(|it| u16::try_from((it - 1).div_euclid(TILE_Q))),
    ) else {
        return Err("some of it lies off the map".to_owned());
    };
    Ok(TileRect::new(west, north, east, south))
}

/// AOI radius (in tiles from building footprint) at which a building enters a client's stream.
pub(crate) const BIM_AOI_ENTER_TILES: u16 = 36;
/// Hysteresis radius (in tiles) beyond which a streamed building is evicted (`StructureRemoved`).
pub(crate) const BIM_AOI_LEAVE_TILES: u16 = BIM_AOI_ENTER_TILES + 8;

/// Returns `true` when `pos` lies within `radius` tiles (Chebyshev) of `footprint`.
#[must_use]
pub(crate) const fn footprint_within_tiles(footprint: TileRect, pos: Point3D, radius: u16) -> bool {
    let west = footprint.min_x.saturating_sub(radius);
    let north = footprint.min_y.saturating_sub(radius);
    let east = footprint.max_x.saturating_add(radius);
    let south = footprint.max_y.saturating_add(radius);
    pos.x >= west && pos.x <= east && pos.y >= north && pos.y <= south
}

const fn wire_enclosure(enclosure: Enclosure) -> BimEnclosure {
    match enclosure {
        Enclosure::Indoor => BimEnclosure::Indoor,
        Enclosure::SemiOpen => BimEnclosure::SemiOpen,
        Enclosure::Outdoor => BimEnclosure::Outdoor,
    }
}

const fn wire_portal_kind(kind: WallPortalKind) -> BimPortalKind {
    match kind {
        WallPortalKind::Door => BimPortalKind::Door,
        WallPortalKind::Window => BimPortalKind::Window,
        WallPortalKind::Archway => BimPortalKind::Archway,
        WallPortalKind::Breach => BimPortalKind::Breach,
    }
}

const fn wire_portal_state(state: WallPortalState) -> BimPortalState {
    match state {
        WallPortalState::Open => BimPortalState::Open,
        WallPortalState::Closed => BimPortalState::Closed,
        WallPortalState::Locked => BimPortalState::Locked,
        WallPortalState::Barricaded => BimPortalState::Barricaded,
        WallPortalState::Destroyed => BimPortalState::Destroyed,
    }
}

fn wire_portal(portal: &StructurePortal) -> BimPortal {
    BimPortal {
        serial: portal.serial,
        wall: portal.wall,
        offset_q: portal.portal.offset_q,
        width_q: portal.portal.width_q,
        sill_mm: portal.portal.sill_mm,
        head_mm: portal.portal.head_mm,
        kind: wire_portal_kind(portal.portal.kind),
        state: wire_portal_state(portal.portal.state),
    }
}

/// Converts a live [`Structure`] into its `0xBF 0x4E5B` [`BimStructureMessage::Snapshot`].
#[must_use]
pub(crate) fn structure_snapshot_message(structure: &Structure) -> BimStructureMessage {
    BimStructureMessage::Snapshot {
        serial: structure.serial,
        facet: structure.facet.id(),
        origin_x: structure.root.origin.x,
        origin_y: structure.root.origin.y,
        origin_z: structure.root.origin.z,
        rotation: structure.root.rotation,
        cells: structure
            .cells
            .iter()
            .map(|it| BimCell {
                serial: it.serial,
                level: it.cell.level,
                min_q: it.cell.min_q,
                max_q: it.cell.max_q,
                floor_z_mm: it.cell.floor_z_mm,
                enclosure: wire_enclosure(it.cell.enclosure),
                playable: it.cell.playable,
                cutaway_group: it.cell.cutaway_group,
            })
            .collect(),
        walls: structure
            .walls
            .iter()
            .map(|it| BimWall {
                serial: it.serial,
                level: it.wall.level,
                p0_q: it.wall.p0_q,
                p1_q: it.wall.p1_q,
                thickness_mm: it.wall.thickness_mm,
                height_mm: it.wall.height_mm,
                assembly: it.wall.assembly,
                hp: it.wall.hp,
                max_hp: it.wall.max_hp,
            })
            .collect(),
        portals: structure.portals.iter().map(wire_portal).collect(),
    }
}

/// Converts a multi-storey [`Structure`]'s vertical stair links into a `0xBF 0x4E5B`
/// [`BimStructureMessage::StairsSync`], returning `None` when the building has no stairs.
#[must_use]
pub(crate) fn structure_stairs_message(structure: &Structure) -> Option<BimStructureMessage> {
    let stairs: Vec<BimStair> = structure
        .stairs
        .iter()
        .filter_map(|it| {
            let from_cell = *it.cells.first()?;
            let to_cell = *it.cells.get(1)?;
            Some(BimStair {
                serial: it.serial,
                from_cell,
                to_cell,
                width_q: it.link.width_q,
                clear_height_mm: it.link.clear_height_mm,
            })
        })
        .collect();
    if stairs.is_empty() {
        None
    } else {
        Some(BimStructureMessage::StairsSync {
            structure: structure.serial,
            stairs,
        })
    }
}

/// Converts any non-ambient room smoke/heat on [`Structure`] into a `0xBF 0x4E5B`
/// [`BimStructureMessage::CellAtmosphere`], returning `None` when all rooms are quiet.
#[must_use]
pub(crate) fn structure_atmosphere_message(structure: &Structure) -> Option<BimStructureMessage> {
    let cells: Vec<BimCellAtmosphere> = structure
        .cells
        .iter()
        .filter(|it| !it.atmosphere.is_ambient())
        .map(|it| BimCellAtmosphere {
            cell: it.serial,
            smoke: it.atmosphere.smoke,
            heat_milli_c: it.atmosphere.heat_milli_c,
        })
        .collect();
    if cells.is_empty() {
        None
    } else {
        Some(BimStructureMessage::CellAtmosphere {
            structure: structure.serial,
            cells,
        })
    }
}

/// The command that raises the building in the `.dssbim` bytes `compiled` on `facet`, its origin
/// at the north-west corner of the tile `origin` and turned `rotation` quarters clockwise. The
/// op-log carries the whole plan, so a replay needs neither the bytes nor the blueprint.
///
/// # Errors
/// The bytes are no `.dssbim` of this version, or not as they were compiled.
pub fn raise_building(
    compiled: &[u8],
    facet: Facet,
    origin: Point3D,
    rotation: u8,
) -> Result<GameCommand, SnapshotError> {
    let building = snapshot::decode(compiled)?;
    let cells = building.cells.into_iter().map(|it| PlannedCell {
        key: it.key,
        name: it.id,
        cell: SpaceCell {
            level: it.level,
            min_q: it.min_q,
            max_q: it.max_q,
            floor_z_mm: it.floor_z_mm,
            clear_height_mm: it.clear_height_mm,
            volume_dm3: it.volume_dm3,
            enclosure: match it.enclosure {
                BuiltEnclosure::Indoor => Enclosure::Indoor,
                BuiltEnclosure::SemiOpen => Enclosure::SemiOpen,
                BuiltEnclosure::Outdoor => Enclosure::Outdoor,
            },
            playable: it.playable,
            cutaway_group: it.cutaway_group,
        },
    });
    let walls = building.walls.into_iter().map(|it| PlannedWall {
        key: it.key,
        wall: BoundarySegment {
            level: it.level,
            p0_q: it.p0_q,
            p1_q: it.p1_q,
            thickness_mm: it.thickness_mm,
            height_mm: it.height_mm,
            assembly: it.assembly,
            hp: it.max_hp,
            max_hp: it.max_hp,
            load_bearing: it.load_bearing,
            flammability: it.flammability,
            through: permeability(it.through),
        },
        cells: it.sides.into_iter().flatten().collect(),
    });
    let portals = building.portals.into_iter().map(|it| PlannedPortal {
        key: it.key,
        name: it.id,
        wall: it.wall,
        portal: WallPortal {
            offset_q: it.offset_q,
            width_q: it.width_q,
            sill_mm: it.sill_mm,
            head_mm: it.head_mm,
            kind: match it.kind {
                PortalKind::Door => WallPortalKind::Door,
                PortalKind::Window => WallPortalKind::Window,
                PortalKind::Archway => WallPortalKind::Archway,
            },
            state: match it.state {
                PortalState::Open => WallPortalState::Open,
                PortalState::Closed => WallPortalState::Closed,
                PortalState::Locked => WallPortalState::Locked,
                PortalState::Barricaded => WallPortalState::Barricaded,
            },
            leaf: permeability(it.leaf),
        },
    });
    let stairs = building.stairs.into_iter().map(|it| PlannedStair {
        key: it.key,
        name: it.id,
        from_cell: it.from_cell,
        to_cell: it.to_cell,
        link: VerticalLink {
            width_q: it.width_q,
            clear_height_mm: it.clear_height_mm,
            through: permeability(it.through),
        },
    });
    let plan = StructurePlan {
        blueprint: building.id,
        blueprint_hash: snapshot::hash(compiled)?,
        cells: cells.collect(),
        walls: walls.collect(),
        portals: portals.collect(),
        walls_on_map: false,
        stairs: stairs.collect(),
    };
    Ok(GameCommand::Structure(StructureCmd::RaiseStructure {
        facet,
        origin,
        rotation,
        plan,
    }))
}

const fn permeability(it: Transmission) -> Permeability {
    Permeability {
        sight: it.sight,
        sound: it.sound,
        gas: it.gas,
        heat: it.heat,
    }
}

/// Applies `change` to the buildings of `world`, live or on replay. Returns the building it raised
/// or the breach it made, if any.
pub(crate) fn execute(
    world: &mut EcsrWorld,
    change: &StructureCmd,
) -> Result<Option<Serial>, EcsrError> {
    match change {
        StructureCmd::RaiseStructure {
            facet,
            origin,
            rotation,
            plan,
        } => world
            .raise_structure(*facet, *origin, *rotation, plan)
            .map(Some),
        StructureCmd::SetWallPortal { portal, state } => {
            world.set_wall_portal(*portal, *state).map(|()| None)
        }
        StructureCmd::StrikeWall { wall, damage } => world.strike_wall(*wall, *damage),
        StructureCmd::SettleAir => world.settle_air().map(|()| None),
        StructureCmd::RepairWall { wall, amount } => {
            world.repair_wall(*wall, *amount).map(|()| None)
        }
        StructureCmd::DemolishStructure { structure } => {
            world.demolish_structure(*structure).map(|()| None)
        }
        StructureCmd::InjectCellAtmosphere {
            cell,
            smoke_delta,
            heat_delta_milli_c,
        } => world
            .inject_cell_atmosphere(*cell, *smoke_delta, *heat_delta_milli_c)
            .map(|()| None),
        StructureCmd::StepStructureAtmosphere => world.step_structure_atmosphere().map(|()| None),
        StructureCmd::ApplyAtmosphereHazard { mobile, damage } => world
            .apply_atmosphere_hazard_damage(*mobile, *damage)
            .map(|_| None),
    }
}

/// A door or window in a wall of rooms, by its own serial.
pub(crate) struct UseWallPortal;

impl UseTargetHandler for UseWallPortal {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        shard
            .use_wall_portal_by_serial(it.session, it.own, it.target)
            .await
    }
}

/// The door or window in the wall between a mobile and the tile ahead. A player swings it either
/// way; a mobile on its way only opens a shut door.
pub(crate) struct SwingWallPortalAhead;

impl AheadActionHandler for SwingWallPortalAhead {
    async fn act_ahead(shard: &mut ShardState, it: AheadAction) -> bool {
        let Some(session) = it.session else {
            let Some(portal) = doors::before_wall_portal(&shard.world, it.actor, it.way) else {
                return false;
            };
            shard
                .toggle_wall_portal(None, it.actor, portal, WallPortalState::Closed)
                .await;
            return true;
        };
        let Ok(me) = shard.world.mobile_snapshot(it.actor) else {
            return false;
        };
        let (width, height) = me.facet.dimensions();
        let ahead = me.pos.stepped(it.way, width, height);
        let portal = shard.spatial().portal_between(me.facet, me.pos, ahead);
        let Some(portal) = portal.filter(|portal| portal.has_leaf) else {
            return false;
        };
        if shard.refuse_the_fallen(session).await {
            return false;
        }
        shard
            .toggle_wall_portal(Some(session), it.actor, portal.serial, portal.state)
            .await;
        true
    }
}

/// The stair a player stands on, with nothing to open ahead. A mobile on its way takes none.
pub(crate) struct TakeStairAhead;

impl AheadActionHandler for TakeStairAhead {
    async fn act_ahead(shard: &mut ShardState, it: AheadAction) -> bool {
        match it.session {
            Some(session) => shard.use_stair_ahead(session).await,
            None => false,
        }
    }
}

/// Midpoint world tile `(wx, wy)` of a placed [`BoundarySegment`].
pub(crate) fn wall_midpoint_tile(seg: &BoundarySegment) -> Option<(u16, u16)> {
    let mx_q = (i64::from(seg.p0_q[0]) + i64::from(seg.p1_q[0])) / 2;
    let my_q = (i64::from(seg.p0_q[1]) + i64::from(seg.p1_q[1])) / 2;
    let wx = u16::try_from(mx_q.div_euclid(i64::from(TILE_Q))).ok()?;
    let wy = u16::try_from(my_q.div_euclid(i64::from(TILE_Q))).ok()?;
    Some((wx, wy))
}

impl ShardState {
    /// Raises every compiled building in [`crate::ShardConfig::structures`] — and, when
    /// [`crate::ShardConfig::rafdonia_bim_structures`] is enabled with a loaded Rafdonia terrain,
    /// every Rafdonia city building on [`Facet::Felucca`] — that is not already standing at the
    /// same facet, origin, rotation and blueprint hash. Safe to call on restart after op-log
    /// recovery.
    pub(crate) fn raise_configured_structures(&mut self) {
        self.structures_booted = true;
        if !self.config.structures.is_empty() {
            let placements = self.config.structures.clone();
            let existing = self.world.structures();
            for placement in placements {
                let (name, hash, command) = match placement.source {
                    StructureSource::Compiled(compiled) => {
                        let name = match snapshot::decode(&compiled) {
                            Ok(building) => building.id,
                            Err(err) => {
                                tracing::warn!(
                                    %err,
                                    facet = ?placement.facet,
                                    x = placement.origin.x,
                                    y = placement.origin.y,
                                    z = placement.origin.z,
                                    rotation = placement.rotation,
                                    "skipping invalid configured .dssbim structure"
                                );
                                continue;
                            }
                        };
                        let hash = match snapshot::hash(&compiled) {
                            Ok(hash) => hash,
                            Err(err) => {
                                tracing::warn!(%err, %name, "skipping invalid configured .dssbim structure");
                                continue;
                            }
                        };
                        let command = match raise_building(
                            &compiled,
                            placement.facet,
                            placement.origin,
                            placement.rotation,
                        ) {
                            Ok(cmd) => cmd,
                            Err(err) => {
                                tracing::warn!(%err, blueprint = %name, "failed to decode configured structure at boot");
                                continue;
                            }
                        };
                        (name, hash, command)
                    }
                    StructureSource::Plan(plan) => {
                        let name = plan.blueprint.clone();
                        let hash = plan.blueprint_hash;
                        let command = GameCommand::Structure(StructureCmd::RaiseStructure {
                            facet: placement.facet,
                            origin: placement.origin,
                            rotation: placement.rotation,
                            plan,
                        });
                        (name, hash, command)
                    }
                };
                let already_standing = existing.iter().any(|s| {
                    s.facet == placement.facet
                        && s.root.origin == placement.origin
                        && s.root.rotation == placement.rotation
                        && s.root.blueprint_hash == hash
                });
                if already_standing {
                    continue;
                }
                if let GameCommand::Structure(StructureCmd::RaiseStructure {
                    facet,
                    origin,
                    rotation,
                    plan,
                }) = &command
                    && let Err(why) = self.world.check_structure(*facet, *origin, *rotation, plan)
                {
                    tracing::warn!(
                        blueprint = %name,
                        facet = ?placement.facet,
                        x = placement.origin.x,
                        y = placement.origin.y,
                        z = placement.origin.z,
                        rotation = placement.rotation,
                        %why,
                        "configured building does not fit here and was not raised"
                    );
                    continue;
                }
                if let Err(why) = self.apply_command(command) {
                    tracing::warn!(
                        blueprint = %name,
                        facet = ?placement.facet,
                        x = placement.origin.x,
                        y = placement.origin.y,
                        z = placement.origin.z,
                        rotation = placement.rotation,
                        ?why,
                        "failed to raise configured structure at boot"
                    );
                }
            }
        }

        if self.config.rafdonia_bim_structures
            && let Some(terrain) = self.config.rafdonia.clone()
        {
            let existing = self.world.structures();
            let mut raised: usize = 0;
            let mut skipped: usize = 0;
            for (idx, building) in terrain.buildings().iter().enumerate() {
                let Some(converted) =
                    crate::rafdonia_structures::convert_rafdonia_building(idx, building)
                else {
                    skipped += 1;
                    continue;
                };
                let already_standing = existing.iter().any(|s| {
                    s.facet == Facet::Felucca
                        && s.root.origin == converted.origin
                        && s.root.rotation == 0
                        && s.root.blueprint_hash == converted.plan.blueprint_hash
                });
                if already_standing {
                    continue;
                }
                let cmd = GameCommand::Structure(StructureCmd::RaiseStructure {
                    facet: Facet::Felucca,
                    origin: converted.origin,
                    rotation: 0,
                    plan: converted.plan,
                });
                match self.apply_command(cmd) {
                    Ok(Some(_)) => raised += 1,
                    Ok(None) | Err(_) => skipped += 1,
                }
            }
            if raised > 0 {
                tracing::info!(
                    raised,
                    skipped,
                    "raised Rafdonia city buildings as BIM-lite structures at boot"
                );
            }
        }
    }

    /// Opens or closes a BIM-lite [`WallPortal`] with a leaf (`Door` or `Window`) via a logged
    /// `SetWallPortal`, playing the swing sound to nearby sessions.
    async fn toggle_wall_portal(
        &mut self,
        session: Option<SessionId>,
        actor: Serial,
        portal: Serial,
        state: WallPortalState,
    ) -> bool {
        let next = match state {
            WallPortalState::Closed => WallPortalState::Open,
            WallPortalState::Open => WallPortalState::Closed,
            WallPortalState::Locked => {
                if let Some(session) = session {
                    self.tell(session, "That door is locked.").await;
                }
                return false;
            }
            WallPortalState::Barricaded => {
                if let Some(session) = session {
                    self.tell(session, "That way is barricaded.").await;
                }
                return false;
            }
            WallPortalState::Destroyed => return false,
        };
        if self
            .apply_command(GameCommand::Structure(StructureCmd::SetWallPortal {
                portal,
                state: next,
            }))
            .is_err()
        {
            return false;
        }
        if let Some(structure_serial) = self.world.structure_serial_of_part(portal) {
            self.broadcast_bim_for_structure(
                structure_serial,
                BimStructureMessage::PortalState {
                    structure: structure_serial,
                    portal,
                    state: wire_portal_state(next),
                },
            )
            .await;
        }
        let sound = if next == WallPortalState::Open {
            PORTAL_OPEN_SOUND
        } else {
            PORTAL_CLOSE_SOUND
        };
        if let Ok(me) = self.world.mobile_snapshot(actor) {
            for mobile in self
                .world
                .mobiles_in_range(me.facet, me.pos, DEFAULT_AOI_RANGE)
            {
                if let Some(&near_session) = self.serial_to_session.get(&mobile) {
                    self.send_packet(near_session, ServerPacket::PlaySound { sound, pos: me.pos })
                        .await;
                }
            }
            self.look_again(me.facet, me.pos).await;
        }
        true
    }

    /// Handles a `0x06` double-click targeting a BIM-lite [`WallPortal`] serial directly.
    /// Returns `true` when `portal_serial` belongs to a BIM-lite portal (even if out of reach).
    async fn use_wall_portal_by_serial(
        &mut self,
        session: SessionId,
        own: Serial,
        portal_serial: Serial,
    ) -> bool {
        let Some(structure_serial) = self.world.structure_serial_of_part(portal_serial) else {
            return false;
        };
        let Some(structure) = self.world.structure(structure_serial) else {
            return false;
        };
        let Some(portal) = structure.portals.iter().find(|p| p.serial == portal_serial) else {
            return false;
        };
        if !portal.portal.kind.has_leaf() {
            return false;
        }
        if self.refuse_the_fallen(session).await {
            return true;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return true;
        };
        if me.facet != structure.facet
            || !footprint_within_tiles(structure.root.footprint, me.pos, 2)
        {
            self.tell(session, "You are too far away to do that.").await;
            return true;
        }
        let state = portal.portal.state;
        self.toggle_wall_portal(Some(session), own, portal_serial, state)
            .await;
        true
    }

    /// Moves `mobile` up or down a BIM-lite [`VerticalLink`] stair from its current room via a
    /// logged `GameCommand::Teleport`. Returns `true` when the mobile transitioned storeys.
    pub(crate) fn step_stair_for_mobile(&mut self, mobile: Serial) -> bool {
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return false;
        };
        let Some(target_pos) = self.spatial().vertical_transition_at(me.facet, me.pos) else {
            return false;
        };
        self.apply_command(GameCommand::Teleport {
            mobile,
            facet: me.facet,
            to: target_pos,
        })
        .is_ok()
    }

    /// Climbs or descends a BIM-lite stairwell at `session`'s player position.
    pub(crate) async fn use_stair_ahead(&mut self, session: SessionId) -> bool {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return false;
        };
        if self.refuse_the_fallen(session).await {
            return false;
        }
        if self.step_stair_for_mobile(own) {
            if let Ok(me) = self.world.mobile_snapshot(own) {
                self.send_packet(
                    session,
                    ServerPacket::PlaySound {
                        sound: PORTAL_OPEN_SOUND,
                        pos: me.pos,
                    },
                )
                .await;
            }
            true
        } else {
            false
        }
    }

    /// Deals `damage` to the BIM-lite wall directly ahead of `session`'s character. Returns `true`
    /// when a wall was struck.
    ///
    /// Not yet reachable from a client packet: buildings do not appear to clients (RFC-0065 §8),
    /// so only tests drive it until the first structure is on the map.
    #[cfg(test)]
    pub(crate) async fn strike_wall_ahead(&mut self, session: SessionId, damage: u32) -> bool {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return false;
        };
        if self.refuse_the_fallen(session).await {
            return false;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return false;
        };
        let (width, height) = me.facet.dimensions();
        let ahead = me.pos.stepped(me.direction, width, height);
        let Some(wall) = self.world.structure_wall_between(me.facet, me.pos, ahead) else {
            return false;
        };
        let outcome = self.apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
            wall: wall.serial,
            damage,
        }));
        match outcome {
            Ok(breach_serial) => {
                if let Some(structure) = self
                    .world
                    .structure_serial_of_part(wall.serial)
                    .and_then(|s| self.world.structure(s))
                {
                    let wall_hp = structure
                        .walls
                        .iter()
                        .find(|w| w.serial == wall.serial)
                        .map_or(0, |w| w.wall.hp);
                    let breach = breach_serial.and_then(|bs| {
                        structure
                            .portals
                            .iter()
                            .find(|p| p.serial == bs)
                            .map(wire_portal)
                    });
                    self.broadcast_bim_for_structure(
                        structure.serial,
                        BimStructureMessage::WallBreach {
                            structure: structure.serial,
                            wall: wall.serial,
                            wall_hp,
                            breach,
                        },
                    )
                    .await;
                }
                if breach_serial.is_some() {
                    self.tell(session, "The wall gives way!").await;
                } else {
                    self.tell(session, "You strike the wall.").await;
                }
                true
            }
            Err(_) => false,
        }
    }

    /// Repairs `amount` hit points of the BIM-lite wall directly ahead of `session`'s character.
    /// Returns `true` when the wall took repairs.
    ///
    /// Not yet reachable from a client packet: buildings do not appear to clients (RFC-0065 §8),
    /// so only tests drive it until the first structure is on the map.
    #[cfg(test)]
    pub(crate) async fn repair_wall_ahead(&mut self, session: SessionId, amount: u32) -> bool {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return false;
        };
        if self.refuse_the_fallen(session).await {
            return false;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return false;
        };
        let (width, height) = me.facet.dimensions();
        let ahead = me.pos.stepped(me.direction, width, height);
        let Some(wall) = self.world.structure_wall_between(me.facet, me.pos, ahead) else {
            return false;
        };
        let structure_serial = self.world.structure_serial_of_part(wall.serial);
        let breaches_before: BTreeSet<Serial> = structure_serial
            .and_then(|s| self.world.structure(s))
            .map(|s| {
                s.portals
                    .iter()
                    .filter(|p| p.wall == wall.serial && p.portal.kind == WallPortalKind::Breach)
                    .map(|p| p.serial)
                    .collect()
            })
            .unwrap_or_default();
        if self
            .apply_command(GameCommand::Structure(StructureCmd::RepairWall {
                wall: wall.serial,
                amount,
            }))
            .is_ok()
        {
            if let Some(structure) = structure_serial.and_then(|s| self.world.structure(s)) {
                let wall_hp = structure
                    .walls
                    .iter()
                    .find(|w| w.serial == wall.serial)
                    .map_or(0, |w| w.wall.hp);
                let breaches_after: BTreeSet<Serial> = structure
                    .portals
                    .iter()
                    .filter(|p| p.wall == wall.serial && p.portal.kind == WallPortalKind::Breach)
                    .map(|p| p.serial)
                    .collect();
                let removed_breaches: Vec<Serial> = breaches_before
                    .difference(&breaches_after)
                    .copied()
                    .collect();
                self.broadcast_bim_for_structure(
                    structure.serial,
                    BimStructureMessage::WallRepaired {
                        structure: structure.serial,
                        wall: wall.serial,
                        wall_hp,
                        removed_breaches,
                    },
                )
                .await;
            }
            self.tell(session, "You repair the wall.").await;
            true
        } else {
            false
        }
    }

    /// Synchronizes `session`'s streamed BIM-lite buildings against its current facet and AOI
    /// (`BIM_AOI_ENTER_TILES` enter / `BIM_AOI_LEAVE_TILES` leave hysteresis). Sends `Snapshot` +
    /// `StairsSync` + active `CellAtmosphere` on enter, and `StructureRemoved` on leave.
    pub(crate) async fn sync_session_bim_aoi(&mut self, session: SessionId) {
        let Some(known) = self.sessions.get(&session).and_then(|s| {
            s.capabilities
                .contains(Capabilities::BIM_STRUCTURES)
                .then(|| s.known_bim_structures.clone())
        }) else {
            return;
        };
        let Some(me) = self
            .session_to_serial
            .get(&session)
            .and_then(|&serial| self.world.mobile_snapshot(serial).ok())
        else {
            return;
        };

        let leave_rect = TileRect::new(
            me.pos.x.saturating_sub(BIM_AOI_LEAVE_TILES),
            me.pos.y.saturating_sub(BIM_AOI_LEAVE_TILES),
            me.pos.x.saturating_add(BIM_AOI_LEAVE_TILES),
            me.pos.y.saturating_add(BIM_AOI_LEAVE_TILES),
        );
        let mut next_known = BTreeSet::new();
        let mut packets: Vec<ServerPacket> = Vec::new();
        for (serial, footprint) in self
            .world
            .structure_footprints_in_rect(me.facet, leave_rect)
        {
            let was_known = known.contains(&serial);
            let radius = if was_known {
                BIM_AOI_LEAVE_TILES
            } else {
                BIM_AOI_ENTER_TILES
            };
            // A client draws a house of the city from the map.
            if !footprint_within_tiles(footprint, me.pos, radius) || self.world.walls_on_map(serial)
            {
                continue;
            }
            next_known.insert(serial);
            if !was_known && let Some(structure) = self.world.structure(serial) {
                packets.push(ServerPacket::BimStructures(structure_snapshot_message(
                    &structure,
                )));
                if let Some(stairs) = structure_stairs_message(&structure) {
                    packets.push(ServerPacket::BimStructures(stairs));
                }
                if let Some(atmo) = structure_atmosphere_message(&structure) {
                    packets.push(ServerPacket::BimStructures(atmo));
                }
            }
        }
        for &removed in known.difference(&next_known) {
            packets.push(ServerPacket::BimStructures(
                BimStructureMessage::StructureRemoved { serial: removed },
            ));
        }
        if let Some(state) = self.sessions.get_mut(&session) {
            state.known_bim_structures = next_known;
        }
        for packet in packets {
            self.send_packet(session, packet).await;
        }
    }

    /// Initial BIM-lite sync when a session negotiates `Capabilities::BIM_STRUCTURES`.
    pub(crate) async fn send_structures_for_session(&mut self, session: SessionId) {
        self.sync_session_bim_aoi(session).await;
    }

    /// Broadcasts a `0xBF 0x4E5B` delta only to sessions currently watching `structure` in AOI.
    pub(crate) async fn broadcast_bim_for_structure(
        &mut self,
        structure: Serial,
        message: BimStructureMessage,
    ) {
        let sessions: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                s.capabilities.contains(Capabilities::BIM_STRUCTURES)
                    && s.known_bim_structures.contains(&structure)
            })
            .map(|(&id, _)| id)
            .collect();
        for session in sessions {
            self.send_packet(session, ServerPacket::BimStructures(message.clone()))
                .await;
        }
    }

    /// Per-tick AOI sync and active smoke/heat streaming for `BIM_STRUCTURES`-capable sessions.
    /// Returns immediately with zero work when no capable session is connected.
    pub(crate) async fn sync_bim_sessions(&mut self) {
        let sessions: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.capabilities.contains(Capabilities::BIM_STRUCTURES))
            .map(|(&id, _)| id)
            .collect();
        if sessions.is_empty() {
            return;
        }
        for session in sessions {
            self.sync_session_bim_aoi(session).await;
        }
        if self.world.has_active_atmosphere() {
            let active_serials = self.world.active_atmosphere_structure_serials();
            for serial in active_serials {
                let any_watcher = self.sessions.values().any(|s| {
                    s.capabilities.contains(Capabilities::BIM_STRUCTURES)
                        && s.known_bim_structures.contains(&serial)
                });
                if !any_watcher {
                    continue;
                }
                if let Some(structure) = self.world.structure(serial)
                    && let Some(msg) = structure_atmosphere_message(&structure)
                {
                    self.broadcast_bim_for_structure(serial, msg).await;
                }
            }
        }
    }

    /// Raises configured buildings if not yet done, steps active smoke/heat/fire simulation
    /// (zero writes when all rooms are quiet), and settles enclosure after any wall breach or
    /// repair.
    pub(crate) fn run_structures(&mut self) {
        if !self.structures_booted {
            self.raise_configured_structures();
        }
        if self.world.has_active_atmosphere() {
            let _ = self.apply_command(GameCommand::Structure(
                StructureCmd::StepStructureAtmosphere,
            ));
            for (mobile, damage) in self.world.structure_atmosphere_hazards() {
                let _ = self.apply_command(GameCommand::Structure(
                    StructureCmd::ApplyAtmosphereHazard { mobile, damage },
                ));
            }
        }
        if self.world.air_is_unsettled() {
            let _ = self.apply_command(GameCommand::Structure(StructureCmd::SettleAir));
        }
    }
}
