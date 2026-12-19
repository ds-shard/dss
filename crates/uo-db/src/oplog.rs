//! The op-log (RFC-0008): tick-stamped commands and facts, and the checkpoints facts are
//! replayed from.
//!
//! Each tick is appended to the `ops` table in one transaction ([`WorldDb::append_tick`]): every
//! [`GameCommand`] the shard applied, with its outcome, followed by the [`Fact`]s it caused, and
//! then the facts no command caused. A checkpoint is the saved world (the relational tables) plus
//! the id of the newest op it already reflects, so recovery is "load the newest checkpoint, then
//! apply every fact after it" ([`WorldDb::load_recovery`]). Recovery never re-runs commands:
//! facts are the source of truth for state, commands for causality. Re-running the commands on
//! the same build, to check that they cause the same facts again (invariant 2), starts from
//! [`WorldDb::load_replay`]: the newest checkpoint with every command and fact after it.
//! Every checkpoint also keeps a copy of its world (`crate::history`), so the world at an
//! older tick can be rebuilt from the copy before it ([`WorldDb::load_at_tick`]).
//!
//! # Storage format
//!
//! * `ops.kind` says what a row holds: a [`Fact`] variant ([`OpKind`], codes 1 to 99) or a
//!   [`GameCommand`] variant ([`CommandKind`], codes from 100). `ops.payload` is the row's JSON
//!   document as UTF-8 bytes. Component values reuse the snapshot's component encoding
//!   (`crate::mapping`), so the world has one encoder.
//! * A fact's `ops.cause` is the id of the command row that caused it, or `NULL`. A command's
//!   `ops.cause` is always `NULL`.
//! * Each op belongs to the branch that was active when it was written (see `branch.rs`).
//! * `ops` is append-only: triggers reject every `UPDATE`, and every `DELETE` past the
//!   branch's history horizon (see `retention.rs`).

use std::fmt;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uo_ecsr::{
    CausalRecord, CharacterLook, CommandRejection, ComponentKind, CreatureStats, DamageRange,
    DocumentPlacement, DropTarget, Fact, GameCommand, ItemMade, MATERIAL_SCALE_MAX, MindAction,
    NewStack, PetOrder, RelationKind, RelationTarget, SnapshotRelation, SocialRelation, Stats,
    StimulusKind, TradeSide, UnitsTaken, WorldSnapshot, WornLook,
};
use uo_types::{Direction, Facet, Layer, SKILL_COUNT, SkillLock, Stat};

use crate::WorldDb;
use crate::branch::active_branch;
use crate::error::DbError;
use crate::history::write_checkpoint_world;
use crate::mapping::{
    ComponentEntryJson, MaterialPropsJson, PointJson, collective_role_from_storage,
    collective_role_storage_name, crisis_stage_from_storage, crisis_stage_storage_name,
    decode_components, decode_relation_data, encode_components, encode_relation_data,
    mark_kind_from_name, mark_kind_name, mind_tier_from_storage, mind_tier_storage_name,
    temper_from_json, temper_json,
};
use crate::mapping::{decode_component, encode_component, parse_serial};
use crate::world::{check_format_version, read_world, write_world};

/// `ops.kind` codes below this hold facts; codes from it hold commands.
const FIRST_COMMAND_KIND: i64 = 100;

/// A command the shard applied, with its outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    /// What was asked.
    pub command: GameCommand,
    /// `Ok` if the world applied it, or why it refused.
    pub result: Result<(), CommandRejection>,
}

/// One part of a tick batch for [`WorldDb::append_tick`]: a command and the facts it caused, or
/// (with no command) facts that no command caused.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogEntry {
    /// The command applied, if any.
    pub command: Option<CommandRecord>,
    /// The facts it caused, in the order they happened.
    pub facts: Vec<Fact>,
}

/// One command read back from the op-log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedCommand {
    /// Position in the log, shared with facts. Ids only grow and are never reused.
    pub id: u64,
    /// Simulation tick the command was applied in.
    pub tick: u64,
    /// Order of the row within its tick, from `0`.
    pub seq: u32,
    /// The command and its outcome.
    pub record: CommandRecord,
}

/// One fact read back from the op-log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedFact {
    /// Position in the log. Ids only grow and are never reused.
    pub id: u64,
    /// Simulation tick the fact happened in.
    pub tick: u64,
    /// Order of the row within its tick, from `0`. Commands and facts share the numbering.
    pub seq: u32,
    /// Id of the command that caused the fact, or `None` when no command did.
    pub cause: Option<u64>,
    /// The state change itself.
    pub fact: Fact,
}

/// A saved world and the point of the op-log it reflects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    /// Position in the checkpoint history. Ids only grow.
    pub id: u64,
    /// Simulation tick the world was saved at.
    pub tick: u64,
    /// Newest fact already contained in the saved world; `0` when it contains none.
    pub last_op_id: u64,
}

/// Everything needed to rebuild the world as it was when the last tick batch was logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// The newest checkpoint.
    pub checkpoint: Checkpoint,
    /// The world saved by that checkpoint.
    pub snapshot: WorldSnapshot,
    /// Every fact logged after the checkpoint, in log order. Applying them to a world restored
    /// from `snapshot` rebuilds the newest logged state (RFC-0008 invariant 1).
    pub facts: Vec<LoggedFact>,
    /// The tick the recovered world is at: the newest tick of any logged command, fact or
    /// checkpoint. A tick whose batch held only commands that changed nothing still counts, so
    /// the shard resumes at or after every tick already recorded.
    pub tick: u64,
}

/// One row of the op-log read back in log order: a command or a fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoggedOp {
    /// A command the shard applied, with its outcome.
    Command(LoggedCommand),
    /// A state change; its `cause` names the command before it that caused it, if any.
    Fact(LoggedFact),
}

impl LoggedOp {
    /// Position of the op in the log.
    #[must_use]
    pub const fn id(&self) -> u64 {
        match self {
            Self::Command(command) => command.id,
            Self::Fact(fact) => fact.id,
        }
    }

    /// Simulation tick of the op.
    #[must_use]
    pub const fn tick(&self) -> u64 {
        match self {
            Self::Command(command) => command.tick,
            Self::Fact(fact) => fact.tick,
        }
    }
}

/// Everything needed to re-run the commands logged since the newest checkpoint (RFC-0008
/// invariant 2): the checkpoint, its world, and every op after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaySource {
    /// The newest checkpoint.
    pub checkpoint: Checkpoint,
    /// The world saved by that checkpoint.
    pub snapshot: WorldSnapshot,
    /// Every command and fact logged after the checkpoint, in log order.
    pub ops: Vec<LoggedOp>,
}

/// What [`WorldDb::load_recovery`] and [`WorldDb::load_replay`] both read: the newest
/// checkpoint, its world, the ops after it and the newest tick recorded.
struct FromCheckpoint<T> {
    checkpoint: Checkpoint,
    snapshot: WorldSnapshot,
    after: Vec<T>,
    tick: u64,
}

/// How far the log has got: the newest fact id and the newest tick that any fact or
/// checkpoint was recorded at.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LogHead {
    pub(crate) last_op_id: u64,
    pub(crate) tick: u64,
}

/// The stored code of each [`Fact`] variant in `ops.kind`.
///
/// Codes are part of the on-disk format: never renumber one. Fact codes stay below
/// [`FIRST_COMMAND_KIND`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpKind {
    Spawn = 1,
    Despawn = 2,
    SetComponent = 3,
    RemoveComponent = 4,
    AddRelation = 5,
    RemoveRelation = 6,
    DefineFaction = 7,
    ReserveSerial = 8,
    DefinePrefab = 9,
    SpawnSocial = 10,
}

impl OpKind {
    const fn of(fact: &Fact) -> Self {
        match fact {
            Fact::Spawn { .. } => Self::Spawn,
            Fact::SpawnSocial { .. } => Self::SpawnSocial,
            Fact::Despawn { .. } => Self::Despawn,
            Fact::SetComponent { .. } => Self::SetComponent,
            Fact::RemoveComponent { .. } => Self::RemoveComponent,
            Fact::AddRelation(_) => Self::AddRelation,
            Fact::RemoveRelation(_) => Self::RemoveRelation,
            Fact::DefineFaction { .. } => Self::DefineFaction,
            Fact::ReserveSerial { .. } => Self::ReserveSerial,
            Fact::DefinePrefab { .. } => Self::DefinePrefab,
        }
    }

    const fn code(self) -> i64 {
        self as i64
    }

    const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            1 => Self::Spawn,
            2 => Self::Despawn,
            3 => Self::SetComponent,
            4 => Self::RemoveComponent,
            5 => Self::AddRelation,
            6 => Self::RemoveRelation,
            7 => Self::DefineFaction,
            8 => Self::ReserveSerial,
            9 => Self::DefinePrefab,
            10 => Self::SpawnSocial,
            _ => return None,
        })
    }
}

/// The stored code of each [`GameCommand`] variant in `ops.kind`.
///
/// Codes are part of the on-disk format: never renumber one. Command codes start at
/// [`FIRST_COMMAND_KIND`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandKind {
    EnterWorld = 100,
    LeaveWorld = 101,
    Move = 102,
    SetWarMode = 103,
    CreateCharacter = 104,
    LogIn = 105,
    LogOut = 106,
    DeleteCharacter = 107,
    SetSkillLock = 108,
    SpawnCreature = 109,
    DefineItemType = 110,
    SpawnItem = 111,
    GiveWornItem = 112,
    Attack = 113,
    Strike = 114,
    Resurrect = 115,
    DecayCorpse = 116,
    SpawnItemIn = 117,
    Regenerate = 118,
    Tire = 119,
    SpawnCollective = 120,
    SetSocialRelation = 121,
    RemoveSocialRelation = 122,
    SetCrisisStage = 123,
    RecomputeCollectiveAggregates = 124,
    SpawnCrisis = 125,
    LiftItem = 130,
    DropItem = 131,
    EquipItem = 132,
    IssueDocument = 133,
    SealDocument = 134,
    ForgeDocument = 135,
    BreakSeal = 136,
    DestroyDocument = 137,
    VerifyClaim = 138,
    ReturnHeldItem = 139,
    ApplyStimulus = 140,
    StepChemistryTick = 141,
    PlaceTerrainMark = 142,
    DefineMaterialPrefab = 143,
    AssignMind = 150,
    SetMindTier = 151,
    MindAct = 152,
    RecordChronicle = 153,
    SpawnMirrorSpirit = 160,
    EntangleEntities = 161,
    SeverEntanglement = 162,
    PerturbMirror = 163,
    StepMirrorPhase = 164,
    GainSkill = 170,
    GainStat = 171,
    SetStatLock = 172,
    ConsumeItem = 180,
    Restore = 181,
    Eat = 182,
    GrowHungry = 183,
    Hide = 184,
    Reveal = 185,
    CountMurder = 200,
    DespawnCreature = 201,
    Tame = 220,
    OrderPet = 221,
    ReleasePet = 222,
    Mount = 223,
    Dismount = 224,
    SpawnNpc = 190,
    Buy = 191,
    Sell = 192,
    Teleport = 210,
    Gather = 240,
    Craft = 241,
    Trade = 250,
    Poison = 270,
    PoisonDamage = 271,
    CurePoison = 272,
}

impl CommandKind {
    const fn of(command: &GameCommand) -> Self {
        match command {
            GameCommand::EnterWorld { .. } => Self::EnterWorld,
            GameCommand::LeaveWorld { .. } => Self::LeaveWorld,
            GameCommand::Move { .. } => Self::Move,
            GameCommand::SetWarMode { .. } => Self::SetWarMode,
            GameCommand::Attack { .. } => Self::Attack,
            GameCommand::Strike { .. } => Self::Strike,
            GameCommand::Resurrect { .. } => Self::Resurrect,
            GameCommand::DecayCorpse { .. } => Self::DecayCorpse,
            GameCommand::SpawnItemIn { .. } => Self::SpawnItemIn,
            GameCommand::Regenerate { .. } => Self::Regenerate,
            GameCommand::CountMurder { .. } => Self::CountMurder,
            GameCommand::DespawnCreature { .. } => Self::DespawnCreature,
            GameCommand::Tame { .. } => Self::Tame,
            GameCommand::OrderPet { .. } => Self::OrderPet,
            GameCommand::ReleasePet { .. } => Self::ReleasePet,
            GameCommand::Mount { .. } => Self::Mount,
            GameCommand::Dismount { .. } => Self::Dismount,
            GameCommand::Poison { .. } => Self::Poison,
            GameCommand::PoisonDamage { .. } => Self::PoisonDamage,
            GameCommand::CurePoison { .. } => Self::CurePoison,
            GameCommand::Tire { .. } => Self::Tire,
            GameCommand::CreateCharacter { .. } => Self::CreateCharacter,
            GameCommand::LogIn { .. } => Self::LogIn,
            GameCommand::LogOut { .. } => Self::LogOut,
            GameCommand::DeleteCharacter { .. } => Self::DeleteCharacter,
            GameCommand::SetSkillLock { .. } => Self::SetSkillLock,
            GameCommand::GainSkill { .. } => Self::GainSkill,
            GameCommand::GainStat { .. } => Self::GainStat,
            GameCommand::SetStatLock { .. } => Self::SetStatLock,
            GameCommand::ConsumeItem { .. } => Self::ConsumeItem,
            GameCommand::Restore { .. } => Self::Restore,
            GameCommand::Eat { .. } => Self::Eat,
            GameCommand::GrowHungry { .. } => Self::GrowHungry,
            GameCommand::Hide { .. } => Self::Hide,
            GameCommand::Reveal { .. } => Self::Reveal,
            GameCommand::Teleport { .. } => Self::Teleport,
            GameCommand::SpawnCreature { .. } => Self::SpawnCreature,
            GameCommand::SpawnNpc { .. } => Self::SpawnNpc,
            GameCommand::Buy { .. } => Self::Buy,
            GameCommand::Gather { .. } => Self::Gather,
            GameCommand::Sell { .. } => Self::Sell,
            GameCommand::Craft { .. } => Self::Craft,
            GameCommand::Trade { .. } => Self::Trade,
            GameCommand::DefineItemType { .. } => Self::DefineItemType,
            GameCommand::SpawnItem { .. } => Self::SpawnItem,
            GameCommand::GiveWornItem { .. } => Self::GiveWornItem,
            GameCommand::SpawnCollective { .. } => Self::SpawnCollective,
            GameCommand::SetSocialRelation { .. } => Self::SetSocialRelation,
            GameCommand::RemoveSocialRelation { .. } => Self::RemoveSocialRelation,
            GameCommand::SetCrisisStage { .. } => Self::SetCrisisStage,
            GameCommand::RecomputeCollectiveAggregates { .. } => {
                Self::RecomputeCollectiveAggregates
            }
            GameCommand::SpawnCrisis { .. } => Self::SpawnCrisis,
            GameCommand::LiftItem { .. } => Self::LiftItem,
            GameCommand::ReturnHeldItem { .. } => Self::ReturnHeldItem,
            GameCommand::DropItem { .. } => Self::DropItem,
            GameCommand::EquipItem { .. } => Self::EquipItem,
            GameCommand::IssueDocument { .. } => Self::IssueDocument,
            GameCommand::SealDocument { .. } => Self::SealDocument,
            GameCommand::ForgeDocument { .. } => Self::ForgeDocument,
            GameCommand::BreakSeal { .. } => Self::BreakSeal,
            GameCommand::DestroyDocument { .. } => Self::DestroyDocument,
            GameCommand::VerifyClaim { .. } => Self::VerifyClaim,
            GameCommand::ApplyStimulus { .. } => Self::ApplyStimulus,
            GameCommand::StepChemistryTick { .. } => Self::StepChemistryTick,
            GameCommand::PlaceTerrainMark { .. } => Self::PlaceTerrainMark,
            GameCommand::DefineMaterialPrefab { .. } => Self::DefineMaterialPrefab,
            GameCommand::AssignMind { .. } => Self::AssignMind,
            GameCommand::SetMindTier { .. } => Self::SetMindTier,
            GameCommand::MindAct { .. } => Self::MindAct,
            GameCommand::RecordChronicle { .. } => Self::RecordChronicle,
            GameCommand::SpawnMirrorSpirit { .. } => Self::SpawnMirrorSpirit,
            GameCommand::EntangleEntities { .. } => Self::EntangleEntities,
            GameCommand::SeverEntanglement { .. } => Self::SeverEntanglement,
            GameCommand::PerturbMirror { .. } => Self::PerturbMirror,
            GameCommand::StepMirrorPhase { .. } => Self::StepMirrorPhase,
        }
    }

