//! Flecs v4 world wrapper implementing Not-a-Tree relational RPG operations and Serial indexing.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use flecs_ecs::prelude::*;
use thiserror::Error;
use uo_types::{Direction, Facet, Layer, Notoriety, Point3D, Serial, SkillLock, Stat};

use crate::chemistry::{PARCHMENT_PROPS, SEEDED_MATERIALS, WAX_PROPS};
use crate::command::{
    DocumentPlacement, ItemMade, NewStack, SocialRelation, TradeSide, UnitsTaken,
};
use crate::components::{
    AlliedWith, Amount, AuthoritySeal, BackedBy, Body, ChronicleEntry, ClaimRecord, Collective,
    CollectiveMember, CollectiveRole, CollectiveTag, ContainedIn, ControlledBy, Creature, Crisis,
    CrisisStage, CrisisTag, Dead, EntangledWith, EquipSlot, EquippedBy, Facing, HUNGER_MAX, HeldBy,
    Hidden, HostileTo, Hue, Hunger, InFacet, IssuedBy, ItemTag, Knows, LiftOrigin, MaterialProps,
    MaterialState, MemberOf, Mind, MindTier, MirrorPhase, MirrorSpirit, MobileTag, Murders, Name,
    OPINION_MAX, OPINION_MIN, Opinion, Owes, POISON_LEVEL_MAX, PetOrder, PlayerCharacter, Poisoned,
    Position, RiddenBy, SerialComponent, Skills, StatLocks, Stats, Targeting, TerrainMark,
    TradesWith, Vitals, WarMode, Weight, mount_item,
};
use crate::fact::{ComponentKind, Fact};
use crate::snapshot::{
    PrefabSnapshot, RelationData, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION,
    SerialCursors, SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
use crate::spatial::{GridKind, SpatialGrid};

/// Errors produced by ECSR world operations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EcsrError {
    /// Target serial was not found in the world index.
    #[error("unknown entity serial {0}")]
    UnknownSerial(Serial),
    /// The player character is in the world, so it cannot be deleted.
    #[error("{0} is in the world")]
    CharacterOnline(Serial),
    /// Moving a container into itself or one of its descendants would violate acyclicity.
    #[error("containment cycle rejected: cannot place {item} inside {container}")]
    ContainmentCycle {
        /// Item being moved.
        item: Serial,
        /// Target container.
        container: Serial,
    },
    /// Serial allocator exhausted a range.
    #[error("serial space exhausted")]
    SerialSpaceExhausted,
    /// The serial does not belong to a mobile.
    #[error("{0} is not a mobile")]
    NotAMobile(Serial),
    /// The serial does not belong to an item.
    #[error("{0} is not an item")]
    NotAnItem(Serial),
    /// The mobile already has an item on its cursor.
    #[error("{mobile} is already holding {held}")]
    AlreadyHolding {
        /// Mobile doing the lift.
        mobile: Serial,
        /// Item already on its cursor.
        held: Serial,
    },
    /// The item is already on some mobile's cursor.
    #[error("{0} is already held")]
    ItemAlreadyHeld(Serial),
    /// The mobile is not holding that item.
    #[error("{mobile} is not holding {item}")]
    NotHolding {
        /// Mobile that tried to drop.
        mobile: Serial,
        /// Item it tried to drop.
        item: Serial,
    },
    /// The item is nowhere a mobile could lift it from (no ground, container or equipment).
    #[error("{0} cannot be lifted from where it is")]
    NotLiftable(Serial),
    /// The equipment layer is already taken.
    #[error("layer {layer:?} of {mobile} is occupied")]
    LayerOccupied {
        /// Target mobile.
        mobile: Serial,
        /// Requested layer.
        layer: Layer,
    },
    /// A ground position lies outside its facet.
    #[error("({x}, {y}) lies outside {facet:?}")]
    OutOfFacet {
        /// Facet.
        facet: Facet,
        /// X coordinate.
        x: u16,
        /// Y coordinate.
        y: u16,
    },
    /// A snapshot cannot be restored.
    #[error("invalid snapshot: {0}")]
    InvalidSnapshot(String),
    /// A fact cannot be applied to this world.
    #[error("invalid fact: {0}")]
    InvalidFact(String),
    /// No skill has this id.
    #[error("no skill has id {0}")]
    UnknownSkill(u8),
    /// No prefab (item type) has this name.
    #[error("no prefab is named {0}")]
    UnknownPrefab(String),
    /// A prefab definition is malformed: a bad name, a component twice, or a component that
    /// only an instance can have.
    #[error("invalid prefab: {0}")]
    InvalidPrefab(String),
    /// A stack of an item must hold at least one unit.
    #[error("an item stack cannot be empty")]
    ZeroAmount,
    /// Two items cannot be one stack: another type or hue, or more than [`MAX_STACK`] units
    /// together (RFC-0025 §1).
    #[error("{item} cannot join the stack {stack}")]
    NotStackable {
        /// The item that would join.
        item: Serial,
        /// The stack it would join.
        stack: Serial,
    },
    /// The mobile cannot be harmed: a person the shard plays (RFC-0026).
    #[error("{0} cannot be harmed")]
    Invulnerable(Serial),

    /// The item is not carried by the mobile that would use it.
    #[error("{item} is not carried by {mobile}")]
    NotCarried {
        /// The mobile.
        mobile: Serial,
        /// The item.
        item: Serial,
    },

    /// More units were asked of a stack than it holds.
    #[error("{item} holds fewer than {amount} units")]
    TooFewUnits {
        /// The stack.
        item: Serial,
        /// Units asked for.
        amount: u16,
    },
    /// The item is not lying on the ground.
    #[error("{0} is not on the ground")]
    NotOnGround(Serial),
    /// The item is not inside a container.
    #[error("{0} is not in a container")]
    NotInContainer(Serial),
    /// The item holds other items.
    #[error("{0} holds other items")]
    NotEmpty(Serial),
    /// The prefab is not an item type: it owns more than an item's look (the `Human` prefab
    /// owns `Stats`, for one).
    #[error("{0} is not an item type")]
    NotAnItemType(String),
    /// Cannot entangle or sever an entity with itself.
    #[error("cannot entangle {0} with itself")]
    SelfEntanglement(Serial),
    /// The serial does not belong to a collective entity.
    #[error("{0} is not a collective")]
    NotACollective(Serial),
    /// The serial does not belong to a crisis entity.
    #[error("{0} is not a crisis")]
    NotACrisis(Serial),
    /// The entity does not carry a [`Mind`] component.
    #[error("{0} does not have a Mind component")]
    NotAMind(Serial),
    /// A social or structural relationship operation was malformed.
    #[error("invalid relation: {0}")]
    InvalidRelation(String),
    /// A forged seal's craftsmanship quality exceeds `MAX_SEAL_QUALITY` (1000).
    #[error("forged seal quality {0} exceeds maximum 1000")]
    InvalidForgedQuality(u16),
    /// The document has no [`AuthoritySeal`].
    #[error("{0} has no authority seal")]
    MissingSeal(Serial),
    /// The document's [`AuthoritySeal`] is already broken.
    #[error("authority seal on {0} is already broken")]
    SealAlreadyBroken(Serial),
    /// The document has no [`ClaimRecord`].
    #[error("{0} has no claim record")]
    MissingClaim(Serial),
    /// The document's [`ClaimRecord`] is already revoked.
    #[error("claim on {0} is already revoked")]
    ClaimAlreadyRevoked(Serial),
    /// A mobile cannot fight itself (RFC-0023).
    #[error("{0} cannot attack itself")]
    SelfTarget(Serial),
    /// The mobile has no hits left to fight with or to lose (RFC-0023).
    #[error("{0} has no hits left")]
    NoHitsLeft(Serial),
    /// The defender is not within melee reach of the attacker (RFC-0023).
    #[error("{defender} is out of {attacker}'s reach")]
    OutOfReach {
        /// Who swings.
        attacker: Serial,
        /// At whom.
        defender: Serial,
    },
    /// The mobile is a ghost, which cannot fight, lift or die again (RFC-0023).
    #[error("{0} is dead")]
    Dead(Serial),
    /// Only a ghost can be resurrected (RFC-0023).
    #[error("{0} is not dead")]
    NotDead(Serial),
    /// Only a corpse decays (RFC-0023).
    #[error("{0} is not a corpse")]
    NotACorpse(Serial),
    /// Only a creature is dismissed (RFC-0027).
    #[error("{0} is not a creature")]
    NotACreature(Serial),
    /// A creature that already has a master cannot be tamed again (RFC-0032).
    #[error("{0} already has a master")]
    AlreadyControlled(Serial),
    /// Only a creature with a master takes orders (RFC-0032).
    #[error("{0} has no master")]
    NotAPet(Serial),
    /// A pet takes orders only from its own master (RFC-0032).
    #[error("{pet} is not a pet of {master}")]
    NotTheMaster {
        /// The pet.
        pet: Serial,
        /// Who gave the order.
        master: Serial,
    },
    /// Only horses, llamas and ostards are ridden (RFC-0032).
    #[error("{0} cannot be ridden")]
    NotMountable(Serial),
    /// A rider has one mount, and a mount one rider (RFC-0032).
    #[error("{0} already rides or is ridden")]
    AlreadyMounted(Serial),
    /// Only a rider dismounts (RFC-0032).
    #[error("{0} rides nothing")]
    NotRiding(Serial),
}

/// Phase transition recorded when a [`MirrorSpirit`] shifts across resonance thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MirrorPhaseTransition {
    /// Mirror spirit serial.
    pub spirit: Serial,
    /// Phase before the transition.
    pub from: MirrorPhase,
    /// Phase after the transition.
    pub to: MirrorPhase,
    /// Updated resonance (`0..=1000`).
    pub resonance: u16,
    /// Updated UO palette hue shift.
    pub phase_hue: u16,
}

/// Deterministic summary produced by [`EcsrWorld::propagate_mirror_perturbation`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MirrorCascadeSummary {
    /// Serial of the perturbed anchor entity.
    pub anchor: Serial,
    /// Requested perturbation intensity.
    pub intensity: u16,
    /// Mirror spirit serials that received non-zero resonance during propagation.
    pub affected_spirits: Vec<Serial>,
    /// Phase transitions triggered during propagation.
    pub phase_transitions: Vec<MirrorPhaseTransition>,
    /// Affected mirror spirits currently in [`MirrorPhase::Ruptured`].
    pub ruptured_spirits: Vec<Serial>,
    /// Total resonance flux transferred across entangled mirror pairs.
    pub inverted_echo_intensity: u32,
}

/// Maximum forged seal craftsmanship quality (`0..=1000`, matching UO skill scale).
pub const MAX_SEAL_QUALITY: u16 = 1000;

/// The graphic of a corpse (RFC-0023); its amount is the body of the mobile that fell.
pub const CORPSE_GRAPHIC: u16 = 0x2006;
/// The graphic of the robe a ghost wears (RFC-0023).
pub const DEATH_ROBE_GRAPHIC: u16 = 0x204E;
/// The ghost body of a male character.
pub const GHOST_BODY_MALE: u16 = 0x192;
/// The ghost body of a female character.
pub const GHOST_BODY_FEMALE: u16 = 0x193;

/// The ghost body for a living `body`: female for the female human and elf bodies, else male.
#[must_use]
pub const fn ghost_body(body: u16) -> u16 {
    match body {
        0x191 | 0x25E => GHOST_BODY_FEMALE,
        _ => GHOST_BODY_MALE,
    }
}

/// Where and by whom a physical item/document is currently controlled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimControl {
    /// Held on `mobile`'s cursor (`HeldBy`), optionally via an enclosing container.
    HeldOnCursor {
        /// Controlling mobile serial.
        mobile: Serial,
        /// Immediate container holding the item, if held inside a container.
        via_container: Option<Serial>,
    },
    /// Equipped on `mobile` (`EquippedBy`), directly or inside a worn container (e.g. backpack).
    PossessedBy {
        /// Possessing mobile serial.
        mobile: Serial,
        /// Immediate container holding the item, if inside a worn container.
        via_container: Option<Serial>,
    },
    /// Lying on the ground at `(facet, pos)`, directly or inside a ground container (e.g. chest).
    OnGround {
        /// Facet where the item or its root container rests.
        facet: Facet,
        /// Tile coordinates where the item or its root container rests.
        pos: Point3D,
        /// Immediate container holding the item, if inside a ground container.
        via_container: Option<Serial>,
    },
    /// Unplaced in the world (no holder, container, wearer, or ground position).
    Unplaced,
}

impl ClaimControl {
    /// Returns the controlling mobile's serial if the item is held, equipped, or inside a
    /// mobile's worn/held container.
    #[must_use]
    pub const fn controller(self) -> Option<Serial> {
        match self {
            Self::HeldOnCursor { mobile, .. } | Self::PossessedBy { mobile, .. } => Some(mobile),
            Self::OnGround { .. } | Self::Unplaced => None,
        }
    }
}

/// Outcome of inspecting a document's [`AuthoritySeal`] against a verifier's scrutiny.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealVerdict {
    /// Document has no [`AuthoritySeal`] component.
    Unsealed,
    /// Authentic seal (`forged_quality == None`) and intact.
    AuthenticIntact,
    /// Authentic seal (`forged_quality == None`), but broken (`intact == false`).
    AuthenticBroken,
    /// Counterfeit seal caught by the inspector (`scrutiny_skill >= quality`).
    DetectedForgery {
        /// Counterfeit craftsmanship quality.
        quality: u16,
    },
    /// Counterfeit seal that fooled the inspector (`scrutiny_skill < quality`).
    ConvincingForgery {
        /// Counterfeit craftsmanship quality.
        quality: u16,
    },
}

/// Deterministic inspection report for a physical claim document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimInspection {
    /// Serial of the inspected document item.
    pub document: Serial,
    /// Claim record on the document, if present.
    pub claim: Option<ClaimRecord>,
    /// Seal metadata on the document, if present.
    pub seal: Option<AuthoritySeal>,
    /// Entity recorded by `(document, IssuedBy, entity)`, if any.
    pub issued_by: Option<Serial>,
    /// Entities currently linked to this document via `(entity, BackedBy, document)`.
    pub backed_entities: Vec<Serial>,
    /// Physical custody/location chain of the document.
    pub holder: ClaimControl,
    /// Whether the seal is intact (`false` if missing or broken).
    pub seal_intact: bool,
    /// Outcome of comparing the seal against `scrutiny_skill`.
    pub verdict: SealVerdict,
    /// Whether the claim appears enforceable to this inspector (non-revoked `ClaimRecord`,
    /// intact seal, and verdict is `AuthenticIntact` or `ConvincingForgery`).
    pub appears_enforceable: bool,
    /// Whether the claim is objectively authentic (`ClaimRecord` present, not revoked, and
    /// `AuthenticIntact`).
    pub objectively_authentic: bool,
    /// Diegetic UO roleplay inspection description string.
    pub description: String,
}

/// Monotonic allocator respecting strict Mobile, Item, and Social entity serial ranges.
#[derive(Debug, Clone)]
pub struct SerialAllocator {
    next_mobile: u32,
    next_item: u32,
    next_social: u32,
}

impl Default for SerialAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl SerialAllocator {
    /// Creates an allocator starting at the first valid Mobile, Item, and Social serials.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_mobile: Serial::MOBILE_MIN,
            next_item: Serial::ITEM_MIN,
            next_social: Serial::SOCIAL_MIN,
        }
    }

    /// Allocates the next Mobile serial (`0x0000_0001..=0x3FFF_FFFF`).
    pub fn alloc_mobile(&mut self) -> Result<Serial, EcsrError> {
        if self.next_mobile > Serial::MOBILE_MAX {
            return Err(EcsrError::SerialSpaceExhausted);
        }
        let s = Serial::new(self.next_mobile);
        self.next_mobile += 1;
        Ok(s)
    }

    /// Allocates the next Item serial (`0x4000_0000..=0x7FFF_FFFF`).
    pub fn alloc_item(&mut self) -> Result<Serial, EcsrError> {
        if self.next_item > Serial::ITEM_MAX {
            return Err(EcsrError::SerialSpaceExhausted);
        }
        let s = Serial::new(self.next_item);
        self.next_item += 1;
        Ok(s)
    }

    /// Allocates the next non-wire Social entity serial (`0x8000_0000..=0xFFFF_FFFE`).
    pub fn alloc_social(&mut self) -> Result<Serial, EcsrError> {
        if self.next_social > Serial::SOCIAL_MAX {
            return Err(EcsrError::SerialSpaceExhausted);
        }
        let s = Serial::new(self.next_social);
        self.next_social += 1;
        Ok(s)
    }

    /// Moves the cursor of `serial`'s range past it, so a replayed spawn is never handed out
    /// again.
    pub(crate) fn observe(&mut self, serial: Serial) {
        let next = serial.raw().saturating_add(1);
        if serial.is_mobile() {
            self.next_mobile = self.next_mobile.max(next);
        } else if serial.is_item() {
            self.next_item = self.next_item.max(next);
        } else if serial.is_social() {
            self.next_social = self.next_social.max(next);
        }
    }

    /// The next serials this allocator would hand out.
    #[must_use]
    pub const fn cursors(&self) -> SerialCursors {
        SerialCursors {
            next_mobile: self.next_mobile,
            next_item: self.next_item,
            next_social: self.next_social,
        }
    }

    /// Resumes allocation from saved cursors.
    #[must_use]
    pub const fn from_cursors(cursors: SerialCursors) -> Self {
        Self {
            next_mobile: cursors.next_mobile,
            next_item: cursors.next_item,
            next_social: cursors.next_social,
        }
    }
}

/// Immutable snapshot of a mobile's wire-relevant state for `uo-world` packet serialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobileSnapshot {
    /// UO mobile serial.
    pub serial: Serial,
    /// Display name.
    pub name: String,
    /// Body graphic ID.
    pub body: u16,
    /// Body hue.
    pub hue: u16,
    /// World coordinates.
    pub pos: Point3D,
    /// Current facing.
    pub direction: Direction,
    /// Running flag.
    pub running: bool,
    /// Facet.
    pub facet: Facet,
    /// War mode active.
    pub war_mode: bool,
    /// Notoriety.
    pub notoriety: Notoriety,
    /// Hidden from sight (see [`EcsrWorld::hidden`]).
    pub hidden: bool,
    /// Poisoned (see [`EcsrWorld::poison_of`]).
    pub poisoned: bool,
}

/// An item a mobile wears, for the wire (`0x2E`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WornItem {
    /// Item serial.
    pub serial: Serial,
    /// Where it is worn.
    pub layer: Layer,
    /// Item graphic.
    pub graphic: u16,
    /// Item hue.
    pub hue: u16,
}

/// Most units one stack holds (ModernUO's `Item.MaxAmount` before it was raised past `u16`).
pub const MAX_STACK: u16 = 60_000;

/// Most containers walked up from an item (`ContainedIn` is acyclic; this only bounds a walk).
const MAX_CONTAINER_DEPTH: usize = 128;

/// An item inside a container, for the wire (`0x25`/`0x3C`, RFC-0004 §1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainedItemSnapshot {
    /// Item serial.
    pub serial: Serial,
    /// The container directly holding it.
    pub container: Serial,
    /// Item graphic, its own or its type's.
    pub graphic: u16,
    /// Hue, its own or its type's.
    pub hue: u16,
    /// Units in the stack (1 when the item owns no `Amount`).
    pub amount: u16,
    /// Where it lies in the container's gump (`x`, `y`; `z` is 0), if it was put at a spot.
    pub pos: Option<Point3D>,
}

/// Where the chain of containers holding an item ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemRoot {
    /// The item, or its outermost container, lies on the ground.
    Ground {
        /// The item lying there (the item itself, or its outermost container).
        item: Serial,
        /// Facet of the tile.
        facet: Facet,
        /// Ground coordinates.
        pos: Point3D,
    },
    /// The item, or its outermost container (a backpack), is worn.
    Worn {
        /// The worn item (the item itself, or its outermost container).
        item: Serial,
        /// The mobile wearing it.
        mobile: Serial,
    },
    /// The item, or its outermost container, is on a cursor.
    Held {
        /// The mobile holding it.
        mobile: Serial,
    },
    /// Placed nowhere: neither on the ground, worn nor held.
    Nowhere,
}

/// Any item as a stack, wherever it is (RFC-0025): what decides whether two items are one
/// stack, and what it weighs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStack {
    /// The prefab (item type) it is an instance of, if any.
    pub item_type: Option<String>,
    /// Item graphic, its own or its type's.
    pub graphic: u16,
    /// Hue, its own or its type's.
    pub hue: u16,
    /// Units in the stack (1 when the item owns no `Amount`).
    pub amount: u16,
    /// Weight of one unit in stones, its own or its type's (0 when it has none).
    pub weight: u16,
}

/// An item lying on the ground, for the wire (`0x1A`/`0xF3`, RFC-0021).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroundItemSnapshot {
    /// Item serial.
    pub serial: Serial,
    /// The prefab (item type) it is an instance of, if any.
    pub item_type: Option<String>,
    /// Display name, its own or its type's.
    pub name: String,
    /// Item graphic, its own or its type's.
    pub graphic: u16,
    /// Hue, its own or its type's.
    pub hue: u16,
    /// Units in the stack (1 when the item owns no `Amount`).
    pub amount: u16,
    /// Facet it lies in.
    pub facet: Facet,
    /// Tile it lies on.
    pub pos: Point3D,
}

/// Components only an instance can have, never a prefab: where it is, who plays it, how
/// many units its stack holds, dynamic material state, ground marks, and entity-specific
/// claim/seal records.
const INSTANCE_ONLY: [ComponentKind; 15] = [
    ComponentKind::Position,
    ComponentKind::EquipSlot,
    ComponentKind::LiftOrigin,
    ComponentKind::PlayerCharacter,
    ComponentKind::Amount,
    ComponentKind::MaterialState,
    ComponentKind::TerrainMark,
    ComponentKind::ClaimRecord,
    ComponentKind::AuthoritySeal,
    ComponentKind::Dead,
    ComponentKind::Murders,
    ComponentKind::Hunger,
    ComponentKind::PetOrder,
    ComponentKind::Hidden,
    ComponentKind::Poisoned,
];

/// What an item type may own: the look its items share (RFC-0021).
const ITEM_TYPE_KINDS: [ComponentKind; 4] = [
    ComponentKind::Body,
    ComponentKind::Hue,
    ComponentKind::Name,
    ComponentKind::Weight,
];

/// What a spawnable ground item prefab may own (RFC-0021 look + RFC-0006 material properties).
const ITEM_SPAWNABLE_KINDS: [ComponentKind; 5] = [
    ComponentKind::Body,
    ComponentKind::Hue,
    ComponentKind::MaterialProps,
    ComponentKind::Name,
    ComponentKind::Weight,
];

/// Whether a prefab owning `components` is an item type.
fn is_item_type_definition(components: &[SnapshotComponent]) -> bool {
    components
        .iter()
        .all(|c| ITEM_TYPE_KINDS.contains(&c.kind()))
}

/// Whether a prefab owning `components` can be spawned as a ground item.
fn is_spawnable_item_definition(components: &[SnapshotComponent]) -> bool {
    components
        .iter()
        .all(|c| ITEM_SPAWNABLE_KINDS.contains(&c.kind()))
}

/// Whether `name` can name a prefab: 1 to 64 ASCII letters, digits or underscores, starting
/// with a letter. Prefab names are Flecs entity names and op-log keys, so they stay plain.
#[must_use]
pub fn is_valid_prefab_name(name: &str) -> bool {
    name.len() <= 64
        && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Checks a prefab definition and returns its components sorted by type name.
fn checked_prefab_definition(
    name: &str,
    components: &[SnapshotComponent],
) -> Result<Vec<SnapshotComponent>, EcsrError> {
    if !is_valid_prefab_name(name) {
        return Err(EcsrError::InvalidPrefab(format!("bad name {name:?}")));
    }
    let mut sorted = components.to_vec();
    sorted.sort_by_key(SnapshotComponent::type_name);
    for pair in sorted.windows(2) {
        if pair[0].kind() == pair[1].kind() {
            return Err(EcsrError::InvalidPrefab(format!(
                "{name} sets {} twice",
                pair[0].type_name()
            )));
        }
    }
    if let Some(component) = sorted.iter().find(|c| INSTANCE_ONLY.contains(&c.kind())) {
        return Err(EcsrError::InvalidPrefab(format!(
            "{name} cannot carry {}",
            component.type_name()
        )));
    }
    Ok(sorted)
}

/// Flecs v4 ECSR world encapsulating all entities, relationships, prefabs, and serial lookups.
pub struct EcsrWorld {
    pub(crate) world: World,
    pub(crate) serials: SerialAllocator,
    pub(crate) by_serial: BTreeMap<Serial, Entity>,
    pub(crate) facets: BTreeMap<Facet, Entity>,
    pub(crate) factions: BTreeMap<String, Entity>,
    pub(crate) prefabs: BTreeMap<String, Entity>,
    pub(crate) grid: SpatialGrid,
    /// Facts emitted since the last drain; `None` while recording is off.
    pub(crate) facts: Option<Vec<Fact>>,
}

/// Sizes of an [`EcsrWorld`] at one moment ([`EcsrWorld::census`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorldCensus {
    /// Entities with a UO serial (mobiles and items, online or not).
    pub serials: usize,
    /// Entries in the spatial grid (what range queries can see).
    pub in_grid: usize,
    /// Named prefabs (`Human`, creature and item kinds).
    pub prefabs: usize,
    /// Creatures (mobiles the shard plays), counted without listing them.
    pub creatures: usize,
    /// Flecs archetype tables.
    pub tables: usize,
    /// Distinct `(Relation, target)` pair ids Flecs knows.
    pub pair_ids: usize,
    /// Component ids Flecs knows.
    pub component_ids: usize,
}

impl fmt::Debug for EcsrWorld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EcsrWorld")
            .field("entity_count", &self.by_serial.len())
            .field("facets", &self.facets.len())
            .field("factions", &self.factions.len())
            .field("prefabs", &self.prefabs.len())
            .field("grid", &self.grid.len())
            .field("pending_facts", &self.facts.as_ref().map(Vec::len))
            .finish()
    }
}

impl Default for EcsrWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl EcsrWorld {
    /// Initializes a new Flecs v4 world with ECSR relationship traits, facets, and base prefabs.
    #[must_use]
    pub fn new() -> Self {
        let world = World::new();

        // Register Flecs v4 relationship traits — the backbone of "Not-a-Tree" RPG design.
        world.component::<InFacet>().add(flecs::Exclusive);
        world
            .component::<ContainedIn>()
            .add(flecs::Exclusive)
            .add(flecs::Acyclic);
        world.component::<EquippedBy>().add(flecs::Exclusive);
        world.component::<HeldBy>().add(flecs::Exclusive);
        world.component::<Targeting>().add(flecs::Exclusive);
        world.component::<IssuedBy>().add(flecs::Exclusive);
        world.component::<ControlledBy>().add(flecs::Exclusive);
        world.component::<RiddenBy>().add(flecs::Exclusive);
        world.component::<HostileTo>().add(flecs::Symmetric);
        world.component::<AlliedWith>().add(flecs::Symmetric);
        world.component::<EntangledWith>().add(flecs::Symmetric);

        // Dense social & economic relations (RFC-0018 §6): sparse non-fragmenting storage so
        // thousands of pairs per mobile/collective never fragment archetype tables.
        world.component::<Knows>().add(flecs::DontFragment);
        world.component::<Opinion>().add(flecs::DontFragment);
        world.component::<Owes>().add(flecs::DontFragment);
        world.component::<TradesWith>().add(flecs::DontFragment);
        world
            .component::<CollectiveMember>()
            .add(flecs::DontFragment);

        // Create facet entities so `(InFacet, facet_entity)` is a real Entity-Entity pair.
        let mut facets = BTreeMap::new();
        for facet in [
            Facet::Felucca,
            Facet::Trammel,
            Facet::Ilshenar,
            Facet::Malas,
            Facet::Tokuno,
            Facet::TerMur,
        ] {
            let e = world.entity_named(&format!("Facet::{facet:?}")).id();
            facets.insert(facet, e);
        }

        // Seed archetype prefabs (Flecs `Prefab` + `IsA`, no OOP trees). An instance shares the
        // prefab's `Name`, `Body`, `Hue` and `Weight` (`(OnInstantiate, Inherit)`) until it sets
        // its own, and gets its own copy of the rest, like `Stats`, when it spawns (RFC-0021).
        let mut prefabs = BTreeMap::new();
        let human_prefab = world
            .prefab_named("Prefab::Human")
            .set(Body(0x0190))
            .set(Hue(0x03EA))
            .set(Stats {
                str_val: 60,
                dex_val: 50,
                int_val: 40,
            })
            .set(Vitals::default())
            .id();
        prefabs.insert("Human".to_string(), human_prefab);

        let longsword_prefab = world
            .prefab_named("Prefab::IronLongsword")
            .set(Body(0x0F61))
            .set(Hue(0x0000))
            .set(Weight(7))
            .id();
        prefabs.insert("IronLongsword".to_string(), longsword_prefab);

        for mat in SEEDED_MATERIALS {
            let mat_prefab = world
                .prefab_named(&format!("Prefab::{}", mat.name))
                .set(Name(mat.display_name.to_string()))
                .set(Body(mat.graphic))
                .set(Hue(mat.hue))
                .set(Weight(mat.weight))
                .set(mat.props)
                .id();
            prefabs.insert(mat.name.to_string(), mat_prefab);
        }

        for (key, label, graphic, hue, props) in [
            ("deed", "deed", 0x14EF_u16, 0x0000_u16, PARCHMENT_PROPS),
            (
                "contract",
                "contract",
                0x14F0_u16,
                0x0482_u16,
                PARCHMENT_PROPS,
            ),
            (
                "charter",
                "charter",
                0x0EF3_u16,
                0x0835_u16,
                PARCHMENT_PROPS,
            ),
            (
                "chronicle_book",
                "Chronicle Book",
                0x0FF2_u16,
                0x0482_u16,
                PARCHMENT_PROPS,
            ),
            ("wax_seal", "wax seal", 0x14ED_u16, 0x0021_u16, WAX_PROPS),
        ] {
            let id = world
                .prefab_named(&format!("Prefab::{key}"))
                .set(Name(label.to_string()))
                .set(Body(graphic))
                .set(Hue(hue))
                .set(Weight(1))
                .set(props)
                .id();
            prefabs.insert(key.to_string(), id);
        }

        Self {
            world,
            serials: SerialAllocator::new(),
            by_serial: BTreeMap::new(),
            facets,
            factions: BTreeMap::new(),
            prefabs,
            grid: SpatialGrid::new(),
            facts: None,
        }
    }

    /// Starts (`true`) or stops (`false`) recording [`Fact`]s. Stopping drops unread facts.
    ///
    /// While recording, every mutation of the world emits its facts into a buffer that the
    /// shard loop drains each tick with [`Self::drain_facts`] (RFC-0008). A new or restored
    /// world does not record.
    pub fn set_fact_recording(&mut self, on: bool) {
        if on {
            self.facts.get_or_insert_with(Vec::new);
        } else {
            self.facts = None;
        }
    }

    /// Whether mutations currently emit [`Fact`]s.
    #[must_use]
    pub const fn is_recording_facts(&self) -> bool {
        self.facts.is_some()
    }

    /// Takes every fact emitted since the last drain, oldest first.
    pub fn drain_facts(&mut self) -> Vec<Fact> {
        self.facts.as_mut().map(core::mem::take).unwrap_or_default()
    }

    /// Applies one recorded [`Fact`] with no game rules (recovery and replay).
    ///
    /// Applying, in order, the facts a world emitted after a snapshot to a world restored from
    /// that snapshot reproduces the emitting world's snapshot exactly (RFC-0008 invariant 1).
    /// Applying a fact emits nothing, whether or not recording is on.
    ///
    /// # Errors
    /// [`EcsrError::InvalidFact`] for a spawn of a live or out-of-range serial or an unknown
    /// prefab, or a reserved serial outside the mobile and item ranges, and [`EcsrError::UnknownSerial`] for a fact about an entity this world lacks.
    pub fn apply_fact(&mut self, fact: &Fact) -> Result<(), EcsrError> {
        let recording = self.facts.take();
        let result = self.apply_fact_unrecorded(fact);
        self.facts = recording;
        result
    }

