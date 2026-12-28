//! Parametric BIM-lite building snapshots and deltas over `0xBF 0x4E5B` (RFC-0065 §5).
//!
//! Server to client only, gated behind [`uo_types::Capabilities::BIM_STRUCTURES`]. Every length is
//! in integer quanta (`Q = 250 mm`) or millimetres, matching the authoritative ECSR state.

use uo_types::Serial;
use uo_types::packet_table::{
    BIM_MAX_CELLS, BIM_MAX_PORTALS, BIM_MAX_REMOVED_BREACHES, BIM_MAX_WALLS,
    BIM_STRUCTURES_SUBCOMMAND,
};

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

const KIND_SNAPSHOT: u8 = 0x01;
const KIND_PORTAL_STATE: u8 = 0x02;
const KIND_WALL_BREACH: u8 = 0x03;
const KIND_WALL_REPAIRED: u8 = 0x04;
const KIND_STRUCTURE_REMOVED: u8 = 0x05;
const KIND_CELL_ATMOSPHERE: u8 = 0x06;
const KIND_STAIRS_SYNC: u8 = 0x07;

/// Wire enclosure code of a [`BimCell`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BimEnclosure {
    /// Enclosed room.
    Indoor = 0,
    /// Sheltered but open to outside air (porch or breached room).
    SemiOpen = 1,
    /// Uncovered yard.
    Outdoor = 2,
}

impl BimEnclosure {
    fn from_wire(code: u8) -> Result<Self, ProtocolError> {
        match code {
            0 => Ok(Self::Indoor),
            1 => Ok(Self::SemiOpen),
            2 => Ok(Self::Outdoor),
            other => Err(ProtocolError::FieldOutOfRange {
                field: "0xBF bim enclosure",
                value: u32::from(other),
            }),
        }
    }
}

/// Wire portal kind of a [`BimPortal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BimPortalKind {
    /// Door with a leaf.
    Door = 0,
    /// Window with optional shutters.
    Window = 1,
    /// Open archway without a leaf.
    Archway = 2,
    /// Dynamic breach punched through a broken wall.
    Breach = 3,
}

impl BimPortalKind {
    fn from_wire(code: u8) -> Result<Self, ProtocolError> {
        match code {
            0 => Ok(Self::Door),
            1 => Ok(Self::Window),
            2 => Ok(Self::Archway),
            3 => Ok(Self::Breach),
            other => Err(ProtocolError::FieldOutOfRange {
                field: "0xBF bim portal kind",
                value: u32::from(other),
            }),
        }
    }
}

/// Wire state of a [`BimPortal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BimPortalState {
    /// Open.
    Open = 0,
    /// Closed.
    Closed = 1,
    /// Locked.
    Locked = 2,
    /// Barricaded.
    Barricaded = 3,
    /// Destroyed with its wall.
    Destroyed = 4,
}

impl BimPortalState {
    fn from_wire(code: u8) -> Result<Self, ProtocolError> {
        match code {
            0 => Ok(Self::Open),
            1 => Ok(Self::Closed),
            2 => Ok(Self::Locked),
            3 => Ok(Self::Barricaded),
            4 => Ok(Self::Destroyed),
            other => Err(ProtocolError::FieldOutOfRange {
                field: "0xBF bim portal state",
                value: u32::from(other),
            }),
        }
    }
}

/// A room cell sent in a [`BimStructureMessage::Snapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BimCell {
    /// Cell entity serial.
    pub serial: Serial,
    /// Storey index.
    pub level: i16,
    /// North-west corner in world quanta.
    pub min_q: [i32; 2],
    /// South-east corner in world quanta.
    pub max_q: [i32; 2],
    /// Floor elevation above origin, in millimetres.
    pub floor_z_mm: i32,
    /// Weather enclosure state.
    pub enclosure: BimEnclosure,
    /// Whether players may walk in this cell.
    pub playable: bool,
    /// Authoritative roof/room cutaway group id.
    pub cutaway_group: u16,
}