    const fn code(self) -> i64 {
        self as i64
    }

    pub(crate) const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            100 => Self::EnterWorld,
            101 => Self::LeaveWorld,
            102 => Self::Move,
            103 => Self::SetWarMode,
            104 => Self::CreateCharacter,
            105 => Self::LogIn,
            106 => Self::LogOut,
            107 => Self::DeleteCharacter,
            108 => Self::SetSkillLock,
            109 => Self::SpawnCreature,
            110 => Self::DefineItemType,
            111 => Self::SpawnItem,
            112 => Self::GiveWornItem,
            113 => Self::Attack,
            114 => Self::Strike,
            115 => Self::Resurrect,
            116 => Self::DecayCorpse,
            117 => Self::SpawnItemIn,
            118 => Self::Regenerate,
            119 => Self::Tire,
            120 => Self::SpawnCollective,
            121 => Self::SetSocialRelation,
            122 => Self::RemoveSocialRelation,
            123 => Self::SetCrisisStage,
            124 => Self::RecomputeCollectiveAggregates,
            125 => Self::SpawnCrisis,
            130 => Self::LiftItem,
            131 => Self::DropItem,
            132 => Self::EquipItem,
            133 => Self::IssueDocument,
            134 => Self::SealDocument,
            135 => Self::ForgeDocument,
            136 => Self::BreakSeal,
            137 => Self::DestroyDocument,
            138 => Self::VerifyClaim,
            139 => Self::ReturnHeldItem,
            140 => Self::ApplyStimulus,
            141 => Self::StepChemistryTick,
            142 => Self::PlaceTerrainMark,
            143 => Self::DefineMaterialPrefab,
            150 => Self::AssignMind,
            151 => Self::SetMindTier,
            152 => Self::MindAct,
            153 => Self::RecordChronicle,
            160 => Self::SpawnMirrorSpirit,
            161 => Self::EntangleEntities,
            162 => Self::SeverEntanglement,
            163 => Self::PerturbMirror,
            164 => Self::StepMirrorPhase,
            170 => Self::GainSkill,
            171 => Self::GainStat,
            172 => Self::SetStatLock,
            180 => Self::ConsumeItem,
            181 => Self::Restore,
            182 => Self::Eat,
            183 => Self::GrowHungry,
            184 => Self::Hide,
            185 => Self::Reveal,
            200 => Self::CountMurder,
            201 => Self::DespawnCreature,
            220 => Self::Tame,
            221 => Self::OrderPet,
            222 => Self::ReleasePet,
            223 => Self::Mount,
            224 => Self::Dismount,
            190 => Self::SpawnNpc,
            191 => Self::Buy,
            192 => Self::Sell,
            210 => Self::Teleport,
            240 => Self::Gather,
            241 => Self::Craft,
            250 => Self::Trade,
            270 => Self::Poison,
            271 => Self::PoisonDamage,
            272 => Self::CurePoison,
            _ => return None,
        })
    }
}

/// `ok` for an applied command, otherwise the [`CommandRejection`] code.
const RESULT_OK: &str = "ok";

/// `{"name": "Ann", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnterWorldJson {
    name: String,
    result: String,
}

/// `{"mobile": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LeaveWorldJson {
    mobile: String,
    result: String,
}

/// `{"account": 7, "slot": 0, "name": "Ann", "look": {...}, "result": "ok"}`; `look` is left
/// out for a character with the prefab's defaults (and in records older than it).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateCharacterJson {
    account: u64,
    slot: u8,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<CharacterLookJson>,
    result: String,
}

/// `{"body": 400, "hue": 33770, "str": 60, "dex": 10, "int": 20, "worn": [...], "skills": [...]}`;
/// `skills` is left out when the character starts with none (and in records older than it).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CharacterLookJson {
    body: u16,
    hue: u16,
    #[serde(rename = "str")]
    strength: u16,
    #[serde(rename = "dex")]
    dexterity: u16,
    #[serde(rename = "int")]
    intelligence: u16,
    worn: Vec<WornLookJson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skills: Vec<StartingSkillJson>,
}

/// `{"skill": 1, "base": 500}`: a zero-based skill id and its base value in tenths.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartingSkillJson {
    skill: u8,
    base: u16,
}

/// `{"mobile": "0x00000001", "skill": 1, "lock": 2, "result": "ok"}`; `lock` is the wire code.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetSkillLockJson {
    mobile: String,
    skill: u8,
    lock: u8,
    result: String,
}

/// `{"mobile": "0x00000001", "skill": 43, "amount": 1, "lower": false, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GainSkillJson {
    mobile: String,
    skill: u8,
    amount: u16,
    lower: bool,
    result: String,
}

/// `{"mobile": "0x00000001", "stat": 0, "atrophy": false, "result": "ok"}`; `stat` is the wire
/// code (0 Str, 1 Dex, 2 Int).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GainStatJson {
    mobile: String,
    stat: u8,
    atrophy: bool,
    result: String,
}

/// `{"mobile": "0x00000001", "item": "0x40000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsumeItemJson {
    mobile: String,
    item: String,
    result: String,
}

/// `{"actor": "0x00000001", "patient": "0x00000002", "hits": 12, "stam": 0, "mana": 0,
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreJson {
    actor: String,
    patient: String,
    hits: u16,
    stam: u16,
    mana: u16,
    result: String,
}

/// `{"mobile": "0x00000001", "item": "0x40000002", "fill": 3, "stam": 7, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EatJson {
    mobile: String,
    item: String,
    fill: u8,
    stam: u16,
    result: String,
}

/// `{"mobile": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GrowHungryJson {
    mobile: String,
    result: String,
}

/// `{"mobile": "0x00000001", "stat": 2, "lock": 1, "result": "ok"}`; `stat` and `lock` are
/// the wire codes.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetStatLockJson {
    mobile: String,
    stat: u8,
    lock: u8,
    result: String,
}

/// `{"mobile": "0x00000001", "stealth_steps": 0, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HideJson {
    mobile: String,
    stealth_steps: u16,
    result: String,
}

/// `{"name": "a rabbit", "body": 205, "hue": 0, "facet": 0, "at": {...}, "home": {...},
/// "range": 8, "temper": "timid", "result": "ok"}`; `facet` is the map id, and `temper` is
/// left out for a calm creature (rows from before RFC-0020 read as calm).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnCreatureJson {
    name: String,
    body: u16,
    hue: u16,
    facet: u8,
    at: PointJson,
    home: PointJson,
    range: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    temper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stats: Option<CreatureStatsJson>,
    result: String,
}

/// `{"name": "Ada the banker", "body": 401, "hue": 33770, "facet": 0, "at": {...}, "home":
/// {...}, "range": 2, "outfit": [{"layer": 22, "graphic": 7939, "hue": 0}], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnNpcJson {
    name: String,
    body: u16,
    hue: u16,
    facet: u8,
    at: PointJson,
    home: PointJson,
    range: u8,
    outfit: Vec<WornLookJson>,
    result: String,
}

/// `{"hits": 6, "str": 9, "dex": 35, "int": 5, "damage": [1, 1], "skills": [...]}`: what a
/// creature is made of (RFC-0023 §11); `skills` is left out when it has none.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreatureStatsJson {
    hits: u16,
    #[serde(rename = "str")]
    strength: u16,
    #[serde(rename = "dex")]
    dexterity: u16,
    #[serde(rename = "int")]
    intelligence: u16,
    damage: [u16; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skills: Vec<StartingSkillJson>,
}

impl From<&CreatureStats> for CreatureStatsJson {
    fn from(stats: &CreatureStats) -> Self {
        Self {
            hits: stats.hits,
            strength: stats.stats.str_val,
            dexterity: stats.stats.dex_val,
            intelligence: stats.stats.int_val,
            damage: [stats.damage.min, stats.damage.max],
            skills: stats
                .skills
                .iter()
                .map(|&(skill, base)| StartingSkillJson { skill, base })
                .collect(),
        }
    }
}

impl CreatureStatsJson {
    fn into_stats(self) -> Result<CreatureStats, String> {
        let skills = self
            .skills
            .into_iter()
            .map(|entry| {
                if usize::from(entry.skill) < SKILL_COUNT {
                    Ok((entry.skill, entry.base))
                } else {
                    Err(format!("unknown skill {}", entry.skill))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(CreatureStats {
            hits: self.hits,
            stats: Stats {
                str_val: self.strength,
                dex_val: self.dexterity,
                int_val: self.intelligence,
            },
            damage: DamageRange {
                min: self.damage[0],
                max: self.damage[1],
            },
            skills,
        })
    }
}

/// `{"item_type": "GoldCoin", "name": "gold coin", "graphic": 3821, "hue": 0, "weight": 0,
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefineItemTypeJson {
    item_type: String,
    name: String,
    graphic: u16,
    hue: u16,
    weight: u16,
    result: String,
}

/// `{"item_type": "GoldCoin", "facet": 0, "at": {...}, "amount": 50, "hue": 53,
/// "result": "ok"}`; `facet` is the map id, and `hue` is left out when the item has its
/// type's.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnItemJson {
    item_type: String,
    facet: u8,
    at: PointJson,
    amount: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hue: Option<u16>,
    result: String,
}

/// `{"mobile": "0x00000001", "layer": 21, "graphic": 3701, "hue": 0, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GiveWornItemJson {
    mobile: String,
    layer: u8,
    graphic: u16,
    hue: u16,
    result: String,
}

/// `{"name": "Wisp", "body": 58, "material_facet": 0, "mirror_facet": 3, "at": {...},
/// "phase_hue": 1152, "anchor_strength": 1000, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnMirrorSpiritJson {
    name: String,
    body: u16,
    material_facet: u8,
    mirror_facet: u8,
    at: PointJson,
    phase_hue: u16,
    anchor_strength: u16,
    result: String,
}

/// `{"a": "0x40000001", "b": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntanglePairJson {
    a: String,
    b: String,
    result: String,
}

/// `{"anchor": "0x40000001", "intensity": 400, "reason": "trauma", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PerturbMirrorJson {
    anchor: String,
    intensity: u16,
    reason: String,
    result: String,
}

/// `{"decay": 100, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepMirrorPhaseJson {
    decay: u16,
    result: String,
}

/// `{"name": "GoldCoin", "components": [{"type": "Body", "data": {...}}, ...]}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefinePrefabJson {
    name: String,
    components: Vec<ComponentEntryJson>,
}

/// `{"layer": 11, "graphic": 8251, "hue": 1102}`; `layer` is the wire code.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WornLookJson {
    layer: u8,
    graphic: u16,
    hue: u16,
}

impl From<&CharacterLook> for CharacterLookJson {
    fn from(look: &CharacterLook) -> Self {
        Self {
            body: look.body,
            hue: look.hue,
            strength: look.stats.str_val,
            dexterity: look.stats.dex_val,
            intelligence: look.stats.int_val,
            worn: look
                .worn
                .iter()
                .map(|worn| WornLookJson {
                    layer: worn.layer.to_wire(),
                    graphic: worn.graphic,
                    hue: worn.hue,
                })
                .collect(),
            skills: look
                .skills
                .iter()
                .map(|&(skill, base)| StartingSkillJson { skill, base })
                .collect(),
        }
    }
}

impl CharacterLookJson {
    fn into_look(self) -> Result<CharacterLook, String> {
        let worn = self
            .worn
            .into_iter()
            .map(|worn| {
                Layer::from_wire(worn.layer)
                    .map(|layer| WornLook {
                        layer,
                        graphic: worn.graphic,
                        hue: worn.hue,
                    })
                    .ok_or_else(|| format!("unknown layer {}", worn.layer))
            })
            .collect::<Result<_, _>>()?;
        let skills = self
            .skills
            .into_iter()
            .map(|entry| {
                if usize::from(entry.skill) < SKILL_COUNT {
                    Ok((entry.skill, entry.base))
                } else {
                    Err(format!("unknown skill {}", entry.skill))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(CharacterLook {
            body: self.body,
            hue: self.hue,
            stats: Stats {
                str_val: self.strength,
                dex_val: self.dexterity,
                int_val: self.intelligence,
            },
            worn,
            skills,
        })
    }
}

/// `{"mobile": "0x00000001", "direction": 2, "running": false, "result": "blocked"}`;
/// `direction` is the facing code `0` (north) to `7`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveJson {
    mobile: String,
    direction: u8,
    running: bool,
    result: String,
}

/// `{"mobile": "0x00000001", "war_mode": true, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetWarModeJson {
    mobile: String,
    war_mode: bool,
    result: String,
}

/// `{"mobile": "0x00000001", "target": "0x00000002", "result": "ok"}`; `target` is `null`
/// when the mobile stops fighting.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttackJson {
    mobile: String,
    target: Option<String>,
    result: String,
}

