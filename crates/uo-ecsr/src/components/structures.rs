//! A building of rooms, alive in the world (RFC-0065 §4). The building, its cells, its walls and
//! its portals are non-wire entities: `(cell | wall | portal, PartOfStructure, building)`,
//! `(cell, BoundedBy, wall)`, `(portal, HostedIn, wall)` and `(portal, Connects, cell)` are the
//! graph that sound, smoke and steps travel.
//!
//! Whole numbers only: plan lengths in quanta of a quarter of a tile, heights in millimetres, and
//! what passes through a thing per mille.

use flecs_ecs::prelude::*;
use uo_types::{Facet, Point3D, Serial, TileRect};

/// Quanta along the side of a tile.
pub const TILE_Q: i32 = 4;
/// Ambient indoor air temperature in millidegrees Celsius (`20.000 °C`).
pub const AMBIENT_HEAT_MILLI_C: i32 = 20_000;
/// Room temperature at which flammable walls begin to char and burn (`250.000 °C`).
pub const IGNITION_HEAT_MILLI_C: i32 = 250_000;

/// Smoke concentration at or above which living mobiles suffer suffocation damage (RFC-0065 Cycle 9).
pub const SMOKE_HAZARD_THRESHOLD: u32 = 5_000;

/// Smoke concentration at or above which occupants are warned to flee (RFC-0067 Cycle 22).
pub const SMOKE_WARNING_THRESHOLD: u32 = 1_000;

/// Room temperature (`65.0 °C`) at or above which living mobiles suffer heat damage (RFC-0065 Cycle 9).
pub const HEAT_HAZARD_MILLI_C: i32 = 65_000;

/// Room temperature (`45.0 °C`) at or above which occupants are warned to flee (RFC-0067 Cycle 22).
pub const HEAT_WARNING_MILLI_C: i32 = 45_000;

/// Ticks between smoke/heat hazard damage ticks (1 s at 20 TPS, RFC-0067 Cycle 22).
pub const ATMOSPHERE_HAZARD_INTERVAL_TICKS: u64 = 20;
/// The narrowest and the lowest way through that a person fits.
const PASSABLE: (u16, u16) = (4, 1_800);

/// Implements the storage code of a plain enum.
macro_rules! coded {
    ($ty:ident { $($variant:ident = $code:literal),+ $(,)? }) => {
        impl $ty {
            /// Every one, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Stable storage code.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code),+
                }
            }

            /// Parses a code written by [`Self::as_str`].
            #[must_use]
            pub fn parse(code: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|it| it.as_str() == code)
            }
        }
    };
}

/// A building.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StructureRoot {
    /// The BLAKE3 of the compiled blueprint it was raised from.
    pub blueprint_hash: [u8; 32],
    /// The tile whose north-west corner its plan is measured from.
    pub origin: Point3D,
    /// Quarter turns about that corner, clockwise on the map.
    pub rotation: u8,
    /// The tiles it takes up.
    pub footprint: TileRect,
    /// Whether its walls and doors stand on the map, which then keeps out, hides and muffles in
    /// its place (RFC-0067 §7): only its air and what its walls have suffered are here.
    pub walls_on_map: bool,
}

/// What a part of a building is in its blueprint: the same number in every world (RFC-0065 §4).
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BlueprintKey(pub u64);

/// How far a cell is shut off from the weather.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Enclosure {
    /// Walled all round and covered.
    #[default]
    Indoor,
    /// Sheltered, but the air of outside comes in: a porch, or a room with a hole in its wall.
    SemiOpen,
    /// A yard.
    Outdoor,
}

coded!(Enclosure {
    Indoor = "indoor",
    SemiOpen = "semi_open",
    Outdoor = "outdoor",
});