    fn apply_fact_unrecorded(&mut self, fact: &Fact) -> Result<(), EcsrError> {
        match fact {
            Fact::Spawn {
                serial,
                mobile,
                prefab,
            } => {
                let serial = *serial;
                let in_range = if *mobile {
                    serial.is_mobile()
                } else {
                    serial.is_item()
                };
                if !in_range || self.by_serial.contains_key(&serial) {
                    return Err(EcsrError::InvalidFact(format!(
                        "spawn of {serial} (live or out of its range)"
                    )));
                }
                if let Some(name) = prefab
                    && !self.prefabs.contains_key(name)
                {
                    return Err(EcsrError::InvalidFact(format!(
                        "spawn of {serial} from unknown prefab {name}"
                    )));
                }
                let id = self.spawn_entity(serial, *mobile, prefab.as_deref());
                self.serials.observe(serial);
                self.sync_grid(serial, id);
            }
            Fact::SpawnSocial { serial, prefab } => {
                let serial = *serial;
                if !serial.is_social() || self.by_serial.contains_key(&serial) {
                    return Err(EcsrError::InvalidFact(format!(
                        "social spawn of {serial} (live or out of its range)"
                    )));
                }
                if let Some(name) = prefab
                    && !self.prefabs.contains_key(name)
                {
                    return Err(EcsrError::InvalidFact(format!(
                        "social spawn of {serial} from unknown prefab {name}"
                    )));
                }
                let id = self.spawn_social_entity(serial, prefab.as_deref());
                self.serials.observe(serial);
                self.sync_grid(serial, id);
            }
            Fact::Despawn { serial } => self.despawn_entity(*serial)?,
            Fact::SetComponent { serial, component } => {
                let id = self.lookup_id(*serial)?;
                self.set_component(*serial, id, component.clone());
                self.sync_grid(*serial, id);
            }
            Fact::RemoveComponent { serial, kind } => {
                let id = self.lookup_id(*serial)?;
                self.remove_component(*serial, id, *kind);
                self.sync_grid(*serial, id);
            }
            Fact::AddRelation(relation) => {
                validate_relation_data(relation.kind, relation.data)
                    .map_err(EcsrError::InvalidFact)?;
                let id = self.lookup_id(relation.subject)?;
                let target = self.resolve_target(&relation.target)?;
                self.relate_with_data(relation.subject, id, relation.kind, target, relation.data);
                self.sync_grid(relation.subject, id);
            }
            Fact::RemoveRelation(relation) => {
                let id = self.lookup_id(relation.subject)?;
                let target = self.resolve_target(&relation.target)?;
                remove_relation(self.world.entity_from_id(id), relation.kind, target);
                self.sync_grid(relation.subject, id);
            }
            Fact::DefineFaction { name } => {
                self.ensure_faction(name);
            }
            Fact::DefinePrefab { name, components } => {
                let components = checked_prefab_definition(name, components)
                    .map_err(|err| EcsrError::InvalidFact(err.to_string()))?;
                self.define_prefab_unrecorded(name, &components);
            }
            Fact::ReserveSerial { serial } => {
                if !serial.is_world_entity() {
                    return Err(EcsrError::InvalidFact(format!(
                        "reserve of {serial} (outside the mobile, item, and social ranges)"
                    )));
                }
                self.serials.observe(*serial);
            }
        }
        Ok(())
    }

    /// How big the world is right now, for measurements (RFC-0022). Reads counters only: no
    /// query runs and nothing changes.
    #[must_use]
    pub fn census(&self) -> WorldCensus {
        let info = self.world.info();
        WorldCensus {
            serials: self.by_serial.len(),
            in_grid: self.grid.len(),
            prefabs: self.prefabs.len(),
            creatures: usize::try_from(
                self.world
                    .query::<(&SerialComponent, &Creature)>()
                    .build()
                    .count(),
            )
            .unwrap_or(0),
            tables: usize::try_from(info.table_count).unwrap_or(0),
            pair_ids: usize::try_from(info.pair_id_count).unwrap_or(0),
            component_ids: usize::try_from(info.component_id_count).unwrap_or(0),
        }
    }

    /// Advances the Flecs world by one deterministic simulation tick (`dt_secs`).
    pub fn progress(&self, dt_secs: f32) -> bool {
        self.world.progress_time(dt_secs)
    }

    /// Ensures a named Faction/Guild entity exists and returns its Flecs entity ID.
    pub fn ensure_faction(&mut self, name: &str) -> Entity {
        if let Some(&id) = self.factions.get(name) {
            return id;
        }
        let id = self.world.entity_named(&format!("Faction::{name}")).id();
        self.factions.insert(name.to_string(), id);
        self.record(Fact::DefineFaction {
            name: name.to_string(),
        });
        id
    }

    /// Spawns a Mobile inheriting from an optional `IsA` prefab (e.g., `"Human"`).
    pub fn spawn_mobile(
        &mut self,
        name: impl Into<String>,
        prefab_name: Option<&str>,
        facet: Facet,
        pos: Point3D,
        body_override: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let facet_entity = *self
            .facets
            .get(&facet)
            .ok_or(EcsrError::UnknownSerial(Serial::ZERO))?;
        let serial = self.serials.alloc_mobile()?;
        let id = self.spawn_entity(serial, true, prefab_name);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        self.set_component(serial, id, SnapshotComponent::Facing(Facing::default()));
        self.set_component(serial, id, SnapshotComponent::WarMode(WarMode::default()));
        self.relate(serial, id, RelationKind::InFacet, facet_entity);
        if let Some(body) = body_override {
            self.set_component(serial, id, SnapshotComponent::Body(Body(body)));
        }
        self.sync_grid(serial, id);
        Ok(serial)
    }

