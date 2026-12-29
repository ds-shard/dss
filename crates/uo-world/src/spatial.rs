//! Domain port for read-only spatial queries over standing structures.
//!
//! Consumers such as `field_of_view`, `senses`, `weather`, `noise`, and `doors` depend on
//! [`SpatialQuery`] instead of calling `EcsrWorld::structure_*` directly. This keeps the
//! simulation contract narrow so static-map + wake-on-demand implementations (RFC-0067 §7) can
//! replace or complement live BIM structures behind the same interface.

use uo_ecsr::{EcsrWorld, Enclosure, WallPortalKind, WallPortalState};
use uo_types::{Facet, Point3D, Serial};

use crate::state::ShardState;

/// Read-only view of a portal crossed when stepping between two adjacent tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpatialPortal {
    pub(crate) serial: Serial,
    pub(crate) state: WallPortalState,
    pub(crate) has_leaf: bool,
    pub(crate) is_closed_door: bool,
}

/// Narrow read-only spatial contract shared by `uo-world` subsystems.
pub(crate) trait SpatialQuery {
    /// Fast-path guard: `false` when no structures exist in the world.
    fn has_structures(&self) -> bool;

    /// Permille of sight remaining between `from` and `to` (`1_000` clear, `0` blocked).
    fn sight_between(&self, facet: Facet, from: Point3D, to: Point3D) -> u16;

    /// Permille of sound reach remaining between `from` and `to` when at least one endpoint lies
    /// inside a structure (`None` when both endpoints are outside every structure).
    fn sound_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<u16>;

    /// Enclosure classification of the room covering `pos`, or `None` in open air.
    fn enclosure_at(&self, facet: Facet, pos: Point3D) -> Option<Enclosure>;

    /// Whether a wall or impassable portal blocks stepping from `from` to `to`.
    fn blocks_step(&self, facet: Facet, from: Point3D, to: Point3D, ghost: bool) -> bool;

    /// Portal crossed when stepping from `from` to `to`, if any.
    fn portal_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<SpatialPortal>;

    /// Destination tile of a vertical transition (e.g., stair) usable at `pos`, if any.
    fn vertical_transition_at(&self, facet: Facet, pos: Point3D) -> Option<Point3D>;

    /// Whether sight between `from` and `to` is completely blocked.
    fn blocks_sight(&self, facet: Facet, from: Point3D, to: Point3D) -> bool {
        self.sight_between(facet, from, to) == 0
    }

    /// Serial of a closed door portal crossed when stepping from `from` to `to`, if any.
    fn closed_door_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<Serial> {
        self.portal_between(facet, from, to)
            .filter(|portal| portal.is_closed_door)
            .map(|portal| portal.serial)
    }
}

impl SpatialQuery for EcsrWorld {
    fn has_structures(&self) -> bool {
        Self::has_structures(self)
    }

    fn sight_between(&self, facet: Facet, from: Point3D, to: Point3D) -> u16 {
        Self::structure_sight_between(self, facet, from, to)
    }

    fn sound_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<u16> {
        Self::structure_sound_between(self, facet, from, to)
    }

    fn enclosure_at(&self, facet: Facet, pos: Point3D) -> Option<Enclosure> {
        Self::structure_cell_at(self, facet, pos).map(|(_, cell)| cell.cell.enclosure)
    }

    fn blocks_step(&self, facet: Facet, from: Point3D, to: Point3D, ghost: bool) -> bool {
        Self::structure_blocks_step(self, facet, from, to, ghost)
    }

    fn portal_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<SpatialPortal> {
        Self::structure_portal_between(self, facet, from, to).map(|portal| SpatialPortal {
            serial: portal.serial,
            state: portal.portal.state,
            has_leaf: portal.portal.kind.has_leaf(),
            is_closed_door: portal.portal.kind == WallPortalKind::Door
                && portal.portal.state == WallPortalState::Closed,
        })
    }

    fn vertical_transition_at(&self, facet: Facet, pos: Point3D) -> Option<Point3D> {
        Self::structure_stairs_at(self, facet, pos)
            .first()
            .map(|&(_, target_pos)| target_pos)
    }
}

impl ShardState {
    /// Returns the shard's read-only spatial query port.
    pub(crate) fn spatial(&self) -> &impl SpatialQuery {
        &self.world
    }
}
