//! Flecs v4 components and Entity-Entity relationship markers for `dss`.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use flecs_ecs::prelude::*;
use uo_types::{
    BODY_SCALE_DEFAULT, BODY_SCALE_MAX, BODY_SCALE_MIN, Direction, Facet, Layer, Notoriety,
    Point3D, SKILL_CAP, SKILL_DECAY_FLOOR, STAT_CAP, STAT_FLOOR, STAT_MAX, Serial, SizeCategory,
    SkillLock, Stat, TileRect,
};

mod floor_plan;
pub use floor_plan::{ConnectedVia, FloorPlan, Opening, Space};
mod litter;
pub use litter::Litter;
mod structures;
pub use structures::{
    AMBIENT_HEAT_MILLI_C, ATMOSPHERE_HAZARD_INTERVAL_TICKS, AirtightDirty, BlueprintKey,
    BoundarySegment, BoundedBy, CellAtmosphere, Connects, Enclosure, HEAT_HAZARD_MILLI_C,
    HEAT_WARNING_MILLI_C, HostedIn, IGNITION_HEAT_MILLI_C, PartOfStructure, Permeability,
    PlannedCell, PlannedPortal, PlannedStair, PlannedWall, SMOKE_HAZARD_THRESHOLD,
    SMOKE_WARNING_THRESHOLD, SpaceCell, Structure, StructureCell, StructurePlan, StructurePortal,
    StructureRoot, StructureStair, StructureWall, Supports, TILE_Q, VerticalLink, WallPortal,
    WallPortalKind, WallPortalState,
};

/// Per-mobile visual and physical scale percentage (`50..=250`, default `100`; RFC-0041 §1).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyScale(pub u16);

impl BodyScale {
    /// Vanilla size (`100%`).
    pub const DEFAULT: Self = Self(BODY_SCALE_DEFAULT);

    /// Creates a [`BodyScale`] clamped to [`BODY_SCALE_MIN`]..=[`BODY_SCALE_MAX`] (`50..=250`).
    #[must_use]
    pub const fn new(pct: u16) -> Self {
        let clamped = if pct < BODY_SCALE_MIN {
            BODY_SCALE_MIN
        } else if pct > BODY_SCALE_MAX {
            BODY_SCALE_MAX
        } else {
            pct
        };
        Self(clamped)
    }

    /// Returns the scale percentage (`50..=250`).
    #[must_use]
    pub const fn pct(self) -> u16 {
        self.0
    }

    /// The size category the percentage falls in.
    #[must_use]
    pub const fn category(self) -> SizeCategory {
        SizeCategory::of(self.0)
    }

    /// Whether a narrow passage stops this mobile (`> 135%`).
    #[must_use]
    pub const fn is_giant(self) -> bool {
        !self.category().fits_narrow_passages()
    }

    /// Authoritative melee reach in Chebyshev tiles, by category.
    #[must_use]
    pub const fn melee_reach(self) -> u16 {
        self.category().melee_reach()
    }

    /// Deterministic movement noise multiplier in basis points (`10_000` = `1.00x`).
    /// Scales linearly with body size (`5_000..=25_000` bps for `50..=250%`).
    #[must_use]
    pub const fn noise_multiplier_bps(self) -> u16 {
        self.0.saturating_mul(100)
    }
}

impl Default for BodyScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Declarative narrow-passage region (width 1–2 tiles) that blocks mobiles with
/// `BodyScale > 135` (RFC-0040, RFC-0041 §1). Stored on a non-wire entity (`SpawnSocial`) with an
/// `(InFacet, _)` pair so it never appears in `items_in_range`.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NarrowPassage(pub TileRect);

impl NarrowPassage {
    /// Single-tile narrow passage at `(x, y)`.
    #[must_use]
    pub const fn tile(x: u16, y: u16) -> Self {
        Self::rect(x, y, x, y)
    }

    /// Rectangular narrow passage spanning both corners, whichever they are.
    #[must_use]
    pub const fn rect(x1: u16, y1: u16, x2: u16, y2: u16) -> Self {
        Self(TileRect::new(x1, y1, x2, y2))
    }

    /// Whether tile `(x, y)` lies inside this narrow passage.
    #[must_use]
    pub const fn contains(self, x: u16, y: u16) -> bool {
        self.0.contains(x, y)
    }
}

/// Marks an item that stands in the way where it lies (RFC-0040 §1): fallen rock, a barricade.
/// Nobody passes over it or sees past it, and nobody lifts it. It is gone once its
/// [`MaterialState`] has no integrity left. Instance-only.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Barrier;

/// The leaf of a door (RFC-0040 §1). Shut, it stands in its doorway and is a [`Barrier`]; open, it
/// leans aside, and one passes. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Door {
    /// The tile it shuts.
    pub at: Point3D,
    /// Its graphic when shut; the next one shows it open.
    pub graphic: u16,
    /// How far from `at` it stands when open, in tiles to the east and to the south.
    pub aside: (i8, i8),
}

impl Door {
    /// Where the leaf stands, and the graphic it shows.
    #[must_use]
    pub const fn stands(self, open: bool) -> (Point3D, u16) {
        if !open {
            return (self.at, self.graphic);
        }
        let (east, south) = self.aside;
        let mut at = self.at;
        at.x = at.x.saturating_add_signed(east as i16);
        at.y = at.y.saturating_add_signed(south as i16);
        (at, self.graphic.saturating_add(1))
    }
}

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

/// Exclusive ownership relationship: `(Pet, ControlledBy, Master)` marks a creature tamed by
/// a mobile (RFC-0032 §1).
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ControlledBy;

/// The graphic of the worn item that draws a rider on the mount with `body`, or `None` when
/// the body cannot be ridden (RFC-0032 §4; ModernUO's `Mount` table): horses, the llama and
/// the ostards.
#[must_use]
pub const fn mount_item(body: u16) -> Option<u16> {
    Some(match body {
        0x00C8 => 0x3E9F,
        0x00E2 => 0x3EA0,
        0x00E4 => 0x3EA1,
        0x00CC => 0x3EA2,
        0x00D2 => 0x3EA3,
        0x00DA => 0x3EA4,
        0x00DB => 0x3EA5,
        0x00DC => 0x3EA6,
        _ => return None,
    })
}

