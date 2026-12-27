//! Single-owner Ultima Online packet length table calibrated by [`ClientVersion`].
//!
//! Verified directly against ClassicUO (`PacketsTable.cs`) and ModernUO (`IncomingPackets.cs`).

use crate::ClientVersion;

/// Wire framing specification for a single UO packet ID (`0x00..=0xFF`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketLength {
    /// Fixed total byte length on the wire (including the 1-byte packet ID).
    Fixed(usize),
    /// Dynamic length: bytes `[1..3]` carry a big-endian `u16` total packet length (>= 3).
    Dynamic,
}

// Version-calibrated lengths of packets that have two fixed wire layouts. The codec in
// `uo-protocol` selects the layout explicitly and MUST take the byte counts from here.

/// Client `0x00` Create Character before `7.0.18.0` (three skill slots).
pub const CREATE_CHARACTER_LENGTH: usize = 0x68;
/// Client `0x00` / `0xF8` Create Character from `7.0.18.0` (four skill slots).
pub const CREATE_CHARACTER_EXTENDED_LENGTH: usize = 0x6A;
/// Client `0x08` Drop Request before `6.0.1.7` (no grid index byte).
pub const DROP_REQUEST_LENGTH: usize = 0x0E;
/// Client `0x08` Drop Request from `6.0.1.7` (grid index byte before the container serial).
pub const DROP_REQUEST_GRID_LENGTH: usize = 0x0F;
/// Server `0x25` Add Item To Container before `6.0.1.7` (no grid index byte).
pub const ADD_ITEM_TO_CONTAINER_LENGTH: usize = 0x14;
/// Server `0x25` Add Item To Container from `6.0.1.7` (grid index byte).
pub const ADD_ITEM_TO_CONTAINER_GRID_LENGTH: usize = 0x15;
/// Server `0x24` Open Container before `7.0.9.0`.
pub const OPEN_CONTAINER_LENGTH: usize = 0x07;
/// Server `0x24` Open Container from `7.0.9.0` (trailing `0x007D`).
pub const OPEN_CONTAINER_HIGH_SEAS_LENGTH: usize = 0x09;
/// Server `0xF3` World Item for `7.0.0.0` up to (excluding) `7.0.9.0`.
pub const WORLD_ITEM_STYGIAN_ABYSS_LENGTH: usize = 0x18;
/// Server `0xF3` World Item from `7.0.9.0` (two trailing zero bytes).
pub const WORLD_ITEM_HIGH_SEAS_LENGTH: usize = 0x1A;

// Shard extensions (RFC-0017 §3). They ride inside `0xBF` (dynamic), so stock servers, proxies
// and assistants frame them like any other `0xBF` and skip an unknown subcommand.

/// `0xBF` General Information subcommand that carries the capability handshake in both
/// directions (`0x4E54`, "NT"). Its payload is the bitset as a big-endian `u32`.
pub const CAPABILITIES_SUBCOMMAND: u16 = 0x4E54;

/// Payload length of the capability subcommand, in bytes (the `u32` bitset).
pub const CAPABILITIES_PAYLOAD_LENGTH: usize = 4;

// UOHD v1 layouts (RFC-0031 §2, as GUO and the ultimate-dream forks frame them). A session
// switches to them only on a shard that offers them (`0xBF` [`UOHD_FRAMING_SUBCOMMAND`]).

