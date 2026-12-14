//! Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`).
//!
//! Completely decoupled from `uo-net` and `tokio`.

pub mod chemistry;
pub mod command;
pub mod components;
pub mod fact;
pub mod snapshot;
pub mod spatial;
pub mod visibility;
pub mod world;

pub use chemistry::{
    ChemistryStepReport, StimulusReport, effective_conductivity, effective_flammability,
};
pub use command::{CharacterLook, CommandRejection, GameCommand, WornLook};
pub use components::{
    AMBIENT_TEMPERATURE_C, AlliedWith, Amount, Body, ContainedIn, Creature, EquipSlot, EquippedBy,
    Facing, HeldBy, HostileTo, Hue, InFacet, ItemTag, LiftOrigin, MATERIAL_SCALE_MAX, MarkKind,
    MaterialProps, MaterialState, MemberOf, MobileTag, Name, PlayerCharacter, Position,
    SerialComponent, SkillValue, Skills, Stats, StimulusKind, Targeting, Temper, TerrainMark,
    Vitals, WarMode, Weight,
};
pub use fact::{ComponentKind, Fact};
pub use snapshot::{
    PrefabSnapshot, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION, SerialCursors,
    SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
pub use spatial::{CELL_SIZE, GridCell, GridEntry, GridKind, SpatialGrid};
pub use visibility::{ViewDiff, VisibilityTracker};
pub use world::{
    EcsrError, EcsrWorld, GroundItemSnapshot, MobileSnapshot, SerialAllocator, WornItem,
    is_valid_prefab_name,
};
