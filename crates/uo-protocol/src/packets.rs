//! Typed Ultima Online wire packets covering Login, Game Handshake, Movement, Speech, and Gumps.
//!
//! Every field offset and quirk has been cross-checked against ModernUO and ClassicUO.

use std::io::{Read, Write};
use std::net::Ipv4Addr;

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use uo_types::packet_table::{
    ADD_ITEM_TO_CONTAINER_GRID_LENGTH, ADD_ITEM_TO_CONTAINER_LENGTH, CAPABILITIES_PAYLOAD_LENGTH,
    CAPABILITIES_SUBCOMMAND, CREATE_CHARACTER_EXTENDED_LENGTH, CREATE_CHARACTER_LENGTH,
    MOVE_REQUEST_FINE_LENGTH, OPEN_CONTAINER_HIGH_SEAS_LENGTH, OPEN_CONTAINER_LENGTH,
    UOHD_FRAMING_SUBCOMMAND, UOHD_POLICY_SUBCOMMAND, WORLD_ITEM_HIGH_SEAS_LENGTH,
    WORLD_ITEM_STYGIAN_ABYSS_LENGTH,
};
use uo_types::{
    Capabilities, ClientVersion, Direction, Facet, Layer, Notoriety, Point3D, Serial, SkillLock,
    Stat,
};

/// `0xBF` subcommand a client sends when a stat's lock arrow changes (`0x1A`): a stat byte
/// and a lock byte.
pub const STAT_LOCK_SUBCOMMAND: u16 = 0x001A;
/// `0xBF` subcommand of the extended stats a server sends (`0x19`); its type byte says which.
pub const EXTENDED_STATS_SUBCOMMAND: u16 = 0x0019;
/// Type of [`EXTENDED_STATS_SUBCOMMAND`] that carries the stat locks (`2`).
const STAT_LOCKS_TYPE: u8 = 2;

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

mod fine;
pub use fine::{FineSpot, NO_FINE_FACING, decode_uohd_server_packet};

/// What a `0x6C` target cursor is for, as the server asks for it (ModernUO `TargetFlags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetFlags {
    /// A neutral cursor (`0x00`): using an item on something.
    Neutral,
    /// A harmful cursor (`0x01`): the client warns before targeting an innocent.
    Harmful,
    /// A beneficial cursor (`0x02`): healing, curing.
    Beneficial,
    /// Takes the client's cursor away (`0x03`).
    Cancel,
}

impl TargetFlags {
    /// Wire byte.
    #[must_use]
    pub fn to_wire(self) -> u8 {
        match self {
            Self::Neutral => 0,
            Self::Harmful => 1,
            Self::Beneficial => 2,
            Self::Cancel => 3,
        }
    }

    /// Decodes the wire byte.
    #[must_use]
    pub fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Neutral),
            1 => Some(Self::Harmful),
            2 => Some(Self::Beneficial),
            3 => Some(Self::Cancel),
            _ => None,
        }
    }
}

/// `0x6C` cursor type of a target that asks for an object (`0x00`).
pub const TARGET_OBJECT: u8 = 0;
/// `0x6C` cursor type of a target that also takes a spot on the ground (`0x01`).
pub const TARGET_GROUND: u8 = 1;
/// `0x6C` flags byte of a cancelled target (Escape in the client).
pub const TARGET_CANCEL_FLAGS: u8 = 3;

/// `0x17` bar color: green, poisoned. Its value is the poison level plus one, `0` for none.
pub const HEALTHBAR_POISON: u16 = 1;
/// `0x17` bar color: yellow, invulnerable. Its value is `1` or `0`.
pub const HEALTHBAR_YELLOW: u16 = 2;

/// `0x12` command type of a skill used from the skill window or a macro: the text is the
/// zero-based skill id, a space and `0` (`"21 0"` for Hiding).
pub const TEXT_COMMAND_USE_SKILL: u8 = 0x24;

impl ClientPacket {
    /// The zero-based skill a `0x12` "use skill" command asks for, if this is one with a
    /// readable id.
    #[must_use]
    pub fn used_skill(&self) -> Option<u16> {
        match self {
            Self::TextCommand { kind, text } if *kind == TEXT_COMMAND_USE_SKILL => {
                text.split_whitespace().next()?.parse().ok()
            }
            _ => None,
        }
    }
}

/// Account Login Rejection (`0x82`) reason codes (ModernUO `ALRReason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LoginRejectReason {
    /// Invalid username/account (`0x00`).
    Invalid = 0,
    /// Account already logged in (`0x01`).
    InUse = 1,
    /// Account blocked/banned (`0x02`).
    Blocked = 2,
    /// Wrong password (`0x03`).
    BadPassword = 3,
    /// Idle timeout (`0xFE`).
    Idle = 254,
    /// Communication error (`0xFF`).
    BadComm = 255,
}

impl LoginRejectReason {
    /// Converts a wire byte to [`LoginRejectReason`].
    #[must_use]
    pub const fn from_wire(raw: u8) -> Self {
        match raw {
            0 => Self::Invalid,
            1 => Self::InUse,
            2 => Self::Blocked,
            3 => Self::BadPassword,
            254 => Self::Idle,
            _ => Self::BadComm,
        }
    }
}

/// One shard entry inside packet `0xA8` (Account Login Ack / Server List).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardEntry {
    /// Zero-based shard index.
    pub index: u16,
    /// Display name (32 bytes Latin-1 on wire).
    pub name: String,
    /// Population load percentage (`0..=100`).
    pub full_percent: u8,
    /// UTC offset in hours (`-12..=12`).
    pub time_zone: i8,
    /// IPv4 address (serialized **reversed** `[d, c, b, a]` in `0xA8`!).
    pub address: Ipv4Addr,
}

/// An item drawn on a mobile in packet `0x78` (Mobile Incoming).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobileItem {
    /// Item serial.
    pub serial: Serial,
    /// Item graphic. Below `0x8000`, because older clients use that bit to flag a hue.
    pub graphic: u16,
    /// Layer it is worn on.
    pub layer: Layer,
    /// Item hue.
    pub hue: u16,
}

/// An item lying on the ground, as packets `0x1A` and `0xF3` (World Item) carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundItem {
    /// Item serial. Below `0x8000_0000`, because `0x1A` uses that bit to flag an amount.
    pub serial: Serial,
    /// Item graphic. `0x1A` carries it only below `0x4000` (higher graphics are multis there).
    pub graphic: u16,
    /// Stack amount. `0x1A` always writes it; a `0x1A` without one reads as `1`.
    pub amount: u16,
    /// Where it lies. `x` below `0x8000` and `y` below `0x4000`: both layouts use the top bits
    /// as flags.
    pub pos: Point3D,
    /// Facing or light byte. ClassicUO reads it as the item's direction (corpses use it).
    pub direction: u8,
    /// Item hue.
    pub hue: u16,
    /// Item flags ([`GroundItem::MOVABLE`], `0x80` hidden).
    pub flags: u8,
}

impl GroundItem {
    /// Flag `0x20`: the item can be picked up. ClassicUO's agent lists only these as items to
    /// take, and the client draws the rest as fixed scenery.
    pub const MOVABLE: u8 = 0x20;
}

/// An item inside a container, as packets `0x25` (one item) and `0x3C` (a container's contents)
/// carry it (RFC-0004 §1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainedItem {
    /// Item serial.
    pub serial: Serial,
    /// Item graphic.
    pub graphic: u16,
    /// Stack amount.
    pub amount: u16,
    /// Where it is drawn in the container's gump, in gump pixels.
    pub x: u16,
    /// Where it is drawn in the container's gump, in gump pixels.
    pub y: u16,
    /// Cell of a grid container view. Only clients `>= 6.0.1.7` read it.
    pub grid_index: u8,
    /// The container holding it.
    pub container: Serial,
    /// Item hue.
    pub hue: u16,
}

/// A text entry of a gump the player answered (`0xB1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GumpTextEntry {
    /// The id the gump gave the entry.
    pub id: u16,
    /// What the player typed.
    pub text: String,
}

/// One ware of a vendor's buy list (`0x74`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorWare {
    /// Price of one unit, in gold.
    pub price: u32,
    /// Name the gump shows (Latin-1; a number is read as a cliloc id).
    pub name: String,
}

/// One item of a player's that a vendor offers to buy (`0x9E`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorSellOffer {
    /// The player's item.
    pub serial: Serial,
    /// Its graphic.
    pub graphic: u16,
    /// Its hue.
    pub hue: u16,
    /// Units in it.
    pub amount: u16,
    /// What the vendor pays for one unit, in gold.
    pub price: u16,
    /// Name the gump shows (ASCII; a number is read as a cliloc id).
    pub name: String,
}

/// What a player does in a secure trade window (`0x6F` from the client, RFC-0030 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeAction {
    /// Action `1`: closes the window, cancelling the trade.
    Cancel,
    /// Action `2`: ticks (`true`) or clears (`false`) the player's accept box.
    Accept(bool),
    /// Action `3`: the gold and platinum the player offers from its bank (clients with the
    /// gold ledger, from 7.0.45.65).
    Gold {
        /// Gold offered.
        gold: u32,
        /// Platinum offered.
        platinum: u32,
    },
}

/// `0xBF` subcommand of everything about parties (`0x06`), both ways (RFC-0030 §3).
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

/// `0x6F` action of the window that opens a trade (ModernUO `DisplaySecureTrade`).
const TRADE_OPEN: u8 = 0;
/// `0x6F` action that closes a trade window, and that a client sends to cancel.
const TRADE_CLOSE: u8 = 1;
/// `0x6F` action that updates the accept boxes, and that a client sends to tick its own.
const TRADE_CHECK: u8 = 2;
/// `0x6F` action a client sends with the gold it offers from its bank.
const TRADE_GOLD: u8 = 3;
/// Length of the `0x6F` that opens a trade window.
const TRADE_OPEN_LEN: usize = 47;
/// Length of a `0x6F` that closes or updates a trade window.
const TRADE_UPDATE_LEN: usize = 17;
/// Width of the partner's name in the `0x6F` that opens a trade window.
const TRADE_NAME_WIDTH: usize = 30;

/// Which World Item layout a client reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldItemLayout {
    /// `0x1A` (dynamic), with optional fields flagged in the serial and coordinates.
    Legacy,
    /// `0xF3` (24 bytes), from `7.0.0.0`.
    StygianAbyss,
    /// `0xF3` (26 bytes, two trailing zero bytes), from `7.0.9.0`.
    HighSeas,
}

impl WorldItemLayout {
    /// The layout a client of `version` reads.
    #[must_use]
    pub const fn for_version(version: ClientVersion) -> Self {
        if version.high_seas() {
            Self::HighSeas
        } else if version.stygian_abyss() {
            Self::StygianAbyss
        } else {
            Self::Legacy
        }
    }
}

/// One skill as packet `0x3A` (Skill List / Skill Update) carries it to the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillEntry {
    /// Zero-based skill id. The full list (`0x3A` type `0x02`) writes it plus one on the wire.
    pub id: u16,
    /// Displayed value in tenths, with modifiers.
    pub value: u16,
    /// Base value in tenths.
    pub base: u16,
    /// Which way the skill may move.
    pub lock: SkillLock,
    /// Cap in tenths.
    pub cap: u16,
}

/// Why a lift (`0x07`) or a drop (`0x08`) was refused, sent in `0x27`. The client puts the item
/// back where it was lifted from and, for these five, prints the matching message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiftRejectReason {
    /// "You can not pick that up."
    CannotLift,
    /// "That is too far away."
    OutOfRange,
    /// "That is out of sight."
    OutOfSight,
    /// "That item does not belong to you. You'll have to steal it."
    NotYours,
    /// "You are already holding an item."
    AlreadyHolding,
}

impl LiftRejectReason {
    const fn to_wire(self) -> u8 {
        match self {
            Self::CannotLift => 0,
            Self::OutOfRange => 1,
            Self::OutOfSight => 2,
            Self::NotYours => 3,
            Self::AlreadyHolding => 4,
        }
    }

    const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::CannotLift),
            1 => Some(Self::OutOfRange),
            2 => Some(Self::OutOfSight),
            3 => Some(Self::NotYours),
            4 => Some(Self::AlreadyHolding),
            _ => None,
        }
    }
}

/// What a `0x34` (Get Player Status) asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusRequest {
    /// The status bar, `0x11` (type `0x04`).
    Status,
    /// The skill list, `0x3A` (type `0x05`).
    Skills,
    /// A type no known client sends.
    Other(u8),
}

impl StatusRequest {
    const fn from_wire(raw: u8) -> Self {
        match raw {
            0x04 => Self::Status,
            0x05 => Self::Skills,
            other => Self::Other(other),
        }
    }

    const fn to_wire(self) -> u8 {
        match self {
            Self::Status => 0x04,
            Self::Skills => 0x05,
            Self::Other(raw) => raw,
        }
    }
}

/// What a `0x11` (Mobile Status) shows beyond name and hits: the player's own status bar.
///
/// The shard writes it as status version `5` (ModernUO, Mondain's Legacy layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusDetails {
    /// Female body.
    pub female: bool,
    /// Strength.
    pub strength: u16,
    /// Dexterity.
    pub dexterity: u16,
    /// Intelligence.
    pub intelligence: u16,
    /// Current stamina.
    pub stamina: u16,
    /// Max stamina.
    pub stamina_max: u16,
    /// Current mana.
    pub mana: u16,
    /// Max mana.
    pub mana_max: u16,
    /// Gold carried.
    pub gold: u32,
    /// Physical resistance (armor rating before AOS).
    pub armor: u16,
    /// Weight carried, body included.
    pub weight: u16,
    /// Max weight.
    pub weight_max: u16,
    /// Race as the client counts it: `1` human, `2` elf, `3` gargoyle.
    pub race: u8,
    /// Total of the three stats a player may reach.
    pub stat_cap: u16,
    /// Pet control slots in use.
    pub followers: u8,
    /// Pet control slots available.
    pub followers_max: u8,
    /// Fire resistance.
    pub fire_resist: u16,
    /// Cold resistance.
    pub cold_resist: u16,
    /// Poison resistance.
    pub poison_resist: u16,
    /// Energy resistance.
    pub energy_resist: u16,
    /// Luck.
    pub luck: u16,
    /// Weapon damage, low end.
    pub damage_min: u16,
    /// Weapon damage, high end.
    pub damage_max: u16,
    /// Tithing points.
    pub tithing: u32,
}

/// `0x11` status version with no details: name and hits only (another mobile's bar).
const STATUS_COMPACT: u8 = 0x00;
/// `0x11` status version the shard writes for the player's own bar.
const STATUS_WITH_DETAILS: u8 = 0x05;
/// Width of the name in `0x11`.
const STATUS_NAME_WIDTH: usize = 30;
/// Width of the text in `0x88`.
const PAPERDOLL_TEXT_WIDTH: usize = 60;
/// `0x06` serial bit that asks for the player's own paperdoll.
const PAPERDOLL_REQUEST_BIT: u32 = 0x8000_0000;
/// `0x88` flag: the mobile is in war mode.
const PAPERDOLL_WAR_MODE: u8 = 0x01;
/// `0x88` flag: the viewer may take items off the paperdoll.
const PAPERDOLL_CAN_LIFT: u8 = 0x02;

/// `0x3A` type of the full skill list with caps (ModernUO `SkillUpdate`).
const SKILL_LIST_WITH_CAPS: u8 = 0x02;
/// `0x3A` type of one skill's update with its cap (ModernUO `SkillChange`).
const SKILL_UPDATE_WITH_CAP: u8 = 0xDF;
/// The pattern every `0x34` starts with.
const STATUS_REQUEST_PATTERN: u32 = 0xEDED_EDED;

/// One character slot in packet `0xA9` (Character List).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharacterSlot {
    /// Character name (empty string for unused slot).
    pub name: String,
}

/// What a client asks for in a character creation packet (`0x00` or `0xF8`), as sent. The
/// shard decides what of it to honor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharacterCreation {
    /// Requested character name (30 Latin-1 bytes).
    pub name: String,
    /// Client flags field.
    pub client_flags: u32,
    /// Preset profession (`0` for a custom template).
    pub profession: u8,
    /// Sex and race: even is male, odd is female; the race depends on the client version.
    pub gender_race: u8,
    /// Requested strength.
    pub strength: u8,
    /// Requested dexterity.
    pub dexterity: u8,
    /// Requested intelligence.
    pub intelligence: u8,
    /// Requested `(skill id, value)` pairs: three before `0xF8`, four with it.
    pub skills: Vec<(u8, u8)>,
    /// Skin hue.
    pub skin_hue: u16,
    /// Hair graphic (`0` for none).
    pub hair_graphic: u16,
    /// Hair hue.
    pub hair_hue: u16,
    /// Beard graphic (`0` for none).
    pub beard_graphic: u16,
    /// Beard hue.
    pub beard_hue: u16,
    /// Index of the chosen starting city in `0xA9`.
    pub city_index: u16,
    /// Slot the client fills (ClassicUO sends the first empty one).
    pub slot: u32,
    /// Client-reported IPv4.
    pub client_ip: u32,
    /// Shirt hue.
    pub shirt_hue: u16,
    /// Pants (or skirt) hue.
    pub pants_hue: u16,
}

