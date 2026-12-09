//! Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`).
//!
//! Completely decoupled from `uo-net` and `tokio`.

pub mod components;
pub mod pipeline;
pub mod snapshot;
pub mod spatial;
pub mod timer;
pub mod visibility;
pub mod world;

pub use components::{
    AlliedWith, Body, ContainedIn, EquipSlot, EquippedBy, Facing, HeldBy, HostileTo, Hue, InFacet,
    ItemTag, LiftOrigin, MemberOf, MobileTag, Name, Position, SerialComponent, Stats, Targeting,
    Vitals, WarMode, Weight,
};
pub use pipeline::{DEFAULT_TICK_DT, TickClock, TickHost, TickPhase, TickReport};
pub use snapshot::{
    PrefabSnapshot, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION, SerialCursors,
    SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
pub use spatial::{CELL_SIZE, GridCell, GridEntry, GridKind, SpatialGrid};
pub use timer::{FiredTimer, TimerId, TimerPayload, TimerWheel};
pub use visibility::{ViewDiff, VisibilityTracker};
pub use world::{EcsrError, EcsrWorld, MobileSnapshot, SerialAllocator};