/// Exclusive riding relationship: `(Mount, RiddenBy, Rider)` marks a pet its master rides
/// (RFC-0032 §4). A ridden mount keeps its place but leaves the spatial grid.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct RiddenBy;

/// Exclusive keeping relationship: `(Pet, StabledBy, Keeper)` marks a pet in the stable of a
/// stablemaster (RFC-0032 §5). It keeps its master, and leaves the spatial grid like a ridden
/// mount.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct StabledBy;

/// Exclusive holding relationship: `(Held, GrappledBy, Grappler)` marks a mobile another one
/// holds where it stands (RFC-0041 §3).
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct GrappledBy;

/// Symmetric cross-realm entanglement relationship: `(EntityA, EntangledWith, EntityB)`.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct EntangledWith;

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

/// Non-fragmenting relationship `(Knower, KnownMurders, Murderer)`: how many murders of the
/// target's the subject saw (RFC-0038 §8), never what it was told, and not how many there were:
/// those are the target's [`Murders`].
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct KnownMurders(pub u16);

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

/// What the shard's rules know an entity by, whatever it is called (RFC-0053): the species of a
/// creature, the post of a townsperson, the collective of a town. A [`Name`] is text for people to
/// read and may change, be translated or be given by a master; no rule reads it.
///
/// It is given once and never changes, and what is saved goes by it, so a key in use is never
/// renamed. Instance-only.
#[derive(Component, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuleKey(Arc<str>);

impl RuleKey {
    /// The key `text`, or `None` when it is not one: 1 to 64 lowercase ASCII letters, digits or
    /// underscores, starting with a letter.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let valid = crate::is_valid_prefab_name(text) && !text.contains(char::is_uppercase);
        valid.then(|| Self(text.into()))
    }

    /// A key written in the code.
    ///
    /// # Panics
    /// If `text` is no key ([`Self::new`]).
    #[must_use]
    pub fn of(text: &'static str) -> Self {
        assert!(Self::new(text).is_some(), "{text:?} is no rule key");
        Self(text.into())
    }

    /// The key as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RuleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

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

/// The [`Weight`] of an item that nobody can move, as the client's tiledata marks its own.
pub const FIXED_WEIGHT: u16 = 255;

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

impl Stats {
    /// One stat's value.
    #[must_use]
    pub const fn get(&self, stat: Stat) -> u16 {
        match stat {
            Stat::Str => self.str_val,
            Stat::Dex => self.dex_val,
            Stat::Int => self.int_val,
        }
    }

    fn get_mut(&mut self, stat: Stat) -> &mut u16 {
        match stat {
            Stat::Str => &mut self.str_val,
            Stat::Dex => &mut self.dex_val,
            Stat::Int => &mut self.int_val,
        }
    }

    /// The sum of the three stats.
    #[must_use]
    pub fn total(&self) -> u16 {
        self.str_val
            .saturating_add(self.dex_val)
            .saturating_add(self.int_val)
    }

    /// The stats after `stat` gains one point with `locks` (Str, Dex, Int), or `None` when
    /// nothing would change (RFC-0015 phase 2).
    ///
    /// With `atrophy`, or once the sum is at [`STAT_CAP`], one of the other two stats that is
    /// locked [`SkillLock::Down`] and above [`STAT_FLOOR`] falls a point first: the lower of
    /// the two when both can. Then `stat` rises a point if it is locked [`SkillLock::Up`],
    /// under [`STAT_MAX`] and the sum is under [`STAT_CAP`].
    #[must_use]
    pub fn gain(&self, stat: Stat, atrophy: bool, locks: [SkillLock; 3]) -> Option<Self> {
        let lock = |stat: Stat| locks[usize::from(stat.to_wire())];
        let mut next = *self;
        if atrophy || next.total() >= STAT_CAP {
            let can_lower = |stats: &Self, other: Stat| {
                lock(other) == SkillLock::Down && stats.get(other) > STAT_FLOOR
            };
            let mut others = Stat::ALL.into_iter().filter(|other| *other != stat);
            if let (Some(first), Some(second)) = (others.next(), others.next()) {
                let falls = if can_lower(&next, first)
                    && (next.get(first) < next.get(second) || !can_lower(&next, second))
                {
                    Some(first)
                } else {
                    can_lower(&next, second).then_some(second)
                };
                if let Some(falls) = falls {
                    *next.get_mut(falls) -= 1;
                }
            }
        }
        if lock(stat) == SkillLock::Up && next.get(stat) < STAT_MAX && next.total() < STAT_CAP {
            *next.get_mut(stat) += 1;
        }
        (next != *self).then_some(next)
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

/// One skill of a mobile: its base value, lock arrow, and mastery-decay metadata (RFC-0046).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SkillValue {
    /// Base value in tenths (`505` is `50.5`), at most [`uo_types::SKILL_CAP`].
    pub base: u16,
    /// Which way the skill may move.
    pub lock: SkillLock,
    /// Highest base reached above the decay floor (speeds re-learning after decay).
    pub peak_base: u16,
    /// Last tick on which the skill was gained or stepped down by decay (`0` if untracked).
    pub last_used_tick: u64,
}

impl SkillValue {
    /// Creates a skill entry with `base` and `lock`, without mastery-decay metadata.
    #[must_use]
    pub const fn new(base: u16, lock: SkillLock) -> Self {
        Self {
            base,
            lock,
            peak_base: 0,
            last_used_tick: 0,
        }
    }

    /// Whether this entry equals the default (`0.0`, `Up`, no peak or timestamp).
    #[must_use]
    pub const fn is_default(self) -> bool {
        self.base == 0
            && matches!(self.lock, SkillLock::Up)
            && self.peak_base == 0
            && self.last_used_tick == 0
    }
}

/// The arrows beside Str, Dex and Int in a player's status gump (RFC-0015 §5). A mobile
/// without its own `StatLocks` has every stat free to rise.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatLocks(pub [SkillLock; 3]);

impl StatLocks {
    /// The lock of `stat`.
    #[must_use]
    pub const fn get(&self, stat: Stat) -> SkillLock {
        self.0[stat.to_wire() as usize]
    }

