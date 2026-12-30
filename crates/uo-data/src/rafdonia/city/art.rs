//! The classic client art the city is built of: walls, roofs, floors and furniture, by what they
//! are for. A wall piece stands on the south or the east edge of its tile, as the art is drawn,
//! so the walls of a room's north and west sides stand on the tiles just outside it.
//!
//! The city is laid out as if everything but what [`is_underfoot`] and a roof stopped whoever
//! walks into it, so no way through it depends on the client's flags.

use super::canvas::Side;
use crate::atlas::BuildingPiece;

/// The pieces of one kind of wall, 20 high.
#[derive(Debug)]
pub(super) struct WallSet {
    pub(super) name: &'static str,
    pub(super) south: u16,
    pub(super) corner: u16,
    pub(super) east: u16,
    /// Where two walls meet at the south-east corner of a tile neither stands on.
    pub(super) post: u16,
    pub(super) window_south: u16,
    pub(super) window_east: u16,
    /// What goes round a flat roof: south, corner, east, post.
    pub(super) parapet: [u16; 4],
}

const GRANITE_EDGE: [u16; 4] = [222, 220, 221, 223];
const WEATHERED_EDGE: [u16; 4] = [489, 488, 490, 491];
const TAN_EDGE: [u16; 4] = [271, 270, 272, 273];
const WHITE_EDGE: [u16; 4] = [698, 697, 699, 700];
const BRICK_EDGE: [u16; 4] = [105, 107, 106, 108];

/// Pieces are given south, corner, east, post, window south, window east.
const fn wall(name: &'static str, pieces: [u16; 6], parapet: [u16; 4]) -> WallSet {
    let [south, corner, east, post, window_south, window_east] = pieces;
    WallSet {
        name,
        south,
        corner,
        east,
        post,
        window_south,
        window_east,
        parapet,
    }
}

pub(super) const WALLS: [WallSet; 13] = [
    wall("dark_wood", [7, 6, 8, 9, 14, 15], WEATHERED_EDGE),
    wall("light_wood", [168, 166, 167, 169, 186, 185], BRICK_EDGE),
    wall("log", [146, 144, 145, 147, 152, 153], WEATHERED_EDGE),
    wall("fieldstone", [28, 26, 27, 29, 34, 35], WEATHERED_EDGE),
    wall("weathered", [464, 463, 465, 466, 467, 468], WEATHERED_EDGE),
    wall("granite", [200, 199, 201, 204, 202, 203], GRANITE_EDGE),
    wall("grey_brick", [52, 51, 53, 54, 59, 60], GRANITE_EDGE),
    wall("light_brick", [88, 89, 87, 90, 92, 93], BRICK_EDGE),
    wall("tan_marble", [249, 248, 250, 251, 252, 253], TAN_EDGE),
    wall("white_marble", [658, 657, 659, 660, 661, 662], WHITE_EDGE),
    wall("sandstone", [345, 344, 346, 347, 348, 349], TAN_EDGE),
    wall("plaster", [310, 309, 311, 298, 314, 315], BRICK_EDGE),
    wall("timbered", [336, 332, 334, 298, 342, 343], BRICK_EDGE),
];

/// The pieces of one kind of roof. A slope is named by the side it falls to, and rises by
/// [`ROOF_STEP`] a tile.
#[derive(Debug)]
pub(super) struct RoofSet {
    pub(super) name: &'static str,
    pub(super) north: u16,
    pub(super) east: u16,
    pub(super) south: u16,
    pub(super) west: u16,
    /// The ridge of a roof that falls east and west.
    pub(super) ridge_ns: u16,
    /// The ridge of a roof that falls north and south.
    pub(super) ridge_ew: u16,
}

/// Z a roof rises by from one tile to the next.
pub(super) const ROOF_STEP: i32 = 3;

/// Every set of the client numbers its pieces alike: `base` is the ridge that runs north to south.
const fn roof(name: &'static str, base: u16, ridge_ew: u16) -> RoofSet {
    RoofSet {
        name,
        north: ridge_ew + 2,
        east: base + 1,
        south: ridge_ew + 1,
        west: base + 2,
        ridge_ns: base,
        ridge_ew,
    }
}