/// A wall segment sent in a [`BimStructureMessage::Snapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BimWall {
    /// Wall entity serial.
    pub serial: Serial,
    /// Storey index.
    pub level: i16,
    /// Western or northern endpoint in world quanta.
    pub p0_q: [i32; 2],
    /// Other endpoint in world quanta.
    pub p1_q: [i32; 2],
    /// Thickness in millimetres.
    pub thickness_mm: u16,
    /// Height in millimetres.
    pub height_mm: u32,
    /// Projection table assembly id (`blueprints/projection.toml`).
    pub assembly: u16,
    /// Current hit points.
    pub hp: u32,
    /// Maximum hit points.
    pub max_hp: u32,
}

/// A portal hosted in a [`BimWall`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BimPortal {
    /// Portal entity serial.
    pub serial: Serial,
    /// Hosting wall serial.
    pub wall: Serial,
    /// Offset from `wall.p0_q`, in quanta.
    pub offset_q: u16,
    /// Opening width, in quanta.
    pub width_q: u16,
    /// Sill height above floor, in millimetres.
    pub sill_mm: u16,
    /// Head height above floor, in millimetres.
    pub head_mm: u16,
    /// Portal kind.
    pub kind: BimPortalKind,
    /// Portal state.
    pub state: BimPortalState,
}

/// Live smoke and heat state of one room cell sent in [`BimStructureMessage::CellAtmosphere`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BimCellAtmosphere {
    /// Cell entity serial.
    pub cell: Serial,
    /// Smoke concentration (0 = clear).
    pub smoke: u32,
    /// Temperature in milli-degrees Celsius (20_000 = 20.0 °C).
    pub heat_milli_c: i32,
}

/// Vertical stair link between two cells sent in [`BimStructureMessage::StairsSync`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BimStair {
    /// Stair entity serial.
    pub serial: Serial,
    /// Lower-storey cell serial.
    pub from_cell: Serial,
    /// Upper-storey cell serial.
    pub to_cell: Serial,
    /// Stair width in quanta (`Q = 250 mm`).
    pub width_q: u16,
    /// Clear vertical headroom in millimetres.
    pub clear_height_mm: u32,
}

/// Server-to-client `0xBF 0x4E5B` payload for BIM-lite buildings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BimStructureMessage {
    /// Full snapshot of one building entering AOI.
    Snapshot {
        /// Building root serial.
        serial: Serial,
        /// Facet id.
        facet: u8,
        /// Origin tile X.
        origin_x: u16,
        /// Origin tile Y.
        origin_y: u16,
        /// Origin tile Z.
        origin_z: i8,
        /// Quarter-turn rotation (`0..=3`).
        rotation: u8,
        /// Room cells.
        cells: Vec<BimCell>,
        /// Wall segments.
        walls: Vec<BimWall>,
        /// Portals hosted in walls.
        portals: Vec<BimPortal>,
    },
    /// A portal changed state (`SetWallPortal`).
    PortalState {
        /// Building root serial.
        structure: Serial,
        /// Portal serial.
        portal: Serial,
        /// New state.
        state: BimPortalState,
    },
    /// A wall took damage and optionally spawned a breach (`StrikeWall`).
    WallBreach {
        /// Building root serial.
        structure: Serial,
        /// Struck wall serial.
        wall: Serial,
        /// Remaining wall HP.
        wall_hp: u32,
        /// Newly created breach portal, if the wall gave way.
        breach: Option<BimPortal>,
    },
    /// A wall was repaired and optionally sealed breach portals (`RepairWall`).
    WallRepaired {
        /// Building root serial.
        structure: Serial,
        /// Repaired wall serial.
        wall: Serial,
        /// Updated wall HP.
        wall_hp: u32,
        /// Despawned breach portal serials.
        removed_breaches: Vec<Serial>,
    },
    /// A building was demolished or left AOI (`DemolishStructure`).
    StructureRemoved {
        /// Building root serial.
        serial: Serial,
    },
    /// Active smoke and heat levels for cells of one structure (RFC-0065 Cycle 9).
    CellAtmosphere {
        /// Building root serial.
        structure: Serial,
        /// Per-cell atmosphere readings.
        cells: Vec<BimCellAtmosphere>,
    },
    /// Vertical stair links for a multi-storey structure (RFC-0065 Cycle 9).
    StairsSync {
        /// Building root serial.
        structure: Serial,
        /// Stair links connecting adjacent storeys.
        stairs: Vec<BimStair>,
    },
}

