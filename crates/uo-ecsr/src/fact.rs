//! Facts: the semantic state changes an `EcsrWorld` makes, recorded for the op-log (RFC-0008).
//!
//! Every `&mut self` mutator of `EcsrWorld` emits facts into an internal buffer while recording
//! is on, and `EcsrWorld::apply_fact` replays them with no game rules. Facts address entities by
//! [`Serial`], factions and prefabs by name, and never carry a Flecs `Entity` id, so a fact
//! stream stays valid across restarts and code changes. Tick and sequence stamping is the
//! shard loop's job (`uo-world`); `uo-ecsr` stays free of clocks and I/O.

use uo_types::Serial;

use crate::snapshot::{SnapshotComponent, SnapshotRelation};

/// Which component a [`Fact::RemoveComponent`] removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ComponentKind {
    /// Display name.
    Name,
    /// What the shard's rules know it by (RFC-0053).
    RuleKey,
    /// 3D tile position.
    Position,
    /// Facing direction and running state.
    Facing,
    /// Art/body graphic.
    Body,
    /// Color hue.
    Hue,
    /// Equipment layer.
    EquipSlot,
    /// Weight in stones.
    Weight,
    /// Strength, dexterity, and intelligence.
    Stats,
    /// Hit, stamina, and mana pools.
    Vitals,
    /// War mode state and notoriety.
    WarMode,
    /// Pre-lift placement of a held item.
    LiftOrigin,
    /// Account binding of a player character.
    PlayerCharacter,
    /// Skill values and locks.
    Skills,
    /// Home and range of a creature the shard plays.
    Creature,
    /// Units in a stack.
    Amount,
    /// First-class collective entity and its cached aggregates.
    Collective,
    /// First-class crisis entity.
    Crisis,
    /// Tiered cognitive agency component.
    Mind,
    /// Physical readable chronicle entry.
    ChronicleEntry,
    /// Physical written claim on a document item.
    ClaimRecord,
    /// Physical wax or stamped seal on a document item.
    AuthoritySeal,
    /// Orthogonal material properties (RFC-0006 Pillar B1).
    MaterialProps,
    /// Per-instance dynamic material state (RFC-0006 Pillar B1).
    MaterialState,
    /// Local forensic terrain mark (RFC-0009).
    TerrainMark,
    /// Cross-realm mirror spirit state.
    MirrorSpirit,
    /// A ghost's living body and hue (RFC-0023).
    Dead,
    /// Murders a mobile was reported for (RFC-0027).
    Murders,
    /// How fed a mobile is.
    Hunger,
    /// The standing order of a pet (RFC-0032).
    PetOrder,
    /// What a renamed pet was called in the wild (RFC-0032).
    WildName,
    /// The lock arrows of a mobile's stats (RFC-0015 §5).
    StatLocks,
    /// A mobile hidden from sight.
    Hidden,
    /// A poisoned mobile (basic parity front 12).
    Poisoned,
    /// A mobile the miasma does not dim (RFC-0033 §7).
    MiasmaProtection,
    /// An item that stands in the way (RFC-0040).
    Barrier,
    /// The leaf of a door (RFC-0040).
    Door,
    /// An explorer's progression and knockout charges (RFC-0033).
    ExplorerProgress,
    /// A knocked-out mobile (RFC-0033).
    Downed,
    /// A mobile dead for good (RFC-0033).
    Permadead,
    /// What is left of an account's explorer dead for good (RFC-0033 §6.3).
    Epitaph,
    /// A downed victim that cannot be executed yet (RFC-0033).
    ExecuteCooldown,
    /// A rest being taken at an inn (RFC-0033 §6.2).
    InnRest,
    /// A cycle of the Labyrinth (RFC-0033 §2).
    LabyrinthCycle,
    /// A portal to the Labyrinth (RFC-0033 §2).
    PortalGate,
    /// The rule of a Labyrinth floor (RFC-0033 §2).
    FloorRule,
    /// How an explorer entered the Labyrinth this cycle (RFC-0033 §2).
    CycleEntry,
    /// What an essence grants (RFC-0033 §3).
    EssenceProps,
    /// An essence lying on the ground (RFC-0033 §3).
    EssenceDrop,
    /// A magic stone (RFC-0033 §3).
    MagicStone,
    /// A fragment stone that reads the past (RFC-0033 §3).
    FragmentStone,
    /// What a player left on the ground (RFC-0021 §6).
    Litter,
    /// Per-mobile visual and physical scale percentage (`50..=250`, RFC-0041 §1).
    BodyScale,
    /// Narrow-passage region blocking giant mobiles (RFC-0040, RFC-0041 §1).
    NarrowPassage,
    /// A chamber of a floor (RFC-0040 §1).
    Space,
    /// What joins a floor's chambers (RFC-0040 §1).
    Opening,
    /// Something people say (RFC-0038 §7).
    Tale,
    /// A building (RFC-0065 §4).
    StructureRoot,
    /// What a part of a building is in its blueprint (RFC-0065 §4).
    BlueprintKey,
    /// A room of a building (RFC-0065 §4).
    SpaceCell,
    /// A wall of a building (RFC-0065 §4).
    BoundarySegment,
    /// A way through a wall (RFC-0065 §4).
    WallPortal,
    /// A room whose walls changed (RFC-0065 §4).
    AirtightDirty,
    /// Live smoke and heat inside a room (RFC-0065 §4).
    CellAtmosphere,
    /// A vertical stairwell link between adjacent storeys (RFC-0065 §4).
    VerticalLink,
}

