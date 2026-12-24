//! Zero-dependency Ultima Online domain primitives and single-owner packet length table.

pub mod capabilities;
pub mod packet_table;
pub mod skill_ids;

pub use capabilities::Capabilities;

use std::fmt;
use std::str::FromStr;

/// Maximum legal Ultima Online packet size on the wire (16-bit length field).
pub const MAX_PACKET_SIZE: usize = 0xFFFF;

/// A 32-bit Ultima Online world entity identifier (always big-endian on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Serial(pub u32);

impl Serial {
    /// Null / unassigned serial.
    pub const ZERO: Self = Self(0);
    /// System / broadcast sentinel serial (`0xFFFF_FFFF`).
    pub const MINUS_ONE: Self = Self(0xFFFF_FFFF);
    /// First legal mobile serial.
    pub const MOBILE_MIN: u32 = 0x0000_0001;
    /// Last legal mobile serial.
    pub const MOBILE_MAX: u32 = 0x3FFF_FFFF;
    /// First legal item serial.
    pub const ITEM_MIN: u32 = 0x4000_0000;
    /// Last legal item serial.
    pub const ITEM_MAX: u32 = 0x7FFF_FFFF;
    /// First legal social/collective/crisis entity serial (non-wire).
    pub const SOCIAL_MIN: u32 = 0x8000_0000;
    /// Last legal social/collective/crisis entity serial (leaving `0xFFFF_FFFF` as `MINUS_ONE`).
    pub const SOCIAL_MAX: u32 = 0xFFFF_FFFE;

    /// Creates a new `Serial` from a raw `u32`.
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw `u32` value.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns `true` if this serial lies in the UO Mobile range (`0x0000_0001..=0x3FFF_FFFF`).
    #[must_use]
    pub const fn is_mobile(self) -> bool {
        self.0 >= Self::MOBILE_MIN && self.0 <= Self::MOBILE_MAX
    }

    /// Returns `true` if this serial lies in the UO Item range (`0x4000_0000..=0x7FFF_FFFF`).
    #[must_use]
    pub const fn is_item(self) -> bool {
        self.0 >= Self::ITEM_MIN && self.0 <= Self::ITEM_MAX
    }

    /// Returns `true` if this serial lies in the non-wire social/collective/crisis entity range
    /// (`0x8000_0000..=0xFFFF_FFFE`).
    #[must_use]
    pub const fn is_social(self) -> bool {
        self.0 >= Self::SOCIAL_MIN && self.0 <= Self::SOCIAL_MAX
    }

    /// Returns `true` if this serial refers to a UO wire mobile or item.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.is_mobile() || self.is_item()
    }

    /// Returns `true` if this serial refers to any persistent world entity (mobile, item, or
    /// social entity).
    #[must_use]
    pub const fn is_world_entity(self) -> bool {
        self.is_mobile() || self.is_item() || self.is_social()
    }
}

impl fmt::Display for Serial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08X}", self.0)
    }
}

/// 3D tile coordinate in a Ultima Online facet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Point3D {
    /// Horizontal east-west coordinate.
    pub x: u16,
    /// Vertical north-south coordinate.
    pub y: u16,
    /// Signed elevation in UO Z units (`-128..=127`).
    pub z: i8,
}

impl Point3D {
    /// Creates a new coordinate.
    #[must_use]
    pub const fn new(x: u16, y: u16, z: i8) -> Self {
        Self { x, y, z }
    }

    /// Chebyshev tile distance in the XY plane (UO standard range check).
    #[must_use]
    pub const fn chebyshev_distance(self, other: Self) -> u16 {
        let dx = self.x.abs_diff(other.x);
        let dy = self.y.abs_diff(other.y);
        if dx > dy { dx } else { dy }
    }

    /// The tiles of the straight line from here to `other` (integer Bresenham), both ends
    /// included.
    #[must_use]
    pub fn line_to(self, other: Self) -> Vec<(u16, u16)> {
        let (mut x, mut y) = (i32::from(self.x), i32::from(self.y));
        let (tx, ty) = (i32::from(other.x), i32::from(other.y));
        let dx = (tx - x).abs();
        let dy = -(ty - y).abs();
        let sx = if x < tx { 1 } else { -1 };
        let sy = if y < ty { 1 } else { -1 };
        let mut err = dx + dy;
        let mut out = Vec::new();
        loop {
            // Between two tiles, so within their range.
            out.push((x as u16, y as u16));
            if x == tx && y == ty {
                break;
            }
            let e2 = err * 2;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
        out
    }

    /// Every tile a body touches on its straight way from here to `other`: the line's, without
    /// the first, and both corners wherever it goes diagonally.
    #[must_use]
    pub fn way_to(self, other: Self) -> Vec<(u16, u16)> {
        let mut out = Vec::new();
        for step in self.line_to(other).windows(2) {
            let (here, next) = (step[0], step[1]);
            if here.0 != next.0 && here.1 != next.1 {
                out.extend([(here.0, next.1), (next.0, here.1)]);
            }
            out.push(next);
        }
        out
    }

    /// Applies one tile step in `dir`, saturating at facet bounds.
    #[must_use]
    pub fn stepped(self, dir: Direction, width: u16, height: u16) -> Self {
        let (dx, dy) = dir.delta();
        let nx = i32::from(self.x) + i32::from(dx);
        let ny = i32::from(self.y) + i32::from(dy);
        let max_x = i32::from(width.saturating_sub(1));
        let max_y = i32::from(height.saturating_sub(1));
        Self {
            x: nx.clamp(0, max_x) as u16,
            y: ny.clamp(0, max_y) as u16,
            z: self.z,
        }
    }
}

/// UO 8-way facing direction (low 3 bits of wire direction byte).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum Direction {
    /// `0x00`: (0, -1)
    #[default]
    North = 0,
    /// `0x01`: (+1, -1)
    Right = 1,
    /// `0x02`: (+1, 0)
    East = 2,
    /// `0x03`: (+1, +1)
    Down = 3,
    /// `0x04`: (0, +1)
    South = 4,
    /// `0x05`: (-1, +1)
    Left = 5,
    /// `0x06`: (-1, 0)
    West = 6,
    /// `0x07`: (-1, -1)
    Up = 7,
}

