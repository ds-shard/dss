//! Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`).
//!
//! Completely decoupled from `uo-net` and `tokio`.

pub mod command;
pub mod components;
pub mod fact;
pub mod snapshot;
pub mod spatial;
pub mod visibility;
pub mod world;

pub use command::{
    CausalRecord, CharacterLook, CommandRejection, DocumentPlacement, DropTarget, GameCommand,
    MindAction, SocialRelation, WornLook,
};
pub use components::{
    AlliedWith, Amount, AuthoritySeal, BackedBy, Body, ChronicleEntry, ClaimRecord, Collective,
    CollectiveMember, CollectiveRole, CollectiveTag, ContainedIn, Creature, Crisis, CrisisStage,
    CrisisTag, EquipSlot, EquippedBy, Facing, HeldBy, HostileTo, Hue, InFacet, IssuedBy, ItemTag,
    Knows, LiftOrigin, MemberOf, Mind, MindTier, MobileTag, Name, OPINION_MAX, OPINION_MIN,
    Opinion, Owes, PlayerCharacter, Position, SerialComponent, SkillValue, Skills, Stats,
    Targeting, Temper, TradesWith, Vitals, WarMode, Weight,
};
pub use fact::{ComponentKind, Fact};
pub use snapshot::{
    PrefabSnapshot, RelationData, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION,
    SerialCursors, SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
pub use spatial::{CELL_SIZE, GridCell, GridEntry, GridKind, SpatialGrid};
pub use visibility::{ViewDiff, VisibilityTracker};
pub use world::{
    ClaimControl, ClaimInspection, EcsrError, EcsrWorld, GroundItemSnapshot, MAX_SEAL_QUALITY,
    MobileSnapshot, SealVerdict, SerialAllocator, WornItem, is_valid_prefab_name,
};
