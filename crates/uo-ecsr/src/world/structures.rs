//! Buildings of rooms in the world (RFC-0065 §4): raising one from its compiled plan, working its
//! doors, breaking its walls, and what its graph of rooms and portals lets through.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use uo_types::TileRect;

use super::*;
use crate::components::{
    AMBIENT_HEAT_MILLI_C, AirtightDirty, BlueprintKey, BoundarySegment, BoundedBy, CellAtmosphere,
    Connects, Enclosure, HEAT_HAZARD_MILLI_C, HostedIn, IGNITION_HEAT_MILLI_C, PartOfStructure,
    Permeability, PlannedPortal, SMOKE_HAZARD_THRESHOLD, SpaceCell, Structure, StructureCell,
    StructurePlan, StructurePortal, StructureRoot, StructureStair, StructureWall, TILE_Q,
    WallPortal, WallPortalKind, WallPortalState,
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

/// Chunk shift (`2^5 = 32` tiles) for the observer-maintained BIM-lite footprint index.
const STRUCTURE_CHUNK_SHIFT: u16 = 5;

#[derive(Debug, Default)]
struct StructureSpatialIndex {
    entries: BTreeMap<Serial, (Facet, TileRect)>,
    chunks: BTreeMap<(Facet, u16, u16), BTreeSet<Serial>>,
}

impl StructureSpatialIndex {
    fn upsert(&mut self, serial: Serial, facet: Facet, footprint: TileRect) {
        if let Some(&(old_facet, old_rect)) = self.entries.get(&serial) {
            if old_facet == facet && old_rect == footprint {
                return;
            }
            self.unlink_chunks(serial, old_facet, old_rect);
        }
        self.entries.insert(serial, (facet, footprint));
        let (cx0, cy0, cx1, cy1) = Self::chunk_bounds(footprint);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                self.chunks
                    .entry((facet, cx, cy))
                    .or_default()
                    .insert(serial);
            }
        }
    }

    fn remove(&mut self, serial: Serial) {
        if let Some((old_facet, old_rect)) = self.entries.remove(&serial) {
            self.unlink_chunks(serial, old_facet, old_rect);
        }
    }

    fn unlink_chunks(&mut self, serial: Serial, facet: Facet, rect: TileRect) {
        let (cx0, cy0, cx1, cy1) = Self::chunk_bounds(rect);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                let key = (facet, cx, cy);
                let remove_bucket = if let Some(bucket) = self.chunks.get_mut(&key) {
                    bucket.remove(&serial);
                    bucket.is_empty()
                } else {
                    false
                };
                if remove_bucket {
                    self.chunks.remove(&key);
                }
            }
        }
    }

    fn footprints_in_rect(&self, facet: Facet, query: TileRect) -> Vec<(Serial, TileRect)> {
        let (cx0, cy0, cx1, cy1) = Self::chunk_bounds(query);
        let mut seen = BTreeSet::new();
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                if let Some(bucket) = self.chunks.get(&(facet, cx, cy)) {
                    for &serial in bucket {
                        seen.insert(serial);
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(seen.len());
        for serial in seen {
            if let Some(&(f, rect)) = self.entries.get(&serial)
                && f == facet
                && overlap(rect, query)
            {
                out.push((serial, rect));
            }
        }
        out
    }

    const fn chunk_bounds(rect: TileRect) -> (u16, u16, u16, u16) {
        (
            rect.min_x >> STRUCTURE_CHUNK_SHIFT,
            rect.min_y >> STRUCTURE_CHUNK_SHIFT,
            rect.max_x >> STRUCTURE_CHUNK_SHIFT,
            rect.max_y >> STRUCTURE_CHUNK_SHIFT,
        )
    }
}

/// Shared handle to the observer-maintained BIM-lite footprint spatial index.
#[derive(Debug, Default)]
pub(crate) struct SharedStructureIndex(Rc<RefCell<StructureSpatialIndex>>);

impl SharedStructureIndex {
    pub(crate) fn new() -> Self {
        Self(Rc::new(RefCell::new(StructureSpatialIndex::default())))
    }

    pub(crate) fn share(&self) -> Self {
        Self(Rc::clone(&self.0))
    }

    pub(crate) fn upsert(&self, serial: Serial, facet: Facet, footprint: TileRect) {
        self.0.borrow_mut().upsert(serial, facet, footprint);
    }

    pub(crate) fn remove(&self, serial: Serial) {
        self.0.borrow_mut().remove(serial);
    }

    pub(crate) fn footprints_in_rect(
        &self,
        facet: Facet,
        query: TileRect,
    ) -> Vec<(Serial, TileRect)> {
        self.0.borrow().footprints_in_rect(facet, query)
    }

    pub(crate) fn serials_in_rect(&self, facet: Facet, query: TileRect) -> Vec<Serial> {
        self.footprints_in_rect(facet, query)
            .into_iter()
            .map(|(serial, _)| serial)
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StructureGone {
    Nothing,
    Root,
    Facet,
}

/// Registers Flecs observers that keep `index` in sync with `StructureRoot` and `(InFacet, _)`
/// across direct mutations, `apply_fact`, snapshots, and op-log replay (RFC-0033 §4.2 / RFC-0065).
pub(super) fn observe_structures(
    world: &World,
    index: &SharedStructureIndex,
    facets: &BTreeMap<Facet, Entity>,
) {
    let facets: Rc<[(Entity, Facet)]> = facets.iter().map(|(&facet, &id)| (id, facet)).collect();
    let watch = |gone: StructureGone| {
        let index = index.share();
        let facets = Rc::clone(&facets);
        move |view: EntityView<'_>, (): ()| sync_structure_index(&index, view, &facets, gone)
    };

    world
        .observer::<flecs::OnSet, ()>()
        .with(StructureRoot::id())
        .each_entity(watch(StructureGone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with(StructureRoot::id())
        .each_entity(watch(StructureGone::Root));
    world
        .observer::<flecs::OnAdd, ()>()
        .with((InFacet::id(), flecs::Wildcard::ID))
        .each_entity(watch(StructureGone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with((InFacet::id(), flecs::Wildcard::ID))
        .each_entity(watch(StructureGone::Facet));
}

fn sync_structure_index(
    index: &SharedStructureIndex,
    view: EntityView<'_>,
    facets: &[(Entity, Facet)],
    gone: StructureGone,
) {
    let Some(serial) = view.try_get::<&SerialComponent>(|s| s.0) else {
        return;
    };
    let footprint = if gone == StructureGone::Root {
        None
    } else {
        view.try_get::<&StructureRoot>(|r| r.footprint)
    };
    let facet = if gone == StructureGone::Facet {
        None
    } else {
        facets
            .iter()
            .find(|&&(fid, _)| view.has((InFacet::id(), fid)))
            .map(|&(_, f)| f)
    };
    match (facet, footprint) {
        (Some(facet), Some(footprint)) => index.upsert(serial, facet, footprint),
        _ => index.remove(serial),
    }
}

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

    /// Computes deterministic environmental hazard damage (`(mobile_serial, damage_hits)`) for
    /// living mobiles currently standing inside a BIM-lite cell with hazardous smoke or heat.
    /// Resolves the owning building serial of any structure part (`SpaceCell`, `BoundarySegment`,
    /// `WallPortal`, or `VerticalLink`) in O(1) via Flecs `PartOfStructure` relation lookup.
    #[must_use]
    pub fn structure_serial_of_part(&self, part: Serial) -> Option<Serial> {
        let id = self.lookup_id(part).ok()?;
        let building = self
            .world
            .entity_from_id(id)
            .target(PartOfStructure::id(), 0)?;
        building.try_get::<&SerialComponent>(|s| s.0)
    }

    /// Returns sorted `(serial, footprint)` pairs of buildings on `facet` overlapping `rect`,
    /// answered by the observer-maintained spatial index without hydrating any building.
    #[must_use]
    pub fn structure_footprints_in_rect(
        &self,
        facet: Facet,
        rect: TileRect,
    ) -> Vec<(Serial, TileRect)> {
        self.structure_index.footprints_in_rect(facet, rect)
    }

    /// Returns sorted serials of buildings on `facet` overlapping `rect`, answered by the
    /// observer-maintained spatial index without hydrating any building.
    #[must_use]
    pub fn structure_serials_in_rect(&self, facet: Facet, rect: TileRect) -> Vec<Serial> {
        self.structure_index.serials_in_rect(facet, rect)
    }

    /// Returns sorted serials of only those buildings that currently have at least one room with
    /// an active [`CellAtmosphere`], derived from the sparse cached `active_atmospheres` query
    /// and O(1) `PartOfStructure` target lookups.
    #[must_use]
    pub fn active_atmosphere_structure_serials(&self) -> Vec<Serial> {
        let mut active_cells = Vec::new();
        self.queries
            .active_atmospheres
            .each(|serial| active_cells.push(serial.0));
        let mut structures = BTreeSet::new();
        for cell in active_cells {
            if let Some(building) = self.structure_serial_of_part(cell) {
                structures.insert(building);
            }
        }
        structures.into_iter().collect()
    }

    /// Returns an empty list immediately when no structure has an active atmosphere.
    /// Queries only buildings with active `CellAtmosphere` rooms and only mobiles inside their
    /// local [`SpatialGrid`] bounds.
    #[must_use]
    pub fn structure_atmosphere_hazards(&self) -> Vec<(Serial, u16)> {
        if !self.has_active_atmosphere() {
            return Vec::new();
        }
        let mut hazards_by_mobile: BTreeMap<Serial, u16> = BTreeMap::new();
        for building_serial in self.active_atmosphere_structure_serials() {
            let Some(s) = self.structure(building_serial) else {
                continue;
            };
            if !s.cells.iter().any(|c| {
                c.atmosphere.smoke >= SMOKE_HAZARD_THRESHOLD
                    || c.atmosphere.heat_milli_c >= HEAT_HAZARD_MILLI_C
            }) {
                continue;
            }
            let fp = s.root.footprint;
            let cx =
                u16::try_from((u32::from(fp.min_x) + u32::from(fp.max_x)) / 2).unwrap_or(fp.min_x);
            let cy =
                u16::try_from((u32::from(fp.min_y) + u32::from(fp.max_y)) / 2).unwrap_or(fp.min_y);
            let half_x = fp.max_x.saturating_sub(fp.min_x) / 2 + 1;
            let half_y = fp.max_y.saturating_sub(fp.min_y) / 2 + 1;
            let radius = half_x.max(half_y);
            let center = Point3D::new(cx, cy, s.root.origin.z);
            for mobile in self.grid.mobiles_in_range(s.facet, center, radius) {
                if hazards_by_mobile.contains_key(&mobile) {
                    continue;
                }
                let Ok(vitals) = self.vitals_of(mobile) else {
                    continue;
                };
                if vitals.hits == 0 {
                    continue;
                }
                let Ok(id) = self.lookup_id(mobile) else {
                    continue;
                };
                let Some(pos) = self.world.entity_from_id(id).try_get::<&Position>(|p| p.0) else {
                    continue;
                };
                if !fp.contains(pos.x, pos.y) {
                    continue;
                }
                if let Some(cell) = s.cell_at(pos) {
                    let smoke_dmg = if cell.atmosphere.smoke >= SMOKE_HAZARD_THRESHOLD {
                        (cell.atmosphere.smoke / SMOKE_HAZARD_THRESHOLD).min(10)
                    } else {
                        0
                    };
                    let heat_dmg = if cell.atmosphere.heat_milli_c >= HEAT_HAZARD_MILLI_C {
                        u32::try_from((cell.atmosphere.heat_milli_c - 55_000) / 20_000)
                            .unwrap_or(0)
                            .min(15)
                    } else {
                        0
                    };
                    let total = smoke_dmg.saturating_add(heat_dmg);
                    if total > 0 {
                        hazards_by_mobile.insert(mobile, u16::try_from(total).unwrap_or(u16::MAX));
                    }
                }
            }
        }
        hazards_by_mobile.into_iter().collect()
    }

    /// Applies deterministic environmental smoke/heat damage to `mobile`'s [`Vitals`], clamping
    /// `hits` at `0` and returning the updated hit points.
    pub fn apply_atmosphere_hazard_damage(
        &mut self,
        mobile: Serial,
        damage: u16,
    ) -> Result<u16, EcsrError> {
        let id = self.lookup_id(mobile)?;
        let mut vitals = self.vitals_of(mobile)?;
        vitals.hits = vitals.hits.saturating_sub(damage);
        self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        Ok(vitals.hits)
    }

    /// 3D pathfinding helper: returns `(target_cell_serial, target_center_pos)` for every
    /// [`VerticalLink`] stair reachable from the room containing `pos` on `facet`.
    #[must_use]
    pub fn structure_stairs_at(&self, facet: Facet, pos: Point3D) -> Vec<(Serial, Point3D)> {
        let mut targets = Vec::new();
        let point_rect = TileRect::new(pos.x, pos.y, pos.x, pos.y);
        for serial in self.structure_index.serials_in_rect(facet, point_rect) {
            let Some(s) = self.structure(serial) else {
                continue;
            };
            let Some(here) = s.cell_at(pos) else {
                continue;
            };
            for stair in &s.stairs {
                let other = if stair.cells.len() == 2 {
                    if stair.cells[0] == here.serial {
                        Some(stair.cells[1])
                    } else if stair.cells[1] == here.serial {
                        Some(stair.cells[0])
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(target_serial) = other
                    && let Some(target_cell) = s.cells.iter().find(|c| c.serial == target_serial)
                {
                    let cx_q = (i64::from(target_cell.cell.min_q[0])
                        + i64::from(target_cell.cell.max_q[0]))
                        / 2;
                    let cy_q = (i64::from(target_cell.cell.min_q[1])
                        + i64::from(target_cell.cell.max_q[1]))
                        / 2;
                    let tx = u16::try_from(cx_q.div_euclid(i64::from(TILE_Q))).unwrap_or(pos.x);
                    let ty = u16::try_from(cy_q.div_euclid(i64::from(TILE_Q))).unwrap_or(pos.y);
                    let tz = i8::try_from(target_cell.cell.floor_z_mm / 100).unwrap_or(pos.z);
                    targets.push((target_serial, Point3D::new(tx, ty, tz)));
                }
            }
        }
        targets.sort_unstable_by_key(|&(serial, _)| serial);
        targets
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
        let query = expand_one_tile(TileRect::new(
            a.x.min(b.x),
            a.y.min(b.y),
            a.x.max(b.x),
            a.y.max(b.y),
        ));
        self.structure_index
            .serials_in_rect(facet, query)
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
mod tests;