    /// The locks with `stat` set to `lock`.
    #[must_use]
    pub const fn with(mut self, stat: Stat, lock: SkillLock) -> Self {
        self.0[stat.to_wire() as usize] = lock;
        self
    }
}

/// A mobile's sparse skills map, keyed by `u16` catalog id (RFC-0046: `data/skills.toml`, read
/// by `uo-world`, which refuses commands for an id the catalog does not hold).
///
/// Default entries (`0.0`, `Up`, no peak or timestamp) are omitted so RAM and SQLite size
/// scale with what a mobile actually trained rather than the catalog size.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq)]
pub struct Skills(pub BTreeMap<u16, SkillValue>);

impl Skills {
    /// The skill with zero-based id `skill` (default `0.0`/`Up` when absent).
    #[must_use]
    pub fn get(&self, skill: u16) -> SkillValue {
        self.0.get(&skill).copied().unwrap_or_default()
    }

    /// Sets `skill` to `value`, removing default entries to keep storage canonical.
    pub fn set(&mut self, skill: u16, value: SkillValue) {
        if value.is_default() {
            self.0.remove(&skill);
        } else {
            self.0.insert(skill, value);
        }
    }

    /// The base value of `skill`, in tenths.
    #[must_use]
    pub fn base(&self, skill: u16) -> u16 {
        self.get(skill).base
    }

    /// The skills kept, by ascending id: every one that is not the default.
    pub fn iter(&self) -> impl Iterator<Item = (u16, SkillValue)> + '_ {
        self.0.iter().map(|(&skill, &value)| (skill, value))
    }

    /// Sets only the base value of `skill`, preserving lock and decay metadata.
    pub fn set_base(&mut self, skill: u16, base: u16) {
        let mut entry = self.get(skill);
        entry.base = base;
        self.set(skill, entry);
    }

    /// Sets only the lock arrow of `skill`, preserving base and decay metadata.
    pub fn set_lock(&mut self, skill: u16, lock: SkillLock) {
        let mut entry = self.get(skill);
        entry.lock = lock;
        self.set(skill, entry);
    }

    /// Sum of every base value, in tenths.
    #[must_use]
    pub fn total(&self) -> u32 {
        self.0.values().map(|s| u32::from(s.base)).sum()
    }

    /// The skills after `skill` gains `amount` tenths from use (RFC-0046), or `None` when
    /// nothing would change.
    ///
    /// No global `SKILL_TOTAL_CAP` is enforced; only a skill set to rise and below [`SKILL_CAP`]
    /// gains. Legacy `lower: true` logs still lower the first other `Down` skill holding at
    /// least `amount`. Records `peak_base` above [`SKILL_DECAY_FLOOR`] and `last_used_tick`
    /// when `tick > 0`.
    #[must_use]
    pub fn gain(&self, skill: u16, amount: u16, lower: bool, tick: u64) -> Option<Self> {
        let value = self.get(skill);
        if value.lock != SkillLock::Up || value.base >= SKILL_CAP || amount == 0 {
            return None;
        }
        let mut next = self.clone();
        if lower
            && let Some((&other_id, &other)) = next.0.iter().find(|&(other_id, other)| {
                *other_id != skill && other.lock == SkillLock::Down && other.base >= amount
            })
        {
            let mut falling = other;
            falling.base -= amount;
            next.set(other_id, falling);
        }
        let mut rising = value;
        rising.base = value.base.saturating_add(amount).min(SKILL_CAP);
        if rising.base > SKILL_DECAY_FLOOR || rising.peak_base > 0 {
            rising.peak_base = rising.peak_base.max(rising.base);
        }
        if tick > 0 {
            rising.last_used_tick = tick;
        }
        next.set(skill, rising);
        (next != *self).then_some(next)
    }

    /// The skills after unused mastery in `skill` softens by up to `amount` tenths down to
    /// `floor` (RFC-0046), or `None` when nothing would change.
    #[must_use]
    pub fn decay(&self, skill: u16, amount: u16, floor: u16, tick: u64) -> Option<Self> {
        let value = self.get(skill);
        if amount == 0 || value.base <= floor {
            return None;
        }
        let mut next = self.clone();
        let mut updated = value;
        updated.peak_base = updated.peak_base.max(value.base);
        updated.base = value.base.saturating_sub(amount).max(floor);
        if tick > 0 {
            updated.last_used_tick = tick;
        }
        next.set(skill, updated);
        (next != *self).then_some(next)
    }
}

/// Marks a ghost (RFC-0023 §6): a player character that died. Keeps the living body and hue,
/// which come back on resurrection.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dead {
    /// The body the mobile had when it died.
    pub body: u16,
    /// The skin hue it had when it died.
    pub hue: u16,
}

/// How many murders a mobile did (RFC-0027 §4). It alone knows: anyone else sees its name red for
/// the murders they know of (RFC-0038 §8). Saved, logged and rewound with the mobile; a mobile with none has no
/// such component.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Murders {
    /// Murders reported.
    pub count: u16,
}

/// The most a mobile can eat: it is full (ModernUO `Mobile.Hunger`).
pub const HUNGER_MAX: u8 = 20;

/// How fed a mobile is, from `0` (starving) to [`HUNGER_MAX`] (full), as ModernUO keeps it.
/// Owned by each mobile; a mobile without one is full (basic parity front 8).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hunger(pub u8);

/// A mobile hidden from sight, by the Hiding skill (basic parity front 8). Owned by each
/// hidden mobile; one without it is in plain sight.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hidden {
    /// Steps it may still take without showing itself (Stealth); `0` for plain Hiding, where
    /// the first step reveals it.
    pub stealth_steps: u16,
}

/// The standing order of a pet (RFC-0032 §1): what a creature with a master does when it is
/// not fighting. Owned by each pet, saved and logged with it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetOrder {
    /// Walks to within one tile of the mobile, running when it is far.
    Follow(Serial),
    /// Follows its master and attacks whoever fights its master.
    Guard,
    /// Fights the mobile; when the fight ends it stops.
    Attack(Serial),
    /// Stands where it is.
    Stay,
    /// Stands where it is and ends its fight.
    Stop,
}

