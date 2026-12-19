//! JSON mapping for persisted components.
//!
//! `uo-ecsr` deliberately does not depend on `serde`, so none of its types implement
//! `Serialize` or `Deserialize`. Every persisted component therefore has a private JSON mirror
//! in this module, and both directions are wired through `match` expressions without wildcard
//! arms: adding a variant to [`SnapshotComponent`] or to a mapped `uo-types` enum fails to
//! compile until it has been given a storage form.
//!
//! # Storage format
//!
//! * Each component is one JSON object with a fixed set of required fields. Unknown fields,
//!   missing fields and out-of-range numbers are errors, so nothing is skipped silently.
//! * `uo-types` enums are stored by name (`"East"`, `"OneHanded"`, `"Murderer"`). A stored
//!   name that matches no variant is an error.
//! * Serials inside JSON are written exactly as [`Serial`] displays them (`"0x40000001"`).

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uo_ecsr::{
    Amount, AuthoritySeal, Body, ChronicleEntry, ClaimRecord, Collective, CollectiveRole, Creature,
    Crisis, CrisisStage, DamageRange, Dead, EquipSlot, Facing, HUNGER_MAX, Hidden, Hue, Hunger,
    LiftOrigin, MATERIAL_SCALE_MAX, MAX_SEAL_QUALITY, MarkKind, MaterialProps, MaterialState, Mind,
    MindTier, MirrorPhase, MirrorSpirit, Murders, Name, OPINION_MAX, OPINION_MIN, POISON_LEVEL_MAX,
    PetOrder, PlayerCharacter, Poisoned, Position, RelationData, RelationKind, SkillValue, Skills,
    SnapshotComponent, StatLocks, Stats, Temper, TerrainMark, Vitals, WarMode, Weight,
};
use uo_types::{Direction, Facet, Layer, Notoriety, Point3D, SKILL_COUNT, Serial, SkillLock};

use crate::error::DbError;

/// Defines both directions of a `uo-types` enum's storage names.
///
/// The forward function matches every variant explicitly, so a new variant breaks the build
/// until it is assigned a storage name. The reverse function yields `None` for unknown names.
macro_rules! storage_names {
    ($to:ident, $from:ident, $ty:ty { $($variant:path => $name:literal),+ $(,)? }) => {
        fn $to(value: $ty) -> &'static str {
            match value {
                $($variant => $name,)+
            }
        }

        fn $from(name: &str) -> Option<$ty> {
            match name {
                $($name => Some($variant),)+
                _ => None,
            }
        }
    };
}

storage_names!(
    direction_name,
    direction_from_name,
    Direction {
        Direction::North => "North",
        Direction::Right => "Right",
        Direction::East => "East",
        Direction::Down => "Down",
        Direction::South => "South",
        Direction::Left => "Left",
        Direction::West => "West",
        Direction::Up => "Up",
    }
);

storage_names!(
    layer_name,
    layer_from_name,
    Layer {
        Layer::OneHanded => "OneHanded",
        Layer::TwoHanded => "TwoHanded",
        Layer::Shoes => "Shoes",
        Layer::Pants => "Pants",
        Layer::Shirt => "Shirt",
        Layer::Helm => "Helm",
        Layer::Gloves => "Gloves",
        Layer::Ring => "Ring",
        Layer::Talisman => "Talisman",
        Layer::Neck => "Neck",
        Layer::Hair => "Hair",
        Layer::Waist => "Waist",
        Layer::InnerTorso => "InnerTorso",
        Layer::Bracelet => "Bracelet",
        Layer::FacialHair => "FacialHair",
        Layer::MiddleTorso => "MiddleTorso",
        Layer::Earrings => "Earrings",
        Layer::Arms => "Arms",
        Layer::Cloak => "Cloak",
        Layer::Backpack => "Backpack",
        Layer::OuterTorso => "OuterTorso",
        Layer::OuterLegs => "OuterLegs",
        Layer::Mount => "Mount",
        Layer::ShopBuy => "ShopBuy",
        Layer::ShopResale => "ShopResale",
        Layer::ShopSell => "ShopSell",
        Layer::Bank => "Bank",
    }
);

storage_names!(
    notoriety_name,
    notoriety_from_name,
    Notoriety {
        Notoriety::Innocent => "Innocent",
        Notoriety::Ally => "Ally",
        Notoriety::CanBeAttacked => "CanBeAttacked",
        Notoriety::Criminal => "Criminal",
        Notoriety::Enemy => "Enemy",
        Notoriety::Murderer => "Murderer",
        Notoriety::Invulnerable => "Invulnerable",
    }
);

storage_names!(
    skill_lock_name,
    skill_lock_from_name,
    SkillLock {
        SkillLock::Up => "Up",
        SkillLock::Down => "Down",
        SkillLock::Locked => "Locked",
    }
);

storage_names!(
    mirror_phase_name,
    mirror_phase_from_name,
    MirrorPhase {
        MirrorPhase::Latent => "Latent",
        MirrorPhase::Resonant => "Resonant",
        MirrorPhase::Manifest => "Manifest",
        MirrorPhase::Ruptured => "Ruptured",
    }
);

pub(crate) fn mark_kind_name(kind: MarkKind) -> &'static str {
    kind.as_str()
}

pub(crate) fn mark_kind_from_name(name: &str) -> Option<MarkKind> {
    MarkKind::parse(name)
}

storage_names!(
    collective_role_name,
    collective_role_from_name,
    CollectiveRole {
        CollectiveRole::Founder => "founder",
        CollectiveRole::Officer => "officer",
        CollectiveRole::Member => "member",
        CollectiveRole::Agent => "agent",
        CollectiveRole::Dependent => "dependent",
    }
);

storage_names!(
    facet_name,
    facet_from_name,
    Facet {
        Facet::Felucca => "Felucca",
        Facet::Trammel => "Trammel",
        Facet::Ilshenar => "Ilshenar",
        Facet::Malas => "Malas",
        Facet::Tokuno => "Tokuno",
        Facet::TerMur => "TerMur",
    }
);

storage_names!(
    crisis_stage_name,
    crisis_stage_from_name,
    CrisisStage {
        CrisisStage::Seed => "seed",
        CrisisStage::Escalation => "escalation",
        CrisisStage::Peak => "peak",
        CrisisStage::Resolution => "resolution",
        CrisisStage::Aftermath => "aftermath",
    }
);

storage_names!(
    mind_tier_name,
    mind_tier_from_name,
    MindTier {
        MindTier::Inert => "inert",
        MindTier::Common => "common",
        MindTier::Notable => "notable",
        MindTier::Prominent => "prominent",
        MindTier::Slow => "slow",
        MindTier::Chronicler => "chronicler",
    }
);

/// A [`Point3D`]: `{"x": 1495, "y": 1629, "z": 10}`. Doubles as the mirror of [`Position`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PointJson {
    x: u16,
    y: u16,
    z: i8,
}

/// `{"name": "Aldric"}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NameJson {
    name: String,
}

/// `{"direction": "East", "running": true}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FacingJson {
    direction: String,
    running: bool,
}

/// `{"body": 400}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyJson {
    body: u16,
}

/// `{"hue": 1002}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HueJson {
    hue: u16,
}

/// `{"layer": "OneHanded"}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EquipSlotJson {
    layer: String,
}

/// `{"weight": 7}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WeightJson {
    weight: u16,
}

/// `{"amount": 50}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AmountJson {
    amount: u16,
}

/// `{"flammability":900,"conductivity":10,"brittleness":400,"buoyancy":750,"porosity":850,"thermal_resistance":50,"max_integrity":30}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MaterialPropsJson {
    flammability: u16,
    conductivity: u16,
    brittleness: u16,
    buoyancy: u16,
    porosity: u16,
    thermal_resistance: u16,
    max_integrity: u16,
}

/// `{"temperature":20,"wetness":0,"integrity":30,"ignited":false,"contamination":0}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialStateJson {
    temperature: i16,
    wetness: u16,
    integrity: u16,
    ignited: bool,
    contamination: u16,
}

/// `{"mark_kind":"Scorch","intensity":600,"created_tick":12,"decay_ticks":0}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TerrainMarkJson {
    mark_kind: String,
    intensity: u16,
    created_tick: u64,
    decay_ticks: u64,
}

