//! Flecs v4 components and Entity-Entity relationship markers for `notatree-uo`.

use flecs_ecs::prelude::*;
use uo_types::{Direction, Facet, Layer, Notoriety, Point3D, SKILL_COUNT, Serial, SkillLock};

/// Marker tag identifying a Mobile entity.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct MobileTag;

/// Marker tag identifying an Item entity.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ItemTag;

// ---- Entity-Entity Relationship Markers ("Not-a-Tree") ----

/// Exclusive spatial placement relationship: `(InFacet, FacetEntity)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct InFacet;

/// Exclusive, acyclic containment relationship: `(ContainedIn, ContainerEntity)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ContainedIn;

/// Exclusive equipment relationship: `(EquippedBy, MobileEntity)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct EquippedBy;

/// Symmetric combat hostility relationship: `(HostileTo, OtherEntity)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct HostileTo;

/// Symmetric alliance relationship: `(AlliedWith, OtherEntity)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct AlliedWith;

/// Non-exclusive faction/guild membership relationship: `(MemberOf, FactionEntity)`.
///
/// Unlike a rigid tree, a character or sentient item may be a `MemberOf` multiple factions.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct MemberOf;

/// Exclusive drag-and-drop relationship: `(HeldBy, Mobile)` marks an item currently lifted
/// ("on cursor") by a mobile. Paired with a [`LiftOrigin`] component so a drag can be rolled back.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct HeldBy;

/// Exclusive targeting relationship: `(Targeting, Target)` is what a mobile is aiming at.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Targeting;

/// Symmetric cross-realm entanglement relationship: `(EntityA, EntangledWith, EntityB)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct EntangledWith;

// ---- Core Components ----

/// Authoritative UO [`Serial`] attached to every networked world entity.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialComponent(pub Serial);

/// Display name of an entity. Shared from a prefab until an instance sets its own (RFC-0021).
#[derive(Component, Debug, Clone, PartialEq, Eq)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct Name(pub String);

/// 3D tile coordinates inside the entity's `InFacet` target.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Position(pub Point3D);

/// Facing direction and running state.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facing {
    /// Cardinal/ordinal facing.
    pub direction: Direction,
    /// Whether the last step was running.
    pub running: bool,
}

/// UO art/body graphic ID (e.g., `0x0190` human male, `0x0F61` longsword). Shared from a
/// prefab until an instance sets its own (RFC-0021).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct Body(pub u16);

/// UO color hue. Shared from a prefab until an instance sets its own (RFC-0021).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct Hue(pub u16);

/// Equipment layer slot attached alongside `(EquippedBy, Mobile)`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipSlot(pub Layer);

/// Where an item rested before it was lifted, so an aborted drag can be rolled back exactly.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiftOrigin {
    /// On the ground at `pos`, in the facet kept by the item's `(InFacet, _)` pair.
    Ground { pos: Point3D },
    /// Inside `container`.
    Container { container: Serial },
    /// Equipped by `mobile` in `layer`.
    Equipped { mobile: Serial, layer: Layer },
}

/// Item weight in stones, per unit of a stack. Shared from a prefab until an instance sets its
/// own (RFC-0021).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct Weight(pub u16);

/// How many units a stack of an item holds. Owned by each instance and absent when it is 1,
/// so a single item carries nothing its type does not (RFC-0021).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amount(pub u16);

/// Primary RPG attributes (inheritable from `flecs::IsA` prefabs and overridable per instance).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// Strength.
    pub str_val: u16,
    /// Dexterity.
    pub dex_val: u16,
    /// Intelligence.
    pub int_val: u16,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            str_val: 50,
            dex_val: 50,
            int_val: 50,
        }
    }
}

/// Current and maximum resource pools.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vitals {
    /// Current hit points.
    pub hits: u16,
    /// Max hit points.
    pub hits_max: u16,
    /// Current stamina.
    pub stam: u16,
    /// Max stamina.
    pub stam_max: u16,
    /// Current mana.
    pub mana: u16,
    /// Max mana.
    pub mana_max: u16,
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            hits: 100,
            hits_max: 100,
            stam: 100,
            stam_max: 100,
            mana: 100,
            mana_max: 100,
        }
    }
}

/// Combat/war mode toggle and notoriety.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WarMode {
    /// Whether war mode is active.
    pub active: bool,
    /// Base notoriety.
    pub notoriety: Notoriety,
}

/// One skill of a mobile: its base value and which way it may move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SkillValue {
    /// Base value in tenths (`505` is `50.5`), at most [`uo_types::SKILL_CAP`].
    pub base: u16,
    /// Which way the skill may move.
    pub lock: SkillLock,
}

/// A mobile's skills, indexed by zero-based skill id (RFC-0015). A mobile without its own
/// `Skills` has every skill at `0.0`, free to rise.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skills(pub [SkillValue; SKILL_COUNT]);

