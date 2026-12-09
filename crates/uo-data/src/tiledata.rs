//! `tiledata.mul` reader: flags, heights and names of every land and static tile.
//!
//! Two layouts exist. Clients before 7.0.9.0 store 32-bit tile flags, later clients 64-bit
//! flags; the layout is detected from the file length (the two layouts never produce the same
//! length except for one ambiguous size, which is rejected).

use std::ops::{BitAnd, BitOr, Not};

use crate::bytes::Reader;
use crate::error::DataError;

/// Number of land tiles every `tiledata.mul` defines.
pub const LAND_TILE_COUNT: usize = 0x4000;
/// Tile records stored in each group; every group starts with a 4-byte header.
pub const TILES_PER_GROUP: usize = 32;
/// Bytes reserved for each tile name.
pub const TILE_NAME_BYTES: usize = 20;

const LAND_GROUPS: usize = LAND_TILE_COUNT / TILES_PER_GROUP;
const GROUP_HEADER_BYTES: usize = 4;
/// Land record before 7.0.9.0: 32-bit flags, texture id, name.
const LEGACY_LAND_RECORD: usize = 4 + 2 + TILE_NAME_BYTES;
/// Land record since 7.0.9.0: 64-bit flags, texture id, name.
const MODERN_LAND_RECORD: usize = 8 + 2 + TILE_NAME_BYTES;
/// Static record before 7.0.9.0: 32-bit flags followed by 13 attribute bytes and the name.
const LEGACY_STATIC_RECORD: usize = 4 + 13 + TILE_NAME_BYTES;
/// Static record since 7.0.9.0: 64-bit flags followed by 13 attribute bytes and the name.
const MODERN_STATIC_RECORD: usize = 8 + 13 + TILE_NAME_BYTES;
/// The only file length that fits both layouts (146 legacy or 82 modern static groups).
const AMBIGUOUS_LENGTHS: usize = 428_032 + 146 * 1_188;

/// Which `tiledata.mul` layout was detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TileDataLayout {
    /// Clients before 7.0.9.0: tile flags occupy 32 bits.
    Legacy32,
    /// Clients since 7.0.9.0: tile flags occupy 64 bits.
    Modern64,
}

impl TileDataLayout {
    /// Width of a tile-flags field in bytes.
    #[must_use]
    pub const fn flag_bytes(self) -> usize {
        match self {
            Self::Legacy32 => 4,
            Self::Modern64 => 8,
        }
    }
}

/// Tile flags exactly as stored in `tiledata.mul` (bit positions follow the client's
/// `TileFlag` table, verified against the 7.0.116.0 data).
///
/// Bitwise operators are implemented so flag sets can be combined and tested with `&`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TileFlags(u64);

impl TileFlags {
    /// No flags set.
    pub const NONE: Self = Self(0);
    /// Draws behind everything else.
    pub const BACKGROUND: Self = Self(1 << 0);
    /// A weapon.
    pub const WEAPON: Self = Self(1 << 1);
    /// Fully transparent art.
    pub const TRANSPARENT: Self = Self(1 << 2);
    /// Semi-transparent art.
    pub const TRANSLUCENT: Self = Self(1 << 3);
    /// Part of a building wall.
    pub const WALL: Self = Self(1 << 4);
    /// Hurts mobiles that walk into it (fire, thorns, ...).
    pub const DAMAGING: Self = Self(1 << 5);
    /// Cannot be walked through; blocks movement.
    pub const IMPASSABLE: Self = Self(1 << 6);
    /// Water or another liquid; cannot be walked on.
    pub const WET: Self = Self(1 << 7);
    /// Can be walked on.
    pub const SURFACE: Self = Self(1 << 9);
    /// Walkable at half its height (stairs, raised floors).
    pub const BRIDGE: Self = Self(1 << 10);
    /// Generic, stackable item.
    pub const STACKABLE: Self = Self(1 << 11);
    /// See-through wall piece (window, arch, arrow loop).
    pub const WINDOW: Self = Self(1 << 12);
    /// Projectiles and line of sight cannot pass.
    pub const NO_SHOOT: Self = Self(1 << 13);
    /// Container.
    pub const CONTAINER: Self = Self(1 << 21);
    /// Can be equipped.
    pub const WEARABLE: Self = Self(1 << 22);
    /// Emits light.
    pub const LIGHT_SOURCE: Self = Self(1 << 23);
    /// Animated art.
    pub const ANIMATED: Self = Self(1 << 24);
    /// Cannot be placed diagonally adjacent to another such tile.
    pub const NO_DIAGONAL: Self = Self(1 << 25);
    /// Piece of armor.
    pub const ARMOR: Self = Self(1 << 27);
    /// Building roof.
    pub const ROOF: Self = Self(1 << 28);
    /// A door.
    pub const DOOR: Self = Self(1 << 29);
    /// Staircase facing "back".
    pub const STAIR_BACK: Self = Self(1 << 30);
    /// Staircase facing "right".
    pub const STAIR_RIGHT: Self = Self(1 << 31);