/// `{"subject": "0x00000001", "beneficiary": "0x00000002", "obligation_amount": 500, "claim_label": "Debt IOU", "revoked": false}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimRecordJson {
    subject: String,
    beneficiary: String,
    obligation_amount: u32,
    claim_label: String,
    revoked: bool,
}

/// `{"issuer": "0x00000001", "intact": true, "forged_quality": 650}` (`forged_quality` omitted when authentic).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoritySealJson {
    issuer: String,
    intact: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    forged_quality: Option<u16>,
}

/// `{"str": 60, "dex": 50, "int": 40}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatsJson {
    str: u16,
    dex: u16,
    int: u16,
}

/// `{"hits": 100, "hits_max": 100, "stam": 100, "stam_max": 100, "mana": 100, "mana_max": 100}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VitalsJson {
    hits: u16,
    hits_max: u16,
    stam: u16,
    stam_max: u16,
    mana: u16,
    mana_max: u16,
}

/// `{"active": true, "notoriety": "Murderer"}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WarModeJson {
    active: bool,
    notoriety: String,
}

/// `{"skills": [{"skill": 1, "base": 500, "lock": "Up"}]}`: only the skills that differ from
/// `0.0` and `Up`, by ascending zero-based id; every skill left out is `0.0` and `Up`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillsJson {
    skills: Vec<SkillEntryJson>,
}

/// One entry of [`SkillsJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillEntryJson {
    skill: u8,
    base: u16,
    lock: String,
}

/// `{"kind": "guild", "cohesion": 100, "wealth": 500, "reputation": 250, "threat": 0, "morale": 150, "member_count": 12}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CollectiveJson {
    kind: String,
    cohesion: i16,
    wealth: u64,
    reputation: i16,
    threat: u16,
    morale: i16,
    member_count: u32,
}

/// `{"stage": "escalation", "intensity": 650, "center": {"x": 1500, "y": 1620, "z": 0}, "radius": 24}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CrisisJson {
    stage: String,
    intensity: u16,
    center: PointJson,
    radius: u16,
}

/// `{"tier": "prominent", "plan_due_tick": 120, "last_wake_tick": 100, "budget_remaining": 20, "renown": 50}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MindJson {
    tier: String,
    plan_due_tick: u64,
    last_wake_tick: u64,
    budget_remaining: u16,
    renown: u32,
}

/// `{"title": "Chronicle", "body": "...", "recorded_tick": 42, "source_op_id": 15}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChronicleEntryJson {
    title: String,
    body: String,
    recorded_tick: u64,
    source_op_id: i64,
}

/// `{"score": 500}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpinionPayloadJson {
    score: i16,
}

/// `{"amount": 250}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwesPayloadJson {
    amount: u32,
}

/// `{"role": "founder"}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CollectiveMemberPayloadJson {
    role: String,
}
/// `{"account": 7, "slot": 0, "online": false}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayerCharacterJson {
    account: u64,
    slot: u8,
    online: bool,
}

/// `{"body": 400, "hue": 33770}`: a ghost's living body and hue (RFC-0023).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeadJson {
    body: u16,
    hue: u16,
}

/// `{"count": 5}`: a mobile's murder count (RFC-0027).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MurdersJson {
    count: u16,
}

/// `{"level": 1}`: how strong the poison in a mobile is, `0` (Lesser) to `4` (Lethal).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoisonedJson {
    level: u8,
}

/// `{"hunger": 14}`: how fed a mobile is, `0` (starving) to `20` (full).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HungerJson {
    hunger: u8,
}

/// `{"str": "up", "dex": "down", "int": "locked"}`: the lock arrows of a mobile's stats
/// (RFC-0015 §5), named as skill locks are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatLocksJson {
    str: String,
    dex: String,
    int: String,
}

/// `{"stealth_steps": 0}`: a mobile hidden from sight, and the steps it may still take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HiddenJson {
    stealth_steps: u16,
}

/// `{"order": "follow", "target": "0x00000001"}`: a tamed creature's standing order
/// (RFC-0032); `target` is left out for the orders that take none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PetOrderJson {
    order: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
}

/// `{"home": {"x": 1495, "y": 1629, "z": 10}, "range": 8, "temper": "timid"}`; `temper` is
/// left out for a calm creature, so rows written before RFC-0020 read as calm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreatureJson {
    home: PointJson,
    range: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    temper: Option<String>,
    /// `[min, max]`, left out for a creature that fights with fists (and in rows older than
    /// RFC-0023 §11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    damage: Option<[u16; 2]>,
}

/// `{"resonance": 420, "phase": "Resonant", "material_facet": "Felucca",
/// "mirror_facet": "Malas", "phase_hue": 1170, "anchor_strength": 800}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorSpiritJson {
    resonance: u16,
    phase: String,
    material_facet: String,
    mirror_facet: String,
    phase_hue: u16,
    anchor_strength: u16,
}
/// A [`Temper`] as stored in the database: `None` for calm (the default), its name otherwise.
pub(crate) fn temper_json(temper: Temper) -> Option<String> {
    (temper != Temper::Calm).then(|| temper.as_str().to_string())
}

/// The [`Temper`] stored as `name` (see [`temper_json`]).
pub(crate) fn temper_from_json(name: Option<&str>, context: &str) -> Result<Temper, DbError> {
    match name {
        None => Ok(Temper::Calm),
        Some(name) => Temper::from_name(name)
            .ok_or_else(|| DbError::invalid(context, format_args!("unknown temper {name:?}"))),
    }
}

/// `{"Ground": {"pos": {...}}}`, `{"Container": {"container": "0x40000001"}}` or
/// `{"Equipped": {"mobile": "0x00000002", "layer": "OneHanded"}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum LiftOriginJson {
    /// Lifted from the ground at `pos`.
    Ground {
        /// Ground position before the lift.
        pos: PointJson,
    },
    /// Lifted out of `container`.
    Container {
        /// Container serial as hexadecimal text.
        container: String,
    },
    /// Unequipped from `mobile`.
    Equipped {
        /// Wearing mobile serial as hexadecimal text.
        mobile: String,
        /// Layer it occupied, by name.
        layer: String,
    },
}

/// One element of a prefab's `components_json` array: `{"type": "Body", "data": {"body": 400}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentEntryJson {
    #[serde(rename = "type")]
    type_name: String,
    data: serde_json::Value,
}

/// A JSON mirror of one persisted component payload.
trait ComponentJson: Sized + Serialize + DeserializeOwned {
    /// The `uo_ecsr` component mirrored by this document.
    type Domain;

    /// Builds the JSON document for `value`.
    fn from_domain(value: &Self::Domain) -> Self;

    /// Rebuilds the component, rejecting stored values that have no `uo_ecsr` equivalent.
    fn into_domain(self, context: &str) -> Result<Self::Domain, DbError>;
}

impl From<Point3D> for PointJson {
    fn from(value: Point3D) -> Self {
        Self {
            x: value.x,
            y: value.y,
            z: value.z,
        }
    }
}

impl From<PointJson> for Point3D {
    fn from(value: PointJson) -> Self {
        Self::new(value.x, value.y, value.z)
    }
}

impl ComponentJson for NameJson {
    type Domain = Name;

    fn from_domain(value: &Name) -> Self {
        Self {
            name: value.0.clone(),
        }
    }

    fn into_domain(self, _context: &str) -> Result<Name, DbError> {
        Ok(Name(self.name))
    }
}

impl ComponentJson for PointJson {
    type Domain = Position;

    fn from_domain(value: &Position) -> Self {
        Self::from(value.0)
    }

    fn into_domain(self, _context: &str) -> Result<Position, DbError> {
        Ok(Position(self.into()))
    }
}

impl ComponentJson for FacingJson {
    type Domain = Facing;

    fn from_domain(value: &Facing) -> Self {
        Self {
            direction: direction_name(value.direction).to_string(),
            running: value.running,
        }
    }

    fn into_domain(self, context: &str) -> Result<Facing, DbError> {
        let direction = direction_from_name(&self.direction).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown direction {:?}", self.direction),
            )
        })?;
        Ok(Facing {
            direction,
            running: self.running,
        })
    }
}

