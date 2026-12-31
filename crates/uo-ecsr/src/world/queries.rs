//! Queries built once, when the world is made (RFC-0033 §4.1).
//!
//! Building a Flecs query compiles its terms and, for a cached one, matches every table; doing
//! that on each call of a function the shard runs every tick costs more than the iteration
//! itself. [`CachedQueries`] holds one handle per hot path, built in
//! [`EcsrWorld::new`](super::EcsrWorld::new), and Flecs keeps each cache current as tables come
//! and go. What is related to one entity (the items in one container) is no query: [`Related`] asks
//! the index Flecs keeps of each pair.
//!
//! A query built inline (`.query::<…>()…build()`) is allowed only in the functions listed in
//! `COLD_QUERIES` (in this file's tests): snapshots, commands that run on demand, and
//! pair-data lookups. The test `no_inline_query_outside_cold_paths` keeps it so.
//!
//! Iteration follows storage order, which a restore or a replay changes, so every caller
//! still sorts what it collects (RFC-0008 invariant 4).

use crate::components::{
    AbsorbedEssence, AirtightDirty, Body, BoundarySegment, CellAtmosphere, ChronicleEntry,
    ClaimRecord, Collective, CollectiveMember, ContainedIn, ControlledBy, Creature, Crisis, Door,
    Downed, Epitaph, EquipSlot, EquippedBy, EssenceDrop, FloorRule, GrappledBy, HeldBy, InnRest,
    ItemTag, LabyrinthCycle, MaterialState, Mind, MirrorSpirit, MobileTag, NarrowPassage, Opening,
    PartOfStructure, PlayerCharacter, Poisoned, PortalGate, Position, SerialComponent, Space,
    SpaceCell, StructureRoot, Targeting, TerrainMark, VerticalLink, Vitals, WallPortal,
};
use crate::tales::{Holding, Tale};
use flecs_ecs::prelude::*;
use std::marker::PhantomData;

/// A query over `(serial, T)` for every entity carrying `T`.
type Each<T> = Query<(&'static SerialComponent, &'static T)>;
/// A query over serials alone.
type Serials = Query<&'static SerialComponent>;

/// The name of the variable a parameterised query takes its entity in.
const TARGET: &str = "target";

/// The entities that carry the pair `(relation, target)` for a target asked for each time, with
/// their `T`.
///
/// Flecs indexes the tables of each pair, so asking costs what `target` has. A cached query with
/// the target as a variable does not use that index: it walks the tables of every target there is,
/// and what one mobile wears took longer the more mobiles the world had (issue #621).
pub(crate) struct Related<T> {
    relation: Entity,
    reads: PhantomData<fn() -> T>,
}

impl<T: GetTuple> Related<T> {
    /// The entities related to anything by `R`.
    fn by<R: ComponentId>(world: &World) -> Self {
        Self {
            relation: world.component_id::<R>(),
            reads: PhantomData,
        }
    }

