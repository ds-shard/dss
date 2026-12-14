//! Read-only WAL sidecar Chronicler (`RFC-0018` §7).
//!
//! Opens the SQLite op-log via [`WorldDb::open_read_only`] (never acquiring the writer lock and
//! never touching the live `EcsrWorld`), streams committed ops via `ops_after`, verifies legible
//! causal records, tracks promotions/demotions and crisis shifts, and emits
//! [`GameCommand::RecordChronicle`] intents back to the shard.

use std::collections::BTreeMap;
use std::path::Path;

use uo_db::{DbError, LoggedOp, WorldDb};
use uo_ecsr::{
    CausalRecord, CommandRejection, CrisisStage, Fact, GameCommand, MindAction, MindTier,
    SnapshotComponent,
};
use uo_types::{Facet, Point3D, Serial};

/// Quantitative causality audit accumulated by [`ChroniclerSidecar`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CausalAudit {
    /// Total op-log rows scanned since boot.
    pub ops_scanned: u64,
    /// Total [`GameCommand::MindAct`] commands observed.
    pub mind_commands_seen: u64,
    /// Total `CausalRecord`s passing schema & basis-point invariants (`sum == 10_000`).
    pub causal_records_verified: u64,
    /// Total `CausalRecord`s failing verification.
    pub causal_records_invalid: u64,
    /// Total mind commands rejected as [`CommandRejection::StaleMindCommand`].
    pub stale_rejections_seen: u64,
    /// Total tier promotions observed.
    pub promotions_seen: u64,
    /// Total tier demotions observed.
    pub demotions_seen: u64,
    /// Total crisis stage shifts observed.
    pub crisis_shifts_seen: u64,
    /// Total [`GameCommand::RecordChronicle`] intents emitted by the sidecar.
    pub chronicles_emitted: u64,
    /// Highest `ops.id` processed so far.
    pub last_op_id: u64,
    /// Sample `(title, body)` pairs emitted as diegetic UO RP chronicles.
    pub sample_chronicles: Vec<(String, String)>,
}

/// Read-only SQLite WAL sidecar following committed op-log history (`RFC-0018` §7).
pub struct ChroniclerSidecar {
    db: WorldDb,
    chronicler: Serial,
    facet: Facet,
    at: Point3D,
    cursor_op_id: u64,
    last_chronicle_tick: u64,
    names: BTreeMap<Serial, String>,
    tiers: BTreeMap<Serial, MindTier>,
    /// Accumulated causality audit metrics.
    pub audit: CausalAudit,
}

impl std::fmt::Debug for ChroniclerSidecar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChroniclerSidecar")
            .field("chronicler", &self.chronicler)
            .field("cursor_op_id", &self.cursor_op_id)
            .field("audit", &self.audit)
            .finish_non_exhaustive()
    }
}

impl ChroniclerSidecar {
    /// Opens `db_path` strictly read-only (`WorldDb::open_read_only`) so the sidecar can run
    /// concurrently beside the live shard without taking the writer lock.
    pub fn open(
        db_path: &Path,
        chronicler: Serial,
        facet: Facet,
        at: Point3D,
    ) -> Result<Self, DbError> {
        let db = WorldDb::open_read_only(db_path)?;
        Ok(Self {
            db,
            chronicler,
            facet,
            at,
            cursor_op_id: 0,
            last_chronicle_tick: 0,
            names: BTreeMap::new(),
            tiers: BTreeMap::new(),
            audit: CausalAudit::default(),
        })
    }

    /// Streams newly committed ops (`ops_after(cursor)`), audits every causal record, and
    /// returns [`GameCommand::RecordChronicle`] intents for milestones and notable shifts.
    pub fn poll(&mut self) -> Result<Vec<GameCommand>, DbError> {
        let ops = self.db.ops_after(self.cursor_op_id)?;
        let mut intents = Vec::new();
        for op in ops {
            self.audit.ops_scanned = self.audit.ops_scanned.saturating_add(1);
            let op_id = op.id();
            self.cursor_op_id = self.cursor_op_id.max(op_id);
            self.audit.last_op_id = self.cursor_op_id;
            match op {
                LoggedOp::Fact(logged_fact) => self.observe_fact(&logged_fact.fact),
                LoggedOp::Command(logged_cmd) => {
                    if let Some(intent) =
                        self.observe_command(op_id, logged_cmd.tick, &logged_cmd.record)
                    {
                        intents.push(intent);
                    }
                }
            }
        }
        Ok(intents)
    }

    fn observe_fact(&mut self, fact: &Fact) {
        if let Fact::SetComponent { serial, component } = fact {
            match component {
                SnapshotComponent::Name(name) => {
                    self.names.insert(*serial, name.0.clone());
                }
                SnapshotComponent::Mind(mind) => {
                    self.tiers.insert(*serial, mind.tier);
                }
                _ => {}
            }
        }
    }

