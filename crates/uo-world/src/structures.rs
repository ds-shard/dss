//! Buildings of rooms on the shard (RFC-0065 §4): a compiled blueprint becomes the command that
//! raises it, and the rooms whose walls broke find out how far they are still shut off.

use dss_bim_compiler::{
    Enclosure as BuiltEnclosure, PortalKind, PortalState, Transmission,
    snapshot::{self, SnapshotError},
};
use uo_ecsr::{
    BoundarySegment, Enclosure, GameCommand, Permeability, PlannedCell, PlannedPortal,
    PlannedStair, PlannedWall, SpaceCell, Structure, StructurePlan, StructurePortal, VerticalLink,
    WallPortal, WallPortalKind, WallPortalState,
};
use uo_net::SessionId;
use uo_protocol::{
    BimCell, BimEnclosure, BimPortal, BimPortalKind, BimPortalState, BimStructureMessage, BimWall,
    ServerPacket,
};
use uo_types::{Capabilities, Facet, Point3D, Serial};

use crate::DEFAULT_AOI_RANGE;
use crate::state::ShardState;

/// Sound effects when a BIM-lite door or shutter swings open or shut.
const PORTAL_OPEN_SOUND: u16 = 0x00EA;
const PORTAL_CLOSE_SOUND: u16 = 0x00F1;

const fn wire_enclosure(enclosure: Enclosure) -> BimEnclosure {
    match enclosure {
        Enclosure::Indoor => BimEnclosure::Indoor,
        Enclosure::SemiOpen => BimEnclosure::SemiOpen,
        Enclosure::Outdoor => BimEnclosure::Outdoor,
    }
}

const fn wire_portal_kind(kind: WallPortalKind) -> BimPortalKind {
    match kind {
        WallPortalKind::Door => BimPortalKind::Door,
        WallPortalKind::Window => BimPortalKind::Window,
        WallPortalKind::Archway => BimPortalKind::Archway,
        WallPortalKind::Breach => BimPortalKind::Breach,
    }
}

const fn wire_portal_state(state: WallPortalState) -> BimPortalState {
    match state {
        WallPortalState::Open => BimPortalState::Open,
        WallPortalState::Closed => BimPortalState::Closed,
        WallPortalState::Locked => BimPortalState::Locked,
        WallPortalState::Barricaded => BimPortalState::Barricaded,
        WallPortalState::Destroyed => BimPortalState::Destroyed,
    }
}

fn wire_portal(portal: &StructurePortal) -> BimPortal {
    BimPortal {
        serial: portal.serial,
        wall: portal.wall,
        offset_q: portal.portal.offset_q,
        width_q: portal.portal.width_q,
        sill_mm: portal.portal.sill_mm,
        head_mm: portal.portal.head_mm,
        kind: wire_portal_kind(portal.portal.kind),
        state: wire_portal_state(portal.portal.state),
    }
}