impl Default for Skills {
    fn default() -> Self {
        Self([SkillValue::default(); SKILL_COUNT])
    }
}

impl Skills {
    /// The skill with zero-based id `skill`, or `None` past the last skill.
    #[must_use]
    pub fn get(&self, skill: u8) -> Option<SkillValue> {
        self.0.get(usize::from(skill)).copied()
    }

    /// Sum of every base value, in tenths.
    #[must_use]
    pub fn total(&self) -> u32 {
        self.0.iter().map(|s| u32::from(s.base)).sum()
    }
}

/// Marks a mobile the shard plays by itself: a creature (RFC-0019). It wanders within
/// `range` tiles of `home`, where its spawn rule placed it. Saved, logged and rewound with the
/// creature, so a creature keeps its home across restarts and replays.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Creature {
    /// The tile the creature wanders around.
    pub home: Point3D,
    /// How far from `home` it may pick a place to walk to, in tiles (Chebyshev).
    pub range: u8,
    /// How it reacts to a player coming near (RFC-0020).
    pub temper: Temper,
}

/// How a creature reacts to a player coming near (RFC-0020): its reflex, a rule with no model
/// behind it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Temper {
    /// Pays players no mind and keeps wandering.
    #[default]
    Calm,
    /// Runs away from a player who comes near.
    Timid,
}

impl Temper {
    /// The name used in config files and the op-log (`"calm"`, `"timid"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Timid => "timid",
        }
    }

    /// The temper named `name` (see [`Self::as_str`]).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "calm" => Some(Self::Calm),
            "timid" => Some(Self::Timid),
            _ => None,
        }
    }
}

/// Binds a mobile to the login account that plays it: a player character.
///
/// The binding lives in the world, so it is saved, logged and rewound with the character. An
/// offline character keeps its place in its facet but is left out of the spatial index, so
/// nobody sees it or meets it until its account logs in again.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerCharacter {
    /// Identifier of the account that owns the character.
    pub account: u64,
    /// Character slot on that account.
    pub slot: u8,
    /// Whether a session is playing the character now.
    pub online: bool,
}

/// Resonance phase of a [`MirrorSpirit`] across the veil (RFC-0006 pillar B4).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MirrorPhase {
    /// `0..250`: dormant shimmer across the veil.
    #[default]
    Latent,
    /// `250..600`: sympathetic trembling across entangled anchors.
    Resonant,
    /// `600..900`: active spectral manifestation in the mirror facet.
    Manifest,
    /// `900..=1000`: veil rupture with sustained cross-realm bleed.
    Ruptured,
}

impl MirrorPhase {
    /// Every phase, in ascending resonance order.
    pub const ALL: [Self; 4] = [Self::Latent, Self::Resonant, Self::Manifest, Self::Ruptured];

    /// Maps an integer resonance (`0..=1000`) to its [`MirrorPhase`].
    #[must_use]
    pub const fn from_resonance(resonance: u16) -> Self {
        match resonance {
            0..=249 => Self::Latent,
            250..=599 => Self::Resonant,
            600..=899 => Self::Manifest,
            _ => Self::Ruptured,
        }
    }

    /// Default UO palette hue shift for this phase (zero extra art assets).
    #[must_use]
    pub const fn spectral_hue(self) -> u16 {
        match self {
            Self::Latent => 0x0480,
            Self::Resonant => 0x0492,
            Self::Manifest => 0x04F2,
            Self::Ruptured => 0x0026,
        }
    }

    /// Stable storage name (`"Latent"`, `"Resonant"`, `"Manifest"`, `"Ruptured"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Latent => "Latent",
            Self::Resonant => "Resonant",
            Self::Manifest => "Manifest",
            Self::Ruptured => "Ruptured",
        }
    }

    /// Parses a phase name produced by [`Self::as_str`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == name)
    }
}

/// Cross-realm mirror spirit state attached to an ordinary `MobileTag` or `ItemTag` entity
/// inhabiting a congruent UO mirror facet (RFC-0006 pillar B4).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MirrorSpirit {
    /// Current accumulated resonance (`0..=1000`).
    pub resonance: u16,
    /// Resonance phase derived from `resonance`.
    pub phase: MirrorPhase,
    /// Material world facet mirrored by this spirit (e.g., `Facet::Felucca`).
    pub material_facet: Facet,
    /// Congruent mirror facet inhabited by this spirit (e.g., `Facet::Malas`).
    pub mirror_facet: Facet,
    /// UO palette hue shift applied to the entity's [`Hue`] on phase transitions.
    pub phase_hue: u16,
    /// Coupling weight (`0..=1000`, in thousandths) scaling incoming perturbations.
    pub anchor_strength: u16,
}

impl MirrorSpirit {
    /// Maximum resonance or anchor strength (`1000`).
    pub const MAX_SCALE: u16 = 1000;
}