/// A room, or a yard. In the world its corners are world quanta; in a [`StructurePlan`] they are
/// measured from the origin, before any turn.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpaceCell {
    /// Storey.
    pub level: i16,
    /// Its north-west corner.
    pub min_q: [i32; 2],
    /// Its south-east corner.
    pub max_q: [i32; 2],
    /// Where its floor lies over the origin.
    pub floor_z_mm: i32,
    /// From floor to ceiling.
    pub clear_height_mm: u32,
    /// The air in it.
    pub volume_dm3: u32,
    /// How far it is shut off now.
    pub enclosure: Enclosure,
    /// Whether one is meant to walk into it.
    pub playable: bool,
    /// Cells whose cover the client takes away together share a number.
    pub cutaway_group: u16,
}

/// What is left of each thing that goes through, per mille.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Permeability {
    /// Light, and so sight.
    pub sight: u16,
    /// Sound, as a factor of its reach.
    pub sound: u16,
    /// Smoke and gas.
    pub gas: u16,
    /// Heat.
    pub heat: u16,
}

impl Permeability {
    /// Nothing in the way.
    pub const CLEAR: Self = Self {
        sight: 1_000,
        sound: 1_000,
        gas: 1_000,
        heat: 1_000,
    };

    /// Whether no more of anything is left than there was.
    pub(crate) const fn is_valid(self) -> bool {
        self.sight <= 1_000 && self.sound <= 1_000 && self.gas <= 1_000 && self.heat <= 1_000
    }

    const fn halved(self) -> Self {
        Self {
            sight: self.sight / 2,
            sound: self.sound / 2,
            gas: self.gas / 2,
            heat: self.heat / 2,
        }
    }
}

/// A wall: a straight run between the same two cells, or a cell and outside.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BoundarySegment {
    /// Storey.
    pub level: i16,
    /// Its western or northern end.
    pub p0_q: [i32; 2],
    /// The other end.
    pub p1_q: [i32; 2],
    /// Half of it lies on each side of the axis.
    pub thickness_mm: u16,
    /// From the floor up.
    pub height_mm: u32,
    /// The number the client knows its assembly by.
    pub assembly: u16,
    /// What it still takes to break it through.
    pub hp: u32,
    /// What that was when it was whole.
    pub max_hp: u32,
    /// Whether what lies above may rest on it.
    pub load_bearing: bool,
    /// What burns of it, per mille.
    pub flammability: u16,
    /// What it lets through while it stands.
    pub through: Permeability,
}

impl BoundarySegment {
    /// Its length, in quanta; `None` when it does not run straight from its first end on.
    pub(crate) fn length_q(&self) -> Option<u16> {
        let ([ax, ay], [bx, by]) = (self.p0_q, self.p1_q);
        let length = match (bx.checked_sub(ax)?, by.checked_sub(ay)?) {
            (length, 0) | (0, length) => length,
            _ => return None,
        };
        u16::try_from(length).ok().filter(|&length| length > 0)
    }
}

/// What a way through a wall is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WallPortalKind {
    /// Walked through, with a leaf.
    #[default]
    Door,
    /// Seen and heard through, not walked through.
    Window,
    /// Walked through, with no leaf.
    Archway,
    /// A hole somebody made.
    Breach,
}

coded!(WallPortalKind {
    Door = "door",
    Window = "window",
    Archway = "archway",
    Breach = "breach",
});

impl WallPortalKind {
    /// Whether it has a leaf to shut.
    #[must_use]
    pub const fn has_leaf(self) -> bool {
        matches!(self, Self::Door | Self::Window)
    }
}

/// How a way through a wall stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WallPortalState {
    /// Nothing in the way.
    #[default]
    Open,
    /// The leaf is shut.
    Closed,
    /// Shut, and it takes a key.
    Locked,
    /// Something is nailed or piled against it.
    Barricaded,
    /// It fell with the wall: nothing is left to shut.
    Destroyed,
}

coded!(WallPortalState {
    Open = "open",
    Closed = "closed",
    Locked = "locked",
    Barricaded = "barricaded",
    Destroyed = "destroyed",
});

