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
    OPEN_CONTAINER_HIGH_SEAS_LENGTH, OPEN_CONTAINER_LENGTH, WORLD_ITEM_HIGH_SEAS_LENGTH,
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
mod tests {
    use super::*;

    #[test]
    fn combat_packets_round_trip_with_their_wire_lengths() {
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        let table = uo_types::packet_table::PacketLengthTable::for_version(version);
        let packets = [
            ServerPacket::ChangeCombatant {
                combatant: Serial::new(0x42),
            },
            ServerPacket::Swing {
                attacker: Serial::new(1),
                defender: Serial::new(2),
            },
            ServerPacket::MobileAnimation {
                serial: Serial::new(1),
                action: 31,
                frame_count: 7,
                repeat_count: 1,
                forward: true,
                repeat: false,
                delay: 0,
            },
            ServerPacket::Damage {
                serial: Serial::new(2),
                amount: 7,
            },
            ServerPacket::UpdateHits {
                serial: Serial::new(2),
                hits_max: 25,
                hits: 13,
            },
            ServerPacket::UpdateMana {
                serial: Serial::new(2),
                mana_max: 40,
                mana: 12,
            },
            ServerPacket::UpdateStamina {
                serial: Serial::new(2),
                stam_max: 60,
                stam: 59,
            },
            ServerPacket::DeathAnimation {
                killed: Serial::new(2),
                corpse: Serial::new(0x4000_0010),
            },
            ServerPacket::DeathStatus { action: 2 },
            ServerPacket::PlaySound {
                sound: 0x6B,
                pos: Point3D::new(1500, 1622, -5),
            },
            ServerPacket::GlobalLight { level: 12 },
            ServerPacket::PersonalLight {
                serial: Serial::new(2),
                level: 0,
            },
            ServerPacket::Season {
                season: 1,
                play_sound: true,
            },
            ServerPacket::PlayMusic { music: 9 },
            ServerPacket::SetWeather {
                kind: 2,
                density: 40,
                temperature: 0xF1,
            },
        ];
        for packet in packets {
            let bytes = encode_server_packet(&packet).expect("encode");
            assert_eq!(
                table.get(bytes[0]),
                uo_types::packet_table::PacketLength::Fixed(bytes.len()),
                "0x{:02X}",
                bytes[0]
            );
            assert_eq!(
                decode_server_packet(&bytes, version).expect("decode"),
                packet
            );
        }
        let swing = encode_server_packet(&ServerPacket::Swing {
            attacker: Serial::new(1),
            defender: Serial::new(2),
        })
        .expect("encode");
        assert_eq!(swing, [0x2F, 0, 0, 0, 0, 1, 0, 0, 0, 2]);
        let animation = encode_server_packet(&ServerPacket::MobileAnimation {
            serial: Serial::new(1),
            action: 31,
            frame_count: 7,
            repeat_count: 1,
            forward: true,
            repeat: false,
            delay: 0,
        })
        .expect("encode");
        assert_eq!(
            &animation[11..],
            &[0, 0, 0],
            "forward is a zero reverse flag"
        );
        let sound = encode_server_packet(&ServerPacket::PlaySound {
            sound: 0x6B,
            pos: Point3D::new(0x05DC, 0x0656, -5),
        })
        .expect("encode");
        assert_eq!(
            sound,
            [
                0x54, 1, 0x00, 0x6B, 0, 0, 0x05, 0xDC, 0x06, 0x56, 0xFF, 0xFB
            ],
            "mode 1 plays once; Z is a signed 16-bit value"
        );
        let light = encode_server_packet(&ServerPacket::PersonalLight {
            serial: Serial::new(0x42),
            level: 9,
        })
        .expect("encode");
        assert_eq!(light, [0x4E, 0, 0, 0, 0x42, 9]);
        let season = encode_server_packet(&ServerPacket::Season {
            season: 3,
            play_sound: false,
        })
        .expect("encode");
        assert_eq!(season, [0xBC, 3, 0], "ModernUO SendSeasonChange");
        let music =
            encode_server_packet(&ServerPacket::PlayMusic { music: 0x1FFF }).expect("encode");
        assert_eq!(music, [0x6D, 0x1F, 0xFF], "ModernUO SendStopMusic");
        let weather = encode_server_packet(&ServerPacket::SetWeather {
            kind: 0,
            density: 70,
            temperature: 15,
        })
        .expect("encode");
        assert_eq!(weather, [0x65, 0, 70, 15], "ModernUO SendWeather");
        let clothing = ServerPacket::CorpseClothing {
            corpse: Serial::new(0x4000_0010),
            items: vec![
                (Layer::Shirt, Serial::new(0x4000_0002)),
                (Layer::Pants, Serial::new(0x4000_0003)),
            ],
        };
        let bytes = encode_server_packet(&clothing).expect("encode");
        assert_eq!(
            bytes,
            [
                0x89, 0, 18, 0x40, 0, 0, 0x10, 0x06, 0x40, 0, 0, 0x02, 0x05, 0x40, 0, 0, 0x03, 0
            ],
            "each layer one past its number, then a zero"
        );
        assert_eq!(
            decode_server_packet(&bytes, version).expect("decode"),
            clothing
        );

        let attack = ClientPacket::AttackRequest {
            serial: Serial::new(0x42),
        };
        let bytes = encode_client_packet(&attack).expect("encode");
        assert_eq!(bytes, [0x05, 0, 0, 0, 0x42]);
        assert_eq!(decode_client_packet(&bytes).expect("decode"), attack);
        assert!(decode_client_packet(&bytes[..4]).is_err(), "truncated 0x05");
    }

