//! Lossless, wire-free, serde-free snapshot of an `EcsrWorld`.
//!
//! These types are the persistence boundary: `uo-ecsr` produces and consumes them through
//! `EcsrWorld::snapshot` and `EcsrWorld::from_snapshot`, and `uo-db` owns their relational
//! and JSON mapping. They carry no wire bitmasks, packet IDs, or client versions.
//!
//! Snapshots are deterministically ordered so equal worlds yield equal snapshots: entities by
//! serial, relations by their derived ordering, and components, factions, and prefabs by name.

use uo_types::{Facet, Serial};

use crate::components::{
    AbsorbedEssence, AirtightDirty, Amount, AuthoritySeal, Barrier, BlueprintKey, Body, BodyScale,
    BoundarySegment, CellAtmosphere, ChronicleEntry, ClaimRecord, Collective, CollectiveRole,
    Creature, Crisis, CycleEntry, Dead, Door, Downed, Epitaph, EquipSlot, EssenceDrop,
    EssenceProps, ExecuteCooldown, ExplorerProgress, Facing, FloorRule, FragmentStone, Hidden, Hue,
    Hunger, InnRest, LabyrinthCycle, LiftOrigin, Litter, MagicStone, MaterialProps, MaterialState,
    MiasmaProtection, Mind, MirrorSpirit, Murders, Name, NarrowPassage, Opening, Permadead,
    PetOrder, PlayerCharacter, Poisoned, PortalGate, Position, RuleKey, Skills, Space, SpaceCell,
    StatLocks, Stats, StructureRoot, TerrainMark, VerticalLink, Vitals, WallPortal, WarMode,
    Weight, WildName,
};
use crate::tales::{Holding, Tale};

/// Snapshot format version carried by [`WorldSnapshot::format_version`].
pub const SNAPSHOT_FORMAT_VERSION: u32 = 2;

