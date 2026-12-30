//! The commands on buildings of rooms (RFC-0065 §4), and the first domain of [`GameCommand`] with
//! an enum of its own: what `uo-db` stores of them is in its `oplog/structures.rs`, and what
//! they do to the world in `uo-world`'s `structures.rs`.
//!
//! [`GameCommand`]: super::GameCommand

use uo_types::{Facet, Point3D, Serial};

use crate::StructurePlan;
use crate::components::WallPortalState;

/// A change to a building of rooms or to the air in it. The shard gives each: nobody does one of
/// its own will.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructureCmd {
    /// Raises a building of rooms with its origin at the north-west corner of a tile
    /// (`CommandKind = 380`, RFC-0065 §4). Yields the building.
    RaiseStructure {
        /// The facet it goes up on.
        facet: Facet,
        /// The tile of its origin.
        origin: Point3D,
        /// Quarter turns about that corner, clockwise on the map: `0..=3`.
        rotation: u8,
        /// What it consists of.
        plan: StructurePlan,
    },
    /// A door or a window of a building is opened, shut, locked or barred
    /// (`CommandKind = 381`, RFC-0065 §4).
    SetWallPortal {
        /// Which.
        portal: Serial,
        /// How it stands from now on.
        state: WallPortalState,
    },
    /// A wall of a building takes `damage`; one with nothing left is broken through
    /// (`CommandKind = 382`, RFC-0065 §4). Yields the breach, if it made one.
    StrikeWall {
        /// Which.
        wall: Serial,
        /// How much of it goes.
        damage: u32,
    },
    /// The rooms whose walls were broken through are found to be open to the weather, or not
    /// (`CommandKind = 383`, RFC-0065 §4).
    SettleAir,
    /// A damaged or breached wall of a building is repaired by `amount` (`CommandKind = 384`,
    /// RFC-0065 §4). Restoring a breached wall to full hit points seals its breaches and marks
    /// adjacent rooms for [`Self::SettleAir`].
    RepairWall {
        /// Which wall.
        wall: Serial,
        /// How many hit points are restored.
        amount: u32,
    },
    /// Demolishes a building of rooms and every cell, wall and portal belonging to it
    /// (`CommandKind = 385`, RFC-0065 §4).
    DemolishStructure {
        /// Which building.
        structure: Serial,
    },
    /// Adds smoke and/or heat to a building's [`SpaceCell`](crate::SpaceCell) (`CommandKind = 386`, RFC-0065 §4).
    InjectCellAtmosphere {
        /// Which room.
        cell: Serial,
        /// Smoke units to add.
        smoke_delta: u32,
        /// Temperature change in millidegrees Celsius (positive heats, negative cools).
        heat_delta_milli_c: i32,
    },
    /// Advances smoke diffusion, thermal conduction, cooling and flammable wall ignition across
    /// every building with an active [`CellAtmosphere`](crate::CellAtmosphere) (`CommandKind = 387`, RFC-0065 §4).
    StepStructureAtmosphere,
    /// Lowers the hits of `mobile` and does nothing else, even when none are left
    /// (`CommandKind = 388`, RFC-0065 §4). The shard gives [`CombatCmd::Hurt`](crate::CombatCmd::Hurt)
    /// instead since #637: this one is for the logs from before it, which replay as they were.
    ApplyAtmosphereHazard {
        /// Affected mobile serial.
        mobile: Serial,
        /// Hit points deducted (clamped at zero).
        damage: u16,
    },
}
