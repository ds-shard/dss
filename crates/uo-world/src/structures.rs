//! Buildings of rooms on the shard (RFC-0065 §4): a compiled blueprint becomes the command that
//! raises it, and the rooms whose walls broke find out how far they are still shut off.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use dss_bim_compiler::{
    Blueprint, Enclosure as BuiltEnclosure, Library, PortalKind, PortalState, Transmission,
    snapshot::{self, SnapshotError},
};
use uo_ecsr::{
    BoundarySegment, Enclosure, GameCommand, Permeability, PlannedCell, PlannedPortal,
    PlannedStair, PlannedWall, SpaceCell, Structure, StructurePlan, StructurePortal, TILE_Q,
    VerticalLink, WallPortal, WallPortalKind, WallPortalState,
};
use uo_net::SessionId;
use uo_protocol::{
    BimCell, BimCellAtmosphere, BimEnclosure, BimPortal, BimPortalKind, BimPortalState, BimStair,
    BimStructureMessage, BimWall, ServerPacket,
};
use uo_types::{Capabilities, Facet, Point3D, Serial, TileRect};

use crate::DEFAULT_AOI_RANGE;
use crate::state::ShardState;

/// Sound effects when a BIM-lite door or shutter swings open or shut.
const PORTAL_OPEN_SOUND: u16 = 0x00EA;
const PORTAL_CLOSE_SOUND: u16 = 0x00F1;

/// Compiles a blueprint TOML file (`blueprints/buildings/<id>.toml`) with its default parameters
/// and `seed` into `.dssbim` bytes for [`crate::StructurePlacement`]. The library is the nearest
/// directory above the file that has a `projection.toml`.
///
/// # Errors
/// The file cannot be read, has no library above it, does not parse, or its findings refuse it.
pub fn compile_blueprint(path: &Path, seed: u64) -> Result<Vec<u8>, String> {
    let named = path.display();
    let text = std::fs::read_to_string(path).map_err(|err| format!("{named}: {err}"))?;
    let source = Blueprint::parse(&text).map_err(|err| format!("{named}: {err}"))?;
    let directory = path
        .canonicalize()
        .map_err(|err| format!("{named}: {err}"))?
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("projection.toml").is_file())
        .ok_or_else(|| format!("{named}: no projection.toml above it"))?
        .to_path_buf();
    let library = Library::open(&directory)?;
    let compiled = library.compile(&source, &BTreeMap::new(), seed)?;
    let building = compiled.sound().map_err(|findings| {
        let lines: Vec<_> = findings.iter().map(ToString::to_string).collect();
        format!("{named} is wrong:\n{}", lines.join("\n"))
    })?;
    Ok(snapshot::encode(&building))
}

/// The tiles a compiled `.dssbim` occupies when raised at `origin`, turned `rotation` quarters
/// clockwise.
///
/// # Errors
/// The bytes are not a snapshot, the rotation is not `0..=3`, or the turned plan reaches off the
/// map's unsigned tiles.
pub fn structure_footprint(
    compiled: &[u8],
    origin: Point3D,
    rotation: u8,
) -> Result<TileRect, String> {
    if rotation > 3 {
        return Err(format!("{rotation} is no number of quarter turns"));
    }
    let building = snapshot::decode(compiled).map_err(|err| err.to_string())?;
    let corner = [i32::from(origin.x) * TILE_Q, i32::from(origin.y) * TILE_Q];
    let turn = |[x, y]: [i32; 2]| match rotation {
        0 => [corner[0] + x, corner[1] + y],
        1 => [corner[0] - y, corner[1] + x],
        2 => [corner[0] - x, corner[1] - y],
        _ => [corner[0] + y, corner[1] - x],
    };
    let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
    for cell in &building.cells {
        let a = turn(cell.min_q);
        let b = turn(cell.max_q);
        let min = [a[0].min(b[0]), a[1].min(b[1])];
        let max = [a[0].max(b[0]), a[1].max(b[1])];
        low = [low[0].min(min[0]), low[1].min(min[1])];
        high = [high[0].max(max[0]), high[1].max(max[1])];
    }
    let ([Ok(west), Ok(north)], [Ok(east), Ok(south)]) = (
        low.map(|it| u16::try_from(it.div_euclid(TILE_Q))),
        high.map(|it| u16::try_from((it - 1).div_euclid(TILE_Q))),
    ) else {
        return Err("some of it lies off the map".to_owned());
    };
    Ok(TileRect::new(west, north, east, south))
}