/// Why a character deletion (`0x83`) was refused, sent in `0x85` (ModernUO `DeleteResultType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteCharacterRefusal {
    /// Wrong password (`0x00`).
    PasswordInvalid = 0,
    /// No character in that slot (`0x01`).
    CharacterNotFound = 1,
    /// The character is in the world (`0x02`).
    BeingPlayed = 2,
    /// The character is too young to delete (`0x03`).
    TooYoung = 3,
    /// The character is queued for backup (`0x04`).
    Queued = 4,
    /// Any other refusal (`0x05`).
    BadRequest = 5,
}

impl DeleteCharacterRefusal {
    /// Converts a wire byte; unknown codes read as [`Self::BadRequest`].
    #[must_use]
    pub const fn from_wire(raw: u8) -> Self {
        match raw {
            0 => Self::PasswordInvalid,
            1 => Self::CharacterNotFound,
            2 => Self::BeingPlayed,
            3 => Self::TooYoung,
            4 => Self::Queued,
            _ => Self::BadRequest,
        }
    }
}

/// Message shown by the client's login screens for `0x53` (ClassicUO's table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginPopup {
    /// "Incorrect password" (`0x00`).
    IncorrectPassword,
    /// "That character does not exist" (`0x01`).
    CharacterNotFound,
    /// "That character already exists" (`0x02`).
    CharacterExists,
    /// "Another character from this account is in the world" (`0x05`).
    AnotherCharacterOnline,
    /// "Error in synchronization" (`0x06`).
    SyncError,
    /// "You have been idle too long" (`0x07`).
    IdleTooLong,
    /// "That name is not valid" (`0x0A`, ClassicUO).
    NameInvalid,
    /// Any other code.
    Other(u8),
}

impl LoginPopup {
    /// The wire byte.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        match self {
            Self::IncorrectPassword => 0x00,
            Self::CharacterNotFound => 0x01,
            Self::CharacterExists => 0x02,
            Self::AnotherCharacterOnline => 0x05,
            Self::SyncError => 0x06,
            Self::IdleTooLong => 0x07,
            Self::NameInvalid => 0x0A,
            Self::Other(code) => code,
        }
    }

    /// The popup for a wire byte.
    #[must_use]
    pub const fn from_wire(raw: u8) -> Self {
        match raw {
            0x00 => Self::IncorrectPassword,
            0x01 => Self::CharacterNotFound,
            0x02 => Self::CharacterExists,
            0x05 => Self::AnotherCharacterOnline,
            0x06 => Self::SyncError,
            0x07 => Self::IdleTooLong,
            0x0A => Self::NameInvalid,
            other => Self::Other(other),
        }
    }
}

/// Starting city entry inside packet `0xA9`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CityEntry {
    /// City display name.
    pub city: String,
    /// Starting inn/building name.
    pub building: String,
    /// Starting tile coordinate (written on `>= 7.0.13.0` clients).
    pub location: Point3D,
    /// Starting facet (written on `>= 7.0.13.0` clients).
    pub facet: Facet,
    /// Cliloc description ID (written on `>= 7.0.13.0` clients).
    pub description_cliloc: u32,
}

/// Decoded Client -> Server Ultima Online packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientPacket {
    /// `0xEF` (21 bytes): Extended seed + client version (`>= 6.0.5.0` and ClassicUO).
    SeedExtended {
        /// 32-bit client seed (typically local IPv4).
        seed: u32,
        /// Exact client version reported by ClassicUO/OSI.
        version: ClientVersion,
    },
    /// `0x80` (62 bytes): Account Login Request.
    AccountLogin {
        /// Account username (max 30 Latin-1 chars).
        username: String,
        /// Account password (max 30 Latin-1 chars).
        password: String,
        /// Next login key byte.
        next_login_key: u8,
    },
    /// `0xA0` (3 bytes): Select Game Server from `0xA8` list.
    SelectServer {
        /// Selected shard index.
        shard_index: u16,
    },
    /// `0x91` (65 bytes): Game Server Login (triggers `S -> C` Huffman activation immediately after).
    GameServerLogin {
        /// 32-bit authentication relay key issued in `0x8C`.
        auth_id: u32,
        /// Account username.
        username: String,
        /// Account password.
        password: String,
    },
    /// `0x5D` (73 bytes): Select & Login Character from `0xA9`.
    LoginCharacter {
        /// Character name.
        name: String,
        /// Client flags field.
        client_flags: u32,
        /// Character slot index (`0..=6`).
        slot: u32,
        /// Client-reported IPv4.
        client_ip: u32,
    },
    /// `0xF8` (106 bytes, four skills) or `0x00` (104 bytes, three skills): Create Character.
    CreateCharacter(CharacterCreation),
    /// `0x83` (39 bytes): Delete Character.
    DeleteCharacter {
        /// Password field (ClassicUO sends it blank).
        password: String,
        /// Slot to delete.
        index: u32,
        /// Client-reported IPv4.
        client_ip: u32,
    },
    /// `0xBD` (dynamic): Client Version string reply.
    ClientVersionReport {
        /// Version string (e.g., `"7.0.103.2"`).
        version: String,
    },
    /// `0x73` (2 bytes): Ping keepalive.
    Ping {
        /// Echoed sequence byte.
        sequence: u8,
    },
    /// `0x22` (3 bytes): Resync Request. The client lost track of its steps (an ack it cannot
    /// match) and stops walking until the server sends `0x20` or `0x21`. ClassicUO sends it as
    /// `[0x22, 0x00, 0x00]`; both trailing bytes are ignored.
    ResyncRequest,
    /// `0x02` (7 bytes): Move Request.
    MoveRequest {
        /// Facing direction (`0..=7`).
        direction: Direction,
        /// Whether running bit `0x80` was set.
        running: bool,
        /// Sequence number (`0` on first step, wraps `255 -> 1`).
        sequence: u8,
        /// Fastwalk prevention key.
        fastwalk_key: u32,
    },
    /// `0x02` (9 bytes, UOHD v1): a move request with its step in fine units and fine facing.
    FineMoveRequest {
        /// Legacy direction (`facing >> 1`).
        direction: Direction,
        /// Whether running bit `0x80` was set.
        running: bool,
        /// Sequence number, as in [`ClientPacket::MoveRequest`].
        sequence: u8,
        /// Fastwalk prevention key.
        fastwalk_key: u32,
        /// Step size in fine units, `1..=22` on a valid request.
        units: u8,
        /// Fine facing, `0..16` on a valid request.
        facing: u8,
    },
    /// `0x34` (10 bytes): Get Player Status, the status bar or the skill list of a mobile.
    StatusRequest {
        /// What is asked for.
        request: StatusRequest,
        /// The mobile it is asked for.
        serial: Serial,
    },
    /// `0x06` (5 bytes): Double Click on an object.
    DoubleClick {
        /// What was double-clicked (the serial with the paperdoll bit cleared).
        serial: Serial,
        /// Bit `0x80000000` was set: the player asks for their own paperdoll.
        paperdoll: bool,
    },
    /// `0x6C` (19 bytes): the player's answer to a target cursor. `cursor_type` and `flags`
    /// are echoed raw, as the client sends them; [`Self::is_target_cancel`] tells a cancel.
    /// ClassicUO writes `z` as a 16-bit value and ModernUO reads its low byte.
    TargetResponse {
        /// [`TARGET_OBJECT`] or [`TARGET_GROUND`], as the cursor was asked for.
        cursor_type: u8,
        /// The id the server gave the cursor.
        cursor: u32,
        /// The cursor's flags; [`TARGET_CANCEL_FLAGS`] when the player pressed Escape.
        flags: u8,
        /// The object clicked, or zero on the ground.
        serial: Serial,
        /// Tile x (`0xFFFF` on a cancel).
        x: u16,
        /// Tile y (`0xFFFF` on a cancel).
        y: u16,
        /// Altitude.
        z: i8,
        /// Graphic of the static clicked, or zero for land and objects.
        graphic: u16,
    },
    /// `0xB1` (dynamic): the player pressed a button of a gump, or closed it (button `0`).
    /// Carries every switch (checkbox or radio) that is on and every text entry.
    GumpResponse {
        /// The serial the gump was sent with.
        serial: Serial,
        /// The gump id it was sent with.
        gump_id: u32,
        /// The button pressed, `0` when the gump was closed.
        button: u32,
        /// Ids of the switches that are on.
        switches: Vec<u32>,
        /// The text entries.
        texts: Vec<GumpTextEntry>,
    },
    /// `0x09` (5 bytes): Single Click on an object, asking for its name.
    SingleClick {
        /// What was clicked.
        serial: Serial,
    },
    /// `0x12` (dynamic): a text command: use a skill ([`TEXT_COMMAND_USE_SKILL`]), cast a
    /// spell, open a door or a spellbook, or an action like a bow, by `kind`.
    TextCommand {
        /// Command type.
        kind: u8,
        /// ASCII argument, without its NUL.
        text: String,
    },
    /// `0x3A` (dynamic, 6 bytes): the arrow beside a skill in the skill window was changed.
    SkillLockRequest {
        /// Zero-based skill id.
        skill: u16,
        /// The new lock.
        lock: SkillLock,
    },
    /// `0x05` (5 bytes): Attack Request, sent when the player double-clicks a mobile in war
    /// mode (RFC-0023).
    AttackRequest {
        /// The mobile to attack.
        serial: Serial,
    },
    /// `0x72` (5 bytes): Request War/Peace Mode toggle.
    WarModeRequest {
        /// `true` for combat/war mode, `false` for peace mode.
        war_mode: bool,
    },
    /// `0xAD` (dynamic): Unicode Speech Request (handles both standard UTF-16BE and `0xC0` encoded-keyword UTF-8!).
    UnicodeSpeechRequest {
        /// Low 6 bits of speech type (stripped of `0xC0` encoded flag).
        speech_type: u8,
        /// Text hue.
        hue: u16,
        /// Font ID.
        font: u16,
        /// 3-4 char language tag (e.g., `"ENU"`).
        lang: String,
        /// Extracted 12-bit speech keyword IDs (non-empty when `0xC0` flag was set).
        keywords: Vec<u16>,
        /// Spoken text.
        text: String,
    },
    /// `0xBF` sub [`CAPABILITIES_SUBCOMMAND`] (9 bytes): the shard client's capability bits,
    /// sent once after `0x91` (RFC-0017 §3).
    Capabilities {
        /// Bits the client announces it supports.
        announced: Capabilities,
    },
    /// `0xBF` sub [`STAT_LOCK_SUBCOMMAND`] (7 bytes): the arrow beside a stat in the status gump
    /// was changed (RFC-0015 §5).
    StatLockRequest {
        /// The stat.
        stat: Stat,
        /// The new lock.
        lock: SkillLock,
    },
    /// `0xBF` sub [`PARTY_SUBCOMMAND`] (dynamic): the player asks something of its party.
    Party(PartyRequest),
    /// `0x6F` (dynamic): the player acts in a secure trade window (RFC-0030 §2).
    SecureTrade {
        /// The trade container the window is for, as the server named it.
        container: Serial,
        /// What it does.
        action: TradeAction,
    },
    /// `0xBF` (dynamic): General Information subcommand packet.
    GeneralInfo {
        /// Big-endian subcommand ID (e.g. `0x05` ScreenSize, `0x0B` ClientLanguage).
        subcommand: u16,
        /// Raw subcommand body bytes.
        payload: Vec<u8>,
    },
    /// Any other framed UO packet not yet promoted to a dedicated typed variant.
    Unknown {
        /// Raw packet ID byte.
        packet_id: u8,
        /// Complete raw frame bytes.
        raw: Vec<u8>,
    },
}

impl ClientPacket {
    /// Whether this is a `0x6C` answer that cancels the cursor: Escape in the client, which
    /// ClassicUO sends with flags `3`, a zero serial and `0xFFFF` for x and y (ModernUO checks
    /// the last three).
    #[must_use]
    pub fn is_target_cancel(&self) -> bool {
        matches!(
            self,
            Self::TargetResponse { flags, serial, x, y, .. }
                if *flags == TARGET_CANCEL_FLAGS || (*x == 0xFFFF && *y == 0xFFFF && serial.0 == 0)
        )
    }
}