/// `0xBF` subcommand of the UOHD framing offer, sent before the character list.
pub const UOHD_FRAMING_SUBCOMMAND: u16 = 0x0085;
/// `0xBF` subcommand of the UOHD movement policy (flags byte, bit 0: sub-tile steps allowed).
pub const UOHD_POLICY_SUBCOMMAND: u16 = 0x0086;
/// Whole length of each UOHD offer (`0xBF`, length, subcommand, one byte).
pub const UOHD_OFFER_LENGTH: usize = 6;
/// The UOHD framing version this shard speaks.
pub const UOHD_FRAMING_VERSION: u8 = 1;
/// Client `0x02` Move Request with a step size and a fine facing.
pub const MOVE_REQUEST_FINE_LENGTH: usize = 9;
/// Client `0x08` Drop Request from `6.0.1.7` with a sub-tile spot.
pub const DROP_REQUEST_FINE_LENGTH: usize = 0x11;
/// Server `0x20` Draw Game Player with the spot and fine facing.
pub const DRAW_GAME_PLAYER_FINE_LENGTH: usize = 22;
/// Server `0x21` Move Reject with the spot and fine facing.
pub const MOVE_REJECT_FINE_LENGTH: usize = 11;
/// Server `0x22` Move Ack with the spot (the client's `0x22` resync stays 3 bytes).
pub const MOVE_ACK_FINE_LENGTH: usize = 5;
/// Server `0x77` Mobile Moving with the spot and fine facing.
pub const MOBILE_MOVING_FINE_LENGTH: usize = 20;
/// Server `0xF3` World Item from `7.0.9.0` with five trailing bytes.
pub const WORLD_ITEM_FINE_LENGTH: usize = 0x1F;
/// Bytes `0x78` Mobile Incoming gains before its equipment list (spot and fine facing).
pub const MOBILE_INCOMING_FINE_EXTRA: usize = 3;

/// Which side of the wire a table frames, for the UOHD lengths that differ by direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireSide {
    /// Packets the client sends (what the shard's `uo-net` frames).
    FromClient,
    /// Packets the server sends (what a test or headless client frames).
    FromServer,
}

/// Complete 256-entry UO packet length table calibrated for a specific client version.
#[derive(Debug, Clone)]
pub struct PacketLengthTable {
    entries: [i16; 256],
}

/// Base table matching ClassicUO `PacketsTable.cs` (`-1` = dynamic length).
#[rustfmt::skip]
const BASE_TABLE: [i16; 256] = [
    0x0068, 0x0005, 0x0007, -1,     0x0002, 0x0005, 0x0005, 0x0007, // 0x00..0x07
    0x000E, 0x0005, 0x000B, 0x010A, -1,     0x0003, -1,     0x003D, // 0x08..0x0F
    0x00D7, -1,     -1,     0x000A, 0x0006, 0x0009, 0x0001, -1,     // 0x10..0x17
    -1,     -1,     -1,     0x0025, -1,     0x0005, 0x0004, 0x0008, // 0x18..0x1F
    0x0013, 0x0008, 0x0003, 0x001A, 0x0007, 0x0014, 0x0005, 0x0002, // 0x20..0x27
    0x0005, 0x0001, 0x0005, 0x0002, 0x0002, 0x0011, 0x000F, 0x000A, // 0x28..0x2F
    0x0005, 0x0001, 0x0002, 0x0002, 0x000A, 0x028D, -1,     0x0008, // 0x30..0x37
    0x0007, 0x0009, -1,     -1,     -1,     0x0002, 0x0025, -1,     // 0x38..0x3F
    0x00C9, -1,     -1,     0x0229, 0x02C9, 0x0005, -1,     0x000B, // 0x40..0x47
    0x0049, 0x005D, 0x0005, 0x0009, -1,     -1,     0x0006, 0x0002, // 0x48..0x4F
    -1,     -1,     -1,     0x0002, 0x000C, 0x0001, 0x000B, 0x006E, // 0x50..0x57
    0x006A, -1,     -1,     0x0004, 0x0002, 0x0049, -1,     0x0031, // 0x58..0x5F
    0x0005, 0x0009, 0x000F, 0x000D, 0x0001, 0x0004, -1,     0x0015, // 0x60..0x67
    -1,     -1,     0x0003, 0x0009, 0x0013, 0x0003, 0x000E, -1,     // 0x68..0x6F
    0x001C, -1,     0x0005, 0x0002, -1,     0x0023, 0x0010, 0x0011, // 0x70..0x77
    -1,     0x0009, -1,     0x0002, -1,     0x000D, 0x0002, -1,     // 0x78..0x7F
    0x003E, -1,     0x0002, 0x0027, 0x0045, 0x0002, -1,     -1,     // 0x80..0x87
    0x0042, -1,     -1,     -1,     0x000B, -1,     -1,     -1,     // 0x88..0x8F
    0x0013, 0x0041, -1,     0x0063, -1,     0x0009, -1,     0x0002, // 0x90..0x97
    -1,     0x001A, -1,     0x0102, 0x0135, 0x0033, -1,     -1,     // 0x98..0x9F
    0x0003, 0x0009, 0x0009, 0x0009, 0x0095, -1,     -1,     0x0004, // 0xA0..0xA7
    -1,     -1,     0x0005, -1,     -1,     -1,     -1,     0x000D, // 0xA8..0xAF
    -1,     -1,     -1,     -1,     -1,     0x0040, 0x0009, -1,     // 0xB0..0xB7
    -1,     0x0003, 0x0006, 0x0009, 0x0003, -1,     -1,     -1,     // 0xB8..0xBF
    0x0024, -1,     -1,     -1,     0x0006, 0x00CB, 0x0001, 0x0031, // 0xC0..0xC7
    0x0002, 0x0006, 0x0006, 0x0007, -1,     0x0001, -1,     0x004E, // 0xC8..0xCF
    -1,     0x0002, 0x0019, -1,     -1,     -1,     -1,     -1,     // 0xD0..0xD7
    -1,     0x010C, -1,     -1,     0x0009, -1,     -1,     -1,     // 0xD8..0xDF
    -1,     -1,     0x000A, -1,     -1,     -1,     0x0005, 0x000C, // 0xE0..0xE7
    0x000D, 0x004B, 0x0003, -1,     -1,     -1,     0x000A, 0x0015, // 0xE8..0xEF
    -1,     0x0009, 0x0019, 0x001A, -1,     0x0015, -1,     -1,     // 0xF0..0xF7
    0x006A, -1,     -1,     -1,     -1,     -1,     -1,     -1,     // 0xF8..0xFF
];