/// The id of the blueprint compiled `.dssbim` bytes came from, when they decode.
#[must_use]
pub fn structure_name(compiled: &[u8]) -> Option<String> {
    snapshot::decode(compiled).ok().map(|it| it.id)
}

/// AOI radius (in tiles from building footprint) at which a building enters a client's stream.
pub(crate) const BIM_AOI_ENTER_TILES: u16 = 36;
/// Hysteresis radius (in tiles) beyond which a streamed building is evicted (`StructureRemoved`).
pub(crate) const BIM_AOI_LEAVE_TILES: u16 = BIM_AOI_ENTER_TILES + 8;

/// Returns `true` when `pos` lies within `radius` tiles (Chebyshev) of `footprint`.
#[must_use]
pub(crate) const fn footprint_within_tiles(footprint: TileRect, pos: Point3D, radius: u16) -> bool {
    let west = footprint.min_x.saturating_sub(radius);
    let north = footprint.min_y.saturating_sub(radius);
    let east = footprint.max_x.saturating_add(radius);
    let south = footprint.max_y.saturating_add(radius);
    pos.x >= west && pos.x <= east && pos.y >= north && pos.y <= south
}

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

/// Converts a multi-storey [`Structure`]'s vertical stair links into a `0xBF 0x4E5B`
/// [`BimStructureMessage::StairsSync`], returning `None` when the building has no stairs.
#[must_use]
pub(crate) fn structure_stairs_message(structure: &Structure) -> Option<BimStructureMessage> {
    let stairs: Vec<BimStair> = structure
        .stairs
        .iter()
        .filter_map(|it| {
            let from_cell = *it.cells.first()?;
            let to_cell = *it.cells.get(1)?;
            Some(BimStair {
                serial: it.serial,
                from_cell,
                to_cell,
                width_q: it.link.width_q,
                clear_height_mm: it.link.clear_height_mm,
            })
        })
        .collect();
    if stairs.is_empty() {
        None
    } else {
        Some(BimStructureMessage::StairsSync {
            structure: structure.serial,
            stairs,
        })
    }
}