/// `{"attacker": "0x00000001", "defender": "0x00000002", "damage": 5, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StrikeJson {
    attacker: String,
    defender: String,
    damage: u16,
    result: String,
}

/// `{"mobile": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResurrectJson {
    mobile: String,
    result: String,
}

/// `{"murderer": "0x00000001", "victim": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CountMurderJson {
    murderer: String,
    victim: String,
    result: String,
}

/// `{"mobile": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DespawnCreatureJson {
    mobile: String,
    result: String,
}

/// `{"mobile": "0x00000001", "facet": 0, "to": {"x": 5394, "y": 127, "z": 0}, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TeleportJson {
    mobile: String,
    facet: u8,
    to: PointJson,
    result: String,
}

/// `{"tamer": "0x00000001", "creature": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TameJson {
    tamer: String,
    creature: String,
    result: String,
}

/// `{"master": "0x00000001", "pet": "0x00000002", "order": "attack", "target": "0x00000003",
/// "result": "ok"}`; `target` is left out for the orders that take none.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderPetJson {
    master: String,
    pet: String,
    order: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    result: String,
}

/// `{"master": "0x00000001", "pet": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReleasePetJson {
    master: String,
    pet: String,
    result: String,
}
/// `{"actor": "0x00000001", "mobile": "0x00000002", "level": 1, "result": "ok"}`; `level`
/// is 0 (lesser) through 4 (lethal).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoisonJson {
    actor: String,
    mobile: String,
    level: u8,
    result: String,
}

/// `{"mobile": "0x00000001", "damage": 4, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoisonDamageJson {
    mobile: String,
    damage: u16,
    result: String,
}

/// `{"actor": "0x00000001", "mobile": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CurePoisonJson {
    actor: String,
    mobile: String,
    result: String,
}

/// `{"rider": "0x00000001", "mount": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MountJson {
    rider: String,
    mount: String,
    result: String,
}

/// `{"rider": "0x00000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DismountJson {
    rider: String,
    result: String,
}

/// `{"item": "0x40000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecayCorpseJson {
    item: String,
    result: String,
}

/// `{"item_type": "GoldCoin", "container": "0x40000001", "at": {...}, "amount": 12,
/// "hue": 53, "result": "ok"}`; `at` is the spot in the container's gump, and `hue` is left
/// out when the item has its type's.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnItemInJson {
    item_type: String,
    container: String,
    at: PointJson,
    amount: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hue: Option<u16>,
    result: String,
}

/// `{"mobile": "0x00000001", "hits": 1, "stam": 0, "mana": 1, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegenerateJson {
    mobile: String,
    hits: u16,
    stam: u16,
    mana: u16,
    result: String,
}

/// `{"buyer": "0x00000001", "vendor": "0x00000002", "paid": [{"pile": "0x40000003", "amount":
/// 16}], "into": "0x40000001", "wares": [{"item_type": "Torch", "amount": 2, "at": {...}}],
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuyJson {
    buyer: String,
    vendor: String,
    paid: Vec<UnitsTakenJson>,
    into: String,
    wares: Vec<NewStackJson>,
    result: String,
}

/// `{"seller": "0x00000001", "vendor": "0x00000002", "sold": [{"pile": "0x40000004", "amount":
/// 3}], "into": "0x40000001", "paid": [{"item_type": "GoldCoin", "amount": 12, "at": {...}}],
/// "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SellJson {
    seller: String,
    vendor: String,
    sold: Vec<UnitsTakenJson>,
    into: String,
    paid: Vec<NewStackJson>,
    result: String,
}

/// `{"first": {"mobile": "0x00000001", "pack": "0x40000001", "gives": ["0x40000005"]},
/// "second": {...}, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TradeJson {
    first: TradeSideJson,
    second: TradeSideJson,
    result: String,
}

/// `{"mobile": "0x00000001", "pack": "0x40000001", "gives": ["0x40000005"]}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TradeSideJson {
    mobile: String,
    pack: String,
    gives: Vec<String>,
}

impl From<&TradeSide> for TradeSideJson {
    fn from(side: &TradeSide) -> Self {
        Self {
            mobile: side.mobile.to_string(),
            pack: side.pack.to_string(),
            gives: side.gives.iter().map(ToString::to_string).collect(),
        }
    }
}

/// `{"pile": "0x40000003", "amount": 16}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitsTakenJson {
    pile: String,
    amount: u16,
}

/// `{"item_type": "Torch", "amount": 2, "at": {"x": 60, "y": 80, "z": 0}}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewStackJson {
    item_type: String,
    amount: u16,
    at: PointJson,
}

/// `{"mobile": "0x00000001", "item_type": "IronOre", "amount": 1, "into": "0x40000001",
/// "joins": "0x40000005", "at": {"x": 60, "y": 80, "z": 0}, "result": "ok"}` (`joins` is
/// omitted for a new stack)
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GatherJson {
    mobile: String,
    item_type: String,
    amount: u16,
    into: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    joins: Option<String>,
    at: PointJson,
    result: String,
}

/// `{"mobile": "0x00000001", "used": [{"pile": "0x40000003", "amount": 9}], "made":
/// {"item_type": "Stool", "into": "0x40000001", "at": {"x": 60, "y": 80, "z": 0}},
/// "result": "ok"}` (`made` is omitted for a failure)
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CraftJson {
    mobile: String,
    used: Vec<UnitsTakenJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made: Option<ItemMadeJson>,
    result: String,
}

/// `{"item_type": "IronIngot", "amount": 4, "into": "0x40000001", "joins": "0x40000005",
/// "at": {"x": 60, "y": 80, "z": 0}}` (`amount` is omitted when it is one, `joins` when the
/// units make a new stack)
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemMadeJson {
    item_type: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    amount: u16,
    into: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    joins: Option<String>,
    at: PointJson,
}

/// The default of an amount the JSON omits.
const fn one() -> u16 {
    1
}

/// Whether an amount is the default the JSON omits.
#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
const fn is_one(amount: &u16) -> bool {
    *amount == 1
}

/// `{"mobile": "0x00000001", "stam": 6, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TireJson {
    mobile: String,
    stam: u16,
    result: String,
}

/// `{"facet":0,"at":{"x":100,"y":100,"z":0},"radius":0,"kind":"Thermal","intensity":500,"tick":1,"result":"ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyStimulusJson {
    facet: u8,
    at: PointJson,
    radius: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    kind: String,
    intensity: u16,
    tick: u64,
    result: String,
}

/// `{"tick":1,"result":"ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepChemistryTickJson {
    tick: u64,
    result: String,
}

/// `{"facet":0,"at":{"x":100,"y":100,"z":0},"mark_kind":"Puddle","intensity":800,"created_tick":1,"decay_ticks":40,"result":"ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceTerrainMarkJson {
    facet: u8,
    at: PointJson,
    mark_kind: String,
    intensity: u16,
    created_tick: u64,
    decay_ticks: u64,
    result: String,
}

/// `{"name":"wax_seal","display_name":"wax seal","graphic":4100,"hue":33,"weight":1,"props":{...},"result":"ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefineMaterialPrefabJson {
    name: String,
    display_name: String,
    graphic: u16,
    hue: u16,
    weight: u16,
    props: MaterialPropsJson,
    result: String,
}

/// `{"mobile": "0x00000001", "item": "0x40000001", "amount": 5, "result": "ok"}`; `amount` is
/// left out when the whole stack is lifted (and in rows written before stacks could split).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LiftItemJson {
    mobile: String,
    item: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    amount: Option<u16>,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum DropTargetJson {
    Ground {
        facet: u8,
        pos: PointJson,
    },
    Container {
        container: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pos: Option<PointJson>,
    },
    Stack {
        stack: String,
    },
}

/// `{"mobile": "0x00000001", "item": "0x40000001", "target": ..., "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DropItemJson {
    mobile: String,
    item: String,
    target: DropTargetJson,
    result: String,
}

/// `{"mobile": "0x00000001", "item": "0x40000001", "wearer": "0x00000001", "layer": 21, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EquipItemJson {
    mobile: String,
    item: String,
    wearer: String,
    layer: u8,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum DocumentPlacementJson {
    Ground { facet: u8, pos: PointJson },
    Container { container: String },
    Equipped { mobile: String, layer: u8 },
}

impl DocumentPlacementJson {
    fn from_domain(placement: DocumentPlacement) -> Self {
        match placement {
            DocumentPlacement::Ground { facet, pos } => Self::Ground {
                facet: facet.id(),
                pos: pos.into(),
            },
            DocumentPlacement::Container { container } => Self::Container {
                container: container.to_string(),
            },
            DocumentPlacement::Equipped { mobile, layer } => Self::Equipped {
                mobile: mobile.to_string(),
                layer: layer.to_wire(),
            },
        }
    }

    fn into_domain(self, context: OpContext) -> Result<DocumentPlacement, DbError> {
        let serial =
            |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
        match self {
            Self::Ground { facet, pos } => Ok(DocumentPlacement::Ground {
                facet: Facet::from_id(facet)
                    .ok_or_else(|| context.error(format_args!("unknown facet {facet}")))?,
                pos: pos.into(),
            }),
            Self::Container { container } => Ok(DocumentPlacement::Container {
                container: serial(&container)?,
            }),
            Self::Equipped { mobile, layer } => Ok(DocumentPlacement::Equipped {
                mobile: serial(&mobile)?,
                layer: Layer::from_wire(layer)
                    .ok_or_else(|| context.error(format_args!("unknown layer {layer}")))?,
            }),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueDocumentJson {
    issuer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefab: Option<String>,
    name: String,
    subject: String,
    beneficiary: String,
    obligation_amount: u32,
    claim_label: String,
    placement: DocumentPlacementJson,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ForgeDocumentJson {
    forger: String,
    purported_issuer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefab: Option<String>,
    name: String,
    subject: String,
    beneficiary: String,
    obligation_amount: u32,
    claim_label: String,
    forged_quality: u16,
    placement: DocumentPlacementJson,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DocumentActorJson {
    actor: String,
    document: String,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyClaimJson {
    verifier: String,
    document: String,
    scrutiny_skill: u16,
    result: String,
}

/// `{"serial": "0x00000001", "mobile": true, "prefab": "Human"}` (`prefab` may be `null`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnJson {
    serial: String,
    mobile: bool,
    prefab: Option<String>,
}

/// `{"serial": "0x80000000", "prefab": null}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnSocialJson {
    serial: String,
    prefab: Option<String>,
}

/// `{"name": "MerchantsGuild", "kind": "guild", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnCollectiveJson {
    name: String,
    kind: String,
    result: String,
}

/// `{"name": "GoblinIncursion", "facet": 0, "center": {...}, "radius": 24, "intensity": 300, "stage": "seed", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnCrisisJson {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    facet: Option<u8>,
    center: PointJson,
    radius: u16,
    intensity: u16,
    stage: String,
    result: String,
}

/// `{"subject": "0x00000001", "target": "0x00000002", "relation": "Opinion", "score": 500, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetSocialRelationJson {
    subject: String,
    target: String,
    relation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    score: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    amount: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    result: String,
}

/// `{"subject": "0x00000001", "target": "0x00000002", "relation": "Opinion", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveSocialRelationJson {
    subject: String,
    target: String,
    relation: String,
    result: String,
}

/// `{"crisis": "0x80000001", "stage": "peak", "intensity": 800, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetCrisisStageJson {
    crisis: String,
    stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    intensity: Option<u16>,
    result: String,
}

/// `{"collective": "0x80000000", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecomputeCollectiveAggregatesJson {
    collective: String,
    result: String,
}

/// `{"mobile": "0x00000001", "tier": "notable", "budget": 5, "plan_due_tick": 100, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignMindJson {
    mobile: String,
    tier: String,
    budget: u16,
    plan_due_tick: u64,
    result: String,
}

/// `{"mobile": "0x00000001", "new_tier": "prominent", "reason": "...", "diegetic_signifier": "...", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetMindTierJson {
    mobile: String,
    new_tier: String,
    reason: String,
    diegetic_signifier: String,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DistributionEntryJson {
    label: String,
    bps: u16,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CausalRecordJson {
    provider: String,
    release: String,
    question: String,
    digest_hash: u64,
    distribution: Vec<DistributionEntryJson>,
    summary: String,
    diegetic_signifier: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
enum MindActionJson {
    AdjustOpinion { target: String, delta: i16 },
    SetTrade { target: String },
    AdvanceCrisis { crisis: String, stage: String },
    Proclaim { text: String },
    AdjustRenown { target: String, delta: i32 },
    StepToward { direction: u8, running: bool },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MindActJson {
    mobile: String,
    based_on_tick: u64,
    action: MindActionJson,
    cause: CausalRecordJson,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordChronicleJson {
    chronicler: String,
    facet: u8,
    at: PointJson,
    title: String,
    body: String,
    source_op_id: i64,
    result: String,
}

/// `{"serial": "0x40000001"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SerialJson {
    serial: String,
}

/// `{"serial": "0x00000001", "type": "Hue", "data": {"hue": 1002}}`; `data` is the
/// component's snapshot encoding.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetComponentJson {
    serial: String,
    #[serde(rename = "type")]
    type_name: String,
    data: serde_json::Value,
}

/// `{"serial": "0x00000001", "type": "Hue"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveComponentJson {
    serial: String,
    #[serde(rename = "type")]
    type_name: String,
}

/// `{"subject": "0x40000002", "relation": "ContainedIn", "object": "serial:0x40000001"}`, with
/// the same relation names and object keys as the `relations` table, and an optional `payload`
/// for data-bearing relations (`Opinion`, `Owes`, `CollectiveMember`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RelationJson {
    subject: String,
    relation: String,
    object: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payload: Option<serde_json::Value>,
}

impl RelationJson {
    pub(crate) fn of(relation: &SnapshotRelation) -> Result<Self, DbError> {
        Ok(Self {
            subject: relation.subject.to_string(),
            relation: relation.kind.as_str().to_string(),
            object: relation.target.object_key(),
            payload: encode_relation_data(relation.kind, relation.data)?,
        })
    }

    pub(crate) fn of_removal(relation: &SnapshotRelation) -> Self {
        Self {
            subject: relation.subject.to_string(),
            relation: relation.kind.as_str().to_string(),
            object: relation.target.object_key(),
            payload: None,
        }
    }