impl PacketLengthTable {
    /// Builds a calibrated packet length table for `version`.
    #[must_use]
    pub fn for_version(version: ClientVersion) -> Self {
        let mut t = BASE_TABLE;

        if version >= ClientVersion::CV_500A {
            t[0x0B] = 0x07;
            t[0x16] = -1;
            t[0x31] = -1;
        }

        if version >= ClientVersion::CV_5090 {
            t[0xE1] = -1;
        } else {
            t[0xE1] = 0x09;
        }

        if version >= ClientVersion::CV_6013 {
            t[0xE3] = -1;
            t[0xE6] = 0x05;
            t[0xE7] = 0x0C;
            t[0xE8] = 0x0D;
            t[0xE9] = 0x4B;
            t[0xEA] = 0x03;
        } else {
            t[0xE3] = 0x4D;
            t[0xE6] = -1;
            t[0xE7] = -1;
            t[0xE8] = -1;
            t[0xE9] = -1;
            t[0xEA] = -1;
        }

        if version >= ClientVersion::CV_6017 {
            t[0x08] = DROP_REQUEST_GRID_LENGTH as i16;
            t[0x25] = ADD_ITEM_TO_CONTAINER_GRID_LENGTH as i16;
        } else {
            t[0x08] = DROP_REQUEST_LENGTH as i16;
            t[0x25] = ADD_ITEM_TO_CONTAINER_LENGTH as i16;
        }

        if version >= ClientVersion::CV_60142 {
            t[0xB9] = 0x05;
        } else {
            t[0xB9] = 0x03;
        }

        if version >= ClientVersion::CV_7000 {
            t[0xEE] = 0x0A;
            t[0xEF] = 0x15;
        } else {
            t[0xEE] = -1;
            t[0xEF] = 0x15;
        }

        if version >= ClientVersion::CV_7090 {
            t[0x24] = OPEN_CONTAINER_HIGH_SEAS_LENGTH as i16;
            t[0x99] = 0x1E;
            t[0xBA] = 0x0A;
            t[0xF3] = WORLD_ITEM_HIGH_SEAS_LENGTH as i16;
            t[0xF1] = 0x09;
            t[0xF2] = 0x19;
        } else {
            t[0x24] = OPEN_CONTAINER_LENGTH as i16;
            t[0x99] = 0x1A;
            t[0xBA] = 0x06;
            t[0xF3] = WORLD_ITEM_STYGIAN_ABYSS_LENGTH as i16;
            t[0xF1] = -1;
            t[0xF2] = -1;
        }

        if version >= ClientVersion::CV_70180 {
            t[0x00] = CREATE_CHARACTER_EXTENDED_LENGTH as i16;
        } else {
            t[0x00] = CREATE_CHARACTER_LENGTH as i16;
        }

        if version >= ClientVersion::CV_706400 {
            t[0xFA] = 0x01;
            t[0xFB] = 0x02;
        }

        if version >= ClientVersion::CV_7010400 {
            t[0xD5] = 0x09;
            t[0xFD] = 0x02;
        }

        Self { entries: t }
    }