/// One instance-owned (not prefab-inherited) component of a snapped entity or prefab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotComponent {
    /// Display name.
    Name(Name),
    /// What the shard's rules know it by (RFC-0053).
    RuleKey(RuleKey),
    /// 3D tile position.
    Position(Position),
    /// Facing direction and running state.
    Facing(Facing),
    /// Art/body graphic.
    Body(Body),
    /// Color hue.
    Hue(Hue),
    /// Equipment layer (alongside an `EquippedBy` relation).
    EquipSlot(EquipSlot),
    /// Weight in stones.
    Weight(Weight),
    /// Strength, dexterity, and intelligence.
    Stats(Stats),
    /// Hit, stamina, and mana pools.
    Vitals(Vitals),
    /// War mode state and notoriety.
    WarMode(WarMode),
    /// Pre-lift placement of a currently held item.
    LiftOrigin(LiftOrigin),
    /// The account that plays this mobile.
    PlayerCharacter(PlayerCharacter),
    /// Skill values and locks.
    Skills(Box<Skills>),
    /// Home and range of a creature the shard plays (RFC-0019).
    Creature(Creature),
    /// Units in a stack of an item (RFC-0021).
    Amount(Amount),
    /// First-class flat-ontology collective entity and its cached aggregates.
    Collective(Collective),
    /// First-class crisis entity.
    Crisis(Crisis),
    /// Tiered cognitive agency component (RFC-0018).
    Mind(Mind),
    /// Physical readable chronicle entry on a book/scroll item (RFC-0018 §7).
    ChronicleEntry(ChronicleEntry),
    /// Physical written claim on a document item (RFC-0006 B2).
    ClaimRecord(ClaimRecord),
    /// Physical wax or stamped seal on a document item (RFC-0006 B2).
    AuthoritySeal(AuthoritySeal),
    /// Orthogonal material properties (RFC-0006 Pillar B1).
    MaterialProps(MaterialProps),
    /// Per-instance dynamic material state (RFC-0006 Pillar B1).
    MaterialState(MaterialState),
    /// Local forensic terrain mark (RFC-0009).
    TerrainMark(TerrainMark),
    /// Cross-realm mirror spirit state (RFC-0006 pillar B4).
    MirrorSpirit(MirrorSpirit),
    /// A ghost's living body and hue (RFC-0023).
    Dead(Dead),
    /// Murders a mobile was reported for (RFC-0027).
    Murders(Murders),
    /// How fed a mobile is (basic parity front 8).
    Hunger(Hunger),
    /// The standing order of a pet (RFC-0032).
    PetOrder(PetOrder),
    /// What a renamed pet was called in the wild (RFC-0032).
    WildName(WildName),
    /// The lock arrows of a mobile's stats (RFC-0015 §5).
    StatLocks(StatLocks),
    /// A mobile hidden from sight (basic parity front 8).
    Hidden(Hidden),
    /// A poisoned mobile (basic parity front 12).
    Poisoned(Poisoned),
    /// A mobile the miasma does not dim (RFC-0033 §7).
    MiasmaProtection(MiasmaProtection),
    /// An item that stands in the way (RFC-0040 §1).
    Barrier(Barrier),
    /// The leaf of a door (RFC-0040 §1).
    Door(Door),
    /// An explorer's progression and knockout charges (RFC-0033 §3.1).
    ExplorerProgress(ExplorerProgress),
    /// A knocked-out mobile (RFC-0033 §6).
    Downed(Downed),
    /// A mobile dead for good (RFC-0033 §6).
    Permadead(Permadead),
    /// What is left of an account's explorer dead for good (RFC-0033 §6.3).
    Epitaph(Epitaph),
    /// A downed victim that cannot be executed yet (RFC-0033 §6).
    ExecuteCooldown(ExecuteCooldown),
    /// A rest being taken at an inn (RFC-0033 §6.2).
    InnRest(InnRest),
    /// A cycle of the Labyrinth (RFC-0033 §2).
    LabyrinthCycle(LabyrinthCycle),
    /// A portal to the Labyrinth (RFC-0033 §2).
    PortalGate(PortalGate),
    /// The rule of a Labyrinth floor (RFC-0033 §2).
    FloorRule(FloorRule),
    /// How an explorer entered the Labyrinth this cycle (RFC-0033 §2).
    CycleEntry(CycleEntry),
    /// What an essence grants (RFC-0033 §3).
    EssenceProps(EssenceProps),
    /// An essence lying on the ground (RFC-0033 §3).
    EssenceDrop(EssenceDrop),
    /// A magic stone (RFC-0033 §3).
    MagicStone(MagicStone),
    /// A fragment stone that reads the past (RFC-0033 §3).
    FragmentStone(FragmentStone),
    /// What a player left on the ground (RFC-0021 §6).
    Litter(Litter),
    /// Per-mobile scale percentage (`50..=250`, RFC-0041 §1).
    BodyScale(BodyScale),
    /// Narrow-passage region blocking giant mobiles (RFC-0040, RFC-0041 §1).
    NarrowPassage(NarrowPassage),
    /// A chamber of a floor (RFC-0040 §1).
    Space(Space),
    /// What joins a floor's chambers (RFC-0040 §1).
    Opening(Opening),
    /// Something people say (RFC-0038 §7).
    Tale(Tale),
    /// A building (RFC-0065 §4).
    StructureRoot(StructureRoot),
    /// What a part of a building is in its blueprint (RFC-0065 §4).
    BlueprintKey(BlueprintKey),
    /// A room of a building (RFC-0065 §4).
    SpaceCell(SpaceCell),
    /// A wall of a building (RFC-0065 §4).
    BoundarySegment(BoundarySegment),
    /// A way through a wall (RFC-0065 §4).
    WallPortal(WallPortal),
    /// A room whose walls changed (RFC-0065 §4).
    AirtightDirty(AirtightDirty),
    /// Live smoke and heat inside a room (RFC-0065 §4).
    CellAtmosphere(CellAtmosphere),
    /// A vertical stairwell link between storeys (RFC-0065 §4).
    VerticalLink(VerticalLink),
}

impl SnapshotComponent {
    /// Stable storage key for this component type, independent of Rust item names.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        self.kind().as_str()
    }
}

