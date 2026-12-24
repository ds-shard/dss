//! Safe, bounds-checked Ultima Online binary packet codec.
//!
//! All wire layouts are verified against ClassicUO and ModernUO (see `docs/rfcs/0002-uo-network-protocol-quirks.md`).

pub mod codec;
mod effects;
mod live_map;
pub mod packets;
mod pet_names;
mod shard_ext;
mod skills_ext;

pub use codec::{PacketReader, PacketWriter, ProtocolError};
pub use effects::{EffectKind, VisualEffect};
pub use live_map::{
    LIVE_HASHES, LIVE_LAND_BYTES, LIVE_SHARD_NAME_MAX, LIVE_STATIC_BYTES, LiveMap, LiveMapSize,
    MapHashes,
};
pub use packets::{
    CharacterCreation, CharacterSlot, CityEntry, ClientPacket, ContainedItem,
    DeleteCharacterRefusal, GroundItem, HEALTHBAR_POISON, HEALTHBAR_YELLOW, LiftRejectReason,
    LoginPopup, LoginRejectReason, MobileItem, PARTY_SUBCOMMAND, PartyRequest, ServerPacket,
    ShardEntry, SkillEntry, StatusDetails, StatusRequest, TARGET_CANCEL_FLAGS, TARGET_GROUND,
    TARGET_OBJECT, TEXT_COMMAND_USE_SKILL, TargetFlags, TradeAction, VendorSellOffer, VendorWare,
    WorldItemLayout, decode_client_packet, decode_server_packet, encode_client_packet,
    encode_server_packet,
};
pub use pet_names::RenameRequest;
pub use skills_ext::{
    SkillsExtClient, SkillsExtServer, WIRE_SKILL_STATE_BYTES, WireSkillAttr, WireSkillDef,
    WireSkillDefault, WireSkillDifficulty, WireSkillDomain, WireSkillKind, WireSkillLayer,
    WireSkillState,
};
