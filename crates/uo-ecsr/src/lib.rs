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
pub use command::{
    CausalRecord, CharacterLook, CommandRejection, DocumentPlacement, DropTarget, GameCommand,
    ItemMade, MindAction, NewStack, SocialRelation, TradeSide, UnitsTaken, WornLook,
};
pub use components::{
    AMBIENT_TEMPERATURE_C, AlliedWith, Amount, AuthoritySeal, BackedBy, Body, ChronicleEntry,
    ClaimRecord, Collective, CollectiveMember, CollectiveRole, CollectiveTag, ContainedIn,
    ControlledBy, Creature, CreatureStats, Crisis, CrisisStage, CrisisTag, DOWNED_TICKS,
    DamageRange, Dead, Downed, EXECUTE_COOLDOWN_TICKS, EntangledWith, EquipSlot, EquippedBy,
    ExecuteCooldown, ExplorerProgress, Facing, FirstKill, HUNGER_MAX, HeldBy, Hidden, HostileTo,
    Hue, Hunger, InFacet, IssuedBy, ItemTag, KNOCKOUT_CHARGES_DEFAULT, Knows, LiftOrigin,
    MATERIAL_SCALE_MAX, MURDERER_COUNT, MarkKind, MaterialProps, MaterialState, MemberOf, Mind,
    MindTier, MirrorPhase, MirrorSpirit, MobileTag, Murders, Name, OPINION_MAX, OPINION_MIN,
    Opinion, Owes, POISON_LEVEL_MAX, Permadead, PetOrder, PlayerCharacter, Poisoned, Position,
    RiddenBy, SerialComponent, SkillValue, Skills, SpeciesKills, StatLocks, Stats, StimulusKind,
    Targeting, Temper, TerrainMark, TradesWith, Vitals, WarMode, Weight, mount_item,
};
pub use fact::{ComponentKind, Fact};
pub use snapshot::{
    PrefabSnapshot, RelationData, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION,
    SerialCursors, SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
pub use spatial::{CELL_SIZE, GridCell, GridEntry, GridKind, SpatialGrid};
pub use visibility::{ViewDiff, VisibilityTracker};
pub use world::{
    CORPSE_GRAPHIC, ClaimControl, ClaimInspection, ContainedItemSnapshot, DEATH_ROBE_GRAPHIC,
    DungeonRefusal, EcsrError, EcsrWorld, GHOST_BODY_FEMALE, GHOST_BODY_MALE, GroundItemSnapshot,
    ItemRoot, ItemStack, KnockoutOutcome, MAX_SEAL_QUALITY, MAX_STACK, MirrorCascadeSummary,
    MirrorPhaseTransition, MobileSnapshot, SealVerdict, SerialAllocator, WorldCensus, WornItem,
    ghost_body, is_valid_prefab_name,
};
