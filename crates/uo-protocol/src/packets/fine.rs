//! UOHD v1 packet layouts (RFC-0031 §1–§2, UltimateProtocol `PROTOCOL.md` §4–§5).
//!
//! A UOHD form is the classic packet with a tail: `0x20`, `0x21` and `0x77` gain
//! `subX, subY, fineFacing`; `0x22` gains `subX, subY`; `0x78` gains the same three bytes
//! before its equipment list; `0xF3` (High Seas form) gains `subX, subY, model, fineFacing`.
//! [`ServerPacket::Fine`] wraps the classic packet with its [`FineSpot`], so the classic
//! encoders stay the one place each layout is written. The lengths are in `uo-types`
//! `packet_table` (AGENTS.md §3.2).

use uo_types::fine::FINE_FACINGS;
use uo_types::packet_table::{
    DRAW_GAME_PLAYER_FINE_LENGTH, MOBILE_INCOMING_FINE_EXTRA, MOBILE_MOVING_FINE_LENGTH,
    MOVE_ACK_FINE_LENGTH, MOVE_REJECT_FINE_LENGTH, MOVE_REQUEST_FINE_LENGTH,
    UOHD_FRAMING_SUBCOMMAND, UOHD_OFFER_LENGTH, UOHD_POLICY_SUBCOMMAND, WORLD_ITEM_FINE_LENGTH,
    WORLD_ITEM_HIGH_SEAS_LENGTH,
};
use uo_types::{ClientVersion, Direction, SubTile};

use super::{ClientPacket, ServerPacket, decode_server_packet, encode_server_packet};
use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// Policy flag bit 0: sub-tile steps (and, in the specification, odd facings) allowed.
const POLICY_SUB_TILES: u8 = 0x01;

/// `0xF3` fine facing meaning "no facing" (an item).
pub const NO_FINE_FACING: u8 = 0xFF;

/// Bytes of the fixed `0x78` header before the equipment list (through notoriety).
const MOBILE_INCOMING_HEADER: usize = 19;

/// Where a mobile or item stands inside its tile, and which of 16 ways it faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FineSpot {
    /// Offset from the tile centre.
    pub sub: SubTile,
    /// Fine facing `0..16`, or [`NO_FINE_FACING`] on an item. `0x22` carries none and decodes
    /// as `0`.
    pub facing: u8,
}

impl FineSpot {
    /// The tile centre facing `direction`, what every mobile without a sub-tile spot shows.
    #[must_use]
    pub const fn centre(direction: Direction) -> Self {
        Self {
            sub: SubTile::CENTRE,
            facing: uo_types::fine::fine_facing(direction),
        }
    }

    /// An item at its tile centre.
    pub const ITEM: Self = Self {
        sub: SubTile::CENTRE,
        facing: NO_FINE_FACING,
    };
}

/// `0xBF` `0x0085` / `0x0086`, both six bytes with one payload byte.
pub(super) fn encode_offer(subcommand: u16, value: u8) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, UOHD_OFFER_LENGTH);
    w.write_u16_be(subcommand);
    w.write_u8(value);
    w.finish()
}