impl ComponentKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 65] = [
        Self::Name,
        Self::RuleKey,
        Self::Position,
        Self::Facing,
        Self::Body,
        Self::Hue,
        Self::EquipSlot,
        Self::Weight,
        Self::Stats,
        Self::Vitals,
        Self::WarMode,
        Self::LiftOrigin,
        Self::PlayerCharacter,
        Self::Skills,
        Self::Creature,
        Self::Amount,
        Self::Collective,
        Self::Crisis,
        Self::Mind,
        Self::ChronicleEntry,
        Self::ClaimRecord,
        Self::AuthoritySeal,
        Self::MaterialProps,
        Self::MaterialState,
        Self::TerrainMark,
        Self::MirrorSpirit,
        Self::Dead,
        Self::Murders,
        Self::Hunger,
        Self::PetOrder,
        Self::WildName,
        Self::StatLocks,
        Self::Hidden,
        Self::Poisoned,
        Self::MiasmaProtection,
        Self::Barrier,
        Self::Door,
        Self::ExplorerProgress,
        Self::Downed,
        Self::Permadead,
        Self::Epitaph,
        Self::ExecuteCooldown,
        Self::InnRest,
        Self::LabyrinthCycle,
        Self::PortalGate,
        Self::FloorRule,
        Self::CycleEntry,
        Self::EssenceProps,
        Self::EssenceDrop,
        Self::MagicStone,
        Self::FragmentStone,
        Self::Litter,
        Self::BodyScale,
        Self::NarrowPassage,
        Self::Space,
        Self::Opening,
        Self::Tale,
        Self::StructureRoot,
        Self::BlueprintKey,
        Self::SpaceCell,
        Self::BoundarySegment,
        Self::WallPortal,
        Self::AirtightDirty,
        Self::CellAtmosphere,
        Self::VerticalLink,
    ];

    /// Stable storage key, identical to [`SnapshotComponent::type_name`] for the same type.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::RuleKey => "RuleKey",
            Self::Position => "Position",
            Self::Facing => "Facing",
            Self::Body => "Body",
            Self::Hue => "Hue",
            Self::EquipSlot => "EquipSlot",
            Self::Weight => "Weight",
            Self::Stats => "Stats",
            Self::Vitals => "Vitals",
            Self::WarMode => "WarMode",
            Self::LiftOrigin => "LiftOrigin",
            Self::PlayerCharacter => "PlayerCharacter",
            Self::Skills => "Skills",
            Self::Creature => "Creature",
            Self::Amount => "Amount",
            Self::Collective => "Collective",
            Self::Crisis => "Crisis",
            Self::Mind => "Mind",
            Self::ChronicleEntry => "ChronicleEntry",
            Self::ClaimRecord => "ClaimRecord",
            Self::AuthoritySeal => "AuthoritySeal",
            Self::MaterialProps => "MaterialProps",
            Self::MaterialState => "MaterialState",
            Self::TerrainMark => "TerrainMark",
            Self::MirrorSpirit => "MirrorSpirit",
            Self::Dead => "Dead",
            Self::Murders => "Murders",
            Self::Hunger => "Hunger",
            Self::PetOrder => "PetOrder",
            Self::WildName => "WildName",
            Self::StatLocks => "StatLocks",
            Self::Hidden => "Hidden",
            Self::Poisoned => "Poisoned",
            Self::MiasmaProtection => "MiasmaProtection",
            Self::Barrier => "Barrier",
            Self::Door => "Door",
            Self::ExplorerProgress => "ExplorerProgress",
            Self::Downed => "Downed",
            Self::Permadead => "Permadead",
            Self::Epitaph => "Epitaph",
            Self::ExecuteCooldown => "ExecuteCooldown",
            Self::InnRest => "InnRest",
            Self::LabyrinthCycle => "LabyrinthCycle",
            Self::PortalGate => "PortalGate",
            Self::FloorRule => "FloorRule",
            Self::CycleEntry => "CycleEntry",
            Self::EssenceProps => "EssenceProps",
            Self::EssenceDrop => "EssenceDrop",
            Self::MagicStone => "MagicStone",
            Self::FragmentStone => "FragmentStone",
            Self::Litter => "Litter",
            Self::BodyScale => "BodyScale",
            Self::NarrowPassage => "NarrowPassage",
            Self::Space => "Space",
            Self::Opening => "Opening",
            Self::Tale => "Tale",
            Self::StructureRoot => "StructureRoot",
            Self::BlueprintKey => "BlueprintKey",
            Self::SpaceCell => "SpaceCell",
            Self::BoundarySegment => "BoundarySegment",
            Self::WallPortal => "WallPortal",
            Self::AirtightDirty => "AirtightDirty",
            Self::CellAtmosphere => "CellAtmosphere",
            Self::VerticalLink => "VerticalLink",
        }
    }

    /// Parses a key produced by [`ComponentKind::as_str`].
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == key)
    }
}