    /// Calls `func` with the `T` of each entity related to `target` that has one.
    pub(crate) fn each(
        &self,
        world: &World,
        target: Entity,
        mut func: impl FnMut(T::TupleType<'_>),
    ) {
        world
            .entity_from_id(target)
            .each_child_of(self.relation, |entity| {
                entity.try_get::<T>(|found| func(found));
            });
    }
}

/// A query over the pairs of one entity, the query variable `$target`. A pair that does not
/// fragment lies in no table, so Flecs has nothing to cache: only the building is saved.
pub(crate) struct PairsOf {
    query: Query<()>,
    var: i32,
}

impl PairsOf {
    /// Iterates the pairs of `target`.
    pub(crate) fn run(&self, target: Entity, func: impl FnMut(TableIter<'_, true>)) {
        self.query.iterable().set_var(self.var, target).run(func);
    }
}

/// The world's hot-path queries, built once (RFC-0033 §4.1).
pub(crate) struct CachedQueries {
    /// Creatures (RFC-0019): the creature planner and the census.
    pub(crate) creatures: Each<Creature>,
    /// Tamed creatures, `(ControlledBy, *)` (RFC-0032).
    pub(crate) pets: Serials,
    /// Fighters, `(Targeting, *)` (RFC-0023).
    pub(crate) fighters: Serials,
    /// Mobiles somebody holds, `(GrappledBy, *)` (RFC-0041 §3).
    pub(crate) grappled: Serials,
    /// Poisoned mobiles (RFC-0029).
    pub(crate) poisoned: Each<Poisoned>,
    /// Knocked-out mobiles (RFC-0033 §6): the wake planner.
    pub(crate) downed: Each<Downed>,
    /// Mobiles that rest at an inn (RFC-0033 §6.2).
    pub(crate) resting: Each<InnRest>,
    /// Essences still to be absorbed (RFC-0033 §3): the fading planner.
    pub(crate) essence_drops: Each<EssenceDrop>,
    /// Labyrinth cycles (RFC-0033 §2).
    pub(crate) labyrinth_cycles: Each<LabyrinthCycle>,
    /// Portals (RFC-0033 §2): the portal clock.
    pub(crate) portal_gates: Each<PortalGate>,
    /// Labyrinth floor rules (RFC-0033 §2): the expulsion clock.
    pub(crate) floor_rules: Each<FloorRule>,
    /// Narrow-passage regions blocking giant mobiles (RFC-0040, RFC-0041 §1).
    pub(crate) narrow_passages: Each<NarrowPassage>,
    /// Chambers of the floors (RFC-0040 §1).
    pub(crate) spaces: Each<Space>,
    /// What joins them (RFC-0040 §1).
    pub(crate) openings: Each<Opening>,
    /// Buildings of rooms (RFC-0065).
    pub(crate) structures: Each<StructureRoot>,
    /// The rooms, the walls and the ways through them `(PartOfStructure, $target)`.
    pub(crate) cells_of: Related<(&'static SerialComponent, &'static SpaceCell)>,
    pub(crate) walls_of: Related<(&'static SerialComponent, &'static BoundarySegment)>,
    pub(crate) portals_of: Related<(&'static SerialComponent, &'static WallPortal)>,
    pub(crate) stairs_of: Related<(&'static SerialComponent, &'static VerticalLink)>,
    /// The rooms whose walls changed (RFC-0065 §4): every tick asks.
    pub(crate) dirty_cells: Serials,
    /// Rooms with active smoke or non-ambient heat (RFC-0065 §4): every tick asks.
    pub(crate) active_atmospheres: Serials,
    /// The leaves of doors (RFC-0040 §1).
    pub(crate) doors: Each<Door>,
    /// Items with their graphic, for corpse decay (RFC-0023 §6): all but the thousands of doors.
    pub(crate) item_bodies: Each<Body>,
    /// Mobiles with their pools, for regeneration (RFC-0023 §7).
    pub(crate) mobile_vitals: Each<Vitals>,
    /// Player characters (RFC-0012).
    pub(crate) characters: Each<PlayerCharacter>,
    /// Entities with a mind (RFC-0018).
    pub(crate) minds: Each<Mind>,
    /// Collectives (RFC-0018 §6).
    pub(crate) collectives: Each<Collective>,
    /// Crises (RFC-0018 §6).
    pub(crate) crises: Each<Crisis>,
    /// Mirror spirits (RFC-0006 B4).
    pub(crate) mirror_spirits: Each<MirrorSpirit>,
    /// Claim documents (RFC-0006 B2).
    pub(crate) claim_records: Each<ClaimRecord>,
    /// What is left of explorers dead for good (RFC-0033 §6.3).
    pub(crate) epitaphs: Each<Epitaph>,
    /// What people say (RFC-0038 §7).
    pub(crate) tales: Each<Tale>,
    /// Chronicle entries (RFC-0018).
    pub(crate) chronicle_entries: Each<ChronicleEntry>,
    /// Entities with dynamic material state (RFC-0006 B1): the chemistry step.
    pub(crate) active_chemistry: Each<MaterialState>,
    /// Ground marks (RFC-0009): the chemistry step.
    pub(crate) terrain_marks: Query<(
        &'static SerialComponent,
        &'static TerrainMark,
        &'static Position,
    )>,
    /// Items `(ContainedIn, $target)`.
    pub(crate) contained_in: Related<&'static SerialComponent>,
    /// Items with a slot `(ContainedIn, $target)`: what a corpse still wears.
    pub(crate) slots_contained_in: Related<(&'static SerialComponent, &'static EquipSlot)>,
    /// Items `(EquippedBy, $target)` with their slot.
    pub(crate) equipped_by: Related<(&'static SerialComponent, &'static EquipSlot)>,
    /// The item `(HeldBy, $target)`.
    pub(crate) held_by: Related<&'static SerialComponent>,
    /// The pairs `(AbsorbedEssence, *)` of `$target` (RFC-0033 §3.1): every blow asks for them.
    pub(crate) essences_held_by: PairsOf,
    /// The pairs `(Holding, *)` of `$target`: the tales it holds (RFC-0038 §7).
    pub(crate) tales_held_by: PairsOf,
    /// The pairs `(CollectiveMember, *)` of `$target`: what it belongs to.
    pub(crate) collectives_of: PairsOf,
}

impl CachedQueries {
    /// Builds every query. Call once, after the relationship traits are registered.
    pub(crate) fn new(world: &World) -> Self {
        Self {
            creatures: world.query().set_cached().build(),
            pets: world
                .query::<&SerialComponent>()
                .with((ControlledBy::id(), flecs::Wildcard::ID))
                .set_cached()
                .build(),
            fighters: world
                .query::<&SerialComponent>()
                .with((Targeting::id(), flecs::Wildcard::ID))
                .set_cached()
                .build(),
            grappled: world
                .query::<&SerialComponent>()
                .with((GrappledBy::id(), flecs::Wildcard::ID))
                .set_cached()
                .build(),
            poisoned: world.query().with(MobileTag::id()).set_cached().build(),
            downed: world.query().with(MobileTag::id()).set_cached().build(),
            resting: world.query().with(MobileTag::id()).set_cached().build(),
            essence_drops: world.query().with(ItemTag::id()).set_cached().build(),
            labyrinth_cycles: world.query().set_cached().build(),
            portal_gates: world.query().with(ItemTag::id()).set_cached().build(),
            floor_rules: world.query().set_cached().build(),
            narrow_passages: world.query().set_cached().build(),
            spaces: world.query().set_cached().build(),
            openings: world.query().set_cached().build(),
            structures: world.query().set_cached().build(),
            cells_of: Related::by::<PartOfStructure>(world),
            walls_of: Related::by::<PartOfStructure>(world),
            portals_of: Related::by::<PartOfStructure>(world),
            stairs_of: Related::by::<PartOfStructure>(world),
            dirty_cells: world
                .query::<&SerialComponent>()
                .with(AirtightDirty::id())
                .set_cached()
                .build(),
            active_atmospheres: world
                .query::<&SerialComponent>()
                .with(CellAtmosphere::id())
                .set_cached()
                .build(),
            doors: world.query().set_cached().build(),
            item_bodies: world
                .query()
                .with(ItemTag::id())
                .without(Door::id())
                .set_cached()
                .build(),
            mobile_vitals: world.query().with(MobileTag::id()).set_cached().build(),
            characters: world.query().set_cached().build(),
            minds: world.query().set_cached().build(),
            collectives: world.query().set_cached().build(),
            crises: world.query().set_cached().build(),
            mirror_spirits: world.query().set_cached().build(),
            claim_records: world.query().set_cached().build(),
            epitaphs: world.query().set_cached().build(),
            tales: world.query().set_cached().build(),
            chronicle_entries: world.query().set_cached().build(),
            active_chemistry: world.query().set_cached().build(),
            terrain_marks: world.query().set_cached().build(),
            contained_in: Related::by::<ContainedIn>(world),
            slots_contained_in: Related::by::<ContainedIn>(world),
            equipped_by: Related::by::<EquippedBy>(world),
            held_by: Related::by::<HeldBy>(world),
            essences_held_by: pairs_of(world, (AbsorbedEssence::id(), flecs::Wildcard::ID)),
            tales_held_by: pairs_of(world, (Holding::id(), flecs::Wildcard::ID)),
            collectives_of: pairs_of(world, (CollectiveMember::id(), flecs::Wildcard::ID)),
        }
    }
}

fn pairs_of(world: &World, pairs: impl IntoId) -> PairsOf {
    let query = world
        .query::<()>()
        .with(pairs)
        .src()
        .set_var(&format!("${TARGET}"))
        .build();
    let var = query.find_var(TARGET).unwrap_or(-1);
    PairsOf { query, var }
}

#[cfg(test)]
mod tests {
    /// Functions allowed to build a query inline, each with why it never runs every tick. Every
    /// other query is a [`super::CachedQueries`] handle.
    const COLD_QUERIES: &[(&str, &str)] = &[
        // A single entity's pair data, sourced from that entity: a lookup, not a scan.
        ("world/entities.rs", "read_pair_data"),
        // Snapshots (autosave, shutdown).
        ("world/entities.rs", "collect_pair_relations"),
        // `RecomputeCollective` and social commands, on demand.
        ("world/social.rs", "who_knows"),
        ("world/social.rs", "collective_members"),
        ("world/social.rs", "recompute_collective_aggregates"),
        ("world/social.rs", "collect_subject_pair_relations"),
        // `InspectClaim`, on demand.
        ("world/documents.rs", "inspect_claim"),
        // One explorer's kill counts, sourced from it: a lookup, not a scan (RFC-0033).
        ("world/explorers.rs", "species_kill_counts"),
    ];

    /// Every `.query::<` in the crate's sources lies in this file or in a [`COLD_QUERIES`]
    /// function (RFC-0033 §4.1): a new per-tick query becomes a [`super::CachedQueries`] handle.
    #[test]
    fn no_inline_query_outside_cold_paths() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        let mut dirs = vec![root.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{dir:?}: {e}")) {
                let path = entry.unwrap_or_else(|e| panic!("{dir:?}: {e}")).path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
        files.sort();
        let mut offenders = Vec::new();
        for path in files {
            let rel = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "world/queries.rs" || rel.ends_with("tests.rs") || rel.contains("/tests/") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
            let mut current_fn = String::new();
            for (number, line) in source.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("#[cfg(test)]") {
                    break;
                }
                if let Some(at) = code.find("fn ") {
                    let name: String = code[at + 3..]
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        current_fn = name;
                    }
                }
                if code.contains(".query::<")
                    && !COLD_QUERIES.contains(&(rel.as_str(), current_fn.as_str()))
                {
                    offenders.push(format!("{rel}:{} in fn {current_fn}", number + 1));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "inline queries outside COLD_QUERIES (use a CachedQueries handle): {offenders:#?}"
        );
    }
}