impl Direction {
    /// Every direction, in wire order: `ALL[d as usize]` is `d`.
    pub const ALL: [Self; 8] = [
        Self::North,
        Self::Right,
        Self::East,
        Self::Down,
        Self::South,
        Self::Left,
        Self::West,
        Self::Up,
    ];
    /// Bitmask selecting the 3-bit cardinal/ordinal facing.
    pub const FACING_MASK: u8 = 0x07;
    /// Bitflag indicating running movement on the wire (`0x80`).
    pub const RUNNING_FLAG: u8 = 0x80;

    /// Parses a wire direction byte into `(Direction, is_running)`.
    #[must_use]
    pub const fn from_wire(raw: u8) -> (Self, bool) {
        let running = (raw & Self::RUNNING_FLAG) != 0;
        let dir = match raw & Self::FACING_MASK {
            0 => Self::North,
            1 => Self::Right,
            2 => Self::East,
            3 => Self::Down,
            4 => Self::South,
            5 => Self::Left,
            6 => Self::West,
            _ => Self::Up,
        };
        (dir, running)
    }

    /// Encodes facing and optional running flag back into a UO wire byte.
    #[must_use]
    pub const fn to_wire(self, running: bool) -> u8 {
        (self as u8) | if running { Self::RUNNING_FLAG } else { 0 }
    }

    /// Returns the `(dx, dy)` tile delta for one step in this direction.
    #[must_use]
    pub const fn delta(self) -> (i8, i8) {
        match self {
            Self::North => (0, -1),
            Self::Right => (1, -1),
            Self::East => (1, 0),
            Self::Down => (1, 1),
            Self::South => (0, 1),
            Self::Left => (-1, 1),
            Self::West => (-1, 0),
            Self::Up => (-1, -1),
        }
    }
}

/// Standard Ultima Online map facets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum Facet {
    /// Map 0 (Felucca).
    #[default]
    Felucca = 0,
    /// Map 1 (Trammel).
    Trammel = 1,
    /// Map 2 (Ilshenar).
    Ilshenar = 2,
    /// Map 3 (Malas).
    Malas = 3,
    /// Map 4 (Tokuno).
    Tokuno = 4,
    /// Map 5 (Ter Mur).
    TerMur = 5,
}

impl Facet {
    /// Returns the standard `(width, height)` in tiles for modern (ML/SA+) UO clients.
    #[must_use]
    pub const fn dimensions(self) -> (u16, u16) {
        match self {
            Self::Felucca | Self::Trammel => (7168, 4096),
            Self::Ilshenar => (2304, 1600),
            Self::Malas => (2560, 2048),
            Self::Tokuno => (1448, 1448),
            Self::TerMur => (1280, 4096),
        }
    }

    /// Returns the numeric UO map ID.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Parses a UO map ID byte.
    #[must_use]
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Felucca),
            1 => Some(Self::Trammel),
            2 => Some(Self::Ilshenar),
            3 => Some(Self::Malas),
            4 => Some(Self::Tokuno),
            5 => Some(Self::TerMur),
            _ => None,
        }
    }
}

/// Semantic UO client version used to calibrate protocol quirks and packet lengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientVersion {
    /// Major version (e.g., `7`).
    pub major: u32,
    /// Minor version (e.g., `0`).
    pub minor: u32,
    /// Revision (e.g., `103`).
    pub revision: u32,
    /// Prototype/patch number (e.g., `2`).
    pub prototype: u32,
}