/// One semantic state change of an `EcsrWorld`.
///
/// Applying a world's facts, in order, to a world restored from an earlier snapshot of it
/// reproduces its current snapshot exactly (RFC-0008 invariant 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// A new serialised entity, with its marker tag and optional `IsA` prefab.
    Spawn {
        /// Serial allocated for it.
        serial: Serial,
        /// `true` for a mobile, `false` for an item.
        mobile: bool,
        /// Name of the prefab it inherits from, if any.
        prefab: Option<String>,
    },
    /// A new non-wire social entity (collective or crisis) with its optional `IsA` prefab.
    SpawnSocial {
        /// Serial allocated for it in the social range (`0x8000_0000..=0xFFFF_FFFE`).
        serial: Serial,
        /// Name of the prefab it inherits from, if any.
        prefab: Option<String>,
    },
    /// An entity left the world (pairs pointing at it are cleaned up by Flecs as on the live
    /// world).
    Despawn {
        /// Its serial.
        serial: Serial,
    },
    /// A component set to a new value on an entity (an instance-owned override).
    SetComponent {
        /// Entity.
        serial: Serial,
        /// New value.
        component: SnapshotComponent,
    },
    /// An instance-owned component removed from an entity.
    RemoveComponent {
        /// Entity.
        serial: Serial,
        /// Removed component type.
        kind: ComponentKind,
    },
    /// A relationship pair added (exclusive relations replace their previous target, and
    /// symmetric ones gain their mirror edge, exactly as on the live world).
    AddRelation(SnapshotRelation),
    /// A relationship pair removed.
    RemoveRelation(SnapshotRelation),
    /// A named faction or guild created.
    DefineFaction {
        /// Faction name.
        name: String,
    },
    /// A named prefab (an item type, RFC-0021) created or redefined with exactly these
    /// components: ones it had and the list leaves out are removed. Instances see the change
    /// for every component they share rather than own.
    DefinePrefab {
        /// Prefab name.
        name: String,
        /// Its components, sorted by [`SnapshotComponent::type_name`].
        components: Vec<SnapshotComponent>,
    },
    /// A serial handed out to an entity whose own facts the log leaves out (a player mobile
    /// that lives only as long as its session). No world method records it: the shard writes
    /// it in place of that entity's `Spawn`, so a world rebuilt from facts never hands the
    /// serial out again.
    ReserveSerial {
        /// The serial.
        serial: Serial,
    },
}

