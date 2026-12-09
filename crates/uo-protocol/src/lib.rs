//! Safe, bounds-checked Ultima Online binary packet codec.
//!
//! All wire layouts are verified against ClassicUO and ModernUO (see `docs/rfcs/0002-uo-network-protocol-quirks.md`).

pub mod codec;
pub mod packets;

pub use codec::{PacketReader, PacketWriter, ProtocolError};
pub use packets::{
    CharacterSlot, CityEntry, ClientPacket, LoginRejectReason, ServerPacket, ShardEntry,
    decode_client_packet, decode_server_packet, encode_client_packet, encode_server_packet,
};