    /// Wraps a raw flag bit set.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// Raw flag bit set.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Returns `true` when no bit is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every bit of `flag` is set.
    #[must_use]
    pub const fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }

    /// Returns `true` when any bit of `flag` is set.
    #[must_use]
    pub const fn intersects(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }

    /// Whether the tile blocks movement.
    #[must_use]
    pub const fn impassable(self) -> bool {
        self.contains(Self::IMPASSABLE)
    }

    /// Whether the tile is a wall piece.
    #[must_use]
    pub const fn wall(self) -> bool {
        self.contains(Self::WALL)
    }

    /// Whether the tile is water or another liquid.
    #[must_use]
    pub const fn wet(self) -> bool {
        self.contains(Self::WET)
    }

    /// Whether the tile can be walked on at full height.
    #[must_use]
    pub const fn surface(self) -> bool {
        self.contains(Self::SURFACE)
    }

    /// Whether the tile can be walked on at half its height.
    #[must_use]
    pub const fn bridge(self) -> bool {
        self.contains(Self::BRIDGE)
    }

    /// Whether the item is generic and therefore stacks.
    #[must_use]
    pub const fn stackable(self) -> bool {
        self.contains(Self::STACKABLE)
    }

    /// Whether the tile is a see-through wall piece.
    #[must_use]
    pub const fn window(self) -> bool {
        self.contains(Self::WINDOW)
    }

    /// Whether line of sight and projectiles cannot pass.
    #[must_use]
    pub const fn no_shoot(self) -> bool {
        self.contains(Self::NO_SHOOT)
    }

    /// Whether the tile hurts mobiles that touch it.
    #[must_use]
    pub const fn damaging(self) -> bool {
        self.contains(Self::DAMAGING)
    }

    /// Whether the tile is a roof piece.
    #[must_use]
    pub const fn roof(self) -> bool {
        self.contains(Self::ROOF)
    }

    /// Whether the tile is a door.
    #[must_use]
    pub const fn door(self) -> bool {
        self.contains(Self::DOOR)
    }

    /// Whether this is a "back" facing staircase piece.
    #[must_use]
    pub const fn stair_back(self) -> bool {
        self.contains(Self::STAIR_BACK)
    }

    /// Whether this is a "right" facing staircase piece.
    #[must_use]
    pub const fn stair_right(self) -> bool {
        self.contains(Self::STAIR_RIGHT)
    }

    /// Whether a static with these flags blocks line of sight when the sight line passes
    /// through its height (the UOnyx rule): `NoShoot`, a door that is also a wall, or any
    /// impassable, surface or bridge (roof / stair) tile.
    #[must_use]
    pub const fn blocks_sight(self) -> bool {
        self.contains(Self::NO_SHOOT)
            || (self.contains(Self::WALL) && self.contains(Self::DOOR))
            || self.intersects(Self(Self::IMPASSABLE.0 | Self::SURFACE.0 | Self::BRIDGE.0))
    }
}

impl BitOr for TileFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitAnd for TileFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl Not for TileFlags {
    type Output = Self;

    fn not(self) -> Self {
        Self(!self.0)
    }
}

