//! Flecs v4 world wrapper implementing Not-a-Tree relational RPG operations and Serial indexing.

mod atmosphere;
mod barriers;
mod body_scale;
mod characters;
mod chronicle;
mod combat;
mod creatures;
mod documents;
mod doors;
mod drag;
mod economy;
mod entities;
mod epitaphs;
mod essences;
mod explorers;
mod floor_plan;
mod grapple;
mod items;
mod labyrinth;
mod litter;
mod miasma;
mod minds;
mod mirror;
mod mobiles;
mod observers;
mod persistence;
mod physical_verbs;
mod prefabs;
mod queries;
mod repairs;
mod rests;
mod skills;
mod social;
mod stables;
mod structures;
pub(crate) mod systems;
mod tales;
mod taxes;
use entities::{
    TAG_RELATIONS, add_relation_with_data, has_relation, relation_target, remove_owned_component,
    remove_relation, validate_relation_data,
};
pub use essences::{
    ESSENCE_CAST_COOLDOWN_TICKS, ESSENCE_CAST_RANGE, ESSENCE_CAST_TAMING_GAIN, EssenceCastOutcome,
    EssencePassiveBonus, essence_active_is_utility, essence_cast_soul_cost, essence_drift_chance,
    essence_strike_damage, essence_will_drift,
};
pub use explorers::{DungeonRefusal, KnockoutOutcome};
pub use grapple::{GRAPPLE_STAMINA, HOLD_STAMINA};
pub use labyrinth::{
    BLUE_PORTAL_HUE, DESCENT_HUE, LabyrinthStart, PORTAL_GRAPHIC, RED_PORTAL_HUE, RIFT_EXIT_HUE,
    RIFT_PORTAL_HUE, floor_facet,
};
use persistence::{apply_components, owned_components};
pub use physical_verbs::{
    BASE_MOBILE_WEIGHT, LEAP_RANGE, LEAP_STAMINA, SCRUTINIZE_MAX_RANGE, ScrutinyReport,
    ShoveOutcome, TAUNT_RANGE, TAUNT_STAMINA, THROW_BASE_RANGE, THROW_MAX_RANGE, ThrowOutcome,
    hp_band, throw_impact_intensity,
};
use prefabs::checked_prefab_definition;
pub use stables::{PET_NAME_MAX, is_pet_name};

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
    AlliedWith, Amount, AuthoritySeal, BackedBy, Barrier, Body, BodyScale, ChronicleEntry,
    ClaimRecord, Collective, CollectiveMember, CollectiveRole, CollectiveTag, ContainedIn,
    ControlledBy, Creature, Crisis, CrisisStage, CrisisTag, Dead, Door, EntangledWith, EquipSlot,
    EquippedBy, Facing, GrappledBy, HUNGER_MAX, HeldBy, Hidden, HostileTo, Hue, Hunger, InFacet,
    IssuedBy, ItemTag, KnownMurders, Knows, LiftOrigin, MaterialProps, MaterialState, MemberOf,
    Mind, MindTier, MirrorPhase, MirrorSpirit, MobileTag, Murders, Name, OPINION_MAX, OPINION_MIN,
    Opinion, Owes, POISON_LEVEL_MAX, PetOrder, PlayerCharacter, Poisoned, Position, RiddenBy,
    RuleKey, SerialComponent, Skills, StabledBy, StatLocks, Stats, Targeting, TerrainMark,
    TradesWith, Vitals, WarMode, Weight, WildName, mount_item,
};
use crate::fact::{ComponentKind, Fact};
use crate::snapshot::{
    PrefabSnapshot, RelationData, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION,
    SerialCursors, SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
use crate::spatial::SharedGrid;
use queries::CachedQueries;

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
    UnknownSkill(u16),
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
    /// The document already bears an [`AuthoritySeal`], whole or broken.
    #[error("{0} already bears an authority seal")]
    AlreadySealed(Serial),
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
    /// Only a corpse decays (RFC-0023), or a fixture the shard laid (RFC-0044).
    #[error("{0} is neither a corpse nor a fixture")]
    NotACorpse(Serial),
    /// Only what a player left on the ground decays, and once its time is up (RFC-0021 §6).
    #[error("{0} is not due to decay")]
    NotDue(Serial),
    /// A document, evidence or what another entity depends on never decays (RFC-0021 §6).
    #[error("{0} is kept for good")]
    KeptForGood(Serial),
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
    /// A pet in a stable takes no orders, is not ridden and is not fought (RFC-0032 §5).
    #[error("{0} is in a stable")]
    Stabled(Serial),
    /// Only a pet in a stable is claimed (RFC-0032 §5).
    #[error("{0} is not in a stable")]
    NotStabled(Serial),
    /// A pet goes into a stable with nothing in its pack (RFC-0032 §5).
    #[error("{0} still carries something")]
    PetLoaded(Serial),
    /// A pet in a fight is taken into no stable (RFC-0032 §5).
    #[error("{0} is fighting")]
    PetFighting(Serial),
    /// A pet's name is a few letters (RFC-0032 §6).
    #[error("{0:?} is no name for a pet")]
    NotAPetName(String),
    /// What the rules know something by never changes (RFC-0053).
    #[error("{0} has a rule key already")]
    HasRuleKey(Serial),
    /// A mobile with `BodyScale > 135` cannot enter a narrow passage (RFC-0040, RFC-0041 §1).
    #[error("{0} is too large to enter a narrow passage")]
    NarrowPassageBlocked(Serial),
    /// Something stands in the way (RFC-0040 §1).
    #[error("something bars the way of {0}")]
    Barred(Serial),
    /// Whoever is held takes no step, and nobody is in two holds at once (RFC-0041 §3).
    #[error("{0} is in a hold")]
    Grappled(Serial),
    /// A building cannot go up or change like that (RFC-0065).
    #[error("no such change to a building: {0}")]
    Structure(String),
    /// A Dungeon-and-Stone change the world refuses (RFC-0033).
    #[error(transparent)]
    Dungeon(#[from] DungeonRefusal),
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
/// What the name of a corpse starts with; the name of the fallen follows it.
pub const CORPSE_NAME_PREFIX: &str = "corpse of ";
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
    /// What the shard's rules know it by, if by anything (RFC-0053).
    pub rule_key: Option<RuleKey>,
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
    /// Held where it stands (see [`EcsrWorld::grappled_by`]).
    pub held: bool,
    /// Visual and physical body scale percentage (`50..=250`, default `100`; RFC-0041 §1).
    pub body_scale: u16,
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
const INSTANCE_ONLY: [ComponentKind; 45] = [
    ComponentKind::RuleKey,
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
    ComponentKind::WildName,
    ComponentKind::Hidden,
    ComponentKind::Poisoned,
    ComponentKind::MiasmaProtection,
    ComponentKind::Barrier,
    ComponentKind::Door,
    ComponentKind::ExplorerProgress,
    ComponentKind::Downed,
    ComponentKind::Permadead,
    ComponentKind::Epitaph,
    ComponentKind::ExecuteCooldown,
    ComponentKind::InnRest,
    ComponentKind::LabyrinthCycle,
    ComponentKind::PortalGate,
    ComponentKind::FloorRule,
    ComponentKind::CycleEntry,
    ComponentKind::EssenceDrop,
    ComponentKind::FragmentStone,
    ComponentKind::Litter,
    ComponentKind::NarrowPassage,
    ComponentKind::Space,
    ComponentKind::Opening,
    ComponentKind::Tale,
    ComponentKind::StructureRoot,
    ComponentKind::BlueprintKey,
    ComponentKind::SpaceCell,
    ComponentKind::BoundarySegment,
    ComponentKind::WallPortal,
    ComponentKind::AirtightDirty,
    ComponentKind::CellAtmosphere,
    ComponentKind::VerticalLink,
];

/// What an item type may own: the look its items share (RFC-0021), and the grade of a magic
/// stone type (RFC-0033 §3.1).
const ITEM_TYPE_KINDS: [ComponentKind; 5] = [
    ComponentKind::Body,
    ComponentKind::Hue,
    ComponentKind::Name,
    ComponentKind::Weight,
    ComponentKind::MagicStone,
];

/// What a spawnable ground item prefab may own (RFC-0021 look + RFC-0006 material properties,
/// and a magic stone's grade, RFC-0033 §3.1).
const ITEM_SPAWNABLE_KINDS: [ComponentKind; 6] = [
    ComponentKind::Body,
    ComponentKind::Hue,
    ComponentKind::MagicStone,
    ComponentKind::MaterialProps,
    ComponentKind::Name,
    ComponentKind::Weight,
];

/// Whether `name` can name a prefab: 1 to 64 ASCII letters, digits or underscores, starting
/// with a letter. Prefab names are Flecs entity names and op-log keys, so they stay plain.
#[must_use]
pub fn is_valid_prefab_name(name: &str) -> bool {
    name.len() <= 64
        && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Flecs v4 ECSR world encapsulating all entities, relationships, prefabs, and serial lookups.
pub struct EcsrWorld {
    /// Hot-path queries, built once (RFC-0033 §4.1). Declared before `world` so they drop
    /// first: Flecs refuses to free a world that queries still reference.
    pub(crate) queries: CachedQueries,
    pub(crate) world: World,
    pub(crate) serials: SerialAllocator,
    pub(crate) by_serial: BTreeMap<Serial, Entity>,
    pub(crate) facets: BTreeMap<Facet, Entity>,
    pub(crate) factions: BTreeMap<String, Entity>,
    pub(crate) prefabs: BTreeMap<String, Entity>,
    /// Kept current by the observers of [`observers`] (RFC-0033 §4.2).
    pub(crate) grid: SharedGrid,
    /// What players left on the ground, in the order it goes; kept by an observer too.
    pub(crate) dues: litter::SharedDues,
    /// Chunked spatial index of BIM-lite [`StructureRoot`] footprints, kept current by Flecs
    /// observers in [`structures::observe_structures`] (RFC-0065).
    pub(crate) structure_index: structures::SharedStructureIndex,
    /// Facts emitted since the last drain; `None` while recording is off.
    pub(crate) facts: Option<Vec<Fact>>,
    /// Ground marks laid since [`Self::take_new_marks`] last took them. Not world state.
    pub(crate) new_marks: Vec<Serial>,
    /// Ground marks removed since [`Self::take_gone_marks`] last took them. Not world state.
    pub(crate) gone_marks: Vec<(Serial, Facet, Point3D)>,
    /// What landed at the feet of whoever had it, since [`Self::take_fallen_at_feet`] last took
    /// it. Not world state.
    pub(crate) fallen_at_feet: Vec<Serial>,
    /// The planning systems' clock and queue (RFC-0033 §4.3).
    pub(crate) systems: systems::Systems,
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
        world.component::<StabledBy>().add(flecs::Exclusive);
        world.component::<GrappledBy>().add(flecs::Exclusive);
        world.component::<HostileTo>().add(flecs::Symmetric);
        world.component::<AlliedWith>().add(flecs::Symmetric);
        world.component::<EntangledWith>().add(flecs::Symmetric);

        // Dense social & economic relations (RFC-0018 §6): sparse non-fragmenting storage so
        // thousands of pairs per mobile/collective never fragment archetype tables.
        world.component::<Knows>().add(flecs::DontFragment);
        world.component::<Opinion>().add(flecs::DontFragment);
        world.component::<KnownMurders>().add(flecs::DontFragment);
        world.component::<Owes>().add(flecs::DontFragment);
        world.component::<TradesWith>().add(flecs::DontFragment);
        world
            .component::<CollectiveMember>()
            .add(flecs::DontFragment);
        explorers::register_components(&world);
        essences::register_components(&world);
        tales::register_components(&world);
        structures::register_components(&world);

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

        let grid = SharedGrid::new();
        observers::observe_grid(&world, &grid, &facets);
        let dues = litter::observe_litter(&world);
        let structure_index = structures::SharedStructureIndex::new();
        structures::observe_structures(&world, &structure_index, &facets);
        let systems = systems::register(&world, &facets, &structure_index);
        Self {
            queries: CachedQueries::new(&world),
            world,
            serials: SerialAllocator::new(),
            by_serial: BTreeMap::new(),
            facets,
            factions: BTreeMap::new(),
            prefabs,
            grid,
            dues,
            structure_index,
            facts: None,
            new_marks: Vec::new(),
            gone_marks: Vec::new(),
            fallen_at_feet: Vec::new(),
            systems,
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
                self.spawn_entity(serial, *mobile, prefab.as_deref());
                self.serials.observe(serial);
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
                self.spawn_social_entity(serial, prefab.as_deref());
                self.serials.observe(serial);
            }
            Fact::Despawn { serial } => self.despawn_entity(*serial)?,
            Fact::SetComponent { serial, component } => {
                let id = self.lookup_id(*serial)?;
                self.set_component(*serial, id, component.clone());
            }
            Fact::RemoveComponent { serial, kind } => {
                let id = self.lookup_id(*serial)?;
                self.remove_component(*serial, id, *kind);
            }
            Fact::AddRelation(relation) => {
                validate_relation_data(relation.kind, relation.data)
                    .map_err(EcsrError::InvalidFact)?;
                let id = self.lookup_id(relation.subject)?;
                let target = self.resolve_target(&relation.target)?;
                self.relate_with_data(relation.subject, id, relation.kind, target, relation.data);
            }
            Fact::RemoveRelation(relation) => {
                let id = self.lookup_id(relation.subject)?;
                let target = self.resolve_target(&relation.target)?;
                remove_relation(self.world.entity_from_id(id), relation.kind, target);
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
            creatures: usize::try_from(self.queries.creatures.count()).unwrap_or(0),
            tables: usize::try_from(info.table_count).unwrap_or(0),
            pair_ids: usize::try_from(info.pair_id_count).unwrap_or(0),
            component_ids: usize::try_from(info.component_id_count).unwrap_or(0),
        }
    }
    // ---- Dense Social & Economic Relations (`DontFragment`, RFC-0018 §6) ----

    /// Returns the live Flecs archetype table count (used to verify `DontFragment` prevents
    /// table explosion in RFC-0018 §6 experiments).
    #[must_use]
    pub fn flecs_table_count(&self) -> i32 {
        self.world.info().table_count
    }
}

pub(crate) fn owned_components_for_prefab(view: EntityView<'_>) -> Vec<SnapshotComponent> {
    owned_components(view)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;