impl ComponentJson for BodyJson {
    type Domain = Body;

    fn from_domain(value: &Body) -> Self {
        Self { body: value.0 }
    }

    fn into_domain(self, _context: &str) -> Result<Body, DbError> {
        Ok(Body(self.body))
    }
}

impl ComponentJson for HueJson {
    type Domain = Hue;

    fn from_domain(value: &Hue) -> Self {
        Self { hue: value.0 }
    }

    fn into_domain(self, _context: &str) -> Result<Hue, DbError> {
        Ok(Hue(self.hue))
    }
}

impl ComponentJson for EquipSlotJson {
    type Domain = EquipSlot;

    fn from_domain(value: &EquipSlot) -> Self {
        Self {
            layer: layer_name(value.0).to_string(),
        }
    }

    fn into_domain(self, context: &str) -> Result<EquipSlot, DbError> {
        let layer = layer_from_name(&self.layer).ok_or_else(|| {
            DbError::invalid(context, format_args!("unknown layer {:?}", self.layer))
        })?;
        Ok(EquipSlot(layer))
    }
}

impl ComponentJson for WeightJson {
    type Domain = Weight;

    fn from_domain(value: &Weight) -> Self {
        Self { weight: value.0 }
    }

    fn into_domain(self, _context: &str) -> Result<Weight, DbError> {
        Ok(Weight(self.weight))
    }
}

impl ComponentJson for AmountJson {
    type Domain = Amount;

    fn from_domain(value: &Amount) -> Self {
        Self { amount: value.0 }
    }

    fn into_domain(self, context: &str) -> Result<Amount, DbError> {
        if self.amount == 0 {
            return Err(DbError::invalid(context, "an item stack cannot be empty"));
        }
        Ok(Amount(self.amount))
    }
}

impl From<&MaterialProps> for MaterialPropsJson {
    fn from(value: &MaterialProps) -> Self {
        Self {
            flammability: value.flammability,
            conductivity: value.conductivity,
            brittleness: value.brittleness,
            buoyancy: value.buoyancy,
            porosity: value.porosity,
            thermal_resistance: value.thermal_resistance,
            max_integrity: value.max_integrity,
        }
    }
}

impl MaterialPropsJson {
    pub(crate) fn into_props(self, context: &str) -> Result<MaterialProps, DbError> {
        let props = MaterialProps {
            flammability: self.flammability,
            conductivity: self.conductivity,
            brittleness: self.brittleness,
            buoyancy: self.buoyancy,
            porosity: self.porosity,
            thermal_resistance: self.thermal_resistance,
            max_integrity: self.max_integrity,
        };
        if !props.is_valid() {
            return Err(DbError::invalid(
                context,
                format_args!("material property exceeds {MATERIAL_SCALE_MAX}"),
            ));
        }
        Ok(props)
    }
}

impl ComponentJson for MaterialPropsJson {
    type Domain = MaterialProps;

    fn from_domain(value: &MaterialProps) -> Self {
        Self::from(value)
    }

    fn into_domain(self, context: &str) -> Result<MaterialProps, DbError> {
        self.into_props(context)
    }
}

impl ComponentJson for MaterialStateJson {
    type Domain = MaterialState;

    fn from_domain(value: &MaterialState) -> Self {
        Self {
            temperature: value.temperature,
            wetness: value.wetness,
            integrity: value.integrity,
            ignited: value.ignited,
            contamination: value.contamination,
        }
    }

    fn into_domain(self, context: &str) -> Result<MaterialState, DbError> {
        if self.wetness > MATERIAL_SCALE_MAX || self.contamination > MATERIAL_SCALE_MAX {
            return Err(DbError::invalid(
                context,
                format_args!("material saturation exceeds {MATERIAL_SCALE_MAX}"),
            ));
        }
        Ok(MaterialState {
            temperature: self.temperature,
            wetness: self.wetness,
            integrity: self.integrity,
            ignited: self.ignited,
            contamination: self.contamination,
        })
    }
}

impl ComponentJson for TerrainMarkJson {
    type Domain = TerrainMark;

    fn from_domain(value: &TerrainMark) -> Self {
        Self {
            mark_kind: mark_kind_name(value.mark_kind).to_string(),
            intensity: value.intensity,
            created_tick: value.created_tick,
            decay_ticks: value.decay_ticks,
        }
    }

    fn into_domain(self, context: &str) -> Result<TerrainMark, DbError> {
        let mark_kind = mark_kind_from_name(&self.mark_kind).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown mark kind {:?}", self.mark_kind),
            )
        })?;
        if self.intensity > MATERIAL_SCALE_MAX {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "mark intensity {} exceeds {MATERIAL_SCALE_MAX}",
                    self.intensity
                ),
            ));
        }
        Ok(TerrainMark {
            mark_kind,
            intensity: self.intensity,
            created_tick: self.created_tick,
            decay_ticks: self.decay_ticks,
        })
    }
}

impl ComponentJson for ClaimRecordJson {
    type Domain = ClaimRecord;

    fn from_domain(value: &ClaimRecord) -> Self {
        Self {
            subject: value.subject.to_string(),
            beneficiary: value.beneficiary.to_string(),
            obligation_amount: value.obligation_amount,
            claim_label: value.claim_label.clone(),
            revoked: value.revoked,
        }
    }

    fn into_domain(self, context: &str) -> Result<ClaimRecord, DbError> {
        Ok(ClaimRecord {
            subject: parse_serial(&self.subject, context)?,
            beneficiary: parse_serial(&self.beneficiary, context)?,
            obligation_amount: self.obligation_amount,
            claim_label: self.claim_label,
            revoked: self.revoked,
        })
    }
}

impl ComponentJson for AuthoritySealJson {
    type Domain = AuthoritySeal;

    fn from_domain(value: &AuthoritySeal) -> Self {
        Self {
            issuer: value.issuer.to_string(),
            intact: value.intact,
            forged_quality: value.forged_quality,
        }
    }

    fn into_domain(self, context: &str) -> Result<AuthoritySeal, DbError> {
        if let Some(q) = self.forged_quality
            && q > MAX_SEAL_QUALITY
        {
            return Err(DbError::invalid(
                context,
                format_args!("forged_quality {q} exceeds maximum {MAX_SEAL_QUALITY}"),
            ));
        }
        Ok(AuthoritySeal {
            issuer: parse_serial(&self.issuer, context)?,
            intact: self.intact,
            forged_quality: self.forged_quality,
        })
    }
}

impl ComponentJson for StatsJson {
    type Domain = Stats;

    fn from_domain(value: &Stats) -> Self {
        Self {
            str: value.str_val,
            dex: value.dex_val,
            int: value.int_val,
        }
    }

    fn into_domain(self, _context: &str) -> Result<Stats, DbError> {
        Ok(Stats {
            str_val: self.str,
            dex_val: self.dex,
            int_val: self.int,
        })
    }
}

impl ComponentJson for VitalsJson {
    type Domain = Vitals;

    fn from_domain(value: &Vitals) -> Self {
        Self {
            hits: value.hits,
            hits_max: value.hits_max,
            stam: value.stam,
            stam_max: value.stam_max,
            mana: value.mana,
            mana_max: value.mana_max,
        }
    }

    fn into_domain(self, _context: &str) -> Result<Vitals, DbError> {
        Ok(Vitals {
            hits: self.hits,
            hits_max: self.hits_max,
            stam: self.stam,
            stam_max: self.stam_max,
            mana: self.mana,
            mana_max: self.mana_max,
        })
    }
}

impl ComponentJson for WarModeJson {
    type Domain = WarMode;

    fn from_domain(value: &WarMode) -> Self {
        Self {
            active: value.active,
            notoriety: notoriety_name(value.notoriety).to_string(),
        }
    }

    fn into_domain(self, context: &str) -> Result<WarMode, DbError> {
        let notoriety = notoriety_from_name(&self.notoriety).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown notoriety {:?}", self.notoriety),
            )
        })?;
        Ok(WarMode {
            active: self.active,
            notoriety,
        })
    }
}

impl ComponentJson for PlayerCharacterJson {
    type Domain = PlayerCharacter;

    fn from_domain(value: &PlayerCharacter) -> Self {
        Self {
            account: value.account,
            slot: value.slot,
            online: value.online,
        }
    }