/// Converts any non-ambient room smoke/heat on [`Structure`] into a `0xBF 0x4E5B`
/// [`BimStructureMessage::CellAtmosphere`], returning `None` when all rooms are quiet.
#[must_use]
pub(crate) fn structure_atmosphere_message(structure: &Structure) -> Option<BimStructureMessage> {
    let cells: Vec<BimCellAtmosphere> = structure
        .cells
        .iter()
        .filter(|it| !it.atmosphere.is_ambient())
        .map(|it| BimCellAtmosphere {
            cell: it.serial,
            smoke: it.atmosphere.smoke,
            heat_milli_c: it.atmosphere.heat_milli_c,
        })
        .collect();
    if cells.is_empty() {
        None
    } else {
        Some(BimStructureMessage::CellAtmosphere {
            structure: structure.serial,
            cells,
        })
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
    /// Raises every compiled building in [`crate::ShardConfig::structures`] — and, when
    /// [`crate::ShardConfig::rafdonia_bim_structures`] is enabled with a loaded Rafdonia terrain,
    /// every Rafdonia city building on [`Facet::Felucca`] — that is not already standing at the
    /// same facet, origin, rotation and blueprint hash. Safe to call on restart after op-log
    /// recovery.
    pub(crate) fn raise_configured_structures(&mut self) {
        self.structures_booted = true;
        if !self.config.structures.is_empty() {
            let placements = self.config.structures.clone();
            let existing = self.world.structures();
            for placement in placements {
                let name = match snapshot::decode(&placement.compiled) {
                    Ok(building) => building.id,
                    Err(err) => {
                        tracing::warn!(
                            %err,
                            facet = ?placement.facet,
                            x = placement.origin.x,
                            y = placement.origin.y,
                            z = placement.origin.z,
                            rotation = placement.rotation,
                            "skipping invalid configured .dssbim structure"
                        );
                        continue;
                    }
                };
                let hash = match snapshot::hash(&placement.compiled) {
                    Ok(hash) => hash,
                    Err(err) => {
                        tracing::warn!(%err, %name, "skipping invalid configured .dssbim structure");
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
                        if let GameCommand::RaiseStructure {
                            facet,
                            origin,
                            rotation,
                            plan,
                        } = &command
                            && let Err(why) =
                                self.world.check_structure(*facet, *origin, *rotation, plan)
                        {
                            tracing::warn!(
                                blueprint = %name,
                                facet = ?placement.facet,
                                x = placement.origin.x,
                                y = placement.origin.y,
                                z = placement.origin.z,
                                rotation = placement.rotation,
                                %why,
                                "configured building does not fit here and was not raised"
                            );
                            continue;
                        }
                        if let Err(why) = self.apply_command(command) {
                            tracing::warn!(
                                blueprint = %name,
                                facet = ?placement.facet,
                                x = placement.origin.x,
                                y = placement.origin.y,
                                z = placement.origin.z,
                                rotation = placement.rotation,
                                ?why,
                                "failed to raise configured structure at boot"
                            );
                        }
                    }
                    Err(err) => {
                        tracing::warn!(%err, blueprint = %name, "failed to decode configured structure at boot");
                    }
                }
            }
        }

        if self.config.rafdonia_bim_structures
            && let Some(terrain) = self.config.rafdonia.clone()
        {
            let existing = self.world.structures();
            let mut raised: usize = 0;
            let mut skipped: usize = 0;
            for (idx, building) in terrain.buildings().iter().enumerate() {
                let Some(converted) =
                    crate::rafdonia_structures::convert_rafdonia_building(idx, building)
                else {
                    skipped += 1;
                    continue;
                };
                let already_standing = existing.iter().any(|s| {
                    s.facet == Facet::Felucca
                        && s.root.origin == converted.origin
                        && s.root.rotation == 0
                        && s.root.blueprint_hash == converted.plan.blueprint_hash
                });
                if already_standing {
                    continue;
                }
                let cmd = GameCommand::RaiseStructure {
                    facet: Facet::Felucca,
                    origin: converted.origin,
                    rotation: 0,
                    plan: converted.plan,
                };
                match self.apply_command(cmd) {
                    Ok(Some(_)) => raised += 1,
                    Ok(None) | Err(_) => skipped += 1,
                }
            }
            if raised > 0 {
                tracing::info!(
                    raised,
                    skipped,
                    "raised Rafdonia city buildings as BIM-lite structures at boot"
                );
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
        if let Some(structure_serial) = self.world.structure_serial_of_part(portal) {
            self.broadcast_bim_for_structure(
                structure_serial,
                BimStructureMessage::PortalState {
                    structure: structure_serial,
                    portal,
                    state: wire_portal_state(next),
                },
            )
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
            self.look_again(me.facet, me.pos).await;
        }
        true
    }

    /// Handles a `0x06` double-click targeting a BIM-lite [`WallPortal`] serial directly.
    /// Returns `true` when `portal_serial` belongs to a BIM-lite portal (even if out of reach).
    pub(crate) async fn use_wall_portal_by_serial(
        &mut self,
        session: SessionId,
        portal_serial: Serial,
    ) -> bool {
        let Some(structure_serial) = self.world.structure_serial_of_part(portal_serial) else {
            return false;
        };
        let Some(structure) = self.world.structure(structure_serial) else {
            return false;
        };
        let Some(portal) = structure.portals.iter().find(|p| p.serial == portal_serial) else {
            return false;
        };
        if !portal.portal.kind.has_leaf() {
            return false;
        }
        let Some(&own) = self.session_to_serial.get(&session) else {
            return true;
        };
        if self.refuse_the_fallen(session).await {
            return true;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return true;
        };
        if me.facet != structure.facet
            || !footprint_within_tiles(structure.root.footprint, me.pos, 2)
        {
            self.tell(session, "You are too far away to do that.").await;
            return true;
        }
        let state = portal.portal.state;
        self.toggle_wall_portal(Some(session), own, portal_serial, state)
            .await;
        true
    }

    /// Moves `mobile` up or down a BIM-lite [`VerticalLink`] stair from its current room via a
    /// logged `GameCommand::Teleport`. Returns `true` when the mobile transitioned storeys.
    pub(crate) fn step_stair_for_mobile(&mut self, mobile: Serial) -> bool {
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return false;
        };
        let stairs = self.world.structure_stairs_at(me.facet, me.pos);
        let Some(&(_target_cell, target_pos)) = stairs.first() else {
            return false;
        };
        self.apply_command(GameCommand::Teleport {
            mobile,
            facet: me.facet,
            to: target_pos,
        })
        .is_ok()
    }

    /// Climbs or descends a BIM-lite stairwell at `session`'s player position.
    pub(crate) async fn use_stair_ahead(&mut self, session: SessionId) -> bool {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return false;
        };
        if self.refuse_the_fallen(session).await {
            return false;
        }
        if self.step_stair_for_mobile(own) {
            if let Ok(me) = self.world.mobile_snapshot(own) {
                self.send_packet(
                    session,
                    ServerPacket::PlaySound {
                        sound: PORTAL_OPEN_SOUND,
                        pos: me.pos,
                    },
                )
                .await;
            }
            true
        } else {
            false
        }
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
        let outcome = self.apply_command(GameCommand::StrikeWall {
            wall: wall.serial,
            damage,
        });
        match outcome {
            Ok(breach_serial) => {
                if let Some(structure) = self
                    .world
                    .structure_serial_of_part(wall.serial)
                    .and_then(|s| self.world.structure(s))
                {
                    let wall_hp = structure
                        .walls
                        .iter()
                        .find(|w| w.serial == wall.serial)
                        .map_or(0, |w| w.wall.hp);
                    let breach = breach_serial.and_then(|bs| {
                        structure
                            .portals
                            .iter()
                            .find(|p| p.serial == bs)
                            .map(wire_portal)
                    });
                    self.broadcast_bim_for_structure(
                        structure.serial,
                        BimStructureMessage::WallBreach {
                            structure: structure.serial,
                            wall: wall.serial,
                            wall_hp,
                            breach,
                        },
                    )
                    .await;
                }
                if breach_serial.is_some() {
                    self.tell(session, "The wall gives way!").await;
                } else {
                    self.tell(session, "You strike the wall.").await;
                }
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
        let structure_serial = self.world.structure_serial_of_part(wall.serial);
        let breaches_before: BTreeSet<Serial> = structure_serial
            .and_then(|s| self.world.structure(s))
            .map(|s| {
                s.portals
                    .iter()
                    .filter(|p| p.wall == wall.serial && p.portal.kind == WallPortalKind::Breach)
                    .map(|p| p.serial)
                    .collect()
            })
            .unwrap_or_default();
        if self
            .apply_command(GameCommand::RepairWall {
                wall: wall.serial,
                amount,
            })
            .is_ok()
        {
            if let Some(structure) = structure_serial.and_then(|s| self.world.structure(s)) {
                let wall_hp = structure
                    .walls
                    .iter()
                    .find(|w| w.serial == wall.serial)
                    .map_or(0, |w| w.wall.hp);
                let breaches_after: BTreeSet<Serial> = structure
                    .portals
                    .iter()
                    .filter(|p| p.wall == wall.serial && p.portal.kind == WallPortalKind::Breach)
                    .map(|p| p.serial)
                    .collect();
                let removed_breaches: Vec<Serial> = breaches_before
                    .difference(&breaches_after)
                    .copied()
                    .collect();
                self.broadcast_bim_for_structure(
                    structure.serial,
                    BimStructureMessage::WallRepaired {
                        structure: structure.serial,
                        wall: wall.serial,
                        wall_hp,
                        removed_breaches,
                    },
                )
                .await;
            }
            self.tell(session, "You repair the wall.").await;
            true
        } else {
            false
        }
    }

    /// Synchronizes `session`'s streamed BIM-lite buildings against its current facet and AOI
    /// (`BIM_AOI_ENTER_TILES` enter / `BIM_AOI_LEAVE_TILES` leave hysteresis). Sends `Snapshot` +
    /// `StairsSync` + active `CellAtmosphere` on enter, and `StructureRemoved` on leave.
    pub(crate) async fn sync_session_bim_aoi(&mut self, session: SessionId) {
        let Some(known) = self.sessions.get(&session).and_then(|s| {
            s.capabilities
                .contains(Capabilities::BIM_STRUCTURES)
                .then(|| s.known_bim_structures.clone())
        }) else {
            return;
        };
        let Some(me) = self
            .session_to_serial
            .get(&session)
            .and_then(|&serial| self.world.mobile_snapshot(serial).ok())
        else {
            return;
        };

        let leave_rect = TileRect::new(
            me.pos.x.saturating_sub(BIM_AOI_LEAVE_TILES),
            me.pos.y.saturating_sub(BIM_AOI_LEAVE_TILES),
            me.pos.x.saturating_add(BIM_AOI_LEAVE_TILES),
            me.pos.y.saturating_add(BIM_AOI_LEAVE_TILES),
        );
        let mut next_known = BTreeSet::new();
        let mut packets: Vec<ServerPacket> = Vec::new();
        for (serial, footprint) in self
            .world
            .structure_footprints_in_rect(me.facet, leave_rect)
        {
            let was_known = known.contains(&serial);
            let radius = if was_known {
                BIM_AOI_LEAVE_TILES
            } else {
                BIM_AOI_ENTER_TILES
            };
            if !footprint_within_tiles(footprint, me.pos, radius) {
                continue;
            }
            next_known.insert(serial);
            if !was_known && let Some(structure) = self.world.structure(serial) {
                packets.push(ServerPacket::BimStructures(structure_snapshot_message(
                    &structure,
                )));
                if let Some(stairs) = structure_stairs_message(&structure) {
                    packets.push(ServerPacket::BimStructures(stairs));
                }
                if let Some(atmo) = structure_atmosphere_message(&structure) {
                    packets.push(ServerPacket::BimStructures(atmo));
                }
            }
        }
        for &removed in known.difference(&next_known) {
            packets.push(ServerPacket::BimStructures(
                BimStructureMessage::StructureRemoved { serial: removed },
            ));
        }
        if let Some(state) = self.sessions.get_mut(&session) {
            state.known_bim_structures = next_known;
        }
        for packet in packets {
            self.send_packet(session, packet).await;
        }
    }

    /// Initial BIM-lite sync when a session negotiates `Capabilities::BIM_STRUCTURES`.
    pub(crate) async fn send_structures_for_session(&mut self, session: SessionId) {
        self.sync_session_bim_aoi(session).await;
    }

    /// Broadcasts a `0xBF 0x4E5B` delta only to sessions currently watching `structure` in AOI.
    pub(crate) async fn broadcast_bim_for_structure(
        &mut self,
        structure: Serial,
        message: BimStructureMessage,
    ) {
        let sessions: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                s.capabilities.contains(Capabilities::BIM_STRUCTURES)
                    && s.known_bim_structures.contains(&structure)
            })
            .map(|(&id, _)| id)
            .collect();
        for session in sessions {
            self.send_packet(session, ServerPacket::BimStructures(message.clone()))
                .await;
        }
    }

    /// Per-tick AOI sync and active smoke/heat streaming for `BIM_STRUCTURES`-capable sessions.
    /// Returns immediately with zero work when no capable session is connected.
    pub(crate) async fn sync_bim_sessions(&mut self) {
        let sessions: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.capabilities.contains(Capabilities::BIM_STRUCTURES))
            .map(|(&id, _)| id)
            .collect();
        if sessions.is_empty() {
            return;
        }
        for session in sessions {
            self.sync_session_bim_aoi(session).await;
        }
        if self.world.has_active_atmosphere() {
            let active_serials = self.world.active_atmosphere_structure_serials();
            for serial in active_serials {
                let any_watcher = self.sessions.values().any(|s| {
                    s.capabilities.contains(Capabilities::BIM_STRUCTURES)
                        && s.known_bim_structures.contains(&serial)
                });
                if !any_watcher {
                    continue;
                }
                if let Some(structure) = self.world.structure(serial)
                    && let Some(msg) = structure_atmosphere_message(&structure)
                {
                    self.broadcast_bim_for_structure(serial, msg).await;
                }
            }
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
                let _ = self.apply_command(GameCommand::ApplyAtmosphereHazard { mobile, damage });
            }
        }
        if self.world.air_is_unsettled() {
            let _ = self.apply_command(GameCommand::SettleAir);
        }
    }
}