/// What a pet its master renamed was called in the wild (RFC-0032 §6): it goes by this name again
/// once released.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct WildName(pub String);

impl PetOrder {
    /// The name used in the op-log and in saves (`"follow"`, `"guard"`, `"attack"`, `"stay"`,
    /// `"stop"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Follow(_) => "follow",
            Self::Guard => "guard",
            Self::Attack(_) => "attack",
            Self::Stay => "stay",
            Self::Stop => "stop",
        }
    }

    /// The mobile the order is about, for `Follow` and `Attack`.
    #[must_use]
    pub const fn target(self) -> Option<Serial> {
        match self {
            Self::Follow(target) | Self::Attack(target) => Some(target),
            Self::Guard | Self::Stay | Self::Stop => None,
        }
    }

    /// The order named `name` (see [`Self::as_str`]), with `target` for the orders that take
    /// one. `None` when the name is unknown or the target is missing or not wanted.
    #[must_use]
    pub fn from_parts(name: &str, target: Option<Serial>) -> Option<Self> {
        match (name, target) {
            ("follow", Some(target)) => Some(Self::Follow(target)),
            ("attack", Some(target)) => Some(Self::Attack(target)),
            ("guard", None) => Some(Self::Guard),
            ("stay", None) => Some(Self::Stay),
            ("stop", None) => Some(Self::Stop),
            _ => None,
        }
    }
}

/// The strongest poison there is: Lethal (ModernUO `Poison.Lethal`, level 4).
pub const POISON_LEVEL_MAX: u8 = 4;

/// A poisoned mobile (basic parity front 12), at `level` from `0` (Lesser) to
/// [`POISON_LEVEL_MAX`] (Lethal), ModernUO's `Poison.Level`. Owned by each poisoned mobile; one
/// without it is not poisoned. How often the poison hurts and when it wears off are the shard's
/// rules, timed by a planner that is never saved.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poisoned {
    /// How strong the poison is.
    pub level: u8,
}

/// A mobile the witch's miasma does not dim (RFC-0033 §7 front 15): it drank an antidote that
/// works until `until_tick`. Nothing takes it away: once that tick has come it means nothing,
/// and the next antidote replaces it. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiasmaProtection {
    /// First tick on which it no longer protects.
    pub until_tick: u64,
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
    /// The hits its blows deal before Tactics and Strength, from its spawn rule; `None`
    /// fights with fists (RFC-0023 §11).
    pub damage: Option<DamageRange>,
}

/// The hits a blow deals before Tactics and Strength: `min` to `max`, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageRange {
    /// Least damage.
    pub min: u16,
    /// Most damage (at least `min`).
    pub max: u16,
}

/// What a creature is made of, from its spawn rule (RFC-0023 §11): its hits, attributes, the
/// damage of its blows and its skills. It spawns with full hits, as much stamina as
/// Dexterity and as much mana as Intelligence, as in ModernUO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatureStats {
    /// Max hits.
    pub hits: u16,
    /// Strength, Dexterity and Intelligence.
    pub stats: Stats,
    /// The damage of its blows.
    pub damage: DamageRange,
    /// Base values in tenths by catalog skill id (RFC-0046), sorted by id; skills left out are
    /// `0.0`.
    pub skills: Vec<(u16, u16)>,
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
    /// Attacks a living player who comes near (RFC-0020 §5) and fights back when struck.
    Aggressive,
    /// A town guard (RFC-0027 §7): the shard sends it after a criminal or a murderer and takes
    /// it away when its work is done. It never wanders, pays players no mind and fights back.
    Guard,
}

impl Temper {
    /// The name used in config files and the op-log (`"calm"`, `"timid"`, `"aggressive"`,
    /// `"guard"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Timid => "timid",
            Self::Aggressive => "aggressive",
            Self::Guard => "guard",
        }
    }

    /// The temper named `name` (see [`Self::as_str`]).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "calm" => Some(Self::Calm),
            "timid" => Some(Self::Timid),
            "aggressive" => Some(Self::Aggressive),
            "guard" => Some(Self::Guard),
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

// ---- Material Chemistry & Forensic Terrain Marks (RFC-0006 Pillar B1, RFC-0009) ----

/// Ambient room temperature in degrees Celsius.
pub const AMBIENT_TEMPERATURE_C: i16 = 20;

/// Upper bound of normalized material properties, wetness, contamination, and mark intensity.
pub const MATERIAL_SCALE_MAX: u16 = 1000;

/// Orthogonal, integer material properties (RFC-0006 Pillar B1).
///
/// Shared from an `IsA` prefab via `(OnInstantiate, Inherit)` until an instance sets its own
/// override (RFC-0021).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct MaterialProps {
    /// Propensity to ignite and sustain fire (`0..=1000`).
    pub flammability: u16,
    /// Base electrical conductivity (`0..=1000`).
    pub conductivity: u16,
    /// Vulnerability to kinetic impact shock (`0..=1000`).
    pub brittleness: u16,
    /// Tendency to float in water (`0..=1000`).
    pub buoyancy: u16,
    /// Absorption rate for moisture, oil, and miasma (`0..=1000`).
    pub porosity: u16,
    /// Thermal/environmental shielding (`0..=1000`); attenuates external stimuli reaching
    /// items inside this container.
    pub thermal_resistance: u16,
    /// Maximum structural durability.
    pub max_integrity: u16,
}

impl Default for MaterialProps {
    fn default() -> Self {
        Self {
            flammability: 0,
            conductivity: 0,
            brittleness: 0,
            buoyancy: 500,
            porosity: 0,
            thermal_resistance: 0,
            max_integrity: 100,
        }
    }
}

impl MaterialProps {
    /// Whether every normalized `0..=1000` property is within bounds.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.flammability <= MATERIAL_SCALE_MAX
            && self.conductivity <= MATERIAL_SCALE_MAX
            && self.brittleness <= MATERIAL_SCALE_MAX
            && self.buoyancy <= MATERIAL_SCALE_MAX
            && self.porosity <= MATERIAL_SCALE_MAX
            && self.thermal_resistance <= MATERIAL_SCALE_MAX
    }

    /// Whether a smith can work it: it does not burn and conducts well, as metals do.
    #[must_use]
    pub const fn is_metal(&self) -> bool {
        self.flammability == 0 && self.conductivity >= 500
    }
}