/// Converts a live [`Structure`] into its `0xBF 0x4E5B` [`BimStructureMessage::Snapshot`].
#[must_use]
pub(crate) fn structure_snapshot_message(structure: &Structure) -> BimStructureMessage {
    BimStructureMessage::Snapshot {
        serial: structure.serial,
        facet: structure.facet.id(),
        origin_x: structure.root.origin.x,
        origin_y: structure.root.origin.y,
        origin_z: structure.root.origin.z,
        rotation: structure.root.rotation,
        cells: structure
            .cells
            .iter()
            .map(|it| BimCell {
                serial: it.serial,
                level: it.cell.level,
                min_q: it.cell.min_q,
                max_q: it.cell.max_q,
                floor_z_mm: it.cell.floor_z_mm,
                enclosure: wire_enclosure(it.cell.enclosure),
                playable: it.cell.playable,
                cutaway_group: it.cell.cutaway_group,
            })
            .collect(),
        walls: structure
            .walls
            .iter()
            .map(|it| BimWall {
                serial: it.serial,
                level: it.wall.level,
                p0_q: it.wall.p0_q,
                p1_q: it.wall.p1_q,
                thickness_mm: it.wall.thickness_mm,
                height_mm: it.wall.height_mm,
                assembly: it.wall.assembly,
                hp: it.wall.hp,
                max_hp: it.wall.max_hp,
            })
            .collect(),
        portals: structure.portals.iter().map(wire_portal).collect(),
    }
}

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
    let stairs = building.stairs.into_iter().map(|it| PlannedStair {
        key: it.key,
        name: it.id,
        from_cell: it.from_cell,
        to_cell: it.to_cell,
        link: VerticalLink {
            width_q: it.width_q,
            clear_height_mm: it.clear_height_mm,
            through: permeability(it.through),
        },
    });
    let plan = StructurePlan {
        blueprint: building.id,
        blueprint_hash: snapshot::hash(compiled)?,
        cells: cells.collect(),
        walls: walls.collect(),
        portals: portals.collect(),
        stairs: stairs.collect(),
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
    /// Raises every compiled building in [`crate::ShardConfig::structures`] that is not already
    /// standing at the same facet, origin, rotation and blueprint hash. Safe to call on restart
    /// after op-log recovery.
    pub(crate) fn raise_configured_structures(&mut self) {
        self.structures_booted = true;
        if self.config.structures.is_empty() {
            return;
        }
        let placements = self.config.structures.clone();
        let existing = self.world.structures();
        for placement in placements {
            let hash = match snapshot::hash(&placement.compiled) {
                Ok(hash) => hash,
                Err(err) => {
                    tracing::warn!(%err, "skipping invalid configured .dssbim structure");
                    continue;
                }
            };
            let already_standing = existing.iter().any(|s| {
                s.facet == placement.facet
                    && s.root.origin == placement.origin
                    && s.root.rotation == placement.rotation
                    && s.root.blueprint_hash == hash
            });
            if already_standing {
                continue;
            }
            match raise_building(
                &placement.compiled,
                placement.facet,
                placement.origin,
                placement.rotation,
            ) {
                Ok(command) => {
                    if let Err(why) = self.apply_command(command) {
                        tracing::warn!(?why, "failed to raise configured structure at boot");
                    }
                }
                Err(err) => {
                    tracing::warn!(%err, "failed to decode configured structure at boot");
                }
            }
        }
    }

    /// Opens or closes a BIM-lite [`WallPortal`] with a leaf (`Door` or `Window`) via a logged
    /// `SetWallPortal`, playing the swing sound to nearby sessions.
    pub(crate) async fn toggle_wall_portal(
        &mut self,
        session: Option<SessionId>,
        actor: Serial,
        portal: Serial,
        state: WallPortalState,
    ) -> bool {
        let next = match state {
            WallPortalState::Closed => WallPortalState::Open,
            WallPortalState::Open => WallPortalState::Closed,
            WallPortalState::Locked => {
                if let Some(session) = session {
                    self.tell(session, "That door is locked.").await;
                }
                return false;
            }
            WallPortalState::Barricaded => {
                if let Some(session) = session {
                    self.tell(session, "That way is barricaded.").await;
                }
                return false;
            }
            WallPortalState::Destroyed => return false,
        };
        if self
            .apply_command(GameCommand::SetWallPortal {
                portal,
                state: next,
            })
            .is_err()
        {
            return false;
        }
        if let Some(structure) = self
            .world
            .structures()
            .into_iter()
            .find(|s| s.portals.iter().any(|p| p.serial == portal))
        {
            self.broadcast_bim_message(BimStructureMessage::PortalState {
                structure: structure.serial,
                portal,
                state: wire_portal_state(next),
            })
            .await;
        }
        let sound = if next == WallPortalState::Open {
            PORTAL_OPEN_SOUND
        } else {
            PORTAL_CLOSE_SOUND
        };
        if let Ok(me) = self.world.mobile_snapshot(actor) {
            for mobile in self
                .world
                .mobiles_in_range(me.facet, me.pos, DEFAULT_AOI_RANGE)
            {
                if let Some(&near_session) = self.serial_to_session.get(&mobile) {
                    self.send_packet(near_session, ServerPacket::PlaySound { sound, pos: me.pos })
                        .await;
                }
            }
        }
        true
    }

    /// Deals `damage` to the BIM-lite wall directly ahead of `session`'s character. Returns `true`
    /// when a wall was struck.
    ///
    /// Not yet reachable from a client packet: buildings do not appear to clients (RFC-0065 §8),
    /// so only tests drive it until the first structure is on the map.
    #[cfg(test)]
    pub(crate) async fn strike_wall_ahead(&mut self, session: SessionId, damage: u32) -> bool {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return false;
        };
        if self.refuse_the_fallen(session).await {
            return false;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return false;
        };
        let (width, height) = me.facet.dimensions();
        let ahead = me.pos.stepped(me.direction, width, height);
        let Some(wall) = self.world.structure_wall_between(me.facet, me.pos, ahead) else {
            return false;
        };
        match self.apply_command(GameCommand::StrikeWall {
            wall: wall.serial,
            damage,
        }) {
            Ok(Some(_)) => {
                self.tell(session, "The wall gives way!").await;
                true
            }
            Ok(None) => {
                self.tell(session, "You strike the wall.").await;
                true
            }
            Err(_) => false,
        }
    }

    /// Repairs `amount` hit points of the BIM-lite wall directly ahead of `session`'s character.
    /// Returns `true` when the wall took repairs.
    ///
    /// Not yet reachable from a client packet: buildings do not appear to clients (RFC-0065 §8),
    /// so only tests drive it until the first structure is on the map.
    #[cfg(test)]
    pub(crate) async fn repair_wall_ahead(&mut self, session: SessionId, amount: u32) -> bool {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return false;
        };
        if self.refuse_the_fallen(session).await {
            return false;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return false;
        };
        let (width, height) = me.facet.dimensions();
        let ahead = me.pos.stepped(me.direction, width, height);
        let Some(wall) = self.world.structure_wall_between(me.facet, me.pos, ahead) else {
            return false;
        };
        if self
            .apply_command(GameCommand::RepairWall {
                wall: wall.serial,
                amount,
            })
            .is_ok()
        {
            self.tell(session, "You repair the wall.").await;
            true
        } else {
            false
        }
    }

    /// Sends snapshots of all buildings on `session`'s current facet (or every building if the
    /// session has not yet entered the world) when the client negotiated `bim_structures`.
    pub(crate) async fn send_structures_for_session(&mut self, session: SessionId) {
        let capable = self
            .sessions
            .get(&session)
            .is_some_and(|s| s.capabilities.contains(Capabilities::BIM_STRUCTURES));
        if !capable {
            return;
        }
        let facet = self
            .session_to_serial
            .get(&session)
            .and_then(|&serial| self.world.mobile_snapshot(serial).ok())
            .map(|snap| snap.facet);
        let packets: Vec<ServerPacket> = self
            .world
            .structures()
            .iter()
            .filter(|s| facet.is_none_or(|f| s.facet == f))
            .map(|s| ServerPacket::BimStructures(structure_snapshot_message(s)))
            .collect();
        for packet in packets {
            self.send_packet(session, packet).await;
        }
    }

    /// Broadcasts a `0xBF 0x4E5B` delta to every connected session that negotiated
    /// `bim_structures`.
    pub(crate) async fn broadcast_bim_message(&mut self, message: BimStructureMessage) {
        let sessions: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.capabilities.contains(Capabilities::BIM_STRUCTURES))
            .map(|(&id, _)| id)
            .collect();
        for session in sessions {
            self.send_packet(session, ServerPacket::BimStructures(message.clone()))
                .await;
        }
    }

    /// Raises configured buildings if not yet done, steps active smoke/heat/fire simulation
    /// (zero writes when all rooms are quiet), and settles enclosure after any wall breach or
    /// repair.
    pub(crate) fn run_structures(&mut self) {
        if !self.structures_booted {
            self.raise_configured_structures();
        }
        if self.world.has_active_atmosphere() {
            let _ = self.apply_command(GameCommand::StepStructureAtmosphere);
            for (mobile, damage) in self.world.structure_atmosphere_hazards() {
                let _ = self.world.apply_atmosphere_hazard_damage(mobile, damage);
            }
        }
        if self.world.air_is_unsettled() {
            let _ = self.apply_command(GameCommand::SettleAir);
        }
    }
}