impl ClientVersion {
    /// Version `5.0.0.0` (`0x0B` shrunk to 7 bytes).
    pub const CV_500A: Self = Self::new(5, 0, 0, 0);
    /// Version `5.0.9.0`.
    pub const CV_5090: Self = Self::new(5, 0, 9, 0);
    /// Version `6.0.1.3`.
    pub const CV_6013: Self = Self::new(6, 0, 1, 3);
    /// Version `6.0.1.7` (container grid index added to `0x08`/`0x25`).
    pub const CV_6017: Self = Self::new(6, 0, 1, 7);
    /// Version `6.0.5.0` (`0xEF` extended seed packet introduced).
    pub const CV_6050: Self = Self::new(6, 0, 5, 0);
    /// Version `6.0.6.0`.
    pub const CV_6060: Self = Self::new(6, 0, 6, 0);
    /// Version `6.0.14.2` (`0xB9` Supported Features expanded from 3 to 5 bytes).
    pub const CV_60142: Self = Self::new(6, 0, 14, 2);
    /// Version `7.0.0.0` (Stygian Abyss / `0xF3` object info).
    pub const CV_7000: Self = Self::new(7, 0, 0, 0);
    /// Version `7.0.9.0` (`0xF3` expanded from 24 to 26 bytes).
    pub const CV_7090: Self = Self::new(7, 0, 9, 0);
    /// Version `7.0.13.0` (`0xA9` Character List new city format with coordinates).
    pub const CV_70130: Self = Self::new(7, 0, 13, 0);
    /// Version `7.0.18.0` (`0x00` Create Character expanded to 106 bytes).
    pub const CV_70180: Self = Self::new(7, 0, 18, 0);
    /// Version `7.0.30.0` (extended status bar, `0x11` tier 6).
    pub const CV_70300: Self = Self::new(7, 0, 30, 0);
    /// Version `7.0.33.1` (`0x78` Mobile Incoming always writes equipped-item hues).
    pub const CV_70331: Self = Self::new(7, 0, 33, 1);
    /// Version `7.0.64.0`.
    pub const CV_706400: Self = Self::new(7, 0, 64, 0);
    /// Version `7.0.104.0`.
    pub const CV_7010400: Self = Self::new(7, 0, 104, 0);
    /// Default modern ClassicUO baseline (`7.0.103.2`).
    pub const DEFAULT_CLASSIC_UO: Self = Self::new(7, 0, 103, 2);

    /// Creates a new `ClientVersion`.
    #[must_use]
    pub const fn new(major: u32, minor: u32, revision: u32, prototype: u32) -> Self {
        Self {
            major,
            minor,
            revision,
            prototype,
        }
    }

    /// Returns `true` if `0xB9` uses the 5-byte (`u32` flags) wire layout (`>= 6.0.14.2`).
    #[must_use]
    pub const fn extended_supported_features(self) -> bool {
        self.ge_const(Self::CV_60142)
    }

    /// Returns `true` if `0xA9` uses the 7.0.13.0+ city list format.
    #[must_use]
    pub const fn new_character_list(self) -> bool {
        self.ge_const(Self::CV_70130)
    }

    /// Returns `true` if container packets include grid index bytes (`>= 6.0.1.7`).
    #[must_use]
    pub const fn container_grid_lines(self) -> bool {
        self.ge_const(Self::CV_6017)
    }

    /// Returns `true` if the client understands Stygian Abyss (`>= 7.0.0.0`): `0xF3` object info,
    /// `0xE2` animations, and mobile flag `0x04` meaning Flying instead of Poisoned.
    #[must_use]
    pub const fn stygian_abyss(self) -> bool {
        self.ge_const(Self::CV_7000)
    }

    /// Returns `true` if the client understands High Seas (`>= 7.0.9.0`): 26-byte `0xF3` and
    /// 9-byte `0x24` layouts.
    #[must_use]
    pub const fn high_seas(self) -> bool {
        self.ge_const(Self::CV_7090)
    }

    /// Returns `true` if the client accepts extended status bars (`>= 7.0.30.0`, `0x11` tier 6).
    #[must_use]
    pub const fn extended_status(self) -> bool {
        self.ge_const(Self::CV_70300)
    }

    /// Returns `true` if `0x78` Mobile Incoming uses the new layout (`>= 7.0.33.1`): full 16-bit
    /// item graphics and the item hue always written.
    #[must_use]
    pub const fn new_mobile_incoming(self) -> bool {
        self.ge_const(Self::CV_70331)
    }

    /// Returns `true` if the client accepts the compressed spellbook content packet (`>= 5.0.0a`).
    #[must_use]
    pub const fn new_spellbook(self) -> bool {
        self.ge_const(Self::CV_500A)
    }

    /// Const-compatible `>=` comparison.
    #[must_use]
    pub const fn ge_const(self, other: Self) -> bool {
        if self.major != other.major {
            return self.major > other.major;
        }
        if self.minor != other.minor {
            return self.minor > other.minor;
        }
        if self.revision != other.revision {
            return self.revision > other.revision;
        }
        self.prototype >= other.prototype
    }
}

impl Default for ClientVersion {
    fn default() -> Self {
        Self::DEFAULT_CLASSIC_UO
    }
}

impl fmt::Display for ClientVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{}.{}.{}",
            self.major, self.minor, self.revision, self.prototype
        )
    }
}

/// Error returned when parsing a `ClientVersion` string fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseClientVersionError;

impl fmt::Display for ParseClientVersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid UO client version string (expected major.minor.revision[.prototype])")
    }
}

impl std::error::Error for ParseClientVersionError {}

impl FromStr for ClientVersion {
    type Err = ParseClientVersionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim().trim_end_matches('\0');
        let mut parts = trimmed.split('.');
        let major = parts
            .next()
            .ok_or(ParseClientVersionError)?
            .parse()
            .map_err(|_| ParseClientVersionError)?;
        let minor = parts
            .next()
            .ok_or(ParseClientVersionError)?
            .parse()
            .map_err(|_| ParseClientVersionError)?;
        let rev_raw = parts.next().ok_or(ParseClientVersionError)?;
        // Handle legacy letter suffixes like "5.0.0a" by stripping trailing ASCII letters.
        let rev_digits: String = rev_raw.chars().take_while(char::is_ascii_digit).collect();
        let revision = rev_digits.parse().map_err(|_| ParseClientVersionError)?;
        let prototype = match parts.next() {
            Some(p) => {
                let p_digits: String = p.chars().take_while(char::is_ascii_digit).collect();
                p_digits.parse().unwrap_or(0)
            }
            None => 0,
        };
        Ok(Self::new(major, minor, revision, prototype))
    }
}

