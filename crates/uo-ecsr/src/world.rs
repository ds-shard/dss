//! Flecs v4 world wrapper implementing Not-a-Tree relational RPG operations and Serial indexing.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use flecs_ecs::prelude::*;
use thiserror::Error;
use uo_types::{Direction, Facet, Layer, Notoriety, Point3D, Serial, SkillLock};

use crate::command::DocumentPlacement;
use crate::components::{
    AlliedWith, Amount, AuthoritySeal, BackedBy, Body, ClaimRecord, ContainedIn, Creature,
    EquipSlot, EquippedBy, Facing, HeldBy, HostileTo, Hue, InFacet, IssuedBy, ItemTag, LiftOrigin,
    MemberOf, MobileTag, Name, PlayerCharacter, Position, SerialComponent, Skills, Stats,
    Targeting, Vitals, WarMode, Weight,
};
use crate::fact::{ComponentKind, Fact};
use crate::snapshot::{
    PrefabSnapshot, RelationKind, RelationTarget, SNAPSHOT_FORMAT_VERSION, SerialCursors,
    SnapshotComponent, SnapshotEntity, SnapshotRelation, WorldSnapshot,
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
    /// The item is not lying on the ground.
    #[error("{0} is not on the ground")]
    NotOnGround(Serial),
    /// The prefab is not an item type: it owns more than an item's look (the `Human` prefab
    /// owns `Stats`, for one).
    #[error("{0} is not an item type")]
    NotAnItemType(String),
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
}

/// Maximum forged seal craftsmanship quality (`0..=1000`, matching UO skill scale).
pub const MAX_SEAL_QUALITY: u16 = 1000;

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

/// Monotonic allocator respecting UO's strict Mobile vs. Item serial ranges.
#[derive(Debug, Clone)]
pub struct SerialAllocator {
    next_mobile: u32,
    next_item: u32,
}

impl Default for SerialAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl SerialAllocator {
    /// Creates an allocator starting at the first valid UO mobile & item serials.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_mobile: Serial::MOBILE_MIN,
            next_item: Serial::ITEM_MIN,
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

    /// Moves the cursor of `serial`'s range past it, so a replayed spawn is never handed out
    /// again.
    pub(crate) fn observe(&mut self, serial: Serial) {
        let next = serial.raw().saturating_add(1);
        if serial.is_mobile() {
            self.next_mobile = self.next_mobile.max(next);
        } else if serial.is_item() {
            self.next_item = self.next_item.max(next);
        }
    }

    /// The next serials this allocator would hand out.
    #[must_use]
    pub const fn cursors(&self) -> SerialCursors {
        SerialCursors {
            next_mobile: self.next_mobile,
            next_item: self.next_item,
        }
    }