    /// Rebuilds the relation; `context` names where it was stored in error messages.
    pub(crate) fn into_relation(
        self,
        require_data: bool,
        context: &str,
    ) -> Result<SnapshotRelation, DbError> {
        let kind = RelationKind::parse(&self.relation).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown relation kind {:?}", self.relation),
            )
        })?;
        let data = decode_relation_data(kind, self.payload, require_data, context)?;
        Ok(SnapshotRelation {
            subject: parse_serial(&self.subject, context)?,
            kind,
            target: RelationTarget::parse_object_key(&self.object).ok_or_else(|| {
                DbError::invalid(
                    context,
                    format_args!("unknown relation target {:?}", self.object),
                )
            })?,
            data,
        })
    }
}

/// `{"name": "Britain"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FactionJson {
    name: String,
}

impl WorldDb {
    /// Appends the facts of one tick that no command caused, all or nothing; see
    /// [`WorldDb::append_tick`].
    ///
    /// # Errors
    ///
    /// As for [`WorldDb::append_tick`].
    pub fn append_facts(&mut self, tick: u64, facts: &[Fact]) -> Result<Option<u64>, DbError> {
        let rows = facts
            .iter()
            .map(|fact| Row::fact(fact, false))
            .collect::<Result<Vec<_>, _>>()?;
        self.append_rows(tick, &rows)
    }

    /// Appends one tick batch to the op-log, all or nothing, and returns the id of the last row
    /// written (`None`, without touching the database, when the batch holds nothing).
    ///
    /// Entries are written in the order given: each command first, then the facts it caused,
    /// whose `cause` is the command's id. Rows are numbered `seq = 0, 1, ...` within the tick;
    /// a second batch for the same tick continues that numbering.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidOpLog`] if `tick` is older than an op or checkpoint already
    /// recorded (the log only moves forward), or does not fit SQLite's integer range, and
    /// [`DbError::Sqlite`] if the write fails.
    pub fn append_tick(&mut self, tick: u64, entries: &[LogEntry]) -> Result<Option<u64>, DbError> {
        let mut rows = Vec::new();
        for entry in entries {
            if let Some(record) = &entry.command {
                rows.push(Row::command(record)?);
            }
            for fact in &entry.facts {
                rows.push(Row::fact(fact, entry.command.is_some())?);
            }
        }
        self.append_rows(tick, &rows)
    }

    fn append_rows(&mut self, tick: u64, rows: &[Row]) -> Result<Option<u64>, DbError> {
        if rows.is_empty() {
            return Ok(None);
        }
        let stored_tick = to_sql_int(tick, "tick")?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let branch = active_branch(&tx)?;
        reject_tick_before_head(&tx, branch, tick)?;
        let first_seq: i64 = tx
            .prepare_cached(NEXT_SEQ_SQL)?
            .query_row(params![branch, stored_tick], |row| row.get(0))?;
        let mut last_id = 0;
        let mut last_command = None;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO ops (branch, tick, seq, kind, cause, payload) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (seq, row) in (first_seq..).zip(rows) {
                let cause = if row.caused { last_command } else { None };
                stmt.execute(params![
                    branch,
                    stored_tick,
                    seq,
                    row.kind,
                    cause,
                    row.payload
                ])?;
                last_id = tx.last_insert_rowid();
                if row.kind >= FIRST_COMMAND_KIND {
                    last_command = Some(last_id);
                }
            }
        }
        tx.commit()?;
        Ok(Some(from_sql_int(last_id, "ops.id")?))
    }

    /// Saves `snapshot` as a checkpoint at `tick`, all or nothing.
    ///
    /// The stored world is replaced as by [`WorldDb::save_world`], and the checkpoint records
    /// the newest logged fact as already contained in it. Append every fact the snapshot
    /// reflects with [`WorldDb::append_facts`] first: a fact appended later is replayed on top
    /// of this checkpoint during recovery.
    ///
    /// # Errors
    ///
    /// Everything [`WorldDb::save_world`] rejects, and [`DbError::InvalidOpLog`] if `tick` is
    /// older than a fact or checkpoint already recorded.
    pub fn save_checkpoint(
        &mut self,
        snapshot: &WorldSnapshot,
        tick: u64,
    ) -> Result<Checkpoint, DbError> {
        self.write_checkpoint(snapshot, tick, None)
    }

    /// Saves `snapshot` as a checkpoint at `tick`, like [`WorldDb::save_checkpoint`], after
    /// the facts of the ticks from `first_lost_tick` on could not be logged. The checkpoint
    /// holds the world those ticks made, but the world during them cannot be rebuilt:
    /// [`WorldDb::load_at_tick`] reports them as [`DbError::OutOfHistory`] instead of
    /// rebuilding them from an older checkpoint without their facts.
    ///
    /// When `first_lost_tick` is `tick` itself, no tick before the checkpoint was lost and
    /// nothing is marked.
    ///
    /// # Errors
    ///
    /// The same as [`WorldDb::save_checkpoint`].
    pub fn save_checkpoint_after_lost_ticks(
        &mut self,
        snapshot: &WorldSnapshot,
        tick: u64,
        first_lost_tick: u64,
    ) -> Result<Checkpoint, DbError> {
        self.write_checkpoint(snapshot, tick, Some(first_lost_tick))
    }

    fn write_checkpoint(
        &mut self,
        snapshot: &WorldSnapshot,
        tick: u64,
        first_lost_tick: Option<u64>,
    ) -> Result<Checkpoint, DbError> {
        check_format_version(snapshot.format_version)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let branch = active_branch(&tx)?;
        let head = reject_tick_before_head(&tx, branch, tick)?;
        write_world(&tx, snapshot)?;
        let checkpoint = insert_checkpoint(&tx, branch, snapshot, tick, head.last_op_id)?;
        if let Some(first) = first_lost_tick.filter(|&first| first < tick) {
            tx.execute(
                "INSERT INTO history_gaps (checkpoint_id, first_lost_tick) VALUES (?1, ?2)",
                params![
                    to_sql_int(checkpoint.id, "checkpoint id")?,
                    to_sql_int(first, "tick")?
                ],
            )?;
        }
        tx.commit()?;
        Ok(checkpoint)
    }

    /// The newest checkpoint, or `None` if no world was ever saved.
    ///
    /// # Errors
    ///
    /// Returns an error if a stored number is out of range or SQLite fails.
    pub fn latest_checkpoint(&self) -> Result<Option<Checkpoint>, DbError> {
        read_latest_checkpoint(&self.conn, active_branch(&self.conn)?)
    }

    /// Every fact logged after the op with id `op_id`, in log order, without the commands.
    /// `facts_after(0)` is every fact in the log.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidOpLog`] naming the first row that is malformed (an unknown
    /// kind, a payload this build cannot decode, numbers out of range).
    pub fn facts_after(&self, op_id: u64) -> Result<Vec<LoggedFact>, DbError> {
        read_facts_after(&self.conn, active_branch(&self.conn)?, op_id)
    }

    /// Every command logged after the op with id `op_id`, in log order, without the facts.
    /// `commands_after(0)` is every command in the log.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidOpLog`] naming the first row that is malformed (an unknown
    /// kind, a payload this build cannot decode, numbers out of range).
    pub fn commands_after(&self, op_id: u64) -> Result<Vec<LoggedCommand>, DbError> {
        let branch = active_branch(&self.conn)?;
        Ok(
            read_ops(&self.conn, branch, op_id, OpFilter::Commands, None)?
                .into_iter()
                .filter_map(|op| match op {
                    LoggedOp::Command(command) => Some(command),
                    LoggedOp::Fact(_) => None,
                })
                .collect(),
        )
    }

    /// Every command and fact logged after the op with id `op_id`, in log order.
    /// `ops_after(0)` is the whole log.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::InvalidOpLog`] naming the first row that is malformed (an unknown
    /// kind, a payload this build cannot decode, numbers out of range).
    pub fn ops_after(&self, op_id: u64) -> Result<Vec<LoggedOp>, DbError> {
        read_ops(
            &self.conn,
            active_branch(&self.conn)?,
            op_id,
            OpFilter::All,
            None,
        )
    }

    /// The newest checkpoint with its world and the facts logged after it, or `None` for a
    /// database that has neither.
    ///
    /// Everything is read in one transaction, so a tick batch committing concurrently is
    /// either fully included or not at all.
    ///
    /// # Errors
    ///
    /// Everything [`WorldDb::load_world`] and [`WorldDb::facts_after`] report, and
    /// [`DbError::InvalidOpLog`] if facts are logged but no checkpoint was ever saved, or a
    /// world is stored without a checkpoint.
    pub fn load_recovery(&self) -> Result<Option<Recovery>, DbError> {
        Ok(self
            .load_from_checkpoint(read_facts_after)?
            .map(|loaded| Recovery {
                checkpoint: loaded.checkpoint,
                snapshot: loaded.snapshot,
                facts: loaded.after,
                tick: loaded.tick,
            }))
    }

    /// The newest checkpoint with its world and every command and fact logged after it, or
    /// `None` for a database that has neither. This is what re-running the logged commands
    /// needs (RFC-0008 invariant 2); recovery only needs [`WorldDb::load_recovery`].
    ///
    /// Everything is read in one transaction, like [`WorldDb::load_recovery`].
    ///
    /// # Errors
    ///
    /// The same as [`WorldDb::load_recovery`], with [`WorldDb::ops_after`] in place of
    /// [`WorldDb::facts_after`].
    pub fn load_replay(&self) -> Result<Option<ReplaySource>, DbError> {
        Ok(self
            .load_from_checkpoint(|conn, branch, op_id| {
                read_ops(conn, branch, op_id, OpFilter::All, None)
            })?
            .map(|loaded| ReplaySource {
                checkpoint: loaded.checkpoint,
                snapshot: loaded.snapshot,
                ops: loaded.after,
            }))
    }

    /// Reads the newest checkpoint, its world, what `read_after` returns for the ops after it
    /// and the newest tick recorded, in one transaction.
    fn load_from_checkpoint<T>(
        &self,
        read_after: impl FnOnce(&Connection, i64, u64) -> Result<Vec<T>, DbError>,
    ) -> Result<Option<FromCheckpoint<T>>, DbError> {
        let tx = self.conn.unchecked_transaction()?;
        let branch = active_branch(&tx)?;
        let snapshot = read_world(&tx)?;
        let checkpoint = read_latest_checkpoint(&tx, branch)?;
        let loaded = match (snapshot, checkpoint) {
            (None, None) => {
                let head = read_head(&tx, branch)?;
                if head.last_op_id != 0 {
                    return Err(DbError::InvalidOpLog(
                        "facts are logged but no checkpoint was ever saved".to_string(),
                    ));
                }
                None
            }
            (Some(snapshot), Some(checkpoint)) => {
                let after = read_after(&tx, branch, checkpoint.last_op_id)?;
                let tick = read_head(&tx, branch)?.tick;
                Some(FromCheckpoint {
                    checkpoint,
                    snapshot,
                    after,
                    tick,
                })
            }
            (Some(_), None) => {
                return Err(DbError::InvalidOpLog(
                    "a world is saved but no checkpoint records it".to_string(),
                ));
            }
            (None, Some(checkpoint)) => {
                return Err(DbError::InvalidOpLog(format!(
                    "checkpoint {} has no saved world",
                    checkpoint.id
                )));
            }
        };
        tx.commit()?;
        Ok(loaded)
    }
}

/// Records the checkpoint written by [`WorldDb::save_world`], at the tick the log has reached.
pub(crate) fn checkpoint_at_head(
    conn: &Connection,
    snapshot: &WorldSnapshot,
) -> Result<Checkpoint, DbError> {
    let branch = active_branch(conn)?;
    let head = read_head(conn, branch)?;
    insert_checkpoint(conn, branch, snapshot, head.tick, head.last_op_id)
}

/// Records a checkpoint of `snapshot` and keeps a copy of it, so the world can later be
/// rebuilt from this checkpoint even after newer saves replace the world tables.
pub(crate) fn insert_checkpoint(
    conn: &Connection,
    branch: i64,
    snapshot: &WorldSnapshot,
    tick: u64,
    last_op_id: u64,
) -> Result<Checkpoint, DbError> {
    conn.execute(
        "INSERT INTO checkpoints (branch, tick, last_op_id, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            branch,
            to_sql_int(tick, "tick")?,
            to_sql_int(last_op_id, "last_op_id")?,
            crate::now_unix(),
        ],
    )?;
    let checkpoint = Checkpoint {
        id: from_sql_int(conn.last_insert_rowid(), "checkpoints.id")?,
        tick,
        last_op_id,
    };
    write_checkpoint_world(conn, checkpoint.id, snapshot)?;
    Ok(checkpoint)
}

/// Fails unless `tick` is at or after every fact and checkpoint already recorded.
fn reject_tick_before_head(conn: &Connection, branch: i64, tick: u64) -> Result<LogHead, DbError> {
    let head = read_head(conn, branch)?;
    if tick < head.tick {
        return Err(DbError::InvalidOpLog(format!(
            "tick {tick} is older than tick {} already recorded",
            head.tick
        )));
    }
    Ok(head)
}

/// The first free `seq` of a tick, found through `UNIQUE (branch, tick, seq)`.
pub(crate) const NEXT_SEQ_SQL: &str =
    "SELECT COALESCE(MAX(seq) + 1, 0) FROM ops WHERE branch = ?1 AND tick = ?2";

/// Reads [`read_head`]'s four maxima. Each one is the last entry of an index on `(branch, x)`
/// (schema v8), so its cost does not grow with the log: every tick batch runs it.
pub(crate) const HEAD_SQL: &str = "SELECT \
    (SELECT COALESCE(MAX(id), 0) FROM ops WHERE branch = ?1), \
    (SELECT COALESCE(MAX(last_op_id), 0) FROM checkpoints WHERE branch = ?1), \
    (SELECT COALESCE(MAX(tick), 0) FROM ops WHERE branch = ?1), \
    (SELECT COALESCE(MAX(tick), 0) FROM checkpoints WHERE branch = ?1)";

