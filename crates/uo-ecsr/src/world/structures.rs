//! Buildings of rooms in the world (RFC-0065 §4): raising one from its compiled plan, working its
//! doors, breaking its walls, and what its graph of rooms and portals lets through.

use std::collections::{BTreeMap, BTreeSet};

use uo_types::TileRect;

use super::*;
use crate::components::{
    AMBIENT_HEAT_MILLI_C, AirtightDirty, BlueprintKey, BoundarySegment, BoundedBy, CellAtmosphere,
    Connects, Enclosure, HostedIn, IGNITION_HEAT_MILLI_C, PartOfStructure, Permeability,
    PlannedPortal, SpaceCell, Structure, StructureCell, StructurePlan, StructurePortal,
    StructureRoot, StructureStair, StructureWall, TILE_Q, WallPortal, WallPortalKind,
    WallPortalState,
};

/// No plan reaches farther from its origin than this, in quanta: past any facet, and far from
/// where whole numbers run out.
const REACH_Q: i32 = 1 << 16;
/// The narrowest and the widest hole a broken wall gets, in quanta.
const BREACH_Q: (u16, u16) = (4, 6);
/// How high the hole reaches, in millimetres.
const BREACH_HEAD_MM: u16 = 2_000;
/// How far air moves through a clear hole in one step of [`Structure::spread_gas`], in decimetres.
const DRAUGHT_DM: u64 = 5;
/// Lower bound on simulated room temperature (`-50.000 °C`).
const MIN_HEAT_MILLI_C: i32 = -50_000;
/// Upper bound on simulated room temperature (`1_000.000 °C`).
const MAX_HEAT_MILLI_C: i32 = 1_000_000;
/// Temperature cap reached by self-sustaining wall combustion (`600.000 °C`).
const FIRE_HEAT_CAP_MILLI_C: i32 = 600_000;

/// Registers how the relations of a building are stored. A building's parts lie together; the
/// graph between them splits no table.
pub(super) fn register_components(world: &World) {
    world.component::<PartOfStructure>().add(flecs::Exclusive);
    world.component::<BoundedBy>().add(flecs::DontFragment);
    world
        .component::<HostedIn>()
        .add(flecs::Exclusive)
        .add(flecs::DontFragment);
    world.component::<Connects>().add(flecs::DontFragment);
}

/// The plan turned and moved to where it goes up.
struct Placed {
    footprint: TileRect,
    cells: Vec<SpaceCell>,
    walls: Vec<BoundarySegment>,
    portals: Vec<WallPortal>,
}

impl EcsrWorld {
    /// Raises the building of `plan` on `facet`, its origin at the north-west corner of the tile
    /// `origin` and turned `rotation` quarters clockwise about it. Yields the building.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when the plan does not hold together, or another building or a
    /// [`Door`] is in the way; [`EcsrError::OutOfFacet`] when some of it lies off the facet: both before
    /// anything changes. Or the social serial space is full.
    pub fn raise_structure(
        &mut self,
        facet: Facet,
        origin: Point3D,
        rotation: u8,
        plan: &StructurePlan,
    ) -> Result<Serial, EcsrError> {
        check(plan).map_err(EcsrError::Structure)?;
        let placed = place(origin, rotation, plan).map_err(EcsrError::Structure)?;
        let footprint = placed.footprint;
        let far = Point3D::new(footprint.max_x, footprint.max_y, 0);
        let ground = self.facet_entity(facet, far)?;
        let mut in_the_way = Vec::new();
        self.queries
            .structures
            .each_entity(|entity, (serial, root)| {
                if overlap(root.footprint, footprint)
                    && self.facet_of_entity(entity.id()) == Some(facet)
                {
                    in_the_way.push(serial.0);
                }
            });
        if let Some(other) = in_the_way.into_iter().min() {
            let why = format!("the building {other} stands there");
            return Err(EcsrError::Structure(why));
        }
        // One doorway, one state: where a leaf of the city hangs, that leaf is the door.
        let doors = self.doors(facet);
        if let Some((leaf, _)) = doors
            .iter()
            .find(|(_, door)| footprint.contains(door.at.x, door.at.y))
        {
            let why = format!("the door {leaf} of another building hangs there");
            return Err(EcsrError::Structure(why));
        }

        let building = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(building, None);
        self.name_part(building, id, &plan.blueprint);
        let root = StructureRoot {
            blueprint_hash: plan.blueprint_hash,
            origin,
            rotation,
            footprint,
        };
        self.set_component(building, id, SnapshotComponent::StructureRoot(root));
        self.relate(building, id, RelationKind::InFacet, ground);

        let mut walls = Vec::with_capacity(plan.walls.len());
        for (planned, wall) in plan.walls.iter().zip(placed.walls) {
            let part = SnapshotComponent::BoundarySegment(wall);
            walls.push(self.build(id, Some(planned.key), part)?.1);
        }
        let mut cells = Vec::with_capacity(plan.cells.len());
        for (nth, (planned, cell)) in plan.cells.iter().zip(placed.cells).enumerate() {
            let part = SnapshotComponent::SpaceCell(cell);
            let (serial, cell) = self.build(id, Some(planned.key), part)?;
            self.name_part(serial, cell, &planned.name);
            for (planned, &wall) in plan.walls.iter().zip(&walls) {
                if planned.cells.iter().any(|&it| usize::from(it) == nth) {
                    self.relate(serial, cell, RelationKind::BoundedBy, wall);
                }
            }
            cells.push(cell);
        }
        for (planned, portal) in plan.portals.iter().zip(placed.portals) {
            let part = SnapshotComponent::WallPortal(portal);
            let (serial, portal) = self.build(id, Some(planned.key), part)?;
            self.name_part(serial, portal, &planned.name);
            let wall = usize::from(planned.wall);
            if let Some(&wall) = walls.get(wall) {
                self.relate(serial, portal, RelationKind::HostedIn, wall);
            }
            for &cell in plan.walls.get(wall).iter().flat_map(|it| &it.cells) {
                if let Some(&cell) = cells.get(usize::from(cell)) {
                    self.relate(serial, portal, RelationKind::Connects, cell);
                }
            }
        }
        for planned in &plan.stairs {
            let part = SnapshotComponent::VerticalLink(planned.link);
            let (serial, stair) = self.build(id, Some(planned.key), part)?;
            self.name_part(serial, stair, &planned.name);
            for cell_idx in [planned.from_cell, planned.to_cell] {
                if let Some(&cell) = cells.get(usize::from(cell_idx)) {
                    self.relate(serial, stair, RelationKind::Connects, cell);
                }
            }
        }
        Ok(building)
    }

    /// Spawns a part of `building`.
    fn build(
        &mut self,
        building: Entity,
        key: Option<u64>,
        part: SnapshotComponent,
    ) -> Result<(Serial, Entity), EcsrError> {
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        if let Some(key) = key {
            let key = SnapshotComponent::BlueprintKey(BlueprintKey(key));
            self.set_component(serial, id, key);
        }
        self.set_component(serial, id, part);
        self.relate(serial, id, RelationKind::PartOfStructure, building);
        Ok((serial, id))
    }