    fn into_domain(self, _context: &str) -> Result<PlayerCharacter, DbError> {
        Ok(PlayerCharacter {
            account: self.account,
            slot: self.slot,
            online: self.online,
        })
    }
}

impl ComponentJson for CreatureJson {
    type Domain = Creature;

    fn from_domain(value: &Creature) -> Self {
        Self {
            home: value.home.into(),
            range: value.range,
            temper: temper_json(value.temper),
            damage: value.damage.map(|damage| [damage.min, damage.max]),
        }
    }

    fn into_domain(self, context: &str) -> Result<Creature, DbError> {
        Ok(Creature {
            home: self.home.into(),
            range: self.range,
            temper: temper_from_json(self.temper.as_deref(), context)?,
            damage: self.damage.map(|[min, max]| DamageRange { min, max }),
        })
    }
}

impl ComponentJson for HiddenJson {
    type Domain = Hidden;

    fn from_domain(value: &Hidden) -> Self {
        Self {
            stealth_steps: value.stealth_steps,
        }
    }

    fn into_domain(self, _context: &str) -> Result<Hidden, DbError> {
        Ok(Hidden {
            stealth_steps: self.stealth_steps,
        })
    }
}

impl ComponentJson for PetOrderJson {
    type Domain = PetOrder;

    fn from_domain(value: &PetOrder) -> Self {
        Self {
            order: value.as_str().to_string(),
            target: value.target().map(|target| target.to_string()),
        }
    }

    fn into_domain(self, context: &str) -> Result<PetOrder, DbError> {
        let target = self
            .target
            .as_deref()
            .map(|target| parse_serial(target, context))
            .transpose()?;
        PetOrder::from_parts(&self.order, target).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("pet order {:?} with target {target:?}", self.order),
            )
        })
    }
}

impl ComponentJson for MurdersJson {
    type Domain = Murders;

    fn from_domain(value: &Murders) -> Self {
        Self { count: value.count }
    }

    fn into_domain(self, _context: &str) -> Result<Murders, DbError> {
        Ok(Murders { count: self.count })
    }
}

impl ComponentJson for PoisonedJson {
    type Domain = Poisoned;

    fn from_domain(value: &Poisoned) -> Self {
        Self { level: value.level }
    }

    fn into_domain(self, context: &str) -> Result<Poisoned, DbError> {
        if self.level > POISON_LEVEL_MAX {
            return Err(DbError::invalid(
                context,
                format_args!("poison level {} is above {POISON_LEVEL_MAX}", self.level),
            ));
        }
        Ok(Poisoned { level: self.level })
    }
}

impl ComponentJson for HungerJson {
    type Domain = Hunger;

    fn from_domain(value: &Hunger) -> Self {
        Self { hunger: value.0 }
    }

    fn into_domain(self, context: &str) -> Result<Hunger, DbError> {
        if self.hunger > HUNGER_MAX {
            return Err(DbError::invalid(
                context,
                format_args!("hunger {} is above {HUNGER_MAX}", self.hunger),
            ));
        }
        Ok(Hunger(self.hunger))
    }
}

impl ComponentJson for DeadJson {
    type Domain = Dead;

    fn from_domain(value: &Dead) -> Self {
        Self {
            body: value.body,
            hue: value.hue,
        }
    }

    fn into_domain(self, _context: &str) -> Result<Dead, DbError> {
        Ok(Dead {
            body: self.body,
            hue: self.hue,
        })
    }
}

impl ComponentJson for StatLocksJson {
    type Domain = StatLocks;

    fn from_domain(value: &StatLocks) -> Self {
        let [str, dex, int] = value.0.map(|lock| skill_lock_name(lock).to_string());
        Self { str, dex, int }
    }

    fn into_domain(self, context: &str) -> Result<StatLocks, DbError> {
        let lock = |name: &str| {
            skill_lock_from_name(name).ok_or_else(|| {
                DbError::invalid(context, format_args!("unknown stat lock {name:?}"))
            })
        };
        Ok(StatLocks([
            lock(&self.str)?,
            lock(&self.dex)?,
            lock(&self.int)?,
        ]))
    }
}

impl ComponentJson for MirrorSpiritJson {
    type Domain = MirrorSpirit;

    fn from_domain(value: &MirrorSpirit) -> Self {
        Self {
            resonance: value.resonance,
            phase: mirror_phase_name(value.phase).to_string(),
            material_facet: facet_name(value.material_facet).to_string(),
            mirror_facet: facet_name(value.mirror_facet).to_string(),
            phase_hue: value.phase_hue,
            anchor_strength: value.anchor_strength,
        }
    }

    fn into_domain(self, context: &str) -> Result<MirrorSpirit, DbError> {
        if self.resonance > MirrorSpirit::MAX_SCALE {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "mirror resonance {} exceeds {}",
                    self.resonance,
                    MirrorSpirit::MAX_SCALE
                ),
            ));
        }
        if self.anchor_strength > MirrorSpirit::MAX_SCALE {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "mirror anchor_strength {} exceeds {}",
                    self.anchor_strength,
                    MirrorSpirit::MAX_SCALE
                ),
            ));
        }
        let phase = mirror_phase_from_name(&self.phase).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown mirror phase {:?}", self.phase),
            )
        })?;
        if phase != MirrorPhase::from_resonance(self.resonance) {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "mirror phase {:?} does not match resonance {}",
                    self.phase, self.resonance
                ),
            ));
        }
        let material_facet = facet_from_name(&self.material_facet).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown material_facet {:?}", self.material_facet),
            )
        })?;
        let mirror_facet = facet_from_name(&self.mirror_facet).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown mirror_facet {:?}", self.mirror_facet),
            )
        })?;
        Ok(MirrorSpirit {
            resonance: self.resonance,
            phase,
            material_facet,
            mirror_facet,
            phase_hue: self.phase_hue,
            anchor_strength: self.anchor_strength,
        })
    }
}

impl ComponentJson for CollectiveJson {
    type Domain = Collective;

    fn from_domain(value: &Collective) -> Self {
        Self {
            kind: value.kind.clone(),
            cohesion: value.cohesion,
            wealth: value.wealth,
            reputation: value.reputation,
            threat: value.threat,
            morale: value.morale,
            member_count: value.member_count,
        }
    }

    fn into_domain(self, _context: &str) -> Result<Collective, DbError> {
        Ok(Collective {
            kind: self.kind,
            cohesion: self.cohesion,
            wealth: self.wealth,
            reputation: self.reputation,
            threat: self.threat,
            morale: self.morale,
            member_count: self.member_count,
        })
    }
}

impl ComponentJson for CrisisJson {
    type Domain = Crisis;

    fn from_domain(value: &Crisis) -> Self {
        Self {
            stage: crisis_stage_name(value.stage).to_string(),
            intensity: value.intensity,
            center: value.center.into(),
            radius: value.radius,
        }
    }

    fn into_domain(self, context: &str) -> Result<Crisis, DbError> {
        let stage = crisis_stage_from_name(&self.stage).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown crisis stage {:?}", self.stage),
            )
        })?;
        Ok(Crisis {
            stage,
            intensity: self.intensity,
            center: self.center.into(),
            radius: self.radius,
        })
    }
}

impl ComponentJson for MindJson {
    type Domain = Mind;

    fn from_domain(value: &Mind) -> Self {
        Self {
            tier: mind_tier_name(value.tier).to_string(),
            plan_due_tick: value.plan_due_tick,
            last_wake_tick: value.last_wake_tick,
            budget_remaining: value.budget_remaining,
            renown: value.renown,
        }
    }

    fn into_domain(self, context: &str) -> Result<Mind, DbError> {
        let tier = mind_tier_from_name(&self.tier).ok_or_else(|| {
            DbError::invalid(context, format_args!("unknown mind tier {:?}", self.tier))
        })?;
        Ok(Mind {
            tier,
            plan_due_tick: self.plan_due_tick,
            last_wake_tick: self.last_wake_tick,
            budget_remaining: self.budget_remaining,
            renown: self.renown,
        })
    }
}

impl ComponentJson for ChronicleEntryJson {
    type Domain = ChronicleEntry;

