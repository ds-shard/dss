//! `0x75` (35 bytes): the player types a new name on the health bar of a pet (RFC-0032 §6).
//!
//! The client offers it for a mobile whose last `0x11` said `can_rename`. The name is ASCII,
//! 30 bytes padded with NULs; the client writes `?` for a letter that is not.

use uo_types::Serial;

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// Bytes of the name in a `0x75`.
const NAME_WIDTH: usize = 30;

/// What a player would call `serial`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRequest {
    /// The mobile named.
    pub serial: Serial,
    /// The name as typed.
    pub name: String,
}

/// Encodes a `0x75`.
pub(crate) fn encode_rename(asked: &RenameRequest) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::fixed(0x75, 35);
    w.write_serial(asked.serial);
    w.write_latin1_fixed(&asked.name, NAME_WIDTH);
    w.finish()
}

/// Decodes a `0x75`, after its id.
pub(crate) fn decode_rename(r: &mut PacketReader<'_>) -> Result<RenameRequest, ProtocolError> {
    Ok(RenameRequest {
        serial: r.read_serial()?,
        name: r.read_latin1_fixed(NAME_WIDTH)?,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{ClientPacket, decode_client_packet, encode_client_packet};

    #[test]
    fn a_rename_roundtrips_and_a_cut_one_errs() {
        let asked = ClientPacket::RenameRequest(RenameRequest {
            serial: Serial::new(0x24),
            name: "Biscuit".to_string(),
        });
        let wire = encode_client_packet(&asked).expect("encode");
        assert_eq!(wire.len(), 35);
        assert_eq!(wire[..12], *b"\x75\x00\x00\x00\x24Biscuit");
        assert!(wire[12..].iter().all(|&byte| byte == 0));
        assert_eq!(decode_client_packet(&wire), Ok(asked));
        for cut in 1..wire.len() {
            assert!(decode_client_packet(&wire[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn a_name_that_fills_the_field_needs_no_nul() {
        let mut wire = vec![0x75, 0, 0, 0, 0x24];
        wire.extend([b'A'; NAME_WIDTH]);
        let Ok(ClientPacket::RenameRequest(asked)) = decode_client_packet(&wire) else {
            panic!("a rename");
        };
        assert_eq!(asked.name, "A".repeat(NAME_WIDTH));
    }
}