/// Typed Server -> Client Ultima Online packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerPacket {
    /// `0x82` (2 bytes): Account Login Rejected.
    AccountLoginRejected {
        /// Rejection reason.
        reason: LoginRejectReason,
    },
    /// `0xA8` (dynamic): Game Server List.
    ServerList {
        /// Flags byte (standard `0x5D`).
        flags: u8,
        /// Available shards.
        servers: Vec<ShardEntry>,
    },
    /// `0x8C` (11 bytes): Connect to Game Server / Relay.
    PlayServerRelay {
        /// Game server IPv4 (normal network octet order `[a, b, c, d]`).
        address: Ipv4Addr,
        /// Game server TCP port.
        port: u16,
        /// One-time 32-bit AuthID that the client echoes as its 4-byte game seed + inside `0x91`.
        auth_id: u32,
    },
    /// `0xB9` (3 bytes `< 6.0.14.2`, 5 bytes `>= 6.0.14.2`): Supported Expansion Features.
    SupportedFeatures {
        /// Feature bitmask.
        flags: u32,
        /// `true` emits 5-byte (`u32`) layout; `false` emits 3-byte (`u16`) layout.
        extended: bool,
    },
    /// `0xA9` (dynamic): Character List & Starting Cities.
    CharacterList {
        /// Character slots (at least 5 slots recommended for ClassicUO UI).
        characters: Vec<CharacterSlot>,
        /// Starting cities.
        cities: Vec<CityEntry>,
        /// Character list flags (`u32`).
        flags: u32,
        /// `true` uses `7.0.13.0+` 32-byte city format + coordinates + trailing `-1`.
        new_format: bool,
    },
    /// `0x86` (dynamic): Character List Update, after a deletion (at least 5 slots).
    CharacterListUpdate {
        /// Character slots, by index; an empty name is a free slot.
        characters: Vec<CharacterSlot>,
    },
    /// `0x85` (2 bytes): Character deletion refused.
    CharacterDeleteRefused {
        /// Why.
        reason: DeleteCharacterRefusal,
    },
    /// `0x53` (2 bytes): Login-screen popup message.
    PopupMessage {
        /// Which message.
        popup: LoginPopup,
    },
    /// `0x2E` (15 bytes): an item worn by a mobile.
    WornItem {
        /// Item serial.
        serial: Serial,
        /// Item graphic.
        graphic: u16,
        /// Layer it is worn on.
        layer: Layer,
        /// The mobile wearing it.
        mobile: Serial,
        /// Item hue.
        hue: u16,
    },
    /// `0xBD` (3 bytes): Request Client Version string (`[0xBD, 0x00, 0x03]`).
    ClientVersionRequest,
    /// `0x1B` (37 bytes): Login Confirm (initial player identity & map dimensions).
    LoginConfirm {
        /// Player mobile serial.
        serial: Serial,
        /// Body graphic ID (e.g., `0x0190` male human, `0x0191` female human).
        body: u16,
        /// Spawn coordinate.
        pos: Point3D,
        /// Initial facing.
        direction: Direction,
        /// Facet width in tiles.
        map_width: u16,
        /// Facet height in tiles.
        map_height: u16,
    },
    /// `0x20` (19 bytes): Draw Game Player (syncs player avatar, hue, flags, position).
    DrawGamePlayer {
        /// Player mobile serial.
        serial: Serial,
        /// Body graphic ID.
        body: u16,
        /// Skin/body hue.
        hue: u16,
        /// Mobile status flags (`0x00` normal, `0x40` war mode, `0x80` hidden).
        flags: u8,
        /// Current world position.
        pos: Point3D,
        /// Facing direction.
        direction: Direction,
    },
    /// `0xBF` sub [`CAPABILITIES_SUBCOMMAND`] (9 bytes): the capability bits the server will use
    /// on this session, the answer to [`ClientPacket::Capabilities`] (RFC-0017 §3).
    CapabilitiesAccepted {
        /// Announced bits the server accepted.
        accepted: Capabilities,
    },
    /// `0xBF` sub `0x0085` (6 bytes): the UOHD framing offer, before `0xA9` (RFC-0031).
    UohdFraming {
        /// Layout version, `1`.
        version: u8,
    },
    /// `0xBF` sub `0x0086` (6 bytes): the UOHD movement policy, after the framing offer.
    UohdPolicy {
        /// Whether steps shorter than a tile are allowed.
        sub_tiles: bool,
    },
    /// The UOHD form of `0x20`, `0x21`, `0x22`, `0x77`, `0x78` or `0xF3` (High Seas form):
    /// `packet` with the tail that carries `spot` (`packets/fine.rs`).
    Fine {
        /// The classic packet.
        packet: Box<ServerPacket>,
        /// Where its mobile or item stands inside the tile.
        spot: FineSpot,
    },
    /// `0xBF` sub [`EXTENDED_STATS_SUBCOMMAND`] type `2` (12 bytes): the player's own stat locks,
    /// as the arrows of the status gump show them (RFC-0015 §5).
    StatLocks {
        /// The player's mobile.
        serial: Serial,
        /// The locks of Str, Dex and Int.
        locks: [SkillLock; 3],
    },
    /// `0xBF` sub `0x08` (6 bytes): Map / Facet Change.
    MapChange {
        /// Target facet ID.
        facet: Facet,
    },
    /// `0x55` (1 byte): Login Complete (signals ClassicUO to finish loading world screen).
    LoginComplete,
    /// `0x73` (2 bytes): Ping Reply.
    PingAck {
        /// Echoed sequence byte.
        sequence: u8,
    },
    /// `0x22` (3 bytes): Movement Accept.
    MoveAck {
        /// Accepted move sequence byte.
        sequence: u8,
        /// Mobile notoriety.
        notoriety: Notoriety,
    },
    /// `0x21` (8 bytes): Movement Reject (forces client position resync & resets sequence to `0`).
    MoveReject {
        /// Rejected move sequence byte.
        sequence: u8,
        /// Authoritative server position.
        pos: Point3D,
        /// Authoritative server facing.
        direction: Direction,
    },
    /// `0x77` (17 bytes): Mobile Moving (broadcasts movement of another mobile to observers).
    MobileMoving {
        /// Moving mobile serial.
        serial: Serial,
        /// Body graphic ID.
        body: u16,
        /// New coordinate.
        pos: Point3D,
        /// Facing + running bit.
        direction: Direction,
        /// Running flag.
        running: bool,
        /// Body hue.
        hue: u16,
        /// Mobile flags.
        flags: u8,
        /// Notoriety.
        notoriety: Notoriety,
    },
    /// `0x78` (dynamic): Mobile Incoming, a mobile entering the client's view with what it wears.
    MobileIncoming {
        /// Mobile serial.
        serial: Serial,
        /// Body graphic ID.
        body: u16,
        /// Coordinate.
        pos: Point3D,
        /// Facing.
        direction: Direction,
        /// Body hue.
        hue: u16,
        /// Mobile flags.
        flags: u8,
        /// Notoriety.
        notoriety: Notoriety,
        /// Worn items, in wire order.
        items: Vec<MobileItem>,
        /// `true` for clients `>= 7.0.33.1`, which read a hue for every item. Older clients read
        /// one only when the graphic has bit `0x8000` set.
        item_hues: bool,
    },
    /// `0x1A` (dynamic) or `0xF3` (24 or 26 bytes): an item lying on the ground, entering the
    /// client's view or changing there.
    WorldItem {
        /// The item.
        item: GroundItem,
        /// Which layout to write; [`WorldItemLayout::for_version`] picks it for a client.
        layout: WorldItemLayout,
    },
    /// `0x24` (7 or 9 bytes): Open Container, the gump of a container the client then fills from
    /// `0x3C`.
    OpenContainer {
        /// The container.
        serial: Serial,
        /// Gump drawn for it (`0x3C` backpack). `0xFFFF` opens a spellbook instead.
        gump: u16,
        /// `true` for clients `>= 7.0.9.0` (High Seas), which read a trailing `0x007D`.
        high_seas: bool,
    },
    /// `0x25` (20 or 21 bytes): one item put in a container, or changed there.
    ContainerItem {
        /// The item.
        item: ContainedItem,
        /// `true` for clients `>= 6.0.1.7`, which read the grid index byte.
        grid: bool,
    },
    /// `0x3C` (dynamic): items in containers, 19 or 20 bytes each; sent after `0x24` with what
    /// the container holds.
    ContainerContents {
        /// The items, in wire order.
        items: Vec<ContainedItem>,
        /// `true` for clients `>= 6.0.1.7`, which read the grid index byte.
        grid: bool,
    },
    /// `0x74` (dynamic): the prices and names of the wares a vendor shows in its buy gump, in
    /// the order of the `0x3C` that put them in `container` read backwards (ModernUO
    /// `VendorBuyList`).
    VendorBuyList {
        /// The vendor's container of wares (on layer `0x1A`).
        container: Serial,
        /// Each ware's price in gold and name.
        wares: Vec<VendorWare>,
    },
    /// `0x9E` (dynamic): what of a player's a vendor would buy, and for how much: ClassicUO
    /// opens its sell gump on it (ModernUO `VendorSellList`).
    VendorSellList {
        /// The vendor.
        vendor: Serial,
        /// The player's items it offers to buy.
        offers: Vec<VendorSellOffer>,
    },
    /// `0x3B` (8 bytes): the vendor is done with a purchase; the client closes its buy gump.
    EndVendorBuy {
        /// The vendor.
        vendor: Serial,
    },
    /// `0xBF` sub `0x06` command `1` (dynamic): the receiver's party, leader first.
    PartyMembers {
        /// Every member.
        members: Vec<Serial>,
    },
    /// `0xBF` sub `0x06` command `2` (dynamic): `removed` left the party; `members` is who is
    /// still in it, empty for the one who left or a party that disbanded.
    PartyRemoved {
        /// Who left.
        removed: Serial,
        /// Who is left.
        members: Vec<Serial>,
    },
    /// `0xBF` sub `0x06` command `3` or `4` (dynamic): a party member's message.
    PartyText {
        /// Who says it.
        from: Serial,
        /// What it says.
        text: String,
        /// `true` for a private message (command `3`), `false` for the whole party (`4`).
        private: bool,
    },
    /// `0xBF` sub `0x06` command `7` (10 bytes): `leader` invites the receiver to its party.
    PartyInvite {
        /// Who invites.
        leader: Serial,
    },
    /// `0x6F` action `0` (47 bytes): opens a secure trade window with `partner` (RFC-0030 §2).
    /// Both containers must already be known to the client, sent with `0x25` on their
    /// players, or ClassicUO draws nothing.
    TradeOpen {
        /// The other player.
        partner: Serial,
        /// The receiver's trade container, the box it drops its offers in.
        mine: Serial,
        /// The partner's trade container.
        theirs: Serial,
        /// The partner's name (Latin-1, at most 30 bytes).
        name: String,
    },
    /// `0x6F` action `1` (17 bytes): closes the trade window of `container`.
    TradeClose {
        /// The receiver's trade container.
        container: Serial,
    },
    /// `0x6F` action `2` (17 bytes): the accept boxes of the window of `container`.
    TradeChecks {
        /// The receiver's trade container.
        container: Serial,
        /// Whether the receiver accepted.
        mine: bool,
        /// Whether its partner accepted.
        theirs: bool,
    },
    /// `0x1D` (5 bytes): Remove Entity from client view.
    RemoveEntity {
        /// Serial to remove.
        serial: Serial,
    },
    /// `0x27` (2 bytes): a lift or a drop was refused; the client puts the item back.
    LiftReject {
        /// Why, shown to the player as a system message.
        reason: LiftRejectReason,
    },
    /// `0x29` (1 byte): the drop was accepted. Clients from 6.0.1.7 wait for it to clear the
    /// item on the cursor.
    DropAck,
    /// `0x3A` type `0x02` (dynamic): every skill of the player, with caps. Ends with a `0` id.
    SkillList {
        /// The skills, in wire order.
        skills: Vec<SkillEntry>,
    },
    /// `0x3A` type `0xDF` (13 bytes): one skill of the player changed, with its cap.
    SkillUpdate {
        /// The skill.
        skill: SkillEntry,
    },
    /// `0x88` (66 bytes): Open Paperdoll.
    OpenPaperdoll {
        /// Whose paperdoll.
        serial: Serial,
        /// The line at the top, up to 60 Latin-1 bytes.
        text: String,
        /// The mobile is in war mode.
        war_mode: bool,
        /// The viewer may take items off it (their own paperdoll).
        can_lift: bool,
    },
    /// `0x11` (dynamic): Mobile Status, the status bar. Version `0` without details, `5` with.
    MobileStatus {
        /// Whose status.
        serial: Serial,
        /// Name, up to 30 Latin-1 bytes.
        name: String,
        /// Current hits.
        hits: u16,
        /// Max hits.
        hits_max: u16,
        /// The viewer may rename the mobile (a pet).
        can_rename: bool,
        /// The player's own bar; `None` for another mobile's.
        details: Option<StatusDetails>,
    },
    /// `0x72` (5 bytes): War Mode confirmation.
    WarModeAck {
        /// Current war mode state.
        war_mode: bool,
    },
    /// `0xAA` (5 bytes): Attack OK, the player's combatant; `Serial::ZERO` clears it (RFC-0023).
    ChangeCombatant {
        /// The combatant, or `Serial::ZERO` for none.
        combatant: Serial,
    },
    /// `0x2F` (10 bytes): Swing, sent to the attacker when it swings at its combatant.
    Swing {
        /// Who swings.
        attacker: Serial,
        /// At whom.
        defender: Serial,
    },
    /// `0x6E` (14 bytes): Mobile Animation, one of a body's actions played once.
    MobileAnimation {
        /// Who plays it.
        serial: Serial,
        /// Action (`31` wrestle for a human body).
        action: u16,
        /// Frames to play (`7` for an attack, as ModernUO plays swings).
        frame_count: u16,
        /// How many times to play it (`1`).
        repeat_count: u16,
        /// Play forward (the wire carries the reverse flag).
        forward: bool,
        /// Loop it.
        repeat: bool,
        /// Delay between frames.
        delay: u8,
    },
    /// `0x17` (12 bytes, dynamic): Healthbar, one color of a mobile's health bar
    /// ([`HEALTHBAR_POISON`] or [`HEALTHBAR_YELLOW`]). Clients from `7.0.0.0` read poison from
    /// this, not from mobile flag `0x04`.
    Healthbar {
        /// Whose bar.
        serial: Serial,
        /// Which color.
        color: u16,
        /// Its value: the poison level plus one, `1` for yellow, `0` to clear it.
        value: u8,
    },
    /// `0x0B` (7 bytes): Damage, the number shown over a mobile that lost hits.
    Damage {
        /// Who was hurt.
        serial: Serial,
        /// Hits lost.
        amount: u16,
    },
    /// `0xA1` (9 bytes): Update Hits of a mobile on the client's bars.
    UpdateHits {
        /// Whose hits.
        serial: Serial,
        /// Max hits (`25` when hidden, RFC-0016).
        hits_max: u16,
        /// Current hits.
        hits: u16,
    },
    /// `0xA2` (9 bytes): Update Mana of a mobile, sent to its own player.
    UpdateMana {
        /// Whose mana.
        serial: Serial,
        /// Max mana.
        mana_max: u16,
        /// Current mana.
        mana: u16,
    },
    /// `0xA3` (9 bytes): Update Stamina of a mobile, sent to its own player.
    UpdateStamina {
        /// Whose stamina.
        serial: Serial,
        /// Max stamina.
        stam_max: u16,
        /// Current stamina.
        stam: u16,
    },
    /// `0xAF` (13 bytes): Death Animation. `killed` falls and becomes `corpse` on the client.
    DeathAnimation {
        /// The mobile that died.
        killed: Serial,
        /// Its corpse.
        corpse: Serial,
    },
    /// `0x2C` (2 bytes): Death Status to the player's own client: `2` when it died (death
    /// screen and music), `1` when it comes back to life.
    DeathStatus {
        /// `2` dead, `1` alive again.
        action: u8,
    },
    /// `0x89` (dynamic): Corpse Clothing, which items in a corpse it wears and on which layer,
    /// so the client draws them on the body. Sent with `0x3C` for those items.
    CorpseClothing {
        /// The corpse.
        corpse: Serial,
        /// Each worn item and its layer, in wire order.
        items: Vec<(Layer, Serial)>,
    },
    /// `0x6C` (19 bytes): Target Cursor. The client shows a cursor and answers with the
    /// same id; [`TargetFlags::Cancel`] takes the cursor away instead.
    TargetCursor {
        /// Whether a spot on the ground may be picked too (cursor type `1`).
        ground: bool,
        /// Id the answer carries back.
        cursor: u32,
        /// What the cursor is for.
        flags: TargetFlags,
    },
    /// `0x54` (12 bytes): Play Sound, a sound effect played once at a place.
    PlaySound {
        /// Sound id (`0x6B` is a cat's attack, `0x135` a person's punch).
        sound: u16,
        /// Where it plays.
        pos: Point3D,
    },
    /// `0x4F` (2 bytes): Global Light Level, how dark the whole screen is: `0` full day, `26`
    /// as dark as a dungeon (the client draws up to `0x1F`).
    GlobalLight {
        /// Light level, `0` brightest.
        level: u8,
    },
    /// `0x4E` (6 bytes): Personal Light Level, light a mobile carries itself (Night Sight,
    /// light sources), drawn over the global light; `0` adds nothing.
    PersonalLight {
        /// The mobile whose light it is.
        serial: Serial,
        /// Light level, `0` none.
        level: u8,
    },
    /// `0xBC` (3 bytes): Season, which art the client draws for trees and plants.
    Season {
        /// `0` spring, `1` summer, `2` fall, `3` winter, `4` desolation.
        season: u8,
        /// Whether the client plays the season's sound when it changes.
        play_sound: bool,
    },
    /// `0x6D` (3 bytes): Play Music, the background tune the client plays, an index into its
    /// music list (`0x1FFF` stops the music).
    PlayMusic {
        /// Music index (ModernUO `MusicName`).
        music: u16,
    },
    /// `0x65` (4 bytes): Set Weather, the rain or snow the client draws.
    SetWeather {
        /// `0` rain, `1` fierce storm, `2` snow, `3` a storm brewing; `0xFE` and `0xFF` none.
        kind: u8,
        /// How many drops or flakes, up to `70`.
        density: u8,
        /// Temperature, a signed byte.
        temperature: u8,
    },
    /// `0xAE` (dynamic): Unicode Speech / System Message (Big-Endian UTF-16).
    UnicodeMessage {
        /// Speaker serial (`Serial::MINUS_ONE` for system message).
        serial: Serial,
        /// Speaker body/item graphic (`0xFFFF` for system message).
        graphic: u16,
        /// Message type (`0x00` regular, `0x02` emote, `0x06` label).
        msg_type: u8,
        /// Text hue (`0x03B2` default gray).
        hue: u16,
        /// Font (`0x0003` default).
        font: u16,
        /// 4-byte ASCII language code (e.g., `"ENU"`).
        lang: String,
        /// Speaker name (30 bytes Latin-1).
        name: String,
        /// Message text (Big-Endian UTF-16 NUL-terminated).
        text: String,
    },
    /// `0xDD` (dynamic): Compressed Gump (zlib-compressed layout & text table).
    CompressedGump {
        /// Owner serial.
        serial: Serial,
        /// Gump type ID.
        gump_id: u32,
        /// Screen X offset.
        x: i32,
        /// Screen Y offset.
        y: i32,
        /// Gump layout directives (ASCII, e.g. `"{ page 0 }{ resizepic 0 0 9200 300 200 }"`).
        layout: String,
        /// Indexed text strings (UTF-16BE length-prefixed inside zlib block).
        texts: Vec<String>,
    },
}

/// Reads the version-`5` part of a `0x11` after the version byte.
fn read_status_details(r: &mut PacketReader<'_>) -> Result<StatusDetails, ProtocolError> {
    Ok(StatusDetails {
        female: r.read_u8()? != 0,
        strength: r.read_u16_be()?,
        dexterity: r.read_u16_be()?,
        intelligence: r.read_u16_be()?,
        stamina: r.read_u16_be()?,
        stamina_max: r.read_u16_be()?,
        mana: r.read_u16_be()?,
        mana_max: r.read_u16_be()?,
        gold: r.read_u32_be()?,
        armor: r.read_u16_be()?,
        weight: r.read_u16_be()?,
        weight_max: r.read_u16_be()?,
        race: r.read_u8()?,
        stat_cap: r.read_u16_be()?,
        followers: r.read_u8()?,
        followers_max: r.read_u8()?,
        fire_resist: r.read_u16_be()?,
        cold_resist: r.read_u16_be()?,
        poison_resist: r.read_u16_be()?,
        energy_resist: r.read_u16_be()?,
        luck: r.read_u16_be()?,
        damage_min: r.read_u16_be()?,
        damage_max: r.read_u16_be()?,
        tithing: r.read_u32_be()?,
    })
}

/// Writes the part of a `0x3A` skill after its id: value, base, lock and cap.
fn write_skill_values(w: &mut PacketWriter, skill: &SkillEntry) {
    w.write_u16_be(skill.value);
    w.write_u16_be(skill.base);
    w.write_u8(skill.lock.to_wire());
    w.write_u16_be(skill.cap);
}

/// Reads the part of a `0x3A` skill after its id, for the skill with zero-based `id`.
fn read_skill_values(r: &mut PacketReader<'_>, id: u16) -> Result<SkillEntry, ProtocolError> {
    let value = r.read_u16_be()?;
    let base = r.read_u16_be()?;
    let raw_lock = r.read_u8()?;
    let lock = SkillLock::from_wire(raw_lock).ok_or(ProtocolError::FieldOutOfRange {
        field: "0x3A skill lock",
        value: u32::from(raw_lock),
    })?;
    let cap = r.read_u16_be()?;
    Ok(SkillEntry {
        id,
        value,
        base,
        lock,
        cap,
    })
}