/// Flags and artwork of one land tile kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandTileInfo {
    /// Tile flags.
    pub flags: TileFlags,
    /// Identifier of the tile's texture art.
    pub texture_id: u16,
    /// Tile name (up to 20 ASCII bytes, NUL terminated).
    pub name: Box<str>,
}

/// Flags, dimensions and artwork of one static tile kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticTileInfo {
    /// Tile flags.
    pub flags: TileFlags,
    /// Weight shown in the client's tile data tool (`0xFF` when unset).
    pub weight: u8,
    /// Quality byte; for wearables it holds the layer the item equips to.
    pub quality: u8,
    /// Identifier of the body animation used when the item is equipped.
    pub animation_id: u16,
    /// Quantity byte of the tile record.
    pub quantity: u8,
    /// Value byte of the tile record.
    pub value: u8,
    /// Height of the tile in Z units.
    pub height: u8,
    /// Tile name (up to 20 ASCII bytes, NUL terminated).
    pub name: Box<str>,
}

/// Everything `tiledata.mul` defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileData {
    layout: TileDataLayout,
    land: Vec<LandTileInfo>,
    statics: Vec<StaticTileInfo>,
}

impl TileData {
    /// Parses a complete `tiledata.mul` image, auto-detecting the 32-bit or 64-bit layout.
    pub fn parse(bytes: &[u8]) -> Result<Self, DataError> {
        let layout = detect_layout(bytes.len())?;
        let land_bytes = LAND_GROUPS * (GROUP_HEADER_BYTES + TILES_PER_GROUP * land_record(layout));
        let static_group = GROUP_HEADER_BYTES + TILES_PER_GROUP * static_record(layout);
        let static_groups = (bytes.len() - land_bytes) / static_group;

        let mut reader = Reader::new("tiledata.mul", bytes);
        let mut land = Vec::with_capacity(LAND_TILE_COUNT);
        for _ in 0..LAND_GROUPS {
            reader.skip(GROUP_HEADER_BYTES)?;
            for _ in 0..TILES_PER_GROUP {
                let flags = read_flags(&mut reader, layout)?;
                let texture_id = reader.u16()?;
                let name = read_name(&mut reader)?;
                land.push(LandTileInfo {
                    flags,
                    texture_id,
                    name,
                });
            }
        }

        let mut statics = Vec::with_capacity(static_groups * TILES_PER_GROUP);
        for _ in 0..static_groups {
            reader.skip(GROUP_HEADER_BYTES)?;
            for _ in 0..TILES_PER_GROUP {
                let flags = read_flags(&mut reader, layout)?;
                let weight = reader.u8()?;
                let quality = reader.u8()?;
                let animation_id = reader.u16()?;
                reader.skip(1)?;
                let quantity = reader.u8()?;
                reader.skip(5)?;
                let value = reader.u8()?;
                let height = reader.u8()?;
                let name = read_name(&mut reader)?;
                statics.push(StaticTileInfo {
                    flags,
                    weight,
                    quality,
                    animation_id,
                    quantity,
                    value,
                    height,
                    name,
                });
            }
        }
        debug_assert_eq!(
            reader.remaining(),
            0,
            "layout detection consumes whole records"
        );

        Ok(Self {
            layout,
            land,
            statics,
        })
    }

    /// Layout that was detected.
    #[must_use]
    pub fn layout(&self) -> TileDataLayout {
        self.layout
    }

    /// Number of land tile kinds (always [`LAND_TILE_COUNT`]).
    #[must_use]
    pub fn land_count(&self) -> usize {
        self.land.len()
    }

    /// Number of static tile kinds the file defines.
    #[must_use]
    pub fn static_count(&self) -> usize {
        self.statics.len()
    }

    /// Flags and texture of land tile kind `id`, or `None` when the id is out of range.
    #[must_use]
    pub fn land(&self, id: u16) -> Option<&LandTileInfo> {
        self.land.get(usize::from(id))
    }

    /// Flags and height of static tile kind `id`, or `None` when the file does not define it.
    #[must_use]
    pub fn static_tile(&self, id: u16) -> Option<&StaticTileInfo> {
        self.statics.get(usize::from(id))
    }
}

