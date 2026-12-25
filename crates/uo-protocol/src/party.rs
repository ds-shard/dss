//! What a player and the server say about a party: `0xBF` sub `0x06`, both ways (RFC-0030 §3).

use uo_types::Serial;

use crate::codec::{PacketReader, PacketWriter, ProtocolError};
use crate::packets::ServerPacket;

/// `0xBF` subcommand of everything about parties (`0x06`), both ways.
pub const PARTY_SUBCOMMAND: u16 = 0x0006;
/// Party command: add a member (from a client), or the member list (from the server).
const PARTY_ADD: u8 = 0x01;
/// Party command: remove a member, both ways.
const PARTY_REMOVE: u8 = 0x02;
/// Party command: a private message to one member, both ways.
const PARTY_TELL: u8 = 0x03;
/// Party command: a message to the whole party, both ways.
const PARTY_SAY: u8 = 0x04;
/// Party command from a client: whether members may loot its corpse.
const PARTY_CAN_LOOT: u8 = 0x06;
/// Party command from the server: an invitation from a leader.
const PARTY_INVITE: u8 = 0x07;
/// Party command from a client: accepts a leader's invitation.
const PARTY_ACCEPT: u8 = 0x08;
/// Party command from a client: declines a leader's invitation.
const PARTY_DECLINE: u8 = 0x09;

/// What a player asks of its party (`0xBF` sub `0x06` from the client, RFC-0030 §3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartyRequest {
    /// Command `1`: add a member. ClassicUO sends no one (a zero serial): the server asks
    /// for a target.
    Add,
    /// Command `2`: remove `0` (the player itself, leaving) or another member.
    Remove(Serial),
    /// Command `3`: a private message to one member.
    Tell {
        /// The member.
        to: Serial,
        /// What it says.
        text: String,
    },
    /// Command `4`: a message to the whole party.
    Say(String),
    /// Command `6`: whether party members may loot the player's corpse.
    CanLoot(bool),
    /// Command `8`: accepts the invitation of `leader`.
    Accept(Serial),
    /// Command `9`: declines the invitation of `leader`.
    Decline(Serial),
}

/// Reads what the server tells a client about its party, after the `0xBF` subcommand.
pub(crate) fn decode_news(r: &mut PacketReader<'_>) -> Result<ServerPacket, ProtocolError> {
    let command = r.read_u8()?;
    match command {
        PARTY_ADD => {
            let count = r.read_u8()?;
            let members = (0..count)
                .map(|_| r.read_serial())
                .collect::<Result<_, _>>()?;
            Ok(ServerPacket::PartyMembers { members })
        }
        PARTY_REMOVE => {
            let count = r.read_u8()?;
            let removed = r.read_serial()?;
            let members = (0..count)
                .map(|_| r.read_serial())
                .collect::<Result<_, _>>()?;
            Ok(ServerPacket::PartyRemoved { removed, members })
        }
        PARTY_TELL | PARTY_SAY => Ok(ServerPacket::PartyText {
            from: r.read_serial()?,
            text: r.read_utf16_be_null(),
            private: command == PARTY_TELL,
        }),
        PARTY_INVITE => Ok(ServerPacket::PartyInvite {
            leader: r.read_serial()?,
        }),
        _ => Err(ProtocolError::FieldOutOfRange {
            field: "0xBF 0x06 party command",
            value: u32::from(command),
        }),
    }
}

/// The member count byte of a party list.
fn count(len: usize) -> Result<u8, ProtocolError> {
    u8::try_from(len).map_err(|_| ProtocolError::FieldOutOfRange {
        field: "0xBF 0x06 party size",
        value: u32::try_from(len).unwrap_or(u32::MAX),
    })
}

/// Reads a party request after its `0xBF` subcommand.
pub(crate) fn decode_request(r: &mut PacketReader<'_>) -> Result<PartyRequest, ProtocolError> {
    let command = r.read_u8()?;
    Ok(match command {
        PARTY_ADD => {
            // ClassicUO sends a serial, always zero; older clients may send nothing.
            if r.remaining() >= 4 {
                let _ = r.read_serial()?;
            }
            PartyRequest::Add
        }
        PARTY_REMOVE => PartyRequest::Remove(r.read_serial()?),
        PARTY_TELL => PartyRequest::Tell {
            to: r.read_serial()?,
            text: r.read_utf16_be_null(),
        },
        PARTY_SAY => PartyRequest::Say(r.read_utf16_be_null()),
        PARTY_CAN_LOOT => PartyRequest::CanLoot(r.read_u8()? != 0),
        PARTY_ACCEPT => PartyRequest::Accept(r.read_serial()?),
        PARTY_DECLINE => PartyRequest::Decline(r.read_serial()?),
        _ => {
            return Err(ProtocolError::FieldOutOfRange {
                field: "0xBF 0x06 party command",
                value: u32::from(command),
            });
        }
    })
}