    fn name_part(&mut self, serial: Serial, id: Entity, name: &str) {
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.to_string())));
    }

    /// Opens, shuts, locks or bars a door or a window. Nothing else of the building changes: what
    /// the portal lets through follows from how it stands.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when `portal` is no way through a wall, stands like that already,
    /// is destroyed, or has no leaf to shut.
    pub fn set_wall_portal(
        &mut self,
        portal: Serial,
        state: WallPortalState,
    ) -> Result<(), EcsrError> {
        let id = self.lookup_id(portal)?;
        let mut it = self
            .world
            .entity_from_id(id)
            .try_get::<&WallPortal>(|it| *it)
            .ok_or_else(|| refused(format!("{portal} is no way through a wall")))?;
        let why = if it.state == state {
            Some(format!("{portal} is {} already", state.as_str()))
        } else if [it.state, state].contains(&WallPortalState::Destroyed) {
            Some("only a wall that falls destroys what is in it, and for good".to_owned())
        } else if !it.kind.has_leaf()
            && matches!(state, WallPortalState::Closed | WallPortalState::Locked)
        {
            Some(format!("no {} has a leaf to shut", it.kind.as_str()))
        } else {
            None
        };
        if let Some(why) = why {
            return Err(refused(why));
        }
        it.state = state;
        self.set_component(portal, id, SnapshotComponent::WallPortal(it));
        Ok(())
    }

    /// A wall takes `damage`. With nothing left it is broken through: a [`WallPortalKind::Breach`]
    /// opens in its widest stretch between portals, or, where a person fits through none, its
    /// portals fall with it. Yields the breach, if there is one.
    ///
    /// The rooms on both sides are marked [`AirtightDirty`], for [`Self::settle_air`].
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when `wall` is no wall, is broken through already, or takes no
    /// damage at all. Or the social serial space is full.
    pub fn strike_wall(&mut self, wall: Serial, damage: u32) -> Result<Option<Serial>, EcsrError> {
        let id = self.lookup_id(wall)?;
        let view = self.world.entity_from_id(id);
        let mut it = view
            .try_get::<&BoundarySegment>(|it| *it)
            .ok_or_else(|| refused(format!("{wall} is no wall")))?;
        let building = view
            .target(PartOfStructure::id(), 0)
            .map(|building| building.id())
            .ok_or_else(|| refused(format!("{wall} is part of no building")))?;
        if it.hp == 0 {
            return Err(refused(format!("{wall} is broken through already")));
        }
        if damage == 0 {
            return Err(refused("no damage at all".to_owned()));
        }
        it.hp = it.hp.saturating_sub(damage);
        if it.hp > 0 {
            self.set_component(wall, id, SnapshotComponent::BoundarySegment(it));
            return Ok(None);
        }

        let hosted = self.hosted_in(building, id);
        let hole = hole_in(&it, hosted.iter().map(|(_, _, portal)| portal));
        let breach = match hole {
            Some(hole) => {
                let part = SnapshotComponent::WallPortal(hole);
                Some(self.build(building, None, part)?)
            }
            None => None,
        };
        self.set_component(wall, id, SnapshotComponent::BoundarySegment(it));
        if let Some((serial, breach)) = breach {
            self.name_part(serial, breach, WallPortalKind::Breach.as_str());
            self.relate(serial, breach, RelationKind::HostedIn, id);
        } else {
            for (serial, portal, mut it) in hosted {
                if it.state != WallPortalState::Destroyed {
                    it.state = WallPortalState::Destroyed;
                    self.set_component(serial, portal, SnapshotComponent::WallPortal(it));
                }
            }
        }
        for (serial, cell) in self.bounded_by(building, id) {
            if let Some((breach, breach_id)) = breach {
                self.relate(breach, breach_id, RelationKind::Connects, cell);
            }
            let dirty = SnapshotComponent::AirtightDirty(AirtightDirty);
            self.set_component(serial, cell, dirty);
        }
        Ok(breach.map(|(serial, _)| serial))
    }

    /// Restores `amount` hit points to `wall`, up to its `max_hp`. When a wall that had been
    /// broken through is made whole again, any [`WallPortalKind::Breach`] in it is removed,
    /// portals that fell with it return to service (shut if they have a leaf, open otherwise), and
    /// the rooms beside it are marked [`AirtightDirty`] for [`Self::settle_air`].
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when `wall` is no wall, belongs to no building, is whole already,
    /// or `amount` is zero.
    pub fn repair_wall(&mut self, wall: Serial, amount: u32) -> Result<(), EcsrError> {
        let id = self.lookup_id(wall)?;
        let view = self.world.entity_from_id(id);
        let mut it = view
            .try_get::<&BoundarySegment>(|it| *it)
            .ok_or_else(|| refused(format!("{wall} is no wall")))?;
        let building = view
            .target(PartOfStructure::id(), 0)
            .map(|building| building.id())
            .ok_or_else(|| refused(format!("{wall} is part of no building")))?;
        if amount == 0 {
            return Err(refused("no repair at all".to_owned()));
        }
        if it.hp >= it.max_hp {
            return Err(refused(format!("{wall} is whole already")));
        }
        it.hp = it.hp.saturating_add(amount).min(it.max_hp);
        self.set_component(wall, id, SnapshotComponent::BoundarySegment(it));

        if it.hp == it.max_hp {
            let mut sealed_any = false;
            for (serial, portal_id, mut portal) in self.hosted_in(building, id) {
                if portal.kind == WallPortalKind::Breach {
                    self.despawn(serial)?;
                    sealed_any = true;
                } else if portal.state == WallPortalState::Destroyed {
                    portal.state = if portal.kind.has_leaf() {
                        WallPortalState::Closed
                    } else {
                        WallPortalState::Open
                    };
                    self.set_component(serial, portal_id, SnapshotComponent::WallPortal(portal));
                    sealed_any = true;
                }
            }
            if sealed_any {
                for (serial, cell) in self.bounded_by(building, id) {
                    let dirty = SnapshotComponent::AirtightDirty(AirtightDirty);
                    self.set_component(serial, cell, dirty);
                }
            }
        }
        Ok(())
    }

    /// Demolishes `structure` and every portal, wall and cell belonging to it, freeing its
    /// footprint for another building.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when `structure` is no building.
    pub fn demolish_structure(&mut self, structure: Serial) -> Result<(), EcsrError> {
        let Some(built) = self.structure(structure) else {
            return Err(refused(format!("{structure} is no building")));
        };
        for stair in built.stairs {
            self.despawn(stair.serial)?;
        }
        for portal in built.portals {
            self.despawn(portal.serial)?;
        }
        for wall in built.walls {
            self.despawn(wall.serial)?;
        }
        for cell in built.cells {
            self.despawn(cell.serial)?;
        }
        self.despawn(structure)
    }

    /// The portals in `wall`, by serial.
    fn hosted_in(&self, building: Entity, wall: Entity) -> Vec<(Serial, Entity, WallPortal)> {
        let mut hosted = Vec::new();
        self.queries.portals_of.each(building, |(serial, portal)| {
            hosted.push((serial.0, *portal))
        });
        hosted.sort_unstable_by_key(|&(serial, _)| serial);
        let find = |(serial, portal)| {
            let id = self.lookup_id(serial).ok()?;
            let view = self.world.entity_from_id(id);
            view.has((HostedIn::id(), wall))
                .then_some((serial, id, portal))
        };
        hosted.into_iter().filter_map(find).collect()
    }

    /// The cells that `wall` bounds, by serial.
    fn bounded_by(&self, building: Entity, wall: Entity) -> Vec<(Serial, Entity)> {
        let mut cells = Vec::new();
        self.queries
            .cells_of
            .each(building, |(serial, _)| cells.push(serial.0));
        cells.sort_unstable();
        let find = |serial| {
            let id = self.lookup_id(serial).ok()?;
            let view = self.world.entity_from_id(id);
            view.has((BoundedBy::id(), wall)).then_some((serial, id))
        };
        cells.into_iter().filter_map(find).collect()
    }

    /// Whether the walls of some room changed since [`Self::settle_air`].
    #[must_use]
    pub fn air_is_unsettled(&self) -> bool {
        self.queries.dirty_cells.is_true()
    }

    /// Finds out anew how far the rooms of every building with an [`AirtightDirty`] one are shut
    /// off: an indoor room with a hole to outside, or to a room that is no longer indoors, takes
    /// the weather in.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when no room's walls changed.
    pub fn settle_air(&mut self) -> Result<(), EcsrError> {
        let mut dirty = Vec::new();
        self.queries.dirty_cells.each(|serial| dirty.push(serial.0));
        if dirty.is_empty() {
            return Err(refused("the walls of no room changed".to_owned()));
        }
        dirty.sort_unstable();
        let mut buildings = BTreeSet::new();
        for serial in dirty {
            let id = self.lookup_id(serial)?;
            let view = self.world.entity_from_id(id);
            let building = view.target(PartOfStructure::id(), 0).map(|it| it.id());
            buildings.extend(building.and_then(|building| self.serial_of(building)));
            self.remove_component(serial, id, ComponentKind::AirtightDirty);
        }
        for building in buildings {
            let Some(building) = self.structure(building) else {
                continue;
            };
            for (serial, enclosure) in building.enclosure_updates() {
                let id = self.lookup_id(serial)?;
                let cell = building.cells.iter().find(|it| it.serial == serial);
                if let Some(cell) = cell {
                    let cell = SpaceCell {
                        enclosure,
                        ..cell.cell
                    };
                    self.set_component(serial, id, SnapshotComponent::SpaceCell(cell));
                }
            }
        }
        Ok(())
    }

    /// Whether any room currently holds active smoke or non-ambient heat.
    #[must_use]
    pub fn has_active_atmosphere(&self) -> bool {
        self.queries.active_atmospheres.is_true()
    }

    /// Injects `smoke_delta` and `heat_delta_milli_c` into the [`SpaceCell`] `cell`, attaching
    /// [`CellAtmosphere`] when the result departs from clear ambient air and removing it if it
    /// returns to ambient.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when `cell` is no room of a building.
    pub fn inject_cell_atmosphere(
        &mut self,
        cell: Serial,
        smoke_delta: u32,
        heat_delta_milli_c: i32,
    ) -> Result<(), EcsrError> {
        let id = self.lookup_id(cell)?;
        let view = self.world.entity_from_id(id);
        if !view.has(SpaceCell::id()) {
            return Err(refused(format!("{cell:?} is no room")));
        }
        let has_comp = view.has(CellAtmosphere::id());
        let prev = view
            .try_get::<&CellAtmosphere>(|it| *it)
            .unwrap_or_default();
        let next = CellAtmosphere {
            smoke: prev.smoke.saturating_add(smoke_delta),
            heat_milli_c: prev
                .heat_milli_c
                .saturating_add(heat_delta_milli_c)
                .clamp(MIN_HEAT_MILLI_C, MAX_HEAT_MILLI_C),
        };
        if next.is_ambient() {
            if has_comp {
                self.remove_component(cell, id, ComponentKind::CellAtmosphere);
            }
        } else {
            self.set_component(cell, id, SnapshotComponent::CellAtmosphere(next));
        }
        Ok(())
    }

    /// Advances one deterministic step of smoke diffusion (`spread_gas`), thermal conduction
    /// (`spread_heat`), passive settling/cooling, and flammable wall ignition across every
    /// building that currently has an active [`CellAtmosphere`]. Idle buildings are never touched.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when no room has active smoke or heat.
    pub fn step_structure_atmosphere(&mut self) -> Result<(), EcsrError> {
        let mut active = Vec::new();
        self.queries
            .active_atmospheres
            .each(|serial| active.push(serial.0));
        if active.is_empty() {
            return Err(refused("no room has active smoke or heat".to_owned()));
        }
        active.sort_unstable();
        let mut buildings = BTreeSet::new();
        for serial in active {
            let id = self.lookup_id(serial)?;
            let view = self.world.entity_from_id(id);
            let building = view.target(PartOfStructure::id(), 0).map(|it| it.id());
            buildings.extend(building.and_then(|building| self.serial_of(building)));
        }

        for building_serial in buildings {
            let Some(building) = self.structure(building_serial) else {
                continue;
            };
            let mut smoke: BTreeMap<Serial, u64> = building
                .cells
                .iter()
                .map(|c| (c.serial, u64::from(c.atmosphere.smoke)))
                .collect();
            let mut heat: BTreeMap<Serial, i32> = building
                .cells
                .iter()
                .map(|c| (c.serial, c.atmosphere.heat_milli_c))
                .collect();

            building.spread_gas(&mut smoke);
            building.spread_heat(&mut heat);

            // Gentle indoor settling and radiative cooling toward ambient so extinguished rooms
            // cleanly return to ambient and detach `CellAtmosphere`.
            for val in smoke.values_mut() {
                *val = val.saturating_sub(1);
            }
            for temp in heat.values_mut() {
                let diff = *temp - AMBIENT_HEAT_MILLI_C;
                if diff > 0 {
                    let drop = (diff / 50).max(500).min(diff);
                    *temp -= drop;
                } else if diff < 0 {
                    let rise = ((-diff) / 50).max(500).min(-diff);
                    *temp += rise;
                }
            }

            // Flammability ignition & fire damage on standing walls in deterministic serial order.
            for wall in &building.walls {
                if wall.wall.flammability == 0 || wall.wall.hp == 0 {
                    continue;
                }
                let max_heat = wall
                    .cells
                    .iter()
                    .filter_map(|c| heat.get(c).copied())
                    .max()
                    .unwrap_or(AMBIENT_HEAT_MILLI_C);
                if max_heat < IGNITION_HEAT_MILLI_C {
                    continue;
                }
                let excess_c =
                    u32::try_from((max_heat - IGNITION_HEAT_MILLI_C) / 1_000).unwrap_or(u32::MAX);
                let damage = u32::try_from(
                    u64::from(excess_c.max(1)) * u64::from(wall.wall.flammability) / 1_000,
                )
                .unwrap_or(u32::MAX)
                .max(1);
                let _ = self.strike_wall(wall.serial, damage)?;
                let smoke_feed = u64::from(damage).saturating_mul(4);
                let heat_feed = i32::try_from(damage)
                    .unwrap_or(i32::MAX)
                    .saturating_mul(2_000);
                for &cell_serial in &wall.cells {
                    if let Some(s) = smoke.get_mut(&cell_serial) {
                        *s = s.saturating_add(smoke_feed);
                    }
                    if let Some(t) = heat.get_mut(&cell_serial) {
                        *t = t.saturating_add(heat_feed).min(FIRE_HEAT_CAP_MILLI_C);
                    }
                }
            }

            for cell in &building.cells {
                let next = CellAtmosphere {
                    smoke: u32::try_from(smoke.get(&cell.serial).copied().unwrap_or(0))
                        .unwrap_or(u32::MAX),
                    heat_milli_c: heat
                        .get(&cell.serial)
                        .copied()
                        .unwrap_or(AMBIENT_HEAT_MILLI_C)
                        .clamp(MIN_HEAT_MILLI_C, MAX_HEAT_MILLI_C),
                };
                let id = self.lookup_id(cell.serial)?;
                let has_comp = self.world.entity_from_id(id).has(CellAtmosphere::id());
                if next.is_ambient() {
                    if has_comp {
                        self.remove_component(cell.serial, id, ComponentKind::CellAtmosphere);
                    }
                } else if !has_comp || next != cell.atmosphere {
                    self.set_component(cell.serial, id, SnapshotComponent::CellAtmosphere(next));
                }
            }
        }
        Ok(())
    }

    /// Whether any building of rooms stands in the world.
    #[must_use]
    pub fn has_structures(&self) -> bool {
        self.queries.structures.is_true()
    }

    /// The building and room covering tile `pos` on `facet`, if any.
    #[must_use]
    pub fn structure_cell_at(&self, facet: Facet, pos: Point3D) -> Option<(Serial, StructureCell)> {
        if !self.has_structures() {
            return None;
        }
        for structure in self.structures_near(facet, pos, pos) {
            if let Some(cell) = structure.cell_at(pos) {
                return Some((structure.serial, cell.clone()));
            }
        }
        None
    }

    /// The building portal crossed by a step from `from` to `to` on `facet`, if any.
    #[must_use]
    pub fn structure_portal_between(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
    ) -> Option<StructurePortal> {
        if from == to || !self.has_structures() {
            return None;
        }
        for structure in self.structures_near(facet, from, to) {
            if let Some(portal) = structure.portal_between(from, to) {
                return Some(portal.clone());
            }
        }
        None
    }

    /// The closed door portal crossed by a step from `from` to `to` on `facet`, if any.
    #[must_use]
    pub fn structure_closed_door_between(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
    ) -> Option<Serial> {
        let portal = self.structure_portal_between(facet, from, to)?;
        (portal.portal.kind == WallPortalKind::Door
            && portal.portal.state == WallPortalState::Closed)
            .then_some(portal.serial)
    }

    /// The building wall crossed by a step from `from` to `to` on `facet`, if any.
    #[must_use]
    pub fn structure_wall_between(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
    ) -> Option<StructureWall> {
        if from == to || !self.has_structures() {
            return None;
        }
        for structure in self.structures_near(facet, from, to) {
            if let Some(wall) = structure.wall_between(from, to) {
                return Some(wall.clone());
            }
        }
        None
    }

    /// Whether a building wall or unpassable portal on `facet` blocks a step from `from` to `to`.
    /// When `ghost` is true, closed or locked doors let the mobile through (not barricaded ones,
    /// windows, or solid walls).
    #[must_use]
    pub fn structure_blocks_step(
        &self,
        facet: Facet,
        from: Point3D,
        to: Point3D,
        ghost: bool,
    ) -> bool {
        if from == to || !self.has_structures() {
            return false;
        }
        self.structures_near(facet, from, to)
            .iter()
            .any(|structure| structure.blocks_step(from, to, ghost))
    }

    /// What is left of sight along the straight line from `from` to `to` on `facet`, per mille
    /// (`1_000` when no building wall stands in the way, `0` when an opaque wall or shut leaf does).
    #[must_use]
    pub fn structure_sight_between(&self, facet: Facet, from: Point3D, to: Point3D) -> u16 {
        if from == to || !self.has_structures() {
            return 1_000;
        }
        let mut left = 1_000_u32;
        for structure in self.structures_near(facet, from, to) {
            left = left * u32::from(structure.sight_between(from, to)) / 1_000;
            if left == 0 {
                return 0;
            }
        }
        u16::try_from(left).unwrap_or(1_000)
    }

    /// What is left of a sound's reach between `from` and `to` on `facet`, per mille, when at least
    /// one of the two stands inside a building of rooms. Returns `None` when both are outside every
    /// building so open-air and floor-plan acoustics apply unchanged.
    #[must_use]
    pub fn structure_sound_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<u16> {
        if !self.has_structures() {
            return None;
        }
        let from_in = self.structure_cell_at(facet, from);
        let to_in = self.structure_cell_at(facet, to);
        match (from_in, to_in) {
            (None, None) => None,
            (Some((a_building, a_cell)), Some((b_building, b_cell)))
                if a_building == b_building =>
            {
                let structure = self.structure(a_building)?;
                Some(structure.sound_between(Some(a_cell.serial), Some(b_cell.serial)))
            }
            (Some((a_building, a_cell)), None) => {
                let structure = self.structure(a_building)?;
                Some(structure.sound_between(Some(a_cell.serial), None))
            }
            (None, Some((b_building, b_cell))) => {
                let structure = self.structure(b_building)?;
                Some(structure.sound_between(None, Some(b_cell.serial)))
            }
            (Some((a_building, a_cell)), Some((b_building, b_cell))) => {
                let a = self.structure(a_building)?;
                let b = self.structure(b_building)?;
                let out = u32::from(a.sound_between(Some(a_cell.serial), None));
                let into = u32::from(b.sound_between(None, Some(b_cell.serial)));
                Some(u16::try_from(out * into / 1_000).unwrap_or(1_000))
            }
        }
    }

    /// Buildings on `facet` whose footprint (with a 1-tile margin for perimeter walls) overlaps the
    /// bounding box of `a` and `b`, sorted by serial.
    fn structures_near(&self, facet: Facet, a: Point3D, b: Point3D) -> Vec<Structure> {
        let query = TileRect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
        let mut serials = Vec::new();
        self.queries
            .structures
            .each_entity(|entity, (serial, root)| {
                if self.facet_of_entity(entity.id()) == Some(facet)
                    && overlap(expand_one_tile(root.footprint), query)
                {
                    serials.push(serial.0);
                }
            });
        serials.sort_unstable();
        serials
            .into_iter()
            .filter_map(|serial| self.structure(serial))
            .collect()
    }

    /// Every building of rooms, by serial.
    #[must_use]
    pub fn structures(&self) -> Vec<Structure> {
        let mut serials = Vec::new();
        self.queries
            .structures
            .each(|(serial, _)| serials.push(serial.0));
        serials.sort_unstable();
        let read = |serial| self.structure(serial);
        serials.into_iter().filter_map(read).collect()
    }

    /// The building `serial`; `None` when it is none.
    #[must_use]
    pub fn structure(&self, serial: Serial) -> Option<Structure> {
        let id = self.lookup_id(serial).ok()?;
        let root = self
            .world
            .entity_from_id(id)
            .try_get::<&StructureRoot>(|it| *it)?;
        let facet = self.facet_of_entity(id)?;
        let name = |serial| self.entity_name(serial).unwrap_or_default();

        let mut cells = Vec::new();
        self.queries.cells_of.each(id, |(serial, cell)| {
            cells.push((serial.0, *cell));
        });
        cells.sort_unstable_by_key(|&(serial, _)| serial);
        let mut bounds: BTreeMap<Serial, Vec<Serial>> = BTreeMap::new();
        for &(cell, _) in &cells {
            for wall in self.targets(cell, RelationKind::BoundedBy) {
                bounds.entry(wall).or_default().push(cell);
            }
        }
        let cells = cells.into_iter().map(|(serial, cell)| {
            let id = self.lookup_id(serial).ok();
            let dirty = id.is_some_and(|id| self.world.entity_from_id(id).has(AirtightDirty::id()));
            let atmosphere = id
                .and_then(|id| {
                    self.world
                        .entity_from_id(id)
                        .try_get::<&CellAtmosphere>(|it| *it)
                })
                .unwrap_or_default();
            StructureCell {
                serial,
                name: name(serial),
                cell,
                dirty,
                atmosphere,
            }
        });
        let cells = cells.collect();

        let mut walls = Vec::new();
        self.queries.walls_of.each(id, |(serial, wall)| {
            walls.push(StructureWall {
                serial: serial.0,
                wall: *wall,
                cells: bounds.remove(&serial.0).unwrap_or_default(),
            });
        });
        walls.sort_unstable_by_key(|it| it.serial);

        let mut portals = Vec::new();
        self.queries.portals_of.each(id, |(serial, portal)| {
            portals.push((serial.0, *portal));
        });
        portals.sort_unstable_by_key(|&(serial, _)| serial);
        let portals = portals.into_iter().filter_map(|(serial, portal)| {
            Some(StructurePortal {
                serial,
                name: name(serial),
                portal,
                wall: self.targets(serial, RelationKind::HostedIn).pop()?,
                cells: self.targets(serial, RelationKind::Connects),
            })
        });
        let portals = portals.collect();

        let mut stairs = Vec::new();
        self.queries.stairs_of.each(id, |(serial, link)| {
            stairs.push((serial.0, *link));
        });
        stairs.sort_unstable_by_key(|&(serial, _)| serial);
        let stairs = stairs
            .into_iter()
            .map(|(serial, link)| StructureStair {
                serial,
                name: name(serial),
                link,
                cells: self.targets(serial, RelationKind::Connects),
            })
            .collect();

        Some(Structure {
            serial,
            blueprint: name(serial),
            facet,
            root,
            cells,
            walls,
            portals,
            stairs,
        })
    }

    /// The serials `subject` has the relation `kind` to, sorted.
    fn targets(&self, subject: Serial, kind: RelationKind) -> Vec<Serial> {
        let Ok(id) = self.lookup_id(subject) else {
            return Vec::new();
        };
        let view = self.world.entity_from_id(id);
        let nth = |index| entities::relation_target(view, kind, index);
        let mut targets: Vec<_> = (0..)
            .map_while(nth)
            .filter_map(|it| self.serial_of(it.id()))
            .collect();
        targets.sort_unstable();
        targets
    }
}