/// Standard Ultima Online mobile notoriety color flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum Notoriety {
    /// Blue (Innocent).
    #[default]
    Innocent = 1,
    /// Green (Guild/Ally).
    Ally = 2,
    /// Gray (Attackable).
    CanBeAttacked = 3,
    /// Gray (Criminal).
    Criminal = 4,
    /// Orange (Enemy guild/faction).
    Enemy = 5,
    /// Red (Murderer).
    Murderer = 6,
    /// Yellow (Invulnerable).
    Invulnerable = 7,
}

/// Mobile status flag byte carried by `0x20` (Draw Game Player), `0x77` (Mobile Moving) and
/// `0x78` (Mobile Incoming).
///
/// Bit `0x04` is **repurposed** at Stygian Abyss (`>= 7.0.0.0`): before that version it means
/// Poisoned, from `7.0.0.0` it means Flying. On a Stygian Abyss client poison MUST NOT be placed
/// in this bit (it would make a Gargoyle fly) and is projected with packet `0x17` instead
/// (RFC-0004 §1.2). Use the version-aware accessors for that bit:
/// [`poisoned`](Self::poisoned), [`flying`](Self::flying), [`with_poisoned`](Self::with_poisoned)
/// and [`with_flying`](Self::with_flying).
///
/// Bit `0x20` is unused by mobiles (it is the item "movable" flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct MobileFlags(u8);

impl MobileFlags {
    /// No flags set.
    pub const EMPTY: Self = Self(0x00);
    /// `0x01`: frozen / paralyzed (blocks client walk input).
    pub const FROZEN: Self = Self(0x01);
    /// `0x02`: female.
    pub const FEMALE: Self = Self(0x02);
    /// `0x04`: repurposed bit — Poisoned before `7.0.0.0`, Flying from `7.0.0.0`.
    pub const POISONED_OR_FLYING: Self = Self(0x04);
    /// `0x08`: yellow health bar (blessed / invulnerable).
    pub const YELLOW_BAR: Self = Self(0x08);
    /// `0x10`: ignore mobiles (walk through other mobiles).
    pub const IGNORE_MOBILES: Self = Self(0x10);
    /// `0x40`: war mode.
    pub const WAR_MODE: Self = Self(0x40);
    /// `0x80`: hidden.
    pub const HIDDEN: Self = Self(0x80);

    /// Returns the flag set with no bits set.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Wraps a raw wire flag byte.
    #[must_use]
    pub const fn from_wire(raw: u8) -> Self {
        Self(raw)
    }

    /// Returns the raw wire flag byte.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        self.0
    }

    /// Returns `true` if no flag is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if every bit of `other` is set in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns `self` with every bit of `flags` set.
    #[must_use]
    pub const fn union(self, flags: Self) -> Self {
        Self(self.0 | flags.0)
    }

    /// Returns `self` with every bit of `flags` cleared.
    #[must_use]
    pub const fn difference(self, flags: Self) -> Self {
        Self(self.0 & !flags.0)
    }

    /// Returns `true` if the frozen / paralyzed flag (`0x01`) is set.
    #[must_use]
    pub const fn frozen(self) -> bool {
        self.contains(Self::FROZEN)
    }

    /// Sets or clears the frozen / paralyzed flag (`0x01`).
    #[must_use]
    pub const fn with_frozen(self, frozen: bool) -> Self {
        if frozen {
            self.union(Self::FROZEN)
        } else {
            self.difference(Self::FROZEN)
        }
    }

    /// Returns `true` if the female flag (`0x02`) is set.
    #[must_use]
    pub const fn female(self) -> bool {
        self.contains(Self::FEMALE)
    }

    /// Sets or clears the female flag (`0x02`).
    #[must_use]
    pub const fn with_female(self, female: bool) -> Self {
        if female {
            self.union(Self::FEMALE)
        } else {
            self.difference(Self::FEMALE)
        }
    }

    /// Returns `true` if the yellow health bar flag (`0x08`) is set.
    #[must_use]
    pub const fn yellow_bar(self) -> bool {
        self.contains(Self::YELLOW_BAR)
    }

    /// Sets or clears the yellow health bar flag (`0x08`).
    #[must_use]
    pub const fn with_yellow_bar(self, yellow_bar: bool) -> Self {
        if yellow_bar {
            self.union(Self::YELLOW_BAR)
        } else {
            self.difference(Self::YELLOW_BAR)
        }
    }

    /// Returns `true` if the ignore mobiles flag (`0x10`) is set.
    #[must_use]
    pub const fn ignore_mobiles(self) -> bool {
        self.contains(Self::IGNORE_MOBILES)
    }

    /// Sets or clears the ignore mobiles flag (`0x10`).
    #[must_use]
    pub const fn with_ignore_mobiles(self, ignore_mobiles: bool) -> Self {
        if ignore_mobiles {
            self.union(Self::IGNORE_MOBILES)
        } else {
            self.difference(Self::IGNORE_MOBILES)
        }
    }

    /// Returns `true` if the war mode flag (`0x40`) is set.
    #[must_use]
    pub const fn war_mode(self) -> bool {
        self.contains(Self::WAR_MODE)
    }

    /// Sets or clears the war mode flag (`0x40`).
    #[must_use]
    pub const fn with_war_mode(self, war_mode: bool) -> Self {
        if war_mode {
            self.union(Self::WAR_MODE)
        } else {
            self.difference(Self::WAR_MODE)
        }
    }

    /// Returns `true` if the hidden flag (`0x80`) is set.
    #[must_use]
    pub const fn hidden(self) -> bool {
        self.contains(Self::HIDDEN)
    }

    /// Sets or clears the hidden flag (`0x80`).
    #[must_use]
    pub const fn with_hidden(self, hidden: bool) -> Self {
        if hidden {
            self.union(Self::HIDDEN)
        } else {
            self.difference(Self::HIDDEN)
        }
    }

    /// Returns `true` if bit `0x04` is set AND it means Poisoned for `version`
    /// (always `false` for Stygian Abyss clients `>= 7.0.0.0`, where the bit means Flying).
    #[must_use]
    pub const fn poisoned(self, version: ClientVersion) -> bool {
        !version.stygian_abyss() && self.contains(Self::POISONED_OR_FLYING)
    }

    /// Returns `true` if bit `0x04` is set AND it means Flying for `version`
    /// (always `false` before Stygian Abyss `7.0.0.0`, where the bit means Poisoned).
    #[must_use]
    pub const fn flying(self, version: ClientVersion) -> bool {
        version.stygian_abyss() && self.contains(Self::POISONED_OR_FLYING)
    }

    /// Sets or clears Poisoned in bit `0x04` for a pre-Stygian Abyss `version`.
    ///
    /// For a Stygian Abyss client (`>= 7.0.0.0`) this is a no-op: poison is never placed in the
    /// repurposed bit (it is projected with packet `0x17` instead), so the Flying state is kept.
    #[must_use]
    pub const fn with_poisoned(self, poisoned: bool, version: ClientVersion) -> Self {
        if version.stygian_abyss() {
            self
        } else if poisoned {
            self.union(Self::POISONED_OR_FLYING)
        } else {
            self.difference(Self::POISONED_OR_FLYING)
        }
    }

    /// Sets or clears Flying in bit `0x04` for a Stygian Abyss `version`.
    ///
    /// Before `7.0.0.0` this is a no-op: the bit means Poisoned there and is left untouched.
    #[must_use]
    pub const fn with_flying(self, flying: bool, version: ClientVersion) -> Self {
        if !version.stygian_abyss() {
            self
        } else if flying {
            self.union(Self::POISONED_OR_FLYING)
        } else {
            self.difference(Self::POISONED_OR_FLYING)
        }
    }
}