pub(super) const ROOFS: [RoofSet; 7] = [
    roof("tile", 11300, 11312),
    roof("shingle", 11315, 11327),
    roof("log", 11330, 11342),
    // The one set numbered another way.
    RoofSet {
        name: "thatch",
        north: 11350,
        east: 11345,
        south: 11348,
        west: 11347,
        ridge_ns: 11346,
        ridge_ew: 11349,
    },
    roof("stone", 11375, 11387),
    roof("slate", 10418, 10434),
    roof("slats", 10440, 10456),
];

/// Floors, four variants each.
pub(super) const FLOOR_PAVERS: [u16; 4] = [1305, 1306, 1307, 1308];
pub(super) const FLOOR_SANDSTONE: [u16; 4] = [1317, 1318, 1319, 1320];
pub(super) const FLOOR_BRICK: [u16; 4] = [1250, 1250, 1250, 1250];
pub(super) const FLOOR_BLUE: [u16; 4] = [1262, 1263, 1264, 1265];
pub(super) const FLOOR_RED: [u16; 4] = [1272, 1273, 1274, 1275];
pub(super) const FLOOR_DARK_WOOD: [u16; 4] = [1199, 1200, 1203, 1204];
pub(super) const FLOOR_LIGHT_WOOD: [u16; 4] = [1228, 1230, 1233, 1235];
/// A block of wooden stairs, and the four steps that go on it, by the way they go up: north, west,
/// south and east. Each is 5 high.
pub(super) const STAIR_BLOCK: u16 = 0x0738;
const STAIRS: [u16; 4] = [0x0739, 0x073A, 0x073B, 0x073C];

/// The step one walks up to `side`.
pub(super) const fn stair(side: Side) -> u16 {
    match side {
        Side::North => STAIRS[0],
        Side::West => STAIRS[1],
        Side::South => STAIRS[2],
        Side::East => STAIRS[3],
    }
}

/// What the flat roofs are floored with.
pub(super) const FLOOR_ABOVE: u16 = 1305;

/// A thing of one or more tiles: `(dx, dy, dz, id)` from the tile it is placed at.
pub(super) type Thing = &'static [(i8, i8, i8, u16)];

/// A piece of furniture as it stands with its back to a north wall and to a west one.
#[derive(Debug, Clone, Copy)]
pub(super) struct Furniture {
    pub(super) north: &'static [Thing],
    pub(super) west: &'static [Thing],
}

/// Furniture of one tile, some for each wall.
macro_rules! single {
    ($($id:literal),+) => { &[$(&[(0, 0, 0, $id)]),+] };
}

pub(super) const BOOKCASE: Furniture = Furniture {
    north: single!(0x0A97, 0x0A98, 0x0A9B),
    west: single!(0x0A99, 0x0A9A, 0x0A9C),
};
pub(super) const SHELF: Furniture = Furniture {
    north: single!(0x0A9D),
    west: single!(0x0A9E),
};
pub(super) const ARMOIRE: Furniture = Furniture {
    north: single!(0x0A4D, 0x0A4F),
    west: single!(0x0A51, 0x0A53),
};
pub(super) const DRAWERS: Furniture = Furniture {
    north: single!(0x0A2C, 0x0A30),
    west: single!(0x0A34, 0x0A38),
};
pub(super) const DRESSER: Furniture = Furniture {
    north: &[&[(0, 0, 0, 0x0A3C), (1, 0, 0, 0x0A3D)]],
    west: single!(0x0A34),
};
pub(super) const BED: Furniture = Furniture {
    north: &[&[(0, 0, 0, 0x0A63), (0, 1, 0, 0x0A5C)]],
    west: &[&[(0, 0, 0, 0x0A5D), (1, 0, 0, 0x0A62)]],
};
pub(super) const WIDE_BED: Furniture = Furniture {
    north: &[&[
        (0, 0, 0, 0x0A83),
        (0, 1, 0, 0x0A7F),
        (1, 0, 0, 0x0A82),
        (1, 1, 0, 0x0A7E),
    ]],
    west: &[&[
        (0, 0, 0, 0x0A7D),
        (0, 1, 0, 0x0A7C),
        (1, 0, 0, 0x0A79),
        (1, 1, 0, 0x0A78),
    ]],
};
pub(super) const OVEN: Furniture = Furniture {
    north: &[&[(0, 0, 0, 0x0931), (1, 0, 0, 0x0930)]],
    west: &[&[(0, 0, 0, 0x092C), (0, 1, 0, 0x092B)]],
};
pub(super) const FIREPLACE: Furniture = Furniture {
    north: &[&[(0, 0, 0, 0x0967), (1, 0, 0, 0x0961)]],
    west: &[&[(0, 0, 0, 0x0959), (0, 1, 0, 0x0953)]],
};
/// Whether furniture goes through the floor of the storey above: a hearth and its chimney.
pub(super) fn is_taller_than_a_storey(id: u16) -> bool {
    [OVEN, FIREPLACE].iter().any(|it| {
        let mut parts = it.north.iter().chain(it.west).copied().flatten();
        parts.any(|&(_, _, _, part)| part == id)
    })
}