/// One way for something to go from room to room, or outside.
struct Link {
    /// One cell or two: with one, outside is on the other side.
    cells: [Option<Serial>; 2],
    through: Permeability,
    /// In square decimetres.
    area: u64,
}

impl Structure {
    /// The cell its blueprint calls `name`.
    #[must_use]
    pub fn cell(&self, name: &str) -> Option<&StructureCell> {
        self.cells.iter().find(|it| it.name == name)
    }

    /// The portal its blueprint calls `name`.
    #[must_use]
    pub fn portal(&self, name: &str) -> Option<&StructurePortal> {
        self.portals.iter().find(|it| it.name == name)
    }

    /// The room covering the centre of tile `pos`, preferring the storey whose floor-to-ceiling
    /// span contains `pos.z` (1 UO Z unit = 100 mm).
    #[must_use]
    pub fn cell_at(&self, pos: Point3D) -> Option<&StructureCell> {
        let [qx, qy] = tile_center_q(pos);
        let z_mm = i32::from(pos.z) * 100;
        let matching: Vec<&StructureCell> = self
            .cells
            .iter()
            .filter(|it| {
                i64::from(it.cell.min_q[0]) <= qx
                    && qx < i64::from(it.cell.max_q[0])
                    && i64::from(it.cell.min_q[1]) <= qy
                    && qy < i64::from(it.cell.max_q[1])
            })
            .collect();
        matching
            .iter()
            .copied()
            .find(|it| {
                let top = it
                    .cell
                    .floor_z_mm
                    .saturating_add(i32::try_from(it.cell.clear_height_mm).unwrap_or(i32::MAX));
                it.cell.floor_z_mm <= z_mm && z_mm < top
            })
            .or_else(|| matching.first().copied())
    }