    /// Resumes allocation from saved cursors.
    #[must_use]
    pub const fn from_cursors(cursors: SerialCursors) -> Self {
        Self {
            next_mobile: cursors.next_mobile,
            next_item: cursors.next_item,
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
/// many units its stack holds, and entity-specific claim/seal records.
const INSTANCE_ONLY: [ComponentKind; 7] = [
    ComponentKind::Position,
    ComponentKind::EquipSlot,
    ComponentKind::LiftOrigin,
    ComponentKind::PlayerCharacter,
    ComponentKind::Amount,
    ComponentKind::ClaimRecord,
    ComponentKind::AuthoritySeal,
];

/// What an item type may own: the look its items share (RFC-0021).
const ITEM_TYPE_KINDS: [ComponentKind; 4] = [
    ComponentKind::Body,
    ComponentKind::Hue,
    ComponentKind::Name,
    ComponentKind::Weight,
];

/// Whether a prefab owning `components` is an item type.
fn is_item_type_definition(components: &[SnapshotComponent]) -> bool {
    components
        .iter()
        .all(|c| ITEM_TYPE_KINDS.contains(&c.kind()))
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
    world: World,
    serials: SerialAllocator,
    by_serial: BTreeMap<Serial, Entity>,
    facets: BTreeMap<Facet, Entity>,
    factions: BTreeMap<String, Entity>,
    prefabs: BTreeMap<String, Entity>,
    grid: SpatialGrid,
    /// Facts emitted since the last drain; `None` while recording is off.
    facts: Option<Vec<Fact>>,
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
        world.component::<HostileTo>().add(flecs::Symmetric);
        world.component::<AlliedWith>().add(flecs::Symmetric);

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

        for (key, label, graphic, hue) in [
            ("deed", "deed", 0x14EF_u16, 0x0000_u16),
            ("contract", "contract", 0x14F0_u16, 0x0482_u16),
            ("charter", "charter", 0x0EF3_u16, 0x0835_u16),
            ("wax_seal", "wax seal", 0x14ED_u16, 0x0021_u16),
        ] {
            let id = world
                .prefab_named(&format!("Prefab::{key}"))
                .set(Name(label.to_string()))
                .set(Body(graphic))
                .set(Hue(hue))
                .set(Weight(1))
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
                let id = self.lookup_id(relation.subject)?;
                let target = self.resolve_target(&relation.target)?;
                self.relate(relation.subject, id, relation.kind, target);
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
                if !serial.is_mobile() && !serial.is_item() {
                    return Err(EcsrError::InvalidFact(format!(
                        "reserve of {serial} (outside the mobile and item ranges)"
                    )));
                }
                self.serials.observe(*serial);
            }
        }
        Ok(())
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
        if !self.is_item_type(prefab) {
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
        self.sync_grid(serial, id);
        Ok(serial)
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
        let item_id = self.lookup_id(item)?;
        let container_id = self.lookup_id(container)?;

        if item_id == container_id || self.is_ancestor_container(item_id, container_id) {
            return Err(EcsrError::ContainmentCycle { item, container });
        }

        self.detach(item, item_id);
        self.relate(item, item_id, RelationKind::ContainedIn, container_id);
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

    /// Queries all item serials directly `(ContainedIn, container)`.
    pub fn items_in_container(&self, container: Serial) -> Result<Vec<Serial>, EcsrError> {
        let container_id = self.lookup_id(container)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<&SerialComponent>()
            .with((ContainedIn::id(), container_id))
            .build();
        q.each(|s| results.push(s.0));
        Ok(results)
    }

    /// Queries all `(item_serial, layer)` pairs `(EquippedBy, mobile)`.
    pub fn equipped_items(&self, mobile: Serial) -> Result<Vec<(Serial, Layer)>, EcsrError> {
        let mobile_id = self.lookup_id(mobile)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<(&SerialComponent, &EquipSlot)>()
            .with((EquippedBy::id(), mobile_id))
            .build();
        q.each(|(s, slot)| results.push((s.0, slot.0)));
        Ok(results)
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
        // Serial order, not storage order, so a replayed deletion despawns in the same order.
        let mut worn: Vec<Serial> = self
            .equipped_items(mobile)?
            .into_iter()
            .map(|(item, _)| item)
            .collect();
        worn.sort_unstable();
        for item in worn {
            self.despawn_with_contents(item)?;
        }
        self.despawn(mobile)
    }

    /// Despawns `item` and, first, everything inside it, in serial order.
    fn despawn_with_contents(&mut self, item: Serial) -> Result<(), EcsrError> {
        let mut inside = self.items_in_container(item)?;
        inside.sort_unstable();
        for inner in inside {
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
        let mobile_id = self.require_mobile(mobile)?;
        let item_id = self.require_item(item)?;
        if let Some(held) = self.held_item(mobile) {
            return Err(EcsrError::AlreadyHolding { mobile, held });
        }
        let view = self.world.entity_from_id(item_id);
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

        // The ground facet stays on the item through `(InFacet, _)` so a rollback can use it.
        self.unrelate_all(item, item_id, RelationKind::ContainedIn);
        self.unrelate_all(item, item_id, RelationKind::EquippedBy);
        self.remove_component(item, item_id, ComponentKind::EquipSlot);
        self.remove_component(item, item_id, ComponentKind::Position);
        self.relate(item, item_id, RelationKind::HeldBy, mobile_id);
        self.set_component(item, item_id, SnapshotComponent::LiftOrigin(origin));
        self.sync_grid(item, item_id);
        Ok(origin)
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

    /// Drops the held `item` into `container`. Cycles are refused and the item stays held.
    pub fn drop_item_in_container(
        &mut self,
        mobile: Serial,
        item: Serial,
        container: Serial,
    ) -> Result<(), EcsrError> {
        self.require_holding(mobile, item)?;
        self.put_in_container(item, container)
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
            if !self.is_item_type(name) {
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
            for kind in ALL_RELATIONS {
                let mut index = 0;
                while let Some(target) = relation_target(view, kind, index) {
                    index += 1;
                    if let Some(target) = self.relation_target_of(target.id()) {
                        relations.push(SnapshotRelation {
                            subject: serial,
                            kind,
                            target,
                        });
                    }
                }
            }
        }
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
            let range_ok =
                (entity.mobile && serial.is_mobile()) || (entity.item && serial.is_item());
            if !range_ok || entity.mobile == entity.item {
                return Err(invalid(format!(
                    "{serial} has an inconsistent mobile/item kind"
                )));
            }
            if !seen.insert(serial) {
                return Err(invalid(format!("{serial} appears twice")));
            }
            let view = world.world.entity().set(SerialComponent(serial));
            if entity.mobile {
                view.add(MobileTag);
            } else {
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
            add_relation(world.world.entity_from_id(subject), relation.kind, target);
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

    fn facet_entity(&self, facet: Facet, pos: Point3D) -> Result<Entity, EcsrError> {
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
    fn spawn_entity(&mut self, serial: Serial, mobile: bool, prefab: Option<&str>) -> Entity {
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

    fn set_component(&mut self, serial: Serial, id: Entity, component: SnapshotComponent) {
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

    /// Adds `(kind, target)` to the entity.
    fn relate(&mut self, serial: Serial, id: Entity, kind: RelationKind, target: Entity) {
        add_relation(self.world.entity_from_id(id), kind, target);
        if self.facts.is_some() {
            if let Some(target) = self.relation_target_of(target) {
                self.record(Fact::AddRelation(SnapshotRelation {
                    subject: serial,
                    kind,
                    target,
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
                }));
            }
        }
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
    fn sync_grid(&mut self, serial: Serial, id: Entity) {
        let view = self.world.entity_from_id(id);
        let parented = view.has((ContainedIn::id(), flecs::Wildcard::id()))
            || view.has((EquippedBy::id(), flecs::Wildcard::id()))
            || view.has((HeldBy::id(), flecs::Wildcard::id()))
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

    fn serial_of(&self, id: Entity) -> Option<Serial> {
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

    fn lookup_id(&self, serial: Serial) -> Result<Entity, EcsrError> {
        self.by_serial
            .get(&serial)
            .copied()
            .ok_or(EcsrError::UnknownSerial(serial))
    }

    fn facet_of_entity(&self, id: Entity) -> Option<Facet> {
        let view = self.world.entity_from_id(id);
        let target = view.target(InFacet::id(), 0)?;
        self.facets
            .iter()
            .find_map(|(&facet, &fid)| (fid == target.id()).then_some(facet))
    }

    fn is_ancestor_container(&self, candidate_ancestor: Entity, mut current: Entity) -> bool {
        let mut hops = 0usize;
        while hops < 128 {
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

const ALL_RELATIONS: [RelationKind; 10] = [
    RelationKind::InFacet,
    RelationKind::ContainedIn,
    RelationKind::EquippedBy,
    RelationKind::HostileTo,
    RelationKind::AlliedWith,
    RelationKind::MemberOf,
    RelationKind::HeldBy,
    RelationKind::Targeting,
    RelationKind::BackedBy,
    RelationKind::IssuedBy,
];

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
        RelationKind::BackedBy => view.target(BackedBy::id(), index),
        RelationKind::IssuedBy => view.target(IssuedBy::id(), index),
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
        RelationKind::BackedBy => view.remove((BackedBy::id(), target)),
        RelationKind::IssuedBy => view.remove((IssuedBy::id(), target)),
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
        ComponentKind::ClaimRecord => remove_owned!(ClaimRecord),
        ComponentKind::AuthoritySeal => remove_owned!(AuthoritySeal),
    }
}

fn add_relation(view: EntityView<'_>, kind: RelationKind, target: Entity) {
    match kind {
        RelationKind::InFacet => view.add((InFacet::id(), target)),
        RelationKind::ContainedIn => view.add((ContainedIn::id(), target)),
        RelationKind::EquippedBy => view.add((EquippedBy::id(), target)),
        RelationKind::HostileTo => view.add((HostileTo::id(), target)),
        RelationKind::AlliedWith => view.add((AlliedWith::id(), target)),
        RelationKind::MemberOf => view.add((MemberOf::id(), target)),
        RelationKind::HeldBy => view.add((HeldBy::id(), target)),
        RelationKind::Targeting => view.add((Targeting::id(), target)),
        RelationKind::BackedBy => view.add((BackedBy::id(), target)),
        RelationKind::IssuedBy => view.add((IssuedBy::id(), target)),
    };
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
    owned!(ClaimRecord);
    owned!(AuthoritySeal);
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
            SnapshotComponent::Name(c) => view.set(c),
            SnapshotComponent::Position(c) => view.set(c),
            SnapshotComponent::Facing(c) => view.set(c),
            SnapshotComponent::Body(c) => view.set(c),
            SnapshotComponent::Hue(c) => view.set(c),
            SnapshotComponent::EquipSlot(c) => view.set(c),
            SnapshotComponent::Weight(c) => view.set(c),
            SnapshotComponent::Stats(c) => view.set(c),
            SnapshotComponent::Vitals(c) => view.set(c),
            SnapshotComponent::WarMode(c) => view.set(c),
            SnapshotComponent::LiftOrigin(c) => view.set(c),
            SnapshotComponent::PlayerCharacter(c) => view.set(c),
            SnapshotComponent::Skills(c) => view.set(*c),
            SnapshotComponent::Creature(c) => view.set(c),
            SnapshotComponent::Amount(c) => view.set(c),
            SnapshotComponent::ClaimRecord(c) => view.set(c),
            SnapshotComponent::AuthoritySeal(c) => view.set(c),
        };
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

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
            w.drop_item_in_container(hero, pack, pouch),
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
        w.drop_item_in_container(thief, iou, pack)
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