/// Standard Ultima Online mobile equipment layers (`0x01..=0x1D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Layer {
    /// One-handed weapon (`0x01`).
    OneHanded = 0x01,
    /// Two-handed weapon or shield (`0x02`).
    TwoHanded = 0x02,
    /// Shoes/boots (`0x03`).
    Shoes = 0x03,
    /// Pants (`0x04`).
    Pants = 0x04,
    /// Shirt (`0x05`).
    Shirt = 0x05,
    /// Helm/hat (`0x06`).
    Helm = 0x06,
    /// Gloves (`0x07`).
    Gloves = 0x07,
    /// Ring (`0x08`).
    Ring = 0x08,
    /// Talisman (`0x09`).
    Talisman = 0x09,
    /// Neck (`0x0A`).
    Neck = 0x0A,
    /// Hair (`0x0B`).
    Hair = 0x0B,
    /// Waist (`0x0C`).
    Waist = 0x0C,
    /// Inner torso / chest armor (`0x0D`).
    InnerTorso = 0x0D,
    /// Bracelet (`0x0E`).
    Bracelet = 0x0E,
    /// Facial hair (`0x10`).
    FacialHair = 0x10,
    /// Middle torso (`0x11`).
    MiddleTorso = 0x11,
    /// Earrings (`0x12`).
    Earrings = 0x12,
    /// Arms (`0x13`).
    Arms = 0x13,
    /// Cloak (`0x14`).
    Cloak = 0x14,
    /// Backpack container (`0x15`).
    Backpack = 0x15,
    /// Outer torso / robe (`0x16`).
    OuterTorso = 0x16,
    /// Outer legs (`0x17`).
    OuterLegs = 0x17,
    /// Mount (`0x19`).
    Mount = 0x19,
    /// A vendor's container of the wares it sells (`0x1A`, ClassicUO `ShopBuyRestock`).
    ShopBuy = 0x1A,
    /// A vendor's container of wares players sold it (`0x1B`, ClassicUO `ShopBuy`).
    ShopResale = 0x1B,
    /// A vendor's container of what it buys (`0x1C`).
    ShopSell = 0x1C,
    /// Bank box container (`0x1D`).
    Bank = 0x1D,
}

impl Layer {
    /// Every layer, in wire order.
    pub const ALL: [Self; 27] = [
        Self::OneHanded,
        Self::TwoHanded,
        Self::Shoes,
        Self::Pants,
        Self::Shirt,
        Self::Helm,
        Self::Gloves,
        Self::Ring,
        Self::Talisman,
        Self::Neck,
        Self::Hair,
        Self::Waist,
        Self::InnerTorso,
        Self::Bracelet,
        Self::FacialHair,
        Self::MiddleTorso,
        Self::Earrings,
        Self::Arms,
        Self::Cloak,
        Self::Backpack,
        Self::OuterTorso,
        Self::OuterLegs,
        Self::Mount,
        Self::ShopBuy,
        Self::ShopResale,
        Self::ShopSell,
        Self::Bank,
    ];