/// The UOHD form of `packet` at `spot`: the classic encoding with its tail.
pub(super) fn encode_fine(packet: &ServerPacket, spot: FineSpot) -> Result<Vec<u8>, ProtocolError> {
    if matches!(packet, ServerPacket::Fine { .. }) {
        return Err(not_fine(packet_id_of(packet)));
    }
    let mut wire = encode_server_packet(packet)?;
    let tail = [spot.sub.x as u8, spot.sub.y as u8, spot.facing];
    let expected = match wire.first().copied() {
        Some(0x20) => DRAW_GAME_PLAYER_FINE_LENGTH,
        Some(0x21) => MOVE_REJECT_FINE_LENGTH,
        Some(0x77) => MOBILE_MOVING_FINE_LENGTH,
        Some(0x22) => {
            wire.extend_from_slice(&tail[..2]);
            return check_len(wire, MOVE_ACK_FINE_LENGTH);
        }
        Some(0xF3) if wire.len() == WORLD_ITEM_HIGH_SEAS_LENGTH => {
            wire.extend_from_slice(&[tail[0], tail[1], 0, 0, spot.facing]);
            return check_len(wire, WORLD_ITEM_FINE_LENGTH);
        }
        Some(0x78) if wire.len() >= MOBILE_INCOMING_HEADER => {
            wire.splice(MOBILE_INCOMING_HEADER..MOBILE_INCOMING_HEADER, tail);
            let len = u16::try_from(wire.len())
                .map_err(|_| ProtocolError::PacketTooLarge { len: wire.len() })?;
            wire[1..3].copy_from_slice(&len.to_be_bytes());
            return Ok(wire);
        }
        other => return Err(not_fine(other.unwrap_or(0))),
    };
    wire.extend_from_slice(&tail);
    check_len(wire, expected)
}

fn check_len(wire: Vec<u8>, expected: usize) -> Result<Vec<u8>, ProtocolError> {
    if wire.len() == expected {
        Ok(wire)
    } else {
        Err(ProtocolError::FieldOutOfRange {
            field: "UOHD packet length",
            value: wire.len() as u32,
        })
    }
}

const fn not_fine(id: u8) -> ProtocolError {
    ProtocolError::FieldOutOfRange {
        field: "packet without a UOHD form",
        value: id as u32,
    }
}

fn packet_id_of(packet: &ServerPacket) -> u8 {
    encode_server_packet(packet)
        .ok()
        .and_then(|wire| wire.first().copied())
        .unwrap_or(0)
}

/// Client `0x02` (9 bytes): the classic move request, then the step size and fine facing.
pub(super) fn decode_fine_move_request(
    r: &mut PacketReader<'_>,
) -> Result<ClientPacket, ProtocolError> {
    let (direction, running) = Direction::from_wire(r.read_u8()?);
    let sequence = r.read_u8()?;
    let fastwalk_key = r.read_u32_be()?;
    let units = r.read_u8()?;
    let facing = r.read_u8()?;
    Ok(ClientPacket::FineMoveRequest {
        direction,
        running,
        sequence,
        fastwalk_key,
        units,
        facing,
    })
}

/// Encodes [`ClientPacket::FineMoveRequest`], for headless clients and tests.
pub(super) fn encode_fine_move_request(
    direction: Direction,
    running: bool,
    sequence: u8,
    fastwalk_key: u32,
    units: u8,
    facing: u8,
) -> Result<Vec<u8>, ProtocolError> {
    if facing >= FINE_FACINGS {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0x02 fine facing",
            value: u32::from(facing),
        });
    }
    let mut w = PacketWriter::fixed(0x02, MOVE_REQUEST_FINE_LENGTH);
    w.write_u8(direction.to_wire(running));
    w.write_u8(sequence);
    w.write_u32_be(fastwalk_key);
    w.write_u8(units);
    w.write_u8(facing);
    w.finish()
}