/// A way through a wall. Named apart from [`PortalKind`](crate::PortalKind), the Labyrinth's.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WallPortal {
    /// From the wall's first end.
    pub offset_q: u16,
    /// How wide it is.
    pub width_q: u16,
    /// Where it begins, over the floor.
    pub sill_mm: u16,
    /// Where it ends, over the floor.
    pub head_mm: u16,
    /// What it is.
    pub kind: WallPortalKind,
    /// How it stands.
    pub state: WallPortalState,
    /// What is left of what goes through it while it is shut.
    pub leaf: Permeability,
}

impl WallPortal {
    /// What it lets through as it stands. It is worked out and never kept, so it cannot say other
    /// than the state does.
    #[must_use]
    pub const fn permeability(&self) -> Permeability {
        match self.state {
            WallPortalState::Open | WallPortalState::Destroyed => Permeability::CLEAR,
            WallPortalState::Closed | WallPortalState::Locked => self.leaf,
            WallPortalState::Barricaded => self.leaf.halved(),
        }
    }

    /// Whether a person fits through it as it stands.
    #[must_use]
    pub const fn passable(&self) -> bool {
        let clear = matches!(
            self.state,
            WallPortalState::Open | WallPortalState::Destroyed
        );
        let (width, height) = PASSABLE;
        clear
            && !matches!(self.kind, WallPortalKind::Window)
            && self.width_q >= width
            && self.head_mm.saturating_sub(self.sill_mm) >= height
    }

    /// Whether it is a hole that no leaf will shut again: it takes the weather in.
    #[must_use]
    pub const fn is_hole(&self) -> bool {
        matches!(self.kind, WallPortalKind::Breach)
            || matches!(self.state, WallPortalState::Destroyed)
    }
}

/// On a cell whose walls changed since anybody asked how far it is shut off (RFC-0065 §4).
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AirtightDirty;

/// Live smoke and heat inside a [`SpaceCell`] (RFC-0065 §4). Absent on quiet rooms at ambient
/// temperature with no smoke so idle buildings take zero tick writes.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellAtmosphere {
    /// Smoke concentration in whole-number units (`0` = clear air).
    pub smoke: u32,
    /// Air temperature in millidegrees Celsius (`20_000` = `20.000 °C`).
    pub heat_milli_c: i32,
}

impl Default for CellAtmosphere {
    fn default() -> Self {
        Self {
            smoke: 0,
            heat_milli_c: AMBIENT_HEAT_MILLI_C,
        }
    }
}

impl CellAtmosphere {
    /// Whether the room is back at clear ambient air (`smoke == 0` and `20.000 °C`).
    #[must_use]
    pub const fn is_ambient(self) -> bool {
        self.smoke == 0 && self.heat_milli_c == AMBIENT_HEAT_MILLI_C
    }
}

/// `(cell | wall | portal, PartOfStructure, building)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct PartOfStructure;

/// `(cell, BoundedBy, wall)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct BoundedBy;

/// `(portal, HostedIn, wall)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct HostedIn;

/// `(portal, Connects, cell)`: to two cells, or to one when outside is on the other side.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Connects;

/// `(lower_wall, Supports, upper_wall)`: load-bearing vertical support between adjacent storeys
/// (RFC-0065 §4). Breaching `lower_wall` cascades structural damage to supported upper walls.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Supports;

/// A vertical stairwell joining two cells on adjacent storeys (RFC-0065 §4).
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VerticalLink {
    /// Clear width of the stairwell, in quanta.
    pub width_q: u16,
    /// Clear headroom over the stair, in millimetres.
    pub clear_height_mm: u32,
    /// What passes between the two storeys through the stairwell, per mille.
    pub through: Permeability,
}

