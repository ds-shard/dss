//! Safe, bounds-checked Ultima Online binary packet codec.
//!
//! All wire layouts are verified against ClassicUO and ModernUO (see `docs/rfcs/0002-uo-network-protocol-quirks.md`).

pub mod codec;
mod effects;
mod messages;
pub mod packets;
mod shard_ext;

pub use codec::{PacketReader, PacketWriter, ProtocolError};
pub use effects::{EffectKind, VisualEffect};
pub use messages::LocalizedMessage;
pub use packets::{
    CharacterCreation, CharacterSlot, CityEntry, ClientPacket, ContainedItem,
    DeleteCharacterRefusal, GroundItem, HEALTHBAR_POISON, HEALTHBAR_YELLOW, LiftRejectReason,
    LoginPopup, LoginRejectReason, MobileItem, PARTY_SUBCOMMAND, PartyRequest, ServerPacket,
    ShardEntry, SkillEntry, StatusDetails, StatusRequest, TARGET_CANCEL_FLAGS, TARGET_GROUND,
    TARGET_OBJECT, TEXT_COMMAND_USE_SKILL, TargetFlags, TradeAction, VendorSellOffer, VendorWare,
    WorldItemLayout, decode_client_packet, decode_server_packet, encode_client_packet,
    encode_server_packet,
};