impl SnapshotComponent {
    /// The component's type.
    #[must_use]
    pub const fn kind(&self) -> ComponentKind {
        match self {
            Self::Name(_) => ComponentKind::Name,
            Self::RuleKey(_) => ComponentKind::RuleKey,
            Self::Position(_) => ComponentKind::Position,
            Self::Facing(_) => ComponentKind::Facing,
            Self::Body(_) => ComponentKind::Body,
            Self::Hue(_) => ComponentKind::Hue,
            Self::EquipSlot(_) => ComponentKind::EquipSlot,
            Self::Weight(_) => ComponentKind::Weight,
            Self::Stats(_) => ComponentKind::Stats,
            Self::Vitals(_) => ComponentKind::Vitals,
            Self::WarMode(_) => ComponentKind::WarMode,
            Self::LiftOrigin(_) => ComponentKind::LiftOrigin,
            Self::PlayerCharacter(_) => ComponentKind::PlayerCharacter,
            Self::Skills(_) => ComponentKind::Skills,
            Self::Creature(_) => ComponentKind::Creature,
            Self::Amount(_) => ComponentKind::Amount,
            Self::Collective(_) => ComponentKind::Collective,
            Self::Crisis(_) => ComponentKind::Crisis,
            Self::Mind(_) => ComponentKind::Mind,
            Self::ChronicleEntry(_) => ComponentKind::ChronicleEntry,
            Self::ClaimRecord(_) => ComponentKind::ClaimRecord,
            Self::AuthoritySeal(_) => ComponentKind::AuthoritySeal,
            Self::MaterialProps(_) => ComponentKind::MaterialProps,
            Self::MaterialState(_) => ComponentKind::MaterialState,
            Self::TerrainMark(_) => ComponentKind::TerrainMark,
            Self::MirrorSpirit(_) => ComponentKind::MirrorSpirit,
            Self::Dead(_) => ComponentKind::Dead,
            Self::Murders(_) => ComponentKind::Murders,
            Self::Hunger(_) => ComponentKind::Hunger,
            Self::PetOrder(_) => ComponentKind::PetOrder,
            Self::WildName(_) => ComponentKind::WildName,
            Self::StatLocks(_) => ComponentKind::StatLocks,
            Self::Hidden(_) => ComponentKind::Hidden,
            Self::Poisoned(_) => ComponentKind::Poisoned,
            Self::MiasmaProtection(_) => ComponentKind::MiasmaProtection,
            Self::Barrier(_) => ComponentKind::Barrier,
            Self::Door(_) => ComponentKind::Door,
            Self::ExplorerProgress(_) => ComponentKind::ExplorerProgress,
            Self::Downed(_) => ComponentKind::Downed,
            Self::Permadead(_) => ComponentKind::Permadead,
            Self::Epitaph(_) => ComponentKind::Epitaph,
            Self::ExecuteCooldown(_) => ComponentKind::ExecuteCooldown,
            Self::InnRest(_) => ComponentKind::InnRest,
            Self::LabyrinthCycle(_) => ComponentKind::LabyrinthCycle,
            Self::PortalGate(_) => ComponentKind::PortalGate,
            Self::FloorRule(_) => ComponentKind::FloorRule,
            Self::CycleEntry(_) => ComponentKind::CycleEntry,
            Self::EssenceProps(_) => ComponentKind::EssenceProps,
            Self::EssenceDrop(_) => ComponentKind::EssenceDrop,
            Self::MagicStone(_) => ComponentKind::MagicStone,
            Self::FragmentStone(_) => ComponentKind::FragmentStone,
            Self::Litter(_) => ComponentKind::Litter,
            Self::BodyScale(_) => ComponentKind::BodyScale,
            Self::NarrowPassage(_) => ComponentKind::NarrowPassage,
            Self::Space(_) => ComponentKind::Space,
            Self::Opening(_) => ComponentKind::Opening,
            Self::Tale(_) => ComponentKind::Tale,
            Self::StructureRoot(_) => ComponentKind::StructureRoot,
            Self::BlueprintKey(_) => ComponentKind::BlueprintKey,
            Self::SpaceCell(_) => ComponentKind::SpaceCell,
            Self::BoundarySegment(_) => ComponentKind::BoundarySegment,
            Self::WallPortal(_) => ComponentKind::WallPortal,
            Self::AirtightDirty(_) => ComponentKind::AirtightDirty,
            Self::CellAtmosphere(_) => ComponentKind::CellAtmosphere,
            Self::VerticalLink(_) => ComponentKind::VerticalLink,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_keys_round_trip() {
        for kind in ComponentKind::ALL {
            assert_eq!(ComponentKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(ComponentKind::parse("Nope"), None);
    }
}