/// Decodes a server frame of a UOHD session: the two offers, the UOHD forms of the six packets
/// as [`ServerPacket::Fine`], and anything else as [`decode_server_packet`] does. The caller
/// framed `frame` with a `with_uohd(WireSide::FromServer)` table.
///
/// # Errors
/// As [`decode_server_packet`], or when a UOHD form is cut short.
pub fn decode_uohd_server_packet(
    frame: &[u8],
    version: ClientVersion,
) -> Result<ServerPacket, ProtocolError> {
    let fixed_tail = match (frame.first().copied(), frame.len()) {
        (Some(0x20), DRAW_GAME_PLAYER_FINE_LENGTH)
        | (Some(0x21), MOVE_REJECT_FINE_LENGTH)
        | (Some(0x77), MOBILE_MOVING_FINE_LENGTH) => Some(3),
        (Some(0x22), MOVE_ACK_FINE_LENGTH) => Some(2),
        (Some(0xF3), WORLD_ITEM_FINE_LENGTH) => Some(5),
        _ => None,
    };
    if let Some(tail) = fixed_tail {
        let (classic, tail) = frame.split_at(frame.len() - tail);
        let facing = match tail.len() {
            2 => 0,
            5 => tail[4],
            _ => tail[2],
        };
        let spot = FineSpot {
            sub: SubTile {
                x: tail[0] as i8,
                y: tail[1] as i8,
            },
            facing,
        };
        return Ok(ServerPacket::Fine {
            packet: Box::new(decode_server_packet(classic, version)?),
            spot,
        });
    }
    match frame.first().copied() {
        Some(0x78) => {
            let end = MOBILE_INCOMING_HEADER + MOBILE_INCOMING_FINE_EXTRA;
            if frame.len() < end {
                return Err(ProtocolError::UnexpectedEof {
                    needed: end,
                    remaining: frame.len(),
                });
            }
            let tail = &frame[MOBILE_INCOMING_HEADER..end];
            let mut classic = Vec::with_capacity(frame.len() - MOBILE_INCOMING_FINE_EXTRA);
            classic.extend_from_slice(&frame[..MOBILE_INCOMING_HEADER]);
            classic.extend_from_slice(&frame[end..]);
            let len = classic.len() as u16;
            classic[1..3].copy_from_slice(&len.to_be_bytes());
            Ok(ServerPacket::Fine {
                packet: Box::new(decode_server_packet(&classic, version)?),
                spot: FineSpot {
                    sub: SubTile {
                        x: tail[0] as i8,
                        y: tail[1] as i8,
                    },
                    facing: tail[2],
                },
            })
        }
        Some(0xBF) if frame.len() == UOHD_OFFER_LENGTH => {
            let mut r = PacketReader::new(&frame[3..]);
            let subcommand = r.read_u16_be()?;
            let value = r.read_u8()?;
            match subcommand {
                UOHD_FRAMING_SUBCOMMAND => Ok(ServerPacket::UohdFraming { version: value }),
                UOHD_POLICY_SUBCOMMAND => Ok(ServerPacket::UohdPolicy {
                    sub_tiles: value & POLICY_SUB_TILES != 0,
                }),
                _ => decode_server_packet(frame, version),
            }
        }
        _ => decode_server_packet(frame, version),
    }
}