/// Decodes a complete framed Client -> Server packet slice.
pub fn decode_client_packet(frame: &[u8]) -> Result<ClientPacket, ProtocolError> {
    let mut r = PacketReader::new(frame);
    let id = r.read_u8()?;

    match id {
        0xEF => {
            let seed = r.read_u32_be()?;
            let major = r.read_u32_be()?;
            let minor = r.read_u32_be()?;
            let revision = r.read_u32_be()?;
            let prototype = r.read_u32_be()?;
            Ok(ClientPacket::SeedExtended {
                seed,
                version: ClientVersion::new(major, minor, revision, prototype),
            })
        }
        0x80 => {
            let username = r.read_latin1_fixed(30)?;
            let password = r.read_latin1_fixed(30)?;
            let next_login_key = r.read_u8()?;
            Ok(ClientPacket::AccountLogin {
                username,
                password,
                next_login_key,
            })
        }
        0xA0 => {
            let shard_index = r.read_u16_be()?;
            Ok(ClientPacket::SelectServer { shard_index })
        }
        0x91 => {
            let auth_id = r.read_u32_be()?;
            let username = r.read_latin1_fixed(30)?;
            let password = r.read_latin1_fixed(30)?;
            Ok(ClientPacket::GameServerLogin {
                auth_id,
                username,
                password,
            })
        }
        0x5D => {
            let _pattern = r.read_u32_be()?; // 0xEDEDEDED
            let name = r.read_latin1_fixed(30)?;
            let _unknown1 = r.read_u16_be()?;
            let client_flags = r.read_u32_be()?;
            let _unknown2 = r.read_u32_be()?;
            let _login_count = r.read_u32_be()?;
            r.skip(16)?;
            let slot = r.read_u32_be()?;
            let client_ip = r.read_u32_be()?;
            Ok(ClientPacket::LoginCharacter {
                name,
                client_flags,
                slot,
                client_ip,
            })
        }
        0x00 | 0xF8 => decode_create_character(&mut r, id, frame.len()),
        0x83 => {
            let password = r.read_latin1_fixed(30)?;
            let index = r.read_u32_be()?;
            let client_ip = r.read_u32_be()?;
            Ok(ClientPacket::DeleteCharacter {
                password,
                index,
                client_ip,
            })
        }
        0xBD => {
            let _len = r.read_u16_be()?;
            let version = r.read_utf8_null();
            Ok(ClientPacket::ClientVersionReport { version })
        }
        0x73 => {
            let sequence = r.read_u8()?;
            Ok(ClientPacket::Ping { sequence })
        }
        0x22 => {
            r.skip(2)?;
            Ok(ClientPacket::ResyncRequest)
        }
        0x02 if frame.len() == MOVE_REQUEST_FINE_LENGTH => fine::decode_fine_move_request(&mut r),
        0x02 => {
            let raw_dir = r.read_u8()?;
            let (direction, running) = Direction::from_wire(raw_dir);
            let sequence = r.read_u8()?;
            let fastwalk_key = r.read_u32_be()?;
            Ok(ClientPacket::MoveRequest {
                direction,
                running,
                sequence,
                fastwalk_key,
            })
        }
        0x05 => Ok(ClientPacket::AttackRequest {
            serial: r.read_serial()?,
        }),
        0x72 => {
            let war_mode = r.read_u8()? != 0;
            r.skip(3)?; // 0x00, 0x32, 0x00
            Ok(ClientPacket::WarModeRequest { war_mode })
        }
        0x34 => {
            let _pattern = r.read_u32_be()?; // 0xEDEDEDED
            let request = StatusRequest::from_wire(r.read_u8()?);
            let serial = r.read_serial()?;
            Ok(ClientPacket::StatusRequest { request, serial })
        }
        0x06 => {
            let raw = r.read_u32_be()?;
            Ok(ClientPacket::DoubleClick {
                serial: Serial(raw & !PAPERDOLL_REQUEST_BIT),
                paperdoll: raw & PAPERDOLL_REQUEST_BIT != 0,
            })
        }
        0x6C => {
            let cursor_type = r.read_u8()?;
            let cursor = r.read_u32_be()?;
            let flags = r.read_u8()?;
            let serial = r.read_serial()?;
            let x = r.read_u16_be()?;
            let y = r.read_u16_be()?;
            r.skip(1)?;
            let z = r.read_i8()?;
            let graphic = r.read_u16_be()?;
            Ok(ClientPacket::TargetResponse {
                cursor_type,
                cursor,
                flags,
                serial,
                x,
                y,
                z,
                graphic,
            })
        }
        0x09 => Ok(ClientPacket::SingleClick {
            serial: r.read_serial()?,
        }),
        0xB1 => decode_gump_response(&mut r),
        0x3A => {
            let _len = r.read_u16_be()?;
            let skill = r.read_u16_be()?;
            let raw_lock = r.read_u8()?;
            let lock = SkillLock::from_wire(raw_lock).ok_or(ProtocolError::FieldOutOfRange {
                field: "0x3A skill lock",
                value: u32::from(raw_lock),
            })?;
            Ok(ClientPacket::SkillLockRequest { skill, lock })
        }
        0xAD => decode_unicode_speech_request(&mut r),
        0x6F => {
            let _len = r.read_u16_be()?;
            let raw = r.read_u8()?;
            let container = r.read_serial()?;
            let action = match raw {
                TRADE_CLOSE => TradeAction::Cancel,
                TRADE_CHECK => TradeAction::Accept(r.read_u32_be()? != 0),
                TRADE_GOLD => TradeAction::Gold {
                    gold: r.read_u32_be()?,
                    platinum: r.read_u32_be()?,
                },
                _ => {
                    return Err(ProtocolError::FieldOutOfRange {
                        field: "0x6F trade action",
                        value: u32::from(raw),
                    });
                }
            };
            Ok(ClientPacket::SecureTrade { container, action })
        }
        0x12 => {
            let _len = r.read_u16_be()?;
            let kind = r.read_u8()?;
            Ok(ClientPacket::TextCommand {
                kind,
                text: r.read_utf8_null(),
            })
        }
        0xBF => {
            let _len = r.read_u16_be()?;
            let subcommand = r.read_u16_be()?;
            if subcommand == CAPABILITIES_SUBCOMMAND {
                return Ok(ClientPacket::Capabilities {
                    announced: read_capabilities(&mut r)?,
                });
            }
            if subcommand == PARTY_SUBCOMMAND {
                return decode_party_request(&mut r).map(ClientPacket::Party);
            }
            if subcommand == STAT_LOCK_SUBCOMMAND {
                let raw_stat = r.read_u8()?;
                let stat = Stat::from_wire(raw_stat).ok_or(ProtocolError::FieldOutOfRange {
                    field: "0xBF 0x1A stat",
                    value: u32::from(raw_stat),
                })?;
                let raw_lock = r.read_u8()?;
                let lock =
                    SkillLock::from_wire(raw_lock).ok_or(ProtocolError::FieldOutOfRange {
                        field: "0xBF 0x1A stat lock",
                        value: u32::from(raw_lock),
                    })?;
                return Ok(ClientPacket::StatLockRequest { stat, lock });
            }
            let payload = r.read_bytes(r.remaining())?.to_vec();
            Ok(ClientPacket::GeneralInfo {
                subcommand,
                payload,
            })
        }
        _ => Ok(ClientPacket::Unknown {
            packet_id: id,
            raw: frame.to_vec(),
        }),
    }
}

/// Reads what the server tells a client about its party, after the `0xBF` subcommand.
fn decode_party_news(r: &mut PacketReader<'_>) -> Result<ServerPacket, ProtocolError> {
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
fn party_count(len: usize) -> Result<u8, ProtocolError> {
    u8::try_from(len).map_err(|_| ProtocolError::FieldOutOfRange {
        field: "0xBF 0x06 party size",
        value: u32::try_from(len).unwrap_or(u32::MAX),
    })
}

/// Reads a party request after its `0xBF` subcommand.
fn decode_party_request(r: &mut PacketReader<'_>) -> Result<PartyRequest, ProtocolError> {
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

/// Reads a `0xB1` after its id. Counts are checked against what is left of the frame before
/// anything is allocated, so a forged count cannot make the server reserve gigabytes.
fn decode_gump_response(r: &mut PacketReader<'_>) -> Result<ClientPacket, ProtocolError> {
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

/// Reads the capability bitset that follows the `0xBF` subcommand. The payload is exactly
/// [`CAPABILITIES_PAYLOAD_LENGTH`] bytes; anything longer is malformed, not a newer layout.
fn read_capabilities(r: &mut PacketReader<'_>) -> Result<Capabilities, ProtocolError> {
    let bits = r.read_u32_be()?;
    if r.remaining() != 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF capabilities payload length",
            value: u32::try_from(CAPABILITIES_PAYLOAD_LENGTH + r.remaining()).unwrap_or(u32::MAX),
        });
    }
    Ok(Capabilities(bits))
}

/// Encodes the capability subcommand; both directions share the layout.
fn encode_capabilities(bits: Capabilities) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 5 + CAPABILITIES_PAYLOAD_LENGTH);
    w.write_u16_be(CAPABILITIES_SUBCOMMAND);
    w.write_u32_be(bits.bits());
    w.finish()
}

/// Decodes `0x00` / `0xF8` Create Character. `0xF8` always carries four skills, so a cut-off
/// `0xF8` fails as truncated instead of being read with three. `0x00` carries three skills in
/// its 104-byte form and four in the 106-byte form that the length table frames from
/// `7.0.18.0` on (`uo_types::packet_table`).
fn decode_create_character(
    r: &mut PacketReader<'_>,
    id: u8,
    frame_len: usize,
) -> Result<ClientPacket, ProtocolError> {
    let skill_count = if id == 0xF8 || frame_len >= CREATE_CHARACTER_EXTENDED_LENGTH {
        4
    } else {
        3
    };
    let _pattern = r.read_u32_be()?; // 0xEDEDEDED
    let _unknown = r.read_u32_be()?; // 0xFFFFFFFF
    let _zero = r.read_u8()?;
    let name = r.read_latin1_fixed(30)?;
    r.skip(2)?;
    let client_flags = r.read_u32_be()?;
    let _one = r.read_u32_be()?;
    let _login_count = r.read_u32_be()?;
    let profession = r.read_u8()?;
    r.skip(15)?;
    let gender_race = r.read_u8()?;
    let strength = r.read_u8()?;
    let dexterity = r.read_u8()?;
    let intelligence = r.read_u8()?;
    let mut skills = Vec::with_capacity(skill_count);
    for _ in 0..skill_count {
        let id = r.read_u8()?;
        let value = r.read_u8()?;
        skills.push((id, value));
    }
    let skin_hue = r.read_u16_be()?;
    let hair_graphic = r.read_u16_be()?;
    let hair_hue = r.read_u16_be()?;
    let beard_graphic = r.read_u16_be()?;
    let beard_hue = r.read_u16_be()?;
    let city_index = r.read_u16_be()?;
    let slot = r.read_u32_be()?; // two zero bytes, then the slot as a u16
    let client_ip = r.read_u32_be()?;
    let shirt_hue = r.read_u16_be()?;
    let pants_hue = r.read_u16_be()?;
    Ok(ClientPacket::CreateCharacter(CharacterCreation {
        name,
        client_flags,
        profession,
        gender_race,
        strength,
        dexterity,
        intelligence,
        skills,
        skin_hue,
        hair_graphic,
        hair_hue,
        beard_graphic,
        beard_hue,
        city_index,
        slot,
        client_ip,
        shirt_hue,
        pants_hue,
    }))
}

/// Decodes packet `0xAD` handling UO's infamous `0xC0` encoded-keywords bitmask quirk.
///
/// When `(raw_type & 0xC0) != 0`:
/// - `speech_type = raw_type & !0xC0`
/// - Followed by a 12-bit packed keyword array (first 12 bits = keyword count, followed by `count` 12-bit IDs)
/// - Followed by a **UTF-8** NUL-terminated string (NOT UTF-16BE!).
///
/// Otherwise:
/// - Followed directly by a **Big-Endian UTF-16** NUL-terminated string.
fn decode_unicode_speech_request(r: &mut PacketReader<'_>) -> Result<ClientPacket, ProtocolError> {
    let _len = r.read_u16_be()?;
    let raw_type = r.read_u8()?;
    let hue = r.read_u16_be()?;
    let font = r.read_u16_be()?;
    let lang = r.read_latin1_fixed(4)?;

    let encoded = (raw_type & 0xC0) != 0;
    let speech_type = raw_type & !0xC0;

    if encoded {
        let header = r.read_u16_be()?;
        let count = usize::from((header & 0xFFF0) >> 4);
        let mut hold = u32::from(header & 0x000F);
        let mut keywords = Vec::with_capacity(count.min(64));

        // Unpack 12-bit keyword IDs (matching ModernUO IncomingMessagePackets.UnicodeSpeech).
        for i in 0..count {
            if i % 2 == 0 {
                let next_byte = u32::from(r.read_u8()?);
                let kw = ((hold << 8) | next_byte) as u16;
                keywords.push(kw);
                hold = 0;
            } else {
                let pair = r.read_u16_be()?;
                let kw = (pair & 0xFFF0) >> 4;
                keywords.push(kw);
                hold = u32::from(pair & 0x000F);
            }
        }
        // Discard trailing nibble byte if odd keyword count left no aligned boundary.
        if count == 0 {
            // Nothing extra to discard; the low nibble of header was unused.
        }
        let text = r.read_utf8_null();
        Ok(ClientPacket::UnicodeSpeechRequest {
            speech_type,
            hue,
            font,
            lang,
            keywords,
            text,
        })
    } else {
        let text = r.read_utf16_be_null();
        Ok(ClientPacket::UnicodeSpeechRequest {
            speech_type,
            hue,
            font,
            lang,
            keywords: Vec::new(),
            text,
        })
    }
}