    /// Spawns an Item inheriting from an optional `IsA` prefab (e.g., `"IronLongsword"`).
    pub fn spawn_item(
        &mut self,
        name: impl Into<String>,
        prefab_name: Option<&str>,
        graphic_override: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, prefab_name);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        if let Some(gfx) = graphic_override {
            self.set_component(serial, id, SnapshotComponent::Body(Body(gfx)));
        }
        self.init_material_state_if_applicable(serial, id);
        Ok(serial)
    }

    /// Creates the prefab `name`, or redefines it, with exactly `components` (an item type,
    /// RFC-0021). Components the prefab had and the list leaves out are removed. Instances see
    /// the change for what they share (`Name`, `Body`, `Hue`, `Weight`) and keep their own copy
    /// of the rest. Redefining a prefab as it already is changes nothing and records nothing.
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] for a name [`is_valid_prefab_name`] refuses, a component
    /// listed twice, or a component only an instance can have (`Position`, `EquipSlot`,
    /// `LiftOrigin`, `PlayerCharacter`, `Amount`).
    pub fn define_prefab(
        &mut self,
        name: &str,
        components: &[SnapshotComponent],
    ) -> Result<(), EcsrError> {
        let components = checked_prefab_definition(name, components)?;
        if self.prefab_definition(name).as_ref() == Some(&components) {
            return Ok(());
        }
        self.define_prefab_unrecorded(name, &components);
        self.record(Fact::DefinePrefab {
            name: name.to_string(),
            components,
        });
        Ok(())
    }

    /// Defines item type `name` with `components` ([`Self::define_prefab`]), which may only
    /// be an item's look: `Name`, `Body`, `Hue`, `Weight`. A prefab that already owns more,
    /// like the `Human` the players spawn from, is never turned into an item type.
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] as for [`Self::define_prefab`] or for a component that is
    /// not part of an item's look, and [`EcsrError::NotAnItemType`] for a prefab that is not
    /// one; all before anything changes.
    pub fn define_item_type(
        &mut self,
        name: &str,
        components: &[SnapshotComponent],
    ) -> Result<(), EcsrError> {
        if let Some(component) = components
            .iter()
            .find(|c| !ITEM_TYPE_KINDS.contains(&c.kind()))
        {
            return Err(EcsrError::InvalidPrefab(format!(
                "item type {name} cannot carry {}",
                component.type_name()
            )));
        }
        if self.prefabs.contains_key(name) && !self.is_item_type(name) {
            return Err(EcsrError::NotAnItemType(name.to_string()));
        }
        self.define_prefab(name, components)
    }

    /// Whether prefab `name` exists and is an item type: it owns nothing but an item's look.
    #[must_use]
    pub fn is_item_type(&self, name: &str) -> bool {
        self.prefab_definition(name)
            .is_some_and(|components| is_item_type_definition(&components))
    }

    /// Whether prefab `name` exists and can be spawned as a ground item or document
    /// (look components plus optional inherited [`MaterialProps`]).
    #[must_use]
    pub fn is_spawnable_item(&self, name: &str) -> bool {
        self.prefab_definition(name)
            .is_some_and(|components| is_spawnable_item_definition(&components))
    }

    /// The components prefab `name` owns, sorted by type name, or `None` if there is no such
    /// prefab.
    #[must_use]
    pub fn prefab_definition(&self, name: &str) -> Option<Vec<SnapshotComponent>> {
        self.prefabs
            .get(name)
            .map(|&id| owned_components(self.world.entity_from_id(id)))
    }

    /// Spawns an instance of item type `prefab` lying on the ground at `pos` (RFC-0021). The
    /// item owns only what differs from its type: its place, an `Amount` above 1, and a `hue`
    /// other than the type's.
    ///
    /// # Errors
    /// [`EcsrError::UnknownPrefab`], [`EcsrError::NotAnItemType`], [`EcsrError::ZeroAmount`]
    /// or [`EcsrError::OutOfFacet`], all before anything changes.
    pub fn spawn_ground_item(
        &mut self,
        prefab: &str,
        facet: Facet,
        pos: Point3D,
        amount: u16,
        hue: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let &prefab_id = self
            .prefabs
            .get(prefab)
            .ok_or_else(|| EcsrError::UnknownPrefab(prefab.to_string()))?;
        if !self.is_spawnable_item(prefab) {
            return Err(EcsrError::NotAnItemType(prefab.to_string()));
        }
        if amount == 0 {
            return Err(EcsrError::ZeroAmount);
        }
        let facet_id = self.facet_entity(facet, pos)?;
        let type_hue = self
            .world
            .entity_from_id(prefab_id)
            .try_get::<&Hue>(|h| h.0)
            .unwrap_or(0);
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(prefab));
        if amount != 1 {
            self.set_component(serial, id, SnapshotComponent::Amount(Amount(amount)));
        }
        if let Some(hue) = hue.filter(|&hue| hue != type_hue) {
            self.set_component(serial, id, SnapshotComponent::Hue(Hue(hue)));
        }
        self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        self.relate(serial, id, RelationKind::InFacet, facet_id);
        self.init_material_state_if_applicable(serial, id);
        self.sync_grid(serial, id);
        Ok(serial)
    }

    /// Spawns an instance of item type `prefab` inside `container`, at `pos` in its gump
    /// (loot, RFC-0023 §8). Like [`Self::spawn_ground_item`], the item owns only what differs
    /// from its type: its spot, an `Amount` above 1, and a `hue` other than the type's.
    ///
    /// # Errors
    /// [`EcsrError::UnknownPrefab`], [`EcsrError::NotAnItemType`], [`EcsrError::ZeroAmount`],
    /// or [`EcsrError::NotAnItem`] when `container` is not an item, all before anything
    /// changes.
    pub fn spawn_item_in(
        &mut self,
        prefab: &str,
        container: Serial,
        pos: Point3D,
        amount: u16,
        hue: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let &prefab_id = self
            .prefabs
            .get(prefab)
            .ok_or_else(|| EcsrError::UnknownPrefab(prefab.to_string()))?;
        if !self.is_spawnable_item(prefab) {
            return Err(EcsrError::NotAnItemType(prefab.to_string()));
        }
        if amount == 0 {
            return Err(EcsrError::ZeroAmount);
        }
        let container_id = self.require_item(container)?;
        let type_hue = self
            .world
            .entity_from_id(prefab_id)
            .try_get::<&Hue>(|h| h.0)
            .unwrap_or(0);
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(prefab));
        if amount != 1 {
            self.set_component(serial, id, SnapshotComponent::Amount(Amount(amount)));
        }
        if let Some(hue) = hue.filter(|&hue| hue != type_hue) {
            self.set_component(serial, id, SnapshotComponent::Hue(Hue(hue)));
        }
        self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        self.relate(serial, id, RelationKind::ContainedIn, container_id);
        self.init_material_state_if_applicable(serial, id);
        self.sync_grid(serial, id);
        Ok(serial)
    }

    /// `item` as a stack: its type, look, units and weight, wherever it is.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial.
    pub fn item_stack(&self, item: Serial) -> Result<ItemStack, EcsrError> {
        let view = self.world.entity_from_id(self.require_item(item)?);
        Ok(ItemStack {
            item_type: self.prefab_name_of(view),
            graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
            hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            amount: view.try_get::<&Amount>(|a| a.0).unwrap_or(1),
            weight: view.try_get::<&Weight>(|w| w.0).unwrap_or(0),
        })
    }

    /// What a client needs to draw `item` lying on the ground.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial, and [`EcsrError::NotOnGround`]
    /// for an item in a container, worn, held or not placed.
    pub fn ground_item(&self, item: Serial) -> Result<GroundItemSnapshot, EcsrError> {
        let id = self.require_item(item)?;
        if !self.grid.contains(item) {
            return Err(EcsrError::NotOnGround(item));
        }
        let view = self.world.entity_from_id(id);
        let pos = view
            .try_get::<&Position>(|p| p.0)
            .ok_or(EcsrError::NotOnGround(item))?;
        let facet = self
            .facet_of_entity(id)
            .ok_or(EcsrError::NotOnGround(item))?;
        Ok(GroundItemSnapshot {
            serial: item,
            item_type: self.prefab_name_of(view),
            name: view.try_get::<&Name>(|n| n.0.clone()).unwrap_or_default(),
            graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
            hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            amount: view.try_get::<&Amount>(|a| a.0).unwrap_or(1),
            facet,
            pos,
        })
    }

    /// Despawns an entity and removes its `Serial` from the bi-directional index.
    ///
    /// A mobile holding an item first has the drag rolled back, so nothing is lost.
    pub fn despawn(&mut self, serial: Serial) -> Result<(), EcsrError> {
        self.lookup_id(serial)?;
        if self.held_item(serial).is_some() {
            self.rollback_held_item(serial)?;
        }
        self.despawn_entity(serial)?;
        self.record(Fact::Despawn { serial });
        Ok(())
    }

    /// Places `item` inside `container` using the `(ContainedIn, container)` relationship,
    /// rejecting cycles (`A in A` or `A in B in A`).
    pub fn put_in_container(&mut self, item: Serial, container: Serial) -> Result<(), EcsrError> {
        self.put_in_container_at(item, container, None)
    }

    /// Places `item` inside `container` like [`Self::put_in_container`], at `pos` in the
    /// container's gump when given. A contained item keeps that spot as its `Position`, which
    /// means gump pixels there (it has no `InFacet`, so the grid never reads it as a tile).
    pub fn put_in_container_at(
        &mut self,
        item: Serial,
        container: Serial,
        pos: Option<Point3D>,
    ) -> Result<(), EcsrError> {
        let item_id = self.lookup_id(item)?;
        let container_id = self.lookup_id(container)?;

        if item_id == container_id || self.is_ancestor_container(item_id, container_id) {
            return Err(EcsrError::ContainmentCycle { item, container });
        }

        self.detach(item, item_id);
        self.relate(item, item_id, RelationKind::ContainedIn, container_id);
        if let Some(pos) = pos {
            self.set_component(item, item_id, SnapshotComponent::Position(Position(pos)));
        }
        self.sync_grid(item, item_id);
        Ok(())
    }

    /// Equips `item` onto `mobile` at `layer` using `(EquippedBy, mobile)` + `EquipSlot(layer)`.
    pub fn equip_item(
        &mut self,
        item: Serial,
        mobile: Serial,
        layer: Layer,
    ) -> Result<(), EcsrError> {
        let item_id = self.lookup_id(item)?;
        let mobile_id = self.lookup_id(mobile)?;

        self.detach(item, item_id);
        self.relate(item, item_id, RelationKind::EquippedBy, mobile_id);
        self.set_component(
            item,
            item_id,
            SnapshotComponent::EquipSlot(EquipSlot(layer)),
        );
        self.sync_grid(item, item_id);
        Ok(())
    }

    /// Adds a **symmetric** `(HostileTo, b)` combat edge between `a` and `b`.
    pub fn set_hostile(&mut self, a: Serial, b: Serial) -> Result<(), EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        self.relate(a, a_id, RelationKind::HostileTo, b_id);
        Ok(())
    }

    /// Returns `true` if `a` and `b` share a symmetric `HostileTo` relationship.
    pub fn are_hostile(&self, a: Serial, b: Serial) -> Result<bool, EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        Ok(self.world.entity_from_id(a_id).has((HostileTo::id(), b_id)))
    }

    /// Spawns a [`MirrorSpirit`] mobile at congruent coordinates `at` in `mirror_facet`.
    ///
    /// # Errors
    /// [`EcsrError::OutOfFacet`] if `at` is outside `mirror_facet`, or
    /// [`EcsrError::SerialSpaceExhausted`] if no mobile serial remains.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_mirror_spirit(
        &mut self,
        name: impl Into<String>,
        body: u16,
        material_facet: Facet,
        mirror_facet: Facet,
        at: Point3D,
        phase_hue: u16,
        anchor_strength: u16,
    ) -> Result<Serial, EcsrError> {
        let facet_id = self.facet_entity(mirror_facet, at)?;
        let serial = self.serials.alloc_mobile()?;
        let id = self.spawn_entity(serial, true, None);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(serial, id, SnapshotComponent::Position(Position(at)));
        self.set_component(serial, id, SnapshotComponent::Facing(Facing::default()));
        self.set_component(serial, id, SnapshotComponent::WarMode(WarMode::default()));
        self.set_component(serial, id, SnapshotComponent::Body(Body(body)));
        self.set_component(serial, id, SnapshotComponent::Hue(Hue(phase_hue)));
        self.set_component(
            serial,
            id,
            SnapshotComponent::MirrorSpirit(MirrorSpirit {
                resonance: 0,
                phase: MirrorPhase::Latent,
                material_facet,
                mirror_facet,
                phase_hue,
                anchor_strength: anchor_strength.min(MirrorSpirit::MAX_SCALE),
            }),
        );
        self.relate(serial, id, RelationKind::InFacet, facet_id);
        self.sync_grid(serial, id);
        Ok(serial)
    }

    /// Attaches or updates a [`MirrorSpirit`] component on any existing mobile or item entity.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is not in the world.
    pub fn set_mirror_spirit(
        &mut self,
        serial: Serial,
        spirit: MirrorSpirit,
    ) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        self.set_component(serial, id, SnapshotComponent::MirrorSpirit(spirit));
        Ok(())
    }

    /// Reads the [`MirrorSpirit`] component of `serial`, if any.
    #[must_use]
    pub fn mirror_spirit(&self, serial: Serial) -> Option<MirrorSpirit> {
        let id = self.by_serial.get(&serial).copied()?;
        self.world
            .entity_from_id(id)
            .try_get::<&MirrorSpirit>(|s| *s)
    }

    /// Every [`MirrorSpirit`] entity in the world, sorted by ascending [`Serial`].
    #[must_use]
    pub fn mirror_spirits(&self) -> Vec<(Serial, MirrorSpirit)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &MirrorSpirit)>()
            .build()
            .each(|(serial, spirit)| out.push((serial.0, *spirit)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Adds a symmetric `EntangledWith` relationship between `a` and `b`.
    ///
    /// # Errors
    /// [`EcsrError::SelfEntanglement`] when `a == b`, or [`EcsrError::UnknownSerial`] if either
    /// entity is missing.
    pub fn entangle_entities(&mut self, a: Serial, b: Serial) -> Result<(), EcsrError> {
        if a == b {
            return Err(EcsrError::SelfEntanglement(a));
        }
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        if !self
            .world
            .entity_from_id(a_id)
            .has((EntangledWith::id(), b_id))
        {
            self.relate(a, a_id, RelationKind::EntangledWith, b_id);
        }
        Ok(())
    }

    /// Removes the symmetric `EntangledWith` relationship between `a` and `b`, if present.
    ///
    /// # Errors
    /// [`EcsrError::SelfEntanglement`] when `a == b`, or [`EcsrError::UnknownSerial`] if either
    /// entity is missing.
    pub fn sever_entanglement(&mut self, a: Serial, b: Serial) -> Result<(), EcsrError> {
        if a == b {
            return Err(EcsrError::SelfEntanglement(a));
        }
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        self.unrelate_pair(a, a_id, RelationKind::EntangledWith, b_id);
        Ok(())
    }

    /// Returns `true` if `a` and `b` share a symmetric `EntangledWith` relationship.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if either entity is missing.
    pub fn are_entangled(&self, a: Serial, b: Serial) -> Result<bool, EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        Ok(self
            .world
            .entity_from_id(a_id)
            .has((EntangledWith::id(), b_id)))
    }

    /// Returns all serials entangled with `serial`, sorted ascending.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is missing.
    pub fn entangled_entities(&self, serial: Serial) -> Result<Vec<Serial>, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);
        let mut out = Vec::new();
        let mut index = 0;
        while let Some(target) = view.target(EntangledWith::id(), index) {
            index += 1;
            if let Some(target_serial) = self.serial_of(target.id()) {
                out.push(target_serial);
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// Propagates a deterministic perturbation from `anchor` across `EntangledWith` pairs
    /// (weighted by each spirit's `anchor_strength`, attenuating by half per hop).
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `anchor` is missing.
    pub fn propagate_mirror_perturbation(
        &mut self,
        anchor: Serial,
        intensity: u16,
    ) -> Result<MirrorCascadeSummary, EcsrError> {
        let _ = self.lookup_id(anchor)?;
        let mut summary = MirrorCascadeSummary {
            anchor,
            intensity,
            ..MirrorCascadeSummary::default()
        };
        if intensity == 0 {
            return Ok(summary);
        }

        let mut visited = BTreeSet::new();
        visited.insert(anchor);
        let mut queue = VecDeque::new();
        queue.push_back((anchor, u32::from(intensity)));

        while let Some((curr, curr_impulse)) = queue.pop_front() {
            if curr_impulse == 0 {
                continue;
            }
            for neighbor in self.entangled_entities(curr)? {
                if !visited.insert(neighbor) {
                    continue;
                }
                let neighbor_id = self.lookup_id(neighbor)?;
                if let Some(mut spirit) = self.mirror_spirit(neighbor) {
                    let strength = u32::from(spirit.anchor_strength.min(MirrorSpirit::MAX_SCALE));
                    let delta_u32 = (curr_impulse * strength) / u32::from(MirrorSpirit::MAX_SCALE);
                    if delta_u32 == 0 {
                        continue;
                    }
                    summary.affected_spirits.push(neighbor);
                    summary.inverted_echo_intensity =
                        summary.inverted_echo_intensity.saturating_add(delta_u32);

                    let delta_u16 = u16::try_from(delta_u32).unwrap_or(MirrorSpirit::MAX_SCALE);
                    let old_res = spirit.resonance;
                    let old_phase = spirit.phase;
                    let old_hue = spirit.phase_hue;
                    let new_res = old_res
                        .saturating_add(delta_u16)
                        .min(MirrorSpirit::MAX_SCALE);
                    let new_phase = MirrorPhase::from_resonance(new_res);
                    let new_hue = if new_phase != old_phase {
                        new_phase.spectral_hue()
                    } else {
                        old_hue
                    };

                    if new_res != old_res || new_phase != old_phase || new_hue != old_hue {
                        spirit.resonance = new_res;
                        spirit.phase = new_phase;
                        spirit.phase_hue = new_hue;
                        self.set_component(
                            neighbor,
                            neighbor_id,
                            SnapshotComponent::MirrorSpirit(spirit),
                        );
                        let current_hue = self
                            .world
                            .entity_from_id(neighbor_id)
                            .try_get::<&Hue>(|h| h.0);
                        if current_hue != Some(new_hue) {
                            self.set_component(
                                neighbor,
                                neighbor_id,
                                SnapshotComponent::Hue(Hue(new_hue)),
                            );
                        }
                    }
                    if new_phase != old_phase {
                        summary.phase_transitions.push(MirrorPhaseTransition {
                            spirit: neighbor,
                            from: old_phase,
                            to: new_phase,
                            resonance: new_res,
                            phase_hue: new_hue,
                        });
                    }
                    if new_phase == MirrorPhase::Ruptured {
                        summary.ruptured_spirits.push(neighbor);
                    }

                    let next_impulse = delta_u32 / 2;
                    if next_impulse > 0 {
                        queue.push_back((neighbor, next_impulse));
                    }
                } else {
                    let next_impulse = curr_impulse / 2;
                    if next_impulse > 0 {
                        queue.push_back((neighbor, next_impulse));
                    }
                }
            }
        }
        Ok(summary)
    }

    /// Deterministically decays resonance toward `0` for non-ruptured [`MirrorSpirit`]s, while
    /// sustaining resonance on [`MirrorPhase::Ruptured`] spirits.
    pub fn step_mirror_resonance(&mut self, decay_per_step: u16) -> Vec<MirrorPhaseTransition> {
        let mut transitions = Vec::new();
        if decay_per_step == 0 {
            return transitions;
        }
        for (serial, mut spirit) in self.mirror_spirits() {
            if spirit.phase == MirrorPhase::Ruptured || spirit.resonance == 0 {
                continue;
            }
            let Ok(id) = self.lookup_id(serial) else {
                continue;
            };
            let old_phase = spirit.phase;
            let old_hue = spirit.phase_hue;
            let new_res = spirit.resonance.saturating_sub(decay_per_step);
            let new_phase = MirrorPhase::from_resonance(new_res);
            let new_hue = if new_phase != old_phase {
                new_phase.spectral_hue()
            } else {
                old_hue
            };
            spirit.resonance = new_res;
            spirit.phase = new_phase;
            spirit.phase_hue = new_hue;
            self.set_component(serial, id, SnapshotComponent::MirrorSpirit(spirit));
            let current_hue = self.world.entity_from_id(id).try_get::<&Hue>(|h| h.0);
            if current_hue != Some(new_hue) {
                self.set_component(serial, id, SnapshotComponent::Hue(Hue(new_hue)));
            }
            if new_phase != old_phase {
                transitions.push(MirrorPhaseTransition {
                    spirit: serial,
                    from: old_phase,
                    to: new_phase,
                    resonance: new_res,
                    phase_hue: new_hue,
                });
            }
        }
        transitions
    }

    /// Produces a diegetic UO RP description of the mirror echo around `entity_serial` (either
    /// a [`MirrorSpirit`] itself or a material entity entangled with one or more spirits).
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `entity_serial` is missing.
    pub fn inspect_mirror_echo(&self, entity_serial: Serial) -> Result<String, EcsrError> {
        let id = self.lookup_id(entity_serial)?;
        let name = self
            .world
            .entity_from_id(id)
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| format!("entity {entity_serial}"));

        if let Some(spirit) = self.mirror_spirit(entity_serial) {
            return Ok(format_spirit_echo(&name, spirit, true));
        }

        let mut entangled_spirits = Vec::new();
        for neighbor in self.entangled_entities(entity_serial)? {
            if let Some(spirit) = self.mirror_spirit(neighbor) {
                entangled_spirits.push((neighbor, spirit));
            }
        }
        let strongest = entangled_spirits
            .iter()
            .max_by_key(|(s, spirit)| (spirit.resonance, std::cmp::Reverse(*s)));
        match strongest {
            Some((_, spirit)) => Ok(format_spirit_echo(&name, *spirit, false)),
            None => Ok(format!(
                "The air around {name} is still — no mirror entanglement stirs across the veil."
            )),
        }
    }

    /// Adds a non-exclusive `(MemberOf, faction)` relationship to `entity`.
    pub fn join_faction(&mut self, entity: Serial, faction_name: &str) -> Result<(), EcsrError> {
        let entity_id = self.lookup_id(entity)?;
        let faction_id = self.ensure_faction(faction_name);
        self.relate(entity, entity_id, RelationKind::MemberOf, faction_id);
        Ok(())
    }

    /// Returns `true` if `entity` is a `MemberOf` the named faction.
    pub fn is_member_of(&self, entity: Serial, faction_name: &str) -> Result<bool, EcsrError> {
        let entity_id = self.lookup_id(entity)?;
        let Some(&faction_id) = self.factions.get(faction_name) else {
            return Ok(false);
        };
        Ok(self
            .world
            .entity_from_id(entity_id)
            .has((MemberOf::id(), faction_id)))
    }

    // ---- Dense Social & Economic Relations (`DontFragment`, RFC-0018 §6) ----

    /// Returns the live Flecs archetype table count (used to verify `DontFragment` prevents
    /// table explosion in RFC-0018 §6 experiments).
    #[must_use]
    pub fn flecs_table_count(&self) -> i32 {
        self.world.info().table_count
    }

    /// Spawns a first-class flat-ontology collective entity (guild, village, cult, market, polity)
    /// in the social serial range (`0x8000_0000..=0xFFFF_FFFE`).
    pub fn spawn_collective(
        &mut self,
        name: impl Into<String>,
        kind: impl Into<String>,
    ) -> Result<Serial, EcsrError> {
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(
            serial,
            id,
            SnapshotComponent::Collective(Collective::new(kind)),
        );
        Ok(serial)
    }

    /// Spawns a first-class crisis entity (invasion, miasma, plague, succession war) in the
    /// social serial range (`0x8000_0000..=0xFFFF_FFFE`).
    pub fn spawn_crisis(
        &mut self,
        name: impl Into<String>,
        facet: Option<Facet>,
        center: Point3D,
        radius: u16,
        intensity: u16,
        stage: CrisisStage,
    ) -> Result<Serial, EcsrError> {
        let facet_entity = match facet {
            Some(f) => Some(self.facet_entity(f, center)?),
            None => None,
        };
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(
            serial,
            id,
            SnapshotComponent::Crisis(Crisis {
                stage,
                intensity,
                center,
                radius,
            }),
        );
        if let Some(facet_id) = facet_entity {
            self.relate(serial, id, RelationKind::InFacet, facet_id);
        }
        Ok(serial)
    }

    /// Updates a [`Crisis`] entity's stage and optional intensity.
    pub fn set_crisis_stage(
        &mut self,
        crisis: Serial,
        stage: CrisisStage,
        intensity: Option<u16>,
    ) -> Result<(), EcsrError> {
        let id = self.lookup_id(crisis)?;
        let current = self
            .world
            .entity_from_id(id)
            .try_get::<&Crisis>(|c| *c)
            .ok_or(EcsrError::NotACrisis(crisis))?;
        let next = Crisis {
            stage,
            intensity: intensity.unwrap_or(current.intensity),
            ..current
        };
        self.set_component(crisis, id, SnapshotComponent::Crisis(next));
        Ok(())
    }

    /// Reads the [`Crisis`] component of `serial`, if it has one.
    pub fn crisis(&self, serial: Serial) -> Result<Option<Crisis>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self.world.entity_from_id(id).try_get::<&Crisis>(|c| *c))
    }

    /// Reads the [`Collective`] component of `serial`, if it has one.
    pub fn collective(&self, serial: Serial) -> Result<Option<Collective>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&Collective>(|c| c.clone()))
    }

    /// Every collective entity and its cached aggregates, sorted by serial.
    #[must_use]
    pub fn collectives(&self) -> Vec<(Serial, Collective)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &Collective)>()
            .build()
            .each(|(serial, collective)| out.push((serial.0, collective.clone())));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Every crisis entity, sorted by serial.
    #[must_use]
    pub fn crises(&self) -> Vec<(Serial, Crisis)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &Crisis)>()
            .build()
            .each(|(serial, crisis)| out.push((serial.0, *crisis)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Adds a non-fragmenting `(Knows, target)` acquaintance edge.
    pub fn set_knows(&mut self, subject: Serial, target: Serial) -> Result<(), EcsrError> {
        self.set_social_relation(subject, target, SocialRelation::Knows)
    }

    /// Returns `true` if `subject` has `(Knows, target)`.
    pub fn knows(&self, subject: Serial, target: Serial) -> Result<bool, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        Ok(self.world.entity_from_id(s_id).has((Knows::id(), t_id)))
    }

    /// Queries all entities `E` with `(Knows, target)` ("who knows X?"), sorted by serial.
    pub fn who_knows(&self, target: Serial) -> Result<Vec<Serial>, EcsrError> {
        let target_id = self.lookup_id(target)?;
        let mut results = Vec::new();
        self.world
            .query::<&SerialComponent>()
            .with((Knows::id(), target_id))
            .build()
            .each(|s| results.push(s.0));
        results.sort_unstable();
        Ok(results)
    }

    /// Queries all targets `T` where `subject` has `(Knows, T)` ("whom does X know?"), sorted
    /// by serial.
    pub fn known_by(&self, subject: Serial) -> Result<Vec<Serial>, EcsrError> {
        let subject_id = self.lookup_id(subject)?;
        let view = self.world.entity_from_id(subject_id);
        let mut results = Vec::new();
        let mut index = 0;
        while let Some(target) = view.target(Knows::id(), index) {
            index += 1;
            if let Some(serial) = self.serial_of(target.id()) {
                results.push(serial);
            }
        }
        results.sort_unstable();
        Ok(results)
    }

    /// Sets a non-fragmenting `(Opinion, target)` edge clamped to `-1000..=1000`.
    pub fn set_opinion(
        &mut self,
        subject: Serial,
        target: Serial,
        score: i16,
    ) -> Result<(), EcsrError> {
        self.set_social_relation(subject, target, SocialRelation::Opinion(score))
    }

    /// Reads the signed opinion score `subject` holds of `target`, if any.
    pub fn opinion_of(&self, subject: Serial, target: Serial) -> Result<Option<i16>, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        if !self.world.entity_from_id(s_id).has((Opinion::id(), t_id)) {
            return Ok(None);
        }
        Ok(self
            .read_pair_data::<Opinion>(s_id, t_id)
            .map(Opinion::score))
    }

    /// Sets a non-fragmenting `(Owes, creditor)` debt amount.
    pub fn set_owes(
        &mut self,
        debtor: Serial,
        creditor: Serial,
        amount: u32,
    ) -> Result<(), EcsrError> {
        self.set_social_relation(debtor, creditor, SocialRelation::Owes(amount))
    }

    /// Reads how much `debtor` owes `creditor`, if any `(Owes, creditor)` pair exists.
    pub fn owes(&self, debtor: Serial, creditor: Serial) -> Result<Option<u32>, EcsrError> {
        let d_id = self.lookup_id(debtor)?;
        let c_id = self.lookup_id(creditor)?;
        if !self.world.entity_from_id(d_id).has((Owes::id(), c_id)) {
            return Ok(None);
        }
        Ok(self.read_pair_data::<Owes>(d_id, c_id).map(Owes::amount))
    }

    /// Adds a non-fragmenting `(TradesWith, partner)` commercial tie.
    pub fn set_trades_with(&mut self, subject: Serial, partner: Serial) -> Result<(), EcsrError> {
        self.set_social_relation(subject, partner, SocialRelation::TradesWith)
    }

    /// Returns `true` if `subject` has `(TradesWith, partner)`.
    pub fn trades_with(&self, subject: Serial, partner: Serial) -> Result<bool, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let p_id = self.lookup_id(partner)?;
        Ok(self
            .world
            .entity_from_id(s_id)
            .has((TradesWith::id(), p_id)))
    }

    /// Links `member` (mobile, item, or nested collective) to `collective` with `role` via
    /// non-fragmenting `(CollectiveMember, collective)`.
    pub fn join_collective(
        &mut self,
        member: Serial,
        collective: Serial,
        role: CollectiveRole,
    ) -> Result<(), EcsrError> {
        self.set_social_relation(member, collective, SocialRelation::CollectiveMember(role))
    }

    /// Reads `member`'s [`CollectiveRole`] in `collective`, if any.
    pub fn collective_role(
        &self,
        member: Serial,
        collective: Serial,
    ) -> Result<Option<CollectiveRole>, EcsrError> {
        let m_id = self.lookup_id(member)?;
        let c_id = self.lookup_id(collective)?;
        if !self
            .world
            .entity_from_id(m_id)
            .has((CollectiveMember::id(), c_id))
        {
            return Ok(None);
        }
        Ok(self
            .read_pair_data::<CollectiveMember>(m_id, c_id)
            .map(|cm| cm.0))
    }

    /// Queries all direct `(member_serial, role)` pairs linked to `collective` via
    /// `CollectiveMember`, sorted by serial.
    pub fn collective_members(
        &self,
        collective: Serial,
    ) -> Result<Vec<(Serial, CollectiveRole)>, EcsrError> {
        let c_id = self.lookup_id(collective)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<&SerialComponent>()
            .with((CollectiveMember::id(), c_id))
            .build();
        q.run(|mut it| {
            while it.next() {
                let serials = it.field::<SerialComponent>(0);
                for row in it.iter() {
                    let role = it.field_at::<CollectiveMember>(1, row);
                    results.push((serials[row].0, role.0));
                }
            }
        });
        results.sort_by_key(|(s, _)| *s);
        Ok(results)
    }

    /// Sets or updates any social/economic relationship between `subject` and `target`.
    pub fn set_social_relation(
        &mut self,
        subject: Serial,
        target: Serial,
        relation: SocialRelation,
    ) -> Result<(), EcsrError> {
        if subject == target {
            return Err(EcsrError::InvalidRelation(format!(
                "{subject} cannot hold {:?} with itself",
                relation.kind()
            )));
        }
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        let (kind, data) = match relation {
            SocialRelation::Knows => (RelationKind::Knows, None),
            SocialRelation::Opinion(score) => (
                RelationKind::Opinion,
                Some(RelationData::Opinion(Opinion::new(score).score())),
            ),
            SocialRelation::Owes(amount) => (RelationKind::Owes, Some(RelationData::Owes(amount))),
            SocialRelation::TradesWith => (RelationKind::TradesWith, None),
            SocialRelation::CollectiveMember(role) => (
                RelationKind::CollectiveMember,
                Some(RelationData::CollectiveMember(role)),
            ),
            SocialRelation::HostileTo => (RelationKind::HostileTo, None),
            SocialRelation::AlliedWith => (RelationKind::AlliedWith, None),
        };
        self.relate_with_data(subject, s_id, kind, t_id, data);
        Ok(())
    }

    /// Removes a social/economic relationship edge between `subject` and `target`.
    ///
    /// Returns `Ok(true)` if an edge existed and was removed, `Ok(false)` if none existed.
    pub fn remove_social_relation(
        &mut self,
        subject: Serial,
        target: Serial,
        kind: RelationKind,
    ) -> Result<bool, EcsrError> {
        if !matches!(
            kind,
            RelationKind::Knows
                | RelationKind::Opinion
                | RelationKind::Owes
                | RelationKind::TradesWith
                | RelationKind::CollectiveMember
                | RelationKind::HostileTo
                | RelationKind::AlliedWith
        ) {
            return Err(EcsrError::InvalidRelation(format!(
                "{} is not a social relation",
                kind.as_str()
            )));
        }
        let s_id = self.lookup_id(subject)?;
        let t_id = self.lookup_id(target)?;
        let view = self.world.entity_from_id(s_id);
        if !has_relation(view, kind, t_id) {
            return Ok(false);
        }
        remove_relation(view, kind, t_id);
        if self.facts.is_some()
            && let Some(target_rel) = self.relation_target_of(t_id)
        {
            self.record(Fact::RemoveRelation(SnapshotRelation {
                subject,
                kind,
                target: target_rel,
                data: None,
            }));
        }
        Ok(true)
    }

    /// Deterministically recomputes and caches aggregates (`cohesion`, `wealth`, `reputation`,
    /// `threat`, `morale`, `member_count`) on `collective` from the live `CollectiveMember`,
    /// `Opinion`, `Owes`, and `HostileTo` graph, emitting `Fact::SetComponent`.
    pub fn recompute_collective_aggregates(
        &mut self,
        collective: Serial,
    ) -> Result<Collective, EcsrError> {
        let c_id = self.lookup_id(collective)?;
        let existing = self
            .world
            .entity_from_id(c_id)
            .try_get::<&Collective>(|c| c.clone())
            .ok_or(EcsrError::NotACollective(collective))?;

        let mut member_ids: Vec<Entity> = Vec::new();
        let q_members = self
            .world
            .query::<&SerialComponent>()
            .with((CollectiveMember::id(), c_id))
            .build();
        q_members.run(|mut it| {
            while it.next() {
                for row in it.iter() {
                    member_ids.push(it.entity(row).id());
                }
            }
        });
        member_ids.sort_unstable();
        member_ids.dedup();
        let member_count = u32::try_from(member_ids.len()).unwrap_or(u32::MAX);

        // 1. Cohesion, wealth, reputation, and threat from Opinion, Owes, HostileTo, and AlliedWith.
        let mut cohesion_sum: i64 = 0;
        let mut cohesion_count: i64 = 0;
        let mut incoming_wealth: u64 = 0;
        let mut outgoing_wealth: u64 = 0;
        let mut rep_sum: i64 = 0;
        let mut rep_count: i64 = 0;
        let mut hostile_pressure: u32 = 0;

        let mut target_ids = Vec::with_capacity(member_ids.len() + 1);
        target_ids.extend_from_slice(&member_ids);
        target_ids.push(c_id);
        target_ids.sort_unstable();
        target_ids.dedup();

        // For normal/medium collectives, query indexed incoming/outgoing edges per member/collective
        // instead of scanning every DontFragment pair in the entire world.
        if target_ids.len() <= 256 {
            for &target_id in &target_ids {
                let tgt_is_collective = target_id == c_id;

                let q_op = self
                    .world
                    .query::<()>()
                    .with((Opinion::id(), target_id))
                    .build();
                q_op.run(|mut it| {
                    while it.next() {
                        for row in it.iter() {
                            let subj_id = it.entity(row).id();
                            let subj_in = member_ids.binary_search(&subj_id).is_ok();
                            if subj_in && (tgt_is_collective || subj_id != target_id) {
                                let score = i64::from(it.field_at::<Opinion>(0, row).score());
                                cohesion_sum += score;
                                cohesion_count += 1;
                            } else if !subj_in && subj_id != c_id {
                                let score = i64::from(it.field_at::<Opinion>(0, row).score());
                                rep_sum += score;
                                rep_count += 1;
                            }
                        }
                    }
                });

                let q_owes_in = self
                    .world
                    .query::<()>()
                    .with((Owes::id(), target_id))
                    .build();
                q_owes_in.run(|mut it| {
                    while it.next() {
                        for row in it.iter() {
                            let subj_id = it.entity(row).id();
                            if subj_id != c_id
                                && (tgt_is_collective
                                    || member_ids.binary_search(&subj_id).is_err())
                            {
                                let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                                incoming_wealth = incoming_wealth.saturating_add(amount);
                            }
                        }
                    }
                });

                let q_owes_out = self
                    .world
                    .query::<()>()
                    .with((Owes::id(), flecs::Wildcard::ID))
                    .set_src(target_id)
                    .build();
                q_owes_out.run(|mut it| {
                    while it.next() {
                        let out_target_id = it.pair(0).second_id().id();
                        let out_is_member = member_ids.binary_search(&out_target_id).is_ok();
                        let relevant = if tgt_is_collective {
                            out_target_id != c_id
                        } else {
                            out_target_id != c_id && !out_is_member
                        };
                        if !relevant {
                            continue;
                        }
                        let amount = u64::from(it.field_at::<Owes>(0, 0usize).amount());
                        outgoing_wealth = outgoing_wealth.saturating_add(amount);
                    }
                });
            }
        } else {
            let q_opinions = self
                .world
                .query::<()>()
                .with((Opinion::id(), flecs::Wildcard::ID))
                .build();
            q_opinions.run(|mut it| {
                while it.next() {
                    let target_id = it.pair(0).second_id().id();
                    let tgt_is_collective = target_id == c_id;
                    let tgt_in = member_ids.binary_search(&target_id).is_ok();
                    if !tgt_is_collective && !tgt_in {
                        continue;
                    }
                    for row in it.iter() {
                        let subj_id = it.entity(row).id();
                        let subj_in = member_ids.binary_search(&subj_id).is_ok();
                        if subj_in && (tgt_is_collective || (tgt_in && subj_id != target_id)) {
                            let score = i64::from(it.field_at::<Opinion>(0, row).score());
                            cohesion_sum += score;
                            cohesion_count += 1;
                        } else if !subj_in && subj_id != c_id {
                            let score = i64::from(it.field_at::<Opinion>(0, row).score());
                            rep_sum += score;
                            rep_count += 1;
                        }
                    }
                }
            });

            let q_owes = self
                .world
                .query::<()>()
                .with((Owes::id(), flecs::Wildcard::ID))
                .build();
            q_owes.run(|mut it| {
                while it.next() {
                    let target_id = it.pair(0).second_id().id();
                    let tgt_is_collective = target_id == c_id;
                    let tgt_in = member_ids.binary_search(&target_id).is_ok();
                    for row in it.iter() {
                        let subj_id = it.entity(row).id();
                        let subj_in = member_ids.binary_search(&subj_id).is_ok();
                        if tgt_is_collective && subj_id != c_id {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            incoming_wealth = incoming_wealth.saturating_add(amount);
                        } else if subj_id == c_id && !tgt_is_collective {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            outgoing_wealth = outgoing_wealth.saturating_add(amount);
                        } else if !subj_in && subj_id != c_id && tgt_in {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            incoming_wealth = incoming_wealth.saturating_add(amount);
                        } else if subj_in && !tgt_in && !tgt_is_collective {
                            let amount = u64::from(it.field_at::<Owes>(0, row).amount());
                            outgoing_wealth = outgoing_wealth.saturating_add(amount);
                        }
                    }
                }
            });
        }

        // HostileTo and AlliedWith are sparse/fragmenting, so one wildcard query covers all
        // matching tables cleanly without building per-member queries.
        let q_hostile = self
            .world
            .query::<()>()
            .with((HostileTo::id(), flecs::Wildcard::ID))
            .build();
        q_hostile.run(|mut it| {
            while it.next() {
                let target_id = it.pair(0).second_id().id();
                let tgt_is_collective = target_id == c_id;
                let tgt_in = member_ids.binary_search(&target_id).is_ok();
                if !tgt_is_collective && !tgt_in {
                    continue;
                }
                for row in it.iter() {
                    let subj_id = it.entity(row).id();
                    let subj_in = member_ids.binary_search(&subj_id).is_ok();
                    if subj_in && tgt_in && subj_id != target_id {
                        cohesion_sum -= 500;
                        cohesion_count += 1;
                    } else if !subj_in && subj_id != c_id {
                        hostile_pressure = hostile_pressure.saturating_add(100);
                    }
                }
            }
        });

        let q_allied = self
            .world
            .query::<()>()
            .with((AlliedWith::id(), flecs::Wildcard::ID))
            .build();
        q_allied.run(|mut it| {
            while it.next() {
                let target_id = it.pair(0).second_id().id();
                if member_ids.binary_search(&target_id).is_err() {
                    continue;
                }
                for row in it.iter() {
                    let subj_id = it.entity(row).id();
                    if subj_id != target_id && member_ids.binary_search(&subj_id).is_ok() {
                        cohesion_sum += 250;
                        cohesion_count += 1;
                    }
                }
            }
        });

        // Factor in nearby/linked active crises on threat without repeated serial lookups.
        let c_view = self.world.entity_from_id(c_id);
        let q_crises = self.world.query::<&Crisis>().build();
        q_crises.run(|mut it| {
            while it.next() {
                let crises = it.field::<Crisis>(0);
                for row in it.iter() {
                    let crisis_id = it.entity(row).id();
                    if crisis_id == c_id
                        || c_view.has((HostileTo::id(), crisis_id))
                        || c_view.has((CollectiveMember::id(), crisis_id))
                    {
                        let crisis = crises[row];
                        let contrib = if crisis_id == c_id {
                            u32::from(crisis.intensity)
                        } else {
                            u32::from(crisis.intensity / 2)
                        };
                        hostile_pressure = hostile_pressure.saturating_add(contrib);
                    }
                }
            }
        });

        let cohesion = if cohesion_count > 0 {
            (cohesion_sum / cohesion_count).clamp(i64::from(OPINION_MIN), i64::from(OPINION_MAX))
                as i16
        } else {
            0
        };
        let reputation = if rep_count > 0 {
            (rep_sum / rep_count).clamp(i64::from(OPINION_MIN), i64::from(OPINION_MAX)) as i16
        } else {
            0
        };
        let wealth = incoming_wealth.saturating_sub(outgoing_wealth);
        let threat = u16::try_from(hostile_pressure).unwrap_or(u16::MAX);
        let morale = (i32::from(cohesion) + i32::from(reputation) / 2
            - i32::from(threat.min(1000)) / 2)
            .clamp(i32::from(OPINION_MIN), i32::from(OPINION_MAX)) as i16;

        let updated = Collective {
            kind: existing.kind,
            cohesion,
            wealth,
            reputation,
            threat,
            morale,
            member_count,
        };
        self.set_component(
            collective,
            c_id,
            SnapshotComponent::Collective(updated.clone()),
        );
        Ok(updated)
    }

    // ---- Tiered Minds & Chronicle Items (RFC-0018) ----

    /// Assigns or initializes a [`Mind`] component on `serial` (mobile, collective, or crisis),
    /// preserving any existing `renown` and `last_wake_tick`.
    pub fn assign_mind(
        &mut self,
        serial: Serial,
        tier: MindTier,
        budget: u16,
        plan_due_tick: u64,
    ) -> Result<Mind, EcsrError> {
        let id = self.lookup_id(serial)?;
        let existing = self.world.entity_from_id(id).try_get::<&Mind>(|m| *m);
        let mind = Mind {
            tier,
            plan_due_tick,
            last_wake_tick: existing.map_or(0, |m| m.last_wake_tick),
            budget_remaining: budget,
            renown: existing.map_or(0, |m| m.renown),
        };
        self.set_component(serial, id, SnapshotComponent::Mind(mind));
        Ok(mind)
    }

    /// Updates the [`MindTier`] of an existing [`Mind`] on `serial`.
    pub fn set_mind_tier(&mut self, serial: Serial, new_tier: MindTier) -> Result<Mind, EcsrError> {
        let id = self.lookup_id(serial)?;
        let current = self
            .world
            .entity_from_id(id)
            .try_get::<&Mind>(|m| *m)
            .ok_or(EcsrError::NotAMind(serial))?;
        let next = Mind {
            tier: new_tier,
            ..current
        };
        self.set_component(serial, id, SnapshotComponent::Mind(next));
        Ok(next)
    }

    /// Writes `mind` onto `serial` through the fact-emitting primitive.
    pub fn set_mind(&mut self, serial: Serial, mind: Mind) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        self.set_component(serial, id, SnapshotComponent::Mind(mind));
        Ok(())
    }

    /// Reads the [`Mind`] component of `serial`, if it has one.
    pub fn mind(&self, serial: Serial) -> Result<Option<Mind>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self.world.entity_from_id(id).try_get::<&Mind>(|m| *m))
    }

    /// Every entity carrying a [`Mind`], sorted by serial.
    #[must_use]
    pub fn minds(&self) -> Vec<(Serial, Mind)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &Mind)>()
            .build()
            .each(|(serial, mind)| out.push((serial.0, *mind)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Adjusts `serial`'s [`Mind::renown`] by signed `delta`, saturating at `0..=u32::MAX`.
    pub fn adjust_renown(&mut self, serial: Serial, delta: i32) -> Result<u32, EcsrError> {
        let id = self.lookup_id(serial)?;
        let current = self
            .world
            .entity_from_id(id)
            .try_get::<&Mind>(|m| *m)
            .ok_or(EcsrError::NotAMind(serial))?;
        let renown = if delta >= 0 {
            current.renown.saturating_add(delta.unsigned_abs())
        } else {
            current.renown.saturating_sub(delta.unsigned_abs())
        };
        let next = Mind { renown, ..current };
        self.set_component(serial, id, SnapshotComponent::Mind(next));
        Ok(renown)
    }

    /// Adjusts `subject`'s signed [`Opinion`] of `target` by `delta`, clamped to
    /// `OPINION_MIN..=OPINION_MAX`.
    pub fn adjust_opinion(
        &mut self,
        subject: Serial,
        target: Serial,
        delta: i16,
    ) -> Result<i16, EcsrError> {
        let current = self.opinion_of(subject, target)?.unwrap_or(0);
        let next = current
            .saturating_add(delta)
            .clamp(OPINION_MIN, OPINION_MAX);
        self.set_opinion(subject, target, next)?;
        Ok(next)
    }

    /// Spawns a physical readable UO chronicle book item (`"chronicle_book"`, UO art graphic
    /// `0x0FF2 < 0x4000`) on the ground at `pos` in `facet` carrying a [`ChronicleEntry`].
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_chronicle_book(
        &mut self,
        chronicler: Serial,
        facet: Facet,
        pos: Point3D,
        title: String,
        body: String,
        recorded_tick: u64,
        source_op_id: i64,
    ) -> Result<Serial, EcsrError> {
        self.lookup_id(chronicler)?;
        if !self.is_spawnable_item("chronicle_book") {
            self.define_material_prefab(
                "chronicle_book",
                "Chronicle Book",
                0x0FF2,
                0x0482,
                1,
                PARCHMENT_PROPS,
            )?;
        }
        let item = self.spawn_ground_item("chronicle_book", facet, pos, 1, None)?;
        let id = self.lookup_id(item)?;
        self.set_component(item, id, SnapshotComponent::Name(Name(title.clone())));
        self.set_component(
            item,
            id,
            SnapshotComponent::ChronicleEntry(ChronicleEntry {
                title,
                body,
                recorded_tick,
                source_op_id,
            }),
        );
        Ok(item)
    }

    /// Reads the [`ChronicleEntry`] of `item`, if it has one.
    pub fn chronicle_entry(&self, item: Serial) -> Result<Option<ChronicleEntry>, EcsrError> {
        let id = self.lookup_id(item)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&ChronicleEntry>(|c| c.clone()))
    }

    /// Every entity carrying a [`ChronicleEntry`], sorted by serial.
    #[must_use]
    pub fn chronicle_entries(&self) -> Vec<(Serial, ChronicleEntry)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &ChronicleEntry)>()
            .build()
            .each(|(serial, entry)| out.push((serial.0, entry.clone())));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Display name of any entity, if set or inherited.
    #[must_use]
    pub fn entity_name(&self, serial: Serial) -> Option<String> {
        let id = self.by_serial.get(&serial).copied()?;
        self.world
            .entity_from_id(id)
            .try_get::<&Name>(|n| n.0.clone())
    }

    /// `(facet, pos)` of any positioned entity (mobile, item, or crisis).
    #[must_use]
    pub fn entity_placement(&self, serial: Serial) -> Option<(Facet, Point3D)> {
        let id = self.by_serial.get(&serial).copied()?;
        let view = self.world.entity_from_id(id);
        let facet = self.facet_of_entity(id)?;
        let pos = view.try_get::<&Position>(|p| p.0)?;
        Some((facet, pos))
    }

    /// Direct social/economic relations held by `subject`, sorted deterministically by
    /// [`SnapshotRelation::sort_key`]. Runs in `O(degree(subject))` without scanning the world.
    pub fn social_relations_of(&self, subject: Serial) -> Result<Vec<SnapshotRelation>, EcsrError> {
        let s_id = self.lookup_id(subject)?;
        let view = self.world.entity_from_id(s_id);
        let mut out = Vec::new();
        for kind in [
            RelationKind::Knows,
            RelationKind::TradesWith,
            RelationKind::HostileTo,
            RelationKind::AlliedWith,
        ] {
            let mut index = 0;
            while let Some(target) = relation_target(view, kind, index) {
                index += 1;
                if let Some(target_rel) = self.relation_target_of(target.id()) {
                    out.push(SnapshotRelation {
                        subject,
                        kind,
                        target: target_rel,
                        data: None,
                    });
                }
            }
        }
        self.collect_subject_pair_relations::<Opinion, _>(
            s_id,
            subject,
            RelationKind::Opinion,
            &mut out,
            |op| RelationData::Opinion(op.score()),
        );
        self.collect_subject_pair_relations::<Owes, _>(
            s_id,
            subject,
            RelationKind::Owes,
            &mut out,
            |ow| RelationData::Owes(ow.amount()),
        );
        self.collect_subject_pair_relations::<CollectiveMember, _>(
            s_id,
            subject,
            RelationKind::CollectiveMember,
            &mut out,
            |cm| RelationData::CollectiveMember(cm.0),
        );
        out.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
        out.dedup();
        Ok(out)
    }

    fn collect_subject_pair_relations<T, F>(
        &self,
        subject_id: Entity,
        subject: Serial,
        kind: RelationKind,
        out: &mut Vec<SnapshotRelation>,
        extract: F,
    ) where
        T: ComponentId + ComponentType<Struct> + DataComponent,
        F: Fn(&T::UnderlyingType) -> RelationData,
    {
        let q = self
            .world
            .query::<()>()
            .with((T::entity_id(&self.world), flecs::Wildcard::ID))
            .set_src(subject_id)
            .build();
        q.run(|mut it| {
            while it.next() {
                let target_id = it.pair(0).second_id().id();
                let Some(target_rel) = self.relation_target_of(target_id) else {
                    continue;
                };
                let val = it.field_at::<T>(0, 0usize);
                out.push(SnapshotRelation {
                    subject,
                    kind,
                    target: target_rel,
                    data: Some(extract(&*val)),
                });
            }
        });
    }

    fn read_pair_data<T>(&self, subject_id: Entity, target_id: Entity) -> Option<T>
    where
        T: ComponentId<UnderlyingType = T> + ComponentType<Struct> + DataComponent + Clone,
    {
        let q = self
            .world
            .query::<()>()
            .with((T::entity_id(&self.world), target_id))
            .set_src(subject_id)
            .build();
        let mut found = None;
        q.run(|mut it| {
            while it.next() {
                found = Some((*it.field_at::<T>(0, 0usize)).clone());
            }
        });
        found
    }

    /// The items directly `(ContainedIn, container)`, sorted by serial (never storage order,
    /// which a restore or a replay can change).
    pub fn items_in_container(&self, container: Serial) -> Result<Vec<Serial>, EcsrError> {
        let container_id = self.lookup_id(container)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<&SerialComponent>()
            .with((ContainedIn::id(), container_id))
            .build();
        q.each(|s| results.push(s.0));
        results.sort_unstable();
        Ok(results)
    }

    /// The `(item, layer)` pairs `(EquippedBy, mobile)`, sorted by serial (never storage order,
    /// which a restore or a replay can change).
    pub fn equipped_items(&self, mobile: Serial) -> Result<Vec<(Serial, Layer)>, EcsrError> {
        let mobile_id = self.lookup_id(mobile)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<(&SerialComponent, &EquipSlot)>()
            .with((EquippedBy::id(), mobile_id))
            .build();
        q.each(|(s, slot)| results.push((s.0, slot.0)));
        results.sort_unstable_by_key(|&(serial, _)| serial);
        Ok(results)
    }

    /// The items `corpse` still wears (RFC-0023 §6), each with its layer, in serial order: what
    /// its mobile wore when it died and nobody has taken since. They lie in the corpse with the
    /// `EquipSlot` they were worn at; lifting one takes the slot away.
    ///
    /// # Errors
    /// An error if `corpse` is not an entity.
    pub fn corpse_clothing(&self, corpse: Serial) -> Result<Vec<(Serial, Layer)>, EcsrError> {
        let corpse_id = self.lookup_id(corpse)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<(&SerialComponent, &EquipSlot)>()
            .with((ContainedIn::id(), corpse_id))
            .build();
        q.each(|(s, slot)| results.push((s.0, slot.0)));
        results.sort_unstable_by_key(|&(serial, _)| serial);
        Ok(results)
    }

    /// What a client needs to draw `item` inside its container.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial, and
    /// [`EcsrError::NotInContainer`] for an item no container holds.
    pub fn contained_item(&self, item: Serial) -> Result<ContainedItemSnapshot, EcsrError> {
        let id = self.require_item(item)?;
        let view = self.world.entity_from_id(id);
        let container = view
            .target(ContainedIn::id(), 0)
            .and_then(|container| self.serial_of(container.id()))
            .ok_or(EcsrError::NotInContainer(item))?;
        Ok(ContainedItemSnapshot {
            serial: item,
            container,
            graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
            hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            amount: view.try_get::<&Amount>(|a| a.0).unwrap_or(1),
            pos: view.try_get::<&Position>(|p| p.0),
        })
    }

    /// Where the chain of containers holding `item` ends: on the ground, on a wearer (a
    /// backpack) or on a cursor. An item no container holds is its own root.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial.
    pub fn item_root(&self, item: Serial) -> Result<ItemRoot, EcsrError> {
        let mut id = self.require_item(item)?;
        let mut outermost = item;
        for _ in 0..MAX_CONTAINER_DEPTH {
            let view = self.world.entity_from_id(id);
            if let Some(container) = view.target(ContainedIn::id(), 0) {
                id = container.id();
                outermost = self.serial_of(id).ok_or(EcsrError::NotAnItem(item))?;
                continue;
            }
            if let Some(mobile) = view
                .target(EquippedBy::id(), 0)
                .and_then(|wearer| self.serial_of(wearer.id()))
            {
                return Ok(ItemRoot::Worn {
                    item: outermost,
                    mobile,
                });
            }
            if let Some(mobile) = view
                .target(HeldBy::id(), 0)
                .and_then(|holder| self.serial_of(holder.id()))
            {
                return Ok(ItemRoot::Held { mobile });
            }
            return Ok(
                match (self.facet_of_entity(id), view.try_get::<&Position>(|p| p.0)) {
                    (Some(facet), Some(pos)) => ItemRoot::Ground {
                        item: outermost,
                        facet,
                        pos,
                    },
                    _ => ItemRoot::Nowhere,
                },
            );
        }
        Ok(ItemRoot::Nowhere)
    }

    /// What `mobile` wears, sorted by layer then serial.
    pub fn worn_items(&self, mobile: Serial) -> Result<Vec<WornItem>, EcsrError> {
        let mut worn = Vec::new();
        for (serial, layer) in self.equipped_items(mobile)? {
            let view = self.world.entity_from_id(self.lookup_id(serial)?);
            worn.push(WornItem {
                serial,
                layer,
                graphic: view.try_get::<&Body>(|b| b.0).unwrap_or(0),
                hue: view.try_get::<&Hue>(|h| h.0).unwrap_or(0),
            });
        }
        worn.sort_by_key(|w| (w.layer.to_wire(), w.serial));
        Ok(worn)
    }

    /// The graphic an item is drawn with, wherever it is (ground, container, worn or held).
    ///
    /// # Errors
    ///
    /// Returns an error if `item` is not an item in this world.
    pub fn item_graphic(&self, item: Serial) -> Result<u16, EcsrError> {
        let id = self.require_item(item)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&Body>(|b| b.0)
            .unwrap_or(0))
    }

    /// Sets a mobile's body graphic and skin hue.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_body(&mut self, mobile: Serial, body: u16, hue: u16) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Body(Body(body)));
        self.set_component(mobile, id, SnapshotComponent::Hue(Hue(hue)));
        Ok(())
    }

    /// Sets a mobile's own [`Stats`], over its prefab's.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_stats(&mut self, mobile: Serial, stats: Stats) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Stats(stats));
        Ok(())
    }

    /// Sets a mobile's own [`Skills`], over its prefab's.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_skills(&mut self, mobile: Serial, skills: Skills) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Skills(Box::new(skills)));
        Ok(())
    }

    /// Reads a mobile's [`Skills`]: its own, else its prefab's, else every skill at `0.0`.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn skills_of(&self, mobile: Serial) -> Result<Skills, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Skills>(|s| *s).unwrap_or_default())
    }

    /// Sets which way one of a mobile's skills may move.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or no skill has id `skill`.
    pub fn set_skill_lock(
        &mut self,
        mobile: Serial,
        skill: u8,
        lock: SkillLock,
    ) -> Result<(), EcsrError> {
        let mut skills = self.skills_of(mobile)?;
        let entry = skills
            .0
            .get_mut(usize::from(skill))
            .ok_or(EcsrError::UnknownSkill(skill))?;
        entry.lock = lock;
        self.set_skills(mobile, skills)
    }

    /// Has `mobile`'s skill `skill` gain `amount` tenths from use, by [`Skills::gain`]
    /// (RFC-0015 phase 2). Returns whether any skill moved; a gain the rules turn down (a skill
    /// not set to rise, at its cap, or the total cap with nothing set to fall) changes nothing.
    ///
    /// # Errors
    ///
    /// [`EcsrError::UnknownSkill`] past the last skill, [`EcsrError::Dead`] for a ghost, or an
    /// error if `mobile` is not a mobile in this world.
    pub fn gain_skill(
        &mut self,
        mobile: Serial,
        skill: u8,
        amount: u16,
        lower: bool,
    ) -> Result<bool, EcsrError> {
        let skills = self.skills_of(mobile)?;
        if skills.get(skill).is_none() {
            return Err(EcsrError::UnknownSkill(skill));
        }
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        match skills.gain(skill, amount, lower) {
            Some(next) => self.set_skills(mobile, next).map(|()| true),
            None => Ok(false),
        }
    }

    /// The locks of `mobile`'s Str, Dex and Int: its own [`StatLocks`], else its prefab's, else
    /// every stat free to rise.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn stat_locks_of(&self, mobile: Serial) -> Result<[SkillLock; 3], EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view
            .try_get::<&StatLocks>(|locks| locks.0)
            .unwrap_or_default())
    }

    /// Sets the lock of `mobile`'s `stat`, as the status gump's arrow does.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_stat_lock(
        &mut self,
        mobile: Serial,
        stat: Stat,
        lock: SkillLock,
    ) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let locks = StatLocks(self.stat_locks_of(mobile)?).with(stat, lock);
        self.set_component(mobile, id, SnapshotComponent::StatLocks(locks));
        Ok(())
    }

    /// Has `mobile`'s `stat` gain a point, with [`Stats::gain`] and its
    /// [`Self::stat_locks_of`], and tells whether its stats changed.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or is dead.
    pub fn gain_stat(
        &mut self,
        mobile: Serial,
        stat: Stat,
        atrophy: bool,
    ) -> Result<bool, EcsrError> {
        self.require_mobile(mobile)?;
        let stats = self.stats_of(mobile)?.unwrap_or_default();
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        match stats.gain(stat, atrophy, self.stat_locks_of(mobile)?) {
            Some(next) => self.set_stats(mobile, next).map(|()| true),
            None => Ok(false),
        }
    }

    /// Spawns an item with `graphic` and `hue` and has `mobile` wear it at `layer`.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or no item serial is left.
    pub fn spawn_worn(
        &mut self,
        mobile: Serial,
        name: impl Into<String>,
        layer: Layer,
        graphic: u16,
        hue: u16,
    ) -> Result<Serial, EcsrError> {
        self.require_mobile(mobile)?;
        let item = self.spawn_item(name, None, Some(graphic))?;
        let id = self.lookup_id(item)?;
        self.set_component(item, id, SnapshotComponent::Hue(Hue(hue)));
        self.equip_item(item, mobile, layer)?;
        Ok(item)
    }

    /// Deletes an offline player character with everything it wears and carries.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a player character or is online.
    pub fn delete_character(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        let character = self
            .player_character(mobile)
            .ok_or(EcsrError::UnknownSerial(mobile))?;
        if character.online {
            return Err(EcsrError::CharacterOnline(mobile));
        }
        if self.mount_of(mobile).is_some() {
            self.dismount(mobile)?;
        }
        self.despawn_with_worn(mobile)
    }

    /// A guest's mobile leaves the world for good (`GameCommand::LeaveWorld`): off its mount,
    /// which stays behind on its tile, then despawned with everything it wears, contents
    /// first, so nothing it carried is left in the world with nowhere to be.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn leave_world(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        self.require_mobile(mobile)?;
        if self.mount_of(mobile).is_some() {
            self.dismount(mobile)?;
        }
        self.despawn_with_worn(mobile)
    }

    /// Despawns `mobile` and, first, everything it wears with what is inside, in serial order
    /// (`equipped_items`), so a replay despawns in the same order.
    fn despawn_with_worn(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        let worn: Vec<Serial> = self
            .equipped_items(mobile)?
            .into_iter()
            .map(|(item, _)| item)
            .collect();
        for item in worn {
            self.despawn_with_contents(item)?;
        }
        self.despawn(mobile)
    }

    /// Despawns `item` and, first, everything inside it, in serial order.
    fn despawn_with_contents(&mut self, item: Serial) -> Result<(), EcsrError> {
        for inner in self.items_in_container(item)? {
            self.despawn_with_contents(inner)?;
        }
        self.despawn(item)
    }

    /// Whether an entity with `serial` is alive in this world.
    #[must_use]
    pub fn contains(&self, serial: Serial) -> bool {
        self.by_serial.contains_key(&serial)
    }

    /// Reads inherited-or-overridden [`Stats`] for `entity` (demonstrating Flecs `IsA` traversal).
    pub fn stats_of(&self, serial: Serial) -> Result<Option<Stats>, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Stats>(|s| *s))
    }

    /// Reads inherited-or-overridden [`Vitals`] for a mobile, or the defaults when it has none.
    pub fn vitals_of(&self, mobile: Serial) -> Result<Vitals, EcsrError> {
        let id = self.lookup_id(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Vitals>(|v| *v).unwrap_or_default())
    }

    /// Builds a [`MobileSnapshot`] for wire serialization.
    pub fn mobile_snapshot(&self, serial: Serial) -> Result<MobileSnapshot, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);

        let name = view
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| "Adventurer".to_string());
        let body = view.try_get::<&Body>(|b| b.0).unwrap_or(0x0190);
        let hue = view.try_get::<&Hue>(|h| h.0).unwrap_or(0x03EA);
        let pos = view.try_get::<&Position>(|p| p.0).unwrap_or_default();
        let facing = view.try_get::<&Facing>(|f| *f).unwrap_or_default();
        let war = view.try_get::<&WarMode>(|w| *w).unwrap_or_default();
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);

        Ok(MobileSnapshot {
            serial,
            name,
            body,
            hue,
            pos,
            direction: facing.direction,
            running: facing.running,
            facet,
            war_mode: war.active,
            notoriety: war.notoriety,
            hidden: view.owns(Hidden::id()),
            poisoned: view.owns(Poisoned::id()),
        })
    }

    /// Queries all mobiles in `facet` within Chebyshev `range` tiles of `center`.
    #[must_use]
    ///
    /// Answered by the [`SpatialGrid`]: cost is proportional to the cells overlapping the
    /// search square, not to the number of entities. Results are sorted by serial.
    pub fn mobiles_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.grid.mobiles_in_range(facet, center, range)
    }

    /// Queries all ground items in `facet` within Chebyshev `range` tiles of `center`.
    #[must_use]
    pub fn items_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.grid.items_in_range(facet, center, range)
    }

    /// Queries every positioned mobile and ground item within `range` of `center`.
    #[must_use]
    pub fn entities_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.grid.entities_in_range(facet, center, range)
    }

    /// The spatial index (read-only).
    #[must_use]
    pub fn grid(&self) -> &SpatialGrid {
        &self.grid
    }

    /// Sets `mobile`'s combatant, the exclusive `(Targeting, target)` pair, or clears it with
    /// `None` (RFC-0023). Setting the combatant it already has records nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` or `target` is not a mobile in this world, if `target` is
    /// `mobile` itself, if `target` has no hits left, or if `target` is a ridden mount.
    pub fn set_combatant(
        &mut self,
        mobile: Serial,
        target: Option<Serial>,
    ) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        if target.is_some() && self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let target_id = match target {
            Some(target) if target == mobile => return Err(EcsrError::SelfTarget(mobile)),
            Some(target) => {
                let target_id = self.require_mobile(target)?;
                if self.ridden_by(target).is_some() {
                    return Err(EcsrError::AlreadyMounted(target));
                }
                if self.vitals_of(target)?.hits == 0 {
                    return Err(EcsrError::NoHitsLeft(target));
                }
                if self.mobile_snapshot(target)?.notoriety == Notoriety::Invulnerable {
                    return Err(EcsrError::Invulnerable(target));
                }
                Some(target_id)
            }
            None => None,
        };
        if self.combatant(mobile) == target {
            return Ok(());
        }
        self.unrelate_all(mobile, id, RelationKind::Targeting);
        if let Some(target_id) = target_id {
            self.relate(mobile, id, RelationKind::Targeting, target_id);
        }
        Ok(())
    }

    /// The mobile `mobile` is fighting, if any (RFC-0023).
    #[must_use]
    pub fn combatant(&self, mobile: Serial) -> Option<Serial> {
        let id = self.by_serial.get(&mobile).copied()?;
        let target = self.world.entity_from_id(id).target(Targeting::id(), 0)?;
        self.serial_of(target.id())
    }

    /// Every mobile that has a combatant, with it, sorted by the fighter's serial. Its cost
    /// follows the number of fighters, not the number of mobiles.
    #[must_use]
    pub fn combatants(&self) -> Vec<(Serial, Serial)> {
        let mut fighters = Vec::new();
        self.world
            .query::<&SerialComponent>()
            .with((Targeting::id(), flecs::Wildcard::ID))
            .build()
            .each_entity(|entity, serial| fighters.push((serial.0, entity.id())));
        let mut out: Vec<_> = fighters
            .into_iter()
            .filter_map(|(serial, id)| {
                let target = self.world.entity_from_id(id).target(Targeting::id(), 0)?;
                Some((serial, self.serial_of(target.id())?))
            })
            .collect();
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Sets `mobile`'s current hits, capped at its max, as its own [`Vitals`] (RFC-0023).
    /// Returns the vitals it now has.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_hits(&mut self, mobile: Serial, hits: u16) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let mut vitals = self.vitals_of(mobile)?;
        vitals.hits = hits.min(vitals.hits_max);
        self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        Ok(vitals)
    }

    /// Sets all of `mobile`'s pools as its own [`Vitals`], each current value capped at its
    /// max. Returns the vitals it now has.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_vitals(&mut self, mobile: Serial, vitals: Vitals) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let vitals = Vitals {
            hits: vitals.hits.min(vitals.hits_max),
            stam: vitals.stam.min(vitals.stam_max),
            mana: vitals.mana.min(vitals.mana_max),
            ..vitals
        };
        self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        Ok(vitals)
    }

    /// Gives `mobile` back `hits`, `stam` and `mana`, each capped at its max, as its own
    /// [`Vitals`] (regeneration, RFC-0023 §7). Returns the vitals it now has; a gain that
    /// changes nothing records nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world, or is a ghost.
    pub fn regenerate(
        &mut self,
        mobile: Serial,
        hits: u16,
        stam: u16,
        mana: u16,
    ) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let before = self.vitals_of(mobile)?;
        let mut vitals = before;
        vitals.hits = before.hits.saturating_add(hits).min(before.hits_max);
        vitals.stam = before.stam.saturating_add(stam).min(before.stam_max);
        vitals.mana = before.mana.saturating_add(mana).min(before.mana_max);
        if vitals != before {
            self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        }
        Ok(vitals)
    }

    /// Takes `stam` from `mobile`'s stamina, floored at 0 (walking overloaded, RFC-0025 §2).
    /// Returns the vitals it now has; a loss that changes nothing records nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world, or is a ghost.
    pub fn tire(&mut self, mobile: Serial, stam: u16) -> Result<Vitals, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let before = self.vitals_of(mobile)?;
        let vitals = Vitals {
            stam: before.stam.saturating_sub(stam),
            ..before
        };
        if vitals != before {
            self.set_component(mobile, id, SnapshotComponent::Vitals(vitals));
        }
        Ok(vitals)
    }

    /// Units in `item`'s stack: its own `Amount`, else 1.
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial.
    pub fn amount_of(&self, item: Serial) -> Result<u16, EcsrError> {
        let id = self.require_item(item)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&Amount>(|a| a.0)
            .unwrap_or(1))
    }

    /// Uses up one unit of `item` (RFC-0021, a bandage or a potion used): a stack loses one,
    /// and the last unit is despawned. Returns the units left (0 when it is gone).
    ///
    /// # Errors
    /// [`EcsrError::NotAnItem`] for a mobile or unknown serial, and [`EcsrError::NotEmpty`]
    /// for an item that holds others (a container is never used up with its contents).
    pub fn consume_item(&mut self, item: Serial) -> Result<u16, EcsrError> {
        let id = self.require_item(item)?;
        if !self.items_in_container(item)?.is_empty() {
            return Err(EcsrError::NotEmpty(item));
        }
        let amount = self.amount_of(item)?;
        if amount <= 1 {
            self.despawn(item)?;
            return Ok(0);
        }
        let left = amount - 1;
        if left == 1 {
            self.remove_component(item, id, ComponentKind::Amount);
        } else {
            self.set_component(item, id, SnapshotComponent::Amount(Amount(left)));
        }
        Ok(left)
    }

    /// Kills `mobile` where it stands (RFC-0023 §6) and returns its corpse: a [`CORPSE_GRAPHIC`]
    /// item on the ground, named after it, whose amount is its body and whose hue is its skin.
    /// What it holds goes back first; its combatant and every combatant aimed at it are
    /// cleared.
    ///
    /// A creature goes into the corpse whole: what it wears moves in and the creature is
    /// despawned. Any other mobile becomes a ghost: what it wears but hair and backpack moves
    /// into the corpse, the backpack is emptied into it, [`Dead`] keeps the living body and hue,
    /// the body turns to a ghost's (`0x192` male, `0x193` female), hits drop to 0, war mode
    /// ends and a death robe is put on.
    ///
    /// # Errors
    /// [`EcsrError::Dead`] for a ghost, or an error if `mobile` is not a mobile on a facet.
    pub fn kill(&mut self, mobile: Serial) -> Result<Serial, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        if self.mount_of(mobile).is_some() {
            self.dismount(mobile)?;
        }
        let fallen = self.mobile_snapshot(mobile)?;
        if self.held_item(mobile).is_some() {
            self.rollback_held_item(mobile)?;
        }
        for (attacker, defender) in self.combatants() {
            if attacker == mobile || defender == mobile {
                self.set_combatant(attacker, None)?;
            }
        }
        let corpse = self.spawn_item(
            format!("corpse of {}", fallen.name),
            None,
            Some(CORPSE_GRAPHIC),
        )?;
        let corpse_id = self.lookup_id(corpse)?;
        self.set_component(
            corpse,
            corpse_id,
            SnapshotComponent::Amount(Amount(fallen.body)),
        );
        self.set_component(corpse, corpse_id, SnapshotComponent::Hue(Hue(fallen.hue)));
        self.place_item_on_ground(corpse, fallen.facet, fallen.pos)?;
        let creature = self.creature(mobile).is_some();
        // Serial order (`equipped_items`), so a replayed death moves items in the same order.
        for (item, layer) in self.equipped_items(mobile)? {
            match layer {
                Layer::Hair | Layer::FacialHair | Layer::Bank if !creature => {}
                Layer::Backpack if !creature => {
                    for carried in self.items_in_container(item)? {
                        self.put_in_container(carried, corpse)?;
                    }
                }
                Layer::Backpack => self.put_in_container(item, corpse)?,
                _ => {
                    self.put_in_container(item, corpse)?;
                    // The corpse still wears it, so clients draw it on the body (`0x89`).
                    let item_id = self.lookup_id(item)?;
                    self.set_component(
                        item,
                        item_id,
                        SnapshotComponent::EquipSlot(EquipSlot(layer)),
                    );
                }
            }
        }
        if creature {
            self.despawn(mobile)?;
            return Ok(corpse);
        }
        self.set_component(
            mobile,
            id,
            SnapshotComponent::Dead(Dead {
                body: fallen.body,
                hue: fallen.hue,
            }),
        );
        self.set_body(mobile, ghost_body(fallen.body), fallen.hue)?;
        self.set_hits(mobile, 0)?;
        self.cure(mobile)?;
        if fallen.war_mode {
            self.set_war_mode(mobile, false)?;
        }
        self.reveal(mobile)?;
        self.spawn_worn(
            mobile,
            "a death robe",
            Layer::OuterTorso,
            DEATH_ROBE_GRAPHIC,
            0,
        )?;
        Ok(corpse)
    }

    /// How fed `mobile` is, `0` to [`HUNGER_MAX`]; a mobile with no [`Hunger`] of its own is
    /// full.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn hunger_of(&self, mobile: Serial) -> Result<u8, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Hunger>(|h| h.0).unwrap_or(HUNGER_MAX))
    }

    /// How `mobile` is hidden, or `None` when it is in plain sight.
    #[must_use]
    pub fn hidden(&self, mobile: Serial) -> Option<Hidden> {
        let id = self.require_mobile(mobile).ok()?;
        let view = self.world.entity_from_id(id);
        if !view.owns(Hidden::id()) {
            return None;
        }
        view.try_get::<&Hidden>(|h| *h)
    }

    /// Hides `mobile` from sight, able to take `stealth_steps` steps before it shows itself.
    /// Returns whether anything changed.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn hide(&mut self, mobile: Serial, stealth_steps: u16) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let hidden = Hidden { stealth_steps };
        if self.hidden(mobile) == Some(hidden) {
            return Ok(false);
        }
        self.set_component(mobile, id, SnapshotComponent::Hidden(hidden));
        Ok(true)
    }

    /// Brings `mobile` back into plain sight. Returns whether it was hidden.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn reveal(&mut self, mobile: Serial) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.hidden(mobile).is_none() {
            return Ok(false);
        }
        self.remove_component(mobile, id, ComponentKind::Hidden);
        Ok(true)
    }

    /// Sets how fed `mobile` is, capped at [`HUNGER_MAX`] (eating, or hunger growing with
    /// time). Returns whether it changed.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn set_hunger(&mut self, mobile: Serial, hunger: u8) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let hunger = hunger.min(HUNGER_MAX);
        if self.hunger_of(mobile)? == hunger {
            return Ok(false);
        }
        self.set_component(mobile, id, SnapshotComponent::Hunger(Hunger(hunger)));
        Ok(true)
    }

    /// How strong the poison in `mobile` is, `0` (Lesser) to [`POISON_LEVEL_MAX`] (Lethal), or
    /// `None` when it is not poisoned or not a mobile.
    #[must_use]
    pub fn poison_of(&self, mobile: Serial) -> Option<u8> {
        let id = self.require_mobile(mobile).ok()?;
        let view = self.world.entity_from_id(id);
        if !view.owns(Poisoned::id()) {
            return None;
        }
        view.try_get::<&Poisoned>(|p| p.level)
    }

    /// Poisons `mobile` at `level`, capped at [`POISON_LEVEL_MAX`], in place of any poison it
    /// had. Returns whether anything changed. Which poison may replace which is the shard's
    /// rule (basic parity front 12).
    ///
    /// # Errors
    /// [`EcsrError::Dead`] for a ghost, or an error if `mobile` is not a mobile.
    pub fn poison(&mut self, mobile: Serial, level: u8) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let level = level.min(POISON_LEVEL_MAX);
        if self.poison_of(mobile) == Some(level) {
            return Ok(false);
        }
        self.set_component(mobile, id, SnapshotComponent::Poisoned(Poisoned { level }));
        Ok(true)
    }

    /// Takes the poison out of `mobile`. Returns whether it was poisoned.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn cure(&mut self, mobile: Serial) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.poison_of(mobile).is_none() {
            return Ok(false);
        }
        self.remove_component(mobile, id, ComponentKind::Poisoned);
        Ok(true)
    }

    /// Every poisoned mobile, by serial: what the poison planner starts from after a restart.
    #[must_use]
    pub fn poisoned(&self) -> Vec<Serial> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &Poisoned)>()
            .with(MobileTag::id())
            .build()
            .each(|(serial, _)| out.push(serial.0));
        out.sort_unstable();
        out
    }

    /// The living body and hue a ghost keeps, or `None` for the living.
    #[must_use]
    pub fn dead(&self, mobile: Serial) -> Option<Dead> {
        let id = self.by_serial.get(&mobile).copied()?;
        self.world.entity_from_id(id).try_get::<&Dead>(|d| *d)
    }

    /// Brings a ghost back to life (RFC-0023 §6): its living body and hue come back from
    /// [`Dead`] and its hits are set to `hits`, capped at its maximum and at least 1. The death
    /// robe stays on.
    ///
    /// # Errors
    /// [`EcsrError::NotDead`] for a living mobile, or an error if `mobile` is not a mobile.
    pub fn resurrect(&mut self, mobile: Serial, hits: u16) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let dead = self.dead(mobile).ok_or(EcsrError::NotDead(mobile))?;
        self.set_body(mobile, dead.body, dead.hue)?;
        self.remove_component(mobile, id, ComponentKind::Dead);
        self.set_hits(mobile, hits.max(1))?;
        Ok(())
    }

    /// Despawns a corpse and everything in it, in serial order (RFC-0023 §6).
    ///
    /// # Errors
    /// [`EcsrError::NotACorpse`] for any other item, or an error if `item` is not an item.
    pub fn decay_corpse(&mut self, item: Serial) -> Result<(), EcsrError> {
        if self.item_graphic(item)? != CORPSE_GRAPHIC {
            return Err(EcsrError::NotACorpse(item));
        }
        self.despawn_with_contents(item)
    }

    /// Every corpse in the world, by serial.
    #[must_use]
    pub fn corpses(&self) -> Vec<Serial> {
        let mut corpses = Vec::new();
        self.world
            .query::<(&SerialComponent, &Body)>()
            .with(ItemTag::id())
            .build()
            .each(|(serial, body)| {
                if body.0 == CORPSE_GRAPHIC {
                    corpses.push(serial.0);
                }
            });
        corpses.sort_unstable();
        corpses
    }

    /// Every mobile with a pool (hits, stamina or mana) below its max, sorted by serial: what
    /// regeneration starts from after a restart (RFC-0023 §7).
    #[must_use]
    pub fn wearied(&self) -> Vec<Serial> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &Vitals)>()
            .with(MobileTag::id())
            .build()
            .each(|(serial, vitals)| {
                if vitals.hits < vitals.hits_max
                    || vitals.stam < vitals.stam_max
                    || vitals.mana < vitals.mana_max
                {
                    out.push(serial.0);
                }
            });
        out.sort_unstable();
        out
    }

    /// Sets the notoriety a mobile is shown with (yellow for a person the shard plays).
    ///
    /// # Errors
    ///
    /// Returns an error if `serial` is not a mobile in this world.
    pub fn set_notoriety(&mut self, serial: Serial, notoriety: Notoriety) -> Result<(), EcsrError> {
        let id = self.require_mobile(serial)?;
        let mut war = self
            .world
            .entity_from_id(id)
            .try_get::<&WarMode>(|w| *w)
            .unwrap_or_default();
        war.notoriety = notoriety;
        self.set_component(serial, id, SnapshotComponent::WarMode(war));
        Ok(())
    }

    /// `player` trades with a vendor (RFC-0026 §4, §6): the `taken` units leave its stacks (a
    /// stack taken whole is gone) and each of `given` becomes a new stack in `into`. A player
    /// gives gold and gets given; a seller gives given and gets gold. Every stack taken and
    /// `into` must be worn by the player or inside what it wears, bank box included. Nothing
    /// changes unless all of it can be done. Returns the new stacks.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost player, [`EcsrError::NotCarried`] for a stack or
    /// container it does not carry, [`EcsrError::TooFewUnits`] for a stack asked more than it
    /// holds (or taken twice), [`EcsrError::ZeroAmount`] for nothing taken or given,
    /// [`EcsrError::NotAnItemType`] for a new stack no item type names, and the lookup errors.
    pub fn vendor_exchange(
        &mut self,
        player: Serial,
        vendor: Serial,
        taken: &[UnitsTaken],
        into: Serial,
        given: &[NewStack],
    ) -> Result<Vec<Serial>, EcsrError> {
        self.require_mobile(player)?;
        self.require_mobile(vendor)?;
        if self.dead(player).is_some() {
            return Err(EcsrError::Dead(player));
        }
        let carried = |world: &Self, item: Serial| match world.item_root(item)? {
            ItemRoot::Worn { mobile, .. } if mobile == player => Ok(()),
            _ => Err(EcsrError::NotCarried {
                mobile: player,
                item,
            }),
        };
        carried(self, into)?;
        for (i, taking) in taken.iter().enumerate() {
            carried(self, taking.pile)?;
            let owed: u32 = taken[..=i]
                .iter()
                .filter(|p| p.pile == taking.pile)
                .map(|p| u32::from(p.amount))
                .sum();
            if taking.amount == 0 {
                return Err(EcsrError::ZeroAmount);
            }
            if owed > u32::from(self.item_stack(taking.pile)?.amount) {
                return Err(EcsrError::TooFewUnits {
                    item: taking.pile,
                    amount: taking.amount,
                });
            }
        }
        for stack in given {
            if !self.is_spawnable_item(&stack.item_type) {
                return Err(EcsrError::NotAnItemType(stack.item_type.clone()));
            }
            if stack.amount == 0 {
                return Err(EcsrError::ZeroAmount);
            }
        }
        for taking in taken {
            let id = self.require_item(taking.pile)?;
            let left = self.item_stack(taking.pile)?.amount - taking.amount;
            if left == 0 {
                self.despawn(taking.pile)?;
            } else {
                self.set_amount(taking.pile, id, left);
            }
        }
        given
            .iter()
            .map(|stack| self.spawn_item_in(&stack.item_type, into, stack.at, stack.amount, None))
            .collect()
    }

    /// Checks that `owner` carries every pile of `taken` and that each holds the units taken
    /// from it, counting a pile named twice once for both.
    fn check_units(&self, owner: Serial, taken: &[(Serial, u16)]) -> Result<(), EcsrError> {
        for (i, &(pile, amount)) in taken.iter().enumerate() {
            match self.item_root(pile)? {
                ItemRoot::Worn { mobile, .. } if mobile == owner => {}
                _ => {
                    return Err(EcsrError::NotCarried {
                        mobile: owner,
                        item: pile,
                    });
                }
            }
            if amount == 0 {
                return Err(EcsrError::ZeroAmount);
            }
            let owed: u32 = taken[..=i]
                .iter()
                .filter(|(p, _)| *p == pile)
                .map(|(_, n)| u32::from(*n))
                .sum();
            if owed > u32::from(self.item_stack(pile)?.amount) {
                return Err(EcsrError::TooFewUnits { item: pile, amount });
            }
        }
        Ok(())
    }

    /// Takes the units [`Self::check_units`] checked; a pile taken whole is gone.
    fn take_units(&mut self, taken: &[(Serial, u16)]) -> Result<(), EcsrError> {
        for &(pile, amount) in taken {
            let id = self.require_item(pile)?;
            let left = self.item_stack(pile)?.amount - amount;
            if left == 0 {
                self.despawn(pile)?;
            } else {
                self.set_amount(pile, id, left);
            }
        }
        Ok(())
    }

    /// `mobile` crafts (RFC-0028 §3): `used` units leave its piles (a pile used up whole is
    /// gone) and `made`, when given, goes into a container it carries: joining the stack it
    /// names, as [`Self::gather`] does, or as a new stack. Every pile, the container and the
    /// stack must be worn by the crafter or inside what it wears. Nothing changes unless all
    /// of it can be done. Returns the stack made or joined.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost, [`EcsrError::NotCarried`] for a pile, container or
    /// stack it does not carry, [`EcsrError::TooFewUnits`] for a pile used past what it holds,
    /// [`EcsrError::ZeroAmount`] for an empty use, [`EcsrError::NotAnItemType`] for an item
    /// no type names, [`EcsrError::NotStackable`] for a stack the units cannot join (or one
    /// that is also used), and the lookup errors.
    pub fn craft(
        &mut self,
        mobile: Serial,
        used: &[UnitsTaken],
        made: Option<&ItemMade>,
    ) -> Result<Option<Serial>, EcsrError> {
        self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let taken: Vec<(Serial, u16)> = used.iter().map(|u| (u.pile, u.amount)).collect();
        self.check_units(mobile, &taken)?;
        let joined = made
            .map(|made| {
                self.check_units_made(mobile, &made.item_type, made.amount, made.into, made.joins)
                    .map(|total| made.joins.zip(total))
            })
            .transpose()?;
        if let (Some(made), Some(Some((stack, _)))) = (made, joined) {
            // A stack that is also used up would be gone before the units join it.
            if taken.iter().any(|&(pile, _)| pile == stack) {
                return Err(EcsrError::NotStackable {
                    item: made.into,
                    stack,
                });
            }
        }
        self.take_units(&taken)?;
        made.zip(joined)
            .map(|(made, joined)| {
                self.put_units_made(&made.item_type, made.amount, made.into, joined, made.at)
            })
            .transpose()
    }

    /// `mobile` gathers `amount` units of `item_type` into `into`, a container it carries
    /// (gathering, RFC-0028 §2): they join `joins`, a stack of the same type and hue directly
    /// inside a container the mobile carries, when one is given; otherwise they make a new
    /// stack at `at` in `into`. The shard picked the stack and the spot, so a replay neither
    /// looks nor rolls. Returns the stack the units are in.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost, [`EcsrError::NotCarried`] for a container or stack it
    /// does not carry, [`EcsrError::ZeroAmount`], [`EcsrError::NotAnItemType`] for a type that
    /// names no item type, [`EcsrError::NotStackable`] for a stack of another type or hue or
    /// one that would grow past [`MAX_STACK`], and the lookup errors, all before anything
    /// changes.
    pub fn gather(
        &mut self,
        mobile: Serial,
        item_type: &str,
        amount: u16,
        into: Serial,
        joins: Option<Serial>,
        at: Point3D,
    ) -> Result<Serial, EcsrError> {
        self.require_mobile(mobile)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        let total = self.check_units_made(mobile, item_type, amount, into, joins)?;
        self.put_units_made(item_type, amount, into, joins.zip(total), at)
    }

    /// Checks that `amount` units of `item_type` can go into `into`, a container `mobile`
    /// carries, joining `joins` when given: a carried stack of the same type and plain hue,
    /// directly in a container, with room. Returns the stack's new amount when it joins one.
    fn check_units_made(
        &self,
        mobile: Serial,
        item_type: &str,
        amount: u16,
        into: Serial,
        joins: Option<Serial>,
    ) -> Result<Option<u16>, EcsrError> {
        if amount == 0 {
            return Err(EcsrError::ZeroAmount);
        }
        if !self.is_spawnable_item(item_type) {
            return Err(EcsrError::NotAnItemType(item_type.to_string()));
        }
        let carried = |world: &Self, item: Serial| match world.item_root(item)? {
            ItemRoot::Worn { mobile: wearer, .. } if wearer == mobile => Ok(()),
            _ => Err(EcsrError::NotCarried { mobile, item }),
        };
        carried(self, into)?;
        let Some(stack) = joins else {
            return Ok(None);
        };
        carried(self, stack)?;
        let mismatch = EcsrError::NotStackable { item: into, stack };
        let pile = self.item_stack(stack)?;
        let type_hue = self.prefabs.get(item_type).map_or(0, |&id| {
            self.world
                .entity_from_id(id)
                .try_get::<&Hue>(|h| h.0)
                .unwrap_or(0)
        });
        if pile.item_type.as_deref() != Some(item_type)
            || pile.hue != type_hue
            || self.contained_item(stack).is_err()
        {
            return Err(mismatch);
        }
        let total = u32::from(pile.amount) + u32::from(amount);
        u16::try_from(total)
            .ok()
            .filter(|&total| total <= MAX_STACK)
            .map(Some)
            .ok_or(mismatch)
    }

    /// Puts what [`Self::check_units_made`] checked: the stack and its new amount, or a new
    /// stack at `at`. Returns the stack.
    fn put_units_made(
        &mut self,
        item_type: &str,
        amount: u16,
        into: Serial,
        joined: Option<(Serial, u16)>,
        at: Point3D,
    ) -> Result<Serial, EcsrError> {
        match joined {
            Some((stack, total)) => {
                let id = self.require_item(stack)?;
                self.set_amount(stack, id, total);
                Ok(stack)
            }
            None => self.spawn_item_in(item_type, into, at, amount, None),
        }
    }

    /// Completes a secure trade (RFC-0030 §1): every item `first` gives goes into `second`'s
    /// pack and every item `second` gives goes into `first`'s, each keeping its spot. Both
    /// players must be alive, each pack worn by its player, and each item given carried by its
    /// giver and given once. Nothing changes unless all of it can be done.
    ///
    /// # Errors
    ///
    /// [`EcsrError::Dead`] for a ghost, [`EcsrError::NotCarried`] for a pack or an item its
    /// side does not carry (or an item given twice), and the lookup errors.
    pub fn trade(&mut self, first: &TradeSide, second: &TradeSide) -> Result<(), EcsrError> {
        let mut given = BTreeSet::new();
        for side in [first, second] {
            self.require_mobile(side.mobile)?;
            if self.dead(side.mobile).is_some() {
                return Err(EcsrError::Dead(side.mobile));
            }
            for (i, &item) in std::iter::once(&side.pack).chain(&side.gives).enumerate() {
                let carried = matches!(
                    self.item_root(item)?,
                    ItemRoot::Worn { mobile, .. } if mobile == side.mobile
                );
                let a_pack = item == first.pack || item == second.pack;
                if !carried || (i > 0 && (a_pack || !given.insert(item))) {
                    return Err(EcsrError::NotCarried {
                        mobile: side.mobile,
                        item,
                    });
                }
            }
        }
        for (giver, taker) in [(first, second), (second, first)] {
            for &item in &giver.gives {
                let spot = self.contained_item(item).ok().and_then(|held| held.pos);
                self.put_in_container_at(item, taker.pack, spot)?;
            }
        }
        Ok(())
    }

    /// Updates a mobile's war mode state.
    pub fn set_war_mode(&mut self, serial: Serial, active: bool) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        let mut war = self
            .world
            .entity_from_id(id)
            .try_get::<&WarMode>(|w| *w)
            .unwrap_or_default();
        war.active = active;
        self.set_component(serial, id, SnapshotComponent::WarMode(war));
        Ok(())
    }

    /// Moves or turns a mobile in `direction` following UO's turn-before-step rule.
    ///
    /// If the requested direction differs from current facing, the mobile turns in place
    /// without translating XY; if facing already matches, it steps 1 tile within facet bounds.
    /// Wire movement sequence tracking lives in `uo-world`, keeping `uo-ecsr` protocol-free.
    pub fn move_mobile(
        &mut self,
        serial: Serial,
        direction: Direction,
        running: bool,
    ) -> Result<MobileSnapshot, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);
        let (width, height) = facet.dimensions();

        let current_facing = view.try_get::<&Facing>(|f| *f).unwrap_or_default();
        let current_pos = view.try_get::<&Position>(|p| p.0).unwrap_or_default();

        let next_pos = if current_facing.direction == direction {
            current_pos.stepped(direction, width, height)
        } else {
            // UO classic rule: turning to a new facing does not translate XY on the turn step.
            current_pos
        };

        self.set_component(serial, id, SnapshotComponent::Position(Position(next_pos)));
        self.set_component(
            serial,
            id,
            SnapshotComponent::Facing(Facing { direction, running }),
        );
        self.sync_grid(serial, id);

        self.mobile_snapshot(serial)
    }

    /// Places `item` on the ground at `pos` in `facet`, detaching it from any container,
    /// equipment slot or cursor.
    pub fn place_item_on_ground(
        &mut self,
        item: Serial,
        facet: Facet,
        pos: Point3D,
    ) -> Result<(), EcsrError> {
        let item_id = self.require_item(item)?;
        let facet_id = self.facet_entity(facet, pos)?;
        self.detach(item, item_id);
        self.set_component(item, item_id, SnapshotComponent::Position(Position(pos)));
        self.relate(item, item_id, RelationKind::InFacet, facet_id);
        self.sync_grid(item, item_id);
        Ok(())
    }

    /// Moves a mobile to an exact tile (teleport, or a step whose Z was resolved by terrain).
    /// Facing is left untouched.
    pub fn set_mobile_position(
        &mut self,
        mobile: Serial,
        facet: Facet,
        pos: Point3D,
    ) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let facet_id = self.facet_entity(facet, pos)?;
        self.set_component(mobile, id, SnapshotComponent::Position(Position(pos)));
        self.relate(mobile, id, RelationKind::InFacet, facet_id);
        self.sync_grid(mobile, id);
        Ok(())
    }

    /// Spawns a new player character of `account` in `slot`, offline at `pos`: it is saved and
    /// logged like any mobile, and appears once [`Self::set_character_online`] brings it in.
    pub fn spawn_character(
        &mut self,
        account: u64,
        slot: u8,
        name: impl Into<String>,
        facet: Facet,
        pos: Point3D,
    ) -> Result<Serial, EcsrError> {
        let serial = self.spawn_mobile(name, Some("Human"), facet, pos, None)?;
        let id = self.lookup_id(serial)?;
        self.set_component(
            serial,
            id,
            SnapshotComponent::PlayerCharacter(PlayerCharacter {
                account,
                slot,
                online: false,
            }),
        );
        self.sync_grid(serial, id);
        Ok(serial)
    }

    /// Brings a player character into the world (`online`) or takes it out. Going offline
    /// first rolls back a drag in progress, so nothing stays on its cursor.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a player character.
    pub fn set_character_online(&mut self, mobile: Serial, online: bool) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let character = self
            .world
            .entity_from_id(id)
            .try_get::<&PlayerCharacter>(|c| *c)
            .ok_or(EcsrError::UnknownSerial(mobile))?;
        if !online && self.held_item(mobile).is_some() {
            self.rollback_held_item(mobile)?;
        }
        if character.online != online {
            self.set_component(
                mobile,
                id,
                SnapshotComponent::PlayerCharacter(PlayerCharacter {
                    online,
                    ..character
                }),
            );
            self.sync_grid(mobile, id);
        }
        Ok(())
    }

    /// The account binding of `mobile`, if it is a player character.
    #[must_use]
    pub fn player_character(&self, mobile: Serial) -> Option<PlayerCharacter> {
        let id = self.by_serial.get(&mobile).copied()?;
        self.world
            .entity_from_id(id)
            .try_get::<&PlayerCharacter>(|c| *c)
    }

    /// Every player character, sorted by serial.
    #[must_use]
    pub fn characters(&self) -> Vec<(Serial, PlayerCharacter)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &PlayerCharacter)>()
            .build()
            .each(|(serial, character)| out.push((serial.0, *character)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Makes `mobile` a creature the shard plays, wandering around `creature.home` (RFC-0019).
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_creature(&mut self, mobile: Serial, creature: Creature) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Creature(creature));
        Ok(())
    }

    /// The home and range of `mobile`, if it is a creature.
    #[must_use]
    pub fn creature(&self, mobile: Serial) -> Option<Creature> {
        let id = self.by_serial.get(&mobile).copied()?;
        self.world.entity_from_id(id).try_get::<&Creature>(|c| *c)
    }

    /// How many murders `mobile` was reported for (RFC-0027 §4): `0` for a mobile with none or
    /// for an unknown serial.
    #[must_use]
    pub fn murders(&self, mobile: Serial) -> u16 {
        self.by_serial.get(&mobile).copied().map_or(0, |id| {
            self.world
                .entity_from_id(id)
                .try_get::<&Murders>(|m| m.count)
                .unwrap_or(0)
        })
    }

    /// Counts one more murder against `mobile` (RFC-0027 §4) and returns its new count, which
    /// stops at `u16::MAX`.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn count_murder(&mut self, mobile: Serial) -> Result<u16, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let count = self.murders(mobile).saturating_add(1);
        self.set_component(mobile, id, SnapshotComponent::Murders(Murders { count }));
        Ok(count)
    }

    /// The master of the tamed creature `pet`, if it has one (RFC-0032 §1).
    #[must_use]
    pub fn controlled_by(&self, pet: Serial) -> Option<Serial> {
        let id = self.by_serial.get(&pet).copied()?;
        let target = self
            .world
            .entity_from_id(id)
            .target(ControlledBy::id(), 0)?;
        self.serial_of(target.id())
    }

    /// The standing order of the tamed creature `pet` (RFC-0032 §1).
    #[must_use]
    pub fn pet_order(&self, pet: Serial) -> Option<PetOrder> {
        let id = self.by_serial.get(&pet).copied()?;
        let view = self.world.entity_from_id(id);
        if !view.owns(PetOrder::id()) {
            return None;
        }
        view.try_get::<&PetOrder>(|o| *o)
    }

    /// Every tamed creature with its master, sorted by the creature's serial. Its cost follows
    /// the number of pets, not the number of mobiles.
    #[must_use]
    pub fn pets(&self) -> Vec<(Serial, Serial)> {
        let mut pets = Vec::new();
        self.world
            .query::<&SerialComponent>()
            .with((ControlledBy::id(), flecs::Wildcard::ID))
            .build()
            .each_entity(|entity, serial| pets.push((serial.0, entity.id())));
        let mut out: Vec<_> = pets
            .into_iter()
            .filter_map(|(serial, id)| {
                let master = self
                    .world
                    .entity_from_id(id)
                    .target(ControlledBy::id(), 0)?;
                Some((serial, self.serial_of(master.id())?))
            })
            .collect();
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The creatures `master` has tamed, sorted by serial.
    #[must_use]
    pub fn pets_of(&self, master: Serial) -> Vec<Serial> {
        self.pets()
            .into_iter()
            .filter(|(_, m)| *m == master)
            .map(|(pet, _)| pet)
            .collect()
    }

    /// Makes `master` the master of the creature `creature` (RFC-0032 §1): the exclusive
    /// `(ControlledBy, master)` pair, its fight dropped, and an order to follow its master.
    ///
    /// # Errors
    ///
    /// Returns an error if `creature` is not a living creature, if it already has a master, or
    /// if `master` is not a living mobile other than `creature`.
    pub fn tame(&mut self, creature: Serial, master: Serial) -> Result<(), EcsrError> {
        let id = self.require_mobile(creature)?;
        let master_id = self.require_mobile(master)?;
        if self.creature(creature).is_none() {
            return Err(EcsrError::NotACreature(creature));
        }
        if creature == master {
            return Err(EcsrError::SelfTarget(creature));
        }
        if self.dead(creature).is_some() {
            return Err(EcsrError::Dead(creature));
        }
        if self.dead(master).is_some() {
            return Err(EcsrError::Dead(master));
        }
        if self.controlled_by(creature).is_some() {
            return Err(EcsrError::AlreadyControlled(creature));
        }
        self.set_combatant(creature, None)?;
        self.relate(creature, id, RelationKind::ControlledBy, master_id);
        self.set_component(
            creature,
            id,
            SnapshotComponent::PetOrder(PetOrder::Follow(master)),
        );
        Ok(())
    }

    /// Turns the tamed creature `pet` wild again (RFC-0032 §3): its master and order are
    /// dropped, and so is its fight.
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a mobile or has no master.
    pub fn release_pet(&mut self, pet: Serial) -> Result<(), EcsrError> {
        let id = self.require_mobile(pet)?;
        if self.controlled_by(pet).is_none() {
            return Err(EcsrError::NotAPet(pet));
        }
        if self.ridden_by(pet).is_some() {
            return Err(EcsrError::AlreadyMounted(pet));
        }
        self.set_combatant(pet, None)?;
        self.unrelate_all(pet, id, RelationKind::ControlledBy);
        self.remove_component(pet, id, ComponentKind::PetOrder);
        Ok(())
    }

    /// Gives the tamed creature `pet` a new standing order (RFC-0032 §3). Returns whether it
    /// changed.
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a mobile or has no master.
    pub fn set_pet_order(&mut self, pet: Serial, order: PetOrder) -> Result<bool, EcsrError> {
        let id = self.require_mobile(pet)?;
        if self.controlled_by(pet).is_none() {
            return Err(EcsrError::NotAPet(pet));
        }
        if self.pet_order(pet) == Some(order) {
            return Ok(false);
        }
        self.set_component(pet, id, SnapshotComponent::PetOrder(order));
        Ok(true)
    }

    /// `master` orders its pet `pet` (RFC-0032 §3): the order is stored, an attack order also
    /// sets the pet's combatant, and stop drops its fight.
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a pet of `master`, if either is dead, or if the attack
    /// target is the pet itself, its master, or not a living mobile.
    pub fn order_pet(
        &mut self,
        master: Serial,
        pet: Serial,
        order: PetOrder,
    ) -> Result<(), EcsrError> {
        self.require_mobile(master)?;
        self.require_mobile(pet)?;
        if self.controlled_by(pet) != Some(master) {
            return Err(EcsrError::NotTheMaster { pet, master });
        }
        if self.dead(master).is_some() {
            return Err(EcsrError::Dead(master));
        }
        if self.dead(pet).is_some() {
            return Err(EcsrError::Dead(pet));
        }
        if self.ridden_by(pet).is_some() {
            return Err(EcsrError::AlreadyMounted(pet));
        }
        match order {
            PetOrder::Attack(target) => {
                if target == master {
                    return Err(EcsrError::SelfTarget(master));
                }
                if self.dead(target).is_some() {
                    return Err(EcsrError::Dead(target));
                }
                self.set_combatant(pet, Some(target))?;
            }
            PetOrder::Stop => self.set_combatant(pet, None)?,
            PetOrder::Follow(target) => {
                self.require_mobile(target)?;
            }
            PetOrder::Guard | PetOrder::Stay => {}
        }
        self.set_pet_order(pet, order)?;
        Ok(())
    }

    /// `master` lets its pet `pet` go wild again (RFC-0032 §3).
    ///
    /// # Errors
    ///
    /// Returns an error if `pet` is not a pet of `master`.
    pub fn release_pet_of(&mut self, master: Serial, pet: Serial) -> Result<(), EcsrError> {
        self.require_mobile(master)?;
        self.require_mobile(pet)?;
        if self.controlled_by(pet) != Some(master) {
            return Err(EcsrError::NotTheMaster { pet, master });
        }
        self.release_pet(pet)
    }

    /// Who rides `mount`, if anyone (RFC-0032 §4).
    #[must_use]
    pub fn ridden_by(&self, mount: Serial) -> Option<Serial> {
        let id = self.lookup_id(mount).ok()?;
        let rider = self.world.entity_from_id(id).target(RiddenBy::id(), 0)?;
        self.serial_of(rider.id())
    }

    /// The mount `rider` rides, if any (RFC-0032 §4).
    #[must_use]
    pub fn mount_of(&self, rider: Serial) -> Option<Serial> {
        self.pets_of(rider)
            .into_iter()
            .find(|&pet| self.ridden_by(pet) == Some(rider))
    }

    /// `rider` mounts its pet `mount` (RFC-0032 §4): the exclusive `(RiddenBy, rider)` pair takes
    /// the mount out of the spatial grid and out of any fight, and the rider wears an item on
    /// [`Layer::Mount`] with the mount's name, hue and [`mount_item`] graphic. Returns that item.
    ///
    /// # Errors
    ///
    /// Returns an error if `mount` is not a living pet of the living `rider` that can be
    /// ridden, or if either already rides or is ridden.
    pub fn mount(&mut self, rider: Serial, mount: Serial) -> Result<Serial, EcsrError> {
        self.require_mobile(rider)?;
        let id = self.require_mobile(mount)?;
        if self.controlled_by(mount) != Some(rider) {
            return Err(EcsrError::NotTheMaster {
                pet: mount,
                master: rider,
            });
        }
        for side in [rider, mount] {
            if self.dead(side).is_some() {
                return Err(EcsrError::Dead(side));
            }
        }
        if self.ridden_by(mount).is_some() || self.ridden_by(rider).is_some() {
            return Err(EcsrError::AlreadyMounted(mount));
        }
        if self.mount_of(rider).is_some()
            || self
                .equipped_items(rider)?
                .iter()
                .any(|&(_, layer)| layer == Layer::Mount)
        {
            return Err(EcsrError::AlreadyMounted(rider));
        }
        let it = self.mobile_snapshot(mount)?;
        let graphic = mount_item(it.body).ok_or(EcsrError::NotMountable(mount))?;
        for (attacker, defender) in self.combatants() {
            if attacker == mount || defender == mount {
                self.set_combatant(attacker, None)?;
            }
        }
        let item = self.spawn_worn(rider, it.name, Layer::Mount, graphic, it.hue)?;
        let rider_id = self.lookup_id(rider)?;
        self.relate(mount, id, RelationKind::RiddenBy, rider_id);
        self.sync_grid(mount, id);
        Ok(item)
    }

    /// `rider` gets off its mount (RFC-0032 §4): the mount item goes, the pair is dropped and
    /// the mount stands on the rider's tile, facing its way. Returns the mount.
    ///
    /// # Errors
    ///
    /// Returns an error if `rider` is not a mobile or rides nothing.
    pub fn dismount(&mut self, rider: Serial) -> Result<Serial, EcsrError> {
        let me = self.mobile_snapshot(rider)?;
        let mount = self.mount_of(rider).ok_or(EcsrError::NotRiding(rider))?;
        let id = self.lookup_id(mount)?;
        let worn: Vec<Serial> = self
            .equipped_items(rider)?
            .into_iter()
            .filter(|&(_, layer)| layer == Layer::Mount)
            .map(|(item, _)| item)
            .collect();
        for item in worn {
            self.despawn_with_contents(item)?;
        }
        self.unrelate_all(mount, id, RelationKind::RiddenBy);
        self.set_component(
            mount,
            id,
            SnapshotComponent::Facing(Facing {
                direction: me.direction,
                running: false,
            }),
        );
        self.set_mobile_position(mount, me.facet, me.pos)?;
        Ok(mount)
    }

    /// Despawns the creature `mobile` with everything it wears, contents first, in serial
    /// order (RFC-0027 §7: a guard whose work is done).
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a creature in this world.
    pub fn despawn_creature(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        self.require_mobile(mobile)?;
        if self.creature(mobile).is_none() {
            return Err(EcsrError::NotACreature(mobile));
        }
        self.despawn_with_worn(mobile)
    }

    /// Every creature, sorted by serial.
    #[must_use]
    pub fn creatures(&self) -> Vec<(Serial, Creature)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &Creature)>()
            .build()
            .each(|(serial, creature)| out.push((serial.0, *creature)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The characters of `account` as `(slot, serial)`, sorted by slot then serial.
    #[must_use]
    pub fn characters_of(&self, account: u64) -> Vec<(u8, Serial)> {
        let mut out: Vec<(u8, Serial)> = self
            .characters()
            .into_iter()
            .filter(|(_, c)| c.account == account)
            .map(|(serial, c)| (c.slot, serial))
            .collect();
        out.sort_unstable();
        out
    }

    /// The item on `mobile`'s cursor, if any.
    #[must_use]
    pub fn held_item(&self, mobile: Serial) -> Option<Serial> {
        let mobile_id = self.by_serial.get(&mobile).copied()?;
        let mut held = None;
        self.world
            .query::<&SerialComponent>()
            .with((HeldBy::id(), mobile_id))
            .build()
            .each(|s| held = Some(s.0));
        held
    }

    /// Where a held item came from, if it is on a cursor.
    pub fn lift_origin(&self, item: Serial) -> Result<Option<LiftOrigin>, EcsrError> {
        let id = self.lookup_id(item)?;
        Ok(self.world.entity_from_id(id).try_get::<&LiftOrigin>(|o| *o))
    }

    /// Lifts `item` onto `mobile`'s cursor (client `0x07`).
    ///
    /// The item leaves the ground, its container or its wearer, gains the exclusive
    /// `(HeldBy, mobile)` pair and remembers its [`LiftOrigin`] so the drag can be rolled back.
    /// Nothing changes when the lift is refused.
    pub fn lift_item(&mut self, mobile: Serial, item: Serial) -> Result<LiftOrigin, EcsrError> {
        self.lift_part(mobile, item, None).map(|(origin, _)| origin)
    }

    /// Lifts `amount` units of the stack `item` (RFC-0025 §1): with fewer units than the stack
    /// holds, `item` keeps its serial and goes on the cursor with `amount` units, and a new item
    /// of the same type and hue with the rest stays where the stack was (as ModernUO's
    /// `LiftItemDupe`, so the client's cursor keeps the serial it asked for). `None`, zero, or
    /// at least the whole stack lifts it all, like [`Self::lift_item`]. A worn item is never
    /// split. Returns where the item came from and the item left behind, if it was split.
    pub fn lift_part(
        &mut self,
        mobile: Serial,
        item: Serial,
        amount: Option<u16>,
    ) -> Result<(LiftOrigin, Option<Serial>), EcsrError> {
        let mobile_id = self.require_mobile(mobile)?;
        let item_id = self.require_item(item)?;
        if self.dead(mobile).is_some() {
            return Err(EcsrError::Dead(mobile));
        }
        if let Some(held) = self.held_item(mobile) {
            return Err(EcsrError::AlreadyHolding { mobile, held });
        }
        let view = self.world.entity_from_id(item_id);
        if view.has(TerrainMark::id())
            || (view.owns(Body::id()) && view.try_get::<&Body>(|b| b.0) == Some(CORPSE_GRAPHIC))
        {
            return Err(EcsrError::NotLiftable(item));
        }
        if view.has((HeldBy::id(), flecs::Wildcard::id())) {
            return Err(EcsrError::ItemAlreadyHeld(item));
        }
        let origin = if let Some(container) = view.target(ContainedIn::id(), 0) {
            LiftOrigin::Container {
                container: self
                    .serial_of(container.id())
                    .ok_or(EcsrError::NotLiftable(item))?,
            }
        } else if let Some(wearer) = view.target(EquippedBy::id(), 0) {
            let layer = view
                .try_get::<&EquipSlot>(|slot| slot.0)
                .ok_or(EcsrError::NotLiftable(item))?;
            LiftOrigin::Equipped {
                mobile: self
                    .serial_of(wearer.id())
                    .ok_or(EcsrError::NotLiftable(item))?,
                layer,
            }
        } else if let Some(pos) = view.try_get::<&Position>(|p| p.0) {
            LiftOrigin::Ground { pos }
        } else {
            return Err(EcsrError::NotLiftable(item));
        };

        let units = view.try_get::<&Amount>(|a| a.0).unwrap_or(1);
        let left = match (amount, origin) {
            (_, LiftOrigin::Equipped { .. }) | (None | Some(0), _) => 0,
            (Some(lifted), _) => units.saturating_sub(lifted),
        };
        let remainder = if left > 0 {
            let remainder = self.split_off(item, item_id, origin, left)?;
            self.set_amount(item, item_id, units - left);
            Some(remainder)
        } else {
            None
        };

        // The ground facet stays on the item through `(InFacet, _)` so a rollback can use it.
        self.unrelate_all(item, item_id, RelationKind::ContainedIn);
        self.unrelate_all(item, item_id, RelationKind::EquippedBy);
        self.remove_component(item, item_id, ComponentKind::EquipSlot);
        self.remove_component(item, item_id, ComponentKind::Position);
        self.relate(item, item_id, RelationKind::HeldBy, mobile_id);
        self.set_component(item, item_id, SnapshotComponent::LiftOrigin(origin));
        self.sync_grid(item, item_id);
        Ok((origin, remainder))
    }

    /// Drops the held `item` on the ground (client `0x08` with serial `0xFFFFFFFF` target).
    /// On error the item stays on the cursor; call [`Self::rollback_held_item`] to bounce it.
    pub fn drop_item_on_ground(
        &mut self,
        mobile: Serial,
        item: Serial,
        facet: Facet,
        pos: Point3D,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        self.place_item_on_ground(item, facet, pos)
    }

    /// Drops the held `item` into `container`, at `pos` in its gump when given. Cycles are
    /// refused and the item stays held.
    pub fn drop_item_in_container(
        &mut self,
        mobile: Serial,
        item: Serial,
        container: Serial,
        pos: Option<Point3D>,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        self.put_in_container_at(item, container, pos)
    }

    /// Equips the held `item` on `wearer` at `layer` (client `0x13`). An occupied layer is
    /// refused and the item stays held.
    pub fn drop_item_equip(
        &mut self,
        mobile: Serial,
        item: Serial,
        wearer: Serial,
        layer: Layer,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        self.require_mobile(wearer)?;
        if self
            .equipped_items(wearer)?
            .iter()
            .any(|&(_, taken)| taken == layer)
        {
            return Err(EcsrError::LayerOccupied {
                mobile: wearer,
                layer,
            });
        }
        self.equip_item(item, wearer, layer)
    }

    /// Drops the held `item` onto the stack `stack` (RFC-0025 §1): the stack takes its units and
    /// the held item is despawned. Both must be instances of the same item type with the same
    /// hue, hold at most [`MAX_STACK`] units together, and `stack` must not be on a cursor.
    /// On error the item stays on the cursor.
    pub fn drop_item_on_stack(
        &mut self,
        mobile: Serial,
        item: Serial,
        stack: Serial,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        let stack_id = self.require_item(stack)?;
        let item_id = self.require_item(item)?;
        let mismatch = EcsrError::NotStackable { item, stack };
        let held = self.world.entity_from_id(item_id);
        let target = self.world.entity_from_id(stack_id);
        if item == stack || target.has((HeldBy::id(), flecs::Wildcard::id())) {
            return Err(mismatch);
        }
        let item_type = self.prefab_name_of(held);
        if item_type.is_none() || item_type != self.prefab_name_of(target) {
            return Err(mismatch);
        }
        let hue = |view: EntityView<'_>| view.try_get::<&Hue>(|h| h.0).unwrap_or(0);
        if hue(held) != hue(target) {
            return Err(mismatch);
        }
        let units = |view: EntityView<'_>| u32::from(view.try_get::<&Amount>(|a| a.0).unwrap_or(1));
        let total = units(held) + units(target);
        let total = u16::try_from(total)
            .ok()
            .filter(|&total| total <= MAX_STACK)
            .ok_or(mismatch)?;
        self.set_amount(stack, stack_id, total);
        self.despawn(item)
    }

    /// Sets the units of a stack: one unit owns no `Amount` (RFC-0021 §2).
    fn set_amount(&mut self, serial: Serial, id: Entity, amount: u16) {
        if amount == 1 {
            self.remove_component(serial, id, ComponentKind::Amount);
        } else {
            self.set_component(serial, id, SnapshotComponent::Amount(Amount(amount)));
        }
    }

    /// Leaves a new item with `units` units of `item`'s type and hue where `item` lies (on the
    /// ground or in its container, at its spot), for a partial lift.
    fn split_off(
        &mut self,
        item: Serial,
        item_id: Entity,
        origin: LiftOrigin,
        units: u16,
    ) -> Result<Serial, EcsrError> {
        let view = self.world.entity_from_id(item_id);
        let prefab = self
            .prefab_name_of(view)
            .ok_or(EcsrError::NotLiftable(item))?;
        let own_hue = view
            .owns(Hue::id())
            .then(|| view.try_get::<&Hue>(|h| h.0))
            .flatten();
        let pos = view.try_get::<&Position>(|p| p.0);
        let place = match origin {
            LiftOrigin::Container { container } => Some(self.lookup_id(container)?),
            LiftOrigin::Ground { .. } => view.target(InFacet::id(), 0).map(|facet| facet.id()),
            LiftOrigin::Equipped { .. } => None,
        }
        .ok_or(EcsrError::NotLiftable(item))?;
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(&prefab));
        self.set_amount(serial, id, units);
        if let Some(hue) = own_hue {
            self.set_component(serial, id, SnapshotComponent::Hue(Hue(hue)));
        }
        if let Some(pos) = pos {
            self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        }
        let relation = if matches!(origin, LiftOrigin::Container { .. }) {
            RelationKind::ContainedIn
        } else {
            RelationKind::InFacet
        };
        self.relate(serial, id, relation, place);
        self.init_material_state_if_applicable(serial, id);
        self.sync_grid(serial, id);
        Ok(serial)
    }

    /// Puts the item on `mobile`'s cursor back where it was lifted from (`0x27` LiftReject,
    /// invalid drop, or disconnect). Returns the item, or `None` when nothing was held.
    ///
    /// If the origin is gone (container deleted, layer taken meanwhile), the item lands at the
    /// holder's feet instead, so a rollback never loses or duplicates an item.
    pub fn rollback_held_item(&mut self, mobile: Serial) -> Result<Option<Serial>, EcsrError> {
        let mobile_id = self.require_mobile(mobile)?;
        let Some(item) = self.held_item(mobile) else {
            return Ok(None);
        };
        let item_id = self.lookup_id(item)?;
        let origin = self
            .world
            .entity_from_id(item_id)
            .try_get::<&LiftOrigin>(|o| *o);
        let item_facet = self.facet_of_entity(item_id);

        let restored = match origin {
            Some(LiftOrigin::Container { container }) => {
                self.put_in_container(item, container).is_ok()
            }
            Some(LiftOrigin::Equipped {
                mobile: wearer,
                layer,
            }) => {
                let free = self
                    .equipped_items(wearer)
                    .is_ok_and(|worn| worn.iter().all(|&(_, taken)| taken != layer));
                free && self.equip_item(item, wearer, layer).is_ok()
            }
            Some(LiftOrigin::Ground { pos }) => {
                item_facet.is_some_and(|facet| self.place_item_on_ground(item, facet, pos).is_ok())
            }
            None => false,
        };
        if !restored {
            let holder = self.world.entity_from_id(mobile_id);
            let pos = holder.try_get::<&Position>(|p| p.0).unwrap_or_default();
            let facet = self.facet_of_entity(mobile_id).unwrap_or(Facet::Felucca);
            self.place_item_on_ground(item, facet, pos)?;
        }
        Ok(Some(item))
    }

    /// Every answer the read queries give, as text, in a fixed order: each prefab, each entity
    /// (with its factions and whom it is hostile to), the characters by account, the creatures
    /// and the size of the spatial grid. Two worlds with the same view read the same to game
    /// code, which a snapshot alone does not show (what an instance shares from its prefab, or
    /// what the grid indexes). Tests compare a live world with a restored or replayed one with it.
    #[must_use]
    pub fn query_view(&self) -> String {
        use core::fmt::Write as _;
        let snapshot = self.snapshot();
        let mut out = String::new();
        for prefab in &snapshot.prefabs {
            let _ = writeln!(
                out,
                "prefab {} {:?} item_type={}",
                prefab.name,
                self.prefab_definition(&prefab.name),
                self.is_item_type(&prefab.name)
            );
        }
        for entity in &snapshot.entities {
            let s = entity.serial;
            let _ = writeln!(
                out,
                "{s} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                self.mobile_snapshot(s),
                self.ground_item(s),
                self.contained_item(s),
                self.item_root(s),
                self.stats_of(s),
                self.vitals_of(s),
                self.hunger_of(s),
                self.hidden(s),
                self.poison_of(s),
                self.skills_of(s).map(|skills| skills.0.to_vec()),
                self.worn_items(s),
                self.equipped_items(s),
                self.items_in_container(s),
                self.held_item(s),
                self.lift_origin(s),
                self.player_character(s),
                self.creature(s),
                self.grid.entry_of(s),
            );
            let factions: Vec<&String> = snapshot
                .factions
                .iter()
                .filter(|faction| self.is_member_of(s, faction).unwrap_or(false))
                .collect();
            let hostile: Vec<Serial> = snapshot
                .entities
                .iter()
                .map(|other| other.serial)
                .filter(|&other| self.are_hostile(s, other).unwrap_or(false))
                .collect();
            let _ = writeln!(out, "{s} member_of={factions:?} hostile_to={hostile:?}");
        }
        let characters = self.characters();
        let _ = writeln!(out, "characters {characters:?}");
        let mut accounts: Vec<u64> = characters.iter().map(|(_, c)| c.account).collect();
        accounts.sort_unstable();
        accounts.dedup();
        for account in accounts {
            let _ = writeln!(out, "account {account} {:?}", self.characters_of(account));
        }
        let _ = writeln!(out, "creatures {:?}", self.creatures());
        let _ = writeln!(out, "grid {} entries", self.grid.len());
        out
    }

    /// Destroys a physical item entity, despawning it from the world and cleaning up all
    /// relationships pointing to or from it (such as `BackedBy`, `IssuedBy`, `ContainedIn`,
    /// `EquippedBy`, `HeldBy`), emitting `Fact::Despawn`.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] or [`EcsrError::NotAnItem`] if `item` is not a live item.
    pub fn destroy_item(&mut self, item: Serial) -> Result<(), EcsrError> {
        self.require_item(item)?;
        self.despawn(item)
    }

    /// Equips `item` onto `wearer` at `layer` on behalf of `mobile`.
    ///
    /// If `mobile` currently holds `item` on its cursor, performs [`Self::drop_item_equip`];
    /// otherwise validates that `mobile` and `wearer` are mobiles, `item` is not held by
    /// anyone else, and `layer` is free on `wearer`, then equips it.
    pub fn equip_item_as(
        &mut self,
        mobile: Serial,
        item: Serial,
        wearer: Serial,
        layer: Layer,
    ) -> Result<(), EcsrError> {
        if self.held_item(mobile) == Some(item) {
            return self.drop_item_equip(mobile, item, wearer, layer);
        }
        self.require_mobile(mobile)?;
        let item_id = self.require_item(item)?;
        self.require_mobile(wearer)?;
        if self
            .world
            .entity_from_id(item_id)
            .has((HeldBy::id(), flecs::Wildcard::id()))
        {
            return Err(EcsrError::ItemAlreadyHeld(item));
        }
        if self
            .equipped_items(wearer)?
            .iter()
            .any(|&(_, taken)| taken == layer)
        {
            return Err(EcsrError::LayerOccupied {
                mobile: wearer,
                layer,
            });
        }
        self.equip_item(item, wearer, layer)
    }

    /// Issues an authentic (initially unsealed) physical claim document in the world.
    ///
    /// Links `(document, IssuedBy, issuer)` and `(claim.subject, BackedBy, document)` and
    /// places the document at `placement`. Validates everything before mutating.
    pub fn issue_document(
        &mut self,
        issuer: Serial,
        prefab: Option<&str>,
        name: impl Into<String>,
        mut claim: ClaimRecord,
        placement: DocumentPlacement,
    ) -> Result<Serial, EcsrError> {
        let issuer_id = self.lookup_id(issuer)?;
        let subject_id = self.lookup_id(claim.subject)?;
        self.lookup_id(claim.beneficiary)?;
        self.validate_document_args(prefab, placement)?;

        claim.revoked = false;
        let doc = self.serials.alloc_item()?;
        let doc_id = self.spawn_entity(doc, false, prefab);
        self.set_component(doc, doc_id, SnapshotComponent::Name(Name(name.into())));
        self.init_material_state_if_applicable(doc, doc_id);
        self.set_component(doc, doc_id, SnapshotComponent::ClaimRecord(claim.clone()));
        self.relate(doc, doc_id, RelationKind::IssuedBy, issuer_id);
        self.relate(claim.subject, subject_id, RelationKind::BackedBy, doc_id);
        self.apply_document_placement(doc, doc_id, placement)?;
        Ok(doc)
    }

    /// Strikes an authentic intact [`AuthoritySeal`] from `issuer` onto `document` and updates
    /// `(document, IssuedBy, issuer)`.
    pub fn seal_document(&mut self, issuer: Serial, document: Serial) -> Result<(), EcsrError> {
        let issuer_id = self.lookup_id(issuer)?;
        let doc_id = self.require_item(document)?;
        self.set_component(
            document,
            doc_id,
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                issuer,
                intact: true,
                forged_quality: None,
            }),
        );
        self.relate(document, doc_id, RelationKind::IssuedBy, issuer_id);
        Ok(())
    }

    /// Fabricates a counterfeit physical claim document with a forged [`AuthoritySeal`]
    /// purporting to come from `purported_issuer` with craftsmanship `forged_quality` (`0..=1000`).
    ///
    /// Links `(document, IssuedBy, forger)` and `(claim.subject, BackedBy, document)` and places
    /// the document at `placement`. Validates everything before mutating.
    #[allow(clippy::too_many_arguments)]
    pub fn forge_document(
        &mut self,
        forger: Serial,
        purported_issuer: Serial,
        prefab: Option<&str>,
        name: impl Into<String>,
        mut claim: ClaimRecord,
        forged_quality: u16,
        placement: DocumentPlacement,
    ) -> Result<Serial, EcsrError> {
        if forged_quality > MAX_SEAL_QUALITY {
            return Err(EcsrError::InvalidForgedQuality(forged_quality));
        }
        let forger_id = self.lookup_id(forger)?;
        self.lookup_id(purported_issuer)?;
        let subject_id = self.lookup_id(claim.subject)?;
        self.lookup_id(claim.beneficiary)?;
        self.validate_document_args(prefab, placement)?;

        claim.revoked = false;
        let doc = self.serials.alloc_item()?;
        let doc_id = self.spawn_entity(doc, false, prefab);
        self.set_component(doc, doc_id, SnapshotComponent::Name(Name(name.into())));
        self.init_material_state_if_applicable(doc, doc_id);
        self.set_component(doc, doc_id, SnapshotComponent::ClaimRecord(claim.clone()));
        self.set_component(
            doc,
            doc_id,
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                issuer: purported_issuer,
                intact: true,
                forged_quality: Some(forged_quality),
            }),
        );
        self.relate(doc, doc_id, RelationKind::IssuedBy, forger_id);
        self.relate(claim.subject, subject_id, RelationKind::BackedBy, doc_id);
        self.apply_document_placement(doc, doc_id, placement)?;
        Ok(doc)
    }

    /// Breaks the [`AuthoritySeal`] on `document`, rendering the seal no longer intact.
    pub fn break_seal(&mut self, actor: Serial, document: Serial) -> Result<(), EcsrError> {
        self.lookup_id(actor)?;
        let doc_id = self.require_item(document)?;
        let seal = self
            .world
            .entity_from_id(doc_id)
            .try_get::<&AuthoritySeal>(|s| *s)
            .ok_or(EcsrError::MissingSeal(document))?;
        if !seal.intact {
            return Err(EcsrError::SealAlreadyBroken(document));
        }
        self.set_component(
            document,
            doc_id,
            SnapshotComponent::AuthoritySeal(AuthoritySeal {
                intact: false,
                ..seal
            }),
        );
        Ok(())
    }

    /// Revokes the [`ClaimRecord`] on `document`.
    pub fn revoke_claim(&mut self, actor: Serial, document: Serial) -> Result<(), EcsrError> {
        self.lookup_id(actor)?;
        let doc_id = self.require_item(document)?;
        let mut claim = self
            .world
            .entity_from_id(doc_id)
            .try_get::<&ClaimRecord>(|c| c.clone())
            .ok_or(EcsrError::MissingClaim(document))?;
        if claim.revoked {
            return Err(EcsrError::ClaimAlreadyRevoked(document));
        }
        claim.revoked = true;
        self.set_component(document, doc_id, SnapshotComponent::ClaimRecord(claim));
        Ok(())
    }

    /// Destroys a physical document item on behalf of `actor`, despawning it and severing
    /// `BackedBy` links automatically.
    pub fn destroy_document(&mut self, actor: Serial, document: Serial) -> Result<(), EcsrError> {
        self.lookup_id(actor)?;
        self.destroy_item(document)
    }

    /// Resolves who physically controls `doc_serial` through `HeldBy`, `EquippedBy`,
    /// `ContainedIn` chains, or `Position`/`InFacet`.
    pub fn effective_claim_holder(&self, doc_serial: Serial) -> Result<ClaimControl, EcsrError> {
        let mut current_id = self.require_item(doc_serial)?;
        let mut via_container = None;
        for _ in 0..128 {
            let view = self.world.entity_from_id(current_id);
            if let Some(holder) = view.target(HeldBy::id(), 0) {
                return Ok(ClaimControl::HeldOnCursor {
                    mobile: self
                        .serial_of(holder.id())
                        .ok_or(EcsrError::UnknownSerial(doc_serial))?,
                    via_container,
                });
            }
            if let Some(wearer) = view.target(EquippedBy::id(), 0) {
                return Ok(ClaimControl::PossessedBy {
                    mobile: self
                        .serial_of(wearer.id())
                        .ok_or(EcsrError::UnknownSerial(doc_serial))?,
                    via_container,
                });
            }
            if let Some(container) = view.target(ContainedIn::id(), 0) {
                if via_container.is_none() {
                    via_container = self.serial_of(container.id());
                }
                current_id = container.id();
                continue;
            }
            if let (Some(facet), Some(pos)) = (
                self.facet_of_entity(current_id),
                view.try_get::<&Position>(|p| p.0),
            ) {
                return Ok(ClaimControl::OnGround {
                    facet,
                    pos,
                    via_container,
                });
            }
            return Ok(ClaimControl::Unplaced);
        }
        Ok(ClaimControl::Unplaced)
    }

    /// Returns all physical document serials currently backing `entity` via `(entity, BackedBy, doc)`,
    /// sorted by serial.
    pub fn claims_backing(&self, entity: Serial) -> Result<Vec<Serial>, EcsrError> {
        let id = self.lookup_id(entity)?;
        let view = self.world.entity_from_id(id);
        let mut out = Vec::new();
        let mut index = 0;
        while let Some(target) = view.target(BackedBy::id(), index) {
            index += 1;
            if let Some(doc_serial) = self.serial_of(target.id()) {
                out.push(doc_serial);
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    /// Reads the [`ClaimRecord`] on `doc_serial`, if it owns one.
    pub fn claim_record(&self, doc_serial: Serial) -> Result<Option<ClaimRecord>, EcsrError> {
        let id = self.require_item(doc_serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&ClaimRecord>(|c| c.clone()))
    }

    /// Every entity carrying a [`ClaimRecord`], sorted by serial.
    #[must_use]
    pub fn claim_records(&self) -> Vec<(Serial, ClaimRecord)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &ClaimRecord)>()
            .build()
            .each(|(serial, claim)| out.push((serial.0, claim.clone())));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Reads the [`AuthoritySeal`] on `doc_serial`, if it owns one.
    pub fn authority_seal(&self, doc_serial: Serial) -> Result<Option<AuthoritySeal>, EcsrError> {
        let id = self.require_item(doc_serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&AuthoritySeal>(|s| *s))
    }

    /// Reads the entity recorded by `(doc_serial, IssuedBy, entity)`, if any.
    pub fn issued_by(&self, doc_serial: Serial) -> Result<Option<Serial>, EcsrError> {
        let id = self.require_item(doc_serial)?;
        let target = self.world.entity_from_id(id).target(IssuedBy::id(), 0);
        Ok(target.and_then(|t| self.serial_of(t.id())))
    }

    /// Pure deterministic inspection of a physical claim document against `scrutiny_skill`.
    ///
    /// Evaluates seal authenticity (`None` vs `Some(quality)` vs `scrutiny_skill`), seal
    /// intactness, revocation status, custody/control chain, `(entity, BackedBy, doc)` links,
    /// and builds a diegetic UO RP description string.
    pub fn inspect_claim(
        &self,
        doc_serial: Serial,
        scrutiny_skill: u16,
    ) -> Result<ClaimInspection, EcsrError> {
        let doc_id = self.require_item(doc_serial)?;
        let view = self.world.entity_from_id(doc_id);
        let doc_name = view
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| "document".to_string());
        let claim = view.try_get::<&ClaimRecord>(|c| c.clone());
        let seal = view.try_get::<&AuthoritySeal>(|s| *s);
        let issued_by = view
            .target(IssuedBy::id(), 0)
            .and_then(|t| self.serial_of(t.id()));
        let mut backed_entities = Vec::new();
        self.world
            .query::<&SerialComponent>()
            .with((BackedBy::id(), doc_id))
            .build()
            .each(|s| backed_entities.push(s.0));
        backed_entities.sort_unstable();
        let holder = self.effective_claim_holder(doc_serial)?;

        let seal_intact = seal.is_some_and(|s| s.intact);
        let verdict = match seal {
            None => SealVerdict::Unsealed,
            Some(AuthoritySeal {
                forged_quality: None,
                intact: true,
                ..
            }) => SealVerdict::AuthenticIntact,
            Some(AuthoritySeal {
                forged_quality: None,
                intact: false,
                ..
            }) => SealVerdict::AuthenticBroken,
            Some(AuthoritySeal {
                forged_quality: Some(quality),
                ..
            }) => {
                if scrutiny_skill >= quality {
                    SealVerdict::DetectedForgery { quality }
                } else {
                    SealVerdict::ConvincingForgery { quality }
                }
            }
        };

        let active_claim = claim.as_ref().is_some_and(|c| !c.revoked);
        let appears_enforceable = active_claim
            && seal_intact
            && matches!(
                verdict,
                SealVerdict::AuthenticIntact | SealVerdict::ConvincingForgery { .. }
            );
        let objectively_authentic = active_claim && verdict == SealVerdict::AuthenticIntact;

        let description = self.format_claim_description(
            doc_serial,
            &doc_name,
            claim.as_ref(),
            seal.as_ref(),
            verdict,
            holder,
            scrutiny_skill,
        );

        Ok(ClaimInspection {
            document: doc_serial,
            claim,
            seal,
            issued_by,
            backed_entities,
            holder,
            seal_intact,
            verdict,
            appears_enforceable,
            objectively_authentic,
            description,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn format_claim_description(
        &self,
        doc_serial: Serial,
        doc_name: &str,
        claim: Option<&ClaimRecord>,
        seal: Option<&AuthoritySeal>,
        verdict: SealVerdict,
        holder: ClaimControl,
        scrutiny_skill: u16,
    ) -> String {
        let label_of = |serial: Serial| -> String {
            self.by_serial
                .get(&serial)
                .and_then(|&id| {
                    self.world
                        .entity_from_id(id)
                        .try_get::<&Name>(|n| n.0.clone())
                })
                .map_or_else(|| serial.to_string(), |name| format!("{name} ({serial})"))
        };
        let claim_part = match claim {
            Some(c) => format!(
                "'{}' [{} -> {}, {}gp{}]",
                c.claim_label,
                label_of(c.subject),
                label_of(c.beneficiary),
                c.obligation_amount,
                if c.revoked { ", REVOKED" } else { "" }
            ),
            None => "no written claim".to_string(),
        };
        let seal_part = match (seal, verdict) {
            (None, _) => "unsealed parchment".to_string(),
            (Some(s), SealVerdict::AuthenticIntact) => {
                format!("intact wax seal of {}", label_of(s.issuer))
            }
            (Some(s), SealVerdict::AuthenticBroken) => {
                format!("BROKEN wax seal of {}", label_of(s.issuer))
            }
            (Some(s), SealVerdict::DetectedForgery { quality }) => format!(
                "COUNTERFEIT seal purporting to be {} DETECTED (quality {quality} vs scrutiny {scrutiny_skill}{})",
                label_of(s.issuer),
                if s.intact { "" } else { ", seal broken" }
            ),
            (Some(s), SealVerdict::ConvincingForgery { quality }) => format!(
                "{} wax seal purporting to be {} (passes scrutiny {scrutiny_skill}, forged quality {quality})",
                if s.intact { "intact" } else { "BROKEN" },
                label_of(s.issuer),
            ),
            (Some(s), SealVerdict::Unsealed) => format!("unsealed ({})", label_of(s.issuer)),
        };
        let custody_part = match holder {
            ClaimControl::HeldOnCursor {
                mobile,
                via_container: Some(c),
            } => format!("held on cursor by {} via container {c}", label_of(mobile)),
            ClaimControl::HeldOnCursor {
                mobile,
                via_container: None,
            } => format!("held on cursor by {}", label_of(mobile)),
            ClaimControl::PossessedBy {
                mobile,
                via_container: Some(c),
            } => format!("carried by {} inside {}", label_of(mobile), label_of(c)),
            ClaimControl::PossessedBy {
                mobile,
                via_container: None,
            } => format!("equipped by {}", label_of(mobile)),
            ClaimControl::OnGround {
                facet,
                pos,
                via_container: Some(c),
            } => format!(
                "resting in {} at {facet:?} ({}, {}, {})",
                label_of(c),
                pos.x,
                pos.y,
                pos.z
            ),
            ClaimControl::OnGround {
                facet,
                pos,
                via_container: None,
            } => format!(
                "lying on ground at {facet:?} ({}, {}, {})",
                pos.x, pos.y, pos.z
            ),
            ClaimControl::Unplaced => "unplaced".to_string(),
        };
        format!("{doc_name} ({doc_serial}): {claim_part}; {seal_part}; {custody_part}.")
    }

    fn validate_document_args(
        &self,
        prefab: Option<&str>,
        placement: DocumentPlacement,
    ) -> Result<(), EcsrError> {
        if let Some(name) = prefab {
            if !self.prefabs.contains_key(name) {
                return Err(EcsrError::UnknownPrefab(name.to_string()));
            }
            if !self.is_spawnable_item(name) {
                return Err(EcsrError::NotAnItemType(name.to_string()));
            }
        }
        match placement {
            DocumentPlacement::Ground { facet, pos } => {
                self.facet_entity(facet, pos)?;
            }
            DocumentPlacement::Container { container } => {
                self.lookup_id(container)?;
            }
            DocumentPlacement::Equipped { mobile, layer } => {
                self.require_mobile(mobile)?;
                if self
                    .equipped_items(mobile)?
                    .iter()
                    .any(|&(_, taken)| taken == layer)
                {
                    return Err(EcsrError::LayerOccupied { mobile, layer });
                }
            }
        }
        Ok(())
    }

    fn apply_document_placement(
        &mut self,
        doc: Serial,
        doc_id: Entity,
        placement: DocumentPlacement,
    ) -> Result<(), EcsrError> {
        match placement {
            DocumentPlacement::Ground { facet, pos } => {
                let facet_id = self.facet_entity(facet, pos)?;
                self.set_component(doc, doc_id, SnapshotComponent::Position(Position(pos)));
                self.relate(doc, doc_id, RelationKind::InFacet, facet_id);
                self.sync_grid(doc, doc_id);
            }
            DocumentPlacement::Container { container } => {
                let container_id = self.lookup_id(container)?;
                self.relate(doc, doc_id, RelationKind::ContainedIn, container_id);
                self.sync_grid(doc, doc_id);
            }
            DocumentPlacement::Equipped { mobile, layer } => {
                let mobile_id = self.require_mobile(mobile)?;
                self.relate(doc, doc_id, RelationKind::EquippedBy, mobile_id);
                self.set_component(doc, doc_id, SnapshotComponent::EquipSlot(EquipSlot(layer)));
                self.sync_grid(doc, doc_id);
            }
        }
        Ok(())
    }

    /// Exports the whole world as a deterministic, lossless [`WorldSnapshot`].
    ///
    /// Only instance-owned components are written. What an instance shares through `IsA` stays
    /// on the prefab, so restoring re-links the instance instead of copying the template; what
    /// it copied when it spawned is its own and is written with it (RFC-0021).
    #[must_use]
    pub fn snapshot(&self) -> WorldSnapshot {
        let mut prefab_names: Vec<(&String, &Entity)> = self.prefabs.iter().collect();
        prefab_names.sort();
        let prefabs = prefab_names
            .into_iter()
            .map(|(name, &id)| PrefabSnapshot {
                name: name.clone(),
                components: owned_components(self.world.entity_from_id(id)),
            })
            .collect();

        let mut factions: Vec<String> = self.factions.keys().cloned().collect();
        factions.sort();

        let mut serials: Vec<Serial> = self.by_serial.keys().copied().collect();
        serials.sort();
        let mut entities = Vec::with_capacity(serials.len());
        let mut relations = Vec::new();
        for serial in serials {
            let Some(&id) = self.by_serial.get(&serial) else {
                continue;
            };
            let view = self.world.entity_from_id(id);
            let prefab = self.prefab_name_of(view);
            entities.push(SnapshotEntity {
                serial,
                mobile: view.has(MobileTag::id()),
                item: view.has(ItemTag::id()),
                prefab,
                components: owned_components(view),
            });
            for kind in TAG_RELATIONS {
                let mut index = 0;
                while let Some(target) = relation_target(view, kind, index) {
                    index += 1;
                    if let Some(target) = self.relation_target_of(target.id()) {
                        relations.push(SnapshotRelation {
                            subject: serial,
                            kind,
                            target,
                            data: None,
                        });
                    }
                }
            }
        }
        self.collect_pair_relations::<Opinion, _>(RelationKind::Opinion, &mut relations, |op| {
            RelationData::Opinion(op.score())
        });
        self.collect_pair_relations::<Owes, _>(RelationKind::Owes, &mut relations, |ow| {
            RelationData::Owes(ow.amount())
        });
        self.collect_pair_relations::<CollectiveMember, _>(
            RelationKind::CollectiveMember,
            &mut relations,
            |cm| RelationData::CollectiveMember(cm.0),
        );
        relations.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
        relations.dedup();

        WorldSnapshot {
            format_version: SNAPSHOT_FORMAT_VERSION,
            prefabs,
            factions,
            entities,
            relations,
            cursors: self.serials.cursors(),
        }
    }

    /// Rebuilds a world from a [`WorldSnapshot`] (the inverse of [`Self::snapshot`]).
    ///
    /// # Errors
    /// [`EcsrError::InvalidSnapshot`] for an unknown format version, duplicate or
    /// out-of-range serials, unknown prefabs, or relations to unknown entities.
    pub fn from_snapshot(snapshot: &WorldSnapshot) -> Result<Self, EcsrError> {
        let invalid = |what: String| EcsrError::InvalidSnapshot(what);
        if snapshot.format_version != SNAPSHOT_FORMAT_VERSION {
            return Err(invalid(format!(
                "format version {} (expected {SNAPSHOT_FORMAT_VERSION})",
                snapshot.format_version
            )));
        }
        let mut world = Self::new();
        // A saved prefab owns exactly what it owned when saved, so a seeded one that was
        // redefined does not get back what `new()` gave it.
        for prefab in &snapshot.prefabs {
            world.define_prefab_unrecorded(&prefab.name, &prefab.components);
        }
        for name in &snapshot.factions {
            world.ensure_faction(name);
        }

        let mut seen = BTreeSet::new();
        for entity in &snapshot.entities {
            let serial = entity.serial;
            let range_ok = (entity.mobile && !entity.item && serial.is_mobile())
                || (entity.item && !entity.mobile && serial.is_item())
                || (!entity.mobile && !entity.item && serial.is_social());
            if !range_ok {
                return Err(invalid(format!(
                    "{serial} has an inconsistent mobile/item/social kind"
                )));
            }
            if !seen.insert(serial) {
                return Err(invalid(format!("{serial} appears twice")));
            }
            let view = world.world.entity().set(SerialComponent(serial));
            if entity.mobile {
                view.add(MobileTag);
            } else if entity.item {
                view.add(ItemTag);
            }
            if let Some(prefab) = &entity.prefab {
                let &prefab_id = world
                    .prefabs
                    .get(prefab)
                    .ok_or_else(|| invalid(format!("{serial} uses unknown prefab {prefab}")))?;
                view.is_a(prefab_id);
            }
            apply_components(view, &entity.components);
            world.by_serial.insert(serial, view.id());
        }

        for relation in &snapshot.relations {
            validate_relation_data(relation.kind, relation.data).map_err(invalid)?;
            let subject = world
                .by_serial
                .get(&relation.subject)
                .copied()
                .ok_or_else(|| invalid(format!("relation from unknown {}", relation.subject)))?;
            let target = match &relation.target {
                RelationTarget::Entity(serial) => world
                    .by_serial
                    .get(serial)
                    .copied()
                    .ok_or_else(|| invalid(format!("relation to unknown {serial}")))?,
                RelationTarget::Facet(facet) => *world
                    .facets
                    .get(facet)
                    .ok_or_else(|| invalid(format!("unknown facet {facet:?}")))?,
                RelationTarget::Faction(name) => world.ensure_faction(name),
            };
            add_relation_with_data(
                world.world.entity_from_id(subject),
                relation.kind,
                target,
                relation.data,
            );
        }

        world.serials = SerialAllocator::from_cursors(snapshot.cursors);
        let indexed: Vec<(Serial, Entity)> =
            world.by_serial.iter().map(|(&s, &id)| (s, id)).collect();
        for (serial, id) in indexed {
            world.sync_grid(serial, id);
        }
        Ok(world)
    }

    /// The name of the prefab `view` is an instance of, if any.
    fn prefab_name_of(&self, view: EntityView<'_>) -> Option<String> {
        let prefab = view.target(flecs::IsA::id(), 0)?;
        self.prefabs
            .iter()
            .find_map(|(name, &pid)| (pid == prefab.id()).then(|| name.clone()))
    }

    /// Creates or redefines a prefab with exactly `components` (already checked, or read from a
    /// snapshot), recording nothing.
    fn define_prefab_unrecorded(&mut self, name: &str, components: &[SnapshotComponent]) {
        let id = match self.prefabs.get(name) {
            Some(&id) => id,
            None => {
                let id = self.world.prefab_named(&format!("Prefab::{name}")).id();
                self.prefabs.insert(name.to_string(), id);
                id
            }
        };
        let view = self.world.entity_from_id(id);
        for kind in ComponentKind::ALL {
            if !components.iter().any(|c| c.kind() == kind) {
                remove_owned_component(view, kind);
            }
        }
        apply_components(view, components);
    }

    fn require_mobile(&self, serial: Serial) -> Result<Entity, EcsrError> {
        let id = self.lookup_id(serial)?;
        if self.world.entity_from_id(id).has(MobileTag::id()) {
            Ok(id)
        } else {
            Err(EcsrError::NotAMobile(serial))
        }
    }

    fn require_item(&self, serial: Serial) -> Result<Entity, EcsrError> {
        let id = self.lookup_id(serial)?;
        if self.world.entity_from_id(id).has(ItemTag::id()) {
            Ok(id)
        } else {
            Err(EcsrError::NotAnItem(serial))
        }
    }

    fn require_holding(&self, mobile: Serial, item: Serial) -> Result<(), EcsrError> {
        self.require_mobile(mobile)?;
        self.require_item(item)?;
        if self.held_item(mobile) == Some(item) {
            Ok(())
        } else {
            Err(EcsrError::NotHolding { mobile, item })
        }
    }

    pub(crate) fn facet_entity(&self, facet: Facet, pos: Point3D) -> Result<Entity, EcsrError> {
        let (width, height) = facet.dimensions();
        if pos.x >= width || pos.y >= height {
            return Err(EcsrError::OutOfFacet {
                facet,
                x: pos.x,
                y: pos.y,
            });
        }
        self.facets
            .get(&facet)
            .copied()
            .ok_or(EcsrError::UnknownSerial(Serial::ZERO))
    }

    /// Removes every placement of an item: container, equipment, cursor, ground.
    fn detach(&mut self, item: Serial, item_id: Entity) {
        for kind in [
            RelationKind::ContainedIn,
            RelationKind::EquippedBy,
            RelationKind::HeldBy,
            RelationKind::InFacet,
        ] {
            self.unrelate_all(item, item_id, kind);
        }
        for kind in [
            ComponentKind::EquipSlot,
            ComponentKind::LiftOrigin,
            ComponentKind::Position,
        ] {
            self.remove_component(item, item_id, kind);
        }
    }

    // --- Fact-emitting primitives: every world mutation goes through these (RFC-0008). ---

    fn record(&mut self, fact: Fact) {
        if let Some(facts) = &mut self.facts {
            facts.push(fact);
        }
    }

    /// Creates a serialised entity with its marker tag and `IsA` link, and indexes it.
    /// An unknown `prefab` is ignored, as the public spawners always did.
    pub(crate) fn spawn_entity(
        &mut self,
        serial: Serial,
        mobile: bool,
        prefab: Option<&str>,
    ) -> Entity {
        let view = self.world.entity().set(SerialComponent(serial));
        if mobile {
            view.add(MobileTag);
        } else {
            view.add(ItemTag);
        }
        let prefab = prefab.and_then(|name| {
            self.prefabs
                .get_key_value(name)
                .map(|(name, &id)| (name.clone(), id))
        });
        if let Some((_, prefab_id)) = &prefab {
            view.is_a(*prefab_id);
        }
        let id = view.id();
        self.by_serial.insert(serial, id);
        self.record(Fact::Spawn {
            serial,
            mobile,
            prefab: prefab.map(|(name, _)| name),
        });
        id
    }

    /// Creates a serialised non-wire social entity (collective or crisis) and indexes it.
    fn spawn_social_entity(&mut self, serial: Serial, prefab: Option<&str>) -> Entity {
        let view = self.world.entity().set(SerialComponent(serial));
        let prefab = prefab.and_then(|name| {
            self.prefabs
                .get_key_value(name)
                .map(|(name, &id)| (name.clone(), id))
        });
        if let Some((_, prefab_id)) = &prefab {
            view.is_a(*prefab_id);
        }
        let id = view.id();
        self.by_serial.insert(serial, id);
        self.record(Fact::SpawnSocial {
            serial,
            prefab: prefab.map(|(name, _)| name),
        });
        id
    }

    /// Destroys an entity and unindexes it, emitting nothing (callers record the despawn).
    fn despawn_entity(&mut self, serial: Serial) -> Result<(), EcsrError> {
        let id = self
            .by_serial
            .remove(&serial)
            .ok_or(EcsrError::UnknownSerial(serial))?;
        self.world.entity_from_id(id).destruct();
        self.grid.remove(serial);
        Ok(())
    }

    pub(crate) fn set_component(
        &mut self,
        serial: Serial,
        id: Entity,
        component: SnapshotComponent,
    ) {
        apply_components(
            self.world.entity_from_id(id),
            core::slice::from_ref(&component),
        );
        self.record(Fact::SetComponent { serial, component });
    }

    /// Removes an instance-owned component; a component the entity does not own is left alone
    /// and emits nothing.
    fn remove_component(&mut self, serial: Serial, id: Entity, kind: ComponentKind) {
        if remove_owned_component(self.world.entity_from_id(id), kind) {
            self.record(Fact::RemoveComponent { serial, kind });
        }
    }

    /// Adds `(kind, target)` to the entity (without payload).
    pub(crate) fn relate(
        &mut self,
        serial: Serial,
        id: Entity,
        kind: RelationKind,
        target: Entity,
    ) {
        self.relate_with_data(serial, id, kind, target, None);
    }

    /// Adds `(kind, target)` with optional `data` payload to the entity.
    fn relate_with_data(
        &mut self,
        serial: Serial,
        id: Entity,
        kind: RelationKind,
        target: Entity,
        data: Option<RelationData>,
    ) {
        add_relation_with_data(self.world.entity_from_id(id), kind, target, data);
        if self.facts.is_some() {
            if let Some(target) = self.relation_target_of(target) {
                self.record(Fact::AddRelation(SnapshotRelation {
                    subject: serial,
                    kind,
                    target,
                    data,
                }));
            } else {
                debug_assert!(false, "relation target of {serial} has no persistent id");
            }
        }
    }

    /// Removes `(kind, target)` from `id` and records [`Fact::RemoveRelation`] if present.
    fn unrelate_pair(&mut self, serial: Serial, id: Entity, kind: RelationKind, target: Entity) {
        let view = self.world.entity_from_id(id);
        let mut present = false;
        let mut index = 0;
        while let Some(t) = relation_target(view, kind, index) {
            if t.id() == target {
                present = true;
                break;
            }
            index += 1;
        }
        if !present {
            return;
        }
        remove_relation(view, kind, target);
        if self.facts.is_some() {
            if let Some(target) = self.relation_target_of(target) {
                self.record(Fact::RemoveRelation(SnapshotRelation {
                    subject: serial,
                    kind,
                    target,
                    data: None,
                }));
            } else {
                debug_assert!(false, "relation target of {serial} has no persistent id");
            }
        }
    }

    /// Removes every `(kind, _)` pair of the entity, one fact per removed pair.
    fn unrelate_all(&mut self, serial: Serial, id: Entity, kind: RelationKind) {
        let view = self.world.entity_from_id(id);
        let mut targets = Vec::new();
        while let Some(target) =
            relation_target(view, kind, i32::try_from(targets.len()).unwrap_or(i32::MAX))
        {
            targets.push(target.id());
        }
        for target in targets {
            remove_relation(self.world.entity_from_id(id), kind, target);
            if self.facts.is_some()
                && let Some(target) = self.relation_target_of(target)
            {
                self.record(Fact::RemoveRelation(SnapshotRelation {
                    subject: serial,
                    kind,
                    target,
                    data: None,
                }));
            }
        }
    }

    fn collect_pair_relations<T, F>(
        &self,
        kind: RelationKind,
        out: &mut Vec<SnapshotRelation>,
        extract: F,
    ) where
        T: ComponentId + ComponentType<Struct> + DataComponent,
        F: Fn(&T::UnderlyingType) -> RelationData,
    {
        let q = self
            .world
            .query::<&SerialComponent>()
            .with((T::entity_id(&self.world), flecs::Wildcard::ID))
            .build();
        q.run(|mut it| {
            while it.next() {
                let target_id = it.pair(1).second_id().id();
                let Some(target_rel) = self.relation_target_of(target_id) else {
                    continue;
                };
                let serials = it.field::<SerialComponent>(0);
                for row in it.iter() {
                    let val = it.field_at::<T>(1, row);
                    out.push(SnapshotRelation {
                        subject: serials[row].0,
                        kind,
                        target: target_rel.clone(),
                        data: Some(extract(&*val)),
                    });
                }
            }
        });
    }

    /// The live entity a persistent relation target names (creating a missing faction).
    fn resolve_target(&mut self, target: &RelationTarget) -> Result<Entity, EcsrError> {
        match target {
            RelationTarget::Entity(serial) => self.lookup_id(*serial),
            RelationTarget::Facet(facet) => self
                .facets
                .get(facet)
                .copied()
                .ok_or_else(|| EcsrError::InvalidFact(format!("unknown facet {facet:?}"))),
            RelationTarget::Faction(name) => Ok(self.ensure_faction(name)),
        }
    }

    /// The single choke-point keeping the [`SpatialGrid`] in step with the ECS: an entity is
    /// indexed exactly when it has a `Position`, a facet, no container, wearer or holder, and
    /// is not an offline [`PlayerCharacter`].
    pub(crate) fn sync_grid(&mut self, serial: Serial, id: Entity) {
        let view = self.world.entity_from_id(id);
        let parented = view.has((ContainedIn::id(), flecs::Wildcard::id()))
            || view.has((EquippedBy::id(), flecs::Wildcard::id()))
            || view.has((HeldBy::id(), flecs::Wildcard::id()))
            || view.has((RiddenBy::id(), flecs::Wildcard::id()))
            || view
                .try_get::<&PlayerCharacter>(|c| !c.online)
                .unwrap_or(false);
        let kind = if view.has(MobileTag::id()) {
            Some(GridKind::Mobile)
        } else if view.has(ItemTag::id()) {
            Some(GridKind::Item)
        } else {
            None
        };
        let pos = view.try_get::<&Position>(|p| p.0);
        let facet = self.facet_of_entity(id);
        match (parented, kind, facet, pos) {
            (false, Some(kind), Some(facet), Some(pos)) => {
                self.grid.insert(serial, kind, facet, pos);
            }
            _ => {
                self.grid.remove(serial);
            }
        }
    }

    pub(crate) fn serial_of(&self, id: Entity) -> Option<Serial> {
        self.world
            .entity_from_id(id)
            .try_get::<&SerialComponent>(|s| s.0)
    }

    fn relation_target_of(&self, id: Entity) -> Option<RelationTarget> {
        if let Some(facet) = self
            .facets
            .iter()
            .find_map(|(&facet, &fid)| (fid == id).then_some(facet))
        {
            return Some(RelationTarget::Facet(facet));
        }
        if let Some(name) = self
            .factions
            .iter()
            .find_map(|(name, &fid)| (fid == id).then(|| name.clone()))
        {
            return Some(RelationTarget::Faction(name));
        }
        self.serial_of(id).map(RelationTarget::Entity)
    }

    pub(crate) fn lookup_id(&self, serial: Serial) -> Result<Entity, EcsrError> {
        self.by_serial
            .get(&serial)
            .copied()
            .ok_or(EcsrError::UnknownSerial(serial))
    }

    pub(crate) fn facet_of_entity(&self, id: Entity) -> Option<Facet> {
        let view = self.world.entity_from_id(id);
        let target = view.target(InFacet::id(), 0)?;
        self.facets
            .iter()
            .find_map(|(&facet, &fid)| (fid == target.id()).then_some(facet))
    }

    fn is_ancestor_container(&self, candidate_ancestor: Entity, mut current: Entity) -> bool {
        let mut hops = 0usize;
        while hops < MAX_CONTAINER_DEPTH {
            let Some(parent) = self
                .world
                .entity_from_id(current)
                .target(ContainedIn::id(), 0)
            else {
                return false;
            };
            if parent.id() == candidate_ancestor {
                return true;
            }
            current = parent.id();
            hops += 1;
        }
        false
    }
}

const TAG_RELATIONS: [RelationKind; 15] = [
    RelationKind::InFacet,
    RelationKind::ContainedIn,
    RelationKind::EquippedBy,
    RelationKind::HostileTo,
    RelationKind::AlliedWith,
    RelationKind::MemberOf,
    RelationKind::HeldBy,
    RelationKind::Targeting,
    RelationKind::Knows,
    RelationKind::TradesWith,
    RelationKind::BackedBy,
    RelationKind::IssuedBy,
    RelationKind::EntangledWith,
    RelationKind::ControlledBy,
    RelationKind::RiddenBy,
];

fn validate_relation_data(kind: RelationKind, data: Option<RelationData>) -> Result<(), String> {
    match (kind, data) {
        (RelationKind::Opinion, Some(RelationData::Opinion(score))) => {
            if (OPINION_MIN..=OPINION_MAX).contains(&score) {
                Ok(())
            } else {
                Err(format!(
                    "Opinion score {score} outside {OPINION_MIN}..={OPINION_MAX}"
                ))
            }
        }
        (RelationKind::Owes, Some(RelationData::Owes(_)))
        | (RelationKind::CollectiveMember, Some(RelationData::CollectiveMember(_))) => Ok(()),
        (k, Some(d)) if k.has_data() => Err(format!(
            "relation {} expected its own payload, got {:?}",
            k.as_str(),
            d.kind().as_str()
        )),
        (k, None) if k.has_data() => Err(format!("relation {} requires a payload", k.as_str())),
        (k, Some(_)) => Err(format!(
            "tag relation {} cannot carry a payload",
            k.as_str()
        )),
        (_, None) => Ok(()),
    }
}

fn relation_target(view: EntityView<'_>, kind: RelationKind, index: i32) -> Option<EntityView<'_>> {
    match kind {
        RelationKind::InFacet => view.target(InFacet::id(), index),
        RelationKind::ContainedIn => view.target(ContainedIn::id(), index),
        RelationKind::EquippedBy => view.target(EquippedBy::id(), index),
        RelationKind::HostileTo => view.target(HostileTo::id(), index),
        RelationKind::AlliedWith => view.target(AlliedWith::id(), index),
        RelationKind::MemberOf => view.target(MemberOf::id(), index),
        RelationKind::HeldBy => view.target(HeldBy::id(), index),
        RelationKind::Targeting => view.target(Targeting::id(), index),
        RelationKind::Knows => view.target(Knows::id(), index),
        RelationKind::Opinion => view.target(Opinion::id(), index),
        RelationKind::Owes => view.target(Owes::id(), index),
        RelationKind::TradesWith => view.target(TradesWith::id(), index),
        RelationKind::CollectiveMember => view.target(CollectiveMember::id(), index),
        RelationKind::BackedBy => view.target(BackedBy::id(), index),
        RelationKind::IssuedBy => view.target(IssuedBy::id(), index),
        RelationKind::EntangledWith => view.target(EntangledWith::id(), index),
        RelationKind::ControlledBy => view.target(ControlledBy::id(), index),
        RelationKind::RiddenBy => view.target(RiddenBy::id(), index),
    }
}

fn has_relation(view: EntityView<'_>, kind: RelationKind, target: Entity) -> bool {
    match kind {
        RelationKind::InFacet => view.has((InFacet::id(), target)),
        RelationKind::ContainedIn => view.has((ContainedIn::id(), target)),
        RelationKind::EquippedBy => view.has((EquippedBy::id(), target)),
        RelationKind::HostileTo => view.has((HostileTo::id(), target)),
        RelationKind::AlliedWith => view.has((AlliedWith::id(), target)),
        RelationKind::MemberOf => view.has((MemberOf::id(), target)),
        RelationKind::HeldBy => view.has((HeldBy::id(), target)),
        RelationKind::Targeting => view.has((Targeting::id(), target)),
        RelationKind::Knows => view.has((Knows::id(), target)),
        RelationKind::Opinion => view.has((Opinion::id(), target)),
        RelationKind::Owes => view.has((Owes::id(), target)),
        RelationKind::TradesWith => view.has((TradesWith::id(), target)),
        RelationKind::CollectiveMember => view.has((CollectiveMember::id(), target)),
        RelationKind::BackedBy => view.has((BackedBy::id(), target)),
        RelationKind::IssuedBy => view.has((IssuedBy::id(), target)),
        RelationKind::EntangledWith => view.has((EntangledWith::id(), target)),
        RelationKind::ControlledBy => view.has((ControlledBy::id(), target)),
        RelationKind::RiddenBy => view.has((RiddenBy::id(), target)),
    }
}

fn remove_relation(view: EntityView<'_>, kind: RelationKind, target: Entity) {
    match kind {
        RelationKind::InFacet => view.remove((InFacet::id(), target)),
        RelationKind::ContainedIn => view.remove((ContainedIn::id(), target)),
        RelationKind::EquippedBy => view.remove((EquippedBy::id(), target)),
        RelationKind::HostileTo => view.remove((HostileTo::id(), target)),
        RelationKind::AlliedWith => view.remove((AlliedWith::id(), target)),
        RelationKind::MemberOf => view.remove((MemberOf::id(), target)),
        RelationKind::HeldBy => view.remove((HeldBy::id(), target)),
        RelationKind::Targeting => view.remove((Targeting::id(), target)),
        RelationKind::Knows => view.remove((Knows::id(), target)),
        RelationKind::Opinion => view.remove((Opinion::id(), target)),
        RelationKind::Owes => view.remove((Owes::id(), target)),
        RelationKind::TradesWith => view.remove((TradesWith::id(), target)),
        RelationKind::CollectiveMember => view.remove((CollectiveMember::id(), target)),
        RelationKind::BackedBy => view.remove((BackedBy::id(), target)),
        RelationKind::IssuedBy => view.remove((IssuedBy::id(), target)),
        RelationKind::EntangledWith => view.remove((EntangledWith::id(), target)),
        RelationKind::ControlledBy => view.remove((ControlledBy::id(), target)),
        RelationKind::RiddenBy => view.remove((RiddenBy::id(), target)),
    };
}

/// Removes `kind` if the entity owns it; returns whether it did.
fn remove_owned_component(view: EntityView<'_>, kind: ComponentKind) -> bool {
    macro_rules! remove_owned {
        ($ty:ident) => {{
            let owned = view.owns(<$ty>::id());
            if owned {
                view.remove(<$ty>::id());
            }
            owned
        }};
    }
    match kind {
        ComponentKind::Name => remove_owned!(Name),
        ComponentKind::Position => remove_owned!(Position),
        ComponentKind::Facing => remove_owned!(Facing),
        ComponentKind::Body => remove_owned!(Body),
        ComponentKind::Hue => remove_owned!(Hue),
        ComponentKind::EquipSlot => remove_owned!(EquipSlot),
        ComponentKind::Weight => remove_owned!(Weight),
        ComponentKind::Stats => remove_owned!(Stats),
        ComponentKind::Vitals => remove_owned!(Vitals),
        ComponentKind::WarMode => remove_owned!(WarMode),
        ComponentKind::LiftOrigin => remove_owned!(LiftOrigin),
        ComponentKind::PlayerCharacter => remove_owned!(PlayerCharacter),
        ComponentKind::Skills => remove_owned!(Skills),
        ComponentKind::Creature => remove_owned!(Creature),
        ComponentKind::Amount => remove_owned!(Amount),
        ComponentKind::Collective => {
            let removed = remove_owned!(Collective);
            if removed {
                view.remove(CollectiveTag::id());
            }
            removed
        }
        ComponentKind::Crisis => {
            let removed = remove_owned!(Crisis);
            if removed {
                view.remove(CrisisTag::id());
            }
            removed
        }
        ComponentKind::Mind => remove_owned!(Mind),
        ComponentKind::ChronicleEntry => remove_owned!(ChronicleEntry),
        ComponentKind::ClaimRecord => remove_owned!(ClaimRecord),
        ComponentKind::AuthoritySeal => remove_owned!(AuthoritySeal),
        ComponentKind::MaterialProps => remove_owned!(MaterialProps),
        ComponentKind::MaterialState => remove_owned!(MaterialState),
        ComponentKind::TerrainMark => remove_owned!(TerrainMark),
        ComponentKind::MirrorSpirit => remove_owned!(MirrorSpirit),
        ComponentKind::Dead => remove_owned!(Dead),
        ComponentKind::Murders => remove_owned!(Murders),
        ComponentKind::Hunger => remove_owned!(Hunger),
        ComponentKind::PetOrder => remove_owned!(PetOrder),
        ComponentKind::StatLocks => remove_owned!(StatLocks),
        ComponentKind::Hidden => remove_owned!(Hidden),
        ComponentKind::Poisoned => remove_owned!(Poisoned),
    }
}

fn add_relation_with_data(
    view: EntityView<'_>,
    kind: RelationKind,
    target: Entity,
    data: Option<RelationData>,
) {
    match (kind, data) {
        (RelationKind::InFacet, _) => {
            view.add((InFacet::id(), target));
        }
        (RelationKind::ContainedIn, _) => {
            view.add((ContainedIn::id(), target));
        }
        (RelationKind::EquippedBy, _) => {
            view.add((EquippedBy::id(), target));
        }
        (RelationKind::HostileTo, _) => {
            view.add((HostileTo::id(), target));
        }
        (RelationKind::AlliedWith, _) => {
            view.add((AlliedWith::id(), target));
        }
        (RelationKind::MemberOf, _) => {
            view.add((MemberOf::id(), target));
        }
        (RelationKind::HeldBy, _) => {
            view.add((HeldBy::id(), target));
        }
        (RelationKind::Targeting, _) => {
            view.add((Targeting::id(), target));
        }
        (RelationKind::Knows, _) => {
            view.add((Knows::id(), target));
        }
        (RelationKind::Opinion, Some(RelationData::Opinion(score))) => {
            view.set_first(Opinion::new(score), target);
        }
        (RelationKind::Opinion, _) => {
            view.set_first(Opinion::default(), target);
        }
        (RelationKind::Owes, Some(RelationData::Owes(amount))) => {
            view.set_first(Owes::new(amount), target);
        }
        (RelationKind::Owes, _) => {
            view.set_first(Owes::default(), target);
        }
        (RelationKind::TradesWith, _) => {
            view.add((TradesWith::id(), target));
        }
        (RelationKind::CollectiveMember, Some(RelationData::CollectiveMember(role))) => {
            view.set_first(CollectiveMember(role), target);
        }
        (RelationKind::CollectiveMember, _) => {
            view.set_first(CollectiveMember::default(), target);
        }
        (RelationKind::BackedBy, _) => {
            view.add((BackedBy::id(), target));
        }
        (RelationKind::IssuedBy, _) => {
            view.add((IssuedBy::id(), target));
        }
        (RelationKind::EntangledWith, _) => {
            view.add((EntangledWith::id(), target));
        }
        (RelationKind::ControlledBy, _) => {
            view.add((ControlledBy::id(), target));
        }
        (RelationKind::RiddenBy, _) => {
            view.add((RiddenBy::id(), target));
        }
    }
}

pub(crate) fn owned_components_for_prefab(view: EntityView<'_>) -> Vec<SnapshotComponent> {
    owned_components(view)
}

/// Components the entity owns itself (not inherited through `IsA`), sorted by type name.
fn owned_components(view: EntityView<'_>) -> Vec<SnapshotComponent> {
    let mut out = Vec::new();
    macro_rules! owned {
        ($ty:ident) => {
            if view.owns(<$ty>::id())
                && let Some(value) = view.try_get::<&$ty>(|c| c.clone())
            {
                out.push(SnapshotComponent::$ty(value));
            }
        };
    }
    owned!(Name);
    owned!(Position);
    owned!(Facing);
    owned!(Body);
    owned!(Hue);
    owned!(EquipSlot);
    owned!(Weight);
    owned!(Stats);
    owned!(Vitals);
    owned!(WarMode);
    owned!(LiftOrigin);
    owned!(PlayerCharacter);
    owned!(Creature);
    owned!(Amount);
    owned!(Collective);
    owned!(Crisis);
    owned!(Mind);
    owned!(ChronicleEntry);
    owned!(ClaimRecord);
    owned!(AuthoritySeal);
    owned!(MaterialProps);
    owned!(MaterialState);
    owned!(TerrainMark);
    owned!(MirrorSpirit);
    owned!(Dead);
    owned!(Murders);
    owned!(Hunger);
    owned!(PetOrder);
    owned!(StatLocks);
    owned!(Hidden);
    owned!(Poisoned);
    if view.owns(<Skills>::id())
        && let Some(value) = view.try_get::<&Skills>(|c| *c)
    {
        out.push(SnapshotComponent::Skills(Box::new(value)));
    }
    out.sort_by_key(SnapshotComponent::type_name);
    out
}

fn apply_components(view: EntityView<'_>, components: &[SnapshotComponent]) {
    for component in components {
        match component.clone() {
            SnapshotComponent::Name(c) => {
                view.set(c);
            }
            SnapshotComponent::Position(c) => {
                view.set(c);
            }
            SnapshotComponent::Facing(c) => {
                view.set(c);
            }
            SnapshotComponent::Body(c) => {
                view.set(c);
            }
            SnapshotComponent::Hue(c) => {
                view.set(c);
            }
            SnapshotComponent::EquipSlot(c) => {
                view.set(c);
            }
            SnapshotComponent::Weight(c) => {
                view.set(c);
            }
            SnapshotComponent::Stats(c) => {
                view.set(c);
            }
            SnapshotComponent::Vitals(c) => {
                view.set(c);
            }
            SnapshotComponent::WarMode(c) => {
                view.set(c);
            }
            SnapshotComponent::LiftOrigin(c) => {
                view.set(c);
            }
            SnapshotComponent::PlayerCharacter(c) => {
                view.set(c);
            }
            SnapshotComponent::Skills(c) => {
                view.set(*c);
            }
            SnapshotComponent::Creature(c) => {
                view.set(c);
            }
            SnapshotComponent::Amount(c) => {
                view.set(c);
            }
            SnapshotComponent::Collective(c) => {
                view.add(CollectiveTag).set(c);
            }
            SnapshotComponent::Crisis(c) => {
                view.add(CrisisTag).set(c);
            }
            SnapshotComponent::Mind(c) => {
                view.set(c);
            }
            SnapshotComponent::ChronicleEntry(c) => {
                view.set(c);
            }
            SnapshotComponent::ClaimRecord(c) => {
                view.set(c);
            }
            SnapshotComponent::AuthoritySeal(c) => {
                view.set(c);
            }
            SnapshotComponent::MaterialProps(c) => {
                view.set(c);
            }
            SnapshotComponent::MaterialState(c) => {
                view.set(c);
            }
            SnapshotComponent::TerrainMark(c) => {
                view.set(c);
            }
            SnapshotComponent::MirrorSpirit(c) => {
                view.set(c);
            }
            SnapshotComponent::StatLocks(c) => {
                view.set(c);
            }
            SnapshotComponent::Dead(c) => {
                view.set(c);
            }
            SnapshotComponent::Murders(c) => {
                view.set(c);
            }
            SnapshotComponent::Hunger(c) => {
                view.set(c);
            }
            SnapshotComponent::PetOrder(c) => {
                view.set(c);
            }
            SnapshotComponent::Hidden(c) => {
                view.set(c);
            }
            SnapshotComponent::Poisoned(c) => {
                view.set(c);
            }
        };
    }
}

fn format_spirit_echo(name: &str, spirit: MirrorSpirit, is_spirit: bool) -> String {
    let res = spirit.resonance;
    let mirror = spirit.mirror_facet;
    let material = spirit.material_facet;
    let hue = spirit.phase_hue;
    match (spirit.phase, is_spirit) {
        (MirrorPhase::Latent, true) => format!(
            "A pale mist-blue stillness hovers over {name} — Latent across the {mirror:?}/{material:?} veil (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Resonant, true) => format!(
            "A faint indigo shimmer trembles around {name} — Resonant across the {mirror:?} veil (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Manifest, true) => format!(
            "Spectral violet arcs flare around {name} — Manifest across the {mirror:?} veil (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Ruptured, true) => format!(
            "WARNING: The {mirror:?} veil is torn around {name} — Ruptured crimson bleed against {material:?} (resonance {res}/1000, hue 0x{hue:04X})"
        ),
        (MirrorPhase::Latent, false) => format!(
            "A faint cold draft clings to {name} — Latent across the {mirror:?} veil (resonance {res}/1000)"
        ),
        (MirrorPhase::Resonant, false) => format!(
            "A faint indigo shimmer trembles around {name} — Resonant across the {mirror:?} veil (resonance {res}/1000)"
        ),
        (MirrorPhase::Manifest, false) => format!(
            "A spectral violet aura pulses around {name} — Manifest across the {mirror:?} veil (resonance {res}/1000)"
        ),
        (MirrorPhase::Ruptured, false) => format!(
            "WARNING: A jagged crimson rift bleeds from {name} — Ruptured across the {mirror:?} veil (resonance {res}/1000)"
        ),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn census_counts_serials_grid_and_tables() {
        let mut world = EcsrWorld::new();
        let empty = world.census();
        assert_eq!(empty.serials, 0);
        assert_eq!(empty.in_grid, 0);
        assert!(empty.prefabs >= 1, "the Human prefab exists from the start");
        assert!(empty.tables > 0 && empty.component_ids > 0);
        let mut spawned = Vec::new();
        for x in 0..3 {
            spawned.push(
                world
                    .spawn_mobile(
                        "Census",
                        Some("Human"),
                        Facet::Felucca,
                        Point3D::new(1495 + x, 1629, 10),
                        None,
                    )
                    .expect("spawn"),
            );
        }
        for &mobile in &spawned[..2] {
            world
                .set_creature(
                    mobile,
                    Creature {
                        home: Point3D::new(1495, 1629, 10),
                        range: 4,
                        temper: crate::components::Temper::Calm,
                        damage: None,
                    },
                )
                .expect("creature");
        }
        let after = world.census();
        assert_eq!(after.serials, 3);
        assert_eq!(after.in_grid, 3);
        assert_eq!(after.creatures, 2);
        assert_eq!(after.creatures, world.creatures().len());
        assert!(after.tables >= empty.tables);
    }

    #[test]
    fn flecs_relationships_not_a_tree_semantics() {
        let mut world = EcsrWorld::new();

        // 1. Prefab inheritance via flecs::IsA (no OOP class hierarchy)
        let hero = world
            .spawn_mobile(
                "Aldric",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1495, 1629, 10),
                None,
            )
            .expect("spawn hero");
        let orc = world
            .spawn_mobile(
                "Grishnak",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1500, 1629, 10),
                Some(0x0011),
            )
            .expect("spawn orc");

        let hero_stats = world.stats_of(hero).expect("stats").expect("inherited");
        assert_eq!(hero_stats.str_val, 60);

        // 2. Symmetric HostileTo relationship: setting hero -> orc automatically implies orc -> hero!
        world.set_hostile(hero, orc).expect("set hostile");
        assert!(world.are_hostile(hero, orc).expect("hero->orc"));
        assert!(world.are_hostile(orc, hero).expect("symmetric orc->hero"));

        // 3. Non-exclusive multi-faction membership (Not-a-Tree!)
        world.join_faction(hero, "OrderOfSilver").expect("join 1");
        world.join_faction(hero, "ArcaneGuild").expect("join 2");
        assert!(world.is_member_of(hero, "OrderOfSilver").expect("member 1"));
        assert!(world.is_member_of(hero, "ArcaneGuild").expect("member 2"));

        // 4. Containment + Acyclic cycle rejection + Equipment transition
        let bag = world
            .spawn_item("Backpack", None, Some(0x0E75))
            .expect("bag");
        let pouch = world
            .spawn_item("Pouch", None, Some(0x0E79))
            .expect("pouch");
        let sword = world
            .spawn_item("Runic Longsword", Some("IronLongsword"), None)
            .expect("sword");

        world.put_in_container(pouch, bag).expect("pouch in bag");
        world
            .put_in_container(sword, pouch)
            .expect("sword in pouch");
        assert_eq!(world.items_in_container(pouch).expect("items"), vec![sword]);

        // Reject placing bag inside pouch (cycle!)
        let err = world
            .put_in_container(bag, pouch)
            .expect_err("must reject containment cycle");
        assert!(matches!(err, EcsrError::ContainmentCycle { .. }));

        // Equip sword onto hero (automatically leaves pouch container)
        world
            .equip_item(sword, hero, Layer::OneHanded)
            .expect("equip");
        assert!(
            world
                .items_in_container(pouch)
                .expect("pouch empty")
                .is_empty()
        );
        assert_eq!(
            world.equipped_items(hero).expect("equipped"),
            vec![(sword, Layer::OneHanded)]
        );

        // 5. AOI query scoped by (InFacet, Felucca)
        let nearby = world.mobiles_in_range(Facet::Felucca, Point3D::new(1495, 1629, 10), 18);
        assert_eq!(nearby.len(), 2);
        let trammel = world.mobiles_in_range(Facet::Trammel, Point3D::new(1495, 1629, 10), 18);
        assert!(trammel.is_empty());
    }

    #[test]
    fn movement_turns_in_place_then_steps_one_tile() {
        let mut world = EcsrWorld::new();
        let hero = world
            .spawn_mobile(
                "Walker",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("spawn");

        // Initial facing is North. Requesting East first turns in place without translating XY.
        let turn = world
            .move_mobile(hero, Direction::East, false)
            .expect("turn");
        assert_eq!(turn.pos, Point3D::new(100, 100, 0));
        assert_eq!(turn.direction, Direction::East);
        assert!(!turn.running);

        // Next East step advances X by +1 and preserves running flag.
        let step = world
            .move_mobile(hero, Direction::East, true)
            .expect("step");
        assert_eq!(step.pos, Point3D::new(101, 100, 0));
        assert_eq!(step.direction, Direction::East);
        assert!(step.running);

        // Changing direction to South turns in place again without advancing Y.
        let turn_south = world
            .move_mobile(hero, Direction::South, false)
            .expect("turn south");
        assert_eq!(turn_south.pos, Point3D::new(101, 100, 0));
        assert_eq!(turn_south.direction, Direction::South);

        // Subsequent South step advances Y by +1.
        let step_south = world
            .move_mobile(hero, Direction::South, false)
            .expect("step south");
        assert_eq!(step_south.pos, Point3D::new(101, 101, 0));
    }

    fn felucca(x: u16, y: u16) -> Point3D {
        Point3D::new(x, y, 0)
    }

    #[test]
    fn a_ghost_keeps_its_bank_box_and_a_banker_cannot_be_harmed() {
        let mut w = EcsrWorld::new();
        let hero = w
            .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
            .expect("spawn");
        let bank = w.spawn_item("Bank", None, Some(0x09AB)).expect("bank");
        let gold = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
        w.equip_item(bank, hero, Layer::Bank).expect("equip");
        w.put_in_container(gold, bank).expect("gold in bank");
        w.kill(hero).expect("kill");
        assert!(
            w.equipped_items(hero)
                .expect("worn")
                .contains(&(bank, Layer::Bank))
        );
        assert_eq!(w.items_in_container(bank).expect("bank"), vec![gold]);

        let banker = w
            .spawn_mobile("Ada", None, Facet::Felucca, felucca(51, 50), None)
            .expect("spawn");
        let thug = w
            .spawn_mobile("Thug", None, Facet::Felucca, felucca(52, 50), None)
            .expect("spawn");
        w.set_notoriety(banker, Notoriety::Invulnerable)
            .expect("notoriety");
        assert!(matches!(
            w.set_combatant(thug, Some(banker)),
            Err(EcsrError::Invulnerable(_))
        ));
    }

    #[test]
    fn gathered_units_join_a_carried_stack_of_their_type_or_make_a_new_one() {
        let mut w = EcsrWorld::new();
        for (name, graphic) in [("IronOre", 0x19B9), ("Log", 0x1BDD)] {
            w.define_item_type(name, &[SnapshotComponent::Body(Body(graphic))])
                .expect("type");
        }
        let miner = w
            .spawn_mobile(
                "Miner",
                Some("Human"),
                Facet::Felucca,
                felucca(50, 50),
                None,
            )
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        w.equip_item(pack, miner, Layer::Backpack).expect("equip");
        let spot = Point3D::new(60, 80, 0);

        let ore = w
            .gather(miner, "IronOre", 1, pack, None, spot)
            .expect("a new stack");
        assert_eq!(w.items_in_container(pack).expect("pack"), vec![ore]);
        assert_eq!(
            w.gather(miner, "IronOre", 2, pack, Some(ore), spot),
            Ok(ore)
        );
        assert_eq!(w.amount_of(ore), Ok(3));
        // Logs never join ore, and nothing joins past the most a stack holds.
        let err = w.gather(miner, "Log", 10, pack, Some(ore), spot);
        assert!(matches!(err, Err(EcsrError::NotStackable { .. })));
        let err = w.gather(miner, "IronOre", MAX_STACK, pack, Some(ore), spot);
        assert!(matches!(err, Err(EcsrError::NotStackable { .. })));
        assert!(matches!(
            w.gather(miner, "IronOre", 0, pack, None, spot),
            Err(EcsrError::ZeroAmount)
        ));
        // A pack on the ground is nobody's.
        let loose = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        w.place_item_on_ground(loose, Facet::Felucca, felucca(50, 51))
            .expect("on the ground");
        let err = w.gather(miner, "IronOre", 1, loose, None, spot);
        assert!(matches!(err, Err(EcsrError::NotCarried { .. })));
        assert_eq!(w.items_in_container(pack).expect("pack"), vec![ore]);
        assert_eq!(w.amount_of(ore), Ok(3));
    }

    #[test]
    fn a_crafter_uses_up_its_logs_and_makes_one_item_all_or_nothing() {
        let mut w = EcsrWorld::new();
        for (name, graphic) in [("Log", 0x1BDD), ("Stool", 0x0A2A)] {
            w.define_item_type(name, &[SnapshotComponent::Body(Body(graphic))])
                .expect("type");
        }
        let carpenter = w
            .spawn_mobile("Jo", Some("Human"), Facet::Felucca, felucca(50, 50), None)
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        w.equip_item(pack, carpenter, Layer::Backpack)
            .expect("equip");
        let spot = Point3D::new(60, 80, 0);
        let logs = w
            .gather(carpenter, "Log", 10, pack, None, spot)
            .expect("logs");
        let used = |amount| UnitsTaken { pile: logs, amount };
        let stool = ItemMade {
            item_type: "Stool".to_string(),
            amount: 1,
            into: pack,
            joins: None,
            at: spot,
        };

        let made = w
            .craft(carpenter, &[used(9)], Some(&stool))
            .expect("a stool");
        let Some(made) = made else {
            panic!("a success makes an item");
        };
        assert_eq!(w.item_graphic(made), Ok(0x0A2A));
        assert_eq!(w.amount_of(logs), Ok(1));
        // Too few logs, or an item no type names: nothing changes.
        let err = w.craft(carpenter, &[used(9)], Some(&stool));
        assert!(matches!(err, Err(EcsrError::TooFewUnits { .. })));
        let chair = ItemMade {
            item_type: "Chair".to_string(),
            ..stool.clone()
        };
        let err = w.craft(carpenter, &[used(1)], Some(&chair));
        assert!(matches!(err, Err(EcsrError::NotAnItemType(_))));
        assert_eq!(w.amount_of(logs), Ok(1));
        // A failure loses the logs and makes nothing; the last log leaves the pack.
        assert_eq!(w.craft(carpenter, &[used(1)], None), Ok(None));
        assert!(!w.contains(logs));
        assert_eq!(w.items_in_container(pack).expect("pack"), vec![made]);
    }

    #[test]
    fn smelted_ingots_join_a_carried_stack_or_start_one() {
        let mut w = EcsrWorld::new();
        for (name, graphic) in [("IronOre", 0x19B9), ("IronIngot", 0x1BF2)] {
            w.define_item_type(name, &[SnapshotComponent::Body(Body(graphic))])
                .expect("type");
        }
        let smith = w
            .spawn_mobile("Jo", Some("Human"), Facet::Felucca, felucca(50, 50), None)
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        w.equip_item(pack, smith, Layer::Backpack).expect("equip");
        let spot = Point3D::new(60, 80, 0);
        let ore = w
            .gather(smith, "IronOre", 5, pack, None, spot)
            .expect("ore");
        let ingots = |joins| ItemMade {
            item_type: "IronIngot".to_string(),
            amount: 4,
            into: pack,
            joins,
            at: spot,
        };
        let used = |amount| UnitsTaken { pile: ore, amount };

        let stack = w
            .craft(smith, &[used(2)], Some(&ingots(None)))
            .expect("smelt")
            .expect("a stack");
        assert_eq!(w.amount_of(stack), Ok(4));
        assert_eq!(
            w.craft(smith, &[used(2)], Some(&ingots(Some(stack)))),
            Ok(Some(stack))
        );
        assert_eq!(w.amount_of(stack), Ok(8));
        assert_eq!(w.amount_of(ore), Ok(1));
        // A stack of another type, or one the craft also uses, takes nothing.
        let err = w.craft(smith, &[used(1)], Some(&ingots(Some(ore))));
        assert!(matches!(err, Err(EcsrError::NotStackable { .. })));
        assert_eq!(w.amount_of(ore), Ok(1));
    }

    #[test]
    fn a_buyer_pays_from_its_piles_and_gets_new_stacks_all_or_nothing() {
        let mut w = EcsrWorld::new();
        w.define_item_type(
            "Torch",
            &[
                SnapshotComponent::Body(Body(0x0F6B)),
                SnapshotComponent::Name(Name("torch".into())),
            ],
        )
        .expect("torch");
        let hero = w
            .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
            .expect("spawn");
        let vendor = w
            .spawn_mobile("Bram", None, Facet::Felucca, felucca(51, 50), None)
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        let bank = w.spawn_item("Bank", None, Some(0x09AB)).expect("bank");
        w.equip_item(pack, hero, Layer::Backpack).expect("equip");
        w.equip_item(bank, hero, Layer::Bank).expect("equip");
        let coins = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
        let saved = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
        w.put_in_container(coins, pack).expect("in pack");
        w.put_in_container(saved, bank).expect("in bank");
        let id = w.require_item(saved).expect("saved");
        w.set_amount(saved, id, 100);
        let spot = Point3D::new(60, 80, 0);
        let torches = |amount| NewStack {
            item_type: "Torch".into(),
            amount,
            at: spot,
        };
        let paid = |pile, amount| UnitsTaken { pile, amount };

        // Two units from a one-coin pile: nothing changes.
        let err = w.vendor_exchange(
            hero,
            vendor,
            &[paid(coins, 1), paid(coins, 1)],
            pack,
            &[torches(2)],
        );
        assert!(matches!(err, Err(EcsrError::TooFewUnits { .. })));
        assert!(w.items_in_container(pack).expect("pack") == vec![coins]);
        // A ware no item type names: nothing changes either.
        let err = w.vendor_exchange(
            hero,
            vendor,
            &[paid(coins, 1)],
            pack,
            &[NewStack {
                item_type: "Nothing".into(),
                amount: 1,
                at: spot,
            }],
        );
        assert!(matches!(err, Err(EcsrError::NotAnItemType(_))));
        // Gold lying on the ground is nobody's to pay with.
        let loose = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
        w.place_item_on_ground(loose, Facet::Felucca, felucca(50, 51))
            .expect("on the ground");
        let err = w.vendor_exchange(hero, vendor, &[paid(loose, 1)], pack, &[torches(1)]);
        assert!(matches!(err, Err(EcsrError::NotCarried { .. })));

        let bought = w
            .vendor_exchange(
                hero,
                vendor,
                &[paid(coins, 1), paid(saved, 15)],
                pack,
                &[torches(2)],
            )
            .expect("buy");
        assert_eq!(bought.len(), 1);
        assert!(!w.contains(coins), "a pile paid out whole is gone");
        assert_eq!(w.item_stack(saved).expect("saved").amount, 85);
        let stack = w.item_stack(bought[0]).expect("torches");
        assert_eq!(
            (stack.item_type.as_deref(), stack.amount),
            (Some("Torch"), 2)
        );
        assert_eq!(
            w.contained_item(bought[0]).expect("in pack").pos,
            Some(spot)
        );

        w.kill(hero).expect("kill");
        let err = w.vendor_exchange(hero, vendor, &[paid(saved, 1)], bank, &[torches(1)]);
        assert!(matches!(err, Err(EcsrError::Dead(_))));
    }

    #[test]
    fn a_trade_swaps_what_each_side_gives_all_or_nothing() {
        let mut w = EcsrWorld::new();
        let player = |w: &mut EcsrWorld, name: &str, x| {
            let mobile = w
                .spawn_mobile(name, Some("Human"), Facet::Felucca, felucca(x, 50), None)
                .expect("spawn");
            let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
            w.equip_item(pack, mobile, Layer::Backpack).expect("equip");
            let gem = w.spawn_item("Gem", None, Some(0x0F26)).expect("gem");
            w.put_in_container_at(gem, pack, Some(Point3D::new(70, 90, 0)))
                .expect("in pack");
            (mobile, pack, gem)
        };
        let (ann, ann_pack, ruby) = player(&mut w, "Ann", 50);
        let (bob, bob_pack, opal) = player(&mut w, "Bob", 51);
        let side = |mobile, pack, gives: &[Serial]| TradeSide {
            mobile,
            pack,
            gives: gives.to_vec(),
        };

        // Bob cannot give what Ann carries, nor Ann the same gem twice.
        let err = w.trade(&side(ann, ann_pack, &[]), &side(bob, bob_pack, &[ruby]));
        assert!(matches!(err, Err(EcsrError::NotCarried { .. })));
        let err = w.trade(
            &side(ann, ann_pack, &[ruby, ruby]),
            &side(bob, bob_pack, &[]),
        );
        assert!(matches!(err, Err(EcsrError::NotCarried { .. })));
        assert_eq!(w.items_in_container(ann_pack).expect("pack"), vec![ruby]);

        w.trade(&side(ann, ann_pack, &[ruby]), &side(bob, bob_pack, &[opal]))
            .expect("trade");
        assert_eq!(w.items_in_container(ann_pack).expect("pack"), vec![opal]);
        assert_eq!(w.items_in_container(bob_pack).expect("pack"), vec![ruby]);
        assert_eq!(
            w.contained_item(ruby).expect("in Bob's pack").pos,
            Some(Point3D::new(70, 90, 0)),
            "an item keeps its spot"
        );

        w.kill(bob).expect("kill");
        let err = w.trade(&side(ann, ann_pack, &[opal]), &side(bob, bob_pack, &[]));
        assert!(matches!(err, Err(EcsrError::Dead(_))));
    }

    #[test]
    fn contained_items_keep_their_gump_spot_and_know_their_root() {
        let mut w = EcsrWorld::new();
        let hero = w
            .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        let pouch = w.spawn_item("Pouch", None, Some(0x0E76)).expect("pouch");
        let chest = w.spawn_item("Chest", None, Some(0x0E40)).expect("chest");
        let gem = w.spawn_item("Gem", None, Some(0x0F26)).expect("gem");
        w.equip_item(pack, hero, Layer::Backpack).expect("equip");
        w.put_in_container_at(pouch, pack, Some(Point3D::new(60, 80, 0)))
            .expect("pouch in pack");
        w.put_in_container(gem, pouch).expect("gem in pouch");
        w.place_item_on_ground(chest, Facet::Felucca, felucca(51, 50))
            .expect("chest on the ground");

        let pouch_in = w.contained_item(pouch).expect("contained");
        assert_eq!(pouch_in.container, pack);
        assert_eq!(pouch_in.graphic, 0x0E76);
        assert_eq!(pouch_in.pos, Some(Point3D::new(60, 80, 0)));
        assert_eq!(w.contained_item(gem).expect("contained").pos, None);
        assert!(matches!(
            w.contained_item(pack),
            Err(EcsrError::NotInContainer(_))
        ));
        assert!(matches!(
            w.contained_item(hero),
            Err(EcsrError::NotAnItem(_))
        ));
        // A gump spot is no tile: the grid never indexes a contained item.
        assert!(!w.grid().contains(pouch));

        let worn = ItemRoot::Worn {
            item: pack,
            mobile: hero,
        };
        assert_eq!(w.item_root(gem).expect("root"), worn);
        assert_eq!(w.item_root(pack).expect("root"), worn);
        assert_eq!(
            w.item_root(chest).expect("root"),
            ItemRoot::Ground {
                item: chest,
                facet: Facet::Felucca,
                pos: felucca(51, 50),
            }
        );

        // Moved to the chest, the pouch takes its contents along and forgets its old spot.
        w.put_in_container(pouch, chest).expect("pouch in chest");
        assert_eq!(w.contained_item(pouch).expect("contained").pos, None);
        assert!(matches!(
            w.item_root(gem).expect("root"),
            ItemRoot::Ground { item, .. } if item == chest
        ));
        w.lift_item(hero, chest).expect("lift");
        assert_eq!(
            w.item_root(gem).expect("root"),
            ItemRoot::Held { mobile: hero }
        );
        let loose = w.spawn_item("Loose", None, None).expect("loose");
        assert_eq!(w.item_root(loose).expect("root"), ItemRoot::Nowhere);
    }

    /// A world with a hero standing at (100, 100) and the `Coin` item type.
    fn coin_world() -> (EcsrWorld, Serial) {
        let mut w = EcsrWorld::new();
        let hero = w
            .spawn_mobile(
                "Hero",
                Some("Human"),
                Facet::Felucca,
                felucca(100, 100),
                None,
            )
            .expect("spawn");
        w.define_item_type(
            "Coin",
            &[
                SnapshotComponent::Name(Name("gold coin".to_string())),
                SnapshotComponent::Body(Body(0x0EED)),
            ],
        )
        .expect("coin type");
        (w, hero)
    }

    #[test]
    fn a_partial_lift_leaves_the_rest_where_the_stack_was() {
        let (mut w, hero) = coin_world();
        let pile = w
            .spawn_ground_item("Coin", Facet::Felucca, felucca(101, 100), 50, Some(0x35))
            .expect("pile");
        let (origin, left) = w.lift_part(hero, pile, Some(20)).expect("lift 20");
        assert_eq!(
            origin,
            LiftOrigin::Ground {
                pos: felucca(101, 100)
            }
        );
        let left = left.expect("a remainder");
        let rest = w.ground_item(left).expect("the rest lies there");
        assert_eq!(
            (rest.pos, rest.amount, rest.hue),
            (felucca(101, 100), 30, 0x35)
        );
        assert_eq!(rest.item_type.as_deref(), Some("Coin"));
        assert_eq!(w.held_item(hero), Some(pile));
        assert_eq!(w.item_stack(pile).expect("held").amount, 20);

        // Back where it came from: no split happens on a rollback, so two stacks lie there.
        w.rollback_held_item(hero).expect("rollback");
        assert_eq!(
            w.items_in_range(Facet::Felucca, felucca(101, 100), 0).len(),
            2
        );

        // Lifting all of it, or more, takes the stack whole.
        for amount in [None, Some(0), Some(30), Some(99)] {
            let (_, left) = w.lift_part(hero, left, amount).expect("lift whole");
            assert_eq!(left, None, "{amount:?}");
            w.rollback_held_item(hero).expect("rollback");
        }
    }

    #[test]
    fn a_partial_lift_from_a_container_leaves_the_rest_at_its_spot() {
        let (mut w, hero) = coin_world();
        let bag = w.spawn_item("Bag", None, Some(0x0E75)).expect("bag");
        w.place_item_on_ground(bag, Facet::Felucca, felucca(101, 100))
            .expect("ground");
        let coins = w
            .spawn_item_in("Coin", bag, Point3D::new(60, 80, 0), 12, None)
            .expect("coins");
        let (_, left) = w.lift_part(hero, coins, Some(5)).expect("lift 5");
        let left = left.expect("a remainder");
        let rest = w.contained_item(left).expect("still in the bag");
        assert_eq!(
            (rest.container, rest.pos, rest.amount),
            (bag, Some(Point3D::new(60, 80, 0)), 7)
        );
        assert_eq!(w.items_in_container(bag).expect("bag"), vec![left]);
    }

    #[test]
    fn a_dropped_stack_joins_a_stack_of_its_type_and_hue() {
        let (mut w, hero) = coin_world();
        let pile = w
            .spawn_ground_item("Coin", Facet::Felucca, felucca(101, 100), 40, None)
            .expect("pile");
        let purse = w
            .spawn_ground_item("Coin", Facet::Felucca, felucca(102, 100), 10, None)
            .expect("purse");
        let red = w
            .spawn_ground_item("Coin", Facet::Felucca, felucca(102, 101), 10, Some(0x21))
            .expect("red");
        let full = w
            .spawn_ground_item(
                "Coin",
                Facet::Felucca,
                felucca(103, 100),
                MAX_STACK - 5,
                None,
            )
            .expect("full");
        let other = w.spawn_item("Gem", None, Some(0x0F13)).expect("gem");
        w.place_item_on_ground(other, Facet::Felucca, felucca(103, 101))
            .expect("ground");

        w.lift_item(hero, purse).expect("lift");
        for refused in [red, full, other, purse] {
            assert_eq!(
                w.drop_item_on_stack(hero, purse, refused),
                Err(EcsrError::NotStackable {
                    item: purse,
                    stack: refused
                }),
                "{refused}"
            );
            assert_eq!(
                w.held_item(hero),
                Some(purse),
                "a refused join keeps it held"
            );
        }
        w.drop_item_on_stack(hero, purse, pile).expect("join");
        assert_eq!(w.ground_item(pile).expect("pile").amount, 50);
        assert!(!w.contains(purse), "the joined item is gone");
        assert_eq!(w.held_item(hero), None);
    }

    #[test]
    fn grid_tracks_spawn_move_containment_and_despawn() {
        let mut w = EcsrWorld::new();
        let hero = w
            .spawn_mobile(
                "Hero",
                Some("Human"),
                Facet::Felucca,
                felucca(100, 100),
                None,
            )
            .expect("spawn");
        let far = w
            .spawn_mobile("Far", None, Facet::Felucca, felucca(400, 400), None)
            .expect("spawn");
        let bag = w.spawn_item("Bag", None, Some(0x0E75)).expect("bag");
        let coin = w.spawn_item("Coin", None, Some(0x0EED)).expect("coin");
        assert!(!w.grid().contains(bag), "unplaced items are not indexed");
        assert!(w.contains(bag), "but they are alive");

        w.place_item_on_ground(bag, Facet::Felucca, felucca(101, 100))
            .expect("ground");
        w.place_item_on_ground(coin, Facet::Felucca, felucca(102, 100))
            .expect("ground");
        assert_eq!(
            w.mobiles_in_range(Facet::Felucca, felucca(100, 100), 18),
            vec![hero]
        );
        assert_eq!(
            w.items_in_range(Facet::Felucca, felucca(100, 100), 18),
            vec![bag, coin]
        );
        assert!(
            w.mobiles_in_range(Facet::Trammel, felucca(100, 100), 18)
                .is_empty()
        );

        w.put_in_container(coin, bag).expect("contain");
        assert_eq!(
            w.items_in_range(Facet::Felucca, felucca(100, 100), 18),
            vec![bag]
        );

        w.move_mobile(far, Direction::North, false).expect("turn");
        w.set_mobile_position(far, Facet::Felucca, felucca(105, 100))
            .expect("teleport");
        assert_eq!(
            w.mobiles_in_range(Facet::Felucca, felucca(100, 100), 18),
            vec![hero, far]
        );
        assert!(w.contains(far));
        w.despawn(far).expect("despawn");
        assert!(!w.grid().contains(far));
        assert!(!w.contains(far), "a despawned serial is gone");
        assert!(
            w.set_mobile_position(hero, Facet::Malas, felucca(9000, 0))
                .is_err()
        );
    }

    #[test]
    fn lift_and_drop_are_transactional() {
        let mut w = EcsrWorld::new();
        let hero = w
            .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        let pouch = w.spawn_item("Pouch", None, Some(0x0E79)).expect("pouch");
        let sword = w
            .spawn_item("Sword", Some("IronLongsword"), None)
            .expect("sword");
        w.equip_item(pack, hero, Layer::Backpack)
            .expect("equip pack");
        w.put_in_container(pouch, pack).expect("pouch in pack");
        w.place_item_on_ground(sword, Facet::Felucca, felucca(51, 50))
            .expect("ground");

        // Lift from the ground: leaves the grid, remembers the origin.
        let origin = w.lift_item(hero, sword).expect("lift");
        assert_eq!(
            origin,
            LiftOrigin::Ground {
                pos: felucca(51, 50)
            }
        );
        assert_eq!(w.held_item(hero), Some(sword));
        assert!(!w.grid().contains(sword));
        assert!(matches!(
            w.lift_item(hero, pouch),
            Err(EcsrError::AlreadyHolding { .. })
        ));

        // Equip on an occupied layer is refused and the sword stays on the cursor.
        w.equip_item(pouch, hero, Layer::OneHanded).expect("occupy");
        assert!(matches!(
            w.drop_item_equip(hero, sword, hero, Layer::OneHanded),
            Err(EcsrError::LayerOccupied { .. })
        ));
        assert_eq!(w.held_item(hero), Some(sword));

        // Rollback puts it back exactly where it was lifted.
        assert_eq!(w.rollback_held_item(hero).expect("rollback"), Some(sword));
        assert_eq!(w.held_item(hero), None);
        assert_eq!(
            w.items_in_range(Facet::Felucca, felucca(51, 50), 0),
            vec![sword]
        );
        assert_eq!(w.lift_origin(sword).expect("known"), None);

        // Lift the pack off the hero and try to drop it into the pouch it holds: a cycle.
        w.put_in_container(pouch, pack).expect("pouch back in pack");
        let origin = w.lift_item(hero, pack).expect("lift pack");
        assert_eq!(
            origin,
            LiftOrigin::Equipped {
                mobile: hero,
                layer: Layer::Backpack
            }
        );
        assert!(matches!(
            w.drop_item_in_container(hero, pack, pouch, None),
            Err(EcsrError::ContainmentCycle { .. })
        ));
        assert_eq!(
            w.held_item(hero),
            Some(pack),
            "a refused drop keeps the item held"
        );
        w.rollback_held_item(hero).expect("rollback");
        assert_eq!(
            w.equipped_items(hero).expect("worn"),
            vec![(pack, Layer::Backpack)],
            "the pack is worn again on its original layer"
        );

        // Disconnect-style despawn of the holder never loses the item.
        w.lift_item(hero, sword).expect("lift again");
        w.despawn(hero).expect("despawn holder");
        assert!(w.grid().contains(sword));
    }

    #[test]
    fn snapshot_round_trips_losslessly() {
        let mut w = EcsrWorld::new();
        let hero = w
            .spawn_mobile("Hero", Some("Human"), Facet::Trammel, felucca(10, 20), None)
            .expect("spawn");
        let foe = w
            .spawn_mobile("Foe", None, Facet::Trammel, felucca(12, 20), Some(0x0009))
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        let sword = w
            .spawn_item("Sword", Some("IronLongsword"), None)
            .expect("sword");
        let gem = w.spawn_item("Gem", None, Some(0x0F10)).expect("gem");
        w.equip_item(pack, hero, Layer::Backpack).expect("equip");
        w.put_in_container(sword, pack).expect("contain");
        w.place_item_on_ground(gem, Facet::Trammel, felucca(11, 20))
            .expect("ground");
        w.lift_item(hero, gem).expect("held across a save");
        w.set_hostile(hero, foe).expect("hostile");
        w.join_faction(hero, "Britain").expect("join");
        w.join_faction(hero, "Miners").expect("join");
        w.set_war_mode(foe, true).expect("war");

        let snapshot = w.snapshot();
        let restored = EcsrWorld::from_snapshot(&snapshot).expect("restore");
        assert_eq!(restored.snapshot(), snapshot, "restore is lossless");

        assert!(restored.are_hostile(foe, hero).expect("symmetric"));
        assert!(restored.is_member_of(hero, "Miners").expect("faction"));
        assert_eq!(
            restored.items_in_container(pack).expect("pack"),
            vec![sword]
        );
        assert_eq!(restored.held_item(hero), Some(gem));
        assert_eq!(
            restored.stats_of(hero).expect("stats").map(|s| s.str_val),
            Some(60),
            "inherited through the restored IsA link"
        );
        assert_eq!(
            restored.mobiles_in_range(Facet::Trammel, felucca(10, 20), 5),
            vec![hero, foe]
        );
        let mut next = restored;
        let fresh = next.spawn_item("New", None, None).expect("alloc");
        assert!(fresh.raw() > gem.raw(), "serial cursors survive");

        let mut broken = snapshot.clone();
        broken.format_version += 1;
        assert!(EcsrWorld::from_snapshot(&broken).is_err());
        let mut dup = snapshot;
        dup.entities.push(dup.entities[0].clone());
        assert!(EcsrWorld::from_snapshot(&dup).is_err());
    }

    #[test]
    fn mirror_entanglement_couples_decays_and_cleans_up_on_despawn() {
        let mut w = EcsrWorld::new();
        let pos = felucca(1495, 1629);
        let charter = w
            .spawn_item("guild charter", None, Some(0x14F0))
            .expect("charter");
        w.place_item_on_ground(charter, Facet::Felucca, pos)
            .expect("place charter");
        let wisp = w
            .spawn_mirror_spirit(
                "Charter Wisp",
                0x003A,
                Facet::Felucca,
                Facet::Malas,
                pos,
                0x0480,
                1000,
            )
            .expect("spawn wisp");
        let shade = w
            .spawn_mirror_spirit(
                "Archive Shade",
                0x001A,
                Facet::Felucca,
                Facet::Malas,
                pos,
                0x0480,
                800,
            )
            .expect("spawn shade");

        assert!(matches!(
            w.entangle_entities(charter, charter),
            Err(EcsrError::SelfEntanglement(_))
        ));
        assert!(matches!(
            w.entangle_entities(charter, Serial::new(0x3FFF_1234)),
            Err(EcsrError::UnknownSerial(_))
        ));

        w.entangle_entities(charter, wisp).expect("entangle wisp");
        w.entangle_entities(wisp, shade).expect("chain shade");
        assert!(w.are_entangled(wisp, charter).expect("symmetric"));
        assert!(w.are_entangled(shade, wisp).expect("symmetric"));

        // Perturb through Latent -> Resonant -> Manifest -> Ruptured.
        let c1 = w
            .propagate_mirror_perturbation(charter, 420)
            .expect("perturb 1");
        assert_eq!(c1.affected_spirits, vec![wisp, shade]);
        assert_eq!(c1.phase_transitions.len(), 1);
        assert_eq!(c1.phase_transitions[0].to, MirrorPhase::Resonant);
        assert_eq!(w.mirror_spirit(wisp).expect("wisp").resonance, 420);
        assert_eq!(w.mirror_spirit(shade).expect("shade").resonance, 168);
        let echo = w.inspect_mirror_echo(charter).expect("echo");
        assert!(
            echo.contains("Resonant across the Malas veil (resonance 420/1000)"),
            "{echo}"
        );

        let c2 = w
            .propagate_mirror_perturbation(charter, 280)
            .expect("perturb 2");
        assert_eq!(c2.phase_transitions.len(), 2); // wisp -> Manifest (700), shade -> Resonant (280)
        assert_eq!(
            w.mirror_spirit(wisp).expect("wisp").phase,
            MirrorPhase::Manifest
        );
        assert_eq!(
            w.mobile_snapshot(wisp).expect("wisp snap").hue,
            MirrorPhase::Manifest.spectral_hue()
        );

        let c3 = w
            .propagate_mirror_perturbation(charter, 300)
            .expect("perturb 3");
        assert_eq!(c3.ruptured_spirits, vec![wisp]);
        assert_eq!(
            w.mirror_spirit(wisp).expect("wisp").phase,
            MirrorPhase::Ruptured
        );
        assert!(
            w.inspect_mirror_echo(charter)
                .expect("ruptured echo")
                .contains("Ruptured")
        );

        // Decay lowers non-ruptured shade while sustaining ruptured wisp.
        let decayed = w.step_mirror_resonance(200);
        assert_eq!(decayed.len(), 1);
        assert_eq!(decayed[0].spirit, shade);
        assert_eq!(decayed[0].to, MirrorPhase::Latent);
        assert_eq!(w.mirror_spirit(wisp).expect("wisp").resonance, 1000);
        assert_eq!(w.mirror_spirit(shade).expect("shade").resonance, 200);

        // Severing removes both directions; despawning also auto-cleans via Flecs.
        w.sever_entanglement(wisp, shade).expect("sever");
        assert!(!w.are_entangled(shade, wisp).expect("severed"));
        w.despawn(charter).expect("despawn charter");
        assert!(!w.contains(charter));
        assert!(w.entangled_entities(wisp).expect("wisp").is_empty());
    }

    #[test]
    fn dense_social_relations_collectives_crises_and_despawn_round_trip() {
        let mut w = EcsrWorld::new();
        w.set_fact_recording(true);
        let baseline_snap = w.snapshot();

        let alice = w
            .spawn_mobile(
                "Alice",
                Some("Human"),
                Facet::Felucca,
                felucca(100, 100),
                None,
            )
            .expect("alice");
        let bob = w
            .spawn_mobile(
                "Bob",
                Some("Human"),
                Facet::Felucca,
                felucca(102, 100),
                None,
            )
            .expect("bob");
        let carol = w
            .spawn_mobile(
                "Carol",
                Some("Human"),
                Facet::Felucca,
                felucca(104, 100),
                None,
            )
            .expect("carol");
        let charter = w
            .spawn_item("GuildCharter", None, Some(0x14F0))
            .expect("charter");

        // First-class flat-ontology collectives (nested) & crisis.
        let guild = w
            .spawn_collective("MerchantsGuild", "guild")
            .expect("guild");
        let polity = w
            .spawn_collective("BritainPolity", "polity")
            .expect("polity");
        assert!(guild.is_social());
        assert!(polity.is_social());
        assert!(w.require_mobile(guild).is_err());
        assert!(w.require_item(guild).is_err());

        let crisis = w
            .spawn_crisis(
                "GoblinIncursion",
                Some(Facet::Felucca),
                felucca(120, 120),
                24,
                300,
                CrisisStage::Seed,
            )
            .expect("crisis");
        assert!(crisis.is_social());
        w.set_crisis_stage(crisis, CrisisStage::Escalation, Some(650))
            .expect("stage");
        assert_eq!(
            w.crisis(crisis).expect("crisis"),
            Some(Crisis {
                stage: CrisisStage::Escalation,
                intensity: 650,
                center: felucca(120, 120),
                radius: 24,
            })
        );

        // Dense relations: Knows, Opinion (clamped), Owes, TradesWith, CollectiveMember.
        w.set_knows(alice, bob).expect("knows");
        w.set_knows(alice, carol).expect("knows");
        assert!(w.knows(alice, bob).expect("alice knows bob"));
        assert!(!w.knows(bob, alice).expect("directed"));
        assert_eq!(w.who_knows(bob).expect("who knows bob"), vec![alice]);
        assert_eq!(w.known_by(alice).expect("known by alice"), vec![bob, carol]);

        w.set_opinion(alice, bob, 1500).expect("clamped max");
        w.set_opinion(bob, alice, -1500).expect("clamped min");
        w.set_opinion(carol, guild, 400).expect("external opinion");
        assert_eq!(w.opinion_of(alice, bob).expect("op"), Some(1000));
        assert_eq!(w.opinion_of(bob, alice).expect("op"), Some(-1000));

        w.set_owes(bob, guild, 250).expect("owes");
        w.set_owes(guild, polity, 100).expect("collective owes");
        w.set_owes(carol, alice, 50).expect("external owes member");
        assert_eq!(w.owes(bob, guild).expect("owes"), Some(250));
        assert_eq!(w.owes(guild, polity).expect("owes"), Some(100));

        w.set_trades_with(alice, bob).expect("trades");
        assert!(w.trades_with(alice, bob).expect("trades"));

        // Nested memberships: mobiles, an item (charter), and nested collective!
        w.join_collective(alice, guild, CollectiveRole::Founder)
            .expect("founder");
        w.join_collective(bob, guild, CollectiveRole::Member)
            .expect("member");
        w.join_collective(charter, guild, CollectiveRole::Dependent)
            .expect("item member");
        w.join_collective(guild, polity, CollectiveRole::Agent)
            .expect("nested collective");
        w.set_hostile(carol, guild).expect("carol hostile to guild");
        w.set_hostile(guild, crisis)
            .expect("guild hostile to crisis");

        assert_eq!(
            w.collective_role(alice, guild).expect("role"),
            Some(CollectiveRole::Founder)
        );
        assert_eq!(
            w.collective_members(guild).expect("members"),
            vec![
                (alice, CollectiveRole::Founder),
                (bob, CollectiveRole::Member),
                (charter, CollectiveRole::Dependent),
            ]
        );

        let agg = w
            .recompute_collective_aggregates(guild)
            .expect("aggregates");
        assert_eq!(agg.member_count, 3);
        // Alice->Bob (+1000) and Bob->Alice (-1000) cancel to 0 cohesion.
        assert_eq!(agg.cohesion, 0);
        // Bob owes guild (250) + Carol (non-member) owes Alice (50) - guild owes polity (100) = 200.
        assert_eq!(agg.wealth, 200);
        // Carol (non-member) opinion of guild is 400.
        assert_eq!(agg.reputation, 400);
        // Carol hostile to guild (100) + Crisis hostile to guild (100) + Crisis intensity 650 / 2 (325) = 525.
        assert_eq!(agg.threat, 525);

        // Snapshot & fact replay parity.
        let facts = w.drain_facts();
        let snap = w.snapshot();
        let restored = EcsrWorld::from_snapshot(&snap).expect("restore");
        assert_eq!(restored.snapshot(), snap);
        assert_eq!(restored.opinion_of(alice, bob).expect("op"), Some(1000));
        assert_eq!(restored.owes(guild, polity).expect("owes"), Some(100));
        assert_eq!(
            restored.collective_role(guild, polity).expect("nested"),
            Some(CollectiveRole::Agent)
        );

        let mut replayed = EcsrWorld::from_snapshot(&baseline_snap).expect("baseline");
        for f in &facts {
            replayed.apply_fact(f).expect("apply fact");
        }
        assert_eq!(replayed.snapshot(), snap);

        // Despawn a target of DontFragment pairs (bob) and verify clean cleanup & replay.
        w.set_fact_recording(true);
        w.despawn(bob).expect("despawn bob");
        assert!(w.knows(alice, bob).is_err());
        assert_eq!(w.known_by(alice).expect("known_by"), vec![carol]);
        assert!(w.opinion_of(alice, bob).is_err());
        assert_eq!(
            w.collective_members(guild).expect("members"),
            vec![
                (alice, CollectiveRole::Founder),
                (charter, CollectiveRole::Dependent),
            ]
        );

        let post_despawn_facts = w.drain_facts();
        let mut replayed2 = EcsrWorld::from_snapshot(&snap).expect("snap");
        for f in &post_despawn_facts {
            replayed2.apply_fact(f).expect("apply despawn");
        }
        assert_eq!(replayed2.snapshot(), w.snapshot());
    }

    #[test]
    fn physical_claims_lifecycle_inspection_custody_and_destruction() {
        let mut w = EcsrWorld::new();
        w.set_fact_recording(true);
        let start = w.snapshot();

        let guildmaster = w
            .spawn_mobile(
                "Guildmaster",
                Some("Human"),
                Facet::Felucca,
                felucca(100, 100),
                None,
            )
            .expect("guildmaster");
        let debtor = w
            .spawn_mobile(
                "Debtor",
                Some("Human"),
                Facet::Felucca,
                felucca(102, 100),
                None,
            )
            .expect("debtor");
        let thief = w
            .spawn_mobile(
                "Thief",
                Some("Human"),
                Facet::Felucca,
                felucca(104, 100),
                None,
            )
            .expect("thief");
        let chest = w
            .spawn_item("Strongbox", None, Some(0x0E42))
            .expect("chest");
        w.place_item_on_ground(chest, Facet::Felucca, felucca(100, 101))
            .expect("chest on ground");
        let pack = w.spawn_item("Backpack", None, Some(0x0E75)).expect("pack");
        w.equip_item(pack, thief, Layer::Backpack)
            .expect("equip pack");

        // Issue & seal an authentic debt IOU inside the strongbox.
        let iou = w
            .issue_document(
                guildmaster,
                Some("contract"),
                "Debt IOU: 500gp",
                ClaimRecord {
                    subject: debtor,
                    beneficiary: guildmaster,
                    obligation_amount: 500,
                    claim_label: "Debt IOU: 500gp".to_string(),
                    revoked: false,
                },
                DocumentPlacement::Container { container: chest },
            )
            .expect("issue");
        assert_eq!(w.claims_backing(debtor).expect("backing"), vec![iou]);
        assert_eq!(w.issued_by(iou).expect("issued"), Some(guildmaster));

        let unsealed = w.inspect_claim(iou, 500).expect("inspect unsealed");
        assert_eq!(unsealed.verdict, SealVerdict::Unsealed);
        assert!(!unsealed.appears_enforceable);
        assert!(!unsealed.objectively_authentic);
        assert_eq!(
            unsealed.holder,
            ClaimControl::OnGround {
                facet: Facet::Felucca,
                pos: felucca(100, 101),
                via_container: Some(chest),
            }
        );

        w.seal_document(guildmaster, iou).expect("seal");
        let authentic = w.inspect_claim(iou, 200).expect("inspect sealed");
        assert_eq!(authentic.verdict, SealVerdict::AuthenticIntact);
        assert!(authentic.appears_enforceable);
        assert!(authentic.objectively_authentic);

        // Thief lifts IOU (held on cursor), then drops into backpack.
        w.lift_item(thief, iou).expect("lift iou");
        assert_eq!(
            w.effective_claim_holder(iou).expect("cursor holder"),
            ClaimControl::HeldOnCursor {
                mobile: thief,
                via_container: None,
            }
        );
        w.drop_item_in_container(thief, iou, pack, None)
            .expect("pack iou");
        assert_eq!(
            w.effective_claim_holder(iou).expect("pack holder"),
            ClaimControl::PossessedBy {
                mobile: thief,
                via_container: Some(pack),
            }
        );

        // Thief forges a replacement with quality 650.
        let forged = w
            .forge_document(
                thief,
                guildmaster,
                Some("deed"),
                "Forged Debt IOU: 500gp",
                ClaimRecord {
                    subject: debtor,
                    beneficiary: thief,
                    obligation_amount: 500,
                    claim_label: "Forged Debt IOU: 500gp".to_string(),
                    revoked: false,
                },
                650,
                DocumentPlacement::Container { container: chest },
            )
            .expect("forge");
        assert_eq!(w.issued_by(forged).expect("forged by"), Some(thief));
        let fooled = w.inspect_claim(forged, 500).expect("fooled");
        assert_eq!(
            fooled.verdict,
            SealVerdict::ConvincingForgery { quality: 650 }
        );
        assert!(fooled.appears_enforceable);
        assert!(!fooled.objectively_authentic);

        let caught = w.inspect_claim(forged, 800).expect("caught");
        assert_eq!(
            caught.verdict,
            SealVerdict::DetectedForgery { quality: 650 }
        );
        assert!(!caught.appears_enforceable);
        assert!(!caught.objectively_authentic);
        assert!(caught.description.contains("COUNTERFEIT"));

        // Breaking the authentic seal invalidates it; destroying the item clears BackedBy.
        w.break_seal(thief, iou).expect("break seal");
        let broken = w.inspect_claim(iou, 200).expect("broken");
        assert_eq!(broken.verdict, SealVerdict::AuthenticBroken);
        assert!(!broken.appears_enforceable);

        w.destroy_item(iou).expect("destroy iou");
        assert!(!w.contains(iou));
        assert_eq!(w.claims_backing(debtor).expect("backing"), vec![forged]);

        // Snapshot + fact replay round-trip identically.
        let snap = w.snapshot();
        let restored = EcsrWorld::from_snapshot(&snap).expect("restore");
        assert_eq!(restored.snapshot(), snap);

        let facts = w.drain_facts();
        let mut replayed = EcsrWorld::from_snapshot(&start).expect("start");
        for fact in &facts {
            replayed.apply_fact(fact).expect("apply fact");
        }
        assert_eq!(replayed.snapshot(), snap);
    }
}