pub(super) const TROUGH: Furniture = Furniture {
    north: &[&[(0, 0, 0, 0x0B43), (1, 0, 0, 0x0B44)]],
    west: &[&[(0, 0, 0, 0x0B41), (0, 1, 0, 0x0B42)]],
};
pub(super) const BENCH: Furniture = Furniture {
    north: single!(0x0B2D),
    west: single!(0x0B2C),
};
pub(super) const BARREL: Furniture = Furniture {
    north: single!(0x0FAE, 0x0E77),
    west: single!(0x0FAE, 0x0E77),
};
pub(super) const CRATE: Furniture = Furniture {
    north: single!(0x0E3C, 0x0E3D, 0x0E3E, 0x0E3F, 0x0E7E),
    west: single!(0x0E3C, 0x0E3D, 0x0E3E, 0x0E3F, 0x0E7E),
};
pub(super) const SACK: Furniture = Furniture {
    north: single!(0x1039),
    west: single!(0x1039),
};
pub(super) const HAY: Furniture = Furniture {
    north: single!(0x0F34, 0x0F36, 0x1036, 0x1037),
    west: single!(0x0F34, 0x0F36, 0x1036, 0x1037),
};
pub(super) const DRESS_FORM: Furniture = Furniture {
    north: single!(0x0EC6),
    west: single!(0x0EC7),
};
pub(super) const LOOM: Furniture = Furniture {
    north: &[&[(0, 0, 0, 0x1062), (1, 0, 0, 0x1061)]],
    west: single!(0x1015),
};
pub(super) const SPINNING_WHEEL: Furniture = Furniture {
    north: single!(0x1015),
    west: single!(0x1015),
};
pub(super) const WRITING_TABLE: Furniture = Furniture {
    north: single!(0x0B4A),
    west: single!(0x0B49),
};
pub(super) const POTTED: Furniture = Furniture {
    north: single!(0x11C8, 0x11C9, 0x11CA, 0x11CB, 0x11CC),
    west: single!(0x11C8, 0x11C9, 0x11CA, 0x11CB, 0x11CC),
};
pub(super) const VASE: Furniture = Furniture {
    north: single!(0x0B45, 0x0B46, 0x0B47, 0x0B48),
    west: single!(0x0B45, 0x0B46, 0x0B47, 0x0B48),
};
pub(super) const BRAZIER: Furniture = Furniture {
    north: single!(0x0E31),
    west: single!(0x0E31),
};
pub(super) const CANDELABRA: Furniture = Furniture {
    north: single!(0x0A29, 0x0B1D),
    west: single!(0x0A29, 0x0B1D),
};
pub(super) const STATUE_INDOORS: Furniture = Furniture {
    north: single!(0x12CA, 0x139A),
    west: single!(0x12CB, 0x139B),
};
pub(super) const ANKH: Furniture = Furniture {
    north: &[&[(0, 0, 0, 0x0004), (1, 0, 0, 0x0005)]],
    west: &[&[(0, 0, 0, 0x0003), (0, 1, 0, 0x0002)]],
};