    /// The layer byte on the wire.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        self as u8
    }

    /// The layer for a wire byte, or `None` for a byte this enum does not name.
    #[must_use]
    pub fn from_wire(raw: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|layer| layer.to_wire() == raw)
    }
}

/// Number of legacy skills exposed over the classic `0x3A` wire packet: `0` (Alchemy) to `57`
/// (Throwing), the skill list of clients from Stygian Abyss on. Internal skill storage is a
/// sparse `u16` map governed by `data/skills.toml` (RFC-0046).
pub const SKILL_COUNT: usize = 58;

/// Highest base value a skill reaches without a power scroll, in tenths (`100.0`).
pub const SKILL_CAP: u16 = 1000;

/// Provisional mastery floor (in tenths, `70.0`) above which unused skills gently decay (RFC-0046).
pub const SKILL_DECAY_FLOOR: u16 = 700;

/// Minimum allowed mobile body scale percentage (RFC-0041 §1).
pub const BODY_SCALE_MIN: u16 = 50;
/// Default (vanilla) mobile body scale percentage (RFC-0041 §1).
pub const BODY_SCALE_DEFAULT: u16 = 100;
/// Maximum allowed mobile body scale percentage (RFC-0041 §1).
pub const BODY_SCALE_MAX: u16 = 250;
/// Mobiles strictly above this scale percentage are giants (reach 2, blocked by narrow passages).
pub const BODY_SCALE_GIANT_THRESHOLD: u16 = 135;
/// Mobiles strictly below this scale percentage are tiny (reduced effective weight and noise).
pub const BODY_SCALE_TINY_THRESHOLD: u16 = 75;

/// The skills' names by zero-based id, as the client's skill window shows them.
pub const SKILL_NAMES: [&str; SKILL_COUNT] = [
    "Alchemy",
    "Anatomy",
    "Animal Lore",
    "Item Identification",
    "Arms Lore",
    "Parrying",
    "Begging",
    "Blacksmithy",
    "Bowcraft/Fletching",
    "Peacemaking",
    "Camping",
    "Carpentry",
    "Cartography",
    "Cooking",
    "Detecting Hidden",
    "Discordance",
    "Evaluating Intelligence",
    "Healing",
    "Fishing",
    "Forensic Evaluation",
    "Herding",
    "Hiding",
    "Provocation",
    "Inscription",
    "Lockpicking",
    "Magery",
    "Resisting Spells",
    "Tactics",
    "Snooping",
    "Musicianship",
    "Poisoning",
    "Archery",
    "Spirit Speak",
    "Stealing",
    "Tailoring",
    "Animal Taming",
    "Taste Identification",
    "Tinkering",
    "Tracking",
    "Veterinary",
    "Swordsmanship",
    "Mace Fighting",
    "Fencing",
    "Wrestling",
    "Lumberjacking",
    "Mining",
    "Meditation",
    "Stealth",
    "Remove Trap",
    "Necromancy",
    "Focus",
    "Chivalry",
    "Bushido",
    "Ninjitsu",
    "Spellweaving",
    "Mysticism",
    "Imbuing",
    "Throwing",
];

/// The zero-based id of the skill called `name`, ignoring case and taking `_` for a space
/// (`"wrestling"`, `"Animal_Lore"`, `"resisting spells"`); `"bowcraft"` and `"fletching"`
/// both name Bowcraft/Fletching.
#[must_use]
pub fn skill_id(name: &str) -> Option<u8> {
    let wanted = name.trim().replace('_', " ");
    SKILL_NAMES
        .iter()
        .position(|skill| {
            skill.eq_ignore_ascii_case(&wanted)
                || skill
                    .split('/')
                    .any(|part| part.eq_ignore_ascii_case(&wanted))
        })
        .and_then(|id| u8::try_from(id).ok())
}

/// Legacy RFC-0015 sum cap of a character's base skills, in tenths (`700.0`).
/// Abolished for new gains by RFC-0046; retained for legacy compatibility and tests.
pub const SKILL_TOTAL_CAP: u32 = 7000;

/// Which way a skill may move, as the client's skill window sets it (the arrow beside each
/// skill).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum SkillLock {
    /// The skill may rise (`0x00`).
    #[default]
    Up = 0x00,
    /// The skill may fall, to make room for others under the total cap (`0x01`).
    Down = 0x01,
    /// The skill stays where it is (`0x02`).
    Locked = 0x02,
}

impl SkillLock {
    /// Every lock, in wire order.
    pub const ALL: [Self; 3] = [Self::Up, Self::Down, Self::Locked];

    /// The lock byte on the wire.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        self as u8
    }

    /// The lock for a wire byte, or `None` for a byte no client sends.
    #[must_use]
    pub fn from_wire(raw: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|lock| lock.to_wire() == raw)
    }
}

/// Highest sum of a character's three stats (`225`, the classic cap). A stat stops rising once
/// the sum reaches it, unless another stat set to fall makes room (RFC-0015 phase 2).
pub const STAT_CAP: u16 = 225;

/// Highest value one stat reaches by use (`100`, before Lord Blackthorn's Revenge).
pub const STAT_MAX: u16 = 100;

/// A stat never falls to or below this value to make room for another.
pub const STAT_FLOOR: u16 = 10;

/// One of a character's three stats, numbered as the client's status gump numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Stat {
    /// Strength (`0x00`).
    Str = 0x00,
    /// Dexterity (`0x01`).
    Dex = 0x01,
    /// Intelligence (`0x02`).
    Int = 0x02,
}

