//! Deterministic Ultima Online shard loop bridging `uo-net` events/commands and `uo-ecsr`.
//!
//! [`spawn_shard`] boots a real `uo-net` TCP server and runs a single-threaded deterministic
//! ECSR simulation loop so both `uo-server` and `uo-smoke --self-hosted` share the exact same
//! login, relay, character spawn, movement, war-mode, and speech pipeline.

pub use uo_data::ClientData;
use uo_types::Point3D;

mod accounts;
mod alchemy;
mod alloys;
mod appearance;
mod armor;
mod atlas;
mod bank;
mod bearings;
mod bestiary;
mod blacksmithy;
mod blast;
mod bodies;
mod body_scale;
mod boot;
mod breaches;
mod catalog;
mod cavern;
mod chemistry;
pub mod chronicler;
mod city_fire;
mod collapse;
mod combat;
mod command;
mod config;
mod containers;
mod content;
mod context_menu;
mod crafting;
#[cfg(test)]
mod crash_simulation;
mod creature_casts;
mod creature_file;
mod creatures;
mod death;
mod doors;
mod drag_drop;
#[cfg(test)]
mod equivalence;
mod essences;
mod events;
mod exchange;
mod fauna;
mod feats;
mod field_of_view;
mod fight_numbers;
mod filling;
mod floor1;
mod floor2;
mod food;
mod footwork;
mod fragment;
mod gains;
mod gossip;
mod grapple;
mod guards;
mod guide;
mod harvest;
mod headless;
mod healing;
mod hearsay;
mod hiding;
mod history;
mod hurry;
mod inn_temple;
mod interactions;
mod item_file;
mod items;
mod knockout;
mod law;
mod ledger;
mod litter;
mod live_map;
mod lodes;
mod login_guard;
mod loot;
mod metal_tiers;
pub mod metrics;
mod miasma;
pub mod minds;
mod mounts;
mod movement;
mod noise;
mod npc_file;
mod npcs;
mod pace;
mod packets_in;
mod packets_out;
mod packs;
mod party;
mod pets;
mod physical_verbs;
mod plans;
mod plaza;
mod plaza_file;
mod poison;
mod portals;
mod rafdonia_structures;
mod recipes;
pub mod reference;
mod regen;
mod repairs;
mod replay;
mod requests;
mod rift;
mod routines;
mod rubble;
mod rule_keys;
mod senses;
mod session;
mod sheets;
pub mod skills_catalog;
mod skills_ext;
mod sky;
mod smelting;
mod spatial;
mod speech;
mod stables;
mod stacks;
mod stand_in;
mod state;
mod status;
mod stones;
mod structures;
mod taming;
mod targeting;
mod taxes;
mod tester_box;
mod testimony;
#[cfg(test)]
mod tests;
mod threat;
mod tick;
mod tooltips;
mod townsfolk;
mod trade;
mod uses;
mod veins;
mod vendors;
mod view;
mod wake_sleep;
mod weapons;
mod weather;
mod weight;
mod wilds;
mod windows;
mod words;

pub use accounts::{SeedAccount, add_account, reset_password};
pub use atlas::write_atlas;
pub use blast::{BlastReport, blast_damage_at};
pub use boot::ShardHandle;
pub use boot::spawn_shard;
pub use boot::{lay_map_edits, open_rafdonia};
pub use chronicler::{CausalAudit, ChroniclerSidecar, verify_causal_record};
pub use collapse::{COLLAPSE_WARNING_TICKS, DEBRIS_DAMAGE, FALL_DAMAGE_PER_STOREY};
pub use command::MAX_MIND_STALENESS_TICKS;
pub use config::{LabyrinthPlaza, Landing, ShardConfig, StructurePlacement};
pub use content::Content;
pub use creature_file::CreatureFile;
pub use creatures::CreatureSpawn;
pub use headless::HeadlessShard;
pub use history::{TimelineStart, WorldAtTick, branches, world_at_tick};
pub use item_file::ItemTypeFile;
pub use items::{ItemPlacement, ItemType};
pub use law::GuardedArea;
pub use loot::{GOLD, Loot, gold_coin};
pub use metal_tiers::{
    ALL_METAL_TIERS, MetalTier, MetalTierSpec, material_props_for, spec_for, tier_by_name,
    tier_for_ingot,
};
pub use metrics::{Histogram, LifeMetrics, MetricsLine, MindMetrics, ShardMetrics};
pub use minds::thinkers::MindsConfig;
pub use minds::{
    BudgetMetrics, CalibratedChoiceProvider, DigestItem, DigestMobile, DigestRelation,
    MindBudgetConfig, MindDecision, MindProvider, MindScheduler, ObservationDigest, RulesProvider,
    WakeEntry, WakeMetrics, WakeReason,
};
pub use npc_file::NpcFile;
pub use npcs::{NpcRole, NpcSpawn, default_outfit};
pub use plaza::play_rafdonia_plaza;
pub use rafdonia_structures::{
    RafdoniaMigrationReport, RafdoniaStructure, convert_rafdonia_building,
    raise_rafdonia_structures,
};
pub use replay::{Divergence, ReplayReport, replay_op_log, replay_op_log_from};
pub use routines::{Activity, Routine, Shift};
pub use rule_keys::required as required_rule_key;
pub use skills_catalog::{
    DomainDef, SkillAttr, SkillCatalog, SkillCatalogError, SkillDef, SkillDefault, SkillDifficulty,
    SkillKind, SkillLayer,
};
pub use sky::{Season, SkyConfig};
pub use stand_in::stand_in_rafdonia;
pub use structures::{compile_place, compile_place_file, place_to_structure_plan, plan_footprint};
pub use tester_box::TESTER_BOX_POS;
pub use uo_db::{Branch, Fork, Retention};
pub use uo_ecsr::{
    CreatureStats, DamageRange, RuleKey, Stats, Temper, WornLook, is_valid_prefab_name,
};
pub use uo_mind::Simulated;
pub use vendors::{MAX_WARES, Purchase, Ware};
pub use wake_sleep::{
    FIRE_WARNING_COOLDOWN_TICKS, OutdoorPlume, SLEEP_IDLE_TICKS, SleepingBuilding,
};

/// Where characters are born on flat ground. On Rafdonia it is the plaza.
pub const DEFAULT_SPAWN_POS: Point3D = Point3D::new(1495, 1629, 10);
/// Default Area-of-Interest tile radius (Chebyshev distance) for movement and removal broadcasts.
/// Provisory 2x vision range paired with `dss-client`.
pub const DEFAULT_AOI_RANGE: u16 = 36;

/// How many tiles away a player reaches to lift an item or drop it (ModernUO's 2; ClassicUO
/// lets the player try from 3 and shows the server's refusal).
pub const ITEM_REACH: u16 = 2;
/// Default speech hear radius (Chebyshev distance).
pub const DEFAULT_SPEECH_RANGE: u16 = 18;