/// A counter that runs east to west, and one that runs north to south. 6 high.
pub(super) const COUNTER_EW: u16 = 0x0B3E;
pub(super) const COUNTER_NS: u16 = 0x0B3D;
pub(super) const COUNTER_Z: i8 = 6;
/// Tables, stools to go round them, and chairs that look north, east, south and west.
pub(super) const TABLES: [u16; 2] = [0x0B34, 0x0B36];
pub(super) const STOOLS: [u16; 2] = [0x0A2A, 0x0A2B];
pub(super) const ALTAR: u16 = 0x1216;

/// What lies on a baker's, a tavern's, a tailor's and a grocer's counter.
pub(super) const BREADS: [u16; 3] = [0x103B, 0x103C, 0x0993];
pub(super) const MUGS: [u16; 3] = [0x09EE, 0x099B, 0x09C7];
pub(super) const CLOTHS: [u16; 4] = [0x0F95, 0x0F97, 0x0F99, 0x0F9B];
pub(super) const GROCERIES: [u16; 4] = [0x0993, 0x103B, 0x09CC, 0x0C7B];
pub(super) const BOTTLES: [u16; 4] = [0x0F0B, 0x0F0C, 0x0F07, 0x0F09];

// Out of doors.
pub(super) const LAMP_POSTS: [u16; 3] = [0x0B20, 0x0B22, 0x0B24];
pub(super) const STATUES: [u16; 8] = [
    0x139A, 0x139B, 0x139C, 0x139D, 0x1224, 0x1225, 0x1226, 0x1227,
];
pub(super) const HEDGE: u16 = 0x0C8F;
pub(super) const FLOWERS: [u16; 5] = [0x0C83, 0x0C85, 0x0C86, 0x0C88, 0x0CC1];
pub(super) const FERNS: [u16; 6] = [0x0C9F, 0x0CA0, 0x0CA1, 0x0CA2, 0x0CA3, 0x0CA4];
pub(super) const CROPS: [&[u16]; 4] = [
    // Cabbages, turnips, wheat and pumpkins.
    &[0x0C7B],
    &[0x0C61, 0x0C62, 0x0C63],
    &[0x0C55, 0x0C56, 0x0C57],
    &[0x0C6A, 0x0C6B, 0x0C6C],
];
pub(super) const LILY: u16 = 0x0D09;
/// Cattails.
pub(super) const RUSHES: [u16; 2] = [0x0CB7, 0x0CB8];
/// Trees by the trunk and the leaves drawn over it.
pub(super) const TREES: [&[u16]; 6] = [
    &[0x0CCA],
    &[0x0CCB],
    &[0x0CCD, 0x0CCE],
    &[0x0CD0, 0x0CD1],
    &[0x0CE0, 0x0CE4],
    &[0x0CC8],
];
pub(super) const CYPRESS: &[u16] = &[0x0CFE];
pub(super) const FRUIT_TREES: [&[u16]; 4] = [
    &[0x0D94, 0x0D95],
    &[0x0D98, 0x0D99],
    &[0x0D9C, 0x0D9D],
    &[0x0DA4, 0x0DA5],
];
/// A fence along a north or south side, along an east or west one, and its corner.
pub(super) const WOODEN_FENCE: [u16; 3] = [0x0863, 0x0864, 0x0865];
pub(super) const IRON_FENCE: [u16; 3] = [0x0821, 0x0822, 0x0823];
pub(super) const GRAVESTONES: [u16; 6] = [0x0ED4, 0x0ED5, 0x1165, 0x1167, 0x1169, 0x116B];
pub(super) const ANCHOR: u16 = 0x14F7;
pub(super) const NETS: [u16; 3] = [0x0DC8, 0x0DC9, 0x0DCA];
/// The sixteen pieces of a fountain in stone and in sandstone, from the first id, and where each
/// goes from the fountain's middle.
pub(super) const FOUNTAINS: [u16; 2] = [0x1731, 0x19C3];
pub(super) const FOUNTAIN: [(i8, i8); 16] = [
    (-2, 1),
    (-1, 1),
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (1, -2),
    (0, -2),
    (0, -1),
    (0, 0),
    (-1, 0),
    (-2, 0),
    (-2, -1),
    (-1, -1),
    (-1, -2),
    (-2, -2),
];