const fn land_record(layout: TileDataLayout) -> usize {
    match layout {
        TileDataLayout::Legacy32 => LEGACY_LAND_RECORD,
        TileDataLayout::Modern64 => MODERN_LAND_RECORD,
    }
}

const fn static_record(layout: TileDataLayout) -> usize {
    match layout {
        TileDataLayout::Legacy32 => LEGACY_STATIC_RECORD,
        TileDataLayout::Modern64 => MODERN_STATIC_RECORD,
    }
}

fn detect_layout(len: usize) -> Result<TileDataLayout, DataError> {
    let legacy_land = LAND_GROUPS * (GROUP_HEADER_BYTES + TILES_PER_GROUP * LEGACY_LAND_RECORD);
    let modern_land = LAND_GROUPS * (GROUP_HEADER_BYTES + TILES_PER_GROUP * MODERN_LAND_RECORD);
    let legacy_group = GROUP_HEADER_BYTES + TILES_PER_GROUP * LEGACY_STATIC_RECORD;
    let modern_group = GROUP_HEADER_BYTES + TILES_PER_GROUP * MODERN_STATIC_RECORD;

    let legacy =
        len >= legacy_land + legacy_group && (len - legacy_land).is_multiple_of(legacy_group);
    let modern =
        len >= modern_land + modern_group && (len - modern_land).is_multiple_of(modern_group);

    match (legacy, modern) {
        (true, false) => Ok(TileDataLayout::Legacy32),
        (false, true) => Ok(TileDataLayout::Modern64),
        _ => Err(DataError::Malformed {
            what: format!(
                "tiledata.mul is {len} bytes long, which does not identify one tile flag layout \
                 (the only ambiguous length is {AMBIGUOUS_LENGTHS} bytes)"
            ),
        }),
    }
}

fn read_flags(reader: &mut Reader<'_>, layout: TileDataLayout) -> Result<TileFlags, DataError> {
    let bits = match layout {
        TileDataLayout::Legacy32 => u64::from(reader.u32()?),
        TileDataLayout::Modern64 => reader.u64()?,
    };
    Ok(TileFlags::from_bits(bits))
}