/// Which Entity-Entity relationship a [`SnapshotRelation`] records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RelationKind {
    /// `(InFacet, Facet)` spatial placement.
    InFacet,
    /// `(ContainedIn, Container)` acyclic containment.
    ContainedIn,
    /// `(EquippedBy, Mobile)` equipment slot.
    EquippedBy,
    /// Symmetric combat hostility.
    HostileTo,
    /// Symmetric alliance.
    AlliedWith,
    /// Non-exclusive faction membership.
    MemberOf,
    /// `(HeldBy, Mobile)` item currently lifted by a mobile.
    HeldBy,
    /// `(Targeting, Target)` aim.
    Targeting,
    /// `DontFragment` acquaintance tag relation `(Knows, Target)`.
    Knows,
    /// `DontFragment` signed opinion relation `(Opinion, Target)` with [`RelationData::Opinion`].
    Opinion,
    /// `DontFragment` debt relation `(Owes, Creditor)` with [`RelationData::Owes`].
    Owes,
    /// `DontFragment` commercial tie tag relation `(TradesWith, Partner)`.
    TradesWith,
    /// `DontFragment` collective membership `(CollectiveMember, Collective)` with
    /// [`RelationData::CollectiveMember`].
    CollectiveMember,
    /// `(Entity, BackedBy, DocumentItem)` physical evidentiary backing.
    BackedBy,
    /// `(DocumentItem, IssuedBy, AuthorityEntity)` physical authorship/issuance.
    IssuedBy,
    /// Symmetric cross-realm entanglement `(EntityA, EntangledWith, EntityB)`.
    EntangledWith,
    /// `(Pet, ControlledBy, Master)` a tamed creature's owner (RFC-0032).
    ControlledBy,
    /// `(Mount, RiddenBy, Rider)` a mount and who rides it (RFC-0032).
    RiddenBy,
    /// `(Pet, StabledBy, Keeper)` a pet in a stable and who keeps it (RFC-0032).
    StabledBy,
    /// `(Held, GrappledBy, Grappler)` a mobile and who holds it (RFC-0041).
    GrappledBy,
    /// `DontFragment` tag relation `(Explorer, FirstKill, SpeciesPrefab)` (RFC-0033).
    FirstKill,
    /// `DontFragment` relation `(Explorer, SpeciesKills, SpeciesPrefab)` with
    /// [`RelationData::SpeciesKills`] (RFC-0033).
    SpeciesKills,
    /// `DontFragment` relation `(Explorer, AbsorbedEssence, Essence)` with
    /// [`RelationData::AbsorbedEssence`] (RFC-0033).
    AbsorbedEssence,
    /// `DontFragment` relation `(Knower, KnownMurders, Murderer)` with
    /// [`RelationData::KnownMurders`] (RFC-0038).
    KnownMurders,
    /// `(Space, ConnectedVia, Opening)` a chamber and a way out of it (RFC-0040 §1).
    ConnectedVia,
    /// `DontFragment` tag relation `(Tale, About, Whom)`: who is said to have done it (RFC-0038).
    About,
    /// `DontFragment` tag relation `(Tale, Against, Victim)`: to whom (RFC-0038).
    Against,
    /// `DontFragment` relation `(Listener, Holds, Tale)` with [`RelationData::Holds`] (RFC-0038).
    Holds,
    /// `(cell | wall | portal, PartOfStructure, building)` (RFC-0065 §4).
    PartOfStructure,
    /// `DontFragment` tag relation `(cell, BoundedBy, wall)` (RFC-0065 §4).
    BoundedBy,
    /// `DontFragment` tag relation `(portal, HostedIn, wall)` (RFC-0065 §4).
    HostedIn,
    /// `DontFragment` tag relation `(portal, Connects, cell)` (RFC-0065 §4).
    Connects,
    /// `DontFragment` tag relation `(lower_wall, Supports, upper_wall)` (RFC-0065 §4).
    Supports,
}

impl RelationKind {
    /// Every relationship kind, in canonical order.
    pub const ALL: [Self; 33] = [
        Self::InFacet,
        Self::ContainedIn,
        Self::EquippedBy,
        Self::HostileTo,
        Self::AlliedWith,
        Self::MemberOf,
        Self::HeldBy,
        Self::Targeting,
        Self::Knows,
        Self::Opinion,
        Self::Owes,
        Self::TradesWith,
        Self::CollectiveMember,
        Self::BackedBy,
        Self::IssuedBy,
        Self::EntangledWith,
        Self::ControlledBy,
        Self::RiddenBy,
        Self::StabledBy,
        Self::GrappledBy,
        Self::FirstKill,
        Self::SpeciesKills,
        Self::AbsorbedEssence,
        Self::KnownMurders,
        Self::ConnectedVia,
        Self::About,
        Self::Against,
        Self::Holds,
        Self::PartOfStructure,
        Self::BoundedBy,
        Self::HostedIn,
        Self::Connects,
        Self::Supports,
    ];

    /// Whether this relation carries a [`RelationData`] payload.
    #[must_use]
    pub const fn has_data(self) -> bool {
        matches!(
            self,
            Self::Opinion
                | Self::Owes
                | Self::CollectiveMember
                | Self::SpeciesKills
                | Self::AbsorbedEssence
                | Self::KnownMurders
                | Self::Holds
        )
    }