    #[test]
    fn server_list_0xa8_uses_reversed_ipv4_and_relay_0x8c_uses_normal_ipv4() {
        let ip = Ipv4Addr::new(127, 0, 0, 1);

        let a8 = ServerPacket::ServerList {
            flags: 0x5D,
            servers: vec![ShardEntry {
                index: 0,
                name: "NotATree".to_string(),
                full_percent: 12,
                time_zone: -3,
                address: ip,
            }],
        };
        let a8_bytes = encode_server_packet(&a8).expect("encode 0xA8");
        assert_eq!(a8_bytes.len(), 46);
        // Last 4 bytes of 0xA8 MUST be [1, 0, 0, 127] (reversed!)
        assert_eq!(&a8_bytes[42..46], &[1, 0, 0, 127]);
        assert_eq!(
            decode_server_packet(&a8_bytes, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
            a8
        );

        let relay = ServerPacket::PlayServerRelay {
            address: ip,
            port: 2593,
            auth_id: 0x1234_5678,
        };
        let relay_bytes = encode_server_packet(&relay).expect("encode 0x8C");
        assert_eq!(relay_bytes.len(), 11);
        // Bytes [1..5] of 0x8C MUST be [127, 0, 0, 1] (normal network order!)
        assert_eq!(&relay_bytes[1..5], &[127, 0, 0, 1]);
        assert_eq!(
            decode_server_packet(&relay_bytes, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
            relay
        );
    }

    #[test]
    fn supported_features_0xb9_respects_version_60142_boundary() {
        let legacy = ServerPacket::SupportedFeatures {
            flags: 0x001F,
            extended: false,
        };
        let legacy_bytes = encode_server_packet(&legacy).expect("encode legacy 0xB9");
        assert_eq!(legacy_bytes.len(), 3);
        assert_eq!(
            decode_server_packet(&legacy_bytes, ClientVersion::CV_6050).expect("decode"),
            legacy
        );

        let modern = ServerPacket::SupportedFeatures {
            flags: 0x0003_801F,
            extended: true,
        };
        let modern_bytes = encode_server_packet(&modern).expect("encode modern 0xB9");
        assert_eq!(modern_bytes.len(), 5);
        assert_eq!(
            decode_server_packet(&modern_bytes, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
            modern
        );
    }

    #[test]
    fn unicode_speech_0xad_handles_both_utf16_and_0xc0_keyword_utf8() {
        let plain = ClientPacket::UnicodeSpeechRequest {
            speech_type: 0x00,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            keywords: vec![],
            text: "Hail Britannia!".to_string(),
        };
        let raw_plain = encode_client_packet(&plain).expect("encode plain 0xAD");
        assert_eq!(decode_client_packet(&raw_plain).expect("decode"), plain);

        let encoded = ClientPacket::UnicodeSpeechRequest {
            speech_type: 0x00,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            keywords: vec![0x0002, 0x0017],
            text: "bank guards".to_string(),
        };
        let raw_encoded = encode_client_packet(&encoded).expect("encode keyword 0xAD");
        assert_eq!(decode_client_packet(&raw_encoded).expect("decode"), encoded);
    }

    #[test]
    fn compressed_gump_0xdd_roundtrip() {
        let gump = ServerPacket::CompressedGump {
            serial: Serial::new(0x0000_0001),
            gump_id: 0xCAFE_BABE,
            x: 100,
            y: 120,
            layout: "{ page 0 }{ resizepic 0 0 9200 320 200 }{ text 20 20 0 0 }".to_string(),
            texts: vec!["Welcome to NotATree UO!".to_string()],
        };
        let wire = encode_server_packet(&gump).expect("encode 0xDD");
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode 0xDD"),
            gump
        );
    }

    fn creation(skills: Vec<(u8, u8)>) -> CharacterCreation {
        CharacterCreation {
            name: "Lady Ann".to_string(),
            client_flags: 0x0000_00FF,
            profession: 0,
            gender_race: 3,
            strength: 45,
            dexterity: 35,
            intelligence: 10,
            skills,
            skin_hue: 0x83EA,
            hair_graphic: 0x203C,
            hair_hue: 0x044E,
            beard_graphic: 0,
            beard_hue: 0,
            city_index: 0,
            slot: 2,
            client_ip: 0x7F00_0001,
            shirt_hue: 0x0035,
            pants_hue: 0x0099,
        }
    }

    #[test]
    fn create_character_0xf8_and_0x00_roundtrip() {
        let new = ClientPacket::CreateCharacter(creation(vec![(1, 50), (2, 30), (3, 20), (4, 0)]));
        let wire = encode_client_packet(&new).expect("encode 0xF8");
        assert_eq!(wire.len(), CREATE_CHARACTER_EXTENDED_LENGTH);
        assert_eq!(wire[0], 0xF8);
        // Name at byte 10; the slot is the low half of the u32 at byte 94.
        assert_eq!(&wire[10..18], b"Lady Ann");
        assert_eq!(&wire[94..98], &[0, 0, 0, 2]);
        assert_eq!(decode_client_packet(&wire).expect("decode 0xF8"), new);

        let old = ClientPacket::CreateCharacter(creation(vec![(1, 50), (2, 30), (3, 20)]));
        let wire = encode_client_packet(&old).expect("encode 0x00");
        assert_eq!(wire.len(), CREATE_CHARACTER_LENGTH);
        assert_eq!(wire[0], 0x00);
        assert_eq!(decode_client_packet(&wire).expect("decode 0x00"), old);
    }

    #[test]
    fn delete_character_0x83_roundtrip() {
        let pkt = ClientPacket::DeleteCharacter {
            password: String::new(),
            index: 3,
            client_ip: 0x7F00_0001,
        };
        let wire = encode_client_packet(&pkt).expect("encode 0x83");
        assert_eq!(wire.len(), 39);
        assert_eq!(&wire[31..35], &[0, 0, 0, 3]);
        assert_eq!(decode_client_packet(&wire).expect("decode 0x83"), pkt);
    }

    #[test]
    fn character_screens_server_packets_roundtrip() {
        let v = ClientVersion::DEFAULT_CLASSIC_UO;
        let update = ServerPacket::CharacterListUpdate {
            characters: vec![
                CharacterSlot {
                    name: "Ann".to_string(),
                },
                CharacterSlot {
                    name: String::new(),
                },
                CharacterSlot {
                    name: "Bea".to_string(),
                },
                CharacterSlot::default(),
                CharacterSlot::default(),
            ],
        };
        let wire = encode_server_packet(&update).expect("encode 0x86");
        assert_eq!(wire.len(), 4 + 5 * 60);
        assert_eq!(decode_server_packet(&wire, v).expect("decode 0x86"), update);

        for pkt in [
            ServerPacket::CharacterDeleteRefused {
                reason: DeleteCharacterRefusal::BeingPlayed,
            },
            ServerPacket::PopupMessage {
                popup: LoginPopup::NameInvalid,
            },
            ServerPacket::WornItem {
                serial: Serial::new(0x4000_0001),
                graphic: 0x203C,
                layer: Layer::Hair,
                mobile: Serial::new(0x0000_0001),
                hue: 0x044E,
            },
        ] {
            let wire = encode_server_packet(&pkt).expect("encode");
            assert_eq!(decode_server_packet(&wire, v).expect("decode"), pkt);
        }
        let worn = encode_server_packet(&ServerPacket::WornItem {
            serial: Serial::new(0x4000_0001),
            graphic: 0x203C,
            layer: Layer::Hair,
            mobile: Serial::new(0x0000_0001),
            hue: 0x044E,
        })
        .expect("encode 0x2E");
        assert_eq!(worn.len(), 15);
        assert_eq!(worn[8], 0x0B);
    }

    #[test]
    fn character_packets_reject_truncated_frames() {
        let v = ClientVersion::DEFAULT_CLASSIC_UO;
        let client = [
            encode_client_packet(&ClientPacket::CreateCharacter(creation(vec![
                (1, 50),
                (2, 50),
                (3, 0),
                (4, 0),
            ])))
            .expect("encode 0xF8"),
            encode_client_packet(&ClientPacket::CreateCharacter(creation(vec![
                (1, 50),
                (2, 50),
                (3, 0),
            ])))
            .expect("encode 0x00"),
            encode_client_packet(&ClientPacket::DeleteCharacter {
                password: String::new(),
                index: 1,
                client_ip: 0x7F00_0001,
            })
            .expect("encode 0x83"),
        ];
        for wire in &client {
            // Every cut before the last byte loses a field the decoder needs.
            for cut in 1..wire.len() {
                let err = decode_client_packet(&wire[..cut])
                    .expect_err("a truncated character request must err");
                assert!(
                    matches!(err, ProtocolError::UnexpectedEof { .. }),
                    "0x{:02X} cut at {cut}: {err:?}",
                    wire[0]
                );
            }
        }

        let server = [
            encode_server_packet(&ServerPacket::CharacterListUpdate {
                characters: vec![CharacterSlot { name: "Ann".into() }; 5],
            })
            .expect("encode 0x86"),
            encode_server_packet(&ServerPacket::CharacterDeleteRefused {
                reason: DeleteCharacterRefusal::BeingPlayed,
            })
            .expect("encode 0x85"),
            encode_server_packet(&ServerPacket::PopupMessage {
                popup: LoginPopup::CharacterExists,
            })
            .expect("encode 0x53"),
            encode_server_packet(&ServerPacket::WornItem {
                serial: Serial::new(0x4000_0001),
                graphic: 0x1517,
                layer: Layer::Shirt,
                mobile: Serial::new(0x0000_0001),
                hue: 0x30,
            })
            .expect("encode 0x2E"),
        ];
        for wire in &server {
            for cut in 1..wire.len() {
                let err = decode_server_packet(&wire[..cut], v)
                    .expect_err("a truncated character reply must err");
                assert!(
                    matches!(err, ProtocolError::UnexpectedEof { .. }),
                    "0x{:02X} cut at {cut}: {err:?}",
                    wire[0]
                );
            }
        }
    }

    #[test]
    fn character_packets_handle_malformed_values() {
        let v = ClientVersion::DEFAULT_CLASSIC_UO;
        // A worn item on a layer the client does not know is refused, not guessed.
        let mut worn = encode_server_packet(&ServerPacket::WornItem {
            serial: Serial::new(0x4000_0001),
            graphic: 0x1517,
            layer: Layer::Shirt,
            mobile: Serial::new(0x0000_0001),
            hue: 0x30,
        })
        .expect("encode 0x2E");
        worn[8] = 0xFF;
        assert!(decode_server_packet(&worn, v).is_err());

        // Unknown refusal and popup codes keep a safe meaning instead of failing.
        assert_eq!(
            decode_server_packet(&[0x85, 0x7F], v).expect("decode 0x85"),
            ServerPacket::CharacterDeleteRefused {
                reason: DeleteCharacterRefusal::BadRequest
            }
        );
        assert_eq!(
            decode_server_packet(&[0x53, 0x7F], v).expect("decode 0x53"),
            ServerPacket::PopupMessage {
                popup: LoginPopup::Other(0x7F)
            }
        );

        // A character list that claims more slots than it carries is cut short.
        let list = encode_server_packet(&ServerPacket::CharacterListUpdate {
            characters: vec![CharacterSlot { name: "Ann".into() }],
        })
        .expect("encode 0x86");
        let mut lying = list;
        lying[3] = 7; // five slots on the wire, seven claimed
        assert!(matches!(
            decode_server_packet(&lying, v),
            Err(ProtocolError::UnexpectedEof { .. })
        ));
    }

    #[test]
    fn healthbar_0x17_round_trips_and_rejects_truncation_and_counts() {
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        let packet = ServerPacket::Healthbar {
            serial: Serial::new(0x42),
            color: HEALTHBAR_POISON,
            value: 3,
        };
        let bytes = encode_server_packet(&packet).expect("encode");
        assert_eq!(
            bytes,
            [0x17, 0, 12, 0, 0, 0, 0x42, 0, 1, 0, 1, 3],
            "ModernUO HealthbarPoison"
        );
        assert_eq!(
            decode_server_packet(&bytes, version).expect("decode"),
            packet
        );
        for len in 0..bytes.len() {
            assert!(
                decode_server_packet(&bytes[..len], version).is_err(),
                "a 0x17 cut at {len} must err"
            );
        }
        let mut two = bytes;
        two[8] = 2;
        assert!(matches!(
            decode_server_packet(&two, version),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
    }

    #[test]
    fn truncated_packet_returns_clean_error_without_panic() {
        let err = decode_client_packet(&[0xEF, 0x01, 0x02]).expect_err("truncated 0xEF must err");
        assert!(matches!(err, ProtocolError::UnexpectedEof { .. }));
    }

    fn mobile_incoming(item_hues: bool) -> ServerPacket {
        ServerPacket::MobileIncoming {
            serial: Serial::new(0x0000_0002),
            body: 0x0191,
            pos: Point3D::new(1495, 1629, 10),
            direction: Direction::East,
            hue: 0x83EA,
            flags: 0x40,
            notoriety: Notoriety::Innocent,
            items: vec![
                MobileItem {
                    serial: Serial::new(0x4000_0001),
                    graphic: 0x203B,
                    layer: Layer::Hair,
                    hue: 0x044E,
                },
                MobileItem {
                    serial: Serial::new(0x4000_0002),
                    graphic: 0x1517,
                    layer: Layer::Shirt,
                    hue: 0,
                },
            ],
            item_hues,
        }
    }

    #[test]
    fn mobile_incoming_roundtrips_in_both_item_formats() {
        let new = ClientVersion::DEFAULT_CLASSIC_UO;
        let old = ClientVersion::CV_70300;
        let wire = encode_server_packet(&mobile_incoming(true)).expect("encode new 0x78");
        // 19-byte header, two 9-byte items, 4-byte terminator.
        assert_eq!(wire.len(), 19 + 2 * 9 + 4);
        assert_eq!(&wire[..3], &[0x78, 0x00, 41]);
        assert_eq!(&wire[wire.len() - 4..], &[0, 0, 0, 0]);
        assert_eq!(decode_server_packet(&wire, new), Ok(mobile_incoming(true)));

        // Before 7.0.33.1 a hue follows only an item whose graphic has bit 0x8000.
        let wire = encode_server_packet(&mobile_incoming(false)).expect("encode old 0x78");
        assert_eq!(wire.len(), 19 + 9 + 7 + 4);
        assert_eq!(&wire[23..25], &[0xA0, 0x3B], "hued hair carries the flag");
        assert_eq!(&wire[32..34], &[0x15, 0x17], "an unhued shirt does not");
        assert_eq!(decode_server_packet(&wire, old), Ok(mobile_incoming(false)));
    }

    #[test]
    fn mobile_incoming_rejects_bad_items_and_truncation() {
        let mut flagged = mobile_incoming(true);
        if let ServerPacket::MobileIncoming { items, .. } = &mut flagged {
            items[0].graphic = 0x8001;
        }
        assert!(matches!(
            encode_server_packet(&flagged),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));

        let wire = encode_server_packet(&mobile_incoming(true)).expect("encode 0x78");
        for cut in 1..wire.len() {
            let err = decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO)
                .expect_err("a truncated 0x78 must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "cut {cut}: {err:?}"
            );
        }

        let mut bad_layer = wire.clone();
        bad_layer[25] = 0xEE;
        assert!(matches!(
            decode_server_packet(&bad_layer, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
    }

    #[test]
    fn mobile_incoming_with_nothing_worn_is_header_and_terminator() {
        let naked = ServerPacket::MobileIncoming {
            serial: Serial::new(0x0000_0003),
            body: 0x0190,
            pos: Point3D::new(1, 2, -5),
            direction: Direction::North,
            hue: 0,
            flags: 0,
            notoriety: Notoriety::Murderer,
            items: Vec::new(),
            item_hues: true,
        };
        let wire = encode_server_packet(&naked).expect("encode 0x78");
        assert_eq!(wire.len(), 23);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(naked)
        );
    }

    fn skill(id: u16, base: u16, lock: SkillLock) -> SkillEntry {
        SkillEntry {
            id,
            value: base,
            base,
            lock,
            cap: 1000,
        }
    }

    #[test]
    fn skill_list_0x3a_counts_ids_from_one_and_ends_with_zero() {
        let list = ServerPacket::SkillList {
            skills: vec![
                skill(0, 500, SkillLock::Up),
                skill(57, 300, SkillLock::Locked),
            ],
        };
        let wire = encode_server_packet(&list).expect("encode 0x3A list");
        assert_eq!(
            wire,
            [
                0x3A, 0x00, 0x18, 0x02, // id, length, full list with caps
                0x00, 0x01, 0x01, 0xF4, 0x01, 0xF4, 0x00, 0x03, 0xE8, // skill 0 as 1
                0x00, 0x3A, 0x01, 0x2C, 0x01, 0x2C, 0x02, 0x03, 0xE8, // skill 57 as 58
                0x00, 0x00, // end
            ]
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(list)
        );

        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "a 0x3A cut at {cut} must err"
            );
        }

        let unsendable = ServerPacket::SkillList {
            skills: vec![skill(u16::MAX, 0, SkillLock::Up)],
        };
        assert!(matches!(
            encode_server_packet(&unsendable),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
    }

    #[test]
    fn skill_update_0x3a_keeps_the_id_zero_based() {
        let update = ServerPacket::SkillUpdate {
            skill: skill(25, 300, SkillLock::Down),
        };
        let wire = encode_server_packet(&update).expect("encode 0x3A update");
        assert_eq!(
            wire,
            [
                0x3A, 0x00, 0x0D, 0xDF, 0x00, 0x19, 0x01, 0x2C, 0x01, 0x2C, 0x01, 0x03, 0xE8
            ]
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(update)
        );
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "a 0x3A update cut at {cut} must err"
            );
        }

        let mut bad_lock = wire.clone();
        bad_lock[10] = 0x03;
        assert!(matches!(
            decode_server_packet(&bad_lock, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
        let mut bad_type = wire;
        bad_type[3] = 0x05;
        assert!(matches!(
            decode_server_packet(&bad_type, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
    }

    #[test]
    fn text_command_0x12_reads_the_skill_a_player_uses() {
        let wire = [0x12, 0x00, 0x09, 0x24, b'2', b'1', b' ', b'0', 0x00];
        let packet = decode_client_packet(&wire).expect("decode 0x12");
        assert_eq!(
            packet,
            ClientPacket::TextCommand {
                kind: TEXT_COMMAND_USE_SKILL,
                text: "21 0".to_string(),
            }
        );
        assert_eq!(packet.used_skill(), Some(21));
        assert_eq!(encode_client_packet(&packet).expect("encode 0x12"), wire);
        let door = ClientPacket::TextCommand {
            kind: 0x58,
            text: String::new(),
        };
        assert_eq!(door.used_skill(), None);
        let junk = ClientPacket::TextCommand {
            kind: TEXT_COMMAND_USE_SKILL,
            text: "hide".to_string(),
        };
        assert_eq!(junk.used_skill(), None);
        assert!(decode_client_packet(&wire[..3]).is_err());
    }

    #[test]
    fn skill_lock_request_0x3a_round_trips_and_rejects_unknown_locks() {
        let request = ClientPacket::SkillLockRequest {
            skill: 25,
            lock: SkillLock::Locked,
        };
        let wire = encode_client_packet(&request).expect("encode 0x3A request");
        assert_eq!(wire, [0x3A, 0x00, 0x06, 0x00, 0x19, 0x02]);
        assert_eq!(decode_client_packet(&wire), Ok(request));

        assert!(matches!(
            decode_client_packet(&[0x3A, 0x00, 0x06, 0x00, 0x19, 0x07]),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
        for cut in 1..wire.len() {
            assert!(decode_client_packet(&wire[..cut]).is_err(), "cut {cut}");
        }
    }

    #[test]
    fn status_request_0x34_reads_the_type_and_serial() {
        let wire = [0x34, 0xED, 0xED, 0xED, 0xED, 0x05, 0x00, 0x00, 0x00, 0x01];
        let skills = ClientPacket::StatusRequest {
            request: StatusRequest::Skills,
            serial: Serial(1),
        };
        assert_eq!(decode_client_packet(&wire), Ok(skills.clone()));
        assert_eq!(encode_client_packet(&skills).expect("encode 0x34"), wire);
        for cut in 1..wire.len() {
            assert!(
                decode_client_packet(&wire[..cut]).is_err(),
                "a 0x34 cut at {cut} must err"
            );
        }

        let mut status = wire;
        status[5] = 0x04;
        assert_eq!(
            decode_client_packet(&status),
            Ok(ClientPacket::StatusRequest {
                request: StatusRequest::Status,
                serial: Serial(1),
            })
        );
        let mut odd = wire;
        odd[5] = 0x09;
        let decoded = decode_client_packet(&odd);
        assert_eq!(
            decoded,
            Ok(ClientPacket::StatusRequest {
                request: StatusRequest::Other(0x09),
                serial: Serial(1),
            })
        );
        assert_eq!(
            encode_client_packet(&decoded.expect("decoded")).expect("encode"),
            odd
        );
    }

    #[test]
    fn target_0x6c_round_trips_both_ways_and_tells_a_cancel() {
        let ask = ServerPacket::TargetCursor {
            ground: false,
            cursor: 0x0102_0304,
            flags: TargetFlags::Beneficial,
        };
        let wire = encode_server_packet(&ask).expect("encode 0x6C");
        let mut expected = vec![0x6C, 0, 1, 2, 3, 4, 2];
        expected.extend([0; 12]);
        assert_eq!(wire, expected);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(ask)
        );
        let mut odd = wire.clone();
        odd[6] = 9;
        assert!(
            decode_server_packet(&odd, ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "unknown flags"
        );

        // ClassicUO's Send_TargetObject: z as a sign-extended 16-bit value.
        let object = [
            0x6C, 0, 0, 0, 0, 7, 2, 0, 0, 0, 0x2A, 0x05, 0xDC, 0x06, 0x56, 0xFF, 0xFB, 0, 0,
        ];
        let answer = ClientPacket::TargetResponse {
            cursor_type: TARGET_OBJECT,
            cursor: 7,
            flags: 2,
            serial: Serial(0x2A),
            x: 0x05DC,
            y: 0x0656,
            z: -5,
            graphic: 0,
        };
        assert_eq!(decode_client_packet(&object), Ok(answer.clone()));
        assert_eq!(encode_client_packet(&answer).expect("encode"), object);
        assert!(!answer.is_target_cancel());

        // ClassicUO's Send_TargetCancel.
        let cancel = [
            0x6C, 0, 0, 0, 0, 7, 3, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0,
        ];
        let decoded = decode_client_packet(&cancel).expect("decode cancel");
        assert!(decoded.is_target_cancel());
        assert_eq!(encode_client_packet(&decoded).expect("encode"), cancel);
        let mut escape = cancel;
        escape[6] = 2;
        assert!(
            decode_client_packet(&escape)
                .expect("decode")
                .is_target_cancel(),
            "ModernUO's test: no serial and x, y at -1"
        );

        for cut in 1..object.len() {
            assert!(
                decode_client_packet(&object[..cut]).is_err(),
                "0x6C cut {cut}"
            );
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "server 0x6C cut {cut}"
            );
        }
    }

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
    fn double_click_0x06_splits_off_the_paperdoll_bit() {
        let plain = [0x06, 0x00, 0x00, 0x00, 0x05];
        let use_it = ClientPacket::DoubleClick {
            serial: Serial(5),
            paperdoll: false,
        };
        assert_eq!(decode_client_packet(&plain), Ok(use_it.clone()));
        assert_eq!(encode_client_packet(&use_it).expect("encode 0x06"), plain);

        let own = [0x06, 0x80, 0x00, 0x00, 0x01];
        let paperdoll = ClientPacket::DoubleClick {
            serial: Serial(1),
            paperdoll: true,
        };
        assert_eq!(decode_client_packet(&own), Ok(paperdoll.clone()));
        assert_eq!(encode_client_packet(&paperdoll).expect("encode 0x06"), own);

        for cut in 1..plain.len() {
            assert!(
                decode_client_packet(&plain[..cut]).is_err(),
                "0x06 cut {cut}"
            );
        }
    }

    #[test]
    fn single_click_0x09_round_trips() {
        let wire = [0x09, 0x00, 0x00, 0x00, 0x2A];
        let click = ClientPacket::SingleClick { serial: Serial(42) };
        assert_eq!(decode_client_packet(&wire), Ok(click.clone()));
        assert_eq!(encode_client_packet(&click).expect("encode 0x09"), wire);
        for cut in 1..wire.len() {
            assert!(
                decode_client_packet(&wire[..cut]).is_err(),
                "0x09 cut {cut}"
            );
        }
    }

    #[test]
    fn open_paperdoll_0x88_is_66_bytes_with_flags_last() {
        let paperdoll = ServerPacket::OpenPaperdoll {
            serial: Serial(1),
            text: "Aldric".to_string(),
            war_mode: true,
            can_lift: true,
        };
        let wire = encode_server_packet(&paperdoll).expect("encode 0x88");
        assert_eq!(wire.len(), 66);
        assert_eq!(&wire[..5], &[0x88, 0x00, 0x00, 0x00, 0x01]);
        assert_eq!(&wire[5..11], b"Aldric");
        assert!(wire[11..65].iter().all(|&b| b == 0));
        assert_eq!(wire[65], 0x03);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(paperdoll)
        );

        let long = ServerPacket::OpenPaperdoll {
            serial: Serial(1),
            text: "x".repeat(80),
            war_mode: false,
            can_lift: false,
        };
        let wire = encode_server_packet(&long).expect("encode a long 0x88");
        assert_eq!(wire.len(), 66, "the text is cut at 60 bytes");
        assert_eq!(wire[65], 0x00);
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "0x88 cut {cut}"
            );
        }
    }

    fn own_status() -> ServerPacket {
        ServerPacket::MobileStatus {
            serial: Serial(1),
            name: "Aldric".to_string(),
            hits: 60,
            hits_max: 70,
            can_rename: false,
            details: Some(StatusDetails {
                female: true,
                strength: 45,
                dexterity: 35,
                intelligence: 10,
                stamina: 35,
                stamina_max: 35,
                mana: 10,
                mana_max: 10,
                gold: 0x0102_0304,
                weight_max: 197,
                race: 1,
                stat_cap: 225,
                followers_max: 5,
                ..StatusDetails::default()
            }),
        }
    }

    #[test]
    fn mobile_status_0x11_writes_version_5_for_the_own_bar() {
        let status = own_status();
        let wire = encode_server_packet(&status).expect("encode 0x11");
        assert_eq!(wire.len(), 91, "ModernUO's version-5 length");
        assert_eq!(&wire[..3], &[0x11, 0x00, 0x5B]);
        assert_eq!(&wire[7..13], b"Aldric");
        assert_eq!(&wire[37..43], &[0x00, 0x3C, 0x00, 0x46, 0x00, 0x05]);
        assert_eq!(wire[43], 0x01, "female");
        assert_eq!(&wire[44..46], &[0x00, 45], "strength");
        assert_eq!(&wire[58..62], &[0x01, 0x02, 0x03, 0x04], "gold");
        assert_eq!(&wire[66..69], &[0x00, 197, 0x01], "max weight, race");
        assert_eq!(
            &wire[69..73],
            &[0x00, 225, 0x00, 0x05],
            "stat cap, followers"
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(status)
        );
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "0x11 cut {cut}"
            );
        }
        let mut odd_version = wire;
        odd_version[42] = 0x03;
        assert!(matches!(
            decode_server_packet(&odd_version, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
    }

    #[test]
    fn mobile_status_0x11_writes_version_0_for_another_bar() {
        let other = ServerPacket::MobileStatus {
            serial: Serial(2),
            name: "Bo".to_string(),
            hits: 25,
            hits_max: 25,
            can_rename: false,
            details: None,
        };
        let wire = encode_server_packet(&other).expect("encode compact 0x11");
        assert_eq!(wire.len(), 43);
        assert_eq!(&wire[..3], &[0x11, 0x00, 0x2B]);
        assert_eq!(wire[42], 0x00);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(other)
        );
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "compact 0x11 cut {cut}"
            );
        }
    }

    fn contained_item(serial: u32, grid_index: u8) -> ContainedItem {
        ContainedItem {
            serial: Serial::new(serial),
            graphic: 0x0EED,
            amount: 250,
            x: 0x4F,
            y: 0x6A,
            grid_index,
            container: Serial::new(0x4000_0001),
            hue: 0x0481,
        }
    }

    #[test]
    fn open_container_0x24_adds_the_high_seas_trailer_from_7_0_9_0() {
        let legacy = ServerPacket::OpenContainer {
            serial: Serial::new(0x4000_0001),
            gump: 0x003C,
            high_seas: false,
        };
        let wire = encode_server_packet(&legacy).expect("encode 0x24");
        assert_eq!(wire, [0x24, 0x40, 0x00, 0x00, 0x01, 0x00, 0x3C]);
        assert_eq!(wire.len(), OPEN_CONTAINER_LENGTH);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::new(7, 0, 8, 99)),
            Ok(legacy)
        );

        let high_seas = ServerPacket::OpenContainer {
            serial: Serial::new(0x4000_0001),
            gump: 0x003C,
            high_seas: true,
        };
        let wire = encode_server_packet(&high_seas).expect("encode 0x24 HS");
        assert_eq!(wire.len(), OPEN_CONTAINER_HIGH_SEAS_LENGTH);
        assert_eq!(&wire[7..], &[0x00, 0x7D]);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(high_seas)
        );
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "0x24 cut {cut}"
            );
        }
    }