/// The newest op and tick of `branch`.
///
/// A branch forked by rewind starts with a checkpoint whose `last_op_id` is an op of its parent,
/// so the newest op of a branch is the newer of its own newest op and that.
pub(crate) fn read_head(conn: &Connection, branch: i64) -> Result<LogHead, DbError> {
    let (op_id, checkpoint_op_id, op_tick, checkpoint_tick): (i64, i64, i64, i64) =
        conn.prepare_cached(HEAD_SQL)?.query_row([branch], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
    Ok(LogHead {
        last_op_id: from_sql_int(op_id.max(checkpoint_op_id), "ops.id")?,
        tick: from_sql_int(op_tick.max(checkpoint_tick), "tick")?,
    })
}

pub(crate) fn read_latest_checkpoint(
    conn: &Connection,
    branch: i64,
) -> Result<Option<Checkpoint>, DbError> {
    let row: Option<(i64, i64, i64)> = conn
        .query_row(
            "SELECT id, tick, last_op_id FROM checkpoints WHERE branch = ?1 \
             ORDER BY id DESC LIMIT 1",
            [branch],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    row.map(|(id, tick, last_op_id)| {
        Ok(Checkpoint {
            id: from_sql_int(id, "checkpoints.id")?,
            tick: from_sql_int(tick, "checkpoints.tick")?,
            last_op_id: from_sql_int(last_op_id, "checkpoints.last_op_id")?,
        })
    })
    .transpose()
}

fn read_facts_after(
    conn: &Connection,
    branch: i64,
    op_id: u64,
) -> Result<Vec<LoggedFact>, DbError> {
    read_facts_through(conn, branch, op_id, None)
}

/// Every fact of `branch` after the op with id `op_id`, in log order, up to and including the
/// facts of tick `through_tick` when one is given.
pub(crate) fn read_facts_through(
    conn: &Connection,
    branch: i64,
    op_id: u64,
    through_tick: Option<u64>,
) -> Result<Vec<LoggedFact>, DbError> {
    Ok(
        read_ops(conn, branch, op_id, OpFilter::Facts, through_tick)?
            .into_iter()
            .filter_map(|op| match op {
                LoggedOp::Fact(fact) => Some(fact),
                LoggedOp::Command(_) => None,
            })
            .collect(),
    )
}

/// Every command and fact of `branch` after the op with id `op_id`, in log order.
pub(crate) fn read_all_ops(
    conn: &Connection,
    branch: i64,
    op_id: u64,
) -> Result<Vec<LoggedOp>, DbError> {
    read_ops(conn, branch, op_id, OpFilter::All, None)
}

/// Which `ops` rows [`read_ops`] returns.
#[derive(Debug, Clone, Copy)]
enum OpFilter {
    Facts,
    Commands,
    All,
}

impl OpFilter {
    /// The inclusive range of `ops.kind` codes the filter keeps.
    const fn kinds(self) -> (i64, i64) {
        match self {
            Self::Facts => (i64::MIN, FIRST_COMMAND_KIND - 1),
            Self::Commands => (FIRST_COMMAND_KIND, i64::MAX),
            Self::All => (i64::MIN, i64::MAX),
        }
    }
}

/// Every row of `branch` after the op with id `op_id` that `filter` keeps, decoded, in log
/// order. With `through_tick`, rows of later ticks are left out.
fn read_ops(
    conn: &Connection,
    branch: i64,
    op_id: u64,
    filter: OpFilter,
    through_tick: Option<u64>,
) -> Result<Vec<LoggedOp>, DbError> {
    let (min_kind, max_kind) = filter.kinds();
    let max_tick = through_tick.map_or(Ok(i64::MAX), |tick| to_sql_int(tick, "tick"))?;
    let mut stmt = conn.prepare(
        "SELECT id, tick, seq, kind, payload, cause FROM ops \
         WHERE branch = ?1 AND id > ?2 AND kind BETWEEN ?3 AND ?4 AND tick <= ?5 ORDER BY id",
    )?;
    let mut rows = stmt.query(params![
        branch,
        to_sql_int(op_id, "op id")?,
        min_kind,
        max_kind,
        max_tick
    ])?;
    let mut ops = Vec::new();
    while let Some(row) = rows.next()? {
        let raw_id: i64 = row.get(0)?;
        let context = OpContext(raw_id);
        let id = from_sql_int(raw_id, "ops.id")?;
        let (tick, seq) = read_position(row, context)?;
        let kind: i64 = row.get(3)?;
        let payload: Vec<u8> = row.get(4)?;
        ops.push(if kind >= FIRST_COMMAND_KIND {
            LoggedOp::Command(LoggedCommand {
                id,
                tick,
                seq,
                record: decode_command(kind, &payload, context)?,
            })
        } else {
            let cause: Option<i64> = row.get(5)?;
            LoggedOp::Fact(LoggedFact {
                id,
                tick,
                seq,
                cause: cause.map(|c| from_sql_int(c, "ops.cause")).transpose()?,
                fact: decode_fact(kind, &payload, context)?,
            })
        });
    }
    Ok(ops)
}

/// Reads the `tick` (column 1) and `seq` (column 2) of an `ops` row.
fn read_position(row: &rusqlite::Row<'_>, context: OpContext) -> Result<(u64, u32), DbError> {
    let tick: i64 = row.get(1)?;
    let seq: i64 = row.get(2)?;
    Ok((
        from_sql_int(tick, "ops.tick")?,
        u32::try_from(seq)
            .map_err(|_| context.error(format_args!("seq {seq} is outside the u32 range")))?,
    ))
}

/// One `ops` row ready to insert.
struct Row {
    kind: i64,
    payload: Vec<u8>,
    /// Whether the row is a fact caused by the command written just before it.
    caused: bool,
}

impl Row {
    fn fact(fact: &Fact, caused: bool) -> Result<Self, DbError> {
        Ok(Self {
            kind: OpKind::of(fact).code(),
            payload: encode_fact(fact)?,
            caused,
        })
    }

    fn command(record: &CommandRecord) -> Result<Self, DbError> {
        Ok(Self {
            kind: CommandKind::of(&record.command).code(),
            payload: encode_command(record)?,
            caused: false,
        })
    }
}

/// Names one `ops` row in error messages.
#[derive(Debug, Clone, Copy)]
struct OpContext(i64);

impl OpContext {
    fn error(self, reason: impl fmt::Display) -> DbError {
        DbError::InvalidOpLog(format!("{self}: {reason}"))
    }

    /// Converts an error raised by the shared snapshot decoders into one naming this row.
    fn wrap(self, err: DbError) -> DbError {
        match err {
            DbError::InvalidSnapshot(reason) => self.error(reason),
            other => other,
        }
    }
}

impl fmt::Display for OpContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "op {}", self.0)
    }
}

/// The JSON payload of `fact`, as stored in `ops.payload`.
fn encode_fact(fact: &Fact) -> Result<Vec<u8>, DbError> {
    let json = match fact {
        Fact::Spawn {
            serial,
            mobile,
            prefab,
        } => serde_json::to_vec(&SpawnJson {
            serial: serial.to_string(),
            mobile: *mobile,
            prefab: prefab.clone(),
        }),
        Fact::SpawnSocial { serial, prefab } => serde_json::to_vec(&SpawnSocialJson {
            serial: serial.to_string(),
            prefab: prefab.clone(),
        }),
        Fact::Despawn { serial } | Fact::ReserveSerial { serial } => {
            serde_json::to_vec(&SerialJson {
                serial: serial.to_string(),
            })
        }
        Fact::SetComponent { serial, component } => serde_json::to_vec(&SetComponentJson {
            serial: serial.to_string(),
            type_name: component.type_name().to_string(),
            data: serde_json::from_str(&encode_component(component)?)?,
        }),
        Fact::RemoveComponent { serial, kind } => serde_json::to_vec(&RemoveComponentJson {
            serial: serial.to_string(),
            type_name: kind.as_str().to_string(),
        }),
        Fact::AddRelation(relation) => serde_json::to_vec(&RelationJson::of(relation)?),
        Fact::RemoveRelation(relation) => serde_json::to_vec(&RelationJson::of_removal(relation)),
        Fact::DefineFaction { name } => serde_json::to_vec(&FactionJson { name: name.clone() }),
        Fact::DefinePrefab { name, components } => serde_json::to_vec(&DefinePrefabJson {
            name: name.clone(),
            components: serde_json::from_str(&encode_components(components, name)?)?,
        }),
    };
    json.map_err(DbError::from)
}

/// Rebuilds the fact stored with `kind` and `payload`.
fn decode_fact(kind: i64, payload: &[u8], context: OpContext) -> Result<Fact, DbError> {
    let kind = OpKind::from_code(kind)
        .ok_or_else(|| context.error(format_args!("unknown op kind {kind}")))?;
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    Ok(match kind {
        OpKind::Spawn => {
            let json: SpawnJson = parse_payload(payload, context)?;
            Fact::Spawn {
                serial: serial(&json.serial)?,
                mobile: json.mobile,
                prefab: json.prefab,
            }
        }
        OpKind::SpawnSocial => {
            let json: SpawnSocialJson = parse_payload(payload, context)?;
            Fact::SpawnSocial {
                serial: serial(&json.serial)?,
                prefab: json.prefab,
            }
        }
        OpKind::Despawn => {
            let json: SerialJson = parse_payload(payload, context)?;
            Fact::Despawn {
                serial: serial(&json.serial)?,
            }
        }
        OpKind::SetComponent => {
            let json: SetComponentJson = parse_payload(payload, context)?;
            let data = serde_json::to_string(&json.data)?;
            Fact::SetComponent {
                serial: serial(&json.serial)?,
                component: decode_component(&json.type_name, &data, &context.to_string())
                    .map_err(|err| context.wrap(err))?,
            }
        }
        OpKind::RemoveComponent => {
            let json: RemoveComponentJson = parse_payload(payload, context)?;
            Fact::RemoveComponent {
                serial: serial(&json.serial)?,
                kind: ComponentKind::parse(&json.type_name).ok_or_else(|| {
                    context.error(format_args!("unknown component type {:?}", json.type_name))
                })?,
            }
        }
        OpKind::AddRelation => Fact::AddRelation(decode_relation(payload, true, context)?),
        OpKind::RemoveRelation => Fact::RemoveRelation(decode_relation(payload, false, context)?),
        OpKind::DefineFaction => {
            let json: FactionJson = parse_payload(payload, context)?;
            Fact::DefineFaction { name: json.name }
        }
        OpKind::ReserveSerial => {
            let json: SerialJson = parse_payload(payload, context)?;
            Fact::ReserveSerial {
                serial: serial(&json.serial)?,
            }
        }
        OpKind::DefinePrefab => {
            let json: DefinePrefabJson = parse_payload(payload, context)?;
            let components = serde_json::to_string(&json.components)?;
            Fact::DefinePrefab {
                components: decode_components(&components, &context.to_string())
                    .map_err(|err| context.wrap(err))?,
                name: json.name,
            }
        }
    })
}

fn decode_relation(
    payload: &[u8],
    require_data: bool,
    context: OpContext,
) -> Result<SnapshotRelation, DbError> {
    let json: RelationJson = parse_payload(payload, context)?;
    json.into_relation(require_data, &context.to_string())
        .map_err(|err| context.wrap(err))
}

fn parse_payload<J: DeserializeOwned>(payload: &[u8], context: OpContext) -> Result<J, DbError> {
    // As for components: serde would also accept a positional array, which is never written.
    if payload.trim_ascii_start().first() != Some(&b'{') {
        return Err(context.error("malformed payload (expected a JSON object)"));
    }
    serde_json::from_slice(payload)
        .map_err(|err| context.error(format_args!("malformed payload ({err})")))
}