    /// Whether this relation uses `DontFragment` sparse storage in Flecs.
    #[must_use]
    pub const fn is_dont_fragment(self) -> bool {
        matches!(
            self,
            Self::Knows
                | Self::Opinion
                | Self::Owes
                | Self::TradesWith
                | Self::CollectiveMember
                | Self::FirstKill
                | Self::SpeciesKills
                | Self::AbsorbedEssence
                | Self::KnownMurders
                | Self::About
                | Self::Against
                | Self::Holds
        )
    }

    /// Stable storage key for this relationship, independent of Rust item names.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InFacet => "InFacet",
            Self::ContainedIn => "ContainedIn",
            Self::EquippedBy => "EquippedBy",
            Self::HostileTo => "HostileTo",
            Self::AlliedWith => "AlliedWith",
            Self::MemberOf => "MemberOf",
            Self::HeldBy => "HeldBy",
            Self::Targeting => "Targeting",
            Self::Knows => "Knows",
            Self::Opinion => "Opinion",
            Self::Owes => "Owes",
            Self::TradesWith => "TradesWith",
            Self::CollectiveMember => "CollectiveMember",
            Self::BackedBy => "BackedBy",
            Self::IssuedBy => "IssuedBy",
            Self::EntangledWith => "EntangledWith",
            Self::ControlledBy => "ControlledBy",
            Self::RiddenBy => "RiddenBy",
            Self::StabledBy => "StabledBy",
            Self::GrappledBy => "GrappledBy",
            Self::FirstKill => "FirstKill",
            Self::SpeciesKills => "SpeciesKills",
            Self::AbsorbedEssence => "AbsorbedEssence",
            Self::KnownMurders => "KnownMurders",
            Self::ConnectedVia => "ConnectedVia",
            Self::About => "About",
            Self::Against => "Against",
            Self::Holds => "Holds",
            Self::PartOfStructure => "PartOfStructure",
            Self::BoundedBy => "BoundedBy",
            Self::HostedIn => "HostedIn",
            Self::Connects => "Connects",
            Self::Supports => "Supports",
        }
    }

    /// Parses a key produced by [`RelationKind::as_str`].
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == key)
    }
}

/// Typed payload carried by a data-bearing [`SnapshotRelation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RelationData {
    /// Signed opinion score (`-1000..=1000`) for [`RelationKind::Opinion`].
    Opinion(i16),
    /// Debt amount for [`RelationKind::Owes`].
    Owes(u32),
    /// Role held in a collective for [`RelationKind::CollectiveMember`].
    CollectiveMember(CollectiveRole),
    /// How many of a species an explorer has killed, for [`RelationKind::SpeciesKills`].
    SpeciesKills(u32),
    /// How far an absorbed essence is tamed, for [`RelationKind::AbsorbedEssence`].
    AbsorbedEssence(AbsorbedEssence),
    /// How many of someone's murders the subject saw, for [`RelationKind::KnownMurders`].
    KnownMurders(u16),
    /// What the subject was told of a tale, for [`RelationKind::Holds`].
    Holds(Holding),
}

impl RelationData {
    /// The [`RelationKind`] this payload belongs to.
    #[must_use]
    pub const fn kind(self) -> RelationKind {
        match self {
            Self::Opinion(_) => RelationKind::Opinion,
            Self::Owes(_) => RelationKind::Owes,
            Self::CollectiveMember(_) => RelationKind::CollectiveMember,
            Self::SpeciesKills(_) => RelationKind::SpeciesKills,
            Self::AbsorbedEssence(_) => RelationKind::AbsorbedEssence,
            Self::KnownMurders(_) => RelationKind::KnownMurders,
            Self::Holds(_) => RelationKind::Holds,
        }
    }
}

/// What a snapped relationship points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RelationTarget {
    /// Another serialised entity.
    Entity(Serial),
    /// A facet (target of `InFacet`).
    Facet(Facet),
    /// A named faction or guild (target of `MemberOf`).
    Faction(String),
    /// A named prefab, such as the species of `FirstKill` and `SpeciesKills` (RFC-0033).
    Prefab(String),
}