/// Whether `id` is a step, or a block of stairs, or neither.
pub(crate) fn stair_of(id: u16) -> Option<bool> {
    (id == STAIR_BLOCK || STAIRS.contains(&id)).then_some(id != STAIR_BLOCK)
}

/// What piece of a building `id` is, if it is one.
pub(crate) fn piece(id: u16) -> Option<BuildingPiece> {
    let wall = |south: bool, east: bool, window: bool| {
        Some(BuildingPiece::Wall {
            south,
            east,
            window,
        })
    };
    for set in &WALLS {
        let [south, corner, east, post] = set.parapet;
        if [set.south, south].contains(&id) {
            return wall(true, false, false);
        } else if [set.east, east].contains(&id) {
            return wall(false, true, false);
        } else if [set.corner, corner].contains(&id) {
            return wall(true, true, false);
        } else if [set.post, post].contains(&id) {
            return wall(false, false, false);
        } else if id == set.window_south {
            return wall(true, false, true);
        } else if id == set.window_east {
            return wall(false, true, true);
        }
    }
    for (set, it) in ROOFS.iter().enumerate() {
        let slopes = [
            (it.north, 6),
            (it.west, 14),
            (it.south, -8),
            (it.east, -16),
            (it.ridge_ns, 26),
            (it.ridge_ew, 26),
        ];
        if let Some(&(_, light)) = slopes.iter().find(|(slope, _)| *slope == id) {
            return Some(BuildingPiece::Roof { set, light });
        }
    }
    if let Some(step) = stair_of(id) {
        return Some(BuildingPiece::Stair(step));
    }
    let floors = [
        FLOOR_PAVERS,
        FLOOR_SANDSTONE,
        FLOOR_BRICK,
        FLOOR_BLUE,
        FLOOR_RED,
        FLOOR_DARK_WOOD,
        FLOOR_LIGHT_WOOD,
    ];
    let floor = floors.iter().position(|floor| floor.contains(&id));
    floor.map(BuildingPiece::Floor)
}

/// Whether `id` lies on a table or a counter.
pub(crate) fn is_set_down(id: u16) -> bool {
    let goods: [&[u16]; 5] = [&BREADS, &MUGS, &CLOTHS, &GROCERIES, &BOTTLES];
    goods.iter().any(|goods| goods.contains(&id))
}

/// What the wall `id` is a piece of is built of, if it is one of a building's.
pub(crate) fn wall_of(id: u16) -> Option<&'static str> {
    let set = WALLS.iter().find(|it| {
        [
            it.south,
            it.corner,
            it.east,
            it.post,
            it.window_south,
            it.window_east,
        ]
        .contains(&id)
    })?;
    Some(set.name)
}

/// Whether `id` is a piece of a bed.
pub(super) fn is_bed(id: u16) -> bool {
    [BED, WIDE_BED].iter().any(|bed| {
        let mut sets = bed.north.iter().chain(bed.west);
        sets.any(|set| set.iter().any(|piece| piece.3 == id))
    })
}

/// Whether `id` lies under one's feet or grows there: a floor, stairs, flowers, crops. It stops nobody.
pub(crate) fn is_underfoot(id: u16) -> bool {
    matches!(
        piece(id),
        Some(BuildingPiece::Floor(_) | BuildingPiece::Stair(_))
    ) || FLOWERS.contains(&id)
        || FERNS.contains(&id)
        || CROPS.iter().any(|crop| crop.contains(&id))
        || RUSHES.contains(&id)
        || id == LILY
}