    /// This table with the UOHD v1 lengths for packets sent from `side`. `0x22` differs by
    /// side: the server's ack grows to five bytes, the client's resync stays three.
    #[must_use]
    pub fn with_uohd(mut self, side: WireSide) -> Self {
        let t = &mut self.entries;
        match side {
            WireSide::FromClient => {
                t[0x02] = MOVE_REQUEST_FINE_LENGTH as i16;
                if t[0x08] == DROP_REQUEST_GRID_LENGTH as i16 {
                    t[0x08] = DROP_REQUEST_FINE_LENGTH as i16;
                }
            }
            WireSide::FromServer => {
                t[0x20] = DRAW_GAME_PLAYER_FINE_LENGTH as i16;
                t[0x21] = MOVE_REJECT_FINE_LENGTH as i16;
                t[0x22] = MOVE_ACK_FINE_LENGTH as i16;
                t[0x77] = MOBILE_MOVING_FINE_LENGTH as i16;
                if t[0xF3] == WORLD_ITEM_HIGH_SEAS_LENGTH as i16 {
                    t[0xF3] = WORLD_ITEM_FINE_LENGTH as i16;
                }
            }
        }
        self
    }

    /// Looks up the framing rule for `packet_id`.
    #[must_use]
    pub const fn get(&self, packet_id: u8) -> PacketLength {
        let raw = self.entries[packet_id as usize];
        if raw < 0 {
            PacketLength::Dynamic
        } else {
            PacketLength::Fixed(raw as usize)
        }
    }
}

impl Default for PacketLengthTable {
    fn default() -> Self {
        Self::for_version(ClientVersion::DEFAULT_CLASSIC_UO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uohd_lengths_match_guo_per_side() {
        // GUO `PacketsTable.GetPacketLength` with `UsesUohdProtocol`; its resync `0x22` is 3.
        let modern = PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO);
        let client = modern.clone().with_uohd(WireSide::FromClient);
        assert_eq!(client.get(0x02), PacketLength::Fixed(9));
        assert_eq!(client.get(0x08), PacketLength::Fixed(17));
        assert_eq!(client.get(0x22), PacketLength::Fixed(3));
        assert_eq!(client.get(0x20), modern.get(0x20));
        let server = modern.clone().with_uohd(WireSide::FromServer);
        for (id, len) in [(0x20, 22), (0x21, 11), (0x22, 5), (0x77, 20), (0xF3, 31)] {
            assert_eq!(server.get(id), PacketLength::Fixed(len), "0x{id:02X}");
        }
        assert_eq!(server.get(0x02), PacketLength::Fixed(7));
        assert_eq!(server.get(0x78), PacketLength::Dynamic);
    }

    #[test]
    fn calibrated_packet_lengths_match_classicuo() {
        let modern = PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO);
        assert_eq!(modern.get(0xEF), PacketLength::Fixed(21));
        assert_eq!(modern.get(0x80), PacketLength::Fixed(62));
        assert_eq!(modern.get(0x91), PacketLength::Fixed(65));
        assert_eq!(modern.get(0x8C), PacketLength::Fixed(11));
        assert_eq!(modern.get(0xB9), PacketLength::Fixed(5));
        assert_eq!(modern.get(0xA8), PacketLength::Dynamic);
        assert_eq!(modern.get(0xA9), PacketLength::Dynamic);
        assert_eq!(modern.get(0xAD), PacketLength::Dynamic);
        assert_eq!(modern.get(0xAE), PacketLength::Dynamic);
        assert_eq!(modern.get(0x02), PacketLength::Fixed(7));
        assert_eq!(modern.get(0x22), PacketLength::Fixed(3));
        assert_eq!(modern.get(0x21), PacketLength::Fixed(8));
        assert_eq!(modern.get(0x55), PacketLength::Fixed(1));
        assert_eq!(modern.get(0x00), PacketLength::Fixed(106));

        let pre_60142 = PacketLengthTable::for_version(ClientVersion::CV_6050);
        assert_eq!(pre_60142.get(0xB9), PacketLength::Fixed(3));
        assert_eq!(pre_60142.get(0x00), PacketLength::Fixed(104));
        assert_eq!(pre_60142.get(0xF3), PacketLength::Fixed(24));
    }