/// Integrity a blacksmith gives back for one magic stone (RFC-0043 §4). Provisional.
pub const REPAIR_PER_STONE: u16 = 50;

/// Magic stones a blacksmith asks to give back `lost` points of integrity (RFC-0043 §4).
#[must_use]
pub const fn repair_fee(lost: u16) -> u32 {
    lost.div_ceil(REPAIR_PER_STONE) as u32
}

/// Per-instance dynamic material state (RFC-0006 Pillar B1).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaterialState {
    /// Current temperature in degrees Celsius (ambient `20`).
    pub temperature: i16,
    /// Moisture saturation (`0..=1000`); suppresses ignition and amplifies conductivity.
    pub wetness: u16,
    /// Remaining structural durability; reaching `0` destroys fragile entities and emits marks.
    pub integrity: u16,
    /// Whether the entity is actively burning.
    pub ignited: bool,
    /// Miasma or oil saturation (`0..=1000`); oil boosts effective flammability, miasma corrodes.
    pub contamination: u16,
}

impl Default for MaterialState {
    fn default() -> Self {
        Self {
            temperature: AMBIENT_TEMPERATURE_C,
            wetness: 0,
            integrity: 100,
            ignited: false,
            contamination: 0,
        }
    }
}

impl MaterialState {
    /// Initial ambient state derived from `props`.
    #[must_use]
    pub const fn for_props(props: &MaterialProps) -> Self {
        Self {
            temperature: AMBIENT_TEMPERATURE_C,
            wetness: 0,
            integrity: props.max_integrity,
            ignited: false,
            contamination: 0,
        }
    }

    /// This state once the most its matter can lose goes from `was` to `now`: the points it had
    /// lost stay lost. One that had lost all that `now` allows is left a point from breaking, for
    /// only what happens to a thing breaks it, and what was broken stays so.
    #[must_use]
    pub const fn with_most(self, was: u16, now: u16) -> Self {
        if self.integrity == 0 && was > 0 {
            return self;
        }
        let lost = was.saturating_sub(self.integrity);
        let left = now.saturating_sub(lost);
        let integrity = if left == 0 && now > 0 { 1 } else { left };
        Self { integrity, ..self }
    }

    /// The state of a pile of `units` units in this state after `others` units in the state
    /// `other` join it: the mean of the units, and on fire if either was. It rounds down, so
    /// that putting piles together never gives integrity back.
    #[must_use]
    pub fn mixed(self, units: u16, other: Self, others: u16) -> Self {
        let total = i64::from(units) + i64::from(others);
        if total == 0 {
            return self;
        }
        let mean = |mine: i64, theirs: i64| {
            (mine * i64::from(units) + theirs * i64::from(others)).div_euclid(total)
        };
        let share = |mine: u16, theirs: u16| {
            u16::try_from(mean(mine.into(), theirs.into())).unwrap_or(mine.min(theirs))
        };
        Self {
            temperature: i16::try_from(mean(self.temperature.into(), other.temperature.into()))
                .unwrap_or(self.temperature),
            wetness: share(self.wetness, other.wetness),
            integrity: share(self.integrity, other.integrity),
            ignited: self.ignited || other.ignited,
            contamination: share(self.contamination, other.contamination),
        }
    }
}

/// Kind of forensic ground footprint left on a tile (RFC-0009).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MarkKind {
    /// Charred ground scar left by heat or burning.
    Scorch,
    /// Fine ash or debris left when an entity burns or shatters away.
    Ash,
    /// Standing water that quenches fire and conducts electric chains.
    Puddle,
    /// Flammable oil spill that amplifies thermal stimuli.
    OilSlick,
    /// Mineral salt line that blocks/attenuates miasma spread.
    SaltLine,
    /// Noxious miasma residue that corrodes porous materials and spreads locally.
    MiasmaResidue,
}

impl MarkKind {
    /// Every mark kind, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Scorch,
        Self::Ash,
        Self::Puddle,
        Self::OilSlick,
        Self::SaltLine,
        Self::MiasmaResidue,
    ];

    /// Stable storage key used in snapshots and the op-log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scorch => "Scorch",
            Self::Ash => "Ash",
            Self::Puddle => "Puddle",
            Self::OilSlick => "OilSlick",
            Self::SaltLine => "SaltLine",
            Self::MiasmaResidue => "MiasmaResidue",
        }
    }

    /// Parses a storage key produced by [`MarkKind::as_str`].
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == key)
    }

    /// Diegetic UO ground presentation: `(name, graphic_id, hue)`.
    ///
    /// All graphics stay below `0x4000` so both legacy `0x1A` and modern `0xF3` clients render
    /// forensic scars directly on the ground.
    #[must_use]
    pub const fn appearance(self) -> (&'static str, u16, u16) {
        match self {
            Self::Scorch => ("scorch mark", 0x122B, 0x0455),
            Self::Ash => ("pile of ash", 0x0F8F, 0x03B2),
            Self::Puddle => ("water puddle", 0x122A, 0x0058),
            Self::OilSlick => ("oil slick", 0x122A, 0x0455),
            Self::SaltLine => ("salt line", 0x0F8F, 0x0481),
            Self::MiasmaResidue => ("miasma residue", 0x122A, 0x0044),
        }
    }
}

/// Fast local ground footprint on an ordinary spatial entity with `Position` + `InFacet` (RFC-0009).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainMark {
    /// Kind of mark on the tile.
    pub mark_kind: MarkKind,
    /// Mark strength (`0..=1000`).
    pub intensity: u16,
    /// Simulation tick when the mark was created or last refreshed.
    pub created_tick: u64,
    /// Number of ticks until the mark decays (`0` = permanent scar until scrubbed/overwritten).
    pub decay_ticks: u64,
}

