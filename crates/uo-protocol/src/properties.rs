//! `0xD6`, tooltips (RFC-0010 §3): the client asks for those of what its player points at, and the
//! server answers each with its lines, the name first.
//!
//! A line on the wire is the number of a text the client has, with what to put in it. The shard
//! writes its own words, so every line is [`ANY_TEXT`], a text that is nothing but its argument.
//! The client reads what it is given as markup and as arguments, so [`plain`] takes out of a line
//! whatever it would read as either.

use uo_types::Serial;

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// The client's text `~1_NOTHING~`.
const ANY_TEXT: u32 = 1_042_971;

/// Most tooltips one `0xD6` asks for. `dss-client` asks for 15 and leaves the rest to its next.
pub const PROPERTIES_MAX_ASKED: usize = 64;

/// The tooltip of an item or a mobile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Properties {
    /// Whose it is.
    pub serial: Serial,
    /// Which version of it: the client draws a tooltip it shows again when this changes.
    pub revision: u32,
    /// Its lines, the name first. With none, the client shows no tooltip, and does not ask again.
    pub lines: Vec<String>,
}

/// `line` without what the client would not show as it is written: `<` and `>`, which open and
/// close markup, a tab, which ends an argument, a `#` it begins with, which names another text, and
/// line breaks and the like.
fn plain(line: &str) -> String {
    let line = line.trim_start_matches(|c: char| c == '#' || c.is_whitespace());
    line.chars()
        .filter(|c| !matches!(c, '<' | '>') && !c.is_control())
        .collect()
}

/// Encodes what a client asks for.
pub(crate) fn encode_request(asked: &[Serial]) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xD6, 3 + asked.len() * 4);
    for &serial in asked {
        w.write_serial(serial);
    }
    w.finish()
}

/// Reads what a client asks for, after the packet's id.
pub(crate) fn decode_request(r: &mut PacketReader<'_>) -> Result<Vec<Serial>, ProtocolError> {
    let _len = r.read_u16_be()?;
    let asked = r.remaining() / 4;
    if asked > PROPERTIES_MAX_ASKED {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xD6 tooltips asked for",
            value: u32::try_from(asked).unwrap_or(u32::MAX),
        });
    }
    let mut serials = Vec::with_capacity(asked);
    while r.remaining() > 0 {
        serials.push(r.read_serial()?);
    }
    Ok(serials)
}

/// Encodes a tooltip.
pub(crate) fn encode(tooltip: &Properties) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xD6, 19);
    w.write_u16_be(1);
    w.write_serial(tooltip.serial);
    w.write_u16_be(0);
    w.write_u32_be(tooltip.revision);
    for line in &tooltip.lines {
        // Little-endian, unlike the text of speech.
        let text: Vec<u8> = plain(line)
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let length = u16::try_from(text.len()).map_err(|_| ProtocolError::FieldOutOfRange {
            field: "0xD6 line length",
            value: u32::try_from(text.len()).unwrap_or(u32::MAX),
        })?;
        w.write_u32_be(ANY_TEXT);
        w.write_u16_be(length);
        w.write_bytes(&text);
    }
    w.write_u32_be(0);
    w.finish()
}

/// Reads a tooltip as the shard writes them, after the packet's id.
pub(crate) fn decode(r: &mut PacketReader<'_>) -> Result<Properties, ProtocolError> {
    let _len = r.read_u16_be()?;
    let _one = r.read_u16_be()?;
    let serial = r.read_serial()?;
    let _zero = r.read_u16_be()?;
    let revision = r.read_u32_be()?;
    let mut lines = Vec::new();
    loop {
        match r.read_u32_be()? {
            0 => break,
            ANY_TEXT => {}
            other => {
                return Err(ProtocolError::FieldOutOfRange {
                    field: "0xD6 text number",
                    value: other,
                });
            }
        }
        let length = usize::from(r.read_u16_be()?);
        let units: Vec<u16> = r
            .read_bytes(length)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .collect();
        lines.push(String::from_utf16_lossy(&units));
    }
    Ok(Properties {
        serial,
        revision,
        lines,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::ClientVersion;

    use super::*;
    use crate::{
        ClientPacket, ServerPacket, decode_client_packet, decode_server_packet,
        encode_client_packet, encode_server_packet,
    };

    const VERSION: ClientVersion = ClientVersion::DEFAULT_CLASSIC_UO;

    fn tooltip(lines: &[&str]) -> ServerPacket {
        ServerPacket::Properties(Properties {
            serial: Serial::new(0x4000_0001),
            revision: 0x0102_0304,
            lines: lines.iter().map(ToString::to_string).collect(),
        })
    }

    #[test]
    fn a_tooltip_is_written_as_the_client_reads_it() {
        let packet = tooltip(&["é", "ok"]);
        let wire = encode_server_packet(&packet).expect("encode");
        assert_eq!(
            wire,
            [
                0xD6, 0x00, 0x25, 0x00, 0x01, 0x40, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x02, 0x03,
                0x04, // the head, up to the revision
                0x00, 0x0F, 0xEA, 0x1B, 0x00, 0x02, 0xE9, 0x00, // "é", little-endian
                0x00, 0x0F, 0xEA, 0x1B, 0x00, 0x04, b'o', 0x00, b'k', 0x00, // "ok"
                0x00, 0x00, 0x00, 0x00, // the end
            ]
        );
        assert_eq!(decode_server_packet(&wire, VERSION), Ok(packet));
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], VERSION).is_err(),
                "{cut}"
            );
        }
        let nothing = tooltip(&[]);
        let wire = encode_server_packet(&nothing).expect("encode");
        assert_eq!(wire.len(), 19);
        assert_eq!(decode_server_packet(&wire, VERSION), Ok(nothing));
    }

    #[test]
    fn nothing_in_a_line_is_read_as_more_than_words() {
        for (written, shown) in [
            ("<basefont color=#FF0000>Ann", "basefont color=#FF0000Ann"),
            ("#1042971", "1042971"),
            ("  # #5", "5"),
            ("Ann\tBob\r\n", "AnnBob"),
            ("wood & iron ~ 5%", "wood & iron ~ 5%"),
        ] {
            let wire = encode_server_packet(&tooltip(&[written])).expect("encode");
            assert_eq!(decode_server_packet(&wire, VERSION), Ok(tooltip(&[shown])));
        }
    }

    #[test]
    fn a_client_asks_for_several_at_once() {
        let packet =
            ClientPacket::PropertiesRequest(vec![Serial::new(0x0102), Serial::new(0x4000_0003)]);
        let wire = encode_client_packet(&packet).expect("encode");
        assert_eq!(wire, [0xD6, 0, 11, 0, 0, 1, 2, 0x40, 0, 0, 3]);
        assert_eq!(decode_client_packet(&wire), Ok(packet));
        assert!(decode_client_packet(&wire[..9]).is_err(), "half a serial");
        let most = vec![Serial::new(1); PROPERTIES_MAX_ASKED];
        let wire = encode_client_packet(&ClientPacket::PropertiesRequest(most)).expect("encode");
        assert!(decode_client_packet(&wire).is_ok());
        let more = vec![Serial::new(1); PROPERTIES_MAX_ASKED + 1];
        let wire = encode_client_packet(&ClientPacket::PropertiesRequest(more)).expect("encode");
        assert!(decode_client_packet(&wire).is_err());
    }
}