impl Stat {
    /// Every stat, in wire order.
    pub const ALL: [Self; 3] = [Self::Str, Self::Dex, Self::Int];

    /// The stat byte on the wire.
    #[must_use]
    pub const fn to_wire(self) -> u8 {
        self as u8
    }

    /// The stat for a wire byte, or `None` for a byte that names none.
    #[must_use]
    pub fn from_wire(raw: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|stat| stat.to_wire() == raw)
    }
}

/// Strongly-typed UO movement sequence byte enforcing UO's infamous `255 -> 1` wrap quirk.
///
/// UO clients begin at sequence `0` on login/resync, then cycle `1..=255`, skipping `0`
/// on every subsequent wrap so `0` unambiguously means "resynced / first step".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MoveSequence(u8);

impl MoveSequence {
    /// Initial expected sequence upon entering the world or after a `0x21` Movement Reject.
    pub const INITIAL: Self = Self(0);

    /// Creates a sequence tracker at a specific wire byte.
    #[must_use]
    pub const fn new(seq: u8) -> Self {
        Self(seq)
    }

    /// Returns the raw wire sequence byte.
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Advances the sequence using UO's wrap rule (`255 -> 1`, never `0`).
    #[must_use]
    pub const fn next(self) -> Self {
        if self.0 == u8::MAX {
            Self(1)
        } else {
            Self(self.0 + 1)
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_way_touches_both_corners_of_a_diagonal() {
        let at = |x, y| Point3D::new(x, y, 0);
        assert_eq!(at(5, 5).line_to(at(7, 5)), [(5, 5), (6, 5), (7, 5)]);
        assert_eq!(at(5, 5).line_to(at(5, 5)), [(5, 5)]);
        assert_eq!(at(5, 5).way_to(at(5, 3)), [(5, 4), (5, 3)]);
        assert_eq!(at(5, 5).way_to(at(4, 6)), [(5, 6), (4, 5), (4, 6)]);
        assert_eq!(at(0, 0).way_to(at(0, 0)), []);
        let there = at(3, 9).line_to(at(6, 7));
        assert_eq!((there[0], there[there.len() - 1]), ((3, 9), (6, 7)));
        assert_eq!(there.len(), 4, "one tile a step");
    }

    #[test]
    fn skills_are_found_by_name() {
        assert_eq!(skill_id("Alchemy"), Some(0));
        assert_eq!(skill_id("wrestling"), Some(43));
        assert_eq!(skill_id("TACTICS"), Some(27));
        assert_eq!(skill_id("resisting_spells"), Some(26));
        assert_eq!(skill_id("Animal Lore"), Some(2));
        assert_eq!(skill_id("fletching"), Some(8));
        assert_eq!(skill_id("meditation"), Some(46));
        assert_eq!(skill_id("Throwing"), Some(57));
        assert_eq!(skill_id("juggling"), None);
    }

    #[test]
    fn serial_ranges_match_uo_spec() {
        assert!(!Serial::ZERO.is_valid());
        assert!(Serial::new(0x0000_0001).is_mobile());
        assert!(Serial::new(0x3FFF_FFFF).is_mobile());
        assert!(!Serial::new(0x4000_0000).is_mobile());
        assert!(Serial::new(0x4000_0000).is_item());
        assert!(Serial::new(0x7FFF_FFFF).is_item());
        assert!(!Serial::new(0x8000_0000).is_valid());
        assert!(Serial::new(0x8000_0000).is_social());
        assert!(Serial::new(0xFFFF_FFFE).is_social());
        assert!(Serial::new(0x8000_0000).is_world_entity());
        assert!(!Serial::MINUS_ONE.is_social());
        assert!(!Serial::MINUS_ONE.is_valid());
        assert!(!Serial::MINUS_ONE.is_world_entity());
    }

    #[test]
    fn layer_wire_roundtrip() {
        for layer in Layer::ALL {
            assert_eq!(Layer::from_wire(layer.to_wire()), Some(layer));
        }
        assert_eq!(Layer::from_wire(0x0F), None);
        assert_eq!(Layer::from_wire(0x00), None);
    }

    #[test]
    fn skill_lock_wire_roundtrip() {
        for lock in SkillLock::ALL {
            assert_eq!(SkillLock::from_wire(lock.to_wire()), Some(lock));
        }
        assert_eq!(SkillLock::from_wire(0x03), None);
        assert_eq!(SkillLock::default(), SkillLock::Up);
    }

    #[test]
    fn direction_wire_roundtrip_preserves_running_flag() {
        for raw in 0u8..=7 {
            let (dir, running) = Direction::from_wire(raw);
            assert!(!running);
            assert_eq!(dir.to_wire(false), raw);

            let (dir_run, running_flag) = Direction::from_wire(raw | Direction::RUNNING_FLAG);
            assert!(running_flag);
            assert_eq!(dir_run, dir);
            assert_eq!(dir_run.to_wire(true), raw | Direction::RUNNING_FLAG);
        }
    }

    #[test]
    fn move_sequence_wraps_from_255_to_1_skipping_zero() {
        let mut seq = MoveSequence::INITIAL;
        assert_eq!(seq.raw(), 0);
        seq = seq.next();
        assert_eq!(seq.raw(), 1);

        let at_max = MoveSequence::new(255);
        assert_eq!(at_max.next().raw(), 1);
    }

    #[test]
    fn client_version_parsing_and_feature_gates() {
        let v: ClientVersion = "7.0.103.2".parse().expect("valid version");
        assert!(v.extended_supported_features());
        assert!(v.new_character_list());
        assert!(v.container_grid_lines());

        let legacy: ClientVersion = "5.0.0a".parse().expect("legacy version");
        assert_eq!(legacy, ClientVersion::new(5, 0, 0, 0));
        assert!(!legacy.extended_supported_features());
        assert!(!legacy.new_character_list());
    }

    #[test]
    fn client_version_capability_helpers_hit_their_milestones() {
        assert!(!ClientVersion::CV_60142.stygian_abyss());
        assert!(ClientVersion::CV_7000.stygian_abyss());

        assert!(!ClientVersion::new(7, 0, 8, 255).high_seas());
        assert!(ClientVersion::CV_7090.high_seas());
        assert!(ClientVersion::CV_7090.stygian_abyss());

        assert!(!ClientVersion::new(7, 0, 29, 255).extended_status());
        assert!(ClientVersion::CV_70300.extended_status());
        assert!(!ClientVersion::CV_70180.extended_status());

        assert!(!ClientVersion::new(7, 0, 33, 0).new_mobile_incoming());
        assert!(ClientVersion::CV_70331.new_mobile_incoming());
        assert!(!ClientVersion::CV_70300.new_mobile_incoming());

        assert!(!ClientVersion::new(4, 0, 11, 4).new_spellbook());
        assert!(ClientVersion::CV_500A.new_spellbook());

        assert!(ClientVersion::DEFAULT_CLASSIC_UO.new_mobile_incoming());
        assert!(ClientVersion::DEFAULT_CLASSIC_UO.extended_status());
        assert!(ClientVersion::DEFAULT_CLASSIC_UO.high_seas());
    }

    #[test]
    fn mobile_flags_wire_roundtrip_and_simple_readers() {
        for raw in 0u8..=255 {
            let flags = MobileFlags::from_wire(raw);
            assert_eq!(flags.to_wire(), raw);
            assert_eq!(flags.frozen(), raw & 0x01 != 0);
            assert_eq!(flags.female(), raw & 0x02 != 0);
            assert_eq!(flags.yellow_bar(), raw & 0x08 != 0);
            assert_eq!(flags.ignore_mobiles(), raw & 0x10 != 0);
            assert_eq!(flags.war_mode(), raw & 0x40 != 0);
            assert_eq!(flags.hidden(), raw & 0x80 != 0);
            assert_eq!(flags.is_empty(), raw == 0);
        }

        let mut flags = MobileFlags::empty();
        assert!(flags.is_empty());
        flags = flags
            .with_frozen(true)
            .with_female(true)
            .with_yellow_bar(true)
            .with_ignore_mobiles(true)
            .with_war_mode(true)
            .with_hidden(true);
        assert_eq!(flags.to_wire(), 0x01 | 0x02 | 0x08 | 0x10 | 0x40 | 0x80);
        assert!(flags.contains(MobileFlags::WAR_MODE));
        assert!(!flags.contains(MobileFlags::POISONED_OR_FLYING));

        let cleared = flags
            .with_frozen(false)
            .with_female(false)
            .with_yellow_bar(false)
            .with_ignore_mobiles(false)
            .with_war_mode(false)
            .with_hidden(false);
        assert!(cleared.is_empty());
    }

    #[test]
    fn mobile_flags_bit_0x04_is_poison_before_sa_and_flying_from_sa() {
        let pre_sa = ClientVersion::CV_60142;
        let sa = ClientVersion::CV_7000;

        let poison = MobileFlags::empty().with_poisoned(true, pre_sa);
        assert_eq!(poison.to_wire(), 0x04);
        assert!(poison.poisoned(pre_sa));
        assert!(!poison.flying(pre_sa));
        // The same byte read by a Stygian Abyss client means Flying.
        assert!(poison.flying(sa));
        assert!(!poison.poisoned(sa));

        let flying = MobileFlags::empty().with_flying(true, sa);
        assert_eq!(flying.to_wire(), 0x04);
        assert!(flying.flying(sa));
        assert!(!flying.poisoned(sa));

        // Poison must NOT be placed in the repurposed bit for Stygian Abyss clients.
        assert_eq!(MobileFlags::empty().with_poisoned(true, sa).to_wire(), 0x00);
        // Flying does not exist before Stygian Abyss: the bit would read as Poisoned.
        assert_eq!(
            MobileFlags::empty().with_flying(true, pre_sa).to_wire(),
            0x00
        );

        // Version-aware setters never disturb the other meaning of the bit.
        assert_eq!(flying.with_poisoned(true, sa).to_wire(), 0x04);
        assert_eq!(flying.with_poisoned(false, sa).to_wire(), 0x04);
        assert_eq!(poison.with_flying(true, pre_sa).to_wire(), 0x04);
        assert_eq!(poison.with_flying(false, pre_sa).to_wire(), 0x04);
        assert_eq!(poison.with_poisoned(false, pre_sa).to_wire(), 0x00);
        assert_eq!(flying.with_flying(false, sa).to_wire(), 0x00);
        // Clearing is only meaningful for the matching era.
        assert_eq!(flying.with_poisoned(false, sa).to_wire(), 0x04);
        assert_eq!(poison.with_flying(false, pre_sa).to_wire(), 0x04);
    }
}
