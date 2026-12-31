//! Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`).
//!
//! Completely decoupled from `uo-net` and `tokio`.

pub mod chemistry;
pub mod command;
pub mod components;
pub mod fact;
pub mod snapshot;
pub mod spatial;
pub mod spatial_query;
pub mod tales;
pub mod visibility;
pub mod world;

pub use chemistry::{
    ChemistryStepReport, StimulusReport, effective_conductivity, effective_flammability,
};
pub use command::{
    CausalRecord, CharacterLook, CombatCmd, CommandRejection, CreatureCmd, DocumentPlacement,
    DropTarget, EconomyCmd, GameCommand, ItemMade, LabyrinthCmd, LitterCmd, MindAction, NewStack,
    PhysicalAction, SocialRelation, StructureCmd, TradeSide, UnitsTaken, WornLook,
};
pub use components::{
    AMBIENT_HEAT_MILLI_C, AMBIENT_TEMPERATURE_C, ATMOSPHERE_HAZARD_INTERVAL_TICKS, AbsorbedEssence,
    AirtightDirty, AlliedWith, Amount, AuthoritySeal, BLUE_CLOSES_TICKS, BackedBy, Barrier,
    BlueprintKey, Body, BodyScale, BoundarySegment, BoundedBy, CellAtmosphere, ChronicleEntry,
    ClaimRecord, Collective, CollectiveMember, CollectiveRole, CollectiveTag, ConnectedVia,
    Connects, ContainedIn, ControlledBy, Creature, CreatureStats, Crisis, CrisisStage, CrisisTag,
    CycleEntry, DESCENT_OPENS_TICKS, DOWNED_TICKS, DamageRange, Dead, Door, Downed,
    ESSENCE_TAMING_MAX, EXECUTE_COOLDOWN_TICKS, Enclosure, EntangledWith, Epitaph, EquipSlot,
    EquippedBy, EssenceColor, EssenceDrop, EssenceProps, ExecuteCooldown, ExplorerProgress,
    FIXED_WEIGHT, FLOOR1_EXPULSION_TICKS, FLOOR2_EXPULSION_TICKS, Facing, FirstKill, FloorPlan,
    FloorRule, FragmentStone, GRADE_HIGHEST, GRADE_LOWEST, GrappledBy, HEAT_HAZARD_MILLI_C,
    HEAT_WARNING_MILLI_C, HUNGER_MAX, HeldBy, Hidden, HostedIn, HostileTo, Hue, Hunger,
    IGNITION_HEAT_MILLI_C, InFacet, InnRest, IssuedBy, ItemTag, KNOCKOUT_CHARGES_DEFAULT,
    KnownMurders, Knows, LabyrinthCycle, LiftOrigin, Litter, MATERIAL_SCALE_MAX, MagicStone,
    MarkKind, MaterialProps, MaterialState, MemberOf, MiasmaProtection, Mind, MindTier,
    MirrorPhase, MirrorSpirit, MobileTag, Murders, Name, NarrowPassage, OPINION_MAX, OPINION_MIN,
    Opening, Opinion, Owes, POISON_LEVEL_MAX, PartOfStructure, Permadead, Permeability, PetOrder,
    PlannedCell, PlannedPortal, PlannedStair, PlannedWall, PlayerCharacter, Poisoned, PortalGate,
    PortalKind, Position, RED_CLOSES_TICKS, RED_OPENS_TICKS, REPAIR_PER_STONE, RiddenBy, RuleKey,
    SMOKE_HAZARD_THRESHOLD, SMOKE_WARNING_THRESHOLD, SerialComponent, SkillValue, Skills, Space,
    SpaceCell, SpeciesKills, StabledBy, StatLocks, Stats, StimulusKind, Structure, StructureCell,
    StructurePlan, StructurePortal, StructureRoot, StructureStair, StructureWall, Supports, TILE_Q,
    Targeting, Temper, TerrainMark, TradesWith, VerticalLink, Vitals, WallPortal, WallPortalKind,
    WallPortalState, WarMode, Weight, WildName, grade_rank, mount_item, repair_fee,
    soul_power_for_level, temple_fee, xp_for_level,
};
pub use fact::{ComponentKind, Fact};
pub use snapshot::{
    PrefabSnapshot, RelationData, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION,
    SerialCursors, SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
pub use spatial::{CELL_SIZE, GridCell, GridEntry, GridKind, SpatialGrid};
pub use spatial_query::{SpatialPortal, SpatialQuery};
pub use tales::{
    About, Against, CONVICTION, Holding, MAX_VOICES, Said, Stance, Tale, TaleKind, Word, Words,
};
pub use visibility::{ViewDiff, VisibilityTracker};
pub use world::{
    BASE_MOBILE_WEIGHT, BLUE_PORTAL_HUE, CORPSE_GRAPHIC, CORPSE_NAME_PREFIX, ClaimControl,
    ClaimInspection, ContainedItemSnapshot, DEATH_ROBE_GRAPHIC, DESCENT_HUE, DungeonRefusal,
    ESSENCE_CAST_COOLDOWN_TICKS, ESSENCE_CAST_RANGE, ESSENCE_CAST_TAMING_GAIN, EcsrError,
    EcsrWorld, EssenceCastOutcome, EssencePassiveBonus, GHOST_BODY_FEMALE, GHOST_BODY_MALE,
    GRAPPLE_STAMINA, GroundItemSnapshot, HOLD_STAMINA, ItemRoot, ItemStack, KnockoutOutcome,
    LEAP_RANGE, LEAP_STAMINA, LabyrinthStart, MAX_SEAL_QUALITY, MAX_STACK, MirrorCascadeSummary,
    MirrorPhaseTransition, MobileSnapshot, PET_NAME_MAX, PORTAL_GRAPHIC, RED_PORTAL_HUE,
    RIFT_EXIT_HUE, RIFT_PORTAL_HUE, SCRUTINIZE_MAX_RANGE, ScrutinyReport, SealVerdict,
    SerialAllocator, ShoveOutcome, TAUNT_RANGE, TAUNT_STAMINA, THROW_BASE_RANGE, THROW_MAX_RANGE,
    ThrowOutcome, WorldCensus, WornItem, essence_active_is_utility, essence_cast_soul_cost,
    essence_drift_chance, essence_strike_damage, essence_will_drift, floor_facet, ghost_body,
    hp_band, is_pet_name, is_valid_prefab_name, throw_impact_intensity,
};