    fn from_domain(value: &ChronicleEntry) -> Self {
        Self {
            title: value.title.clone(),
            body: value.body.clone(),
            recorded_tick: value.recorded_tick,
            source_op_id: value.source_op_id,
        }
    }

    fn into_domain(self, _context: &str) -> Result<ChronicleEntry, DbError> {
        Ok(ChronicleEntry {
            title: self.title,
            body: self.body,
            recorded_tick: self.recorded_tick,
            source_op_id: self.source_op_id,
        })
    }
}

impl ComponentJson for SkillsJson {
    type Domain = Skills;

    fn from_domain(value: &Skills) -> Self {
        let skills = value
            .0
            .iter()
            .zip(0u8..)
            .filter(|(entry, _)| **entry != SkillValue::default())
            .map(|(entry, skill)| SkillEntryJson {
                skill,
                base: entry.base,
                lock: skill_lock_name(entry.lock).to_string(),
            })
            .collect();
        Self { skills }
    }

    fn into_domain(self, context: &str) -> Result<Skills, DbError> {
        let mut skills = Skills::default();
        let mut seen = [false; SKILL_COUNT];
        for entry in self.skills {
            let index = usize::from(entry.skill);
            let Some(seen) = seen.get_mut(index) else {
                return Err(DbError::invalid(
                    context,
                    format_args!("unknown skill {}", entry.skill),
                ));
            };
            if std::mem::replace(seen, true) {
                return Err(DbError::invalid(
                    context,
                    format_args!("skill {} listed twice", entry.skill),
                ));
            }
            let lock = skill_lock_from_name(&entry.lock).ok_or_else(|| {
                DbError::invalid(context, format_args!("unknown skill lock {:?}", entry.lock))
            })?;
            skills.0[index] = SkillValue {
                base: entry.base,
                lock,
            };
        }
        Ok(skills)
    }
}

impl ComponentJson for LiftOriginJson {
    type Domain = LiftOrigin;

    fn from_domain(value: &LiftOrigin) -> Self {
        match value {
            LiftOrigin::Ground { pos } => Self::Ground { pos: (*pos).into() },
            LiftOrigin::Container { container } => Self::Container {
                container: container.to_string(),
            },
            LiftOrigin::Equipped { mobile, layer } => Self::Equipped {
                mobile: mobile.to_string(),
                layer: layer_name(*layer).to_string(),
            },
        }
    }

    fn into_domain(self, context: &str) -> Result<LiftOrigin, DbError> {
        match self {
            Self::Ground { pos } => Ok(LiftOrigin::Ground { pos: pos.into() }),
            Self::Container { container } => Ok(LiftOrigin::Container {
                container: parse_serial(&container, context)?,
            }),
            Self::Equipped { mobile, layer } => {
                let layer = layer_from_name(&layer).ok_or_else(|| {
                    DbError::invalid(context, format_args!("unknown layer {layer:?}"))
                })?;
                Ok(LiftOrigin::Equipped {
                    mobile: parse_serial(&mobile, context)?,
                    layer,
                })
            }
        }
    }
}

/// Parses the hexadecimal text form of a [`Serial`] (`"0x40000001"`).
pub(crate) fn parse_serial(text: &str, context: &str) -> Result<Serial, DbError> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u32::from_str_radix(digits, 16)
        .map(Serial::new)
        .map_err(|_| {
            DbError::invalid(
                context,
                format_args!("invalid serial {text:?}: expected 0x-prefixed hexadecimal"),
            )
        })
}

/// Serializes the JSON mirror of `value`.
fn encode<J: ComponentJson>(value: &J::Domain) -> Result<String, DbError> {
    serde_json::to_string(&J::from_domain(value)).map_err(DbError::from)
}

/// Parses `json` as the mirror `J` and rebuilds the component it stores.
fn decode<J: ComponentJson>(json: &str, context: &str) -> Result<J::Domain, DbError> {
    // serde also accepts a struct encoded as a positional sequence, which this crate never
    // writes: a document that is not an object did not come from `uo-db`.
    if !json.trim_start().starts_with('{') {
        return Err(DbError::invalid(
            context,
            "malformed JSON (expected an object)",
        ));
    }
    let parsed: J = serde_json::from_str(json)
        .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
    parsed.into_domain(context)
}

/// Encodes one component as the `data_json` text stored beside its
/// [`SnapshotComponent::type_name`].
pub(crate) fn encode_component(component: &SnapshotComponent) -> Result<String, DbError> {
    match component {
        SnapshotComponent::Name(value) => encode::<NameJson>(value),
        SnapshotComponent::Position(value) => encode::<PointJson>(value),
        SnapshotComponent::Facing(value) => encode::<FacingJson>(value),
        SnapshotComponent::Body(value) => encode::<BodyJson>(value),
        SnapshotComponent::Hue(value) => encode::<HueJson>(value),
        SnapshotComponent::EquipSlot(value) => encode::<EquipSlotJson>(value),
        SnapshotComponent::Weight(value) => encode::<WeightJson>(value),
        SnapshotComponent::Stats(value) => encode::<StatsJson>(value),
        SnapshotComponent::Vitals(value) => encode::<VitalsJson>(value),
        SnapshotComponent::WarMode(value) => encode::<WarModeJson>(value),
        SnapshotComponent::LiftOrigin(value) => encode::<LiftOriginJson>(value),
        SnapshotComponent::PlayerCharacter(value) => encode::<PlayerCharacterJson>(value),
        SnapshotComponent::Skills(value) => encode::<SkillsJson>(value.as_ref()),
        SnapshotComponent::Creature(value) => encode::<CreatureJson>(value),
        SnapshotComponent::Amount(value) => encode::<AmountJson>(value),
        SnapshotComponent::Collective(value) => encode::<CollectiveJson>(value),
        SnapshotComponent::Crisis(value) => encode::<CrisisJson>(value),
        SnapshotComponent::Mind(value) => encode::<MindJson>(value),
        SnapshotComponent::ChronicleEntry(value) => encode::<ChronicleEntryJson>(value),
        SnapshotComponent::ClaimRecord(value) => encode::<ClaimRecordJson>(value),
        SnapshotComponent::AuthoritySeal(value) => encode::<AuthoritySealJson>(value),
        SnapshotComponent::MaterialProps(value) => encode::<MaterialPropsJson>(value),
        SnapshotComponent::MaterialState(value) => encode::<MaterialStateJson>(value),
        SnapshotComponent::TerrainMark(value) => encode::<TerrainMarkJson>(value),
        SnapshotComponent::MirrorSpirit(value) => encode::<MirrorSpiritJson>(value),
        SnapshotComponent::Dead(value) => encode::<DeadJson>(value),
        SnapshotComponent::Murders(value) => encode::<MurdersJson>(value),
        SnapshotComponent::Hunger(value) => encode::<HungerJson>(value),
        SnapshotComponent::StatLocks(value) => encode::<StatLocksJson>(value),
        SnapshotComponent::Hidden(value) => encode::<HiddenJson>(value),
        SnapshotComponent::PetOrder(value) => encode::<PetOrderJson>(value),
        SnapshotComponent::Poisoned(value) => encode::<PoisonedJson>(value),
    }
}