fn read_name(reader: &mut Reader<'_>) -> Result<Box<str>, DataError> {
    let raw = reader.array::<TILE_NAME_BYTES>()?;
    let end = raw.iter().position(|&byte| byte == 0).unwrap_or(raw.len());
    Ok(String::from_utf8_lossy(&raw[..end])
        .into_owned()
        .into_boxed_str())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testdata::{StaticDef, TileDataLayout as ImageLayout, tiledata_image};

    const ID: u16 = 0x1234;

    fn parse(modern: bool) -> (TileData, u64) {
        let modern_bits = if modern { 1 << 36 } else { 0 };
        let image = tiledata_image(
            if modern {
                ImageLayout::Modern
            } else {
                ImageLayout::Legacy
            },
            |id| {
                (
                    if id == ID {
                        TileFlags::IMPASSABLE.bits() | modern_bits
                    } else {
                        0
                    },
                    if id == ID { 0x55 } else { 0 },
                    if id == ID { "test land" } else { "" },
                )
            },
            &[
                StaticDef {
                    id: 5,
                    flags: TileFlags::SURFACE.bits() | modern_bits,
                    weight: 3,
                    quality: 4,
                    animation_id: 0x77,
                    quantity: 6,
                    value: 8,
                    height: 7,
                    name: "test floor",
                },
                StaticDef::empty(6),
            ],
            64,
        );
        let data = TileData::parse(&image).expect("synthetic tiledata parses");
        (data, modern_bits)
    }

    #[test]
    fn detects_64_bit_flags_from_file_length() {
        let (data, modern_bits) = parse(true);
        assert_eq!(data.layout(), TileDataLayout::Modern64);
        assert_eq!(data.layout().flag_bytes(), 8);
        assert_eq!(data.land_count(), LAND_TILE_COUNT);
        assert_eq!(data.static_count(), 64);

        let land = data.land(ID).expect("land tile present");
        assert_eq!(
            land.flags.bits(),
            TileFlags::IMPASSABLE.bits() | modern_bits
        );
        assert!(land.flags.impassable());
        assert!(land.flags.bits() > u32::MAX as u64, "bit above 32 survives");
        assert_eq!(land.texture_id, 0x55);
        assert_eq!(&*land.name, "test land");

        let item = data.static_tile(5).expect("static tile present");
        assert_eq!(item.height, 7);
        assert_eq!(item.animation_id, 0x77);
        assert_eq!(item.weight, 3);
        assert_eq!(item.quality, 4);
        assert_eq!(item.quantity, 6);
        assert_eq!(item.value, 8);
        assert_eq!(&*item.name, "test floor");
        assert!(item.flags.surface());
        assert_eq!(item.flags.bits(), TileFlags::SURFACE.bits() | modern_bits);
        assert_eq!(data.static_tile(64), None, "only 64 static kinds exist");
    }

    #[test]
    fn detects_32_bit_flags_from_file_length() {
        let (data, _) = parse(false);
        assert_eq!(data.layout(), TileDataLayout::Legacy32);
        assert_eq!(data.layout().flag_bytes(), 4);
        assert_eq!(
            data.land(ID).expect("land tile present").flags.bits(),
            TileFlags::IMPASSABLE.bits()
        );
        let item = data.static_tile(5).expect("static tile present");
        assert_eq!(item.height, 7);
        assert_eq!(item.animation_id, 0x77);
        assert_eq!(&*item.name, "test floor");
    }

    #[test]
    fn rejects_truncated_trailing_and_ambiguous_lengths() {
        let good = tiledata_image(ImageLayout::Modern, |_| (0, 0, ""), &[], 32);
        assert!(TileData::parse(&good).is_ok());

        let mut trailing = good.clone();
        trailing.push(0);
        assert!(matches!(
            TileData::parse(&trailing),
            Err(DataError::Malformed { .. })
        ));

        assert!(TileData::parse(&good[..good.len() - 1]).is_err());
        assert!(TileData::parse(&[]).is_err());
        assert!(TileData::parse(&good[..40]).is_err());

        let ambiguous = vec![0u8; AMBIGUOUS_LENGTHS];
        assert!(TileData::parse(&ambiguous).is_err());
    }

    #[test]
    fn flag_predicates_match_client_bit_positions() {
        // Water land tiles (e.g. id 0x00A8) carry `Impassable | Wet`.
        assert!(TileFlags::from_bits(0x00C0).wet());
        assert!(TileFlags::from_bits(0x00C0).impassable());
        assert!(TileFlags::from_bits(0x6050).wall());
        assert!(TileFlags::from_bits(0x6050).no_shoot());
        assert!(TileFlags::from_bits(0x7050).window(), "window in a wall");
        assert!(TileFlags::from_bits(0x0801).stackable(), "gold coin");
        assert!(TileFlags::from_bits(0x2000_6050).door(), "wooden door");
        assert!(
            TileFlags::from_bits(0x4000_2600).stair_back(),
            "marble stairs"
        );
        assert!(TileFlags::from_bits(0x8000_2600).stair_right());
        assert!(TileFlags::from_bits(1 << 28).roof());
        assert!(TileFlags::from_bits(0x20).damaging());
        assert!(
            !TileFlags::from_bits(0x1000).stackable(),
            "0x1000 is window"
        );
        assert_eq!(
            (TileFlags::IMPASSABLE | TileFlags::WET) & TileFlags::WET,
            TileFlags::WET
        );
        assert_eq!(!TileFlags::NONE, TileFlags::from_bits(u64::MAX));
    }

    #[test]
    fn sight_rule_follows_uonyx() {
        assert!(TileFlags::NO_SHOOT.blocks_sight());
        assert!(!TileFlags::WALL.blocks_sight());
        assert!((TileFlags::WALL | TileFlags::DOOR).blocks_sight());
        assert!(TileFlags::IMPASSABLE.blocks_sight());
        assert!(TileFlags::SURFACE.blocks_sight());
        assert!(TileFlags::BRIDGE.blocks_sight());
        assert!(!TileFlags::NONE.blocks_sight());
        assert!(
            !TileFlags::ROOF.blocks_sight(),
            "roof alone is not a blocker"
        );
        assert!(!TileFlags::WINDOW.blocks_sight());
    }
}