/// The JSON payload of a command record, as stored in `ops.payload`.
fn encode_command(record: &CommandRecord) -> Result<Vec<u8>, DbError> {
    let result = match record.result {
        Ok(()) => RESULT_OK.to_string(),
        Err(rejection) => rejection.as_str().to_string(),
    };
    let json = match &record.command {
        GameCommand::EnterWorld { name } => serde_json::to_vec(&EnterWorldJson {
            name: name.clone(),
            result,
        }),
        GameCommand::LeaveWorld { mobile } => serde_json::to_vec(&LeaveWorldJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Move {
            mobile,
            direction,
            running,
        } => serde_json::to_vec(&MoveJson {
            mobile: mobile.to_string(),
            direction: *direction as u8,
            running: *running,
            result,
        }),
        GameCommand::SetWarMode { mobile, war_mode } => serde_json::to_vec(&SetWarModeJson {
            mobile: mobile.to_string(),
            war_mode: *war_mode,
            result,
        }),
        GameCommand::Attack { mobile, target } => serde_json::to_vec(&AttackJson {
            mobile: mobile.to_string(),
            target: target.map(|target| target.to_string()),
            result,
        }),
        GameCommand::Strike {
            attacker,
            defender,
            damage,
        } => serde_json::to_vec(&StrikeJson {
            attacker: attacker.to_string(),
            defender: defender.to_string(),
            damage: *damage,
            result,
        }),
        GameCommand::Resurrect { mobile } => serde_json::to_vec(&ResurrectJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Teleport { mobile, facet, to } => serde_json::to_vec(&TeleportJson {
            mobile: mobile.to_string(),
            facet: facet.id(),
            to: (*to).into(),
            result,
        }),
        GameCommand::SpawnItemIn {
            item_type,
            container,
            at,
            amount,
            hue,
        } => serde_json::to_vec(&SpawnItemInJson {
            item_type: item_type.clone(),
            container: container.to_string(),
            at: (*at).into(),
            amount: *amount,
            hue: *hue,
            result,
        }),
        GameCommand::DecayCorpse { item } => serde_json::to_vec(&DecayCorpseJson {
            item: item.to_string(),
            result,
        }),
        GameCommand::CountMurder { murderer, victim } => serde_json::to_vec(&CountMurderJson {
            murderer: murderer.to_string(),
            victim: victim.to_string(),
            result,
        }),
        GameCommand::DespawnCreature { mobile } => serde_json::to_vec(&DespawnCreatureJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Tame { tamer, creature } => serde_json::to_vec(&TameJson {
            tamer: tamer.to_string(),
            creature: creature.to_string(),
            result,
        }),
        GameCommand::OrderPet { master, pet, order } => serde_json::to_vec(&OrderPetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            order: order.as_str().to_string(),
            target: order.target().map(|target| target.to_string()),
            result,
        }),
        GameCommand::ReleasePet { master, pet } => serde_json::to_vec(&ReleasePetJson {
            master: master.to_string(),
            pet: pet.to_string(),
            result,
        }),
        GameCommand::Mount { rider, mount } => serde_json::to_vec(&MountJson {
            rider: rider.to_string(),
            mount: mount.to_string(),
            result,
        }),
        GameCommand::Dismount { rider } => serde_json::to_vec(&DismountJson {
            rider: rider.to_string(),
            result,
        }),
        GameCommand::Poison {
            actor,
            mobile,
            level,
        } => serde_json::to_vec(&PoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            level: *level,
            result,
        }),
        GameCommand::PoisonDamage { mobile, damage } => serde_json::to_vec(&PoisonDamageJson {
            mobile: mobile.to_string(),
            damage: *damage,
            result,
        }),
        GameCommand::CurePoison { actor, mobile } => serde_json::to_vec(&CurePoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::Regenerate {
            mobile,
            hits,
            stam,
            mana,
        } => serde_json::to_vec(&RegenerateJson {
            mobile: mobile.to_string(),
            hits: *hits,
            stam: *stam,
            mana: *mana,
            result,
        }),
        GameCommand::Buy {
            buyer,
            vendor,
            paid,
            into,
            wares,
        } => serde_json::to_vec(&BuyJson {
            buyer: buyer.to_string(),
            vendor: vendor.to_string(),
            paid: paid
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            into: into.to_string(),
            wares: wares
                .iter()
                .map(|ware| NewStackJson {
                    item_type: ware.item_type.clone(),
                    amount: ware.amount,
                    at: ware.at.into(),
                })
                .collect(),
            result,
        }),
        GameCommand::Gather {
            mobile,
            item_type,
            amount,
            into,
            joins,
            at,
        } => serde_json::to_vec(&GatherJson {
            mobile: mobile.to_string(),
            item_type: item_type.clone(),
            amount: *amount,
            into: into.to_string(),
            joins: joins.map(|stack| stack.to_string()),
            at: (*at).into(),
            result,
        }),
        GameCommand::Sell {
            seller,
            vendor,
            sold,
            into,
            paid,
        } => serde_json::to_vec(&SellJson {
            seller: seller.to_string(),
            vendor: vendor.to_string(),
            sold: sold
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            into: into.to_string(),
            paid: paid
                .iter()
                .map(|stack| NewStackJson {
                    item_type: stack.item_type.clone(),
                    amount: stack.amount,
                    at: stack.at.into(),
                })
                .collect(),
            result,
        }),
        GameCommand::Trade { first, second } => serde_json::to_vec(&TradeJson {
            first: first.into(),
            second: second.into(),
            result,
        }),
        GameCommand::Craft { mobile, used, made } => serde_json::to_vec(&CraftJson {
            mobile: mobile.to_string(),
            used: used
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            made: made.as_ref().map(|made| ItemMadeJson {
                item_type: made.item_type.clone(),
                amount: made.amount,
                into: made.into.to_string(),
                joins: made.joins.map(|stack| stack.to_string()),
                at: made.at.into(),
            }),
            result,
        }),
        GameCommand::Tire { mobile, stam } => serde_json::to_vec(&TireJson {
            mobile: mobile.to_string(),
            stam: *stam,
            result,
        }),
        GameCommand::CreateCharacter {
            account,
            slot,
            name,
            look,
        } => serde_json::to_vec(&CreateCharacterJson {
            account: *account,
            slot: *slot,
            name: name.clone(),
            look: look.as_ref().map(CharacterLookJson::from),
            result,
        }),
        GameCommand::SetSkillLock {
            mobile,
            skill,
            lock,
        } => serde_json::to_vec(&SetSkillLockJson {
            mobile: mobile.to_string(),
            skill: *skill,
            lock: lock.to_wire(),
            result,
        }),
        GameCommand::SpawnCreature {
            name,
            body,
            hue,
            facet,
            at,
            home,
            range,
            temper,
            stats,
        } => serde_json::to_vec(&SpawnCreatureJson {
            name: name.clone(),
            body: *body,
            hue: *hue,
            facet: facet.id(),
            at: (*at).into(),
            home: (*home).into(),
            range: *range,
            temper: temper_json(*temper),
            stats: stats.as_ref().map(CreatureStatsJson::from),
            result,
        }),
        GameCommand::SpawnNpc {
            name,
            body,
            hue,
            facet,
            at,
            home,
            range,
            outfit,
        } => serde_json::to_vec(&SpawnNpcJson {
            name: name.clone(),
            body: *body,
            hue: *hue,
            facet: facet.id(),
            at: (*at).into(),
            home: (*home).into(),
            range: *range,
            outfit: outfit
                .iter()
                .map(|worn| WornLookJson {
                    layer: worn.layer.to_wire(),
                    graphic: worn.graphic,
                    hue: worn.hue,
                })
                .collect(),
            result,
        }),
        GameCommand::DefineItemType {
            item_type,
            name,
            graphic,
            hue,
            weight,
        } => serde_json::to_vec(&DefineItemTypeJson {
            item_type: item_type.clone(),
            name: name.clone(),
            graphic: *graphic,
            hue: *hue,
            weight: *weight,
            result,
        }),
        GameCommand::SpawnItem {
            item_type,
            facet,
            at,
            amount,
            hue,
        } => serde_json::to_vec(&SpawnItemJson {
            item_type: item_type.clone(),
            facet: facet.id(),
            at: (*at).into(),
            amount: *amount,
            hue: *hue,
            result,
        }),
        GameCommand::GiveWornItem {
            mobile,
            layer,
            graphic,
            hue,
        } => serde_json::to_vec(&GiveWornItemJson {
            mobile: mobile.to_string(),
            layer: layer.to_wire(),
            graphic: *graphic,
            hue: *hue,
            result,
        }),
        // Same payload shape as `LeaveWorld`: a mobile and a result.
        GameCommand::LogIn { mobile }
        | GameCommand::LogOut { mobile }
        | GameCommand::DeleteCharacter { mobile }
        | GameCommand::ReturnHeldItem { mobile } => serde_json::to_vec(&LeaveWorldJson {
            mobile: mobile.to_string(),
            result,
        }),
        GameCommand::SpawnMirrorSpirit {
            name,
            body,
            material_facet,
            mirror_facet,
            at,
            phase_hue,
            anchor_strength,
        } => serde_json::to_vec(&SpawnMirrorSpiritJson {
            name: name.clone(),
            body: *body,
            material_facet: material_facet.id(),
            mirror_facet: mirror_facet.id(),
            at: (*at).into(),
            phase_hue: *phase_hue,
            anchor_strength: *anchor_strength,
            result,
        }),
        GameCommand::EntangleEntities { a, b } | GameCommand::SeverEntanglement { a, b } => {
            serde_json::to_vec(&EntanglePairJson {
                a: a.to_string(),
                b: b.to_string(),
                result,
            })
        }
        GameCommand::PerturbMirror {
            anchor,
            intensity,
            reason,
        } => serde_json::to_vec(&PerturbMirrorJson {
            anchor: anchor.to_string(),
            intensity: *intensity,
            reason: reason.clone(),
            result,
        }),
        GameCommand::GainSkill {
            mobile,
            skill,
            amount,
            lower,
        } => serde_json::to_vec(&GainSkillJson {
            mobile: mobile.to_string(),
            skill: *skill,
            amount: *amount,
            lower: *lower,
            result,
        }),
        GameCommand::SetStatLock { mobile, stat, lock } => serde_json::to_vec(&SetStatLockJson {
            mobile: mobile.to_string(),
            stat: stat.to_wire(),
            lock: lock.to_wire(),
            result,
        }),
        GameCommand::GainStat {
            mobile,
            stat,
            atrophy,
        } => serde_json::to_vec(&GainStatJson {
            mobile: mobile.to_string(),
            stat: stat.to_wire(),
            atrophy: *atrophy,
            result,
        }),
        GameCommand::ConsumeItem { mobile, item } => serde_json::to_vec(&ConsumeItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            result,
        }),
        GameCommand::Restore {
            actor,
            patient,
            hits,
            stam,
            mana,
        } => serde_json::to_vec(&RestoreJson {
            actor: actor.to_string(),
            patient: patient.to_string(),
            hits: *hits,
            stam: *stam,
            mana: *mana,
            result,
        }),
        GameCommand::Eat {
            mobile,
            item,
            fill,
            stam,
        } => serde_json::to_vec(&EatJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            fill: *fill,
            stam: *stam,
            result,
        }),
        GameCommand::GrowHungry { mobile } | GameCommand::Reveal { mobile } => {
            serde_json::to_vec(&GrowHungryJson {
                mobile: mobile.to_string(),
                result,
            })
        }
        GameCommand::Hide {
            mobile,
            stealth_steps,
        } => serde_json::to_vec(&HideJson {
            mobile: mobile.to_string(),
            stealth_steps: *stealth_steps,
            result,
        }),
        GameCommand::StepMirrorPhase { decay } => serde_json::to_vec(&StepMirrorPhaseJson {
            decay: *decay,
            result,
        }),
        GameCommand::ApplyStimulus {
            facet,
            at,
            radius,
            target,
            kind,
            intensity,
            tick,
        } => serde_json::to_vec(&ApplyStimulusJson {
            facet: facet.id(),
            at: (*at).into(),
            radius: *radius,
            target: target.map(|s| s.to_string()),
            kind: kind.as_str().to_string(),
            intensity: *intensity,
            tick: *tick,
            result,
        }),
        GameCommand::StepChemistryTick { tick } => serde_json::to_vec(&StepChemistryTickJson {
            tick: *tick,
            result,
        }),
        GameCommand::PlaceTerrainMark {
            facet,
            at,
            mark_kind,
            intensity,
            created_tick,
            decay_ticks,
        } => serde_json::to_vec(&PlaceTerrainMarkJson {
            facet: facet.id(),
            at: (*at).into(),
            mark_kind: mark_kind_name(*mark_kind).to_string(),
            intensity: *intensity,
            created_tick: *created_tick,
            decay_ticks: *decay_ticks,
            result,
        }),
        GameCommand::DefineMaterialPrefab {
            name,
            display_name,
            graphic,
            hue,
            weight,
            props,
        } => serde_json::to_vec(&DefineMaterialPrefabJson {
            name: name.clone(),
            display_name: display_name.clone(),
            graphic: *graphic,
            hue: *hue,
            weight: *weight,
            props: MaterialPropsJson::from(props),
            result,
        }),
        GameCommand::SpawnCollective { name, kind } => serde_json::to_vec(&SpawnCollectiveJson {
            name: name.clone(),
            kind: kind.clone(),
            result,
        }),
        GameCommand::SpawnCrisis {
            name,
            facet,
            center,
            radius,
            intensity,
            stage,
        } => serde_json::to_vec(&SpawnCrisisJson {
            name: name.clone(),
            facet: facet.map(Facet::id),
            center: (*center).into(),
            radius: *radius,
            intensity: *intensity,
            stage: crisis_stage_storage_name(*stage).to_string(),
            result,
        }),
        GameCommand::SetSocialRelation {
            subject,
            target,
            relation,
        } => {
            let (rel_name, score, amount, role) = match relation {
                SocialRelation::Knows => ("Knows", None, None, None),
                SocialRelation::Opinion(s) => ("Opinion", Some(*s), None, None),
                SocialRelation::Owes(a) => ("Owes", None, Some(*a), None),
                SocialRelation::TradesWith => ("TradesWith", None, None, None),
                SocialRelation::CollectiveMember(r) => (
                    "CollectiveMember",
                    None,
                    None,
                    Some(collective_role_storage_name(*r).to_string()),
                ),
                SocialRelation::HostileTo => ("HostileTo", None, None, None),
                SocialRelation::AlliedWith => ("AlliedWith", None, None, None),
            };
            serde_json::to_vec(&SetSocialRelationJson {
                subject: subject.to_string(),
                target: target.to_string(),
                relation: rel_name.to_string(),
                score,
                amount,
                role,
                result,
            })
        }
        GameCommand::RemoveSocialRelation {
            subject,
            target,
            kind,
        } => serde_json::to_vec(&RemoveSocialRelationJson {
            subject: subject.to_string(),
            target: target.to_string(),
            relation: kind.as_str().to_string(),
            result,
        }),
        GameCommand::SetCrisisStage {
            crisis,
            stage,
            intensity,
        } => serde_json::to_vec(&SetCrisisStageJson {
            crisis: crisis.to_string(),
            stage: crisis_stage_storage_name(*stage).to_string(),
            intensity: *intensity,
            result,
        }),
        GameCommand::RecomputeCollectiveAggregates { collective } => {
            serde_json::to_vec(&RecomputeCollectiveAggregatesJson {
                collective: collective.to_string(),
                result,
            })
        }
        GameCommand::AssignMind {
            mobile,
            tier,
            budget,
            plan_due_tick,
        } => serde_json::to_vec(&AssignMindJson {
            mobile: mobile.to_string(),
            tier: mind_tier_storage_name(*tier).to_string(),
            budget: *budget,
            plan_due_tick: *plan_due_tick,
            result,
        }),
        GameCommand::SetMindTier {
            mobile,
            new_tier,
            reason,
            diegetic_signifier,
        } => serde_json::to_vec(&SetMindTierJson {
            mobile: mobile.to_string(),
            new_tier: mind_tier_storage_name(*new_tier).to_string(),
            reason: reason.clone(),
            diegetic_signifier: diegetic_signifier.clone(),
            result,
        }),
        GameCommand::MindAct {
            mobile,
            based_on_tick,
            action,
            cause,
        } => {
            let action = match action {
                MindAction::AdjustOpinion { target, delta } => MindActionJson::AdjustOpinion {
                    target: target.to_string(),
                    delta: *delta,
                },
                MindAction::SetTrade { target } => MindActionJson::SetTrade {
                    target: target.to_string(),
                },
                MindAction::AdvanceCrisis { crisis, stage } => MindActionJson::AdvanceCrisis {
                    crisis: crisis.to_string(),
                    stage: crisis_stage_storage_name(*stage).to_string(),
                },
                MindAction::Proclaim { text } => MindActionJson::Proclaim { text: text.clone() },
                MindAction::AdjustRenown { target, delta } => MindActionJson::AdjustRenown {
                    target: target.to_string(),
                    delta: *delta,
                },
                MindAction::StepToward { direction, running } => MindActionJson::StepToward {
                    direction: *direction as u8,
                    running: *running,
                },
            };
            let cause = CausalRecordJson {
                provider: cause.provider.clone(),
                release: cause.release.clone(),
                question: cause.question.clone(),
                digest_hash: cause.digest_hash,
                distribution: cause
                    .distribution
                    .iter()
                    .map(|(label, bps)| DistributionEntryJson {
                        label: label.clone(),
                        bps: *bps,
                    })
                    .collect(),
                summary: cause.summary.clone(),
                diegetic_signifier: cause.diegetic_signifier.clone(),
            };
            serde_json::to_vec(&MindActJson {
                mobile: mobile.to_string(),
                based_on_tick: *based_on_tick,
                action,
                cause,
                result,
            })
        }
        GameCommand::RecordChronicle {
            chronicler,
            facet,
            at,
            title,
            body,
            source_op_id,
        } => serde_json::to_vec(&RecordChronicleJson {
            chronicler: chronicler.to_string(),
            facet: facet.id(),
            at: (*at).into(),
            title: title.clone(),
            body: body.clone(),
            source_op_id: *source_op_id,
            result,
        }),
        GameCommand::LiftItem {
            mobile,
            item,
            amount,
        } => serde_json::to_vec(&LiftItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            amount: *amount,
            result,
        }),
        GameCommand::DropItem {
            mobile,
            item,
            target,
        } => serde_json::to_vec(&DropItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            target: match *target {
                DropTarget::Ground { facet, pos } => DropTargetJson::Ground {
                    facet: facet.id(),
                    pos: pos.into(),
                },
                DropTarget::Container { container, pos } => DropTargetJson::Container {
                    container: container.to_string(),
                    pos: pos.map(Into::into),
                },
                DropTarget::Stack { stack } => DropTargetJson::Stack {
                    stack: stack.to_string(),
                },
            },
            result,
        }),
        GameCommand::EquipItem {
            mobile,
            item,
            wearer,
            layer,
        } => serde_json::to_vec(&EquipItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            wearer: wearer.to_string(),
            layer: layer.to_wire(),
            result,
        }),
        GameCommand::IssueDocument {
            issuer,
            prefab,
            name,
            subject,
            beneficiary,
            obligation_amount,
            claim_label,
            placement,
        } => serde_json::to_vec(&IssueDocumentJson {
            issuer: issuer.to_string(),
            prefab: prefab.clone(),
            name: name.clone(),
            subject: subject.to_string(),
            beneficiary: beneficiary.to_string(),
            obligation_amount: *obligation_amount,
            claim_label: claim_label.clone(),
            placement: DocumentPlacementJson::from_domain(*placement),
            result,
        }),
        GameCommand::SealDocument { issuer, document } => serde_json::to_vec(&DocumentActorJson {
            actor: issuer.to_string(),
            document: document.to_string(),
            result,
        }),
        GameCommand::ForgeDocument {
            forger,
            purported_issuer,
            prefab,
            name,
            subject,
            beneficiary,
            obligation_amount,
            claim_label,
            forged_quality,
            placement,
        } => serde_json::to_vec(&ForgeDocumentJson {
            forger: forger.to_string(),
            purported_issuer: purported_issuer.to_string(),
            prefab: prefab.clone(),
            name: name.clone(),
            subject: subject.to_string(),
            beneficiary: beneficiary.to_string(),
            obligation_amount: *obligation_amount,
            claim_label: claim_label.clone(),
            forged_quality: *forged_quality,
            placement: DocumentPlacementJson::from_domain(*placement),
            result,
        }),
        GameCommand::BreakSeal { actor, document }
        | GameCommand::DestroyDocument { actor, document } => {
            serde_json::to_vec(&DocumentActorJson {
                actor: actor.to_string(),
                document: document.to_string(),
                result,
            })
        }
        GameCommand::VerifyClaim {
            verifier,
            document,
            scrutiny_skill,
        } => serde_json::to_vec(&VerifyClaimJson {
            verifier: verifier.to_string(),
            document: document.to_string(),
            scrutiny_skill: *scrutiny_skill,
            result,
        }),
    };
    json.map_err(DbError::from)
}

