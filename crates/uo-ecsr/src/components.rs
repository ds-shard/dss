//! Flecs v4 components and Entity-Entity relationship markers for `notatree-uo`.

use flecs_ecs::prelude::*;
use uo_types::{Direction, Layer, Notoriety, Point3D, SKILL_COUNT, Serial, SkillLock};

/// Marker tag identifying a Mobile entity.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct MobileTag;

/// Marker tag identifying an Item entity.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ItemTag;

/// Marker tag identifying a first-class Collective entity (guild, village, cult, market, polity).
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct CollectiveTag;

/// Marker tag identifying a first-class Crisis entity (invasion, miasma, plague, succession war).
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct CrisisTag;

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

// ---- Dense Social & Economic Relations (`DontFragment`, RFC-0018 §6) ----

/// Non-fragmenting acquaintance tag relationship: `(Knows, OtherEntity)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct Knows;

/// Minimum signed opinion score (`-1000`).
pub const OPINION_MIN: i16 = -1000;
/// Maximum signed opinion score (`1000`).
pub const OPINION_MAX: i16 = 1000;

/// Non-fragmenting signed opinion relationship: `(Opinion, OtherEntity)` carrying a score
/// clamped to `-1000..=1000`.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Opinion(pub i16);

impl Opinion {
    /// Creates an [`Opinion`] clamped to [`OPINION_MIN`]..=[`OPINION_MAX`].
    #[must_use]
    pub const fn new(score: i16) -> Self {
        Self(if score < OPINION_MIN {
            OPINION_MIN
        } else if score > OPINION_MAX {
            OPINION_MAX
        } else {
            score
        })
    }

    /// Returns the signed opinion score.
    #[must_use]
    pub const fn score(self) -> i16 {
        self.0
    }
}

/// Non-fragmenting debt/obligation relationship: `(Owes, CreditorEntity)` carrying a gold or
/// favor debt amount.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Owes(pub u32);

impl Owes {
    /// Creates an [`Owes`] payload.
    #[must_use]
    pub const fn new(amount: u32) -> Self {
        Self(amount)
    }

    /// Returns the debt amount.
    #[must_use]
    pub const fn amount(self) -> u32 {
        self.0
    }
}

/// Non-fragmenting commercial tie tag relationship: `(TradesWith, PartnerEntity)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct TradesWith;

/// Role held by an entity (mobile, item, or nested collective) inside a collective entity.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CollectiveRole {
    /// Founder of the collective.
    Founder,
    /// Officer or leader within the collective.
    Officer,
    /// Ordinary member.
    #[default]
    Member,
    /// Agent acting on behalf of the collective (e.g., warband, scout, emissary).
    Agent,
    /// Dependent or subject linked to the collective.
    Dependent,
}

impl CollectiveRole {
    /// Every role, in canonical declaration order.
    pub const ALL: [Self; 5] = [
        Self::Founder,
        Self::Officer,
        Self::Member,
        Self::Agent,
        Self::Dependent,
    ];

    /// Stable storage name (`"founder"`, `"officer"`, `"member"`, `"agent"`, `"dependent"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Founder => "founder",
            Self::Officer => "officer",
            Self::Member => "member",
            Self::Agent => "agent",
            Self::Dependent => "dependent",
        }
    }

    /// Parses a storage name produced by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == name)
    }
}

/// Non-fragmenting collective membership relationship: `(CollectiveMember, CollectiveEntity)`
/// carrying the entity's [`CollectiveRole`]. Links mobiles, items, or nested collectives to
/// first-class collective entities.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CollectiveMember(pub CollectiveRole);
/// Non-exclusive evidentiary relationship: `(ClaimedOrObligatedEntity, BackedBy, DocumentItem)`.
///
/// Links a property, debtor, or institutional role to the physical document entity that backs it.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct BackedBy;

/// Exclusive authorship/issuance relationship: `(DocumentItem, IssuedBy, AuthorityEntity)`.
///
/// Links a physical document item to the entity that issued or forged it.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct IssuedBy;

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

/// First-class flat-ontology collective entity component (guild, village, cult, market, polity).
///
/// Aggregates are recomputed deterministically from the live `CollectiveMember`, `Opinion`,
/// `Owes`, and `HostileTo` graph via `EcsrWorld::recompute_collective_aggregates` so `Slow` minds
/// and digests can read them without walking every member (RFC-0018 §6).
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Collective {
    /// Kind of collective (e.g., `"guild"`, `"village"`, `"polity"`, `"cult"`, `"market"`).
    pub kind: String,
    /// Cached internal cohesion (`-1000..=1000`).
    pub cohesion: i16,
    /// Cached net wealth/credit aggregate.
    pub wealth: u64,
    /// Cached external reputation (`-1000..=1000`).
    pub reputation: i16,
    /// Cached threat pressure (`0..=u16::MAX`).
    pub threat: u16,
    /// Cached morale (`-1000..=1000`).
    pub morale: i16,
    /// Cached direct member count.
    pub member_count: u32,
}