    #[test]
    fn container_item_0x25_writes_the_grid_index_from_6_0_1_7() {
        let grid = ServerPacket::ContainerItem {
            item: contained_item(0x4000_0002, 3),
            grid: true,
        };
        let wire = encode_server_packet(&grid).expect("encode 0x25 grid");
        assert_eq!(wire.len(), ADD_ITEM_TO_CONTAINER_GRID_LENGTH);
        assert_eq!(&wire[..5], &[0x25, 0x40, 0x00, 0x00, 0x02]);
        assert_eq!(&wire[7..14], &[0x00, 0x00, 0xFA, 0x00, 0x4F, 0x00, 0x6A]);
        assert_eq!(wire[14], 3, "grid index before the container");
        assert_eq!(&wire[15..19], &[0x40, 0x00, 0x00, 0x01]);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(grid)
        );

        let legacy = ServerPacket::ContainerItem {
            item: contained_item(0x4000_0002, 0),
            grid: false,
        };
        let old = ClientVersion::new(6, 0, 1, 6);
        let wire = encode_server_packet(&legacy).expect("encode 0x25");
        assert_eq!(wire.len(), ADD_ITEM_TO_CONTAINER_LENGTH);
        assert_eq!(&wire[14..18], &[0x40, 0x00, 0x00, 0x01]);
        assert_eq!(decode_server_packet(&wire, old), Ok(legacy));
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], old).is_err(),
                "0x25 cut {cut}"
            );
        }
    }

    #[test]
    fn container_contents_0x3c_counts_its_items() {
        for (grid, version) in [
            (true, ClientVersion::DEFAULT_CLASSIC_UO),
            (false, ClientVersion::new(5, 0, 9, 0)),
        ] {
            let index = u8::from(grid);
            let packet = ServerPacket::ContainerContents {
                items: vec![
                    contained_item(0x4000_0002, index),
                    contained_item(0x4000_0003, index),
                ],
                grid,
            };
            let wire = encode_server_packet(&packet).expect("encode 0x3C");
            let each = if grid { 20 } else { 19 };
            assert_eq!(wire.len(), 5 + 2 * each);
            assert_eq!(&wire[..5], &[0x3C, 0x00, 5 + 2 * each as u8, 0x00, 0x02]);
            assert_eq!(decode_server_packet(&wire, version), Ok(packet));
            for cut in 1..wire.len() {
                assert!(
                    decode_server_packet(&wire[..cut], version).is_err(),
                    "0x3C cut {cut}"
                );
            }
        }
        let empty = ServerPacket::ContainerContents {
            items: Vec::new(),
            grid: true,
        };
        let wire = encode_server_packet(&empty).expect("encode empty 0x3C");
        assert_eq!(wire, [0x3C, 0x00, 0x05, 0x00, 0x00]);
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
            Ok(empty)
        );
        // A count the length does not hold is refused, not read past.
        let mut lying = wire;
        lying[4] = 0x01;
        assert!(decode_server_packet(&lying, ClientVersion::DEFAULT_CLASSIC_UO).is_err());
    }

    #[test]
    fn vendor_sell_list_0x9e() {
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        let list = ServerPacket::VendorSellList {
            vendor: Serial::new(0x0000_0042),
            offers: vec![VendorSellOffer {
                serial: Serial::new(0x4000_0007),
                graphic: 0x0F6B,
                hue: 0,
                amount: 3,
                price: 4,
                name: "torch".to_string(),
            }],
        };
        let wire = encode_server_packet(&list).expect("encode 0x9E");
        assert_eq!(wire.len(), 9 + 14 + 5);
        assert_eq!(
            &wire[..9],
            &[0x9E, 0x00, 28, 0x00, 0x00, 0x00, 0x42, 0x00, 0x01]
        );
        assert_eq!(
            &wire[9..],
            &[
                0x40, 0x00, 0x00, 0x07, 0x0F, 0x6B, 0, 0, 0, 3, 0, 4, 0, 5, b't', b'o', b'r', b'c',
                b'h'
            ]
        );
        assert_eq!(decode_server_packet(&wire, version), Ok(list));
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], version).is_err(),
                "0x9E cut {cut}"
            );
        }
    }

    #[test]
    fn vendor_buy_list_0x74_and_end_vendor_buy_0x3b() {
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        let list = ServerPacket::VendorBuyList {
            container: Serial::new(0x7F00_0000),
            wares: vec![
                VendorWare {
                    price: 8,
                    name: "torch".to_string(),
                },
                VendorWare {
                    price: 1_000,
                    name: "1041361".to_string(),
                },
            ],
        };
        let wire = encode_server_packet(&list).expect("encode 0x74");
        assert_eq!(wire.len(), 8 + (4 + 1 + 6) + (4 + 1 + 8));
        assert_eq!(&wire[..8], &[0x74, 0x00, 32, 0x7F, 0x00, 0x00, 0x00, 0x02]);
        assert_eq!(
            &wire[8..19],
            &[0, 0, 0, 8, 6, b't', b'o', b'r', b'c', b'h', 0]
        );
        assert_eq!(decode_server_packet(&wire, version), Ok(list));
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], version).is_err(),
                "0x74 cut {cut}"
            );
        }

        let end = ServerPacket::EndVendorBuy {
            vendor: Serial::new(0x0000_0042),
        };
        let wire = encode_server_packet(&end).expect("encode 0x3B");
        assert_eq!(wire, [0x3B, 0x00, 0x08, 0x00, 0x00, 0x00, 0x42, 0x00]);
        assert_eq!(decode_server_packet(&wire, version), Ok(end));
    }

    #[test]
    fn secure_trade_0x6f_both_ways() {
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        let open = ServerPacket::TradeOpen {
            partner: Serial::new(0x0000_0002),
            mine: Serial::new(0x7E00_0000),
            theirs: Serial::new(0x7E00_0001),
            name: "Bob".to_string(),
        };
        let wire = encode_server_packet(&open).expect("encode 0x6F open");
        assert_eq!(wire.len(), 47, "ModernUO DisplaySecureTrade");
        assert_eq!(&wire[..4], &[0x6F, 0x00, 47, 0]);
        assert_eq!(&wire[16..20], &[1, b'B', b'o', b'b']);
        assert_eq!(decode_server_packet(&wire, version), Ok(open));

        let checks = ServerPacket::TradeChecks {
            container: Serial::new(0x7E00_0000),
            mine: true,
            theirs: false,
        };
        let wire = encode_server_packet(&checks).expect("encode 0x6F update");
        assert_eq!(
            wire,
            [0x6F, 0, 17, 2, 0x7E, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]
        );
        assert_eq!(decode_server_packet(&wire, version), Ok(checks));
        let close = ServerPacket::TradeClose {
            container: Serial::new(0x7E00_0000),
        };
        let wire = encode_server_packet(&close).expect("encode 0x6F close");
        assert_eq!(wire.len(), 17);
        assert_eq!(decode_server_packet(&wire, version), Ok(close));

        // ClassicUO's Send_TradeResponse: action, container, then the state or the gold.
        let container = Serial::new(0x7E00_0001);
        for action in [
            TradeAction::Cancel,
            TradeAction::Accept(true),
            TradeAction::Accept(false),
            TradeAction::Gold {
                gold: 1_500,
                platinum: 2,
            },
        ] {
            let packet = ClientPacket::SecureTrade { container, action };
            let wire = encode_client_packet(&packet).expect("encode client 0x6F");
            assert_eq!(decode_client_packet(&wire), Ok(packet));
        }
        let accept = [0x6F, 0, 12, 2, 0x7E, 0, 0, 1, 0, 0, 0, 1];
        assert_eq!(
            decode_client_packet(&accept),
            Ok(ClientPacket::SecureTrade {
                container,
                action: TradeAction::Accept(true),
            })
        );
        assert!(decode_client_packet(&[0x6F, 0, 8, 9, 0x7E, 0, 0, 1]).is_err());
    }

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

    fn ground_item(direction: u8, hue: u16, flags: u8) -> GroundItem {
        GroundItem {
            serial: Serial::new(0x4000_0123),
            graphic: 0x0EED,
            amount: 250,
            pos: Point3D::new(1434, 1699, -2),
            direction,
            hue,
            flags,
        }
    }

    #[test]
    fn world_item_layout_follows_the_client_version() {
        assert_eq!(
            WorldItemLayout::for_version(ClientVersion::new(6, 0, 14, 2)),
            WorldItemLayout::Legacy
        );
        assert_eq!(
            WorldItemLayout::for_version(ClientVersion::CV_7000),
            WorldItemLayout::StygianAbyss
        );
        assert_eq!(
            WorldItemLayout::for_version(ClientVersion::new(7, 0, 8, 99)),
            WorldItemLayout::StygianAbyss
        );
        assert_eq!(
            WorldItemLayout::for_version(ClientVersion::CV_7090),
            WorldItemLayout::HighSeas
        );
        assert_eq!(
            WorldItemLayout::for_version(ClientVersion::DEFAULT_CLASSIC_UO),
            WorldItemLayout::HighSeas
        );
    }

    #[test]
    fn world_item_round_trips_in_every_layout() {
        for (layout, version) in [
            (WorldItemLayout::Legacy, ClientVersion::new(6, 0, 14, 2)),
            (WorldItemLayout::StygianAbyss, ClientVersion::CV_7000),
            (WorldItemLayout::HighSeas, ClientVersion::DEFAULT_CLASSIC_UO),
        ] {
            for item in [ground_item(0, 0, 0), ground_item(3, 0x0481, 0x20)] {
                let pkt = ServerPacket::WorldItem { item, layout };
                let wire = encode_server_packet(&pkt).expect("encode world item");
                assert_eq!(
                    decode_server_packet(&wire, version).expect("decode world item"),
                    pkt,
                    "{layout:?}"
                );
            }
        }
    }

    #[test]
    fn legacy_world_item_0x1a_flags_its_optional_fields() {
        let bare = encode_server_packet(&ServerPacket::WorldItem {
            item: ground_item(0, 0, 0),
            layout: WorldItemLayout::Legacy,
        })
        .expect("encode bare 0x1A");
        assert_eq!(
            bare,
            [
                0x1A, 0x00, 0x10, // id, length 16
                0xC0, 0x00, 0x01, 0x23, // serial with the amount bit
                0x0E, 0xED, // graphic
                0x00, 0xFA, // amount
                0x05, 0x9A, // x, no direction
                0x06, 0xA3, // y, no hue, no flags
                0xFE, // z
            ]
        );

        let full = encode_server_packet(&ServerPacket::WorldItem {
            item: ground_item(3, 0x0481, 0x20),
            layout: WorldItemLayout::Legacy,
        })
        .expect("encode full 0x1A");
        assert_eq!(
            full,
            [
                0x1A, 0x00, 0x14, // id, length 20
                0xC0, 0x00, 0x01, 0x23, // serial with the amount bit
                0x0E, 0xED, // graphic
                0x00, 0xFA, // amount
                0x85, 0x9A, // x with the direction bit
                0xC6, 0xA3, // y with the hue and flags bits
                0x03, // direction
                0xFE, // z
                0x04, 0x81, // hue
                0x20, // flags
            ]
        );
    }

    #[test]
    fn legacy_world_item_0x1a_reads_what_other_servers_write() {
        // No amount (reads as one) and a graphic increment, as ClassicUO accepts.
        let wire = [
            0x1A, 0x00, 0x0F, // id, length 15
            0x40, 0x00, 0x00, 0x07, // serial, no amount bit
            0x8E, 0xE9, 0x02, // graphic 0x0EE9 with the increment bit, plus 2
            0x00, 0x10, // x
            0x00, 0x20, // y
            0x05, // z
        ];
        let pkt = decode_server_packet(&wire, ClientVersion::new(5, 0, 9, 0)).expect("decode");
        assert_eq!(
            pkt,
            ServerPacket::WorldItem {
                item: GroundItem {
                    serial: Serial::new(0x4000_0007),
                    graphic: 0x0EEB,
                    amount: 1,
                    pos: Point3D::new(0x10, 0x20, 5),
                    direction: 0,
                    hue: 0,
                    flags: 0,
                },
                layout: WorldItemLayout::Legacy,
            }
        );
    }

    #[test]
    fn world_item_0xf3_lengths_come_from_the_packet_table() {
        let item = ground_item(3, 0x0481, 0x20);
        for (layout, version) in [
            (WorldItemLayout::StygianAbyss, ClientVersion::CV_7000),
            (WorldItemLayout::HighSeas, ClientVersion::CV_7090),
        ] {
            let wire = encode_server_packet(&ServerPacket::WorldItem { item, layout })
                .expect("encode 0xF3");
            assert_eq!(
                uo_types::packet_table::PacketLengthTable::for_version(version).get(0xF3),
                uo_types::packet_table::PacketLength::Fixed(wire.len()),
                "{layout:?}"
            );
            assert_eq!(&wire[..4], &[0xF3, 0x00, 0x01, 0x00]);
            assert_eq!(&wire[4..8], &[0x40, 0x00, 0x01, 0x23]);
            // The amount is written twice.
            assert_eq!(&wire[11..15], &[0x00, 0xFA, 0x00, 0xFA]);
        }
    }

    #[test]
    fn world_item_rejects_what_its_wire_cannot_carry() {
        let cases = [
            (
                GroundItem {
                    graphic: 0x4000,
                    ..ground_item(0, 0, 0)
                },
                WorldItemLayout::Legacy,
            ),
            (
                GroundItem {
                    serial: Serial::new(0x8000_0001),
                    ..ground_item(0, 0, 0)
                },
                WorldItemLayout::Legacy,
            ),
            (
                GroundItem {
                    pos: Point3D::new(0x8000, 10, 0),
                    ..ground_item(0, 0, 0)
                },
                WorldItemLayout::HighSeas,
            ),
            (
                GroundItem {
                    pos: Point3D::new(10, 0x4000, 0),
                    ..ground_item(0, 0, 0)
                },
                WorldItemLayout::StygianAbyss,
            ),
            (
                GroundItem {
                    pos: Point3D::new(10, 0x4000, 0),
                    ..ground_item(0, 0, 0)
                },
                WorldItemLayout::Legacy,
            ),
        ];
        for (item, layout) in cases {
            assert!(
                matches!(
                    encode_server_packet(&ServerPacket::WorldItem { item, layout }),
                    Err(ProtocolError::FieldOutOfRange { .. })
                ),
                "{item:?} {layout:?}"
            );
        }
        // Graphics from 0x4000 need 0xF3.
        let high = GroundItem {
            graphic: 0x4000,
            ..ground_item(0, 0, 0)
        };
        encode_server_packet(&ServerPacket::WorldItem {
            item: high,
            layout: WorldItemLayout::HighSeas,
        })
        .expect("0xF3 carries every graphic");
    }

    #[test]
    fn lift_reject_and_drop_ack_round_trip() {
        let v = ClientVersion::DEFAULT_CLASSIC_UO;
        for (reason, code) in [
            (LiftRejectReason::CannotLift, 0),
            (LiftRejectReason::OutOfRange, 1),
            (LiftRejectReason::OutOfSight, 2),
            (LiftRejectReason::NotYours, 3),
            (LiftRejectReason::AlreadyHolding, 4),
        ] {
            let packet = ServerPacket::LiftReject { reason };
            let wire = encode_server_packet(&packet).expect("encode");
            assert_eq!(wire, vec![0x27, code]);
            assert_eq!(decode_server_packet(&wire, v), Ok(packet));
        }
        assert!(decode_server_packet(&[0x27, 5], v).is_err());
        let wire = encode_server_packet(&ServerPacket::DropAck).expect("encode");
        assert_eq!(wire, vec![0x29]);
        assert_eq!(decode_server_packet(&wire, v), Ok(ServerPacket::DropAck));
    }

    #[test]
    fn world_item_rejects_truncation_and_multis() {
        for (layout, version) in [
            (WorldItemLayout::Legacy, ClientVersion::new(6, 0, 14, 2)),
            (WorldItemLayout::StygianAbyss, ClientVersion::CV_7000),
            (WorldItemLayout::HighSeas, ClientVersion::DEFAULT_CLASSIC_UO),
        ] {
            let wire = encode_server_packet(&ServerPacket::WorldItem {
                item: ground_item(3, 0x0481, 0x20),
                layout,
            })
            .expect("encode world item");
            for cut in 1..wire.len() {
                let err = decode_server_packet(&wire[..cut], version)
                    .expect_err("a truncated world item must err");
                assert!(
                    matches!(err, ProtocolError::UnexpectedEof { .. }),
                    "{layout:?} cut {cut}: {err:?}"
                );
            }
        }

        let mut multi = encode_server_packet(&ServerPacket::WorldItem {
            item: ground_item(0, 0, 0),
            layout: WorldItemLayout::HighSeas,
        })
        .expect("encode 0xF3");
        multi[3] = 0x02;
        assert!(matches!(
            decode_server_packet(&multi, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange { .. })
        ));
    }

    #[test]
    fn resync_request_reads_classicuo_bytes_and_round_trips() {
        // ClassicUO's Send_Resync: the id, then the fixed length zero-filled.
        assert_eq!(
            decode_client_packet(&[0x22, 0x00, 0x00]),
            Ok(ClientPacket::ResyncRequest)
        );
        let wire = encode_client_packet(&ClientPacket::ResyncRequest).expect("encode");
        assert_eq!(wire, vec![0x22, 0x00, 0x00]);
        assert!(decode_client_packet(&[0x22, 0x00]).is_err());
    }

    #[test]
    fn capabilities_0xbf_roundtrip_both_directions() {
        let announced = Capabilities::AGENT_SURFACE.union(Capabilities::UI_TREE);
        let wire = encode_client_packet(&ClientPacket::Capabilities { announced })
            .expect("encode C->S capabilities");
        assert_eq!(
            wire,
            vec![0xBF, 0x00, 0x09, 0x4E, 0x54, 0x00, 0x00, 0x00, 0x41]
        );
        assert_eq!(
            decode_client_packet(&wire).expect("decode C->S capabilities"),
            ClientPacket::Capabilities { announced }
        );

        let accepted = Capabilities::AGENT_SURFACE;
        let wire = encode_server_packet(&ServerPacket::CapabilitiesAccepted { accepted })
            .expect("encode S->C capabilities");
        assert_eq!(
            wire,
            vec![0xBF, 0x00, 0x09, 0x4E, 0x54, 0x00, 0x00, 0x00, 0x40]
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO)
                .expect("decode S->C capabilities"),
            ServerPacket::CapabilitiesAccepted { accepted }
        );
    }

    #[test]
    fn capabilities_0xbf_keeps_unnamed_bits() {
        let announced = Capabilities(0x8000_0001);
        let wire = encode_client_packet(&ClientPacket::Capabilities { announced }).expect("encode");
        assert_eq!(
            decode_client_packet(&wire).expect("decode"),
            ClientPacket::Capabilities { announced }
        );
    }

    #[test]
    fn capabilities_0xbf_truncated_and_overlong_err() {
        let wire = encode_client_packet(&ClientPacket::Capabilities {
            announced: Capabilities::AGENT_SURFACE,
        })
        .expect("encode");
        // Cuts inside the bitset lose bytes; cuts before it lose the subcommand.
        for cut in 3..wire.len() {
            let err = decode_client_packet(&wire[..cut]).expect_err("a cut payload must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "cut at {cut}: {err:?}"
            );
            let err = decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO)
                .expect_err("a cut answer must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "cut at {cut}: {err:?}"
            );
        }

        let mut long = wire.clone();
        long.push(0);
        long[2] = 10;
        assert!(matches!(
            decode_client_packet(&long),
            Err(ProtocolError::FieldOutOfRange { value: 5, .. })
        ));
        assert!(matches!(
            decode_server_packet(&long, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange { value: 5, .. })
        ));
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

    #[test]
    fn a_stat_lock_arrow_is_0xbf_0x1a_and_the_answer_0xbf_0x19_type_2() {
        let request = ClientPacket::StatLockRequest {
            stat: Stat::Dex,
            lock: SkillLock::Down,
        };
        let wire = encode_client_packet(&request).expect("encode");
        assert_eq!(wire, vec![0xBF, 0x00, 0x07, 0x00, 0x1A, 0x01, 0x01]);
        assert_eq!(decode_client_packet(&wire).expect("decode"), request);
        assert!(
            decode_client_packet(&[0xBF, 0x00, 0x07, 0x00, 0x1A, 0x03, 0x00]).is_err(),
            "no fourth stat"
        );
        assert!(
            decode_client_packet(&[0xBF, 0x00, 0x07, 0x00, 0x1A, 0x00, 0x03]).is_err(),
            "no fourth lock"
        );

        let locks = ServerPacket::StatLocks {
            serial: Serial::new(0x0000_0002),
            locks: [SkillLock::Up, SkillLock::Down, SkillLock::Locked],
        };
        let wire = encode_server_packet(&locks).expect("encode");
        assert_eq!(
            wire,
            vec![
                0xBF,
                0x00,
                0x0C,
                0x00,
                0x19,
                0x02,
                0x00,
                0x00,
                0x00,
                0x02,
                0x00,
                0b0000_0110
            ]
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
            locks
        );
    }

    #[test]
    fn other_0xbf_subcommands_stay_general_info() {
        let wire = encode_client_packet(&ClientPacket::GeneralInfo {
            subcommand: 0x0B,
            payload: b"ENU\0".to_vec(),
        })
        .expect("encode");
        assert!(matches!(
            decode_client_packet(&wire).expect("decode"),
            ClientPacket::GeneralInfo {
                subcommand: 0x0B,
                ..
            }
        ));
    }
}