    fn observe_command(
        &mut self,
        op_id: u64,
        tick: u64,
        record: &uo_db::CommandRecord,
    ) -> Option<GameCommand> {
        match &record.command {
            GameCommand::AssignMind { mobile, tier, .. } if record.result.is_ok() => {
                self.tiers.insert(*mobile, *tier);
                None
            }
            GameCommand::SetMindTier {
                mobile,
                new_tier,
                reason,
                diegetic_signifier,
            } if record.result.is_ok() => {
                let prev = self.tiers.insert(*mobile, *new_tier);
                if prev.is_none_or(|old| *new_tier >= old) {
                    self.audit.promotions_seen = self.audit.promotions_seen.saturating_add(1);
                } else {
                    self.audit.demotions_seen = self.audit.demotions_seen.saturating_add(1);
                }
                let subject = self.label(*mobile);
                let title = if prev.is_some_and(|old| *new_tier < old) {
                    format!("Annals of {subject}: Stepping Back")
                } else {
                    format!("Annals of {subject}: Rise to {}", new_tier.as_str())
                };
                let body = format!(
                    "On tick {tick}, {diegetic_signifier} ({reason}; tier -> {}).",
                    new_tier.as_str()
                );
                Some(self.emit_chronicle(op_id, tick, title, body))
            }
            GameCommand::SetCrisisStage { crisis, stage, .. } if record.result.is_ok() => {
                self.audit.crisis_shifts_seen = self.audit.crisis_shifts_seen.saturating_add(1);
                Some(self.chronicle_crisis(op_id, tick, *crisis, *stage, None))
            }
            GameCommand::MindAct {
                mobile,
                based_on_tick,
                action,
                cause,
            } => {
                self.audit.mind_commands_seen = self.audit.mind_commands_seen.saturating_add(1);
                if verify_causal_record(cause) {
                    self.audit.causal_records_verified =
                        self.audit.causal_records_verified.saturating_add(1);
                } else {
                    self.audit.causal_records_invalid =
                        self.audit.causal_records_invalid.saturating_add(1);
                }
                if record.result == Err(CommandRejection::StaleMindCommand) {
                    self.audit.stale_rejections_seen =
                        self.audit.stale_rejections_seen.saturating_add(1);
                    return None;
                }
                if record.result.is_err() {
                    return None;
                }
                match action {
                    MindAction::AdvanceCrisis { crisis, stage } => {
                        self.audit.crisis_shifts_seen =
                            self.audit.crisis_shifts_seen.saturating_add(1);
                        Some(self.chronicle_crisis(op_id, tick, *crisis, *stage, Some(cause)))
                    }
                    MindAction::Proclaim { .. } | MindAction::AdjustRenown { .. }
                        if tick >= self.last_chronicle_tick.saturating_add(20) =>
                    {
                        let actor_name = self.label(*mobile);
                        let title = format!("Town Ledger (Tick {tick}): {actor_name}");
                        let body = format!(
                            "{} [digest_tick={}, provider={}/{}, hash=0x{:016x}, summary={}]",
                            cause.diegetic_signifier,
                            based_on_tick,
                            cause.provider,
                            cause.release,
                            cause.digest_hash,
                            cause.summary
                        );
                        Some(self.emit_chronicle(op_id, tick, title, body))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn chronicle_crisis(
        &mut self,
        op_id: u64,
        tick: u64,
        crisis: Serial,
        stage: CrisisStage,
        cause: Option<&CausalRecord>,
    ) -> GameCommand {
        let name = self.label(crisis);
        let title = format!("Chronicle of {name}: {}", stage.as_str());
        let body = match cause {
            Some(c) => format!(
                "On tick {tick}, {name} entered stage {}: {} [{}/{}, hash=0x{:016x}].",
                stage.as_str(),
                c.diegetic_signifier,
                c.provider,
                c.release,
                c.digest_hash
            ),
            None => format!("On tick {tick}, {name} entered stage {}.", stage.as_str()),
        };
        self.emit_chronicle(op_id, tick, title, body)
    }

    fn emit_chronicle(
        &mut self,
        op_id: u64,
        tick: u64,
        title: String,
        body: String,
    ) -> GameCommand {
        self.last_chronicle_tick = tick;
        self.audit.chronicles_emitted = self.audit.chronicles_emitted.saturating_add(1);
        if self.audit.sample_chronicles.len() < 8 {
            self.audit
                .sample_chronicles
                .push((title.clone(), body.clone()));
        }
        GameCommand::RecordChronicle {
            chronicler: self.chronicler,
            facet: self.facet,
            at: self.at,
            title,
            body,
            source_op_id: i64::try_from(op_id).unwrap_or(i64::MAX),
        }
    }

    fn label(&self, serial: Serial) -> String {
        self.names
            .get(&serial)
            .cloned()
            .unwrap_or_else(|| serial.to_string())
    }
}

/// Validates that a [`CausalRecord`] carries non-empty provenance, a non-empty diegetic
/// signifier, and a calibrated integer distribution summing to `10000` basis points.
#[must_use]
pub fn verify_causal_record(cause: &CausalRecord) -> bool {
    if cause.provider.is_empty()
        || cause.release.is_empty()
        || cause.question.is_empty()
        || cause.diegetic_signifier.is_empty()
        || cause.distribution.is_empty()
    {
        return false;
    }
    let total_bps: u32 = cause
        .distribution
        .iter()
        .map(|(_, bps)| u32::from(*bps))
        .sum();
    total_bps == 10_000
}