/// Encodes what a player asks of its party.
pub(crate) fn encode_request(request: &PartyRequest) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 16);
    w.write_u16_be(PARTY_SUBCOMMAND);
    match request {
        PartyRequest::Add => {
            w.write_u8(PARTY_ADD);
            w.write_serial(Serial::ZERO);
        }
        PartyRequest::Remove(member) => {
            w.write_u8(PARTY_REMOVE);
            w.write_serial(*member);
        }
        PartyRequest::Tell { to, text } => {
            w.write_u8(PARTY_TELL);
            w.write_serial(*to);
            w.write_utf16_be_null(text);
        }
        PartyRequest::Say(text) => {
            w.write_u8(PARTY_SAY);
            w.write_utf16_be_null(text);
        }
        PartyRequest::CanLoot(can) => {
            w.write_u8(PARTY_CAN_LOOT);
            w.write_u8(u8::from(*can));
        }
        PartyRequest::Accept(leader) => {
            w.write_u8(PARTY_ACCEPT);
            w.write_serial(*leader);
        }
        PartyRequest::Decline(leader) => {
            w.write_u8(PARTY_DECLINE);
            w.write_serial(*leader);
        }
    }
    w.finish()
}

/// Encodes the member list of a party.
pub(crate) fn encode_members(members: &[Serial]) -> Result<Vec<u8>, ProtocolError> {
    let count = count(members.len())?;
    let mut w = PacketWriter::dynamic(0xBF, 7 + members.len() * 4);
    w.write_u16_be(PARTY_SUBCOMMAND);
    w.write_u8(PARTY_ADD);
    w.write_u8(count);
    for &member in members {
        w.write_serial(member);
    }
    w.finish()
}

/// Encodes who left a party, and who is still in it.
pub(crate) fn encode_removed(
    removed: Serial,
    members: &[Serial],
) -> Result<Vec<u8>, ProtocolError> {
    let count = count(members.len())?;
    let mut w = PacketWriter::dynamic(0xBF, 11 + members.len() * 4);
    w.write_u16_be(PARTY_SUBCOMMAND);
    w.write_u8(PARTY_REMOVE);
    w.write_u8(count);
    w.write_serial(removed);
    for &member in members {
        w.write_serial(member);
    }
    w.finish()
}

/// Encodes what a member says to the party, or in private.
pub(crate) fn encode_text(
    from: Serial,
    text: &str,
    private: bool,
) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 12 + text.len() * 2);
    w.write_u16_be(PARTY_SUBCOMMAND);
    w.write_u8(if private { PARTY_TELL } else { PARTY_SAY });
    w.write_serial(from);
    w.write_utf16_be_null(text);
    w.finish()
}

/// Encodes an invitation from `leader`.
pub(crate) fn encode_invite(leader: Serial) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 10);
    w.write_u16_be(PARTY_SUBCOMMAND);
    w.write_u8(PARTY_INVITE);
    w.write_serial(leader);
    w.finish()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::ClientVersion;

    use super::*;
    use crate::{
        ClientPacket, decode_client_packet, decode_server_packet, encode_client_packet,
        encode_server_packet,
    };

    #[test]
    fn party_0xbf_0x06_both_ways() {
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        let (ann, bob) = (Serial::new(1), Serial::new(2));
        let list = ServerPacket::PartyMembers {
            members: vec![ann, bob],
        };
        let wire = encode_server_packet(&list).expect("encode member list");
        assert_eq!(
            wire,
            [0xBF, 0, 15, 0, 6, 1, 2, 0, 0, 0, 1, 0, 0, 0, 2],
            "ModernUO PartyMemberList"
        );
        assert_eq!(decode_server_packet(&wire, version), Ok(list));
        let removed = ServerPacket::PartyRemoved {
            removed: bob,
            members: vec![ann],
        };
        let wire = encode_server_packet(&removed).expect("encode remove");
        assert_eq!(wire.len(), 11 + 4);
        assert_eq!(decode_server_packet(&wire, version), Ok(removed));
        let text = ServerPacket::PartyText {
            from: ann,
            text: "hi".to_string(),
            private: false,
        };
        let wire = encode_server_packet(&text).expect("encode text");
        assert_eq!(wire.len(), 12 + 4);
        assert_eq!(&wire[5..10], &[4, 0, 0, 0, 1]);
        assert_eq!(decode_server_packet(&wire, version), Ok(text));
        let invite = ServerPacket::PartyInvite { leader: ann };
        let wire = encode_server_packet(&invite).expect("encode invite");
        assert_eq!(wire, [0xBF, 0, 10, 0, 6, 7, 0, 0, 0, 1]);
        assert_eq!(decode_server_packet(&wire, version), Ok(invite));

        for request in [
            PartyRequest::Add,
            PartyRequest::Remove(bob),
            PartyRequest::Tell {
                to: bob,
                text: "psst".to_string(),
            },
            PartyRequest::Say("all of you".to_string()),
            PartyRequest::CanLoot(true),
            PartyRequest::Accept(ann),
            PartyRequest::Decline(ann),
        ] {
            let packet = ClientPacket::Party(request);
            let wire = encode_client_packet(&packet).expect("encode party request");
            assert_eq!(decode_client_packet(&wire), Ok(packet));
        }
        // ClassicUO's Send_PartyInviteRequest: command 1 and a zero serial.
        assert_eq!(
            decode_client_packet(&[0xBF, 0, 10, 0, 6, 1, 0, 0, 0, 0]),
            Ok(ClientPacket::Party(PartyRequest::Add))
        );
        assert!(decode_client_packet(&[0xBF, 0, 6, 0, 6, 0x0B]).is_err());
    }
}