impl RelationTarget {
    /// Stable storage key: `serial:0x00000001`, `facet:Felucca`, `faction:OrderOfSilver`, or
    /// `prefab:Goblin`.
    #[must_use]
    pub fn object_key(&self) -> String {
        match self {
            Self::Entity(serial) => format!("serial:{serial}"),
            Self::Facet(facet) => format!("facet:{facet:?}"),
            Self::Faction(name) => format!("faction:{name}"),
            Self::Prefab(name) => format!("prefab:{name}"),
        }
    }

    /// Parses a key produced by [`RelationTarget::object_key`].
    #[must_use]
    pub fn parse_object_key(key: &str) -> Option<Self> {
        if let Some(raw) = key.strip_prefix("serial:") {
            let value = raw.strip_prefix("0x").unwrap_or(raw);
            return u32::from_str_radix(value, 16)
                .ok()
                .map(|raw| Self::Entity(Serial::new(raw)));
        }
        if let Some(name) = key.strip_prefix("facet:") {
            return [
                Facet::Felucca,
                Facet::Trammel,
                Facet::Ilshenar,
                Facet::Malas,
                Facet::Tokuno,
                Facet::TerMur,
            ]
            .into_iter()
            .find(|facet| format!("{facet:?}") == name)
            .map(Self::Facet);
        }
        if let Some(name) = key.strip_prefix("prefab:") {
            return Some(Self::Prefab(name.to_string()));
        }
        key.strip_prefix("faction:")
            .map(|name| Self::Faction(name.to_string()))
    }
}

/// One directed Entity-Entity relationship.
///
/// Symmetric relationships (`HostileTo`, `AlliedWith`, `EntangledWith`) are stored as both directed edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRelation {
    /// Entity that holds the relationship.
    pub subject: Serial,
    /// Relationship kind.
    pub kind: RelationKind,
    /// What it points at.
    pub target: RelationTarget,
    /// Optional pair payload for data-bearing relations (`Opinion`, `Owes`, `CollectiveMember`).
    pub data: Option<RelationData>,
}

impl SnapshotRelation {
    /// Canonical ordering key: subject, then relationship, then [`RelationTarget::object_key`],
    /// then optional payload.
    #[must_use]
    pub fn sort_key(&self) -> (u32, &'static str, String, Option<RelationData>) {
        (
            self.subject.raw(),
            self.kind.as_str(),
            self.target.object_key(),
            self.data,
        )
    }
}

/// A snapped entity: its serial, marker tags, optional prefab, and instance-owned components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotEntity {
    /// Authoritative UO serial.
    pub serial: Serial,
    /// Carries `MobileTag`.
    pub mobile: bool,
    /// Carries `ItemTag`.
    pub item: bool,
    /// Name of the `flecs::IsA` prefab this entity inherits from, if any.
    pub prefab: Option<String>,
    /// Instance-owned components, sorted by [`SnapshotComponent::type_name`].
    pub components: Vec<SnapshotComponent>,
}

/// A snapped `flecs::IsA` prefab template and its own components. Instances share its `Name`,
/// `Body`, `Hue` and `Weight` until they set their own, and get a copy of the rest when they
/// spawn (RFC-0021).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefabSnapshot {
    /// Prefab name (unique within a snapshot).
    pub name: String,
    /// Prefab-owned components, sorted by [`SnapshotComponent::type_name`].
    pub components: Vec<SnapshotComponent>,
}

/// Next free serial per entity range, so reloaded worlds never reuse a live serial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SerialCursors {
    /// Next mobile serial (`0x0000_0001..=0x3FFF_FFFF`).
    pub next_mobile: u32,
    /// Next item serial (`0x4000_0000..=0x7FFF_FFFF`).
    pub next_item: u32,
    /// Next social/collective/crisis entity serial (`0x8000_0000..=0xFFFF_FFFE`).
    pub next_social: u32,
}

/// A complete, self-describing snapshot of an `EcsrWorld`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldSnapshot {
    /// Format version; always [`SNAPSHOT_FORMAT_VERSION`] for snapshots produced by this crate.
    pub format_version: u32,
    /// Prefab templates, sorted by name.
    pub prefabs: Vec<PrefabSnapshot>,
    /// Faction and guild names, sorted.
    pub factions: Vec<String>,
    /// Serialised entities, sorted by serial.
    pub entities: Vec<SnapshotEntity>,
    /// Directed relationships, sorted by [`SnapshotRelation::sort_key`].
    pub relations: Vec<SnapshotRelation>,
    /// Serial allocator state.
    pub cursors: SerialCursors,
}
