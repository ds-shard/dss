//! Observer-maintained BIM-lite footprint and room occupancy spatial index (RFC-0065).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use flecs_ecs::prelude::*;

use super::*;

/// Chunk shift (`2^5 = 32` tiles) for the observer-maintained BIM-lite footprint index.
const STRUCTURE_CHUNK_SHIFT: u16 = 5;

#[derive(Debug, Default)]
struct StructureSpatialIndex {
    /// Building serial -> `(facet, footprint, origin_z)`.
    entries: BTreeMap<Serial, (Facet, TileRect, i8)>,
    chunks: BTreeMap<(Facet, u16, u16), BTreeSet<Serial>>,
    /// The buildings with walls of their own, and not on the map.
    walled: BTreeSet<Serial>,
    /// Building serial -> `(cell_serial -> SpaceCell)` cached for O(1) mobile occupancy resolution.
    structure_cells: BTreeMap<Serial, BTreeMap<Serial, SpaceCell>>,
    /// Reverse lookup `cell_serial -> building_serial`.
    cell_owner: BTreeMap<Serial, Serial>,
    /// Positioned mobiles tracked by observer -> `(facet, pos)`.
    mobile_pos: BTreeMap<Serial, (Facet, Point3D)>,
    /// Derived room occupancy: `mobile_serial -> (building_serial, cell_serial)`.
    mobile_cell: BTreeMap<Serial, (Serial, Serial)>,
    /// Derived room occupancy reverse map: `cell_serial -> {mobile_serials}`.
    cell_mobiles: BTreeMap<Serial, BTreeSet<Serial>>,
}