fn write_portal(w: &mut PacketWriter, portal: &BimPortal) {
    w.write_serial(portal.serial);
    w.write_serial(portal.wall);
    w.write_u16_be(portal.offset_q);
    w.write_u16_be(portal.width_q);
    w.write_u16_be(portal.sill_mm);
    w.write_u16_be(portal.head_mm);
    w.write_u8(portal.kind as u8);
    w.write_u8(portal.state as u8);
}

fn read_portal(r: &mut PacketReader<'_>) -> Result<BimPortal, ProtocolError> {
    Ok(BimPortal {
        serial: r.read_serial()?,
        wall: r.read_serial()?,
        offset_q: r.read_u16_be()?,
        width_q: r.read_u16_be()?,
        sill_mm: r.read_u16_be()?,
        head_mm: r.read_u16_be()?,
        kind: BimPortalKind::from_wire(r.read_u8()?)?,
        state: BimPortalState::from_wire(r.read_u8()?)?,
    })
}

fn check_count(field: &'static str, len: usize, max: usize) -> Result<u16, ProtocolError> {
    if len > max {
        return Err(ProtocolError::FieldOutOfRange {
            field,
            value: u32::try_from(len).unwrap_or(u32::MAX),
        });
    }
    u16::try_from(len).map_err(|_| ProtocolError::FieldOutOfRange {
        field,
        value: u32::try_from(len).unwrap_or(u32::MAX),
    })
}

/// Encodes a server-to-client `0xBF 0x4E5B` BIM-lite message.
pub(crate) fn encode_bim_structures(msg: &BimStructureMessage) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 64);
    w.write_u16_be(BIM_STRUCTURES_SUBCOMMAND);
    match msg {
        BimStructureMessage::Snapshot {
            serial,
            facet,
            origin_x,
            origin_y,
            origin_z,
            rotation,
            cells,
            walls,
            portals,
        } => {
            if *rotation > 3 {
                return Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF bim rotation",
                    value: u32::from(*rotation),
                });
            }
            let cell_count = check_count("0xBF bim cell count", cells.len(), BIM_MAX_CELLS)?;
            let wall_count = check_count("0xBF bim wall count", walls.len(), BIM_MAX_WALLS)?;
            let portal_count =
                check_count("0xBF bim portal count", portals.len(), BIM_MAX_PORTALS)?;
            w.write_u8(KIND_SNAPSHOT);
            w.write_serial(*serial);
            w.write_u8(*facet);
            w.write_u16_be(*origin_x);
            w.write_u16_be(*origin_y);
            w.write_i8(*origin_z);
            w.write_u8(*rotation);
            w.write_u16_be(cell_count);
            for cell in cells {
                w.write_serial(cell.serial);
                w.write_i16_be(cell.level);
                w.write_i32_be(cell.min_q[0]);
                w.write_i32_be(cell.min_q[1]);
                w.write_i32_be(cell.max_q[0]);
                w.write_i32_be(cell.max_q[1]);
                w.write_i32_be(cell.floor_z_mm);
                w.write_u8(cell.enclosure as u8);
                w.write_u8(u8::from(cell.playable));
                w.write_u16_be(cell.cutaway_group);
            }
            w.write_u16_be(wall_count);
            for wall in walls {
                w.write_serial(wall.serial);
                w.write_i16_be(wall.level);
                w.write_i32_be(wall.p0_q[0]);
                w.write_i32_be(wall.p0_q[1]);
                w.write_i32_be(wall.p1_q[0]);
                w.write_i32_be(wall.p1_q[1]);
                w.write_u16_be(wall.thickness_mm);
                w.write_u32_be(wall.height_mm);
                w.write_u16_be(wall.assembly);
                w.write_u32_be(wall.hp);
                w.write_u32_be(wall.max_hp);
            }
            w.write_u16_be(portal_count);
            for portal in portals {
                write_portal(&mut w, portal);
            }
        }
        BimStructureMessage::PortalState {
            structure,
            portal,
            state,
        } => {
            w.write_u8(KIND_PORTAL_STATE);
            w.write_serial(*structure);
            w.write_serial(*portal);
            w.write_u8(*state as u8);
        }
        BimStructureMessage::WallBreach {
            structure,
            wall,
            wall_hp,
            breach,
        } => {
            w.write_u8(KIND_WALL_BREACH);
            w.write_serial(*structure);
            w.write_serial(*wall);
            w.write_u32_be(*wall_hp);
            match breach {
                Some(portal) => {
                    w.write_u8(1);
                    write_portal(&mut w, portal);
                }
                None => w.write_u8(0),
            }
        }
        BimStructureMessage::WallRepaired {
            structure,
            wall,
            wall_hp,
            removed_breaches,
        } => {
            let count = check_count(
                "0xBF bim removed breaches",
                removed_breaches.len(),
                BIM_MAX_REMOVED_BREACHES,
            )?;
            w.write_u8(KIND_WALL_REPAIRED);
            w.write_serial(*structure);
            w.write_serial(*wall);
            w.write_u32_be(*wall_hp);
            w.write_u16_be(count);
            for &serial in removed_breaches {
                w.write_serial(serial);
            }
        }
        BimStructureMessage::StructureRemoved { serial } => {
            w.write_u8(KIND_STRUCTURE_REMOVED);
            w.write_serial(*serial);
        }
        BimStructureMessage::CellAtmosphere { structure, cells } => {
            let count = check_count("0xBF bim atmosphere count", cells.len(), BIM_MAX_CELLS)?;
            w.write_u8(KIND_CELL_ATMOSPHERE);
            w.write_serial(*structure);
            w.write_u16_be(count);
            for item in cells {
                w.write_serial(item.cell);
                w.write_u32_be(item.smoke);
                w.write_i32_be(item.heat_milli_c);
            }
        }
        BimStructureMessage::StairsSync { structure, stairs } => {
            let count = check_count("0xBF bim stairs count", stairs.len(), BIM_MAX_PORTALS)?;
            w.write_u8(KIND_STAIRS_SYNC);
            w.write_serial(*structure);
            w.write_u16_be(count);
            for stair in stairs {
                w.write_serial(stair.serial);
                w.write_serial(stair.from_cell);
                w.write_serial(stair.to_cell);
                w.write_u16_be(stair.width_q);
                w.write_u32_be(stair.clear_height_mm);
            }
        }
    }
    w.finish()
}

