//! The commands of the Labyrinth: its cycles, floors, gates and rifts (RFC-0033 §1–3).

use super::*;

/// The Labyrinth opens, changes or shuts, or somebody goes through one of its gates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabyrinthCmd {
    /// Opens Labyrinth cycle `cycle_id` now (RFC-0033 §2.2): the Blue portal at `blue_at` and
    /// the Red one at `red_at` on `plaza`, both onto the first floor, on the RFC's schedule.
    /// Refused while a cycle runs or when `cycle_id` is not after every earlier cycle.
    StartLabyrinthCycle {
        /// Which cycle.
        cycle_id: u64,
        /// The Dimensional Plaza's facet.
        plaza: Facet,
        /// Where the Blue portal stands.
        blue_at: Point3D,
        /// Where the Red portal stands.
        red_at: Point3D,
        /// What the first floor is dug from while it runs (RFC-0040 §3); 0 leaves it as the
        /// shard opened it.
        floor1_seed: u64,
    },
    /// Opens or closes `portal`, as the shard does on its ticks (RFC-0033 §2.2). Refused
    /// when it is not a portal or already in that state.
    SetPortalState {
        /// The portal.
        portal: Serial,
        /// Whether it opens.
        open: bool,
    },
    /// A way down to the second floor stands at `at` on the first floor, for the running
    /// cycle (RFC-0033 §2.2): it opens [`crate::DESCENT_OPENS_TICKS`] into the cycle and closes
    /// with the first floor. Refused with no cycle running or when `at` lies off the floor.
    StandDescent {
        /// Where it stands, on the first floor.
        at: Point3D,
    },
    /// The lower end of a way down stands at `at` on the second floor, for the running cycle
    /// (RFC-0045 §4): it leads back up to the first floor, and opens and closes with the ways
    /// down. Refused with no cycle running or when `at` lies off the floor.
    StandAscent {
        /// Where it stands, on the second floor.
        at: Point3D,
    },
    /// `mobile` walks through the open `portal` and arrives at `dest_pos` on the floor it
    /// leads to; through a plaza portal it enters the running cycle (RFC-0033 §2.2). The
    /// arrival spot is the shard's draw, carried so a replay never draws.
    EnterPortal {
        /// Who enters.
        mobile: Serial,
        /// The portal.
        portal: Serial,
        /// Where it arrives.
        dest_pos: Point3D,
    },
    /// The floor on `facet` closes now: every player on it goes to `to_pos` on
    /// `to_facet` and leaves the cycle; the first floor's close ends the cycle (RFC-0033
    /// §2.2). Refused before the floor's expulsion tick.
    ExpelFloor {
        /// The floor.
        facet: Facet,
        /// Where the expelled go: Rafdonia's facet.
        to_facet: Facet,
        /// And the tile: the Dimensional Plaza.
        to_pos: Point3D,
    },
    /// The Labyrinth floor on `facet` starts anew (RFC-0033 §1): whatever lies loose on it is
    /// gone, corpses and terrain marks too, with all they hold. What the shard stood there stays
    /// (portals and things of `FIXED_WEIGHT`). Refused for a facet that is no floor.
    ClearFloor {
        /// The floor.
        facet: Facet,
    },
    /// The explorer `explorer` offers `cost_stones` magic stones (the units `paid`) at the
    /// floor's monument and a rift opens at `at` (RFC-0033 §1). Refused outside the running
    /// cycle or a floor, while a rift stands open, or when `paid` is not exactly the cost. The
    /// way out of the last rift goes (RFC-0043 §6).
    OpenRift {
        /// Who offers.
        explorer: Serial,
        /// Where the rift stands, on the explorer's floor.
        at: Point3D,
        /// Magic stones offered.
        cost_stones: u32,
        /// The magic stone piles it offers and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// The rift `portal` closes: its guardian fell (RFC-0033 §1). Refused for anything else.
    CloseRift {
        /// The rift.
        portal: Serial,
    },
    /// The way out of the rift whose guardian fell opens on the floor on `facet` (RFC-0043 §6):
    /// a portal at `at`, and at `far_end` its other end, which lets nobody in. Refused outside
    /// a running cycle or a floor, and while a rift stands open.
    OpenRiftExit {
        /// The floor.
        facet: Facet,
        /// Where the way out stands, inside the rift's place.
        at: Point3D,
        /// Where its other end stands.
        far_end: Point3D,
    },
}

impl LabyrinthCmd {
    /// The mobile that issued the command: see [`GameCommand::actor`].
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::StartLabyrinthCycle { .. }
            | Self::SetPortalState { .. }
            | Self::StandDescent { .. }
            | Self::StandAscent { .. }
            | Self::ExpelFloor { .. }
            | Self::ClearFloor { .. } => None,
            Self::EnterPortal { mobile, .. } => Some(*mobile),
            Self::OpenRift { explorer, .. } => Some(*explorer),
            Self::CloseRift { .. } | Self::OpenRiftExit { .. } => None,
        }
    }
}