/// Physical stimulus applied to tiles or entities (RFC-0006 Pillar B1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StimulusKind {
    /// Heat energy (raises temperature, evaporates wetness, ignites flammable matter).
    Thermal,
    /// Water/liquid (raises wetness, cools, quenches fire, leaves `Puddle` marks).
    Moisture,
    /// Electrical discharge (amplified by wetness/puddles, arcs across conductive tiles).
    Electric,
    /// Mechanical impact (shatters brittle matter).
    Kinetic,
    /// Corrosive toxic vapor (raises contamination, corrodes porous matter, leaves `MiasmaResidue`).
    Miasma,
    /// Flammable slick (raises contamination, leaves `OilSlick` marks).
    Oil,
}

impl StimulusKind {
    /// Every stimulus kind, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Thermal,
        Self::Moisture,
        Self::Electric,
        Self::Kinetic,
        Self::Miasma,
        Self::Oil,
    ];

    /// Stable storage key used in the op-log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Thermal => "Thermal",
            Self::Moisture => "Moisture",
            Self::Electric => "Electric",
            Self::Kinetic => "Kinetic",
            Self::Miasma => "Miasma",
            Self::Oil => "Oil",
        }
    }

    /// Parses a storage key produced by [`StimulusKind::as_str`].
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == key)
    }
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

// ---- Dungeon and Stone: explorers, knockouts and permadeath (RFC-0033 §3, §6) ----

/// Knockout charges a new explorer starts with and can hold (RFC-0033 §6): three falls are
/// survived, the fourth is permanent.
pub const KNOCKOUT_CHARGES_DEFAULT: u8 = 3;

/// How long a knocked-out mobile stays down before it may wake by itself: 45 s at 20 Hz
/// (RFC-0033 §6.1).
pub const DOWNED_TICKS: u64 = 900;

/// How long a downed victim cannot be executed again after an execution: 24 real hours at
/// 20 Hz (RFC-0033 §6.1), so one body cannot be drained of several charges in a row.
pub const EXECUTE_COOLDOWN_TICKS: u64 = 1_728_000;

/// An explorer's Dungeon-and-Stone progression and safety net (RFC-0033 §3.1). Instance-only;
/// a mobile without it reads as [`ExplorerProgress::NEW`], and the first change stores it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExplorerProgress {
    /// Explorer level: sets how many essences it can hold.
    pub level: u8,
    /// Experience from first kills of a species and achievements.
    pub xp: u32,
    /// Soul power left to pay for absorbed essences.
    pub soul_power: u16,
    /// Most soul power it can have.
    pub soul_power_max: u16,
    /// Falls it can still survive; at `0` the next fall is permanent.
    pub knockout_charges: u8,
    /// Most knockout charges it can hold.
    pub knockout_max: u8,
    /// Charges the temple has given back so far: each one doubles the next fee
    /// ([`temple_fee`]).
    pub temple_recoveries: u16,
    /// Essences the temple has taken out so far: each one doubles the fee of the next
    /// ([`temple_fee`]), apart from that of the charges (RFC-0043 §1).
    pub essences_removed: u16,
    /// Labyrinth cycles it went into through a plaza portal: its residence years, for the
    /// annual tax (RFC-0033 §9).
    pub cycles_entered: u32,
    /// What [`Self::cycles_entered`] was when it last fell; 0 when it never did.
    pub fell_in_cycle: u32,
}

impl ExplorerProgress {
    /// A new explorer: level 1, no experience, the soul power of its level
    /// ([`soul_power_for_level`]) and full knockout charges.
    pub const NEW: Self = Self {
        level: 1,
        xp: 0,
        soul_power: soul_power_for_level(1),
        soul_power_max: soul_power_for_level(1),
        knockout_charges: KNOCKOUT_CHARGES_DEFAULT,
        knockout_max: KNOCKOUT_CHARGES_DEFAULT,
        temple_recoveries: 0,
        essences_removed: 0,
        cycles_entered: 0,
        fell_in_cycle: 0,
    };

    /// How many cycles in a row it went through with no fall, up to the last one it entered.
    #[must_use]
    pub const fn cycles_unfallen(self) -> u32 {
        self.cycles_entered.saturating_sub(self.fell_in_cycle)
    }

    /// Adds `xp` (saturating) and raises the level to what the experience is worth: the most
    /// soul power grows with it, and the explorer has the difference to spend at once.
    #[must_use]
    pub(crate) fn earning(mut self, xp: u32) -> Self {
        self.xp = self.xp.saturating_add(xp);
        while self.level < u8::MAX && self.xp >= xp_for_level(self.level + 1) {
            self.level += 1;
            let most = soul_power_for_level(self.level).max(self.soul_power_max);
            self.soul_power += most - self.soul_power_max;
            self.soul_power_max = most;
        }
        self
    }
}

/// The experience at which an explorer reaches `level`: each level asks 5 more than the one
/// before it did, so 5 for level 2, 15 for level 3, 30 for level 4 (RFC-0033 §3.1). A
/// provisional rule, decided on 2026-12-24; change it here.
#[must_use]
pub const fn xp_for_level(level: u8) -> u32 {
    let below = level.saturating_sub(1) as u32;
    5 * below * (below + 1) / 2
}

/// The most soul power an explorer of `level` holds: `10 + 5 × level` (RFC-0033 §3.1). A
/// provisional rule, decided on 2026-12-20; change it here.
#[must_use]
pub const fn soul_power_for_level(level: u8) -> u16 {
    10 + 5 * level as u16
}

/// Magic stones the temple asks for one of its services after `earlier` ones of the same kind:
/// `100 × 2^earlier`, capped at `u32::MAX`. It gives back a knockout charge (RFC-0033 §6.2) and
/// takes an essence out (RFC-0043 §1).
#[must_use]
pub const fn temple_fee(earlier: u16) -> u32 {
    if earlier >= 25 {
        return u32::MAX;
    }
    100 << earlier
}

impl Default for ExplorerProgress {
    fn default() -> Self {
        Self::NEW
    }
}

/// A knocked-out mobile, lying on the ground since `since_tick` (RFC-0033 §6.1). It may wake
/// by itself from `wake_tick` on, or be revived earlier. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Downed {
    /// Tick it fell.
    pub since_tick: u64,
    /// First tick it may wake by itself.
    pub wake_tick: u64,
}