/// Decodes the `data_json` of one component row. `context` names the row in error messages.
///
/// The type keys are the strings [`SnapshotComponent::type_name`] returns; any other key is an
/// error rather than a silently skipped component.
pub(crate) fn decode_component(
    type_name: &str,
    json: &str,
    context: &str,
) -> Result<SnapshotComponent, DbError> {
    match type_name {
        "Name" => decode::<NameJson>(json, context).map(SnapshotComponent::Name),
        "Position" => decode::<PointJson>(json, context).map(SnapshotComponent::Position),
        "Facing" => decode::<FacingJson>(json, context).map(SnapshotComponent::Facing),
        "Body" => decode::<BodyJson>(json, context).map(SnapshotComponent::Body),
        "Hue" => decode::<HueJson>(json, context).map(SnapshotComponent::Hue),
        "EquipSlot" => decode::<EquipSlotJson>(json, context).map(SnapshotComponent::EquipSlot),
        "Weight" => decode::<WeightJson>(json, context).map(SnapshotComponent::Weight),
        "Stats" => decode::<StatsJson>(json, context).map(SnapshotComponent::Stats),
        "Vitals" => decode::<VitalsJson>(json, context).map(SnapshotComponent::Vitals),
        "WarMode" => decode::<WarModeJson>(json, context).map(SnapshotComponent::WarMode),
        "LiftOrigin" => decode::<LiftOriginJson>(json, context).map(SnapshotComponent::LiftOrigin),
        "PlayerCharacter" => {
            decode::<PlayerCharacterJson>(json, context).map(SnapshotComponent::PlayerCharacter)
        }
        "Skills" => decode::<SkillsJson>(json, context)
            .map(|skills| SnapshotComponent::Skills(Box::new(skills))),
        "Creature" => decode::<CreatureJson>(json, context).map(SnapshotComponent::Creature),
        "Amount" => decode::<AmountJson>(json, context).map(SnapshotComponent::Amount),
        "Collective" => decode::<CollectiveJson>(json, context).map(SnapshotComponent::Collective),
        "Crisis" => decode::<CrisisJson>(json, context).map(SnapshotComponent::Crisis),
        "Mind" => decode::<MindJson>(json, context).map(SnapshotComponent::Mind),
        "ChronicleEntry" => {
            decode::<ChronicleEntryJson>(json, context).map(SnapshotComponent::ChronicleEntry)
        }
        "ClaimRecord" => {
            decode::<ClaimRecordJson>(json, context).map(SnapshotComponent::ClaimRecord)
        }
        "AuthoritySeal" => {
            decode::<AuthoritySealJson>(json, context).map(SnapshotComponent::AuthoritySeal)
        }
        "MaterialProps" => {
            decode::<MaterialPropsJson>(json, context).map(SnapshotComponent::MaterialProps)
        }
        "MaterialState" => {
            decode::<MaterialStateJson>(json, context).map(SnapshotComponent::MaterialState)
        }
        "TerrainMark" => {
            decode::<TerrainMarkJson>(json, context).map(SnapshotComponent::TerrainMark)
        }
        "MirrorSpirit" => {
            decode::<MirrorSpiritJson>(json, context).map(SnapshotComponent::MirrorSpirit)
        }
        "Dead" => decode::<DeadJson>(json, context).map(SnapshotComponent::Dead),
        "Murders" => decode::<MurdersJson>(json, context).map(SnapshotComponent::Murders),
        "Hunger" => decode::<HungerJson>(json, context).map(SnapshotComponent::Hunger),
        "StatLocks" => decode::<StatLocksJson>(json, context).map(SnapshotComponent::StatLocks),
        "Hidden" => decode::<HiddenJson>(json, context).map(SnapshotComponent::Hidden),
        "PetOrder" => decode::<PetOrderJson>(json, context).map(SnapshotComponent::PetOrder),
        "Poisoned" => decode::<PoisonedJson>(json, context).map(SnapshotComponent::Poisoned),
        other => Err(DbError::invalid(
            context,
            format_args!("unknown component type {other:?}"),
        )),
    }
}

/// Encodes a [`RelationData`] payload as an optional JSON value for `RelationJson`.
pub(crate) fn encode_relation_data(
    kind: RelationKind,
    data: Option<RelationData>,
) -> Result<Option<serde_json::Value>, DbError> {
    match (kind, data) {
        (RelationKind::Opinion, Some(RelationData::Opinion(score))) => {
            if !(OPINION_MIN..=OPINION_MAX).contains(&score) {
                return Err(DbError::invalid(
                    "Opinion",
                    format_args!("score {score} outside {OPINION_MIN}..={OPINION_MAX}"),
                ));
            }
            Ok(Some(serde_json::to_value(OpinionPayloadJson { score })?))
        }
        (RelationKind::Owes, Some(RelationData::Owes(amount))) => {
            Ok(Some(serde_json::to_value(OwesPayloadJson { amount })?))
        }
        (RelationKind::CollectiveMember, Some(RelationData::CollectiveMember(role))) => {
            Ok(Some(serde_json::to_value(CollectiveMemberPayloadJson {
                role: collective_role_name(role).to_string(),
            })?))
        }
        (k, None) if !k.has_data() => Ok(None),
        (k, None) => Err(DbError::invalid(
            k.as_str(),
            "missing required relation payload",
        )),
        (k, Some(_)) => Err(DbError::invalid(
            k.as_str(),
            "relation payload kind mismatch",
        )),
    }
}

/// Encodes a [`RelationData`] payload as optional JSON text for the `relations.payload_json` column.
pub(crate) fn encode_relation_payload_text(
    kind: RelationKind,
    data: Option<RelationData>,
) -> Result<Option<String>, DbError> {
    encode_relation_data(kind, data)?
        .map(|val| serde_json::to_string(&val).map_err(DbError::from))
        .transpose()
}

/// Decodes a [`RelationData`] payload from a `serde_json::Value`, validating relation kind and
/// value bounds. When `require_data` is `false` (e.g. `RemoveRelation`), `None` is accepted for
/// data-bearing relations.
pub(crate) fn decode_relation_data(
    kind: RelationKind,
    payload: Option<serde_json::Value>,
    require_data: bool,
    context: &str,
) -> Result<Option<RelationData>, DbError> {
    match (kind, payload) {
        (k, Some(_)) if !k.has_data() => Err(DbError::invalid(
            context,
            "this build cannot read a relation payload",
        )),
        (k, None) if !k.has_data() => Ok(None),
        (k, None) => {
            if require_data {
                Err(DbError::invalid(
                    context,
                    format_args!("missing required relation payload for {}", k.as_str()),
                ))
            } else {
                Ok(None)
            }
        }
        (RelationKind::Opinion, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: OpinionPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            if !(OPINION_MIN..=OPINION_MAX).contains(&parsed.score) {
                return Err(DbError::invalid(
                    context,
                    format_args!(
                        "opinion score {} outside {OPINION_MIN}..={OPINION_MAX}",
                        parsed.score
                    ),
                ));
            }
            Ok(Some(RelationData::Opinion(parsed.score)))
        }
        (RelationKind::Owes, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: OwesPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            Ok(Some(RelationData::Owes(parsed.amount)))
        }
        (RelationKind::CollectiveMember, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: CollectiveMemberPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            let role = collective_role_from_name(&parsed.role).ok_or_else(|| {
                DbError::invalid(
                    context,
                    format_args!("unknown collective role {:?}", parsed.role),
                )
            })?;
            Ok(Some(RelationData::CollectiveMember(role)))
        }
        _ => unreachable!("handled above"),
    }
}

/// Decodes a [`RelationData`] payload from the `relations.payload_json` column.
pub(crate) fn decode_relation_payload_text(
    kind: RelationKind,
    payload: Option<&str>,
    context: &str,
) -> Result<Option<RelationData>, DbError> {
    let val = match payload {
        None => None,
        Some(text) => {
            if !kind.has_data() {
                return Err(DbError::invalid(
                    context,
                    "this build cannot read a relation payload",
                ));
            }
            if !text.trim_start().starts_with('{') {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: serde_json::Value = serde_json::from_str(text)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            Some(parsed)
        }
    };
    decode_relation_data(kind, val, true, context)
}

pub(crate) fn collective_role_storage_name(role: CollectiveRole) -> &'static str {
    collective_role_name(role)
}

pub(crate) fn collective_role_from_storage(name: &str) -> Option<CollectiveRole> {
    collective_role_from_name(name)
}

pub(crate) fn crisis_stage_storage_name(stage: CrisisStage) -> &'static str {
    crisis_stage_name(stage)
}

pub(crate) fn crisis_stage_from_storage(name: &str) -> Option<CrisisStage> {
    crisis_stage_from_name(name)
}

pub(crate) fn mind_tier_storage_name(tier: MindTier) -> &'static str {
    mind_tier_name(tier)
}

pub(crate) fn mind_tier_from_storage(name: &str) -> Option<MindTier> {
    mind_tier_from_name(name)
}

/// Encodes a prefab's components as one JSON array, in the order they are given.
pub(crate) fn encode_components(
    components: &[SnapshotComponent],
    context: &str,
) -> Result<String, DbError> {
    reject_duplicate_types(components, context)?;
    let mut entries = Vec::with_capacity(components.len());
    for component in components {
        entries.push(ComponentEntryJson {
            type_name: component.type_name().to_string(),
            data: serde_json::from_str(&encode_component(component)?)?,
        });
    }
    serde_json::to_string(&entries).map_err(DbError::from)
}