/// Encodes a Client -> Server packet (used by `uo-smoke` and wire unit tests).
pub fn encode_client_packet(pkt: &ClientPacket) -> Result<Vec<u8>, ProtocolError> {
    match pkt {
        ClientPacket::SeedExtended { seed, version } => {
            let mut w = PacketWriter::fixed(0xEF, 21);
            w.write_u32_be(*seed);
            w.write_u32_be(version.major);
            w.write_u32_be(version.minor);
            w.write_u32_be(version.revision);
            w.write_u32_be(version.prototype);
            w.finish()
        }
        ClientPacket::AccountLogin {
            username,
            password,
            next_login_key,
        } => {
            let mut w = PacketWriter::fixed(0x80, 62);
            w.write_latin1_fixed(username, 30);
            w.write_latin1_fixed(password, 30);
            w.write_u8(*next_login_key);
            w.finish()
        }
        ClientPacket::SelectServer { shard_index } => {
            let mut w = PacketWriter::fixed(0xA0, 3);
            w.write_u16_be(*shard_index);
            w.finish()
        }
        ClientPacket::GameServerLogin {
            auth_id,
            username,
            password,
        } => {
            let mut w = PacketWriter::fixed(0x91, 65);
            w.write_u32_be(*auth_id);
            w.write_latin1_fixed(username, 30);
            w.write_latin1_fixed(password, 30);
            w.finish()
        }
        ClientPacket::LoginCharacter {
            name,
            client_flags,
            slot,
            client_ip,
        } => {
            let mut w = PacketWriter::fixed(0x5D, 73);
            w.write_u32_be(0xEDED_EDED);
            w.write_latin1_fixed(name, 30);
            w.write_u16_be(0);
            w.write_u32_be(*client_flags);
            w.write_u32_be(0);
            w.write_u32_be(0);
            w.write_zeros(16);
            w.write_u32_be(*slot);
            w.write_u32_be(*client_ip);
            w.finish()
        }
        ClientPacket::CreateCharacter(c) => {
            // `0xF8` with four skills, as clients from 7.0.16.0 send it. Three skills give the
            // 104-byte `0x00` that older clients send; connections from 7.0.18.0 on frame `0x00`
            // as 106 bytes, so it must not be sent to them.
            let (id, len) = if c.skills.len() >= 4 {
                (0xF8, CREATE_CHARACTER_EXTENDED_LENGTH)
            } else {
                (0x00, CREATE_CHARACTER_LENGTH)
            };
            let skill_count = if id == 0xF8 { 4 } else { 3 };
            let mut w = PacketWriter::fixed(id, len);
            w.write_u32_be(0xEDED_EDED);
            w.write_u32_be(0xFFFF_FFFF);
            w.write_u8(0);
            w.write_latin1_fixed(&c.name, 30);
            w.write_zeros(2);
            w.write_u32_be(c.client_flags);
            w.write_u32_be(1);
            w.write_u32_be(0);
            w.write_u8(c.profession);
            w.write_zeros(15);
            w.write_u8(c.gender_race);
            w.write_u8(c.strength);
            w.write_u8(c.dexterity);
            w.write_u8(c.intelligence);
            for i in 0..skill_count {
                let (id, value) = c.skills.get(i).copied().unwrap_or((0, 0));
                w.write_u8(id);
                w.write_u8(value);
            }
            w.write_u16_be(c.skin_hue);
            w.write_u16_be(c.hair_graphic);
            w.write_u16_be(c.hair_hue);
            w.write_u16_be(c.beard_graphic);
            w.write_u16_be(c.beard_hue);
            w.write_u16_be(c.city_index);
            w.write_u32_be(c.slot);
            w.write_u32_be(c.client_ip);
            w.write_u16_be(c.shirt_hue);
            w.write_u16_be(c.pants_hue);
            w.finish()
        }
        ClientPacket::DeleteCharacter {
            password,
            index,
            client_ip,
        } => {
            let mut w = PacketWriter::fixed(0x83, 39);
            w.write_latin1_fixed(password, 30);
            w.write_u32_be(*index);
            w.write_u32_be(*client_ip);
            w.finish()
        }
        ClientPacket::ClientVersionReport { version } => {
            let mut w = PacketWriter::dynamic(0xBD, 16);
            w.write_bytes(version.as_bytes());
            w.write_u8(0);
            w.finish()
        }
        ClientPacket::Ping { sequence } => {
            let mut w = PacketWriter::fixed(0x73, 2);
            w.write_u8(*sequence);
            w.finish()
        }
        ClientPacket::ResyncRequest => {
            let mut w = PacketWriter::fixed(0x22, 3);
            w.write_u8(0);
            w.write_u8(0);
            w.finish()
        }
        ClientPacket::MoveRequest {
            direction,
            running,
            sequence,
            fastwalk_key,
        } => {
            let mut w = PacketWriter::fixed(0x02, 7);
            w.write_u8(direction.to_wire(*running));
            w.write_u8(*sequence);
            w.write_u32_be(*fastwalk_key);
            w.finish()
        }
        ClientPacket::AttackRequest { serial } => {
            let mut w = PacketWriter::fixed(0x05, 5);
            w.write_serial(*serial);
            w.finish()
        }
        ClientPacket::WarModeRequest { war_mode } => {
            let mut w = PacketWriter::fixed(0x72, 5);
            w.write_u8(u8::from(*war_mode));
            w.write_bytes(&[0x00, 0x32, 0x00]);
            w.finish()
        }
        ClientPacket::StatusRequest { request, serial } => {
            let mut w = PacketWriter::fixed(0x34, 10);
            w.write_u32_be(STATUS_REQUEST_PATTERN);
            w.write_u8(request.to_wire());
            w.write_serial(*serial);
            w.finish()
        }
        ClientPacket::GumpResponse {
            serial,
            gump_id,
            button,
            switches,
            texts,
        } => {
            let mut w = PacketWriter::dynamic(0xB1, 23 + switches.len() * 4);
            w.write_serial(*serial);
            w.write_u32_be(*gump_id);
            w.write_u32_be(*button);
            w.write_u32_be(switches.len() as u32);
            for switch in switches {
                w.write_u32_be(*switch);
            }
            w.write_u32_be(texts.len() as u32);
            for entry in texts {
                let units: Vec<u16> = entry.text.encode_utf16().collect();
                let len =
                    u16::try_from(units.len()).map_err(|_| ProtocolError::FieldOutOfRange {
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
        ClientPacket::DoubleClick { serial, paperdoll } => {
            let mut w = PacketWriter::fixed(0x06, 5);
            let bit = if *paperdoll { PAPERDOLL_REQUEST_BIT } else { 0 };
            w.write_u32_be(serial.0 | bit);
            w.finish()
        }
        ClientPacket::TargetResponse {
            cursor_type,
            cursor,
            flags,
            serial,
            x,
            y,
            z,
            graphic,
        } => {
            let mut w = PacketWriter::fixed(0x6C, 19);
            w.write_u8(*cursor_type);
            w.write_u32_be(*cursor);
            w.write_u8(*flags);
            w.write_serial(*serial);
            w.write_u16_be(*x);
            w.write_u16_be(*y);
            w.write_i16_be(i16::from(*z));
            w.write_u16_be(*graphic);
            w.finish()
        }
        ClientPacket::SingleClick { serial } => {
            let mut w = PacketWriter::fixed(0x09, 5);
            w.write_serial(*serial);
            w.finish()
        }
        ClientPacket::TextCommand { kind, text } => {
            let mut w = PacketWriter::dynamic(0x12, 5 + text.len());
            w.write_u8(*kind);
            w.write_bytes(text.as_bytes());
            w.write_u8(0);
            w.finish()
        }
        ClientPacket::SkillLockRequest { skill, lock } => {
            let mut w = PacketWriter::dynamic(0x3A, 6);
            w.write_u16_be(*skill);
            w.write_u8(lock.to_wire());
            w.finish()
        }
        ClientPacket::Party(request) => {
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
        ClientPacket::SecureTrade { container, action } => {
            let mut w = PacketWriter::dynamic(0x6F, 16);
            match action {
                TradeAction::Cancel => {
                    w.write_u8(TRADE_CLOSE);
                    w.write_serial(*container);
                }
                TradeAction::Accept(accepted) => {
                    w.write_u8(TRADE_CHECK);
                    w.write_serial(*container);
                    w.write_u32_be(u32::from(*accepted));
                }
                TradeAction::Gold { gold, platinum } => {
                    w.write_u8(TRADE_GOLD);
                    w.write_serial(*container);
                    w.write_u32_be(*gold);
                    w.write_u32_be(*platinum);
                }
            }
            w.finish()
        }
        ClientPacket::StatLockRequest { stat, lock } => {
            let mut w = PacketWriter::dynamic(0xBF, 7);
            w.write_u16_be(STAT_LOCK_SUBCOMMAND);
            w.write_u8(stat.to_wire());
            w.write_u8(lock.to_wire());
            w.finish()
        }
        ClientPacket::UnicodeSpeechRequest {
            speech_type,
            hue,
            font,
            lang,
            keywords,
            text,
        } => {
            let mut w = PacketWriter::dynamic(0xAD, 32 + text.len() * 2);
            if keywords.is_empty() {
                w.write_u8(*speech_type & !0xC0);
                w.write_u16_be(*hue);
                w.write_u16_be(*font);
                w.write_latin1_fixed(lang, 4);
                w.write_utf16_be_null(text);
            } else {
                w.write_u8((*speech_type & !0xC0) | 0xC0);
                w.write_u16_be(*hue);
                w.write_u16_be(*font);
                w.write_latin1_fixed(lang, 4);
                // Pack 12-bit count + keyword IDs.
                let mut bit_buf: u32 = (keywords.len() as u32) & 0x0FFF;
                let mut bits: u32 = 12;
                for &kw in keywords {
                    bit_buf = (bit_buf << 12) | (u32::from(kw) & 0x0FFF);
                    bits += 12;
                    while bits >= 8 {
                        bits -= 8;
                        w.write_u8((bit_buf >> bits) as u8);
                    }
                }
                if bits > 0 {
                    w.write_u8((bit_buf << (8 - bits)) as u8);
                }
                w.write_bytes(text.as_bytes());
                w.write_u8(0);
            }
            w.finish()
        }
        ClientPacket::Capabilities { announced } => encode_capabilities(*announced),
        ClientPacket::FineMoveRequest {
            direction,
            running,
            sequence,
            fastwalk_key,
            units,
            facing,
        } => fine::encode_fine_move_request(
            *direction,
            *running,
            *sequence,
            *fastwalk_key,
            *units,
            *facing,
        ),
        ClientPacket::GeneralInfo {
            subcommand,
            payload,
        } => {
            let mut w = PacketWriter::dynamic(0xBF, 5 + payload.len());
            w.write_u16_be(*subcommand);
            w.write_bytes(payload);
            w.finish()
        }
        ClientPacket::Unknown { raw, .. } => Ok(raw.clone()),
    }
}

/// Encodes a Server -> Client packet into its uncompressed wire representation.
///
/// Remember (RFC-0002): Huffman compression is applied by `uo-net` **after** encoding,
/// strictly for `InGame` / post-`0x91` packets.
pub fn encode_server_packet(pkt: &ServerPacket) -> Result<Vec<u8>, ProtocolError> {
    match pkt {
        ServerPacket::AccountLoginRejected { reason } => {
            let mut w = PacketWriter::fixed(0x82, 2);
            w.write_u8(*reason as u8);
            w.finish()
        }
        ServerPacket::ServerList { flags, servers } => {
            let mut w = PacketWriter::dynamic(0xA8, 6 + servers.len() * 40);
            w.write_u8(*flags);
            w.write_u16_be(servers.len() as u16);
            for s in servers {
                w.write_u16_be(s.index);
                w.write_latin1_fixed(&s.name, 32);
                w.write_u8(s.full_percent);
                w.write_i8(s.time_zone);
                // UO quirk: 0xA8 carries IPv4 in REVERSED octet order [d, c, b, a].
                w.write_ipv4_reversed(s.address);
            }
            w.finish()
        }
        ServerPacket::PlayServerRelay {
            address,
            port,
            auth_id,
        } => {
            let mut w = PacketWriter::fixed(0x8C, 11);
            // UO quirk: 0x8C carries IPv4 in NORMAL octet order [a, b, c, d].
            w.write_ipv4_normal(*address);
            w.write_u16_be(*port);
            w.write_u32_be(*auth_id);
            w.finish()
        }
        ServerPacket::SupportedFeatures { flags, extended } => {
            if *extended {
                let mut w = PacketWriter::fixed(0xB9, 5);
                w.write_u32_be(*flags);
                w.finish()
            } else {
                let mut w = PacketWriter::fixed(0xB9, 3);
                w.write_u16_be(*flags as u16);
                w.finish()
            }
        }
        ServerPacket::CharacterList {
            characters,
            cities,
            flags,
            new_format,
        } => {
            let text_len = if *new_format { 32 } else { 31 };
            let count = characters.len().max(5);
            let mut w = PacketWriter::dynamic(0xA9, 16 + count * 60 + cities.len() * 90);
            w.write_u8(count as u8);
            for i in 0..count {
                if let Some(slot) = characters.get(i) {
                    w.write_latin1_fixed(&slot.name, 30);
                } else {
                    w.write_zeros(30);
                }
                w.write_zeros(30); // password field always blank
            }
            w.write_u8(cities.len() as u8);
            for (idx, city) in cities.iter().enumerate() {
                w.write_u8(idx as u8);
                w.write_latin1_fixed(&city.city, text_len);
                w.write_latin1_fixed(&city.building, text_len);
                if *new_format {
                    w.write_i32_be(i32::from(city.location.x));
                    w.write_i32_be(i32::from(city.location.y));
                    w.write_i32_be(i32::from(city.location.z));
                    w.write_u32_be(u32::from(city.facet.id()));
                    w.write_u32_be(city.description_cliloc);
                    w.write_u32_be(0);
                }
            }
            w.write_u32_be(*flags);
            if *new_format {
                w.write_i16_be(-1);
            }
            w.finish()
        }
        ServerPacket::ClientVersionRequest => Ok(vec![0xBD, 0x00, 0x03]),
        ServerPacket::LoginConfirm {
            serial,
            body,
            pos,
            direction,
            map_width,
            map_height,
        } => {
            let mut w = PacketWriter::fixed(0x1B, 37);
            w.write_serial(*serial);
            w.write_u32_be(0);
            w.write_u16_be(*body);
            w.write_u16_be(pos.x);
            w.write_u16_be(pos.y);
            w.write_i16_be(i16::from(pos.z));
            w.write_u8(direction.to_wire(false));
            w.write_u8(0);
            w.write_u32_be(0xFFFF_FFFF);
            w.write_u32_be(0);
            w.write_u16_be(*map_width);
            w.write_u16_be(*map_height);
            w.write_zeros(6); // pad to exact 37 bytes
            w.finish()
        }
        ServerPacket::DrawGamePlayer {
            serial,
            body,
            hue,
            flags,
            pos,
            direction,
        } => {
            let mut w = PacketWriter::fixed(0x20, 19);
            w.write_serial(*serial);
            w.write_u16_be(*body);
            w.write_u8(0); // graphic inc
            w.write_u16_be(*hue);
            w.write_u8(*flags);
            w.write_u16_be(pos.x);
            w.write_u16_be(pos.y);
            w.write_u16_be(0); // server ID
            w.write_u8(direction.to_wire(false));
            w.write_i8(pos.z);
            w.finish()
        }
        ServerPacket::CapabilitiesAccepted { accepted } => encode_capabilities(*accepted),
        ServerPacket::UohdFraming { version } => {
            fine::encode_offer(UOHD_FRAMING_SUBCOMMAND, *version)
        }
        ServerPacket::UohdPolicy { sub_tiles } => {
            fine::encode_offer(UOHD_POLICY_SUBCOMMAND, fine::policy_flags(*sub_tiles))
        }
        ServerPacket::Fine { packet, spot } => fine::encode_fine(packet, *spot),
        ServerPacket::StatLocks { serial, locks } => {
            let mut w = PacketWriter::dynamic(0xBF, 12);
            w.write_u16_be(EXTENDED_STATS_SUBCOMMAND);
            w.write_u8(STAT_LOCKS_TYPE);
            w.write_serial(*serial);
            w.write_u8(0); // no gump refresh asked
            let [strength, dexterity, intelligence] = locks.map(SkillLock::to_wire);
            w.write_u8(strength << 4 | dexterity << 2 | intelligence);
            w.finish()
        }
        ServerPacket::MapChange { facet } => {
            let mut w = PacketWriter::dynamic(0xBF, 6);
            w.write_u16_be(0x0008);
            w.write_u8(facet.id());
            w.finish()
        }
        ServerPacket::LoginComplete => Ok(vec![0x55]),
        ServerPacket::PingAck { sequence } => {
            let mut w = PacketWriter::fixed(0x73, 2);
            w.write_u8(*sequence);
            w.finish()
        }
        ServerPacket::MoveAck {
            sequence,
            notoriety,
        } => {
            let mut w = PacketWriter::fixed(0x22, 3);
            w.write_u8(*sequence);
            w.write_u8(*notoriety as u8);
            w.finish()
        }
        ServerPacket::MoveReject {
            sequence,
            pos,
            direction,
        } => {
            let mut w = PacketWriter::fixed(0x21, 8);
            w.write_u8(*sequence);
            w.write_u16_be(pos.x);
            w.write_u16_be(pos.y);
            w.write_u8(direction.to_wire(false));
            w.write_i8(pos.z);
            w.finish()
        }
        ServerPacket::MobileMoving {
            serial,
            body,
            pos,
            direction,
            running,
            hue,
            flags,
            notoriety,
        } => {
            let mut w = PacketWriter::fixed(0x77, 17);
            w.write_serial(*serial);
            w.write_u16_be(*body);
            w.write_u16_be(pos.x);
            w.write_u16_be(pos.y);
            w.write_i8(pos.z);
            w.write_u8(direction.to_wire(*running));
            w.write_u16_be(*hue);
            w.write_u8(*flags);
            w.write_u8(*notoriety as u8);
            w.finish()
        }
        ServerPacket::MobileIncoming {
            serial,
            body,
            pos,
            direction,
            hue,
            flags,
            notoriety,
            items,
            item_hues,
        } => {
            let mut w = PacketWriter::dynamic(0x78, 23 + items.len() * 9);
            w.write_serial(*serial);
            w.write_u16_be(*body);
            w.write_u16_be(pos.x);
            w.write_u16_be(pos.y);
            w.write_i8(pos.z);
            w.write_u8(direction.to_wire(false));
            w.write_u16_be(*hue);
            w.write_u8(*flags);
            w.write_u8(*notoriety as u8);
            for item in items {
                if item.graphic & MOBILE_ITEM_HUE_FLAG != 0 {
                    return Err(ProtocolError::FieldOutOfRange {
                        field: "0x78 item graphic",
                        value: u32::from(item.graphic),
                    });
                }
                w.write_serial(item.serial);
                if *item_hues {
                    w.write_u16_be(item.graphic);
                    w.write_u8(item.layer.to_wire());
                    w.write_u16_be(item.hue);
                } else if item.hue != 0 {
                    w.write_u16_be(item.graphic | MOBILE_ITEM_HUE_FLAG);
                    w.write_u8(item.layer.to_wire());
                    w.write_u16_be(item.hue);
                } else {
                    w.write_u16_be(item.graphic);
                    w.write_u8(item.layer.to_wire());
                }
            }
            w.write_u32_be(0); // end of the item list
            w.finish()
        }
        ServerPacket::CharacterListUpdate { characters } => {
            let count = characters.len().max(5);
            let mut w = PacketWriter::dynamic(0x86, 4 + count * 60);
            w.write_u8(
                u8::try_from(count).map_err(|_| ProtocolError::PacketTooLarge {
                    len: 4 + count * 60,
                })?,
            );
            for i in 0..count {
                match characters.get(i) {
                    Some(slot) => w.write_latin1_fixed(&slot.name, 30),
                    None => w.write_zeros(30),
                }
                w.write_zeros(30); // password field always blank
            }
            w.finish()
        }
        ServerPacket::CharacterDeleteRefused { reason } => {
            let mut w = PacketWriter::fixed(0x85, 2);
            w.write_u8(*reason as u8);
            w.finish()
        }
        ServerPacket::PopupMessage { popup } => {
            let mut w = PacketWriter::fixed(0x53, 2);
            w.write_u8(popup.to_wire());
            w.finish()
        }
        ServerPacket::WornItem {
            serial,
            graphic,
            layer,
            mobile,
            hue,
        } => {
            let mut w = PacketWriter::fixed(0x2E, 15);
            w.write_serial(*serial);
            w.write_u16_be(*graphic);
            w.write_u8(0);
            w.write_u8(layer.to_wire());
            w.write_serial(*mobile);
            w.write_u16_be(*hue);
            w.finish()
        }
        ServerPacket::WorldItem { item, layout } => encode_world_item(item, *layout),
        ServerPacket::OpenContainer {
            serial,
            gump,
            high_seas,
        } => {
            let len = if *high_seas {
                OPEN_CONTAINER_HIGH_SEAS_LENGTH
            } else {
                OPEN_CONTAINER_LENGTH
            };
            let mut w = PacketWriter::fixed(0x24, len);
            w.write_serial(*serial);
            w.write_u16_be(*gump);
            if *high_seas {
                w.write_u16_be(OPEN_CONTAINER_HIGH_SEAS_TRAILER);
            }
            w.finish()
        }
        ServerPacket::ContainerItem { item, grid } => {
            let len = if *grid {
                ADD_ITEM_TO_CONTAINER_GRID_LENGTH
            } else {
                ADD_ITEM_TO_CONTAINER_LENGTH
            };
            let mut w = PacketWriter::fixed(0x25, len);
            write_contained_item(&mut w, item, *grid);
            w.finish()
        }
        ServerPacket::ContainerContents { items, grid } => {
            let count = u16::try_from(items.len()).map_err(|_| ProtocolError::FieldOutOfRange {
                field: "0x3C item count",
                value: u32::try_from(items.len()).unwrap_or(u32::MAX),
            })?;
            let each = contained_item_len(*grid);
            let mut w = PacketWriter::dynamic(0x3C, 5 + items.len() * each);
            w.write_u16_be(count);
            for item in items {
                write_contained_item(&mut w, item, *grid);
            }
            w.finish()
        }
        ServerPacket::VendorBuyList { container, wares } => {
            let count = u8::try_from(wares.len()).map_err(|_| ProtocolError::FieldOutOfRange {
                field: "0x74 ware count",
                value: u32::try_from(wares.len()).unwrap_or(u32::MAX),
            })?;
            let mut w = PacketWriter::dynamic(0x74, 8 + wares.len() * 64);
            w.write_serial(*container);
            w.write_u8(count);
            for ware in wares {
                let name: Vec<u8> = ware
                    .name
                    .chars()
                    .take(MAX_WARE_NAME)
                    .map(|ch| u8::try_from(u32::from(ch)).unwrap_or(b'?'))
                    .collect();
                w.write_u32_be(ware.price);
                // The length counts the NUL that ends the name.
                w.write_u8(u8::try_from(name.len() + 1).unwrap_or(u8::MAX));
                w.write_bytes(&name);
                w.write_u8(0);
            }
            w.finish()
        }
        ServerPacket::VendorSellList { vendor, offers } => {
            let count =
                u16::try_from(offers.len()).map_err(|_| ProtocolError::FieldOutOfRange {
                    field: "0x9E offer count",
                    value: u32::try_from(offers.len()).unwrap_or(u32::MAX),
                })?;
            let mut w = PacketWriter::dynamic(0x9E, 9 + offers.len() * 64);
            w.write_serial(*vendor);
            w.write_u16_be(count);
            for offer in offers {
                let name: Vec<u8> = offer
                    .name
                    .chars()
                    .take(MAX_WARE_NAME)
                    .map(|ch| {
                        u8::try_from(u32::from(ch))
                            .ok()
                            .filter(u8::is_ascii)
                            .unwrap_or(b'?')
                    })
                    .collect();
                w.write_serial(offer.serial);
                w.write_u16_be(offer.graphic);
                w.write_u16_be(offer.hue);
                w.write_u16_be(offer.amount);
                w.write_u16_be(offer.price);
                w.write_u16_be(u16::try_from(name.len()).unwrap_or(u16::MAX));
                w.write_bytes(&name);
            }
            w.finish()
        }
        ServerPacket::EndVendorBuy { vendor } => {
            let mut w = PacketWriter::dynamic(0x3B, 8);
            w.write_serial(*vendor);
            w.write_u8(0);
            w.finish()
        }
        ServerPacket::PartyMembers { members } => {
            let count = party_count(members.len())?;
            let mut w = PacketWriter::dynamic(0xBF, 7 + members.len() * 4);
            w.write_u16_be(PARTY_SUBCOMMAND);
            w.write_u8(PARTY_ADD);
            w.write_u8(count);
            for &member in members {
                w.write_serial(member);
            }
            w.finish()
        }
        ServerPacket::PartyRemoved { removed, members } => {
            let count = party_count(members.len())?;
            let mut w = PacketWriter::dynamic(0xBF, 11 + members.len() * 4);
            w.write_u16_be(PARTY_SUBCOMMAND);
            w.write_u8(PARTY_REMOVE);
            w.write_u8(count);
            w.write_serial(*removed);
            for &member in members {
                w.write_serial(member);
            }
            w.finish()
        }
        ServerPacket::PartyText {
            from,
            text,
            private,
        } => {
            let mut w = PacketWriter::dynamic(0xBF, 12 + text.len() * 2);
            w.write_u16_be(PARTY_SUBCOMMAND);
            w.write_u8(if *private { PARTY_TELL } else { PARTY_SAY });
            w.write_serial(*from);
            w.write_utf16_be_null(text);
            w.finish()
        }
        ServerPacket::PartyInvite { leader } => {
            let mut w = PacketWriter::dynamic(0xBF, 10);
            w.write_u16_be(PARTY_SUBCOMMAND);
            w.write_u8(PARTY_INVITE);
            w.write_serial(*leader);
            w.finish()
        }
        ServerPacket::TradeOpen {
            partner,
            mine,
            theirs,
            name,
        } => {
            let mut w = PacketWriter::dynamic(0x6F, TRADE_OPEN_LEN);
            w.write_u8(TRADE_OPEN);
            w.write_serial(*partner);
            w.write_serial(*mine);
            w.write_serial(*theirs);
            w.write_u8(1);
            w.write_latin1_fixed(name, TRADE_NAME_WIDTH);
            w.finish()
        }
        ServerPacket::TradeClose { container } => {
            let mut w = PacketWriter::dynamic(0x6F, TRADE_UPDATE_LEN);
            w.write_u8(TRADE_CLOSE);
            w.write_serial(*container);
            w.write_zeros(9);
            w.finish()
        }
        ServerPacket::TradeChecks {
            container,
            mine,
            theirs,
        } => {
            let mut w = PacketWriter::dynamic(0x6F, TRADE_UPDATE_LEN);
            w.write_u8(TRADE_CHECK);
            w.write_serial(*container);
            w.write_u32_be(u32::from(*mine));
            w.write_u32_be(u32::from(*theirs));
            w.write_u8(0);
            w.finish()
        }
        ServerPacket::RemoveEntity { serial } => {
            let mut w = PacketWriter::fixed(0x1D, 5);
            w.write_serial(*serial);
            w.finish()
        }
        ServerPacket::LiftReject { reason } => {
            let mut w = PacketWriter::fixed(0x27, 2);
            w.write_u8(reason.to_wire());
            w.finish()
        }
        ServerPacket::DropAck => PacketWriter::fixed(0x29, 1).finish(),
        ServerPacket::WarModeAck { war_mode } => {
            let mut w = PacketWriter::fixed(0x72, 5);
            w.write_u8(u8::from(*war_mode));
            w.write_bytes(&[0x00, 0x32, 0x00]);
            w.finish()
        }
        ServerPacket::ChangeCombatant { combatant } => {
            let mut w = PacketWriter::fixed(0xAA, 5);
            w.write_serial(*combatant);
            w.finish()
        }
        ServerPacket::Swing { attacker, defender } => {
            let mut w = PacketWriter::fixed(0x2F, 10);
            w.write_u8(0);
            w.write_serial(*attacker);
            w.write_serial(*defender);
            w.finish()
        }
        ServerPacket::MobileAnimation {
            serial,
            action,
            frame_count,
            repeat_count,
            forward,
            repeat,
            delay,
        } => {
            let mut w = PacketWriter::fixed(0x6E, 14);
            w.write_serial(*serial);
            w.write_u16_be(*action);
            w.write_u16_be(*frame_count);
            w.write_u16_be(*repeat_count);
            // The wire carries "reverse", not "forward".
            w.write_u8(u8::from(!*forward));
            w.write_u8(u8::from(*repeat));
            w.write_u8(*delay);
            w.finish()
        }
        ServerPacket::Healthbar {
            serial,
            color,
            value,
        } => {
            // ModernUO `HealthbarPoison`: one entry, so a count of 1.
            let mut w = PacketWriter::dynamic(0x17, 12);
            w.write_serial(*serial);
            w.write_u16_be(1);
            w.write_u16_be(*color);
            w.write_u8(*value);
            w.finish()
        }
        ServerPacket::Damage { serial, amount } => {
            let mut w = PacketWriter::fixed(0x0B, 7);
            w.write_serial(*serial);
            w.write_u16_be(*amount);
            w.finish()
        }
        ServerPacket::UpdateHits {
            serial,
            hits_max,
            hits,
        } => {
            let mut w = PacketWriter::fixed(0xA1, 9);
            w.write_serial(*serial);
            w.write_u16_be(*hits_max);
            w.write_u16_be(*hits);
            w.finish()
        }
        ServerPacket::UpdateMana {
            serial,
            mana_max,
            mana,
        } => {
            let mut w = PacketWriter::fixed(0xA2, 9);
            w.write_serial(*serial);
            w.write_u16_be(*mana_max);
            w.write_u16_be(*mana);
            w.finish()
        }
        ServerPacket::UpdateStamina {
            serial,
            stam_max,
            stam,
        } => {
            let mut w = PacketWriter::fixed(0xA3, 9);
            w.write_serial(*serial);
            w.write_u16_be(*stam_max);
            w.write_u16_be(*stam);
            w.finish()
        }
        ServerPacket::DeathAnimation { killed, corpse } => {
            let mut w = PacketWriter::fixed(0xAF, 13);
            w.write_serial(*killed);
            w.write_serial(*corpse);
            w.write_u32_be(0);
            w.finish()
        }
        ServerPacket::DeathStatus { action } => {
            let mut w = PacketWriter::fixed(0x2C, 2);
            w.write_u8(*action);
            w.finish()
        }
        ServerPacket::CorpseClothing { corpse, items } => {
            let mut w = PacketWriter::dynamic(0x89, 8 + items.len() * 5);
            w.write_serial(*corpse);
            for (layer, item) in items {
                // The client reads each layer one past its number, and `0` ends the list.
                w.write_u8(layer.to_wire() + 1);
                w.write_serial(*item);
            }
            w.write_u8(0);
            w.finish()
        }
        ServerPacket::TargetCursor {
            ground,
            cursor,
            flags,
        } => {
            let mut w = PacketWriter::fixed(0x6C, 19);
            w.write_u8(if *ground {
                TARGET_GROUND
            } else {
                TARGET_OBJECT
            });
            w.write_u32_be(*cursor);
            w.write_u8(flags.to_wire());
            w.write_zeros(12);
            w.finish()
        }
        ServerPacket::PlaySound { sound, pos } => {
            let mut w = PacketWriter::fixed(0x54, 12);
            // Mode 1 plays once; 0 would repeat.
            w.write_u8(1);
            w.write_u16_be(*sound);
            // Volume, left at the client's default.
            w.write_u16_be(0);
            w.write_u16_be(pos.x);
            w.write_u16_be(pos.y);
            w.write_i16_be(i16::from(pos.z));
            w.finish()
        }
        ServerPacket::GlobalLight { level } => {
            let mut w = PacketWriter::fixed(0x4F, 2);
            w.write_u8(*level);
            w.finish()
        }
        ServerPacket::PersonalLight { serial, level } => {
            let mut w = PacketWriter::fixed(0x4E, 6);
            w.write_serial(*serial);
            w.write_u8(*level);
            w.finish()
        }
        ServerPacket::Season { season, play_sound } => {
            let mut w = PacketWriter::fixed(0xBC, 3);
            w.write_u8(*season);
            w.write_u8(u8::from(*play_sound));
            w.finish()
        }
        ServerPacket::PlayMusic { music } => {
            let mut w = PacketWriter::fixed(0x6D, 3);
            w.write_u16_be(*music);
            w.finish()
        }
        ServerPacket::SetWeather {
            kind,
            density,
            temperature,
        } => {
            let mut w = PacketWriter::fixed(0x65, 4);
            w.write_u8(*kind);
            w.write_u8(*density);
            w.write_u8(*temperature);
            w.finish()
        }
        ServerPacket::SkillList { skills } => {
            let mut w = PacketWriter::dynamic(0x3A, 6 + skills.len() * 9);
            w.write_u8(SKILL_LIST_WITH_CAPS);
            for skill in skills {
                // The full list counts skills from one, so a `0` id can end it.
                let wire_id = skill
                    .id
                    .checked_add(1)
                    .ok_or(ProtocolError::FieldOutOfRange {
                        field: "0x3A skill id",
                        value: u32::from(skill.id),
                    })?;
                w.write_u16_be(wire_id);
                write_skill_values(&mut w, skill);
            }
            w.write_u16_be(0); // end of the list
            w.finish()
        }
        ServerPacket::OpenPaperdoll {
            serial,
            text,
            war_mode,
            can_lift,
        } => {
            let mut w = PacketWriter::fixed(0x88, 66);
            w.write_serial(*serial);
            w.write_latin1_fixed(text, PAPERDOLL_TEXT_WIDTH);
            let mut flags = 0;
            if *war_mode {
                flags |= PAPERDOLL_WAR_MODE;
            }
            if *can_lift {
                flags |= PAPERDOLL_CAN_LIFT;
            }
            w.write_u8(flags);
            w.finish()
        }
        ServerPacket::MobileStatus {
            serial,
            name,
            hits,
            hits_max,
            can_rename,
            details,
        } => {
            let mut w = PacketWriter::dynamic(0x11, 91);
            w.write_serial(*serial);
            w.write_latin1_fixed(name, STATUS_NAME_WIDTH);
            w.write_u16_be(*hits);
            w.write_u16_be(*hits_max);
            w.write_u8(u8::from(*can_rename));
            match details {
                None => w.write_u8(STATUS_COMPACT),
                Some(d) => {
                    w.write_u8(STATUS_WITH_DETAILS);
                    w.write_u8(u8::from(d.female));
                    for v in [
                        d.strength,
                        d.dexterity,
                        d.intelligence,
                        d.stamina,
                        d.stamina_max,
                        d.mana,
                        d.mana_max,
                    ] {
                        w.write_u16_be(v);
                    }
                    w.write_u32_be(d.gold);
                    w.write_u16_be(d.armor);
                    w.write_u16_be(d.weight);
                    w.write_u16_be(d.weight_max);
                    w.write_u8(d.race);
                    w.write_u16_be(d.stat_cap);
                    w.write_u8(d.followers);
                    w.write_u8(d.followers_max);
                    for v in [
                        d.fire_resist,
                        d.cold_resist,
                        d.poison_resist,
                        d.energy_resist,
                        d.luck,
                        d.damage_min,
                        d.damage_max,
                    ] {
                        w.write_u16_be(v);
                    }
                    w.write_u32_be(d.tithing);
                }
            }
            w.finish()
        }
        ServerPacket::SkillUpdate { skill } => {
            let mut w = PacketWriter::dynamic(0x3A, 13);
            w.write_u8(SKILL_UPDATE_WITH_CAP);
            w.write_u16_be(skill.id);
            write_skill_values(&mut w, skill);
            w.finish()
        }
        ServerPacket::UnicodeMessage {
            serial,
            graphic,
            msg_type,
            hue,
            font,
            lang,
            name,
            text,
        } => {
            let effective_hue = if *hue == 0 { 0x03B2 } else { *hue };
            let mut w = PacketWriter::dynamic(0xAE, 48 + text.len() * 2 + 2);
            w.write_serial(*serial);
            w.write_u16_be(*graphic);
            w.write_u8(*msg_type);
            w.write_u16_be(effective_hue);
            w.write_u16_be(*font);
            w.write_latin1_fixed(if lang.is_empty() { "ENU" } else { lang }, 4);
            w.write_latin1_fixed(name, 30);
            w.write_utf16_be_null(text);
            w.finish()
        }
        ServerPacket::CompressedGump {
            serial,
            gump_id,
            x,
            y,
            layout,
            texts,
        } => {
            let mut layout_raw = layout.as_bytes().to_vec();
            layout_raw.push(0); // NUL-terminated ASCII layout
            let layout_compressed = zlib_compress(&layout_raw)?;

            let mut text_raw = Vec::new();
            for line in texts {
                let units: Vec<u16> = line.encode_utf16().collect();
                text_raw.extend_from_slice(&(units.len() as u16).to_be_bytes());
                for u in units {
                    text_raw.extend_from_slice(&u.to_be_bytes());
                }
            }
            let text_compressed = if texts.is_empty() {
                Vec::new()
            } else {
                zlib_compress(&text_raw)?
            };

            let mut w =
                PacketWriter::dynamic(0xDD, 32 + layout_compressed.len() + text_compressed.len());
            w.write_serial(*serial);
            w.write_u32_be(*gump_id);
            w.write_i32_be(*x);
            w.write_i32_be(*y);
            w.write_u32_be((layout_compressed.len() + 4) as u32);
            w.write_u32_be(layout_raw.len() as u32);
            w.write_bytes(&layout_compressed);
            w.write_u32_be(texts.len() as u32);
            if !texts.is_empty() {
                w.write_u32_be((text_compressed.len() + 4) as u32);
                w.write_u32_be(text_raw.len() as u32);
                w.write_bytes(&text_compressed);
            }
            w.finish()
        }
    }
}

/// Bit `0x8000` of an item graphic in `0x78`: on clients before `7.0.33.1` it says a hue follows.
const MOBILE_ITEM_HUE_FLAG: u16 = 0x8000;

/// `0x1A`: serial bit that says an amount follows the graphic.
const WORLD_ITEM_AMOUNT_FLAG: u32 = 0x8000_0000;
/// `0x1A`: graphic bit that says a graphic increment byte follows.
const WORLD_ITEM_GRAPHIC_INC_FLAG: u16 = 0x8000;
/// `0x1A`: the lowest graphic ClassicUO treats as a multi.
const WORLD_ITEM_MULTI_GRAPHIC: u16 = 0x4000;
/// `0x1A`: `x` bit that says a direction byte follows; also the bound on `x` in both layouts.
const WORLD_ITEM_DIRECTION_FLAG: u16 = 0x8000;
/// `0x1A`: `y` bit that says a hue follows.
const WORLD_ITEM_HUE_FLAG: u16 = 0x8000;
/// `0x1A`: `y` bit that says a flags byte follows; with the hue bit, the bound on `y`.
const WORLD_ITEM_FLAGS_FLAG: u16 = 0x4000;
/// `0xF3`: the data type of an item (`0x02` is a multi).
const WORLD_ITEM_TYPE_ITEM: u8 = 0x00;

/// Checks what both World Item layouts need of an item before writing it.
fn check_ground_item(item: &GroundItem, layout: WorldItemLayout) -> Result<(), ProtocolError> {
    if item.pos.x >= WORLD_ITEM_DIRECTION_FLAG {
        return Err(ProtocolError::FieldOutOfRange {
            field: "world item x",
            value: u32::from(item.pos.x),
        });
    }
    if item.pos.y >= WORLD_ITEM_FLAGS_FLAG {
        return Err(ProtocolError::FieldOutOfRange {
            field: "world item y",
            value: u32::from(item.pos.y),
        });
    }
    if layout == WorldItemLayout::Legacy {
        if item.serial.raw() & WORLD_ITEM_AMOUNT_FLAG != 0 {
            return Err(ProtocolError::FieldOutOfRange {
                field: "0x1A serial",
                value: item.serial.raw(),
            });
        }
        if item.graphic >= WORLD_ITEM_MULTI_GRAPHIC {
            return Err(ProtocolError::FieldOutOfRange {
                field: "0x1A graphic",
                value: u32::from(item.graphic),
            });
        }
    }
    Ok(())
}

fn encode_world_item(item: &GroundItem, layout: WorldItemLayout) -> Result<Vec<u8>, ProtocolError> {
    check_ground_item(item, layout)?;
    match layout {
        WorldItemLayout::Legacy => {
            let mut w = PacketWriter::dynamic(0x1A, 20);
            w.write_u32_be(item.serial.raw() | WORLD_ITEM_AMOUNT_FLAG);
            w.write_u16_be(item.graphic);
            w.write_u16_be(item.amount);
            let mut x = item.pos.x;
            if item.direction != 0 {
                x |= WORLD_ITEM_DIRECTION_FLAG;
            }
            w.write_u16_be(x);
            let mut y = item.pos.y;
            if item.hue != 0 {
                y |= WORLD_ITEM_HUE_FLAG;
            }
            if item.flags != 0 {
                y |= WORLD_ITEM_FLAGS_FLAG;
            }
            w.write_u16_be(y);
            if item.direction != 0 {
                w.write_u8(item.direction);
            }
            w.write_i8(item.pos.z);
            if item.hue != 0 {
                w.write_u16_be(item.hue);
            }
            if item.flags != 0 {
                w.write_u8(item.flags);
            }
            w.finish()
        }
        WorldItemLayout::StygianAbyss | WorldItemLayout::HighSeas => {
            let high_seas = layout == WorldItemLayout::HighSeas;
            let len = if high_seas {
                WORLD_ITEM_HIGH_SEAS_LENGTH
            } else {
                WORLD_ITEM_STYGIAN_ABYSS_LENGTH
            };
            let mut w = PacketWriter::fixed(0xF3, len);
            w.write_u16_be(0x0001);
            w.write_u8(WORLD_ITEM_TYPE_ITEM);
            w.write_serial(item.serial);
            w.write_u16_be(item.graphic);
            w.write_u8(0); // graphic increment
            w.write_u16_be(item.amount);
            w.write_u16_be(item.amount); // the amount again
            w.write_u16_be(item.pos.x);
            w.write_u16_be(item.pos.y);
            w.write_i8(item.pos.z);
            w.write_u8(item.direction);
            w.write_u16_be(item.hue);
            w.write_u8(item.flags);
            if high_seas {
                w.write_u16_be(0);
            }
            w.finish()
        }
    }
}

/// Longest ware name a `0x74` carries: its length byte also counts the closing NUL.
const MAX_WARE_NAME: usize = 254;

/// `0x24`: what clients `>= 7.0.9.0` read after the gump id (ModernUO writes `0x7D`).
const OPEN_CONTAINER_HIGH_SEAS_TRAILER: u16 = 0x007D;

/// Bytes one item takes in `0x3C`: 19, or 20 with the grid index byte.
fn contained_item_len(grid: bool) -> usize {
    ADD_ITEM_TO_CONTAINER_LENGTH - 1 + usize::from(grid)
}

/// Writes one item of `0x25` or `0x3C` (everything after the packet header).
fn write_contained_item(w: &mut PacketWriter, item: &ContainedItem, grid: bool) {
    w.write_serial(item.serial);
    w.write_u16_be(item.graphic);
    w.write_u8(0); // graphic increment
    w.write_u16_be(item.amount);
    w.write_u16_be(item.x);
    w.write_u16_be(item.y);
    if grid {
        w.write_u8(item.grid_index);
    }
    w.write_serial(item.container);
    w.write_u16_be(item.hue);
}

fn read_contained_item(
    r: &mut PacketReader<'_>,
    grid: bool,
) -> Result<ContainedItem, ProtocolError> {
    let serial = r.read_serial()?;
    let graphic = r.read_u16_be()?.wrapping_add(u16::from(r.read_u8()?));
    let amount = r.read_u16_be()?;
    let x = r.read_u16_be()?;
    let y = r.read_u16_be()?;
    let grid_index = if grid { r.read_u8()? } else { 0 };
    Ok(ContainedItem {
        serial,
        graphic,
        amount,
        x,
        y,
        grid_index,
        container: r.read_serial()?,
        hue: r.read_u16_be()?,
    })
}

fn decode_legacy_world_item(r: &mut PacketReader<'_>) -> Result<ServerPacket, ProtocolError> {
    let _len = r.read_u16_be()?;
    let raw_serial = r.read_u32_be()?;
    let raw_graphic = r.read_u16_be()?;
    let mut graphic = raw_graphic & !WORLD_ITEM_GRAPHIC_INC_FLAG;
    if raw_graphic & WORLD_ITEM_GRAPHIC_INC_FLAG != 0 {
        graphic = graphic.wrapping_add(u16::from(r.read_u8()?));
    }
    let amount = if raw_serial & WORLD_ITEM_AMOUNT_FLAG != 0 {
        r.read_u16_be()?
    } else {
        1
    };
    let raw_x = r.read_u16_be()?;
    let raw_y = r.read_u16_be()?;
    let direction = if raw_x & WORLD_ITEM_DIRECTION_FLAG != 0 {
        r.read_u8()?
    } else {
        0
    };
    let z = r.read_i8()?;
    let hue = if raw_y & WORLD_ITEM_HUE_FLAG != 0 {
        r.read_u16_be()?
    } else {
        0
    };
    let flags = if raw_y & WORLD_ITEM_FLAGS_FLAG != 0 {
        r.read_u8()?
    } else {
        0
    };
    Ok(ServerPacket::WorldItem {
        item: GroundItem {
            serial: Serial::new(raw_serial & !WORLD_ITEM_AMOUNT_FLAG),
            graphic,
            amount,
            pos: Point3D::new(
                raw_x & !WORLD_ITEM_DIRECTION_FLAG,
                raw_y & !(WORLD_ITEM_HUE_FLAG | WORLD_ITEM_FLAGS_FLAG),
                z,
            ),
            direction,
            hue,
            flags,
        },
        layout: WorldItemLayout::Legacy,
    })
}

fn decode_world_item_f3(
    r: &mut PacketReader<'_>,
    version: ClientVersion,
) -> Result<ServerPacket, ProtocolError> {
    r.skip(2)?; // 0x0001
    let kind = r.read_u8()?;
    if kind != WORLD_ITEM_TYPE_ITEM {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xF3 data type",
            value: u32::from(kind),
        });
    }
    let serial = r.read_serial()?;
    let graphic = r.read_u16_be()?;
    r.skip(1)?; // graphic increment
    let amount = r.read_u16_be()?;
    r.skip(2)?; // the amount again
    let x = r.read_u16_be()?;
    let y = r.read_u16_be()?;
    let z = r.read_i8()?;
    let direction = r.read_u8()?;
    let hue = r.read_u16_be()?;
    let flags = r.read_u8()?;
    let layout = WorldItemLayout::for_version(version);
    let layout = if layout == WorldItemLayout::HighSeas {
        r.skip(2)?;
        WorldItemLayout::HighSeas
    } else {
        WorldItemLayout::StygianAbyss
    };
    Ok(ServerPacket::WorldItem {
        item: GroundItem {
            serial,
            graphic,
            amount,
            pos: Point3D::new(x, y, z),
            direction,
            hue,
            flags,
        },
        layout,
    })
}

/// Reads a notoriety byte; unknown values are innocent (blue), as ClassicUO draws them.
const fn notoriety_from_wire(raw: u8) -> Notoriety {
    match raw {
        2 => Notoriety::Ally,
        3 => Notoriety::CanBeAttacked,
        4 => Notoriety::Criminal,
        5 => Notoriety::Enemy,
        6 => Notoriety::Murderer,
        7 => Notoriety::Invulnerable,
        _ => Notoriety::Innocent,
    }
}

/// Decodes a Server -> Client packet frame (used by `uo-smoke` and wire round-trip tests).
pub fn decode_server_packet(
    frame: &[u8],
    version: ClientVersion,
) -> Result<ServerPacket, ProtocolError> {
    let mut r = PacketReader::new(frame);
    let id = r.read_u8()?;

    match id {
        0x82 => Ok(ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::from_wire(r.read_u8()?),
        }),
        0xA8 => {
            let _len = r.read_u16_be()?;
            let flags = r.read_u8()?;
            let count = usize::from(r.read_u16_be()?);
            let mut servers = Vec::with_capacity(count);
            for _ in 0..count {
                let index = r.read_u16_be()?;
                let name = r.read_latin1_fixed(32)?;
                let full_percent = r.read_u8()?;
                let time_zone = r.read_i8()?;
                let address = r.read_ipv4_reversed()?;
                servers.push(ShardEntry {
                    index,
                    name,
                    full_percent,
                    time_zone,
                    address,
                });
            }
            Ok(ServerPacket::ServerList { flags, servers })
        }
        0x8C => {
            let address = r.read_ipv4_normal()?;
            let port = r.read_u16_be()?;
            let auth_id = r.read_u32_be()?;
            Ok(ServerPacket::PlayServerRelay {
                address,
                port,
                auth_id,
            })
        }
        0xB9 => {
            let extended = version.extended_supported_features() && frame.len() >= 5;
            let flags = if extended {
                r.read_u32_be()?
            } else {
                u32::from(r.read_u16_be()?)
            };
            Ok(ServerPacket::SupportedFeatures { flags, extended })
        }
        0xA9 => {
            let _len = r.read_u16_be()?;
            let new_format = version.new_character_list();
            let text_len = if new_format { 32 } else { 31 };
            let char_count = usize::from(r.read_u8()?);
            let mut characters = Vec::with_capacity(char_count);
            for _ in 0..char_count {
                let name = r.read_latin1_fixed(30)?;
                r.skip(30)?;
                characters.push(CharacterSlot { name });
            }
            let city_count = usize::from(r.read_u8()?);
            let mut cities = Vec::with_capacity(city_count);
            for _ in 0..city_count {
                let _idx = r.read_u8()?;
                let city = r.read_latin1_fixed(text_len)?;
                let building = r.read_latin1_fixed(text_len)?;
                let (location, facet, description_cliloc) = if new_format {
                    let x = r.read_i32_be()? as u16;
                    let y = r.read_i32_be()? as u16;
                    let z = r.read_i32_be()? as i8;
                    let map_id = r.read_u32_be()? as u8;
                    let cliloc = r.read_u32_be()?;
                    let _zero = r.read_u32_be()?;
                    (
                        Point3D::new(x, y, z),
                        Facet::from_id(map_id).unwrap_or(Facet::Felucca),
                        cliloc,
                    )
                } else {
                    (Point3D::default(), Facet::Felucca, 0)
                };
                cities.push(CityEntry {
                    city,
                    building,
                    location,
                    facet,
                    description_cliloc,
                });
            }
            let flags = r.read_u32_be()?;
            if new_format && r.remaining() >= 2 {
                let _ = r.read_i16_be()?;
            }
            Ok(ServerPacket::CharacterList {
                characters,
                cities,
                flags,
                new_format,
            })
        }
        0xBD => Ok(ServerPacket::ClientVersionRequest),
        0x1B => {
            let serial = r.read_serial()?;
            let _zero = r.read_u32_be()?;
            let body = r.read_u16_be()?;
            let x = r.read_u16_be()?;
            let y = r.read_u16_be()?;
            let z = r.read_i16_be()? as i8;
            let (direction, _) = Direction::from_wire(r.read_u8()?);
            r.skip(9)?;
            let map_width = r.read_u16_be()?;
            let map_height = r.read_u16_be()?;
            Ok(ServerPacket::LoginConfirm {
                serial,
                body,
                pos: Point3D::new(x, y, z),
                direction,
                map_width,
                map_height,
            })
        }
        0x20 => {
            let serial = r.read_serial()?;
            let body = r.read_u16_be()?;
            let _graphic_inc = r.read_u8()?;
            let hue = r.read_u16_be()?;
            let flags = r.read_u8()?;
            let x = r.read_u16_be()?;
            let y = r.read_u16_be()?;
            let _server_id = r.read_u16_be()?;
            let (direction, _) = Direction::from_wire(r.read_u8()?);
            let z = r.read_i8()?;
            Ok(ServerPacket::DrawGamePlayer {
                serial,
                body,
                hue,
                flags,
                pos: Point3D::new(x, y, z),
                direction,
            })
        }
        0xBF => {
            let _len = r.read_u16_be()?;
            let sub = r.read_u16_be()?;
            if sub == 0x0008 {
                let facet = Facet::from_id(r.read_u8()?).unwrap_or(Facet::Felucca);
                Ok(ServerPacket::MapChange { facet })
            } else if sub == CAPABILITIES_SUBCOMMAND {
                Ok(ServerPacket::CapabilitiesAccepted {
                    accepted: read_capabilities(&mut r)?,
                })
            } else if sub == PARTY_SUBCOMMAND {
                decode_party_news(&mut r)
            } else if sub == EXTENDED_STATS_SUBCOMMAND && r.read_u8()? == STAT_LOCKS_TYPE {
                let serial = r.read_serial()?;
                let _refresh = r.read_u8()?;
                let bits = r.read_u8()?;
                let lock = |shift: u8| {
                    let raw = (bits >> shift) & 3;
                    SkillLock::from_wire(raw).ok_or(ProtocolError::FieldOutOfRange {
                        field: "0xBF 0x19 stat lock",
                        value: u32::from(raw),
                    })
                };
                Ok(ServerPacket::StatLocks {
                    serial,
                    locks: [lock(4)?, lock(2)?, lock(0)?],
                })
            } else {
                Err(ProtocolError::UnexpectedPacketId {
                    expected: 0x08,
                    found: sub as u8,
                })
            }
        }
        0x55 => Ok(ServerPacket::LoginComplete),
        0x73 => Ok(ServerPacket::PingAck {
            sequence: r.read_u8()?,
        }),
        0x22 => {
            let sequence = r.read_u8()?;
            let noto_raw = r.read_u8()?;
            let notoriety = match noto_raw {
                2 => Notoriety::Ally,
                3 => Notoriety::CanBeAttacked,
                4 => Notoriety::Criminal,
                5 => Notoriety::Enemy,
                6 => Notoriety::Murderer,
                7 => Notoriety::Invulnerable,
                _ => Notoriety::Innocent,
            };
            Ok(ServerPacket::MoveAck {
                sequence,
                notoriety,
            })
        }
        0x21 => {
            let sequence = r.read_u8()?;
            let x = r.read_u16_be()?;
            let y = r.read_u16_be()?;
            let (direction, _) = Direction::from_wire(r.read_u8()?);
            let z = r.read_i8()?;
            Ok(ServerPacket::MoveReject {
                sequence,
                pos: Point3D::new(x, y, z),
                direction,
            })
        }
        0x77 => {
            let serial = r.read_serial()?;
            let body = r.read_u16_be()?;
            let x = r.read_u16_be()?;
            let y = r.read_u16_be()?;
            let z = r.read_i8()?;
            let (direction, running) = Direction::from_wire(r.read_u8()?);
            let hue = r.read_u16_be()?;
            let flags = r.read_u8()?;
            let notoriety = notoriety_from_wire(r.read_u8()?);
            Ok(ServerPacket::MobileMoving {
                serial,
                body,
                pos: Point3D::new(x, y, z),
                direction,
                running,
                hue,
                flags,
                notoriety,
            })
        }
        0x78 => {
            let _len = r.read_u16_be()?;
            let serial = r.read_serial()?;
            let body = r.read_u16_be()?;
            let x = r.read_u16_be()?;
            let y = r.read_u16_be()?;
            let z = r.read_i8()?;
            let (direction, _running) = Direction::from_wire(r.read_u8()?);
            let hue = r.read_u16_be()?;
            let flags = r.read_u8()?;
            let notoriety = notoriety_from_wire(r.read_u8()?);
            let item_hues = version.new_mobile_incoming();
            let mut items = Vec::new();
            loop {
                let item_serial = r.read_serial()?;
                if item_serial == Serial::ZERO {
                    break;
                }
                let mut graphic = r.read_u16_be()?;
                let raw_layer = r.read_u8()?;
                let mut item_hue = 0;
                if item_hues {
                    item_hue = r.read_u16_be()?;
                } else if graphic & MOBILE_ITEM_HUE_FLAG != 0 {
                    graphic &= !MOBILE_ITEM_HUE_FLAG;
                    item_hue = r.read_u16_be()?;
                }
                let layer = Layer::from_wire(raw_layer).ok_or(ProtocolError::FieldOutOfRange {
                    field: "0x78 item layer",
                    value: u32::from(raw_layer),
                })?;
                items.push(MobileItem {
                    serial: item_serial,
                    graphic,
                    layer,
                    hue: item_hue,
                });
            }
            Ok(ServerPacket::MobileIncoming {
                serial,
                body,
                pos: Point3D::new(x, y, z),
                direction,
                hue,
                flags,
                notoriety,
                items,
                item_hues,
            })
        }
        0x86 => {
            let _len = r.read_u16_be()?;
            let count = usize::from(r.read_u8()?);
            let mut characters = Vec::with_capacity(count);
            for _ in 0..count {
                let name = r.read_latin1_fixed(30)?;
                r.skip(30)?;
                characters.push(CharacterSlot { name });
            }
            Ok(ServerPacket::CharacterListUpdate { characters })
        }
        0x85 => Ok(ServerPacket::CharacterDeleteRefused {
            reason: DeleteCharacterRefusal::from_wire(r.read_u8()?),
        }),
        0x53 => Ok(ServerPacket::PopupMessage {
            popup: LoginPopup::from_wire(r.read_u8()?),
        }),
        0x2E => {
            let serial = r.read_serial()?;
            let graphic = r.read_u16_be()?;
            let _zero = r.read_u8()?;
            let raw_layer = r.read_u8()?;
            let mobile = r.read_serial()?;
            let hue = r.read_u16_be()?;
            let layer = Layer::from_wire(raw_layer).ok_or(ProtocolError::UnexpectedPacketId {
                expected: 0x2E,
                found: raw_layer,
            })?;
            Ok(ServerPacket::WornItem {
                serial,
                graphic,
                layer,
                mobile,
                hue,
            })
        }
        0x1A => decode_legacy_world_item(&mut r),
        0xF3 => decode_world_item_f3(&mut r, version),
        0x24 => {
            let serial = r.read_serial()?;
            let gump = r.read_u16_be()?;
            let high_seas = version.high_seas();
            if high_seas {
                r.skip(2)?; // 0x007D
            }
            Ok(ServerPacket::OpenContainer {
                serial,
                gump,
                high_seas,
            })
        }
        0x25 => {
            let grid = version.container_grid_lines();
            Ok(ServerPacket::ContainerItem {
                item: read_contained_item(&mut r, grid)?,
                grid,
            })
        }
        0x3C => {
            let len = usize::from(r.read_u16_be()?);
            let count = usize::from(r.read_u16_be()?);
            let grid = version.container_grid_lines();
            if len != 5 + count * contained_item_len(grid) {
                return Err(ProtocolError::FieldOutOfRange {
                    field: "0x3C item count",
                    value: u32::try_from(count).unwrap_or(u32::MAX),
                });
            }
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(read_contained_item(&mut r, grid)?);
            }
            Ok(ServerPacket::ContainerContents { items, grid })
        }
        0x74 => {
            let _len = r.read_u16_be()?;
            let container = r.read_serial()?;
            let count = r.read_u8()?;
            let mut wares = Vec::with_capacity(usize::from(count));
            for _ in 0..count {
                let price = r.read_u32_be()?;
                let len = usize::from(r.read_u8()?);
                let name = r.read_latin1_fixed(len)?;
                wares.push(VendorWare { price, name });
            }
            Ok(ServerPacket::VendorBuyList { container, wares })
        }
        0x9E => {
            let _len = r.read_u16_be()?;
            let vendor = r.read_serial()?;
            let count = r.read_u16_be()?;
            let mut offers = Vec::with_capacity(usize::from(count).min(256));
            for _ in 0..count {
                let serial = r.read_serial()?;
                let graphic = r.read_u16_be()?;
                let hue = r.read_u16_be()?;
                let amount = r.read_u16_be()?;
                let price = r.read_u16_be()?;
                let len = usize::from(r.read_u16_be()?);
                let name = r.read_latin1_fixed(len)?;
                offers.push(VendorSellOffer {
                    serial,
                    graphic,
                    hue,
                    amount,
                    price,
                    name,
                });
            }
            Ok(ServerPacket::VendorSellList { vendor, offers })
        }
        0x3B => {
            let _len = r.read_u16_be()?;
            let vendor = r.read_serial()?;
            let _flag = r.read_u8()?;
            Ok(ServerPacket::EndVendorBuy { vendor })
        }
        0x1D => Ok(ServerPacket::RemoveEntity {
            serial: r.read_serial()?,
        }),
        0x6F => {
            let _len = r.read_u16_be()?;
            let action = r.read_u8()?;
            match action {
                TRADE_OPEN => {
                    let partner = r.read_serial()?;
                    let mine = r.read_serial()?;
                    let theirs = r.read_serial()?;
                    let _named = r.read_u8()?;
                    let name = r.read_latin1_fixed(TRADE_NAME_WIDTH)?;
                    Ok(ServerPacket::TradeOpen {
                        partner,
                        mine,
                        theirs,
                        name,
                    })
                }
                TRADE_CLOSE => Ok(ServerPacket::TradeClose {
                    container: r.read_serial()?,
                }),
                TRADE_CHECK => Ok(ServerPacket::TradeChecks {
                    container: r.read_serial()?,
                    mine: r.read_u32_be()? != 0,
                    theirs: r.read_u32_be()? != 0,
                }),
                _ => Err(ProtocolError::FieldOutOfRange {
                    field: "0x6F trade action",
                    value: u32::from(action),
                }),
            }
        }
        0x27 => {
            let raw = r.read_u8()?;
            let reason =
                LiftRejectReason::from_wire(raw).ok_or(ProtocolError::FieldOutOfRange {
                    field: "0x27 lift reject reason",
                    value: u32::from(raw),
                })?;
            Ok(ServerPacket::LiftReject { reason })
        }
        0x29 => Ok(ServerPacket::DropAck),
        0x72 => {
            let war_mode = r.read_u8()? != 0;
            r.skip(3)?;
            Ok(ServerPacket::WarModeAck { war_mode })
        }
        0xAA => Ok(ServerPacket::ChangeCombatant {
            combatant: r.read_serial()?,
        }),
        0x2F => {
            r.skip(1)?;
            Ok(ServerPacket::Swing {
                attacker: r.read_serial()?,
                defender: r.read_serial()?,
            })
        }
        0x6E => Ok(ServerPacket::MobileAnimation {
            serial: r.read_serial()?,
            action: r.read_u16_be()?,
            frame_count: r.read_u16_be()?,
            repeat_count: r.read_u16_be()?,
            forward: r.read_u8()? == 0,
            repeat: r.read_u8()? != 0,
            delay: r.read_u8()?,
        }),
        0x0B => Ok(ServerPacket::Damage {
            serial: r.read_serial()?,
            amount: r.read_u16_be()?,
        }),
        0x17 => {
            let _len = r.read_u16_be()?;
            let serial = r.read_serial()?;
            let count = r.read_u16_be()?;
            if count != 1 {
                return Err(ProtocolError::FieldOutOfRange {
                    field: "0x17 entry count",
                    value: u32::from(count),
                });
            }
            Ok(ServerPacket::Healthbar {
                serial,
                color: r.read_u16_be()?,
                value: r.read_u8()?,
            })
        }
        0xA1 => Ok(ServerPacket::UpdateHits {
            serial: r.read_serial()?,
            hits_max: r.read_u16_be()?,
            hits: r.read_u16_be()?,
        }),
        0xA2 => Ok(ServerPacket::UpdateMana {
            serial: r.read_serial()?,
            mana_max: r.read_u16_be()?,
            mana: r.read_u16_be()?,
        }),
        0xA3 => Ok(ServerPacket::UpdateStamina {
            serial: r.read_serial()?,
            stam_max: r.read_u16_be()?,
            stam: r.read_u16_be()?,
        }),
        0xAF => {
            let killed = r.read_serial()?;
            let corpse = r.read_serial()?;
            let _running = r.read_u32_be()?;
            Ok(ServerPacket::DeathAnimation { killed, corpse })
        }
        0x2C => Ok(ServerPacket::DeathStatus {
            action: r.read_u8()?,
        }),
        0x89 => {
            let _len = r.read_u16_be()?;
            let corpse = r.read_serial()?;
            let mut items = Vec::new();
            loop {
                let raw = r.read_u8()?;
                if raw == 0 {
                    break;
                }
                let layer = Layer::from_wire(raw - 1).ok_or(ProtocolError::FieldOutOfRange {
                    field: "0x89 layer",
                    value: u32::from(raw),
                })?;
                items.push((layer, r.read_serial()?));
            }
            Ok(ServerPacket::CorpseClothing { corpse, items })
        }
        0x6C => {
            let ground = r.read_u8()? == TARGET_GROUND;
            let cursor = r.read_u32_be()?;
            let raw = r.read_u8()?;
            let flags = TargetFlags::from_wire(raw).ok_or(ProtocolError::FieldOutOfRange {
                field: "0x6C target flags",
                value: u32::from(raw),
            })?;
            r.skip(12)?;
            Ok(ServerPacket::TargetCursor {
                ground,
                cursor,
                flags,
            })
        }
        0x54 => {
            r.skip(1)?;
            let sound = r.read_u16_be()?;
            r.skip(2)?;
            let x = r.read_u16_be()?;
            let y = r.read_u16_be()?;
            let z = r.read_i16_be()?;
            Ok(ServerPacket::PlaySound {
                sound,
                pos: Point3D::new(x, y, i8::try_from(z).unwrap_or_default()),
            })
        }
        0x4F => Ok(ServerPacket::GlobalLight {
            level: r.read_u8()?,
        }),
        0x4E => Ok(ServerPacket::PersonalLight {
            serial: r.read_serial()?,
            level: r.read_u8()?,
        }),
        0xBC => Ok(ServerPacket::Season {
            season: r.read_u8()?,
            play_sound: r.read_u8()? != 0,
        }),
        0x6D => Ok(ServerPacket::PlayMusic {
            music: r.read_u16_be()?,
        }),
        0x65 => Ok(ServerPacket::SetWeather {
            kind: r.read_u8()?,
            density: r.read_u8()?,
            temperature: r.read_u8()?,
        }),
        0x88 => {
            let serial = r.read_serial()?;
            let text = r.read_latin1_fixed(PAPERDOLL_TEXT_WIDTH)?;
            let flags = r.read_u8()?;
            Ok(ServerPacket::OpenPaperdoll {
                serial,
                text,
                war_mode: flags & PAPERDOLL_WAR_MODE != 0,
                can_lift: flags & PAPERDOLL_CAN_LIFT != 0,
            })
        }
        0x11 => {
            let _len = r.read_u16_be()?;
            let serial = r.read_serial()?;
            let name = r.read_latin1_fixed(STATUS_NAME_WIDTH)?;
            let hits = r.read_u16_be()?;
            let hits_max = r.read_u16_be()?;
            let can_rename = r.read_u8()? != 0;
            let details = match r.read_u8()? {
                STATUS_COMPACT => None,
                STATUS_WITH_DETAILS => Some(read_status_details(&mut r)?),
                other => {
                    return Err(ProtocolError::FieldOutOfRange {
                        field: "0x11 status version",
                        value: u32::from(other),
                    });
                }
            };
            Ok(ServerPacket::MobileStatus {
                serial,
                name,
                hits,
                hits_max,
                can_rename,
                details,
            })
        }
        0x3A => {
            let _len = r.read_u16_be()?;
            match r.read_u8()? {
                SKILL_LIST_WITH_CAPS => {
                    let mut skills = Vec::new();
                    loop {
                        let wire_id = r.read_u16_be()?;
                        if wire_id == 0 {
                            break;
                        }
                        skills.push(read_skill_values(&mut r, wire_id - 1)?);
                    }
                    Ok(ServerPacket::SkillList { skills })
                }
                SKILL_UPDATE_WITH_CAP => {
                    let id = r.read_u16_be()?;
                    Ok(ServerPacket::SkillUpdate {
                        skill: read_skill_values(&mut r, id)?,
                    })
                }
                other => Err(ProtocolError::FieldOutOfRange {
                    field: "0x3A skill list type",
                    value: u32::from(other),
                }),
            }
        }
        0xAE => {
            let _len = r.read_u16_be()?;
            let serial = r.read_serial()?;
            let graphic = r.read_u16_be()?;
            let msg_type = r.read_u8()?;
            let hue = r.read_u16_be()?;
            let font = r.read_u16_be()?;
            let lang = r.read_latin1_fixed(4)?;
            let name = r.read_latin1_fixed(30)?;
            let text = r.read_utf16_be_null();
            Ok(ServerPacket::UnicodeMessage {
                serial,
                graphic,
                msg_type,
                hue,
                font,
                lang,
                name,
                text,
            })
        }
        0xDD => {
            let _len = r.read_u16_be()?;
            let serial = r.read_serial()?;
            let gump_id = r.read_u32_be()?;
            let x = r.read_i32_be()?;
            let y = r.read_i32_be()?;
            let layout_clen = r.read_u32_be()? as usize;
            if layout_clen < 4 {
                return Err(ProtocolError::InvalidDynamicLength {
                    length: layout_clen,
                });
            }
            let _layout_dlen = r.read_u32_be()? as usize;
            let layout_comp = r.read_bytes(layout_clen - 4)?;
            let layout_raw = zlib_decompress(layout_comp)?;
            let layout_end = layout_raw
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(layout_raw.len());
            let layout = String::from_utf8_lossy(&layout_raw[..layout_end]).into_owned();

            let text_count = r.read_u32_be()? as usize;
            let mut texts = Vec::with_capacity(text_count);
            if text_count > 0 {
                let text_clen = r.read_u32_be()? as usize;
                if text_clen < 4 {
                    return Err(ProtocolError::InvalidDynamicLength { length: text_clen });
                }
                let _text_dlen = r.read_u32_be()? as usize;
                let text_comp = r.read_bytes(text_clen - 4)?;
                let text_raw = zlib_decompress(text_comp)?;
                let mut tr = PacketReader::new(&text_raw);
                for _ in 0..text_count {
                    let char_len = usize::from(tr.read_u16_be()?);
                    let mut units = Vec::with_capacity(char_len);
                    for _ in 0..char_len {
                        units.push(tr.read_u16_be()?);
                    }
                    texts.push(String::from_utf16_lossy(&units));
                }
            }
            Ok(ServerPacket::CompressedGump {
                serial,
                gump_id,
                x,
                y,
                layout,
                texts,
            })
        }
        other => Err(ProtocolError::UnexpectedPacketId {
            expected: 0x00,
            found: other,
        }),
    }
}

fn zlib_compress(input: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(input)
        .map_err(|e| ProtocolError::InvalidCompression(e.to_string()))?;
    enc.finish()
        .map_err(|e| ProtocolError::InvalidCompression(e.to_string()))
}

fn zlib_decompress(input: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let mut dec = ZlibDecoder::new(input);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .map_err(|e| ProtocolError::InvalidCompression(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;