/// A rest being taken by an innkeeper (RFC-0033 §6.2). Only the time in the world counts: whoever
/// logs out, by itself or because the shard stopped, keeps what it rested and goes on from there.
/// Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct InnRest {
    /// Ticks rested before `since_tick`.
    pub rested_ticks: u64,
    /// Since when it rests again, or `None` while it is logged out.
    pub since_tick: Option<u64>,
}

impl InnRest {
    /// Ticks rested in all by tick `now`.
    #[must_use]
    pub fn rested_by(self, now: u64) -> u64 {
        let running = self.since_tick.map_or(0, |since| now.saturating_sub(since));
        self.rested_ticks.saturating_add(running)
    }
}

/// What is left of an explorer of an account that died for good (RFC-0033 §6.3), on an entity of
/// its own: it outlives the character, whose slot its player may free. Its `(FirstKill, species)`
/// pairs are the species that explorer had killed. Nothing changes one once written.
/// Instance-only.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Epitaph {
    /// The account that played it.
    pub account: u64,
    /// Its name.
    pub name: String,
    /// The level it reached.
    pub level: u8,
    /// Labyrinth cycles it went into.
    pub cycles_entered: u32,
    /// Tick it died.
    pub died_tick: u64,
    /// The facet it died on.
    pub facet: Facet,
    /// Where it died.
    pub at: Point3D,
    /// The creature that killed it, by name. `None` for whatever else: who a person that killed
    /// it was is for the law to find out (RFC-0027).
    pub killer: Option<String>,
}

/// A mobile that fell with no knockout charge left: dead for good (RFC-0033 §6.3). It is never
/// resurrected; it stays as a record. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permadead {
    /// Tick it died.
    pub died_tick: u64,
    /// Who killed it, or `None` when nobody did.
    pub cause_serial: Option<Serial>,
}

/// A downed victim nobody may execute again before `until_tick` (RFC-0033 §6.1).
/// Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecuteCooldown {
    /// First tick it can be executed again.
    pub until_tick: u64,
}

/// Non-fragmenting tag relation `(Explorer, FirstKill, SpeciesPrefab)`: the explorer has killed
/// one of this species (RFC-0033 §3.1). The species is the `IsA` prefab its creatures share.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct FirstKill;

/// Non-fragmenting relation `(Explorer, SpeciesKills, SpeciesPrefab)` carrying how many of the
/// species the explorer has killed (RFC-0033 §3.1): the drop resonance curve and the bestiary
/// read it.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpeciesKills(pub u32);

// ---- Dungeon and Stone: the Labyrinth's cycle and its portals (RFC-0033 §2–3) ----

/// Ticks after a cycle's start at which the Blue portal closes: 10 minutes at 20 Hz
/// (RFC-0033 §2.2).
pub const BLUE_CLOSES_TICKS: u64 = 12_000;
/// Ticks after a cycle's start at which the Red portal opens: 50 minutes.
pub const RED_OPENS_TICKS: u64 = 60_000;
/// Ticks after a cycle's start at which the Red portal closes: 60 minutes.
pub const RED_CLOSES_TICKS: u64 = 72_000;
/// Ticks after a cycle's start at which the first floor closes and expels everyone on it:
/// 120 minutes.
pub const FLOOR1_EXPULSION_TICKS: u64 = 144_000;
/// Ticks after a cycle's start at which the first floor's ways down to the second open: 60
/// minutes, as the Red portal closes (provisional, RFC-0033 §3.3). They close with the first
/// floor.
pub const DESCENT_OPENS_TICKS: u64 = 72_000;
/// Ticks after a cycle's start at which the second floor closes and expels everyone on it:
/// 180 minutes (RFC-0033 §2.2), an hour after the first floor.
pub const FLOOR2_EXPULSION_TICKS: u64 = 216_000;

/// What a portal is for (RFC-0033 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PortalKind {
    /// The primary portal on the Dimensional Plaza: open for the first 10 minutes.
    Blue,
    /// The late portal on the plaza: open from minute 50 to 60, to the same first floor.
    Red,
    /// A way down to the next floor.
    Descent,
    /// The lower end of a way down (RFC-0045 §4): back up to the floor it came from.
    Ascent,
    /// The way into a rift, an instance opened on demand.
    Rift,
    /// The way out of a rift whose guardian fell (RFC-0043 §6). It has two ends: the one in the
    /// rift's place stands open, and the one outside never opens, for it only leads out.
    RiftExit,
}

/// One monthly cycle of the Labyrinth (RFC-0033 §2), on a social entity. At most one is
/// active at a time. Instance-only.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct LabyrinthCycle {
    /// Which cycle, counted from 1.
    pub cycle_id: u64,
    /// Tick it opened (`x` in RFC-0033 §2.2): every portal and expulsion is timed from it.
    pub start_tick: u64,
    /// Tick the first floor closes and expels everyone on it.
    pub floor1_expulsion_tick: u64,
    /// What this cycle's first floor is dug from (RFC-0040 §3); 0 leaves it as the shard
    /// opened it.
    pub floor1_seed: u64,
    /// Where on its first floor each of those who died for good there fell, in that order. It
    /// is kept here because their records go with them when they are deleted.
    pub fallen: Vec<Point3D>,
    /// Whether it is still running: it stops when its first floor is expelled.
    pub active: bool,
}

/// A portal standing in the world (RFC-0033 §2), on an item entity with a place. Which
/// cycle it belongs to is the active one. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortalGate {
    /// What the portal is for.
    pub kind: PortalKind,
    /// Tick it opens.
    pub opens_tick: u64,
    /// Tick it closes.
    pub closes_tick: u64,
    /// The facet it leads to: a Labyrinth floor.
    pub target_facet: Facet,
    /// Whether whoever enters arrives at a spot the shard draws, not one fixed spot.
    pub random_arrival: bool,
    /// Whether it lets anyone through now: the shard opens and closes it on its ticks.
    pub open: bool,
}