impl Collective {
    /// Creates a new [`Collective`] of `kind` with zeroed initial aggregates.
    #[must_use]
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            cohesion: 0,
            wealth: 0,
            reputation: 0,
            threat: 0,
            morale: 0,
            member_count: 0,
        }
    }
}

/// Lifecycle stage of a first-class [`Crisis`] entity.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CrisisStage {
    /// Early rumors or initial incursion.
    #[default]
    Seed,
    /// Spreading conflict or hazard.
    Escalation,
    /// Full regional crisis.
    Peak,
    /// Turning point / containment.
    Resolution,
    /// Ruins, scars, and altered reputations after the crisis subsides.
    Aftermath,
}

impl CrisisStage {
    /// Every stage, in lifecycle order.
    pub const ALL: [Self; 5] = [
        Self::Seed,
        Self::Escalation,
        Self::Peak,
        Self::Resolution,
        Self::Aftermath,
    ];

    /// Stable storage name (`"seed"`, `"escalation"`, `"peak"`, `"resolution"`, `"aftermath"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seed => "seed",
            Self::Escalation => "escalation",
            Self::Peak => "peak",
            Self::Resolution => "resolution",
            Self::Aftermath => "aftermath",
        }
    }

    /// Parses a storage name produced by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == name)
    }
}

/// First-class crisis entity component (invasion, miasma, plague, succession war).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crisis {
    /// Current lifecycle stage.
    pub stage: CrisisStage,
    /// Severity / pressure metric.
    pub intensity: u16,
    /// Epicenter tile.
    pub center: Point3D,
    /// Affected tile radius.
    pub radius: u16,
}

// ---- Tiered Minds & Chronicles (RFC-0018) ----

/// Agency tier governing wake cadence, decision provider, and budget (RFC-0018 §1).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MindTier {
    /// Routines and rules only; never wakes for decision models.
    #[default]
    Inert,
    /// Townsfolk; wakes only on extraordinary events.
    Common,
    /// Named NPCs, merchants, captains; wakes on relevant events.
    Notable,
    /// Shard protagonists (target cast 3..=4) and active tactical leaders.
    Prominent,
    /// Macro-actants (gods, polities, grand crisis plans); cadence-driven from aggregates.
    Slow,
    /// Shard chroniclers reading history from the WAL op-log.
    Chronicler,
}

impl MindTier {
    /// Every tier, in ascending order of agency.
    pub const ALL: [Self; 6] = [
        Self::Inert,
        Self::Common,
        Self::Notable,
        Self::Prominent,
        Self::Slow,
        Self::Chronicler,
    ];

    /// Stable storage name (`"inert"`, `"common"`, `"notable"`, `"prominent"`, `"slow"`,
    /// `"chronicler"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inert => "inert",
            Self::Common => "common",
            Self::Notable => "notable",
            Self::Prominent => "prominent",
            Self::Slow => "slow",
            Self::Chronicler => "chronicler",
        }
    }

    /// Parses a storage name produced by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == name)
    }
}

/// Tiered cognitive agency component attached to a mobile, collective, or crisis entity
/// (RFC-0018 §1).
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Mind {
    /// Current protagonism tier.
    pub tier: MindTier,
    /// Simulation tick when the next scheduled cadence replan is due.
    pub plan_due_tick: u64,
    /// Simulation tick when this mind last acted or woke.
    pub last_wake_tick: u64,
    /// Remaining model calls in the current budget window.
    pub budget_remaining: u16,
    /// Accumulated renown driving protagonist homeostasis (`social-world.md` §2).
    pub renown: u32,
}

/// Physical readable chronicle entry attached to a UO book/scroll item (RFC-0018 §7).
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct ChronicleEntry {
    /// Chronicle heading displayed on the item.
    pub title: String,
    /// Diegetic UO RP prose describing the recorded event and causality.
    pub body: String,
    /// Simulation tick when the chronicle item was recorded.
    pub recorded_tick: u64,
    /// Op-log `ops.id` that triggered or anchored this chronicle entry.
    pub source_op_id: i64,
}

/// Physical written claim recorded on an item (land title, debt IOU, trade charter, office writ).
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct ClaimRecord {
    /// Entity that bears the obligation, property title, or office (e.g. debtor or stall).
    pub subject: Serial,
    /// Entity that holds the claim benefit (e.g. creditor, owner, or officeholder).
    pub beneficiary: Serial,
    /// Face value of the debt, tax, or charter stake (0 for non-monetary titles or writs).
    pub obligation_amount: u32,
    /// Diegetic human-readable label (e.g. `"Debt IOU: 500gp"`, `"Market Stall #3 Deed"`).
    pub claim_label: String,
    /// Whether the claim has been formally revoked or voided.
    pub revoked: bool,
}

/// Physical wax or stamped seal authenticating (or counterfeiting) a document item.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthoritySeal {
    /// Authority entity that struck the seal (or purported authority if forged).
    pub issuer: Serial,
    /// Whether the seal remains unbroken; breaking a seal compromises enforceability.
    pub intact: bool,
    /// `None` for an authentic seal; `Some(q)` (`0..=1000`) for a counterfeit seal's quality.
    pub forged_quality: Option<u16>,
}