/// The policy byte of `0xBF` `0x0086`.
pub(super) const fn policy_flags(sub_tiles: bool) -> u8 {
    if sub_tiles { POLICY_SUB_TILES } else { 0 }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::packet_table::UOHD_FRAMING_VERSION;
    use uo_types::{Notoriety, Point3D, Serial};

    use super::*;
    use crate::packets::{GroundItem, WorldItemLayout};

    const V: ClientVersion = ClientVersion::DEFAULT_CLASSIC_UO;

    fn spot() -> FineSpot {
        FineSpot {
            sub: SubTile { x: -11, y: 10 },
            facing: 6,
        }
    }

    fn roundtrip(packet: ServerPacket, spot: FineSpot, len: usize) -> Vec<u8> {
        let fine = ServerPacket::Fine {
            packet: Box::new(packet),
            spot,
        };
        let wire = encode_server_packet(&fine).expect("encode");
        assert_eq!(wire.len(), len);
        assert_eq!(decode_uohd_server_packet(&wire, V), Ok(fine));
        wire
    }

    #[test]
    fn offers_are_the_bytes_ultimate_protocol_lists() {
        let framing = ServerPacket::UohdFraming {
            version: UOHD_FRAMING_VERSION,
        };
        let wire = encode_server_packet(&framing).expect("encode");
        assert_eq!(wire, [0xBF, 0x00, 0x06, 0x00, 0x85, 0x01]);
        assert_eq!(decode_uohd_server_packet(&wire, V), Ok(framing));
        for (sub_tiles, flags) in [(true, 1), (false, 0)] {
            let policy = ServerPacket::UohdPolicy { sub_tiles };
            let wire = encode_server_packet(&policy).expect("encode");
            assert_eq!(wire, [0xBF, 0x00, 0x06, 0x00, 0x86, flags]);
            assert_eq!(decode_uohd_server_packet(&wire, V), Ok(policy));
        }
    }

    #[test]
    fn movement_packets_gain_their_tails() {
        let pos = Point3D::new(1496, 1628, 10);
        let wire = roundtrip(
            ServerPacket::DrawGamePlayer {
                serial: Serial::new(1),
                body: 0x190,
                hue: 0,
                flags: 0,
                pos,
                direction: Direction::Down,
            },
            spot(),
            22,
        );
        assert_eq!(&wire[19..], [0xF5, 10, 6]);
        let wire = roundtrip(
            ServerPacket::MoveReject {
                sequence: 3,
                pos,
                direction: Direction::Down,
            },
            spot(),
            11,
        );
        assert_eq!(&wire[8..], [0xF5, 10, 6]);
        let ack = FineSpot {
            facing: 0,
            ..spot()
        };
        let wire = roundtrip(
            ServerPacket::MoveAck {
                sequence: 3,
                notoriety: Notoriety::Innocent,
            },
            ack,
            5,
        );
        assert_eq!(&wire[3..], [0xF5, 10]);
        roundtrip(
            ServerPacket::MobileMoving {
                serial: Serial::new(2),
                body: 0x190,
                pos,
                direction: Direction::Down,
                running: true,
                hue: 0,
                flags: 0,
                notoriety: Notoriety::Innocent,
            },
            spot(),
            20,
        );
    }

    #[test]
    fn mobile_incoming_gains_three_bytes_before_its_equipment() {
        let packet = ServerPacket::MobileIncoming {
            serial: Serial::new(2),
            body: 0x190,
            pos: Point3D::new(1, 2, 3),
            direction: Direction::East,
            hue: 0,
            flags: 0,
            notoriety: Notoriety::Innocent,
            items: Vec::new(),
            item_hues: true,
        };
        let classic = encode_server_packet(&packet).expect("encode");
        let wire = roundtrip(packet, spot(), classic.len() + 3);
        assert_eq!(&wire[19..22], [0xF5, 10, 6]);
        assert_eq!(&wire[22..], &classic[19..]);
        assert_eq!(u16::from_be_bytes([wire[1], wire[2]]) as usize, wire.len());
    }

    #[test]
    fn a_world_item_gains_spot_model_and_facing() {
        let item = GroundItem {
            serial: Serial::new(0x4000_0001),
            graphic: 0x0EED,
            amount: 1,
            pos: Point3D::new(1, 2, 3),
            direction: 0,
            hue: 0,
            flags: 0,
        };
        let wire = roundtrip(
            ServerPacket::WorldItem {
                item,
                layout: WorldItemLayout::for_version(V),
            },
            FineSpot::ITEM,
            31,
        );
        assert_eq!(&wire[26..], [0, 0, 0, 0, NO_FINE_FACING]);
    }

    #[test]
    fn packets_without_a_uohd_form_are_refused() {
        let fine = ServerPacket::Fine {
            packet: Box::new(ServerPacket::LoginComplete),
            spot: spot(),
        };
        assert!(encode_server_packet(&fine).is_err());
    }

    #[test]
    fn the_nine_byte_move_request_decodes() {
        let request = ClientPacket::FineMoveRequest {
            direction: Direction::West,
            running: true,
            sequence: 7,
            fastwalk_key: 0xDEAD_BEEF,
            units: 11,
            facing: 12,
        };
        let wire = crate::encode_client_packet(&request).expect("encode");
        assert_eq!(wire.len(), 9);
        assert_eq!(&wire[7..], [11, 12]);
        assert_eq!(crate::decode_client_packet(&wire), Ok(request));
    }
}
