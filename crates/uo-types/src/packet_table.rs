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
            t[0x08] = 0x0F;
            t[0x25] = 0x15;
        } else {
            t[0x08] = 0x0E;
            t[0x25] = 0x14;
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
            t[0x24] = 0x09;
            t[0x99] = 0x1E;
            t[0xBA] = 0x0A;
            t[0xF3] = 0x1A;
            t[0xF1] = 0x09;
            t[0xF2] = 0x19;
        } else {
            t[0x24] = 0x07;
            t[0x99] = 0x1A;
            t[0xBA] = 0x06;
            t[0xF3] = 0x18;
            t[0xF1] = -1;
            t[0xF2] = -1;
        }

        if version >= ClientVersion::CV_70180 {
            t[0x00] = 0x6A;
        } else {
            t[0x00] = 0x68;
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
}