/// Decodes a prefab's JSON array of components and returns them sorted by
/// [`SnapshotComponent::type_name`].
pub(crate) fn decode_components(
    json: &str,
    context: &str,
) -> Result<Vec<SnapshotComponent>, DbError> {
    let entries: Vec<ComponentEntryJson> = serde_json::from_str(json).map_err(|err| {
        DbError::invalid(context, format_args!("malformed component list ({err})"))
    })?;
    let mut components = Vec::with_capacity(entries.len());
    for entry in entries {
        let data = serde_json::to_string(&entry.data)?;
        components.push(decode_component(&entry.type_name, &data, context)?);
    }
    components.sort_by(|a, b| a.type_name().cmp(b.type_name()));
    reject_duplicate_types(&components, context)?;
    Ok(components)
}

/// Rejects a component list that carries the same component type twice, mirroring the
/// `(serial, component_type)` primary key that protects entity components.
fn reject_duplicate_types(components: &[SnapshotComponent], context: &str) -> Result<(), DbError> {
    let mut names: Vec<&str> = components
        .iter()
        .map(SnapshotComponent::type_name)
        .collect();
    names.sort_unstable();
    let duplicate = names
        .iter()
        .zip(names.iter().skip(1))
        .find_map(|(first, second)| (first == second).then_some(*first));
    match duplicate {
        Some(name) => Err(DbError::invalid(
            context,
            format_args!("duplicate component type {name}"),
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use SnapshotComponent::{
        Body as BodyComponent, EquipSlot as EquipSlotComponent, Facing as FacingComponent,
        Hue as HueComponent, LiftOrigin as LiftOriginComponent,
        MirrorSpirit as MirrorSpiritComponent, Name as NameComponent,
        Position as PositionComponent, Stats as StatsComponent, Vitals as VitalsComponent,
        WarMode as WarModeComponent, Weight as WeightComponent,
    };

    /// One sample per way a component can be stored, paired with the exact JSON text it must
    /// keep producing: the stored format must never drift for an existing database.
    ///
    /// Add a sample for every new variant or enum name.
    fn samples() -> Vec<(SnapshotComponent, &'static str)> {
        vec![
            (
                NameComponent(Name("Aldric".to_string())),
                r#"{"name":"Aldric"}"#,
            ),
            (
                PositionComponent(Position(Point3D::new(1495, 1629, -128))),
                r#"{"x":1495,"y":1629,"z":-128}"#,
            ),
            (
                FacingComponent(Facing {
                    direction: Direction::Left,
                    running: true,
                }),
                r#"{"direction":"Left","running":true}"#,
            ),
            (BodyComponent(Body(400)), r#"{"body":400}"#),
            (HueComponent(Hue(1002)), r#"{"hue":1002}"#),
            (
                EquipSlotComponent(EquipSlot(Layer::Bank)),
                r#"{"layer":"Bank"}"#,
            ),
            (WeightComponent(Weight(7)), r#"{"weight":7}"#),
            (
                SnapshotComponent::Murders(Murders { count: 5 }),
                r#"{"count":5}"#,
            ),
            (
                StatsComponent(Stats {
                    str_val: 60,
                    dex_val: 50,
                    int_val: 40,
                }),
                r#"{"str":60,"dex":50,"int":40}"#,
            ),
            (
                VitalsComponent(Vitals {
                    hits: 1,
                    hits_max: 2,
                    stam: 3,
                    stam_max: 4,
                    mana: 5,
                    mana_max: 6,
                }),
                r#"{"hits":1,"hits_max":2,"stam":3,"stam_max":4,"mana":5,"mana_max":6}"#,
            ),
            (
                WarModeComponent(WarMode {
                    active: true,
                    notoriety: Notoriety::Criminal,
                }),
                r#"{"active":true,"notoriety":"Criminal"}"#,
            ),
            (
                LiftOriginComponent(LiftOrigin::Ground {
                    pos: Point3D::new(1, 2, 3),
                }),
                r#"{"Ground":{"pos":{"x":1,"y":2,"z":3}}}"#,
            ),
            (
                LiftOriginComponent(LiftOrigin::Container {
                    container: Serial::new(0x4000_0001),
                }),
                r#"{"Container":{"container":"0x40000001"}}"#,
            ),
            (
                LiftOriginComponent(LiftOrigin::Equipped {
                    mobile: Serial::new(0x0000_0002),
                    layer: Layer::OneHanded,
                }),
                r#"{"Equipped":{"mobile":"0x00000002","layer":"OneHanded"}}"#,
            ),
            (
                MirrorSpiritComponent(MirrorSpirit {
                    resonance: 420,
                    phase: MirrorPhase::Resonant,
                    material_facet: Facet::Felucca,
                    mirror_facet: Facet::Malas,
                    phase_hue: 1170,
                    anchor_strength: 800,
                }),
                r#"{"resonance":420,"phase":"Resonant","material_facet":"Felucca","mirror_facet":"Malas","phase_hue":1170,"anchor_strength":800}"#,
            ),
            (
                SnapshotComponent::MaterialProps(MaterialProps {
                    flammability: 900,
                    conductivity: 10,
                    brittleness: 400,
                    buoyancy: 750,
                    porosity: 850,
                    thermal_resistance: 50,
                    max_integrity: 30,
                }),
                r#"{"flammability":900,"conductivity":10,"brittleness":400,"buoyancy":750,"porosity":850,"thermal_resistance":50,"max_integrity":30}"#,
            ),
            (
                SnapshotComponent::MaterialState(MaterialState {
                    temperature: 120,
                    wetness: 400,
                    integrity: 25,
                    ignited: true,
                    contamination: 150,
                }),
                r#"{"temperature":120,"wetness":400,"integrity":25,"ignited":true,"contamination":150}"#,
            ),
            (
                SnapshotComponent::TerrainMark(TerrainMark {
                    mark_kind: MarkKind::Scorch,
                    intensity: 600,
                    created_tick: 12,
                    decay_ticks: 0,
                }),
                r#"{"mark_kind":"Scorch","intensity":600,"created_tick":12,"decay_ticks":0}"#,
            ),
            (
                SnapshotComponent::Collective(Collective {
                    kind: "guild".to_string(),
                    cohesion: 250,
                    wealth: 1500,
                    reputation: -50,
                    threat: 100,
                    morale: 175,
                    member_count: 8,
                }),
                r#"{"kind":"guild","cohesion":250,"wealth":1500,"reputation":-50,"threat":100,"morale":175,"member_count":8}"#,
            ),
            (
                SnapshotComponent::Crisis(Crisis {
                    stage: CrisisStage::Escalation,
                    intensity: 650,
                    center: Point3D::new(1500, 1620, 0),
                    radius: 24,
                }),
                r#"{"stage":"escalation","intensity":650,"center":{"x":1500,"y":1620,"z":0},"radius":24}"#,
            ),
            (
                SnapshotComponent::Mind(Mind {
                    tier: MindTier::Prominent,
                    plan_due_tick: 120,
                    last_wake_tick: 100,
                    budget_remaining: 20,
                    renown: 50,
                }),
                r#"{"tier":"prominent","plan_due_tick":120,"last_wake_tick":100,"budget_remaining":20,"renown":50}"#,
            ),
            (
                SnapshotComponent::ChronicleEntry(ChronicleEntry {
                    title: "Chronicle of Britain".to_string(),
                    body: "The militia rallied.".to_string(),
                    recorded_tick: 42,
                    source_op_id: 15,
                }),
                r#"{"title":"Chronicle of Britain","body":"The militia rallied.","recorded_tick":42,"source_op_id":15}"#,
            ),
            (
                SnapshotComponent::ClaimRecord(ClaimRecord {
                    subject: Serial::new(0x0000_0003),
                    beneficiary: Serial::new(0x0000_0001),
                    obligation_amount: 500,
                    claim_label: "Debt IOU".to_string(),
                    revoked: false,
                }),
                r#"{"subject":"0x00000003","beneficiary":"0x00000001","obligation_amount":500,"claim_label":"Debt IOU","revoked":false}"#,
            ),
            (
                SnapshotComponent::AuthoritySeal(AuthoritySeal {
                    issuer: Serial::new(0x0000_0001),
                    intact: true,
                    forged_quality: None,
                }),
                r#"{"issuer":"0x00000001","intact":true}"#,
            ),
            (
                SnapshotComponent::AuthoritySeal(AuthoritySeal {
                    issuer: Serial::new(0x0000_0001),
                    intact: false,
                    forged_quality: Some(650),
                }),
                r#"{"issuer":"0x00000001","intact":false,"forged_quality":650}"#,
            ),
            (SnapshotComponent::Hunger(Hunger(14)), r#"{"hunger":14}"#),
            (
                SnapshotComponent::Hidden(Hidden { stealth_steps: 4 }),
                r#"{"stealth_steps":4}"#,
            ),
            (
                SnapshotComponent::PetOrder(PetOrder::Follow(Serial::new(0x0000_0001))),
                r#"{"order":"follow","target":"0x00000001"}"#,
            ),
            (
                SnapshotComponent::PetOrder(PetOrder::Stay),
                r#"{"order":"stay"}"#,
            ),
            (
                SnapshotComponent::Poisoned(Poisoned { level: 3 }),
                r#"{"level":3}"#,
            ),
        ]
    }

    #[test]
    fn every_component_variant_keeps_its_pinned_json_shape() {
        let mut variants = std::collections::BTreeSet::new();
        for (component, json) in samples() {
            variants.insert(component.type_name());
            let context = format!("component {} of entity 0x00000001", component.type_name());

            assert_eq!(
                encode_component(&component).expect("encoding cannot fail"),
                json
            );
            assert_eq!(
                decode_component(component.type_name(), json, &context).expect("every key decodes"),
                component
            );
        }
        assert_eq!(
            variants,
            [
                "AuthoritySeal",
                "Body",
                "ChronicleEntry",
                "Collective",
                "Crisis",
                "ClaimRecord",
                "EquipSlot",
                "Facing",
                "Hue",
                "Hunger",
                "Hidden",
                "LiftOrigin",
                "MaterialProps",
                "MaterialState",
                "Mind",
                "MirrorSpirit",
                "Murders",
                "Name",
                "PetOrder",
                "Poisoned",
                "Position",
                "Stats",
                "TerrainMark",
                "Vitals",
                "WarMode",
                "Weight",
            ]
            .into_iter()
            .collect(),
            "a component variant was added without a pinned sample"
        );
    }

    #[test]
    fn a_prefab_component_list_keeps_its_pinned_json_shape() {
        let components = vec![
            BodyComponent(Body(0x0F61)),
            WeightComponent(Weight(7)),
            HueComponent(Hue(0)),
            NameComponent(Name("Sword".to_string())),
        ];
        assert_eq!(
            encode_components(&components, "prefab \"Sword\"").expect("encoding cannot fail"),
            r#"[{"type":"Body","data":{"body":3937}},{"type":"Weight","data":{"weight":7}},{"type":"Hue","data":{"hue":0}},{"type":"Name","data":{"name":"Sword"}}]"#
        );
        // Whatever order the list is stored in, it loads back sorted by type name.
        assert_eq!(
            decode_components(
                r#"[{"type":"Weight","data":{"weight":7}},{"type":"Body","data":{"body":3937}}]"#,
                "prefab \"Sword\""
            )
            .expect("valid list"),
            vec![BodyComponent(Body(0x0F61)), WeightComponent(Weight(7)),]
        );
        assert_eq!(
            decode_components("[]", "prefab \"Empty\"").expect("an empty list is valid"),
            Vec::new()
        );
    }

    #[test]
    fn every_enum_variant_has_a_distinct_storage_name() {
        let directions = [
            Direction::North,
            Direction::Right,
            Direction::East,
            Direction::Down,
            Direction::South,
            Direction::Left,
            Direction::West,
            Direction::Up,
        ];
        let layers = [
            Layer::OneHanded,
            Layer::TwoHanded,
            Layer::Shoes,
            Layer::Pants,
            Layer::Shirt,
            Layer::Helm,
            Layer::Gloves,
            Layer::Ring,
            Layer::Talisman,
            Layer::Neck,
            Layer::Hair,
            Layer::Waist,
            Layer::InnerTorso,
            Layer::Bracelet,
            Layer::FacialHair,
            Layer::MiddleTorso,
            Layer::Earrings,
            Layer::Arms,
            Layer::Cloak,
            Layer::Backpack,
            Layer::OuterTorso,
            Layer::OuterLegs,
            Layer::Mount,
            Layer::Bank,
        ];
        let notorieties = [
            Notoriety::Innocent,
            Notoriety::Ally,
            Notoriety::CanBeAttacked,
            Notoriety::Criminal,
            Notoriety::Enemy,
            Notoriety::Murderer,
            Notoriety::Invulnerable,
        ];

        let names: Vec<&str> = directions
            .iter()
            .map(|value| direction_name(*value))
            .collect();
        let distinct: std::collections::BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(distinct.len(), directions.len(), "direction names collide");
        for value in directions {
            assert_eq!(direction_from_name(direction_name(value)), Some(value));
        }

        let names: Vec<&str> = layers.iter().map(|value| layer_name(*value)).collect();
        let distinct: std::collections::BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(distinct.len(), layers.len(), "layer names collide");
        for value in layers {
            assert_eq!(layer_from_name(layer_name(value)), Some(value));
        }

        let names: Vec<&str> = notorieties
            .iter()
            .map(|value| notoriety_name(*value))
            .collect();
        let distinct: std::collections::BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(distinct.len(), notorieties.len(), "notoriety names collide");
        for value in notorieties {
            assert_eq!(notoriety_from_name(notoriety_name(value)), Some(value));
        }
    }

    #[test]
    fn names_and_component_types_this_build_does_not_know_are_errors() {
        assert_eq!(direction_from_name("north"), None);
        assert_eq!(direction_from_name(""), None);
        assert_eq!(layer_from_name("1"), None);
        assert_eq!(notoriety_from_name("Blue"), None);

        let err = decode_component("Shield", "{}", "component Shield of entity 0x00000001")
            .expect_err("an unknown component type is an error");
        assert_eq!(
            err.to_string(),
            "invalid world snapshot: component Shield of entity 0x00000001: unknown component \
             type \"Shield\""
        );

        let err = decode_component("Name", r#"{"name":"x","extra":1}"#, "ctx")
            .expect_err("an unknown field is an error");
        let message = err.to_string();
        assert!(
            message
                .starts_with("invalid world snapshot: ctx: malformed JSON (unknown field `extra`"),
            "{message}"
        );

        let err = decode_component("Position", "[1, 2, 3]", "ctx")
            .expect_err("a positional sequence is not a stored component");
        assert_eq!(
            err.to_string(),
            "invalid world snapshot: ctx: malformed JSON (expected an object)"
        );

        let err = parse_serial("0x1_0000_0000", "ctx").expect_err("serials must fit a u32");
        assert!(
            err.to_string()
                .starts_with("invalid world snapshot: ctx: invalid serial"),
            "{err}"
        );
        assert_eq!(
            parse_serial("0x40000001", "ctx").expect("canonical form"),
            Serial::new(0x4000_0001)
        );
        assert_eq!(parse_serial("1", "ctx").expect("no prefix"), Serial::new(1));

        let err = decode_component(
            "MirrorSpirit",
            r#"{"resonance":1001,"phase":"Ruptured","material_facet":"Felucca","mirror_facet":"Malas","phase_hue":38,"anchor_strength":800}"#,
            "ctx",
        )
        .expect_err("resonance above 1000 is rejected");
        assert!(err.to_string().contains("exceeds 1000"), "{err}");

        let err = decode_component(
            "MirrorSpirit",
            r#"{"resonance":420,"phase":"Latent","material_facet":"Felucca","mirror_facet":"Malas","phase_hue":1152,"anchor_strength":800}"#,
            "ctx",
        )
        .expect_err("mismatched phase and resonance is rejected");
        assert!(
            err.to_string().contains("does not match resonance"),
            "{err}"
        );
    }
}