/// The rule of one Labyrinth floor (RFC-0033 §1, §2.2), on a social entity. Floor `n` is
/// facet `n` (`Facet::from_id`). Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorRule {
    /// Which floor, from 1.
    pub floor_number: u8,
    /// Whether the floor starts over every cycle (floors 1 to 5).
    pub resets_on_cycle: bool,
    /// Tick everyone still on the floor is sent back to Rafdonia.
    pub expulsion_tick: u64,
}

/// How an explorer entered the Labyrinth this cycle (RFC-0033 §2.2): pioneers come through
/// the Blue portal, latecomers through the Red. Instance-only, on a mobile.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CycleEntry {
    /// The cycle it entered.
    pub cycle_id: u64,
    /// The portal it came through.
    pub portal: PortalKind,
    /// Tick it entered.
    pub entered_tick: u64,
}

// ---- Dungeon and Stone: essences and stones (RFC-0033 §3) ----

/// Most taming progress an absorbed essence reaches (RFC-0033 §3.1).
pub const ESSENCE_TAMING_MAX: u16 = 1000;
/// Highest grade of a creature, its essence and its stones.
pub const GRADE_HIGHEST: u8 = 1;
/// Lowest grade of a creature, its essence and its stones.
pub const GRADE_LOWEST: u8 = 10;

/// What a grade is worth, more the higher it is: 9 for grade 1, 1 for grade 9. Grade 10 is worth
/// the same 1, provisionally: nothing in the game has it yet.
#[must_use]
pub const fn grade_rank(grade: u8) -> u8 {
    match GRADE_LOWEST.saturating_sub(grade) {
        0 => 1,
        rank => rank,
    }
}

/// The colour of an essence (RFC-0033 §3.1): what kind of power it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EssenceColor {
    /// White.
    White,
    /// Yellow.
    Yellow,
    /// Red.
    Red,
    /// Green.
    Green,
    /// Black.
    Black,
    /// Blue.
    Blue,
    /// Rainbow: a guardian's.
    Rainbow,
}

/// What an essence gives its explorer (RFC-0033 §3.1, devir-monstro). Shared from the
/// essence's `IsA` prefab (`Essence_Goblin_Green`) via `(OnInstantiate, Inherit)`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct EssenceProps {
    /// Grade, from [`GRADE_LOWEST`] to [`GRADE_HIGHEST`].
    pub grade: u8,
    /// Its colour.
    pub color: EssenceColor,
    /// Whether it came from a guardian.
    pub is_guardian: bool,
    /// The passive it grants.
    pub passive_id: u16,
    /// The actives it grants: a common essence fills one, a rainbow guardian's all four; 0 is
    /// none.
    pub active_ids: [u16; 4],
    /// Soul power it costs to hold.
    pub soul_cost: u16,
}

/// An essence lying where its creature fell, until `expires_tick` (RFC-0033 §3.2).
/// Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EssenceDrop {
    /// Tick from which it fades, if it lies on the ground then.
    pub expires_tick: u64,
}

/// Non-fragmenting relation `(Explorer, AbsorbedEssence, Essence)`: the explorer holds the
/// essence and is taming it (RFC-0033 §3.1).
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbsorbedEssence {
    /// How far the essence is tamed, `0..=`[`ESSENCE_TAMING_MAX`].
    pub taming_progress: u16,
    /// Tick it was absorbed.
    pub absorbed_tick: u64,
}

/// A magic stone, Rafdonia's money (RFC-0033 §3.1, §7 front 6). Shared from the stone's item
/// type via `(OnInstantiate, Inherit)`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct MagicStone {
    /// Grade: 9 is worth about 20 stones, 8 about 100, 7 about 500.
    pub grade: u8,
}

/// A fragment stone that reads the past (RFC-0033 §3.1, Phase 2 forensics). Instance-only:
/// each stone spends its own charges.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FragmentStone {
    /// Readings left.
    pub charges: u8,
    /// How far back a reading reaches, in ticks.
    pub lookback_ticks: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: [SkillLock; 3] = [SkillLock::Up; 3];

    fn stats(str_val: u16, dex_val: u16, int_val: u16) -> Stats {
        Stats {
            str_val,
            dex_val,
            int_val,
        }
    }

    #[test]
    fn a_stat_rises_a_point_under_its_max_and_the_cap() {
        assert_eq!(
            stats(50, 20, 10).gain(Stat::Dex, false, UP),
            Some(stats(50, 21, 10))
        );
        assert_eq!(stats(STAT_MAX, 20, 10).gain(Stat::Str, false, UP), None);
        assert_eq!(stats(100, 100, 25).gain(Stat::Int, true, UP), None);
    }

    #[test]
    fn only_a_stat_set_to_rise_rises() {
        let locks = [SkillLock::Locked, SkillLock::Down, SkillLock::Up];
        assert_eq!(stats(50, 20, 10).gain(Stat::Str, false, locks), None);
        assert_eq!(stats(50, 20, 10).gain(Stat::Dex, false, locks), None);
        assert_eq!(
            stats(50, 20, 10).gain(Stat::Int, false, locks),
            Some(stats(50, 20, 11))
        );
    }

    #[test]
    fn a_stat_set_to_fall_makes_room_at_the_cap_or_with_atrophy() {
        let locks = [SkillLock::Up, SkillLock::Down, SkillLock::Down];
        assert_eq!(
            stats(100, 75, 50).gain(Stat::Str, false, locks),
            Some(stats(100, 75, 49)),
            "at the cap a stat set to fall gives way even when Str is at its max"
        );
        assert_eq!(
            stats(90, 75, 60).gain(Stat::Str, false, locks),
            Some(stats(91, 75, 59)),
            "at the cap the lower of the two stats set to fall gives way"
        );
        assert_eq!(
            stats(50, 30, 40).gain(Stat::Str, true, locks),
            Some(stats(51, 29, 40)),
            "atrophy lowers one even under the cap"
        );
        assert_eq!(
            stats(90, 10, 125).gain(Stat::Str, false, locks),
            Some(stats(91, 10, 124)),
            "a stat at the floor never falls"
        );
        assert_eq!(
            stats(95, 10, 10).gain(Stat::Str, true, locks),
            Some(stats(96, 10, 10)),
            "nothing left to fall"
        );
    }
}