/// Rebuilds the command record stored with `kind` and `payload`.
fn decode_command(kind: i64, payload: &[u8], context: OpContext) -> Result<CommandRecord, DbError> {
    let kind = CommandKind::from_code(kind)
        .ok_or_else(|| context.error(format_args!("unknown op kind {kind}")))?;
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let result = |code: &str| -> Result<Result<(), CommandRejection>, DbError> {
        if code == RESULT_OK {
            return Ok(Ok(()));
        }
        CommandRejection::parse(code)
            .map(Err)
            .ok_or_else(|| context.error(format_args!("unknown command result {code:?}")))
    };
    Ok(match kind {
        CommandKind::EnterWorld => {
            let json: EnterWorldJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::EnterWorld { name: json.name },
                result: result(&json.result)?,
            }
        }
        CommandKind::LeaveWorld => {
            let json: LeaveWorldJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::LeaveWorld {
                    mobile: serial(&json.mobile)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Move => {
            let json: MoveJson = parse_payload(payload, context)?;
            if json.direction > Direction::FACING_MASK {
                return Err(context.error(format_args!("unknown direction {}", json.direction)));
            }
            CommandRecord {
                command: GameCommand::Move {
                    mobile: serial(&json.mobile)?,
                    direction: Direction::from_wire(json.direction).0,
                    running: json.running,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetWarMode => {
            let json: SetWarModeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::SetWarMode {
                    mobile: serial(&json.mobile)?,
                    war_mode: json.war_mode,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Attack => {
            let json: AttackJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Attack {
                    mobile: serial(&json.mobile)?,
                    target: json.target.as_deref().map(serial).transpose()?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Strike => {
            let json: StrikeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Strike {
                    attacker: serial(&json.attacker)?,
                    defender: serial(&json.defender)?,
                    damage: json.damage,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Resurrect => {
            let json: ResurrectJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Resurrect {
                    mobile: serial(&json.mobile)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Teleport => {
            let json: TeleportJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            CommandRecord {
                command: GameCommand::Teleport {
                    mobile: serial(&json.mobile)?,
                    facet,
                    to: json.to.into(),
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnItemIn => {
            let json: SpawnItemInJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::SpawnItemIn {
                    item_type: json.item_type,
                    container: serial(&json.container)?,
                    at: json.at.into(),
                    amount: json.amount,
                    hue: json.hue,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::CountMurder => {
            let json: CountMurderJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::CountMurder {
                    murderer: serial(&json.murderer)?,
                    victim: serial(&json.victim)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DespawnCreature => {
            let json: DespawnCreatureJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DespawnCreature {
                    mobile: serial(&json.mobile)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Tame => {
            let json: TameJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Tame {
                    tamer: serial(&json.tamer)?,
                    creature: serial(&json.creature)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::OrderPet => {
            let json: OrderPetJson = parse_payload(payload, context)?;
            let target = json.target.as_deref().map(serial).transpose()?;
            let order = PetOrder::from_parts(&json.order, target).ok_or_else(|| {
                context.error(format_args!(
                    "pet order {:?} with target {target:?}",
                    json.order
                ))
            })?;
            CommandRecord {
                command: GameCommand::OrderPet {
                    master: serial(&json.master)?,
                    pet: serial(&json.pet)?,
                    order,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Poison => {
            let json: PoisonJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Poison {
                    actor: serial(&json.actor)?,
                    mobile: serial(&json.mobile)?,
                    level: json.level,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::ReleasePet => {
            let json: ReleasePetJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::ReleasePet {
                    master: serial(&json.master)?,
                    pet: serial(&json.pet)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Mount => {
            let json: MountJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Mount {
                    rider: serial(&json.rider)?,
                    mount: serial(&json.mount)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::PoisonDamage => {
            let json: PoisonDamageJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::PoisonDamage {
                    mobile: serial(&json.mobile)?,
                    damage: json.damage,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Dismount => {
            let json: DismountJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Dismount {
                    rider: serial(&json.rider)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::CurePoison => {
            let json: CurePoisonJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::CurePoison {
                    actor: serial(&json.actor)?,
                    mobile: serial(&json.mobile)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DecayCorpse => {
            let json: DecayCorpseJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DecayCorpse {
                    item: serial(&json.item)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Regenerate => {
            let json: RegenerateJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Regenerate {
                    mobile: serial(&json.mobile)?,
                    hits: json.hits,
                    stam: json.stam,
                    mana: json.mana,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Buy => {
            let json: BuyJson = parse_payload(payload, context)?;
            let paid = json
                .paid
                .iter()
                .map(|taken| {
                    Ok(UnitsTaken {
                        pile: serial(&taken.pile)?,
                        amount: taken.amount,
                    })
                })
                .collect::<Result<_, DbError>>()?;
            CommandRecord {
                command: GameCommand::Buy {
                    buyer: serial(&json.buyer)?,
                    vendor: serial(&json.vendor)?,
                    paid,
                    into: serial(&json.into)?,
                    wares: json
                        .wares
                        .into_iter()
                        .map(|ware| NewStack {
                            item_type: ware.item_type,
                            amount: ware.amount,
                            at: ware.at.into(),
                        })
                        .collect(),
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Gather => {
            let json: GatherJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Gather {
                    mobile: serial(&json.mobile)?,
                    item_type: json.item_type,
                    amount: json.amount,
                    into: serial(&json.into)?,
                    joins: json.joins.as_deref().map(serial).transpose()?,
                    at: json.at.into(),
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Sell => {
            let json: SellJson = parse_payload(payload, context)?;
            let sold = json
                .sold
                .iter()
                .map(|taken| {
                    Ok(UnitsTaken {
                        pile: serial(&taken.pile)?,
                        amount: taken.amount,
                    })
                })
                .collect::<Result<_, DbError>>()?;
            CommandRecord {
                command: GameCommand::Sell {
                    seller: serial(&json.seller)?,
                    vendor: serial(&json.vendor)?,
                    sold,
                    into: serial(&json.into)?,
                    paid: json
                        .paid
                        .into_iter()
                        .map(|stack| NewStack {
                            item_type: stack.item_type,
                            amount: stack.amount,
                            at: stack.at.into(),
                        })
                        .collect(),
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Trade => {
            let json: TradeJson = parse_payload(payload, context)?;
            let side = |side: &TradeSideJson| -> Result<TradeSide, DbError> {
                Ok(TradeSide {
                    mobile: serial(&side.mobile)?,
                    pack: serial(&side.pack)?,
                    gives: side
                        .gives
                        .iter()
                        .map(|item| serial(item))
                        .collect::<Result<_, _>>()?,
                })
            };
            CommandRecord {
                command: GameCommand::Trade {
                    first: side(&json.first)?,
                    second: side(&json.second)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Craft => {
            let json: CraftJson = parse_payload(payload, context)?;
            let used = json
                .used
                .iter()
                .map(|taken| {
                    Ok(UnitsTaken {
                        pile: serial(&taken.pile)?,
                        amount: taken.amount,
                    })
                })
                .collect::<Result<_, DbError>>()?;
            let made = json
                .made
                .map(|made| {
                    Ok::<_, DbError>(ItemMade {
                        item_type: made.item_type,
                        amount: made.amount,
                        into: serial(&made.into)?,
                        joins: made.joins.as_deref().map(serial).transpose()?,
                        at: made.at.into(),
                    })
                })
                .transpose()?;
            CommandRecord {
                command: GameCommand::Craft {
                    mobile: serial(&json.mobile)?,
                    used,
                    made,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Tire => {
            let json: TireJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Tire {
                    mobile: serial(&json.mobile)?,
                    stam: json.stam,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::CreateCharacter => {
            let json: CreateCharacterJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::CreateCharacter {
                    account: json.account,
                    slot: json.slot,
                    name: json.name,
                    look: json
                        .look
                        .map(CharacterLookJson::into_look)
                        .transpose()
                        .map_err(|err| context.error(err))?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetSkillLock => {
            let json: SetSkillLockJson = parse_payload(payload, context)?;
            let lock = SkillLock::from_wire(json.lock)
                .ok_or_else(|| context.error(format_args!("unknown skill lock {}", json.lock)))?;
            CommandRecord {
                command: GameCommand::SetSkillLock {
                    mobile: serial(&json.mobile)?,
                    skill: json.skill,
                    lock,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnCreature => {
            let json: SpawnCreatureJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let temper = temper_from_json(json.temper.as_deref(), "temper")
                .map_err(|err| context.wrap(err))?;
            let stats = json
                .stats
                .map(CreatureStatsJson::into_stats)
                .transpose()
                .map_err(|err| context.error(err))?;
            CommandRecord {
                command: GameCommand::SpawnCreature {
                    name: json.name,
                    body: json.body,
                    hue: json.hue,
                    facet,
                    at: json.at.into(),
                    home: json.home.into(),
                    range: json.range,
                    temper,
                    stats,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnNpc => {
            let json: SpawnNpcJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let outfit = json
                .outfit
                .into_iter()
                .map(|worn| {
                    Layer::from_wire(worn.layer)
                        .map(|layer| WornLook {
                            layer,
                            graphic: worn.graphic,
                            hue: worn.hue,
                        })
                        .ok_or_else(|| context.error(format_args!("unknown layer {}", worn.layer)))
                })
                .collect::<Result<_, _>>()?;
            CommandRecord {
                command: GameCommand::SpawnNpc {
                    name: json.name,
                    body: json.body,
                    hue: json.hue,
                    facet,
                    at: json.at.into(),
                    home: json.home.into(),
                    range: json.range,
                    outfit,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DefineItemType => {
            let json: DefineItemTypeJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DefineItemType {
                    item_type: json.item_type,
                    name: json.name,
                    graphic: json.graphic,
                    hue: json.hue,
                    weight: json.weight,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnItem => {
            let json: SpawnItemJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            CommandRecord {
                command: GameCommand::SpawnItem {
                    item_type: json.item_type,
                    facet,
                    at: json.at.into(),
                    amount: json.amount,
                    hue: json.hue,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GiveWornItem => {
            let json: GiveWornItemJson = parse_payload(payload, context)?;
            let layer = Layer::from_wire(json.layer)
                .ok_or_else(|| context.error(format_args!("unknown layer {}", json.layer)))?;
            CommandRecord {
                command: GameCommand::GiveWornItem {
                    mobile: serial(&json.mobile)?,
                    layer,
                    graphic: json.graphic,
                    hue: json.hue,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::LogIn
        | CommandKind::LogOut
        | CommandKind::DeleteCharacter
        | CommandKind::ReturnHeldItem => {
            let json: LeaveWorldJson = parse_payload(payload, context)?;
            let mobile = serial(&json.mobile)?;
            CommandRecord {
                command: match kind {
                    CommandKind::LogIn => GameCommand::LogIn { mobile },
                    CommandKind::LogOut => GameCommand::LogOut { mobile },
                    CommandKind::ReturnHeldItem => GameCommand::ReturnHeldItem { mobile },
                    _ => GameCommand::DeleteCharacter { mobile },
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnMirrorSpirit => {
            let json: SpawnMirrorSpiritJson = parse_payload(payload, context)?;
            let material_facet = Facet::from_id(json.material_facet).ok_or_else(|| {
                context.error(format_args!(
                    "unknown material_facet {}",
                    json.material_facet
                ))
            })?;
            let mirror_facet = Facet::from_id(json.mirror_facet).ok_or_else(|| {
                context.error(format_args!("unknown mirror_facet {}", json.mirror_facet))
            })?;
            CommandRecord {
                command: GameCommand::SpawnMirrorSpirit {
                    name: json.name,
                    body: json.body,
                    material_facet,
                    mirror_facet,
                    at: json.at.into(),
                    phase_hue: json.phase_hue,
                    anchor_strength: json.anchor_strength,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::EntangleEntities | CommandKind::SeverEntanglement => {
            let json: EntanglePairJson = parse_payload(payload, context)?;
            let a = serial(&json.a)?;
            let b = serial(&json.b)?;
            CommandRecord {
                command: if matches!(kind, CommandKind::EntangleEntities) {
                    GameCommand::EntangleEntities { a, b }
                } else {
                    GameCommand::SeverEntanglement { a, b }
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::PerturbMirror => {
            let json: PerturbMirrorJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::PerturbMirror {
                    anchor: serial(&json.anchor)?,
                    intensity: json.intensity,
                    reason: json.reason,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GainSkill => {
            let json: GainSkillJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::GainSkill {
                    mobile: serial(&json.mobile)?,
                    skill: json.skill,
                    amount: json.amount,
                    lower: json.lower,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetStatLock => {
            let json: SetStatLockJson = parse_payload(payload, context)?;
            let stat = Stat::from_wire(json.stat)
                .ok_or_else(|| context.error(format_args!("unknown stat {}", json.stat)))?;
            let lock = SkillLock::from_wire(json.lock)
                .ok_or_else(|| context.error(format_args!("unknown stat lock {}", json.lock)))?;
            CommandRecord {
                command: GameCommand::SetStatLock {
                    mobile: serial(&json.mobile)?,
                    stat,
                    lock,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GainStat => {
            let json: GainStatJson = parse_payload(payload, context)?;
            let stat = Stat::from_wire(json.stat)
                .ok_or_else(|| context.error(format_args!("unknown stat {}", json.stat)))?;
            CommandRecord {
                command: GameCommand::GainStat {
                    mobile: serial(&json.mobile)?,
                    stat,
                    atrophy: json.atrophy,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::ConsumeItem => {
            let json: ConsumeItemJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::ConsumeItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Restore => {
            let json: RestoreJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Restore {
                    actor: serial(&json.actor)?,
                    patient: serial(&json.patient)?,
                    hits: json.hits,
                    stam: json.stam,
                    mana: json.mana,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Eat => {
            let json: EatJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Eat {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    fill: json.fill,
                    stam: json.stam,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::GrowHungry | CommandKind::Reveal => {
            let json: GrowHungryJson = parse_payload(payload, context)?;
            let mobile = serial(&json.mobile)?;
            CommandRecord {
                command: if kind == CommandKind::Reveal {
                    GameCommand::Reveal { mobile }
                } else {
                    GameCommand::GrowHungry { mobile }
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::Hide => {
            let json: HideJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Hide {
                    mobile: serial(&json.mobile)?,
                    stealth_steps: json.stealth_steps,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::StepMirrorPhase => {
            let json: StepMirrorPhaseJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::StepMirrorPhase { decay: json.decay },
                result: result(&json.result)?,
            }
        }
        CommandKind::ApplyStimulus => {
            let json: ApplyStimulusJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let kind = StimulusKind::parse(&json.kind)
                .ok_or_else(|| context.error(format_args!("unknown stimulus {:?}", json.kind)))?;
            let target = json.target.as_deref().map(serial).transpose()?;
            CommandRecord {
                command: GameCommand::ApplyStimulus {
                    facet,
                    at: json.at.into(),
                    radius: json.radius,
                    target,
                    kind,
                    intensity: json.intensity,
                    tick: json.tick,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::StepChemistryTick => {
            let json: StepChemistryTickJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::StepChemistryTick { tick: json.tick },
                result: result(&json.result)?,
            }
        }
        CommandKind::PlaceTerrainMark => {
            let json: PlaceTerrainMarkJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let mark_kind = mark_kind_from_name(&json.mark_kind).ok_or_else(|| {
                context.error(format_args!("unknown mark kind {:?}", json.mark_kind))
            })?;
            if json.intensity > MATERIAL_SCALE_MAX {
                return Err(context.error(format_args!(
                    "mark intensity {} exceeds {MATERIAL_SCALE_MAX}",
                    json.intensity
                )));
            }
            CommandRecord {
                command: GameCommand::PlaceTerrainMark {
                    facet,
                    at: json.at.into(),
                    mark_kind,
                    intensity: json.intensity,
                    created_tick: json.created_tick,
                    decay_ticks: json.decay_ticks,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DefineMaterialPrefab => {
            let json: DefineMaterialPrefabJson = parse_payload(payload, context)?;
            let props = json
                .props
                .into_props(&context.to_string())
                .map_err(|err| context.wrap(err))?;
            CommandRecord {
                command: GameCommand::DefineMaterialPrefab {
                    name: json.name,
                    display_name: json.display_name,
                    graphic: json.graphic,
                    hue: json.hue,
                    weight: json.weight,
                    props,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnCollective => {
            let json: SpawnCollectiveJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::SpawnCollective {
                    name: json.name,
                    kind: json.kind,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::LiftItem => {
            let json: LiftItemJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::LiftItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    amount: json.amount,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SpawnCrisis => {
            let json: SpawnCrisisJson = parse_payload(payload, context)?;
            let facet = json
                .facet
                .map(|id| {
                    Facet::from_id(id)
                        .ok_or_else(|| context.error(format_args!("unknown facet {id}")))
                })
                .transpose()?;
            let stage = crisis_stage_from_storage(&json.stage).ok_or_else(|| {
                context.error(format_args!("unknown crisis stage {:?}", json.stage))
            })?;
            CommandRecord {
                command: GameCommand::SpawnCrisis {
                    name: json.name,
                    facet,
                    center: json.center.into(),
                    radius: json.radius,
                    intensity: json.intensity,
                    stage,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetSocialRelation => {
            let json: SetSocialRelationJson = parse_payload(payload, context)?;
            let subject = serial(&json.subject)?;
            let target = serial(&json.target)?;
            let relation = match json.relation.as_str() {
                "Knows" if json.score.is_none() && json.amount.is_none() && json.role.is_none() => {
                    SocialRelation::Knows
                }
                "Opinion" if json.amount.is_none() && json.role.is_none() => {
                    let score = json
                        .score
                        .ok_or_else(|| context.error("Opinion command missing score"))?;
                    SocialRelation::Opinion(score)
                }
                "Owes" if json.score.is_none() && json.role.is_none() => {
                    let amount = json
                        .amount
                        .ok_or_else(|| context.error("Owes command missing amount"))?;
                    SocialRelation::Owes(amount)
                }
                "TradesWith"
                    if json.score.is_none() && json.amount.is_none() && json.role.is_none() =>
                {
                    SocialRelation::TradesWith
                }
                "CollectiveMember" if json.score.is_none() && json.amount.is_none() => {
                    let role_name = json
                        .role
                        .as_deref()
                        .ok_or_else(|| context.error("CollectiveMember command missing role"))?;
                    let role = collective_role_from_storage(role_name).ok_or_else(|| {
                        context.error(format_args!("unknown collective role {role_name:?}"))
                    })?;
                    SocialRelation::CollectiveMember(role)
                }
                "HostileTo"
                    if json.score.is_none() && json.amount.is_none() && json.role.is_none() =>
                {
                    SocialRelation::HostileTo
                }
                "AlliedWith"
                    if json.score.is_none() && json.amount.is_none() && json.role.is_none() =>
                {
                    SocialRelation::AlliedWith
                }
                _ => {
                    return Err(context.error(format_args!(
                        "invalid social relation {:?} with mismatched payload",
                        json.relation
                    )));
                }
            };
            CommandRecord {
                command: GameCommand::SetSocialRelation {
                    subject,
                    target,
                    relation,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::DropItem => {
            let json: DropItemJson = parse_payload(payload, context)?;
            let target = match json.target {
                DropTargetJson::Ground { facet, pos } => DropTarget::Ground {
                    facet: Facet::from_id(facet)
                        .ok_or_else(|| context.error(format_args!("unknown facet {facet}")))?,
                    pos: pos.into(),
                },
                DropTargetJson::Container { container, pos } => DropTarget::Container {
                    container: serial(&container)?,
                    pos: pos.map(Into::into),
                },
                DropTargetJson::Stack { stack } => DropTarget::Stack {
                    stack: serial(&stack)?,
                },
            };
            CommandRecord {
                command: GameCommand::DropItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    target,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::RemoveSocialRelation => {
            let json: RemoveSocialRelationJson = parse_payload(payload, context)?;
            let rel_kind = RelationKind::parse(&json.relation).ok_or_else(|| {
                context.error(format_args!("unknown relation kind {:?}", json.relation))
            })?;
            CommandRecord {
                command: GameCommand::RemoveSocialRelation {
                    subject: serial(&json.subject)?,
                    target: serial(&json.target)?,
                    kind: rel_kind,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::EquipItem => {
            let json: EquipItemJson = parse_payload(payload, context)?;
            let layer = Layer::from_wire(json.layer)
                .ok_or_else(|| context.error(format_args!("unknown layer {}", json.layer)))?;
            CommandRecord {
                command: GameCommand::EquipItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    wearer: serial(&json.wearer)?,
                    layer,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::IssueDocument => {
            let json: IssueDocumentJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::IssueDocument {
                    issuer: serial(&json.issuer)?,
                    prefab: json.prefab,
                    name: json.name,
                    subject: serial(&json.subject)?,
                    beneficiary: serial(&json.beneficiary)?,
                    obligation_amount: json.obligation_amount,
                    claim_label: json.claim_label,
                    placement: json.placement.into_domain(context)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetCrisisStage => {
            let json: SetCrisisStageJson = parse_payload(payload, context)?;
            let stage = crisis_stage_from_storage(&json.stage).ok_or_else(|| {
                context.error(format_args!("unknown crisis stage {:?}", json.stage))
            })?;
            CommandRecord {
                command: GameCommand::SetCrisisStage {
                    crisis: serial(&json.crisis)?,
                    stage,
                    intensity: json.intensity,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SealDocument | CommandKind::BreakSeal | CommandKind::DestroyDocument => {
            let json: DocumentActorJson = parse_payload(payload, context)?;
            let actor = serial(&json.actor)?;
            let document = serial(&json.document)?;
            CommandRecord {
                command: match kind {
                    CommandKind::SealDocument => GameCommand::SealDocument {
                        issuer: actor,
                        document,
                    },
                    CommandKind::BreakSeal => GameCommand::BreakSeal { actor, document },
                    _ => GameCommand::DestroyDocument { actor, document },
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::RecomputeCollectiveAggregates => {
            let json: RecomputeCollectiveAggregatesJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::RecomputeCollectiveAggregates {
                    collective: serial(&json.collective)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::ForgeDocument => {
            let json: ForgeDocumentJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::ForgeDocument {
                    forger: serial(&json.forger)?,
                    purported_issuer: serial(&json.purported_issuer)?,
                    prefab: json.prefab,
                    name: json.name,
                    subject: serial(&json.subject)?,
                    beneficiary: serial(&json.beneficiary)?,
                    obligation_amount: json.obligation_amount,
                    claim_label: json.claim_label,
                    forged_quality: json.forged_quality,
                    placement: json.placement.into_domain(context)?,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::AssignMind => {
            let json: AssignMindJson = parse_payload(payload, context)?;
            let tier = mind_tier_from_storage(&json.tier)
                .ok_or_else(|| context.error(format_args!("unknown mind tier {:?}", json.tier)))?;
            CommandRecord {
                command: GameCommand::AssignMind {
                    mobile: serial(&json.mobile)?,
                    tier,
                    budget: json.budget,
                    plan_due_tick: json.plan_due_tick,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::SetMindTier => {
            let json: SetMindTierJson = parse_payload(payload, context)?;
            let new_tier = mind_tier_from_storage(&json.new_tier).ok_or_else(|| {
                context.error(format_args!("unknown mind tier {:?}", json.new_tier))
            })?;
            CommandRecord {
                command: GameCommand::SetMindTier {
                    mobile: serial(&json.mobile)?,
                    new_tier,
                    reason: json.reason,
                    diegetic_signifier: json.diegetic_signifier,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::MindAct => {
            let json: MindActJson = parse_payload(payload, context)?;
            let action = match json.action {
                MindActionJson::AdjustOpinion { target, delta } => MindAction::AdjustOpinion {
                    target: serial(&target)?,
                    delta,
                },
                MindActionJson::SetTrade { target } => MindAction::SetTrade {
                    target: serial(&target)?,
                },
                MindActionJson::AdvanceCrisis { crisis, stage } => {
                    let stage = crisis_stage_from_storage(&stage).ok_or_else(|| {
                        context.error(format_args!("unknown crisis stage {stage:?}"))
                    })?;
                    MindAction::AdvanceCrisis {
                        crisis: serial(&crisis)?,
                        stage,
                    }
                }
                MindActionJson::Proclaim { text } => MindAction::Proclaim { text },
                MindActionJson::AdjustRenown { target, delta } => MindAction::AdjustRenown {
                    target: serial(&target)?,
                    delta,
                },
                MindActionJson::StepToward { direction, running } => {
                    if direction > Direction::FACING_MASK {
                        return Err(context.error(format_args!("unknown direction {direction}")));
                    }
                    MindAction::StepToward {
                        direction: Direction::from_wire(direction).0,
                        running,
                    }
                }
            };
            let cause = CausalRecord {
                provider: json.cause.provider,
                release: json.cause.release,
                question: json.cause.question,
                digest_hash: json.cause.digest_hash,
                distribution: json
                    .cause
                    .distribution
                    .into_iter()
                    .map(|d| (d.label, d.bps))
                    .collect(),
                summary: json.cause.summary,
                diegetic_signifier: json.cause.diegetic_signifier,
            };
            CommandRecord {
                command: GameCommand::MindAct {
                    mobile: serial(&json.mobile)?,
                    based_on_tick: json.based_on_tick,
                    action,
                    cause,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::RecordChronicle => {
            let json: RecordChronicleJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            CommandRecord {
                command: GameCommand::RecordChronicle {
                    chronicler: serial(&json.chronicler)?,
                    facet,
                    at: json.at.into(),
                    title: json.title,
                    body: json.body,
                    source_op_id: json.source_op_id,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::VerifyClaim => {
            let json: VerifyClaimJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::VerifyClaim {
                    verifier: serial(&json.verifier)?,
                    document: serial(&json.document)?,
                    scrutiny_skill: json.scrutiny_skill,
                },
                result: result(&json.result)?,
            }
        }
    })
}

/// Stores an unsigned counter in an SQLite integer column.
pub(crate) fn to_sql_int(value: u64, what: &str) -> Result<i64, DbError> {
    i64::try_from(value)
        .map_err(|_| DbError::InvalidOpLog(format!("{what} {value} does not fit SQLite's range")))
}

/// Reads an SQLite integer column that holds an unsigned counter.
pub(crate) fn from_sql_int(value: i64, column: &str) -> Result<u64, DbError> {
    u64::try_from(value).map_err(|_| DbError::InvalidOpLog(format!("{column} {value} is negative")))
}