/// Decodes a server-to-client `0xBF 0x4E5B` BIM-lite message after the subcommand bytes.
pub(crate) fn read_bim_structures(
    _len: u16,
    r: &mut PacketReader<'_>,
) -> Result<BimStructureMessage, ProtocolError> {
    let kind = r.read_u8()?;
    let msg = match kind {
        KIND_SNAPSHOT => {
            let serial = r.read_serial()?;
            let facet = r.read_u8()?;
            let origin_x = r.read_u16_be()?;
            let origin_y = r.read_u16_be()?;
            let origin_z = r.read_i8()?;
            let rotation = r.read_u8()?;
            if rotation > 3 {
                return Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF bim rotation",
                    value: u32::from(rotation),
                });
            }
            let cell_count = usize::from(r.read_u16_be()?);
            let _ = check_count("0xBF bim cell count", cell_count, BIM_MAX_CELLS)?;
            let mut cells = Vec::with_capacity(cell_count);
            for _ in 0..cell_count {
                let c_serial = r.read_serial()?;
                let level = r.read_i16_be()?;
                let min_q = [r.read_i32_be()?, r.read_i32_be()?];
                let max_q = [r.read_i32_be()?, r.read_i32_be()?];
                let floor_z_mm = r.read_i32_be()?;
                let enclosure = BimEnclosure::from_wire(r.read_u8()?)?;
                let playable = match r.read_u8()? {
                    0 => false,
                    1 => true,
                    other => {
                        return Err(ProtocolError::FieldOutOfRange {
                            field: "0xBF bim playable",
                            value: u32::from(other),
                        });
                    }
                };
                let cutaway_group = r.read_u16_be()?;
                cells.push(BimCell {
                    serial: c_serial,
                    level,
                    min_q,
                    max_q,
                    floor_z_mm,
                    enclosure,
                    playable,
                    cutaway_group,
                });
            }
            let wall_count = usize::from(r.read_u16_be()?);
            let _ = check_count("0xBF bim wall count", wall_count, BIM_MAX_WALLS)?;
            let mut walls = Vec::with_capacity(wall_count);
            for _ in 0..wall_count {
                walls.push(BimWall {
                    serial: r.read_serial()?,
                    level: r.read_i16_be()?,
                    p0_q: [r.read_i32_be()?, r.read_i32_be()?],
                    p1_q: [r.read_i32_be()?, r.read_i32_be()?],
                    thickness_mm: r.read_u16_be()?,
                    height_mm: r.read_u32_be()?,
                    assembly: r.read_u16_be()?,
                    hp: r.read_u32_be()?,
                    max_hp: r.read_u32_be()?,
                });
            }
            let portal_count = usize::from(r.read_u16_be()?);
            let _ = check_count("0xBF bim portal count", portal_count, BIM_MAX_PORTALS)?;
            let mut portals = Vec::with_capacity(portal_count);
            for _ in 0..portal_count {
                portals.push(read_portal(r)?);
            }
            BimStructureMessage::Snapshot {
                serial,
                facet,
                origin_x,
                origin_y,
                origin_z,
                rotation,
                cells,
                walls,
                portals,
            }
        }
        KIND_PORTAL_STATE => BimStructureMessage::PortalState {
            structure: r.read_serial()?,
            portal: r.read_serial()?,
            state: BimPortalState::from_wire(r.read_u8()?)?,
        },
        KIND_WALL_BREACH => {
            let structure = r.read_serial()?;
            let wall = r.read_serial()?;
            let wall_hp = r.read_u32_be()?;
            let breach = match r.read_u8()? {
                0 => None,
                1 => Some(read_portal(r)?),
                other => {
                    return Err(ProtocolError::FieldOutOfRange {
                        field: "0xBF bim has_breach",
                        value: u32::from(other),
                    });
                }
            };
            BimStructureMessage::WallBreach {
                structure,
                wall,
                wall_hp,
                breach,
            }
        }
        KIND_WALL_REPAIRED => {
            let structure = r.read_serial()?;
            let wall = r.read_serial()?;
            let wall_hp = r.read_u32_be()?;
            let count = usize::from(r.read_u16_be()?);
            let _ = check_count("0xBF bim removed breaches", count, BIM_MAX_REMOVED_BREACHES)?;
            let mut removed_breaches = Vec::with_capacity(count);
            for _ in 0..count {
                removed_breaches.push(r.read_serial()?);
            }
            BimStructureMessage::WallRepaired {
                structure,
                wall,
                wall_hp,
                removed_breaches,
            }
        }
        KIND_STRUCTURE_REMOVED => BimStructureMessage::StructureRemoved {
            serial: r.read_serial()?,
        },
        KIND_CELL_ATMOSPHERE => {
            let structure = r.read_serial()?;
            let count = usize::from(r.read_u16_be()?);
            let _ = check_count("0xBF bim atmosphere count", count, BIM_MAX_CELLS)?;
            let mut cells = Vec::with_capacity(count);
            for _ in 0..count {
                cells.push(BimCellAtmosphere {
                    cell: r.read_serial()?,
                    smoke: r.read_u32_be()?,
                    heat_milli_c: r.read_i32_be()?,
                });
            }
            BimStructureMessage::CellAtmosphere { structure, cells }
        }
        KIND_STAIRS_SYNC => {
            let structure = r.read_serial()?;
            let count = usize::from(r.read_u16_be()?);
            let _ = check_count("0xBF bim stairs count", count, BIM_MAX_PORTALS)?;
            let mut stairs = Vec::with_capacity(count);
            for _ in 0..count {
                stairs.push(BimStair {
                    serial: r.read_serial()?,
                    from_cell: r.read_serial()?,
                    to_cell: r.read_serial()?,
                    width_q: r.read_u16_be()?,
                    clear_height_mm: r.read_u32_be()?,
                });
            }
            BimStructureMessage::StairsSync { structure, stairs }
        }
        other => {
            return Err(ProtocolError::FieldOutOfRange {
                field: "0xBF bim message kind",
                value: u32::from(other),
            });
        }
    };
    if r.remaining() != 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF bim trailing bytes",
            value: u32::try_from(r.remaining()).unwrap_or(u32::MAX),
        });
    }
    Ok(msg)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::{ClientVersion, Serial};

    use super::*;
    use crate::{ServerPacket, decode_server_packet, encode_server_packet};

    #[test]
    fn bim_structures_0xbf_4e5b_all_variants_roundtrip() {
        let portal = BimPortal {
            serial: Serial::new(0x8000_000A),
            wall: Serial::new(0x8000_0004),
            offset_q: 4,
            width_q: 4,
            sill_mm: 0,
            head_mm: 2_100,
            kind: BimPortalKind::Door,
            state: BimPortalState::Closed,
        };
        let cases = vec![
            BimStructureMessage::Snapshot {
                serial: Serial::new(0x8000_0001),
                facet: 1,
                origin_x: 1_000,
                origin_y: 1_000,
                origin_z: 0,
                rotation: 0,
                cells: vec![BimCell {
                    serial: Serial::new(0x8000_0002),
                    level: 0,
                    min_q: [4_000, 4_000],
                    max_q: [4_020, 4_016],
                    floor_z_mm: 0,
                    enclosure: BimEnclosure::Indoor,
                    playable: true,
                    cutaway_group: 1,
                }],
                walls: vec![BimWall {
                    serial: Serial::new(0x8000_0004),
                    level: 0,
                    p0_q: [4_000, 4_000],
                    p1_q: [4_020, 4_000],
                    thickness_mm: 250,
                    height_mm: 3_000,
                    assembly: 1,
                    hp: 2_400,
                    max_hp: 2_400,
                }],
                portals: vec![portal],
            },
            BimStructureMessage::PortalState {
                structure: Serial::new(0x8000_0001),
                portal: Serial::new(0x8000_000A),
                state: BimPortalState::Open,
            },
            BimStructureMessage::WallBreach {
                structure: Serial::new(0x8000_0001),
                wall: Serial::new(0x8000_0004),
                wall_hp: 0,
                breach: Some(BimPortal {
                    serial: Serial::new(0x8000_000F),
                    kind: BimPortalKind::Breach,
                    state: BimPortalState::Open,
                    ..portal
                }),
            },
            BimStructureMessage::WallRepaired {
                structure: Serial::new(0x8000_0001),
                wall: Serial::new(0x8000_0004),
                wall_hp: 2_400,
                removed_breaches: vec![Serial::new(0x8000_000F)],
            },
            BimStructureMessage::StructureRemoved {
                serial: Serial::new(0x8000_0001),
            },
        ];

        for msg in cases {
            let packet = ServerPacket::BimStructures(msg.clone());
            let wire = encode_server_packet(&packet).expect("encode bim");
            let decoded =
                decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode bim");
            assert_eq!(decoded, packet);
        }

        // Golden wire vector shared with dss-client DssTests.
        let golden = encode_server_packet(&ServerPacket::BimStructures(
            BimStructureMessage::PortalState {
                structure: Serial::new(0x8000_0001),
                portal: Serial::new(0x8000_000A),
                state: BimPortalState::Open,
            },
        ))
        .expect("golden");
        assert_eq!(
            golden,
            vec![
                0xBF, 0x00, 0x0F, 0x4E, 0x5B, 0x02, 0x80, 0x00, 0x00, 0x01, 0x80, 0x00, 0x00, 0x0A,
                0x00
            ]
        );
    }

    #[test]
    fn roundtrips_cell_atmosphere_and_stairs_sync() {
        let atmo = BimStructureMessage::CellAtmosphere {
            structure: Serial(0x8000_0001),
            cells: vec![BimCellAtmosphere {
                cell: Serial(0x8000_0002),
                smoke: 12_000,
                heat_milli_c: 95_000,
            }],
        };
        let bytes = encode_bim_structures(&atmo).expect("encode atmosphere");
        let mut r = PacketReader::new(&bytes[5..]);
        assert_eq!(read_bim_structures(bytes.len() as u16, &mut r), Ok(atmo));

        let stairs = BimStructureMessage::StairsSync {
            structure: Serial(0x8000_0001),
            stairs: vec![BimStair {
                serial: Serial(0x8000_0020),
                from_cell: Serial(0x8000_0002),
                to_cell: Serial(0x8000_0003),
                width_q: 4,
                clear_height_mm: 3_000,
            }],
        };
        let bytes = encode_bim_structures(&stairs).expect("encode stairs");
        let mut r = PacketReader::new(&bytes[5..]);
        assert_eq!(read_bim_structures(bytes.len() as u16, &mut r), Ok(stairs));
    }
}
