//! Buildings of rooms on the shard (RFC-0065 §4): a compiled blueprint becomes the command that
//! raises it, and the rooms whose walls broke find out how far they are still shut off.

use dss_bim_compiler::{
    Enclosure as BuiltEnclosure, PortalKind, PortalState, Transmission,
    snapshot::{self, SnapshotError},
};
use uo_ecsr::{
    BoundarySegment, Enclosure, GameCommand, Permeability, PlannedCell, PlannedPortal, PlannedWall,
    SpaceCell, StructurePlan, WallPortal, WallPortalKind, WallPortalState,
};
use uo_types::{Facet, Point3D};

use crate::state::ShardState;

/// The command that raises the building in the `.dssbim` bytes `compiled` on `facet`, its origin
/// at the north-west corner of the tile `origin` and turned `rotation` quarters clockwise. The
/// op-log carries the whole plan, so a replay needs neither the bytes nor the blueprint.
///
/// # Errors
/// The bytes are no `.dssbim` of this version, or not as they were compiled.
pub fn raise_building(
    compiled: &[u8],
    facet: Facet,
    origin: Point3D,
    rotation: u8,
) -> Result<GameCommand, SnapshotError> {
    let building = snapshot::decode(compiled)?;
    let cells = building.cells.into_iter().map(|it| PlannedCell {
        key: it.key,
        name: it.id,
        cell: SpaceCell {
            level: it.level,
            min_q: it.min_q,
            max_q: it.max_q,
            floor_z_mm: it.floor_z_mm,
            clear_height_mm: it.clear_height_mm,
            volume_dm3: it.volume_dm3,
            enclosure: match it.enclosure {
                BuiltEnclosure::Indoor => Enclosure::Indoor,
                BuiltEnclosure::SemiOpen => Enclosure::SemiOpen,
                BuiltEnclosure::Outdoor => Enclosure::Outdoor,
            },
            playable: it.playable,
            cutaway_group: it.cutaway_group,
        },
    });
    let walls = building.walls.into_iter().map(|it| PlannedWall {
        key: it.key,
        wall: BoundarySegment {
            level: it.level,
            p0_q: it.p0_q,
            p1_q: it.p1_q,
            thickness_mm: it.thickness_mm,
            height_mm: it.height_mm,
            assembly: it.assembly,
            hp: it.max_hp,
            max_hp: it.max_hp,
            load_bearing: it.load_bearing,
            flammability: it.flammability,
            through: permeability(it.through),
        },
        cells: it.sides.into_iter().flatten().collect(),
    });
    let portals = building.portals.into_iter().map(|it| PlannedPortal {
        key: it.key,
        name: it.id,
        wall: it.wall,
        portal: WallPortal {
            offset_q: it.offset_q,
            width_q: it.width_q,
            sill_mm: it.sill_mm,
            head_mm: it.head_mm,
            kind: match it.kind {
                PortalKind::Door => WallPortalKind::Door,
                PortalKind::Window => WallPortalKind::Window,
                PortalKind::Archway => WallPortalKind::Archway,
            },
            state: match it.state {
                PortalState::Open => WallPortalState::Open,
                PortalState::Closed => WallPortalState::Closed,
                PortalState::Locked => WallPortalState::Locked,
                PortalState::Barricaded => WallPortalState::Barricaded,
            },
            leaf: permeability(it.leaf),
        },
    });
    let plan = StructurePlan {
        blueprint: building.id,
        blueprint_hash: snapshot::hash(compiled)?,
        cells: cells.collect(),
        walls: walls.collect(),
        portals: portals.collect(),
    };
    Ok(GameCommand::RaiseStructure {
        facet,
        origin,
        rotation,
        plan,
    })
}

const fn permeability(it: Transmission) -> Permeability {
    Permeability {
        sight: it.sight,
        sound: it.sound,
        gas: it.gas,
        heat: it.heat,
    }
}

impl ShardState {
    /// The tick after a wall was broken through, the rooms beside it are found to be open to the
    /// weather, or not.
    pub(crate) fn run_structures(&mut self) {
        if self.world.air_is_unsettled() {
            let _ = self.apply_command(GameCommand::SettleAir);
        }
    }
}
