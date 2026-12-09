//! Zero-dependency Ultima Online domain primitives and single-owner packet length table.

pub mod packet_table;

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

    /// Returns `true` if this serial refers to a mobile or item.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.is_mobile() || self.is_item()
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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
    /// Bank box container (`0x1D`).
    Bank = 0x1D,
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
    fn serial_ranges_match_uo_spec() {
        assert!(!Serial::ZERO.is_valid());
        assert!(Serial::new(0x0000_0001).is_mobile());
        assert!(Serial::new(0x3FFF_FFFF).is_mobile());
        assert!(!Serial::new(0x4000_0000).is_mobile());
        assert!(Serial::new(0x4000_0000).is_item());
        assert!(Serial::new(0x7FFF_FFFF).is_item());
        assert!(!Serial::MINUS_ONE.is_valid());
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
}
