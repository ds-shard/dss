//! Localized message wire packet: `0xC1` (dynamic), a cliloc number the client looks up in its
//! own `Cliloc.enu`, so the text is the client's, in the client's language.
//!
//! Verified against ModernUO `MessageLocalized` (`OutgoingMessagePackets.cs`) and ClassicUO
//! `PacketHandlers.DisplayClilocString`: serial, graphic, type, hue, font, cliloc number, a
//! 30-byte ASCII name, then the arguments as **Little-Endian** UTF-16 ending in a `0` unit
//! (`\t` between arguments).

use uo_types::Serial;

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// Bytes of `0xC1` before its arguments: id, length, serial, graphic, type, hue, font, number,
/// name.
const HEADER_LENGTH: usize = 1 + 2 + 4 + 2 + 1 + 2 + 2 + 4 + 30;

/// `0xC1` (dynamic): a cliloc message over `serial` (a mobile or an item), or a system message
/// when `serial` is [`Serial::MINUS_ONE`] and `graphic` is `0xFFFF`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedMessage {
    /// What the text appears over ([`Serial::MINUS_ONE`] for the system line).
    pub serial: Serial,
    /// The speaker's body or item graphic (`0xFFFF` for the system line).
    pub graphic: u16,
    /// Message type (`0x00` regular, `0x06` label).
    pub msg_type: u8,
    /// Text hue (`0x03B2` default gray).
    pub hue: u16,
    /// Font (`0x0003` default).
    pub font: u16,
    /// The cliloc number.
    pub number: u32,
    /// The speaker's name (30 bytes, ASCII).
    pub name: String,
    /// The cliloc's arguments, `\t` between them; empty for none.
    pub args: String,
}

impl LocalizedMessage {
    /// A regular message in the default hue and font, shown over `serial`.
    #[must_use]
    pub fn over(serial: Serial, graphic: u16, name: &str, number: u32) -> Self {
        Self {
            serial,
            graphic,
            msg_type: 0x00,
            hue: 0x03B2,
            font: 0x0003,
            number,
            name: name.to_owned(),
            args: String::new(),
        }
    }

    /// A line in the player's system messages, from nobody.
    #[must_use]
    pub fn system(number: u32) -> Self {
        Self::over(Serial::MINUS_ONE, 0xFFFF, "System", number)
    }
}

/// Encodes `0xC1`.
pub(crate) fn encode_localized_message(
    message: &LocalizedMessage,
) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xC1, HEADER_LENGTH + 2 * message.args.len() + 2);
    w.write_serial(message.serial);
    w.write_u16_be(message.graphic);
    w.write_u8(message.msg_type);
    w.write_u16_be(message.hue);
    w.write_u16_be(message.font);
    w.write_u32_be(message.number);
    w.write_latin1_fixed(&message.name, 30);
    for unit in message.args.encode_utf16() {
        w.write_bytes(&unit.to_le_bytes());
    }
    w.write_bytes(&[0, 0]);
    w.finish()
}

/// Decodes `0xC1`, the reader just past the packet id.
pub(crate) fn decode_localized_message(
    r: &mut PacketReader<'_>,
) -> Result<LocalizedMessage, ProtocolError> {
    let _len = r.read_u16_be()?;
    let serial = r.read_serial()?;
    let graphic = r.read_u16_be()?;
    let msg_type = r.read_u8()?;
    let hue = r.read_u16_be()?;
    let font = r.read_u16_be()?;
    let number = r.read_u32_be()?;
    let name = r.read_latin1_fixed(30)?;
    let mut units = Vec::with_capacity(r.remaining() / 2);
    while r.remaining() >= 2 {
        let bytes = r.read_bytes(2)?;
        let unit = u16::from_le_bytes([bytes[0], bytes[1]]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    Ok(LocalizedMessage {
        serial,
        graphic,
        msg_type,
        hue,
        font,
        number,
        name,
        args: String::from_utf16_lossy(&units),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::{ClientVersion, Serial};

    use super::LocalizedMessage;
    use crate::{ProtocolError, ServerPacket, decode_server_packet, encode_server_packet};

    #[test]
    fn localized_message_round_trips_with_and_without_arguments() {
        let version = ClientVersion::new(7, 0, 18, 0);
        for args in ["", "Ann\t50"] {
            let mut message = LocalizedMessage::over(Serial(0x42), 0x0190, "Og", 1_038_045);
            message.args = args.to_owned();
            let packet = ServerPacket::LocalizedMessage(message);
            let bytes = encode_server_packet(&packet).expect("encode");
            assert_eq!(bytes[0], 0xC1);
            assert_eq!(
                usize::from(u16::from_be_bytes([bytes[1], bytes[2]])),
                bytes.len()
            );
            assert_eq!(
                decode_server_packet(&bytes, version).expect("decode"),
                packet
            );
        }
    }

    #[test]
    fn localized_message_layout_matches_classicuo() {
        let packet = ServerPacket::LocalizedMessage(LocalizedMessage::system(500_321));
        let bytes = encode_server_packet(&packet).expect("encode");
        // Header, then the number at byte 14, the name, and an empty Little-Endian argument.
        assert_eq!(bytes.len(), 50);
        assert_eq!(&bytes[3..7], &[0xFF; 4]);
        assert_eq!(&bytes[7..9], &[0xFF, 0xFF]);
        assert_eq!(&bytes[14..18], &500_321_u32.to_be_bytes());
        assert_eq!(&bytes[18..24], b"System");
        assert_eq!(&bytes[48..50], &[0, 0]);
    }

    #[test]
    fn localized_message_rejects_a_truncated_header() {
        let packet = ServerPacket::LocalizedMessage(LocalizedMessage::system(500_321));
        let version = ClientVersion::new(7, 0, 18, 0);
        let bytes = encode_server_packet(&packet).expect("encode");
        for cut in [3, 10, 20, 47] {
            assert!(matches!(
                decode_server_packet(&bytes[..cut], version),
                Err(ProtocolError::UnexpectedEof { .. })
            ));
        }
    }
}