impl StructureSpatialIndex {
    fn upsert_structure(
        &mut self,
        serial: Serial,
        facet: Facet,
        footprint: TileRect,
        origin_z: i8,
    ) {
        if let Some(&(old_facet, old_rect, old_z)) = self.entries.get(&serial) {
            if old_facet == facet && old_rect == footprint && old_z == origin_z {
                return;
            }
            self.unlink_chunks(serial, old_facet, old_rect);
        }
        self.entries.insert(serial, (facet, footprint, origin_z));
        let (cx0, cy0, cx1, cy1) = Self::chunk_bounds(footprint);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                self.chunks
                    .entry((facet, cx, cy))
                    .or_default()
                    .insert(serial);
            }
        }
        self.refresh_mobiles_in_footprint(facet, footprint);
    }

    fn remove_structure(&mut self, serial: Serial) {
        self.walled.remove(&serial);
        if let Some((old_facet, old_rect, _)) = self.entries.remove(&serial) {
            self.unlink_chunks(serial, old_facet, old_rect);
            if let Some(cells) = self.structure_cells.remove(&serial) {
                for cell_serial in cells.keys() {
                    self.cell_owner.remove(cell_serial);
                    if let Some(mobiles) = self.cell_mobiles.remove(cell_serial) {
                        for m in mobiles {
                            self.mobile_cell.remove(&m);
                        }
                    }
                }
            }
            self.refresh_mobiles_in_footprint(old_facet, old_rect);
        }
    }

    fn upsert_cell(&mut self, building: Serial, cell_serial: Serial, cell: SpaceCell) {
        if let Some(old_building) = self.cell_owner.insert(cell_serial, building)
            && old_building != building
            && let Some(old_map) = self.structure_cells.get_mut(&old_building)
        {
            old_map.remove(&cell_serial);
        }
        self.structure_cells
            .entry(building)
            .or_default()
            .insert(cell_serial, cell);
        if let Some(&(facet, footprint, _)) = self.entries.get(&building) {
            self.refresh_mobiles_in_footprint(facet, footprint);
        }
    }

    fn remove_cell(&mut self, cell_serial: Serial) {
        if let Some(building) = self.cell_owner.remove(&cell_serial) {
            if let Some(map) = self.structure_cells.get_mut(&building) {
                map.remove(&cell_serial);
                if map.is_empty() {
                    self.structure_cells.remove(&building);
                }
            }
            if let Some(mobiles) = self.cell_mobiles.remove(&cell_serial) {
                for m in mobiles {
                    self.mobile_cell.remove(&m);
                    if let Some(&(facet, pos)) = self.mobile_pos.get(&m) {
                        self.rebind_mobile(m, facet, pos);
                    }
                }
            }
        }
    }

    fn upsert_mobile(&mut self, mobile: Serial, facet: Facet, pos: Point3D) {
        self.mobile_pos.insert(mobile, (facet, pos));
        self.rebind_mobile(mobile, facet, pos);
    }

    fn remove_mobile(&mut self, mobile: Serial) {
        self.mobile_pos.remove(&mobile);
        self.detach_mobile_cell(mobile);
    }

    fn remove_entity(&mut self, serial: Serial) {
        self.remove_structure(serial);
        self.remove_cell(serial);
        self.remove_mobile(serial);
    }

    fn detach_mobile_cell(&mut self, mobile: Serial) {
        if let Some((_, old_cell)) = self.mobile_cell.remove(&mobile) {
            let empty = if let Some(set) = self.cell_mobiles.get_mut(&old_cell) {
                set.remove(&mobile);
                set.is_empty()
            } else {
                false
            };
            if empty {
                self.cell_mobiles.remove(&old_cell);
            }
        }
    }

    fn rebind_mobile(&mut self, mobile: Serial, facet: Facet, pos: Point3D) {
        let resolved = self.resolve_cell_at(facet, pos);
        if self.mobile_cell.get(&mobile).copied() == resolved {
            return;
        }
        self.detach_mobile_cell(mobile);
        if let Some((building, cell)) = resolved {
            self.mobile_cell.insert(mobile, (building, cell));
            self.cell_mobiles.entry(cell).or_default().insert(mobile);
        }
    }

    fn refresh_mobiles_in_footprint(&mut self, facet: Facet, footprint: TileRect) {
        let affected: Vec<(Serial, Point3D)> = self
            .mobile_pos
            .iter()
            .filter_map(|(&m, &(f, pos))| {
                (f == facet && footprint.contains(pos.x, pos.y)).then_some((m, pos))
            })
            .collect();
        for (m, pos) in affected {
            self.rebind_mobile(m, facet, pos);
        }
    }

    fn resolve_cell_at(&self, facet: Facet, pos: Point3D) -> Option<(Serial, Serial)> {
        let point_rect = TileRect::new(pos.x, pos.y, pos.x, pos.y);
        let qx = i32::from(pos.x) * TILE_Q + TILE_Q / 2;
        let qy = i32::from(pos.y) * TILE_Q + TILE_Q / 2;
        for (building, _) in self.footprints_in_rect(facet, point_rect) {
            let Some(&(_, _, origin_z)) = self.entries.get(&building) else {
                continue;
            };
            let Some(cells) = self.structure_cells.get(&building) else {
                continue;
            };
            let pos_z_mm = i32::from(pos.z) * 100;
            let origin_z_mm = i32::from(origin_z) * 100;
            let mut best: Option<(i32, Serial)> = None;
            for (&cell_serial, cell) in cells {
                if qx >= cell.min_q[0]
                    && qx < cell.max_q[0]
                    && qy >= cell.min_q[1]
                    && qy < cell.max_q[1]
                {
                    let floor_mm = origin_z_mm.saturating_add(cell.floor_z_mm);
                    let dist = (pos_z_mm - floor_mm).abs();
                    if best.is_none_or(|(best_d, _)| dist < best_d) {
                        best = Some((dist, cell_serial));
                    }
                }
            }
            if let Some((_, cell_serial)) = best {
                return Some((building, cell_serial));
            }
        }
        None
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
            if let Some(&(f, rect, _)) = self.entries.get(&serial)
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

/// Shared handle to the observer-maintained BIM-lite footprint spatial index & room occupancy cache.
#[derive(Debug, Default, Clone)]
pub(crate) struct SharedStructureIndex(Rc<RefCell<StructureSpatialIndex>>);

impl SharedStructureIndex {
    pub(crate) fn new() -> Self {
        Self(Rc::new(RefCell::new(StructureSpatialIndex::default())))
    }

    pub(crate) fn share(&self) -> Self {
        Self(Rc::clone(&self.0))
    }

    pub(crate) fn remove_entity(&self, serial: Serial) {
        self.0.borrow_mut().remove_entity(serial);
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

    pub(crate) fn has_walls(&self) -> bool {
        !self.0.borrow().walled.is_empty()
    }

    pub(crate) fn mobile_cell(&self, mobile: Serial) -> Option<(Serial, Serial)> {
        self.0.borrow().mobile_cell.get(&mobile).copied()
    }

    pub(crate) fn mobiles_in_cell(&self, cell: Serial) -> Vec<Serial> {
        self.0
            .borrow()
            .cell_mobiles
            .get(&cell)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StructureGone {
    Nothing,
    Root,
    Facet,
    Cell,
    PartOf,
    Position,
}

/// Registers Flecs observers that keep `index` in sync with `StructureRoot`, `SpaceCell`,
/// `(PartOfStructure, _)`, mobile `Position`, and `(InFacet, _)` across direct mutations,
/// `apply_fact`, snapshots, and op-log replay (RFC-0033 §4.2 / RFC-0065).
pub(crate) fn observe_structures(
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
        .observer::<flecs::OnSet, ()>()
        .with(SpaceCell::id())
        .each_entity(watch(StructureGone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with(SpaceCell::id())
        .each_entity(watch(StructureGone::Cell));
    world
        .observer::<flecs::OnAdd, ()>()
        .with((PartOfStructure::id(), flecs::Wildcard::ID))
        .each_entity(watch(StructureGone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with((PartOfStructure::id(), flecs::Wildcard::ID))
        .each_entity(watch(StructureGone::PartOf));
    world
        .observer::<flecs::OnSet, ()>()
        .with(Position::id())
        .each_entity(watch(StructureGone::Nothing));
    world
        .observer::<flecs::OnRemove, ()>()
        .with(Position::id())
        .each_entity(watch(StructureGone::Position));
    world
        .observer::<flecs::OnAdd, ()>()
        .with(MobileTag::id())
        .each_entity(watch(StructureGone::Nothing));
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
    let facet = if gone == StructureGone::Facet {
        None
    } else {
        facets
            .iter()
            .find(|&&(fid, _)| view.has((InFacet::id(), fid)))
            .map(|&(_, f)| f)
    };

    // 1. StructureRoot footprint indexing.
    if view.has(StructureRoot::id()) || gone == StructureGone::Root {
        let root = if gone == StructureGone::Root {
            None
        } else {
            view.try_get::<&StructureRoot>(|r| (r.footprint, r.origin.z, r.walls_on_map))
        };
        let mut idx = index.0.borrow_mut();
        match (facet, root) {
            (Some(facet), Some((footprint, origin_z, on_map))) => {
                if on_map {
                    idx.walled.remove(&serial);
                } else {
                    idx.walled.insert(serial);
                }
                idx.upsert_structure(serial, facet, footprint, origin_z);
            }
            _ => idx.remove_structure(serial),
        }
    }

    // 2. SpaceCell geometry caching for O(1) mobile room occupancy.
    if view.has(SpaceCell::id()) || gone == StructureGone::Cell || gone == StructureGone::PartOf {
        let cell = if gone == StructureGone::Cell {
            None
        } else {
            view.try_get::<&SpaceCell>(|c| *c)
        };
        let building = if gone == StructureGone::PartOf {
            None
        } else {
            view.target(PartOfStructure::id(), 0)
                .and_then(|t| t.try_get::<&SerialComponent>(|s| s.0))
        };
        let mut idx = index.0.borrow_mut();
        match (building, cell) {
            (Some(building), Some(cell)) => idx.upsert_cell(building, serial, cell),
            _ => idx.remove_cell(serial),
        }
    }

    // 3. Mobile room occupancy tracking.
    if view.has(MobileTag::id()) {
        let pos = if gone == StructureGone::Position {
            None
        } else {
            view.try_get::<&Position>(|p| p.0)
        };
        let mut idx = index.0.borrow_mut();
        match (facet, pos) {
            (Some(facet), Some(pos)) => idx.upsert_mobile(serial, facet, pos),
            _ => idx.remove_mobile(serial),
        }
    }
}