    #[test]
    fn dual_layout_constants_match_the_calibrated_table() {
        let legacy = PacketLengthTable::for_version(ClientVersion::new(5, 0, 0, 0));
        assert_eq!(
            legacy.get(0x00),
            PacketLength::Fixed(CREATE_CHARACTER_LENGTH)
        );
        assert_eq!(legacy.get(0x08), PacketLength::Fixed(DROP_REQUEST_LENGTH));
        assert_eq!(
            legacy.get(0x25),
            PacketLength::Fixed(ADD_ITEM_TO_CONTAINER_LENGTH)
        );
        assert_eq!(legacy.get(0x24), PacketLength::Fixed(OPEN_CONTAINER_LENGTH));
        assert_eq!(
            legacy.get(0xF3),
            PacketLength::Fixed(WORLD_ITEM_STYGIAN_ABYSS_LENGTH)
        );

        let modern = PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO);
        assert_eq!(
            modern.get(0x00),
            PacketLength::Fixed(CREATE_CHARACTER_EXTENDED_LENGTH)
        );
        assert_eq!(
            modern.get(0xF8),
            PacketLength::Fixed(CREATE_CHARACTER_EXTENDED_LENGTH)
        );
        assert_eq!(
            modern.get(0x08),
            PacketLength::Fixed(DROP_REQUEST_GRID_LENGTH)
        );
        assert_eq!(
            modern.get(0x25),
            PacketLength::Fixed(ADD_ITEM_TO_CONTAINER_GRID_LENGTH)
        );
        assert_eq!(
            modern.get(0x24),
            PacketLength::Fixed(OPEN_CONTAINER_HIGH_SEAS_LENGTH)
        );
        assert_eq!(
            modern.get(0xF3),
            PacketLength::Fixed(WORLD_ITEM_HIGH_SEAS_LENGTH)
        );

        let sa = PacketLengthTable::for_version(ClientVersion::CV_7000);
        assert_eq!(
            sa.get(0xF3),
            PacketLength::Fixed(WORLD_ITEM_STYGIAN_ABYSS_LENGTH)
        );
        assert_eq!(sa.get(0x24), PacketLength::Fixed(OPEN_CONTAINER_LENGTH));

        // IDs promoted to typed packets by `uo-protocol` keep their framing class.
        assert_eq!(modern.get(0x06), PacketLength::Fixed(5));
        assert_eq!(modern.get(0x07), PacketLength::Fixed(7));
        assert_eq!(modern.get(0x78), PacketLength::Dynamic);
        assert_eq!(modern.get(0x11), PacketLength::Dynamic);
        assert_eq!(modern.get(0x3A), PacketLength::Dynamic);
        assert_eq!(modern.get(0x17), PacketLength::Dynamic);
        assert_eq!(modern.get(0x3C), PacketLength::Dynamic);
        assert_eq!(modern.get(0x1A), PacketLength::Dynamic);
    }
}
