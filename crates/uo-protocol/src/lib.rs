//! Safe, bounds-checked Ultima Online binary packet codec.
//!
//! All wire layouts are verified against ClassicUO and ModernUO (see `docs/rfcs/0002-uo-network-protocol-quirks.md`).

mod bim_structures;
pub mod codec;
mod context_menu;
mod effects;
mod gump_answers;
mod live_map;
pub mod packets;
mod party;
mod pet_names;
mod properties;
mod shard_ext;
mod skills_ext;
mod text_commands;
mod ui_tree;

pub use bim_structures::{
    BimCell, BimCellAtmosphere, BimEnclosure, BimPortal, BimPortalKind, BimPortalState, BimStair,
    BimStructureMessage, BimWall,
};
pub use codec::{PacketReader, PacketWriter, ProtocolError};
pub use context_menu::{ClassicMenu, Hint, Menu, MenuEntry, TextMenu};
pub use effects::{EffectKind, VisualEffect};
pub use live_map::{
    LIVE_HASHES, LIVE_LAND_BYTES, LIVE_SHARD_NAME_MAX, LIVE_STATIC_BYTES, LiveMap, LiveMapSize,
    MapBase, MapHashes,
};
pub use packets::{
    CharacterCreation, CharacterSlot, CityEntry, ClientPacket, ContainedItem,
    DeleteCharacterRefusal, GroundItem, HEALTHBAR_POISON, HEALTHBAR_YELLOW, LiftRejectReason,
    LoginPopup, LoginRejectReason, MobileItem, ServerPacket, ShardEntry, SkillEntry, StatusDetails,
    StatusRequest, TARGET_CANCEL_FLAGS, TARGET_GROUND, TARGET_OBJECT, TargetFlags, TradeAction,
    VendorSellOffer, VendorWare, WorldItemLayout, decode_client_packet, decode_server_packet,
    encode_client_packet, encode_server_packet,
};
pub use party::{PARTY_SUBCOMMAND, PartyRequest};
pub use pet_names::RenameRequest;
pub use properties::{PROPERTIES_MAX_ASKED, Properties};
pub use skills_ext::{
    SkillsExtClient, SkillsExtServer, WIRE_SKILL_STATE_BYTES, WireSkillAttr, WireSkillDef,
    WireSkillDefault, WireSkillDifficulty, WireSkillDomain, WireSkillKind, WireSkillLayer,
    WireSkillState,
};
pub use text_commands::{TEXT_COMMAND_OPEN_DOOR, TEXT_COMMAND_USE_SKILL};
pub use ui_tree::{
    UI_MAX_CHANGES, UI_MAX_DEPTH, UI_MAX_NODES, UI_MAX_TEXT, UiChange, UiEvent, UiNode, UiUpdate,
    UiWidget,
};
