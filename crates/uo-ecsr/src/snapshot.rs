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
    Amount, AuthoritySeal, Body, ClaimRecord, Creature, EquipSlot, Facing, Hue, LiftOrigin, Name,
    PlayerCharacter, Position, Skills, Stats, Vitals, WarMode, Weight,
};

/// Snapshot format version carried by [`WorldSnapshot::format_version`].
pub const SNAPSHOT_FORMAT_VERSION: u32 = 1;

/// One instance-owned (not prefab-inherited) component of a snapped entity or prefab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotComponent {
    /// Display name.
    Name(Name),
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
    /// Physical written claim on a document item (RFC-0006 B2).
    ClaimRecord(ClaimRecord),
    /// Physical wax or stamped seal on a document item (RFC-0006 B2).
    AuthoritySeal(AuthoritySeal),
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
    /// `(Entity, BackedBy, DocumentItem)` physical evidentiary backing.
    BackedBy,
    /// `(DocumentItem, IssuedBy, AuthorityEntity)` physical authorship/issuance.
    IssuedBy,
}

impl RelationKind {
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
            Self::BackedBy => "BackedBy",
            Self::IssuedBy => "IssuedBy",
        }
    }

    /// Parses a key produced by [`RelationKind::as_str`].
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        [
            Self::InFacet,
            Self::ContainedIn,
            Self::EquippedBy,
            Self::HostileTo,
            Self::AlliedWith,
            Self::MemberOf,
            Self::HeldBy,
            Self::Targeting,
            Self::BackedBy,
            Self::IssuedBy,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == key)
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
}

impl RelationTarget {
    /// Stable storage key: `serial:0x00000001`, `facet:Felucca`, or `faction:OrderOfSilver`.
    #[must_use]
    pub fn object_key(&self) -> String {
        match self {
            Self::Entity(serial) => format!("serial:{serial}"),
            Self::Facet(facet) => format!("facet:{facet:?}"),
            Self::Faction(name) => format!("faction:{name}"),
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
        key.strip_prefix("faction:")
            .map(|name| Self::Faction(name.to_string()))
    }
}

/// One directed Entity-Entity relationship.
///
/// Symmetric relationships (`HostileTo`, `AlliedWith`) are stored as both directed edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRelation {
    /// Entity that holds the relationship.
    pub subject: Serial,
    /// Relationship kind.
    pub kind: RelationKind,
    /// What it points at.
    pub target: RelationTarget,
}

impl SnapshotRelation {
    /// Canonical ordering key: subject, then relationship, then [`RelationTarget::object_key`].
    #[must_use]
    pub fn sort_key(&self) -> (u32, &'static str, String) {
        (
            self.subject.raw(),
            self.kind.as_str(),
            self.target.object_key(),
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

/// Next free serial per UO serial range, so reloaded worlds never reuse a live serial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SerialCursors {
    /// Next mobile serial (`0x0000_0001..=0x3FFF_FFFF`).
    pub next_mobile: u32,
    /// Next item serial (`0x4000_0000..=0x7FFF_FFFF`).
    pub next_item: u32,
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
