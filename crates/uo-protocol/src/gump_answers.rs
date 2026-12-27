//! `0xB1` (dynamic): what a player answered a gump with (RFC-0028): the button, the switches that
//! are on and the texts it typed.

use uo_types::Serial;

use crate::codec::{PacketReader, PacketWriter, ProtocolError};
use crate::packets::{ClientPacket, GumpTextEntry};

/// Reads a `0xB1` after its id. Counts are checked against what is left of the frame before
/// anything is allocated, so a forged count cannot make the server reserve gigabytes.
pub(crate) fn decode_gump_response(
    r: &mut PacketReader<'_>,
) -> Result<ClientPacket, ProtocolError> {
    let _len = r.read_u16_be()?;
    let serial = r.read_serial()?;
    let gump_id = r.read_u32_be()?;
    let button = r.read_u32_be()?;
    let switch_count = r.read_u32_be()?;
    let switch_count = usize::try_from(switch_count)
        .ok()
        .filter(|&n| n <= r.remaining() / 4)
        .ok_or(ProtocolError::FieldOutOfRange {
            field: "0xB1 switch count",
            value: switch_count,
        })?;
    let mut switches = Vec::with_capacity(switch_count);
    for _ in 0..switch_count {
        switches.push(r.read_u32_be()?);
    }
    let text_count = r.read_u32_be()?;
    let text_count = usize::try_from(text_count)
        .ok()
        .filter(|&n| n <= r.remaining() / 4)
        .ok_or(ProtocolError::FieldOutOfRange {
            field: "0xB1 text count",
            value: text_count,
        })?;
    let mut texts = Vec::with_capacity(text_count);
    for _ in 0..text_count {
        let id = r.read_u16_be()?;
        let chars = usize::from(r.read_u16_be()?);
        let bytes = r.read_bytes(chars * 2)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_be_bytes(pair))
            .collect();
        texts.push(GumpTextEntry {
            id,
            text: String::from_utf16_lossy(&units),
        });
    }
    Ok(ClientPacket::GumpResponse {
        serial,
        gump_id,
        button,
        switches,
        texts,
    })
}

/// Encodes a [`ClientPacket::GumpResponse`].
pub(crate) fn encode_gump_response(
    serial: Serial,
    gump_id: u32,
    button: u32,
    switches: &[u32],
    texts: &[GumpTextEntry],
) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xB1, 23 + switches.len() * 4);
    w.write_serial(serial);
    w.write_u32_be(gump_id);
    w.write_u32_be(button);
    w.write_u32_be(switches.len() as u32);
    for switch in switches {
        w.write_u32_be(*switch);
    }
    w.write_u32_be(texts.len() as u32);
    for entry in texts {
        let units: Vec<u16> = entry.text.encode_utf16().collect();
        let len = u16::try_from(units.len()).map_err(|_| ProtocolError::FieldOutOfRange {
            field: "0xB1 text length",
            value: units.len() as u32,
        })?;
        w.write_u16_be(entry.id);
        w.write_u16_be(len);
        for unit in units {
            w.write_u16_be(unit);
        }
    }
    w.finish()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{decode_client_packet, encode_client_packet};

    #[test]
    fn a_gump_answer_carries_its_button_switches_and_texts() {
        // ClassicUO's Send_GumpResponse: two switches on and one text entry "Hi".
        let wire = [
            0xB1, 0x00, 0x27, // id and length
            0x00, 0x00, 0x00, 0x01, // serial
            0x00, 0x00, 0x01, 0x2C, // gump id
            0x00, 0x00, 0x00, 0x05, // button
            0x00, 0x00, 0x00, 0x02, // switch count
            0x00, 0x00, 0x00, 0x0A, 0x00, 0x00, 0x00, 0x0B, // switches
            0x00, 0x00, 0x00, 0x01, // text count
            0x00, 0x03, 0x00, 0x02, 0x00, 0x48, 0x00, 0x69, // id 3, two units, "Hi"
        ];
        assert_eq!(
            usize::from(u16::from_be_bytes([wire[1], wire[2]])),
            wire.len()
        );
        let answer = ClientPacket::GumpResponse {
            serial: Serial(1),
            gump_id: 300,
            button: 5,
            switches: vec![10, 11],
            texts: vec![GumpTextEntry {
                id: 3,
                text: "Hi".to_string(),
            }],
        };
        assert_eq!(decode_client_packet(&wire), Ok(answer.clone()));
        assert_eq!(encode_client_packet(&answer).expect("encode"), wire);

        let closed = ClientPacket::GumpResponse {
            serial: Serial(1),
            gump_id: 300,
            button: 0,
            switches: Vec::new(),
            texts: Vec::new(),
        };
        let closed_wire = encode_client_packet(&closed).expect("encode closed");
        assert_eq!(closed_wire.len(), 23);
        assert_eq!(decode_client_packet(&closed_wire), Ok(closed));

        for cut in 1..wire.len() {
            assert!(
                decode_client_packet(&wire[..cut]).is_err(),
                "0xB1 cut {cut}"
            );
        }
        let mut too_many = wire;
        too_many[18] = 0x09;
        assert!(
            decode_client_packet(&too_many).is_err(),
            "more switches than the frame holds"
        );
    }

    #[test]
    fn a_gump_answer_0xb1_round_trips_and_refuses_forged_counts() {
        let answer = ClientPacket::GumpResponse {
            serial: Serial::new(0x7FFE_0001),
            gump_id: 0x4D47,
            button: 1,
            switches: vec![102],
            texts: vec![GumpTextEntry {
                id: 3,
                text: "Yew".to_string(),
            }],
        };
        let wire = encode_client_packet(&answer).expect("encode");
        assert_eq!(
            wire,
            vec![
                0xB1, 0x00, 0x25, 0x7F, 0xFE, 0x00, 0x01, 0x00, 0x00, 0x4D, 0x47, 0x00, 0x00, 0x00,
                0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x66, 0x00, 0x00, 0x00, 0x01, 0x00,
                0x03, 0x00, 0x03, 0x00, b'Y', 0x00, b'e', 0x00, b'w',
            ]
        );
        assert_eq!(decode_client_packet(&wire).expect("decode"), answer);

        // A count of four billion switches in a 23-byte frame.
        let forged = [
            0xB1, 0x00, 0x17, 0x7F, 0xFE, 0x00, 0x01, 0x00, 0x00, 0x4D, 0x47, 0x00, 0x00, 0x00,
            0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00,
        ];
        assert!(decode_client_packet(&forged).is_err());
    }
}