/// A cell of a [`StructurePlan`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlannedCell {
    /// Its [`BlueprintKey`].
    pub key: u64,
    /// Its id in the blueprint.
    pub name: String,
    /// The cell.
    pub cell: SpaceCell,
}

/// A wall of a [`StructurePlan`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlannedWall {
    /// Its [`BlueprintKey`].
    pub key: u64,
    /// The wall.
    pub wall: BoundarySegment,
    /// The cells it bounds, by their place in [`StructurePlan::cells`]: one or two.
    pub cells: Vec<u16>,
}

/// A portal of a [`StructurePlan`]. It joins the cells that its wall bounds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlannedPortal {
    /// Its [`BlueprintKey`].
    pub key: u64,
    /// Its id in the blueprint.
    pub name: String,
    /// The wall it is in, by its place in [`StructurePlan::walls`].
    pub wall: u16,
    /// The portal.
    pub portal: WallPortal,
}

/// A vertical stair link of a [`StructurePlan`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlannedStair {
    /// Its [`BlueprintKey`].
    pub key: u64,
    /// Its id in the blueprint.
    pub name: String,
    /// The lower cell, by its place in [`StructurePlan::cells`].
    pub from_cell: u16,
    /// The upper cell, by its place in [`StructurePlan::cells`].
    pub to_cell: u16,
    /// The vertical link properties.
    pub link: VerticalLink,
}

/// A compiled building, as a command carries it to the world.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StructurePlan {
    /// The blueprint's id.
    pub blueprint: String,
    /// The BLAKE3 of the compiled blueprint.
    pub blueprint_hash: [u8; 32],
    /// Its rooms.
    pub cells: Vec<PlannedCell>,
    /// Its walls.
    pub walls: Vec<PlannedWall>,
    /// The ways through them.
    pub portals: Vec<PlannedPortal>,
    /// Vertical stair links between storeys.
    pub stairs: Vec<PlannedStair>,
    /// See [`StructureRoot::walls_on_map`].
    pub walls_on_map: bool,
}

/// A cell of a [`Structure`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureCell {
    /// Its serial.
    pub serial: Serial,
    /// Its id in the blueprint.
    pub name: String,
    /// The cell.
    pub cell: SpaceCell,
    /// Whether [`AirtightDirty`] is on it.
    pub dirty: bool,
    /// Live smoke and heat in the cell (defaults to clear ambient air when absent).
    pub atmosphere: CellAtmosphere,
}

/// A wall of a [`Structure`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureWall {
    /// Its serial.
    pub serial: Serial,
    /// The wall.
    pub wall: BoundarySegment,
    /// The cells it bounds, by serial.
    pub cells: Vec<Serial>,
}

/// A portal of a [`Structure`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructurePortal {
    /// Its serial.
    pub serial: Serial,
    /// Its id in the blueprint; a breach has none and is called so.
    pub name: String,
    /// The portal.
    pub portal: WallPortal,
    /// The wall it is in.
    pub wall: Serial,
    /// The cells it joins, by serial: with one, outside is on the other side.
    pub cells: Vec<Serial>,
}

/// A vertical stair link of a [`Structure`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureStair {
    /// Its serial.
    pub serial: Serial,
    /// Its id in the blueprint.
    pub name: String,
    /// The vertical link properties.
    pub link: VerticalLink,
    /// The two cells it joins, by serial.
    pub cells: Vec<Serial>,
}

/// A building read out of the world, each kind of part by serial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    /// The building's serial.
    pub serial: Serial,
    /// The blueprint's id.
    pub blueprint: String,
    /// The facet it stands on.
    pub facet: Facet,
    /// Where on it, and what it was raised from.
    pub root: StructureRoot,
    /// Its cells.
    pub cells: Vec<StructureCell>,
    /// Its walls.
    pub walls: Vec<StructureWall>,
    /// Its portals.
    pub portals: Vec<StructurePortal>,
    /// Its vertical stair links.
    pub stairs: Vec<StructureStair>,
}