    /// The portal of this building crossed by the segment from `from` to `to`, if any.
    #[must_use]
    pub fn portal_between(&self, from: Point3D, to: Point3D) -> Option<&StructurePortal> {
        if from == to {
            return None;
        }
        let a = tile_center_q(from);
        let b = tile_center_q(to);
        for wall in &self.walls {
            if let WallCrossing::At {
                offset_num,
                offset_den,
            } = wall_crossing(a, b, &wall.wall)
                && let Some(portal) = self.portals.iter().find(|portal| {
                    portal.wall == wall.serial
                        && portal_covers(&portal.portal, offset_num, offset_den)
                })
            {
                return Some(portal);
            }
        }
        None
    }

    /// The wall of this building crossed by the segment from `from` to `to`, if any.
    #[must_use]
    pub fn wall_between(&self, from: Point3D, to: Point3D) -> Option<&StructureWall> {
        if from == to {
            return None;
        }
        let a = tile_center_q(from);
        let b = tile_center_q(to);
        self.walls
            .iter()
            .find(|wall| !matches!(wall_crossing(a, b, &wall.wall), WallCrossing::None))
    }

    /// Whether any wall of this building blocks a step from `from` to `to`.
    #[must_use]
    pub fn blocks_step(&self, from: Point3D, to: Point3D, ghost: bool) -> bool {
        if from == to {
            return false;
        }
        let a = tile_center_q(from);
        let b = tile_center_q(to);
        for wall in &self.walls {
            match wall_crossing(a, b, &wall.wall) {
                WallCrossing::None => continue,
                WallCrossing::Along => return true,
                WallCrossing::At {
                    offset_num,
                    offset_den,
                } => {
                    let passable = self.portals.iter().any(|portal| {
                        portal.wall == wall.serial
                            && portal_covers(&portal.portal, offset_num, offset_den)
                            && portal_passes(&portal.portal, ghost)
                    });
                    if !passable {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// What is left of sight along the straight line from `from` to `to` through this building's
    /// walls and portals, per mille.
    #[must_use]
    pub fn sight_between(&self, from: Point3D, to: Point3D) -> u16 {
        if from == to {
            return 1_000;
        }
        let a = tile_center_q(from);
        let b = tile_center_q(to);
        let mut left = 1_000_u32;
        for wall in &self.walls {
            let through = match wall_crossing(a, b, &wall.wall) {
                WallCrossing::None => continue,
                WallCrossing::Along => wall.wall.through.sight,
                WallCrossing::At {
                    offset_num,
                    offset_den,
                } => {
                    let mut sight = wall.wall.through.sight;
                    for portal in &self.portals {
                        if portal.wall == wall.serial
                            && portal_covers(&portal.portal, offset_num, offset_den)
                        {
                            sight = sight.max(portal.portal.permeability().sight);
                        }
                    }
                    sight
                }
            };
            left = left * u32::from(through) / 1_000;
            if left == 0 {
                return 0;
            }
        }
        u16::try_from(left).unwrap_or(1_000)
    }

    /// Every way through it: its portals as they stand, and its walls for what they let through.
    fn links(&self) -> impl Iterator<Item = Link> {
        let ends = |cells: &[Serial]| [cells.first().copied(), cells.get(1).copied()];
        let portals = self.portals.iter().map(move |it| {
            let height = u64::from(it.portal.head_mm.saturating_sub(it.portal.sill_mm));
            Link {
                cells: ends(&it.cells),
                through: it.portal.permeability(),
                area: area_dm2(it.portal.width_q, height),
            }
        });
        let walls = self.walls.iter().map(move |it| Link {
            cells: ends(&it.cells),
            through: it.wall.through,
            area: area_dm2(
                it.wall.length_q().unwrap_or_default(),
                it.wall.height_mm.into(),
            ),
        });
        let stairs = self.stairs.iter().map(move |it| Link {
            cells: ends(&it.cells),
            through: it.link.through,
            area: area_dm2(it.link.width_q, u64::from(it.link.clear_height_mm)),
        });
        portals.chain(walls).chain(stairs)
    }

    /// What is left in `to` of the reach of a sound made in `from`, per mille, by the best way
    /// there is through doors, windows, holes and the walls themselves. `None` stands for outside:
    /// a sound comes in from there and goes out to it, and never round by it.
    #[must_use]
    pub fn sound_between(&self, from: Option<Serial>, to: Option<Serial>) -> u16 {
        let links: Vec<_> = self.links().collect();
        let mut left = BTreeMap::from([(from, 1_000_u32)]);
        // Each round goes one link farther, and no way worth going passes a cell twice.
        for _ in 0..=self.cells.len() {
            let mut changed = false;
            for link in &links {
                let [a, b] = link.cells;
                for (here, there) in [(a, b), (b, a)] {
                    if here.is_none() && from.is_some() {
                        continue;
                    }
                    let here = left.get(&here).copied().unwrap_or_default();
                    let through = here * u32::from(link.through.sound) / 1_000;
                    let best = left.entry(there).or_default();
                    changed |= through > *best;
                    *best = through.max(*best);
                }
            }
            if !changed {
                break;
            }
        }
        let left = left.get(&to).copied().unwrap_or_default();
        u16::try_from(left).unwrap_or(1_000)
    }

    /// Smoke or gas goes one step on through whatever lets it: `amount` holds how much there is in
    /// each cell, in any unit. Between two rooms none is lost; what goes outside, or to a yard, is
    /// gone.
    ///
    /// The ways are taken one after another in the order of [`Self::portals`] and then
    /// [`Self::walls`], so the same building always gives the same numbers.
    pub fn spread_gas(&self, amount: &mut BTreeMap<Serial, u64>) {
        let volumes: BTreeMap<_, _> = self
            .cells
            .iter()
            .filter(|it| it.cell.enclosure != Enclosure::Outdoor)
            .map(|it| (it.serial, u64::from(it.cell.volume_dm3.max(1))))
            .collect();
        for link in self.links() {
            let [a, b] = link
                .cells
                .map(|it| it.and_then(|it| Some((it, *volumes.get(&it)?))));
            let air = link.area * DRAUGHT_DM * u64::from(link.through.gas) / 1_000;
            // At most half of the smaller room: two rooms even out and never change places.
            let smaller = [a, b].into_iter().flatten().map(|(_, volume)| volume).min();
            let air = air.min(smaller.unwrap_or_default() / 2);
            let mut leaves = |it: Option<(Serial, u64)>| {
                let Some((cell, volume)) = it else { return 0 };
                let here = amount.entry(cell).or_default();
                let gone = u128::from(*here) * u128::from(air) / u128::from(volume);
                // Under half of what there is.
                let gone = u64::try_from(gone).unwrap_or(*here);
                *here -= gone;
                gone
            };
            let (from_a, from_b) = (leaves(a), leaves(b));
            for (cell, comes) in [(a, from_b), (b, from_a)] {
                if let Some((cell, _)) = cell {
                    let here = amount.entry(cell).or_default();
                    *here = here.saturating_add(comes);
                }
            }
        }
        // A SemiOpen cell (such as a porch) also vents directly to outside across any unwalled
        // stretch of its perimeter.
        for cell in &self.cells {
            if cell.cell.enclosure != Enclosure::SemiOpen {
                continue;
            }
            let open_q = self.unwalled_perimeter_q(cell);
            if open_q == 0 {
                continue;
            }
            let Some(&volume) = volumes.get(&cell.serial) else {
                continue;
            };
            let area = area_dm2(open_q, u64::from(cell.cell.clear_height_mm));
            let air = (area * DRAUGHT_DM).min(volume / 2);
            let here = amount.entry(cell.serial).or_default();
            let gone = u128::from(*here) * u128::from(air) / u128::from(volume);
            let gone = u64::try_from(gone).unwrap_or(*here);
            *here -= gone;
        }
    }

    /// One step of thermal conduction between rooms and outside, in millidegrees Celsius,
    /// weighted by each link's `through.heat` per mille and area. Whole numbers only, deterministic
    /// link order matching [`Self::spread_gas`].
    pub fn spread_heat(&self, heat_milli_c: &mut BTreeMap<Serial, i32>) {
        let volumes: BTreeMap<_, _> = self
            .cells
            .iter()
            .filter(|it| it.cell.enclosure != Enclosure::Outdoor)
            .map(|it| (it.serial, u64::from(it.cell.volume_dm3.max(1))))
            .collect();
        for link in self.links() {
            let [a, b] = link
                .cells
                .map(|it| it.and_then(|it| Some((it, *volumes.get(&it)?))));
            let cond = link.area * DRAUGHT_DM * u64::from(link.through.heat) / 1_000;
            if cond == 0 {
                continue;
            }
            match (a, b) {
                (Some((ca, va)), Some((cb, vb))) => {
                    let ta = *heat_milli_c.entry(ca).or_insert(AMBIENT_HEAT_MILLI_C);
                    let tb = *heat_milli_c.entry(cb).or_insert(AMBIENT_HEAT_MILLI_C);
                    let diff = i64::from(ta) - i64::from(tb);
                    if diff == 0 {
                        continue;
                    }
                    let smaller = va.min(vb).max(1);
                    let flow = cond.min(smaller / 4);
                    let delta =
                        i32::try_from(i128::from(diff) * i128::from(flow) / i128::from(smaller))
                            .unwrap_or(0);
                    *heat_milli_c.entry(ca).or_insert(AMBIENT_HEAT_MILLI_C) -= delta;
                    *heat_milli_c.entry(cb).or_insert(AMBIENT_HEAT_MILLI_C) += delta;
                }
                (Some((cell, vol)), None) | (None, Some((cell, vol))) => {
                    let t = *heat_milli_c.entry(cell).or_insert(AMBIENT_HEAT_MILLI_C);
                    let diff = i64::from(t) - i64::from(AMBIENT_HEAT_MILLI_C);
                    if diff == 0 {
                        continue;
                    }
                    let flow = cond.min(vol / 4);
                    let delta =
                        i32::try_from(i128::from(diff) * i128::from(flow) / i128::from(vol))
                            .unwrap_or(0);
                    *heat_milli_c.entry(cell).or_insert(AMBIENT_HEAT_MILLI_C) -= delta;
                }
                (None, None) => {}
            }
        }
        for cell in &self.cells {
            if cell.cell.enclosure != Enclosure::SemiOpen {
                continue;
            }
            let open_q = self.unwalled_perimeter_q(cell);
            if open_q == 0 {
                continue;
            }
            let Some(&vol) = volumes.get(&cell.serial) else {
                continue;
            };
            let area = area_dm2(open_q, u64::from(cell.cell.clear_height_mm));
            let flow = (area * DRAUGHT_DM).min(vol / 4);
            let t = *heat_milli_c
                .entry(cell.serial)
                .or_insert(AMBIENT_HEAT_MILLI_C);
            let diff = i64::from(t) - i64::from(AMBIENT_HEAT_MILLI_C);
            let delta =
                i32::try_from(i128::from(diff) * i128::from(flow) / i128::from(vol)).unwrap_or(0);
            *heat_milli_c
                .entry(cell.serial)
                .or_insert(AMBIENT_HEAT_MILLI_C) -= delta;
        }
    }

    /// Quanta of `cell`'s perimeter that have no wall along them.
    fn unwalled_perimeter_q(&self, cell: &StructureCell) -> u16 {
        let round =
            2 * (cell.cell.max_q[0] - cell.cell.min_q[0] + cell.cell.max_q[1] - cell.cell.min_q[1]);
        let walled: i32 = self
            .walls
            .iter()
            .filter(|wall| wall.cells.contains(&cell.serial))
            .filter_map(|wall| wall.wall.length_q().map(i32::from))
            .sum();
        u16::try_from(round.saturating_sub(walled).max(0)).unwrap_or(u16::MAX)
    }

    /// Computes enclosure transitions after walls are broken or repaired:
    /// - An `Indoor` cell with a hole leading outside (directly or through another open room)
    ///   becomes `SemiOpen`.
    /// - A `SemiOpen` cell whose full perimeter is walled and which has no hole or exterior
    ///   archway leading to outside (or to another open cell) returns to `Indoor`.
    fn enclosure_updates(&self) -> Vec<(Serial, Enclosure)> {
        // Candidate cells that can be indoor: currently Indoor, or SemiOpen with a full walled
        // perimeter (excluding designed open-sided porches).
        let mut shut: BTreeSet<Serial> = self
            .cells
            .iter()
            .filter(|it| {
                it.cell.enclosure == Enclosure::Indoor
                    || (it.cell.enclosure == Enclosure::SemiOpen
                        && self.unwalled_perimeter_q(it) == 0)
            })
            .map(|it| it.serial)
            .collect();
        // Propagate exposure to the weather through holes and unsealed archways.
        loop {
            let before = shut.len();
            for portal in &self.portals {
                let open_to_weather =
                    portal.portal.is_hole() || portal.portal.kind == WallPortalKind::Archway;
                if !open_to_weather {
                    continue;
                }
                let outside =
                    portal.cells.len() < 2 || portal.cells.iter().any(|it| !shut.contains(it));
                if outside {
                    for cell in &portal.cells {
                        shut.remove(cell);
                    }
                }
            }
            if shut.len() == before {
                break;
            }
        }
        let mut updates = Vec::new();
        for cell in &self.cells {
            if cell.cell.enclosure == Enclosure::Outdoor {
                continue;
            }
            let target = if shut.contains(&cell.serial) {
                Enclosure::Indoor
            } else {
                Enclosure::SemiOpen
            };
            if target != cell.cell.enclosure {
                updates.push((cell.serial, target));
            }
        }
        updates
    }
}

fn refused(why: String) -> EcsrError {
    EcsrError::Structure(why)
}

/// In square decimetres, as smoke needs it.
fn area_dm2(width_q: u16, height_mm: u64) -> u64 {
    u64::from(width_q) * 250 * height_mm / 10_000
}

const fn overlap(a: TileRect, b: TileRect) -> bool {
    a.min_x <= b.max_x && b.min_x <= a.max_x && a.min_y <= b.max_y && b.min_y <= a.max_y
}

const fn expand_one_tile(rect: TileRect) -> TileRect {
    TileRect::new(
        rect.min_x.saturating_sub(1),
        rect.min_y.saturating_sub(1),
        rect.max_x.saturating_add(1),
        rect.max_y.saturating_add(1),
    )
}

/// The centre of tile `pos` in world quanta (`4 * tile + 2`), in `i64` for exact cross products.
fn tile_center_q(pos: Point3D) -> [i64; 2] {
    let q = i64::from(TILE_Q);
    [i64::from(pos.x) * q + q / 2, i64::from(pos.y) * q + q / 2]
}

/// How the segment `a -> b` meets an axis-aligned [`BoundarySegment`].
enum WallCrossing {
    /// Does not touch the wall segment.
    None,
    /// Crosses the wall at exact offset `offset_num / offset_den` from `p0_q` (`offset_den > 0`).
    At { offset_num: i64, offset_den: i64 },
    /// Runs collinearly along and overlaps the wall segment.
    Along,
}

/// Exact integer intersection of segment `a -> b` (in world quanta) against `wall`.
fn wall_crossing(a: [i64; 2], b: [i64; 2], wall: &BoundarySegment) -> WallCrossing {
    let [p0x, p0y] = [i64::from(wall.p0_q[0]), i64::from(wall.p0_q[1])];
    let [p1x, p1y] = [i64::from(wall.p1_q[0]), i64::from(wall.p1_q[1])];
    if p0x == p1x {
        axis_crossing(a[0], a[1], b[0], b[1], p0x, p0y, p1y)
    } else if p0y == p1y {
        axis_crossing(a[1], a[0], b[1], b[0], p0y, p0x, p1x)
    } else {
        WallCrossing::None
    }
}

/// Exact integer intersection of `(a_perp, a_par) -> (b_perp, b_par)` against a wall at
/// `perp = wall_perp` spanning `[par0, par1]` (`par0 < par1`).
const fn axis_crossing(
    a_perp: i64,
    a_par: i64,
    b_perp: i64,
    b_par: i64,
    wall_perp: i64,
    par0: i64,
    par1: i64,
) -> WallCrossing {
    if a_perp == b_perp {
        if a_perp != wall_perp {
            return WallCrossing::None;
        }
        let low = if a_par < b_par { a_par } else { b_par };
        let high = if a_par > b_par { a_par } else { b_par };
        if high < par0 || low > par1 {
            return WallCrossing::None;
        }
        return WallCrossing::Along;
    }
    let (t_num, t_den) = if b_perp > a_perp {
        (wall_perp - a_perp, b_perp - a_perp)
    } else {
        (a_perp - wall_perp, a_perp - b_perp)
    };
    if t_num < 0 || t_num > t_den {
        return WallCrossing::None;
    }
    let par_scaled = a_par * t_den + (b_par - a_par) * t_num;
    let offset_num = par_scaled - par0 * t_den;
    let len_scaled = (par1 - par0) * t_den;
    if offset_num < 0 || offset_num > len_scaled {
        return WallCrossing::None;
    }
    WallCrossing::At {
        offset_num,
        offset_den: t_den,
    }
}

/// Whether the crossing offset `offset_num / offset_den` falls strictly inside `portal`'s opening.
fn portal_covers(portal: &WallPortal, offset_num: i64, offset_den: i64) -> bool {
    let start = i64::from(portal.offset_q) * offset_den;
    let end = (i64::from(portal.offset_q) + i64::from(portal.width_q)) * offset_den;
    start < offset_num && offset_num < end
}

/// Whether a mobile (or ghost) fits through `portal` as it stands.
const fn portal_passes(portal: &WallPortal, ghost: bool) -> bool {
    if portal.passable() {
        return true;
    }
    ghost
        && matches!(portal.kind, WallPortalKind::Door)
        && !matches!(portal.state, WallPortalState::Barricaded)
}

/// The hole in a wall broken through: in the middle of its widest stretch between `portals`, the
/// first of equals. `None` where a person fits through none of them and there is a portal to fall
/// instead.
fn hole_in<'a>(
    wall: &BoundarySegment,
    portals: impl Iterator<Item = &'a WallPortal>,
) -> Option<WallPortal> {
    let length = wall.length_q()?;
    let mut taken: Vec<_> = portals
        .map(|it| (it.offset_q, it.offset_q.saturating_add(it.width_q)))
        .collect();
    taken.sort_unstable();
    let alone = taken.is_empty();
    let (mut start, mut widest) = (0, (0, 0));
    for (from, to) in taken.into_iter().chain([(length, length)]) {
        let free = from.saturating_sub(start);
        if free > widest.1 {
            widest = (start, free);
        }
        start = start.max(to);
    }
    let (start, free) = widest;
    let (narrowest, widest) = BREACH_Q;
    if free < narrowest && !alone {
        return None;
    }
    let width_q = free.min(widest);
    let height = u16::try_from(wall.height_mm).unwrap_or(u16::MAX);
    Some(WallPortal {
        offset_q: start + (free - width_q) / 2,
        width_q,
        sill_mm: 0,
        head_mm: height.min(BREACH_HEAD_MM),
        kind: WallPortalKind::Breach,
        state: WallPortalState::Open,
        leaf: Permeability::CLEAR,
    })
}

/// Whether a plan holds together: every index leads somewhere and every measure makes sense. What
/// makes a building sound is the compiler's to say, not this one's.
fn check(plan: &StructurePlan) -> Result<(), String> {
    if plan.cells.is_empty() {
        return Err("a building with no room".to_owned());
    }
    let near = |at: [i32; 2]| at.iter().all(|it| (-REACH_Q..=REACH_Q).contains(it));
    for it in &plan.cells {
        let ([x0, y0], [x1, y1]) = (it.cell.min_q, it.cell.max_q);
        if !near(it.cell.min_q) || !near(it.cell.max_q) || x0 >= x1 || y0 >= y1 {
            return Err(format!("the room {} has no floor", it.name));
        }
    }
    for (nth, it) in plan.walls.iter().enumerate() {
        let wall = &it.wall;
        let sides = match *it.cells {
            [one] => usize::from(one) < plan.cells.len(),
            [one, other] => one != other && usize::from(one.max(other)) < plan.cells.len(),
            _ => false,
        };
        if !near(wall.p0_q) || !near(wall.p1_q) || wall.length_q().is_none() {
            return Err(format!("wall {nth} does not run straight"));
        }
        if !sides {
            return Err(format!("wall {nth} bounds no one or two rooms"));
        }
        if wall.hp == 0 || wall.hp > wall.max_hp {
            return Err(format!("wall {nth} stands at {}/{}", wall.hp, wall.max_hp));
        }
        if !wall.through.is_valid() || wall.flammability > 1_000 {
            return Err(format!("wall {nth} lets more through than there is"));
        }
    }
    for it in &plan.portals {
        check_portal(plan, it).map_err(|why| format!("the portal {} {why}", it.name))?;
    }
    let mut keys = BTreeSet::new();
    let cells = plan.cells.iter().map(|it| it.key);
    let walls = plan.walls.iter().map(|it| it.key);
    let portals = plan.portals.iter().map(|it| it.key);
    match cells
        .chain(walls)
        .chain(portals)
        .find(|&key| !keys.insert(key))
    {
        Some(key) => Err(format!("two parts have the key {key:016x}")),
        None => Ok(()),
    }
}

fn check_portal(plan: &StructurePlan, it: &PlannedPortal) -> Result<(), String> {
    let portal = &it.portal;
    let Some(wall) = plan.walls.get(usize::from(it.wall)) else {
        return Err("is in no wall".to_owned());
    };
    let length = wall.wall.length_q().unwrap_or_default();
    let end = u32::from(portal.offset_q) + u32::from(portal.width_q);
    if portal.width_q == 0
        || end > u32::from(length)
        || portal.sill_mm >= portal.head_mm
        || u32::from(portal.head_mm) > wall.wall.height_mm
    {
        return Err("does not fit its wall".to_owned());
    }
    if !portal.leaf.is_valid() {
        return Err("lets more through than there is".to_owned());
    }
    let shut = matches!(
        portal.state,
        WallPortalState::Closed | WallPortalState::Locked
    );
    if portal.is_hole() || (shut && !portal.kind.has_leaf()) {
        return Err(format!(
            "cannot be built as a {} {}",
            portal.state.as_str(),
            portal.kind.as_str()
        ));
    }
    Ok(())
}

/// Turns and moves a plan that passed [`check`].
fn place(origin: Point3D, rotation: u8, plan: &StructurePlan) -> Result<Placed, String> {
    if rotation > 3 {
        return Err(format!("{rotation} is no number of quarter turns"));
    }
    let corner = [origin.x, origin.y].map(|it| i32::from(it) * TILE_Q);
    let turn = |[x, y]: [i32; 2]| {
        let [x, y] = match rotation {
            0 => [x, y],
            1 => [-y, x],
            2 => [-x, -y],
            _ => [y, -x],
        };
        [corner[0] + x, corner[1] + y]
    };

    let (mut low, mut high) = ([i32::MAX; 2], [i32::MIN; 2]);
    let mut cells = Vec::with_capacity(plan.cells.len());
    for it in &plan.cells {
        let (a, b) = (turn(it.cell.min_q), turn(it.cell.max_q));
        let min_q = [a[0].min(b[0]), a[1].min(b[1])];
        let max_q = [a[0].max(b[0]), a[1].max(b[1])];
        low = [low[0].min(min_q[0]), low[1].min(min_q[1])];
        high = [high[0].max(max_q[0]), high[1].max(max_q[1])];
        cells.push(SpaceCell {
            min_q,
            max_q,
            ..it.cell
        });
    }
    let first = low.map(|it| u16::try_from(it.div_euclid(TILE_Q)));
    let last = high.map(|it| u16::try_from((it - 1).div_euclid(TILE_Q)));
    let ([Ok(west), Ok(north)], [Ok(east), Ok(south)]) = (first, last) else {
        return Err("some of it lies off the map".to_owned());
    };

    let mut walls = Vec::with_capacity(plan.walls.len());
    let mut swapped = Vec::with_capacity(plan.walls.len());
    for it in &plan.walls {
        let (a, b) = (turn(it.wall.p0_q), turn(it.wall.p1_q));
        swapped.push(b < a);
        walls.push(BoundarySegment {
            p0_q: a.min(b),
            p1_q: a.max(b),
            ..it.wall
        });
    }
    let portals = plan.portals.iter().map(|it| {
        let wall = usize::from(it.wall);
        let mut portal = it.portal;
        if swapped.get(wall) == Some(&true) {
            let length = walls.get(wall).and_then(BoundarySegment::length_q);
            let end = portal.offset_q + portal.width_q;
            portal.offset_q = length.unwrap_or_default().saturating_sub(end);
        }
        portal
    });
    let portals = portals.collect();
    Ok(Placed {
        footprint: TileRect::new(west, north, east, south),
        cells,
        walls,
        portals,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::{PlannedCell, PlannedWall};

    const LAND: Facet = Facet::Trammel;
    const LEAF: Permeability = Permeability {
        sight: 0,
        sound: 200,
        gas: 50,
        heat: 300,
    };

    fn room(name: &str, key: u64, min_q: [i32; 2], max_q: [i32; 2]) -> PlannedCell {
        let area = (max_q[0] - min_q[0]) * (max_q[1] - min_q[1]);
        PlannedCell {
            key,
            name: name.to_owned(),
            cell: SpaceCell {
                min_q,
                max_q,
                clear_height_mm: 2_500,
                volume_dm3: u32::try_from(area).expect("an area") * 156,
                playable: true,
                ..SpaceCell::default()
            },
        }
    }

    fn wall(key: u64, p0_q: [i32; 2], p1_q: [i32; 2], cells: &[u16]) -> PlannedWall {
        PlannedWall {
            key,
            wall: BoundarySegment {
                p0_q,
                p1_q,
                thickness_mm: 200,
                height_mm: 2_500,
                hp: 100,
                max_hp: 100,
                through: Permeability {
                    sound: 20,
                    ..Permeability::default()
                },
                ..BoundarySegment::default()
            },
            cells: cells.to_vec(),
        }
    }

    fn door(name: &str, key: u64, wall: u16, offset_q: u16) -> PlannedPortal {
        PlannedPortal {
            key,
            name: name.to_owned(),
            wall,
            portal: WallPortal {
                offset_q,
                width_q: 4,
                head_mm: 2_100,
                state: WallPortalState::Closed,
                leaf: LEAF,
                ..WallPortal::default()
            },
        }
    }

    /// A hall to the west, a bedroom to the east, a door between them and one to outside.
    fn house() -> StructurePlan {
        StructurePlan {
            blueprint: "house".to_owned(),
            blueprint_hash: [7; 32],
            cells: vec![
                room("hall", 1, [0, 0], [20, 16]),
                room("bedroom", 2, [20, 0], [32, 16]),
            ],
            walls: vec![
                wall(3, [0, 0], [20, 0], &[0]),
                wall(4, [20, 0], [20, 16], &[0, 1]),
                wall(5, [32, 0], [32, 16], &[1]),
            ],
            portals: vec![door("front", 6, 0, 2), door("inner", 7, 1, 2)],
            stairs: Vec::new(),
        }
    }

    fn raised(rotation: u8) -> (EcsrWorld, Serial) {
        let mut world = EcsrWorld::new();
        let at = Point3D::new(100, 100, 0);
        let house = world.raise_structure(LAND, at, rotation, &house());
        (world, house.expect("a house"))
    }

    fn read(world: &EcsrWorld, house: Serial) -> Structure {
        world.structure(house).expect("a house")
    }

    fn cell(it: &Structure, name: &str) -> Serial {
        it.cell(name).expect("a cell").serial
    }

    #[test]
    fn a_house_goes_up_whole_and_comes_back_whole() {
        let (world, serial) = raised(0);
        let house = read(&world, serial);
        assert_eq!((house.cells.len(), house.walls.len()), (2, 3));
        assert_eq!(house.root.footprint, TileRect::new(100, 100, 107, 103));
        assert_eq!(house.cell("hall").expect("hall").cell.min_q, [400, 400]);
        let (hall, bedroom) = (cell(&house, "hall"), cell(&house, "bedroom"));
        assert_eq!(house.portal("front").expect("front").cells, [hall]);
        assert_eq!(house.portal("inner").expect("inner").cells, [hall, bedroom]);
        assert_eq!(house.walls[1].cells, [hall, bedroom]);
        assert_eq!(
            house.portal("inner").expect("inner").wall,
            house.walls[1].serial
        );
        let restored = EcsrWorld::from_snapshot(&world.snapshot()).expect("restored");
        assert_eq!(restored.structures(), vec![house]);
    }

    /// Whichever way it is turned, the same door joins the same rooms at the same spot of the
    /// same wall.
    #[test]
    fn a_house_turned_about_its_corner_is_the_same_house() {
        let footprints = [
            TileRect::new(100, 100, 107, 103),
            TileRect::new(96, 100, 99, 107),
            TileRect::new(92, 96, 99, 99),
            TileRect::new(100, 92, 103, 99),
        ];
        // Where the inner door begins and ends, turned by hand from (20, 2) and (20, 6).
        let doors = [
            [[420, 402], [420, 406]],
            [[394, 420], [398, 420]],
            [[380, 394], [380, 398]],
            [[402, 380], [406, 380]],
        ];
        for (rotation, (footprint, ends)) in (0..).zip(footprints.into_iter().zip(doors)) {
            let (world, serial) = raised(rotation);
            let house = read(&world, serial);
            assert_eq!(house.root.footprint, footprint, "{rotation}");
            let inner = house.portal("inner").expect("inner");
            let wall = house.walls.iter().find(|it| it.serial == inner.wall);
            let wall = wall.expect("its wall").wall;
            let along = |far: u16| {
                let far = i32::from(far);
                let [x, y] = wall.p0_q;
                let level = wall.p1_q[1] == y;
                if level { [x + far, y] } else { [x, y + far] }
            };
            let from = inner.portal.offset_q;
            let found = [along(from), along(from + inner.portal.width_q)];
            assert_eq!(found, ends, "{rotation}");
        }
    }

    #[test]
    fn a_plan_that_does_not_hold_together_changes_nothing() {
        let at = Point3D::new(100, 100, 0);
        let broken: [fn(&mut StructurePlan); 9] = [
            |it| it.cells.clear(),
            |it| it.cells[0].cell.max_q = it.cells[0].cell.min_q,
            |it| it.walls[0].wall.p1_q = [20, 1],
            |it| it.walls[0].cells = vec![9],
            |it| it.walls[0].wall.through.gas = 1_001,
            |it| it.portals[0].wall = 9,
            |it| it.portals[0].portal.offset_q = 17,
            |it| it.portals[0].portal.kind = WallPortalKind::Archway,
            |it| it.portals[1].key = it.portals[0].key,
        ];
        let mut world = EcsrWorld::new();
        for (nth, spoil) in broken.into_iter().enumerate() {
            let mut plan = house();
            spoil(&mut plan);
            let refused = world.raise_structure(LAND, at, 0, &plan);
            assert!(matches!(refused, Err(EcsrError::Structure(_))), "{nth}");
        }
        assert!(world.raise_structure(LAND, at, 4, &house()).is_err());
        let corner = Point3D::new(0, 0, 0);
        assert!(world.raise_structure(LAND, corner, 1, &house()).is_err());
        assert!(world.structures().is_empty());
        world
            .raise_structure(LAND, at, 0, &house())
            .expect("a house");
        let beside = Point3D::new(107, 103, 0);
        assert!(world.raise_structure(LAND, beside, 0, &house()).is_err());
        let clear = Point3D::new(108, 100, 0);
        world
            .raise_structure(LAND, clear, 0, &house())
            .expect("next door");
        assert!(world.raise_structure(Facet::Malas, at, 0, &house()).is_ok());
    }

    #[test]
    fn a_door_changes_what_it_lets_through_and_nothing_else() {
        let (mut world, serial) = raised(0);
        let before = read(&world, serial);
        let (hall, bedroom) = (cell(&before, "hall"), cell(&before, "bedroom"));
        let door = before.portal("inner").expect("inner").serial;
        let heard =
            |world: &EcsrWorld| read(world, serial).sound_between(Some(hall), Some(bedroom));
        assert_eq!(heard(&world), 200);
        for (state, left) in [
            (WallPortalState::Open, 1_000),
            (WallPortalState::Locked, 200),
            (WallPortalState::Barricaded, 100),
        ] {
            world.set_wall_portal(door, state).expect("it moves");
            assert_eq!(heard(&world), left, "{state:?}");
            assert!(world.set_wall_portal(door, state).is_err(), "again");
        }
        let destroyed = WallPortalState::Destroyed;
        assert!(world.set_wall_portal(door, destroyed).is_err());
        assert!(!world.air_is_unsettled());
        let outside = read(&world, serial).sound_between(None, Some(hall));
        assert_eq!(outside, 200, "through the front door");
    }

    #[test]
    fn a_wall_broken_through_between_rooms_leaves_both_indoors() {
        let (mut world, serial) = raised(0);
        let before = read(&world, serial);
        let inner = before.walls[1].serial;
        assert_eq!(world.strike_wall(inner, 60).expect("a blow"), None);
        assert!(world.strike_wall(inner, 0).is_err());
        let breach = world.strike_wall(inner, 60).expect("a blow");
        let breach = breach.expect("a breach");
        assert!(world.strike_wall(inner, 1).is_err(), "once");

        let after = read(&world, serial);
        let hole = after.portal("breach").expect("a breach");
        assert_eq!(hole.serial, breach);
        assert_eq!((hole.portal.offset_q, hole.portal.width_q), (8, 6));
        assert!(hole.portal.passable());
        assert_eq!(hole.cells, after.walls[1].cells);
        assert!(after.cells.iter().all(|it| it.dirty));
        assert!(
            world
                .set_wall_portal(breach, WallPortalState::Closed)
                .is_err()
        );

        assert!(world.air_is_unsettled());
        world.settle_air().expect("the air settles");
        assert!(!world.air_is_unsettled());
        assert!(world.settle_air().is_err(), "nothing left to settle");
        let after = read(&world, serial);
        let indoor = |it: &StructureCell| it.cell.enclosure == Enclosure::Indoor && !it.dirty;
        assert!(after.cells.iter().all(indoor));

        // The weather comes in through the outer wall, and through that hole to the hall.
        world
            .strike_wall(after.walls[2].serial, 100)
            .expect("a blow");
        world.settle_air().expect("the air settles");
        let after = read(&world, serial);
        let open = |it: &StructureCell| it.cell.enclosure == Enclosure::SemiOpen;
        assert!(after.cells.iter().all(open));
    }

    #[test]
    fn where_nobody_fits_beside_the_door_it_falls_with_the_wall() {
        let mut plan = house();
        plan.portals[1].portal.offset_q = 3;
        plan.portals[1].portal.width_q = 10;
        let mut world = EcsrWorld::new();
        let at = Point3D::new(100, 100, 0);
        let serial = world.raise_structure(LAND, at, 0, &plan).expect("a house");
        let wall = read(&world, serial).walls[1].serial;
        assert_eq!(world.strike_wall(wall, 100).expect("a blow"), None);
        let after = read(&world, serial);
        let door = after.portal("inner").expect("inner");
        assert_eq!(door.portal.state, WallPortalState::Destroyed);
        assert!(door.portal.passable());
        let open = WallPortalState::Open;
        assert!(world.set_wall_portal(door.serial, open).is_err());
    }

    #[test]
    fn smoke_evens_out_between_rooms_and_none_is_lost() {
        let (mut world, serial) = raised(0);
        let house = read(&world, serial);
        let (hall, bedroom) = (cell(&house, "hall"), cell(&house, "bedroom"));
        let door = house.portal("inner").expect("inner").serial;
        let front = house.portal("front").expect("front").serial;
        // Only the inner door lets any through: the front one is walled up for this test.
        let sealed = |world: &EcsrWorld| {
            let mut house = read(world, serial);
            house.portals.retain(|it| it.serial != front);
            house
        };
        world
            .set_wall_portal(door, WallPortalState::Open)
            .expect("open");
        let mut smoke = BTreeMap::from([(hall, 1_000_000)]);
        let mut before = 0;
        for _ in 0..200 {
            sealed(&world).spread_gas(&mut smoke);
            assert_eq!(smoke.values().sum::<u64>(), 1_000_000);
            assert!(smoke[&bedroom] >= before, "it never goes back");
            before = smoke[&bedroom];
        }
        // The bedroom is 12 of the 32 quanta: that much of it, but for what rounding holds back.
        assert!((374_900..=375_000).contains(&before), "{before}");

        let mut smoke = BTreeMap::from([(hall, 1_000_000)]);
        world
            .set_wall_portal(front, WallPortalState::Open)
            .expect("open");
        for _ in 0..200 {
            read(&world, serial).spread_gas(&mut smoke);
        }
        assert!(smoke.values().sum::<u64>() < 100_000, "{smoke:?}");
    }

    #[test]
    fn repairing_a_breached_wall_seals_the_hole_and_restores_indoor_enclosure() {
        let mut plan = house();
        // Give hall and bedroom a full walled perimeter so settle_air can re-seal them.
        plan.walls = vec![
            wall(3, [0, 0], [20, 0], &[0]),
            wall(4, [0, 16], [20, 16], &[0]),
            wall(5, [0, 0], [0, 16], &[0]),
            wall(6, [20, 0], [20, 16], &[0, 1]),
            wall(7, [20, 0], [32, 0], &[1]),
            wall(8, [20, 16], [32, 16], &[1]),
            wall(9, [32, 0], [32, 16], &[1]),
        ];
        plan.portals = vec![door("front", 10, 0, 2), door("inner", 11, 3, 2)];

        let mut world = EcsrWorld::new();
        let at = Point3D::new(100, 100, 0);
        let serial = world.raise_structure(LAND, at, 0, &plan).expect("a house");
        let before = read(&world, serial);
        let outer = before.walls[6].serial;

        // Break the bedroom's outer wall: bedroom opens to the weather while hall stays indoor.
        let breach = world
            .strike_wall(outer, 100)
            .expect("strike")
            .expect("a breach");
        world.settle_air().expect("settle open");
        let mid = read(&world, serial);
        assert_eq!(
            mid.cell("bedroom").expect("bedroom").cell.enclosure,
            Enclosure::SemiOpen
        );
        assert_eq!(
            mid.cell("hall").expect("hall").cell.enclosure,
            Enclosure::Indoor
        );

        // Partial repair keeps the breach until full hp is restored.
        assert!(world.repair_wall(outer, 0).is_err());
        world.repair_wall(outer, 40).expect("partial");
        assert!(!world.air_is_unsettled());
        assert!(
            read(&world, serial)
                .portals
                .iter()
                .any(|p| p.serial == breach)
        );

        // Full repair despawns the breach and marks adjacent cells dirty.
        world.repair_wall(outer, 60).expect("full");
        assert!(world.repair_wall(outer, 1).is_err(), "already whole");
        assert!(world.air_is_unsettled());
        assert!(
            !read(&world, serial)
                .portals
                .iter()
                .any(|p| p.serial == breach)
        );

        world.settle_air().expect("settle sealed");
        assert!(
            read(&world, serial)
                .cells
                .iter()
                .all(|it| it.cell.enclosure == Enclosure::Indoor && !it.dirty)
        );
    }

    #[test]
    fn demolishing_a_building_frees_its_footprint_for_another() {
        let (mut world, serial) = raised(0);
        let at = Point3D::new(100, 100, 0);
        assert!(world.raise_structure(LAND, at, 0, &house()).is_err());
        world.demolish_structure(serial).expect("demolish");
        assert!(world.structure(serial).is_none());
        assert!(world.structures().is_empty());
        assert!(world.demolish_structure(serial).is_err());
        let rebuilt = world
            .raise_structure(LAND, at, 0, &house())
            .expect("rebuilt");
        assert!(world.structure(rebuilt).is_some());
    }

    #[test]
    fn semi_open_porch_vents_smoke_to_outside_by_itself() {
        let mut porch = room("porch", 1, [0, 0], [16, 12]);
        porch.cell.enclosure = Enclosure::SemiOpen;
        // Only one back wall; three sides open to outside.
        let plan = StructurePlan {
            blueprint: "porch".to_owned(),
            blueprint_hash: [9; 32],
            cells: vec![porch],
            walls: vec![wall(2, [0, 0], [16, 0], &[0])],
            portals: vec![],
            stairs: Vec::new(),
        };
        let mut world = EcsrWorld::new();
        let serial = world
            .raise_structure(LAND, Point3D::new(50, 50, 0), 0, &plan)
            .expect("porch");
        let built = read(&world, serial);
        let porch_id = cell(&built, "porch");
        let mut smoke = BTreeMap::from([(porch_id, 1_000_000)]);
        for _ in 0..20 {
            built.spread_gas(&mut smoke);
        }
        assert!(smoke[&porch_id] < 10_000, "porch should vent: {smoke:?}");
    }

    #[test]
    fn walls_block_steps_until_a_door_opens_or_the_wall_breaks() {
        // Align front and inner doors to whole tiles (offset=4, width=4 -> quanta 4..8) and add an
        // open window at offset=12..16 along the front wall.
        let mut plan = house();
        plan.portals[0].portal.offset_q = 4;
        plan.portals[1].portal.offset_q = 4;
        plan.portals.push(PlannedPortal {
            key: 30,
            name: "window".to_owned(),
            wall: 0,
            portal: WallPortal {
                offset_q: 12,
                width_q: 4,
                sill_mm: 1_000,
                head_mm: 2_000,
                kind: WallPortalKind::Window,
                state: WallPortalState::Open,
                leaf: Permeability {
                    sight: 0,
                    sound: 150,
                    gas: 50,
                    heat: 100,
                },
            },
        });
        let mut world = EcsrWorld::new();
        let at = Point3D::new(100, 100, 0);
        let serial = world.raise_structure(LAND, at, 0, &plan).expect("house");
        let built = read(&world, serial);
        let front = built.portal("front").expect("front").serial;
        let inner = built.portal("inner").expect("inner").serial;
        let partition = built.walls[1].serial;

        // Solid wall at tile x=100 (centre 402): blocked.
        let ann = world
            .spawn_mobile("Ann", Some("Human"), LAND, Point3D::new(100, 99, 0), None)
            .expect("ann");
        assert!(matches!(
            world.step_target(ann, Direction::South),
            Err(EcsrError::Barred(who)) if who == ann
        ));

        // Closed front door at tile x=101 (centre 406 in [404, 408]): blocks living, lets ghost pass.
        world
            .set_mobile_position(ann, LAND, Point3D::new(101, 99, 0))
            .expect("move");
        assert!(matches!(
            world.step_target(ann, Direction::South),
            Err(EcsrError::Barred(who)) if who == ann
        ));
        assert!(world.structure_blocks_step(
            LAND,
            Point3D::new(101, 99, 0),
            Point3D::new(101, 100, 0),
            false
        ));
        assert!(!world.structure_blocks_step(
            LAND,
            Point3D::new(101, 99, 0),
            Point3D::new(101, 100, 0),
            true
        ));

        // Barricaded door blocks even ghosts.
        world
            .set_wall_portal(front, WallPortalState::Barricaded)
            .expect("barricade");
        assert!(world.structure_blocks_step(
            LAND,
            Point3D::new(101, 99, 0),
            Point3D::new(101, 100, 0),
            true
        ));

        // Opening front door lets Ann step into the hall.
        world
            .set_wall_portal(front, WallPortalState::Open)
            .expect("open");
        assert_eq!(
            world.step_target(ann, Direction::South).expect("step in"),
            Point3D::new(101, 100, 0)
        );
        assert_eq!(
            world
                .structure_cell_at(LAND, Point3D::new(101, 100, 0))
                .expect("in hall")
                .1
                .name,
            "hall"
        );

        // Open window at tile x=103 (centre 414 in [412, 416]) still blocks movement.
        world
            .set_mobile_position(ann, LAND, Point3D::new(103, 99, 0))
            .expect("window");
        assert!(matches!(
            world.step_target(ann, Direction::South),
            Err(EcsrError::Barred(_))
        ));

        // Inner door at x=420, y in [404, 408] (tile y=101, centre 406) starts closed -> blocks.
        world
            .set_mobile_position(ann, LAND, Point3D::new(104, 101, 0))
            .expect("by inner");
        assert!(world.step_target(ann, Direction::East).is_err());
        world
            .set_wall_portal(inner, WallPortalState::Open)
            .expect("open inner");
        assert_eq!(
            world
                .step_target(ann, Direction::East)
                .expect("into bedroom"),
            Point3D::new(105, 101, 0)
        );

        // Breaching the partition opens a passable hole in the widest free stretch (y in [408, 416]).
        world
            .set_wall_portal(inner, WallPortalState::Closed)
            .expect("shut inner");
        let breach = world
            .strike_wall(partition, 100)
            .expect("strike")
            .expect("breach");
        let built = read(&world, serial);
        let hole = built
            .portals
            .iter()
            .find(|p| p.serial == breach)
            .expect("hole");
        // Widest free stretch is [8, 16] (len 8), breach width 6 centred at offset 9..15 => qy 409..415.
        // Tile y=103 has centre qy=414, strictly inside (409, 415).
        assert_eq!((hole.portal.offset_q, hole.portal.width_q), (9, 6));
        world
            .set_mobile_position(ann, LAND, Point3D::new(104, 103, 0))
            .expect("by breach");
        assert_eq!(
            world
                .step_target(ann, Direction::East)
                .expect("through breach"),
            Point3D::new(105, 103, 0)
        );
    }

    #[test]
    fn walls_and_closed_doors_block_sight_while_open_portals_and_windows_let_it_through() {
        let mut plan = house();
        plan.portals[0].portal.offset_q = 4;
        plan.portals[1].portal.offset_q = 4;
        plan.portals.push(PlannedPortal {
            key: 30,
            name: "window".to_owned(),
            wall: 0,
            portal: WallPortal {
                offset_q: 12,
                width_q: 4,
                sill_mm: 1_000,
                head_mm: 2_000,
                kind: WallPortalKind::Window,
                state: WallPortalState::Open,
                leaf: Permeability {
                    sight: 0,
                    sound: 150,
                    gas: 50,
                    heat: 100,
                },
            },
        });
        let mut world = EcsrWorld::new();
        let serial = world
            .raise_structure(LAND, Point3D::new(100, 100, 0), 0, &plan)
            .expect("house");
        let built = read(&world, serial);
        let front = built.portal("front").expect("front").serial;
        let window = built.portal("window").expect("window").serial;

        let out_door = Point3D::new(101, 99, 0);
        let in_door = Point3D::new(101, 100, 0);
        let out_win = Point3D::new(103, 99, 0);
        let in_win = Point3D::new(103, 100, 0);
        let in_bed = Point3D::new(106, 101, 0);

        // Closed front door blocks sight and barred_between reports true.
        assert_eq!(world.structure_sight_between(LAND, out_door, in_door), 0);
        assert!(world.barred_between(LAND, out_door, in_door));

        // Open window lets sight through (1_000) and barred_between reports false.
        assert_eq!(world.structure_sight_between(LAND, out_win, in_win), 1_000);
        assert!(!world.barred_between(LAND, out_win, in_win));

        // Closing the window shutter blocks sight.
        world
            .set_wall_portal(window, WallPortalState::Closed)
            .expect("close window");
        assert_eq!(world.structure_sight_between(LAND, out_win, in_win), 0);
        assert!(world.barred_between(LAND, out_win, in_win));

        // Opening front door clears sight through it.
        world
            .set_wall_portal(front, WallPortalState::Open)
            .expect("open front");
        assert_eq!(
            world.structure_sight_between(LAND, out_door, in_door),
            1_000
        );
        assert!(!world.barred_between(LAND, out_door, in_door));

        // Sound between two outdoor tiles returns None; between hall and bedroom returns Some.
        assert_eq!(world.structure_sound_between(LAND, out_door, out_win), None);
        assert_eq!(
            world.structure_sound_between(LAND, in_door, in_bed),
            Some(200)
        );
    }

    #[test]
    fn fire_spreads_smoke_and_heat_ignites_timber_and_spares_stone() {
        let mut plan = house();
        // Make interior partition flammable timber (hp 600, flammability 650) and exterior walls
        // non-flammable stone (hp 2400, flammability 0).
        for w in &mut plan.walls {
            if w.cells.len() == 2 {
                w.wall.hp = 600;
                w.wall.max_hp = 600;
                w.wall.flammability = 650;
                w.wall.through.heat = 200;
            } else {
                w.wall.hp = 2_400;
                w.wall.max_hp = 2_400;
                w.wall.flammability = 0;
                w.wall.through.heat = 50;
            }
        }
        let mut world = EcsrWorld::new();
        let building = world
            .raise_structure(Facet::Trammel, Point3D::new(100, 100, 0), 0, &plan)
            .expect("raised");
        assert!(!world.has_active_atmosphere());
        assert!(world.step_structure_atmosphere().is_err());

        let before = read(&world, building);
        let hall = cell(&before, "hall");
        let bedroom = cell(&before, "bedroom");
        world
            .inject_cell_atmosphere(hall, 20_000, 400_000)
            .expect("injected fire");
        assert!(world.has_active_atmosphere());

        for _ in 0..12 {
            if !world.has_active_atmosphere() {
                break;
            }
            world.step_structure_atmosphere().expect("step");
        }

        let after = read(&world, building);
        let partition = after
            .walls
            .iter()
            .find(|w| w.cells.len() == 2)
            .expect("partition");
        assert_eq!(
            partition.wall.hp, 0,
            "flammable timber partition burns through"
        );
        assert!(
            after
                .portals
                .iter()
                .any(|p| p.wall == partition.serial && p.portal.kind == WallPortalKind::Breach),
            "burned partition opens a breach"
        );
        for ext in after.walls.iter().filter(|w| w.cells.len() == 1) {
            assert_eq!(ext.wall.hp, 2_400, "non-flammable stone wall is spared");
        }
        let bed_atmo = after
            .cells
            .iter()
            .find(|c| c.serial == bedroom)
            .expect("bedroom")
            .atmosphere;
        assert!(bed_atmo.smoke > 0, "smoke reached bedroom");
        assert!(
            bed_atmo.heat_milli_c > AMBIENT_HEAT_MILLI_C,
            "heat reached bedroom"
        );
    }

    #[test]
    fn small_smoke_and_heat_settle_back_to_ambient_and_detach_component() {
        let (mut world, building) = raised(0);
        let hall = cell(&read(&world, building), "hall");
        world
            .inject_cell_atmosphere(hall, 5, 1_500)
            .expect("small puff");
        assert!(world.has_active_atmosphere());
        for _ in 0..20 {
            if !world.has_active_atmosphere() {
                break;
            }
            world.step_structure_atmosphere().expect("step");
        }
        assert!(
            !world.has_active_atmosphere(),
            "quiet rooms detach CellAtmosphere so idle ticks do zero writes"
        );
    }
}
