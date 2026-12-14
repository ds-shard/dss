//! Pure fact-driven wake queue, read-only observation digests, model-agnostic providers, and
//! protagonist homeostasis (`RFC-0018` Phases 1–2, `social-world.md` §2 & §5).
//!
//! Nothing in this module performs network I/O, touches SQLite, or mutates `EcsrWorld` directly:
//! it reads snapshots/digests and produces [`GameCommand`]s applied at tick boundaries.

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use uo_ecsr::{
    CausalRecord, Collective, Crisis, CrisisStage, EcsrWorld, Fact, GameCommand, Mind, MindAction,
    MindTier, RelationKind, RelationTarget, SnapshotComponent,
};
use uo_types::{Direction, Facet, Point3D, Serial};

/// Tile radius around a move that wakes nearby `Notable`/`Prominent` minds.
pub const WAKE_PROXIMITY_RANGE: u16 = 12;
/// Maximum subject serials retained per wake reason summary.
pub const MAX_WAKE_SUBJECTS: usize = 4;
/// Maximum recent fact summaries retained in the scheduler ring buffer.
pub const MAX_RECENT_FACTS: usize = 64;
/// Cadence in ticks between protagonist homeostasis checks.
pub const HOMEOSTASIS_PERIOD: u64 = 10;
/// Cadence in ticks between collective aggregate recomputations.
pub const AGGREGATE_REFRESH_PERIOD: u64 = 25;
/// Renown threshold at which a `Common` mind is promoted to `Notable`.
pub const NOTABLE_RENOWN_THRESHOLD: u32 = 80;
/// Minimum target `Prominent` mobile protagonist cast (`social-world.md` §2).
pub const PROMINENT_CAST_MIN: usize = 3;
/// Maximum target `Prominent` mobile protagonist cast (`social-world.md` §2).
pub const PROMINENT_CAST_MAX: usize = 4;
/// Default planning cadence per active tier, in ticks.
pub const fn default_plan_cadence(tier: MindTier) -> u64 {
    match tier {
        MindTier::Inert => u64::MAX,
        MindTier::Common => 120,
        MindTier::Notable => 40,
        MindTier::Prominent => 15,
        MindTier::Slow => 50,
        MindTier::Chronicler => 20,
    }
}

/// Fixed set of wake reason kinds stored inside a bounded [`WakeEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WakeReason {
    /// A mobile moved nearby within [`WAKE_PROXIMITY_RANGE`].
    NearbyMove = 0,
    /// A social or economic relation changed involving this mind.
    SocialChange = 1,
    /// A crisis changed lifecycle stage or intensity.
    CrisisShift = 2,
    /// The mind reached its scheduled `plan_due_tick`.
    CadenceDue = 3,
    /// An extraordinary event (hostility, high-value debt, escalating crisis) occurred.
    ExtraordinaryEvent = 4,
}

impl WakeReason {
    /// Number of distinct [`WakeReason`] variants.
    pub const COUNT: usize = 5;

    /// Stable label for diagnostics and digest hashes.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NearbyMove => "nearby_move",
            Self::SocialChange => "social_change",
            Self::CrisisShift => "crisis_shift",
            Self::CadenceDue => "cadence_due",
            Self::ExtraordinaryEvent => "extraordinary_event",
        }
    }
}

/// Coalesced wake summary for a single mind (`<= 1` entry per mind in [`MindScheduler`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeEntry {
    /// Saturating count per [`WakeReason`].
    pub counts: [u16; WakeReason::COUNT],
    /// Newest tick that contributed a wake signal to this entry.
    pub newest_tick: u64,
    /// Bounded list of most recent notable subjects (capped at [`MAX_WAKE_SUBJECTS`]).
    pub subjects: Vec<Serial>,
}

impl WakeEntry {
    fn new(reason: WakeReason, subject: Serial, tick: u64) -> Self {
        let mut counts = [0u16; WakeReason::COUNT];
        counts[reason as usize] = 1;
        Self {
            counts,
            newest_tick: tick,
            subjects: vec![subject],
        }
    }

    fn record(&mut self, reason: WakeReason, subject: Serial, tick: u64) {
        let idx = reason as usize;
        self.counts[idx] = self.counts[idx].saturating_add(1);
        self.newest_tick = self.newest_tick.max(tick);
        if let Some(pos) = self.subjects.iter().position(|&s| s == subject) {
            self.subjects.remove(pos);
        }
        if self.subjects.len() >= MAX_WAKE_SUBJECTS {
            self.subjects.remove(0);
        }
        self.subjects.push(subject);
    }

    /// Total coalesced signals folded into this entry.
    #[must_use]
    pub fn total_signals(&self) -> u32 {
        self.counts.iter().map(|&c| u32::from(c)).sum()
    }
}

/// Compact summary of a recent fact stored for [`ObservationDigest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactNote {
    /// Tick when the fact occurred.
    pub tick: u64,
    /// Primary subject entity, if any.
    pub subject: Option<Serial>,
    /// Secondary target entity, if any.
    pub target: Option<Serial>,
    /// Human-readable description of the fact.
    pub summary: String,
}

/// Quantitative wake queue & coalescing metrics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WakeMetrics {
    /// Total raw wake signals received from facts and cadences.
    pub raw_wake_signals: u64,
    /// Total coalesced wake entries dispatched to providers.
    pub coalesced_dispatches: u64,
    /// Total cadence wake signals generated.
    pub cadence_wakes: u64,
    /// Peak wake queue depth observed across ticks (`<= mind_count`).
    pub max_queue_depth: usize,
}

/// Pure, non-persisted fact-driven wake queue and cadence scheduler (`RFC-0018` §2).
#[derive(Debug, Default)]
pub struct MindScheduler {
    queue: BTreeMap<Serial, WakeEntry>,
    recent_facts: VecDeque<FactNote>,
    next_homeostasis_tick: u64,
    next_aggregate_refresh_tick: u64,
    /// Quantitative wake queue observability counters.
    pub metrics: WakeMetrics,
}

impl MindScheduler {
    /// Creates an empty scheduler.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Current number of pending coalesced entries in the wake queue.
    #[must_use]
    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }

    /// Observes a tick's raw [`Fact`] stream (before guest filtering) and enqueues bounded,
    /// coalesced wakes for affected minds. Pure: never mutates `world` or performs I/O.
    pub fn observe_facts(&mut self, facts: &[Fact], tick: u64, world: &EcsrWorld) {
        if facts.is_empty() {
            return;
        }
        for fact in facts {
            self.record_fact_note(fact, tick);
            self.route_fact_wakes(fact, tick, world);
        }
    }

    fn record_fact_note(&mut self, fact: &Fact, tick: u64) {
        let note = match fact {
            Fact::SetComponent {
                serial,
                component: SnapshotComponent::Position(pos),
            } => Some(FactNote {
                tick,
                subject: Some(*serial),
                target: None,
                summary: format!("{serial} moved to ({},{},{})", pos.0.x, pos.0.y, pos.0.z),
            }),
            Fact::SetComponent {
                serial,
                component: SnapshotComponent::Crisis(crisis),
            } => Some(FactNote {
                tick,
                subject: Some(*serial),
                target: None,
                summary: format!(
                    "crisis {serial} -> {} (intensity {})",
                    crisis.stage.as_str(),
                    crisis.intensity
                ),
            }),
            Fact::SetComponent {
                serial,
                component: SnapshotComponent::Mind(mind),
            } => Some(FactNote {
                tick,
                subject: Some(*serial),
                target: None,
                summary: format!(
                    "mind {serial} tier={} renown={}",
                    mind.tier.as_str(),
                    mind.renown
                ),
            }),
            Fact::AddRelation(rel) => {
                let target = match rel.target {
                    RelationTarget::Entity(s) => Some(s),
                    _ => None,
                };
                Some(FactNote {
                    tick,
                    subject: Some(rel.subject),
                    target,
                    summary: format!(
                        "{} {} {}",
                        rel.subject,
                        rel.kind.as_str(),
                        rel.target.object_key()
                    ),
                })
            }
            Fact::Despawn { serial } => Some(FactNote {
                tick,
                subject: Some(*serial),
                target: None,
                summary: format!("{serial} despawned"),
            }),
            _ => None,
        };
        if let Some(note) = note {
            if self.recent_facts.len() >= MAX_RECENT_FACTS {
                self.recent_facts.pop_front();
            }
            self.recent_facts.push_back(note);
        }
    }

    fn route_fact_wakes(&mut self, fact: &Fact, tick: u64, world: &EcsrWorld) {
        match fact {
            Fact::Despawn { serial } => {
                self.queue.remove(serial);
            }
            Fact::SetComponent {
                serial,
                component: SnapshotComponent::Position(pos),
            } => {
                let Ok(snap) = world.mobile_snapshot(*serial) else {
                    return;
                };
                for near in world.mobiles_in_range(snap.facet, pos.0, WAKE_PROXIMITY_RANGE) {
                    if near == *serial {
                        continue;
                    }
                    if let Ok(Some(mind)) = world.mind(near)
                        && matches!(mind.tier, MindTier::Notable | MindTier::Prominent)
                    {
                        self.enqueue_wake(near, WakeReason::NearbyMove, *serial, tick);
                    }
                }
            }
            Fact::AddRelation(rel) | Fact::RemoveRelation(rel) => {
                let extraordinary = matches!(rel.kind, RelationKind::HostileTo)
                    || matches!(
                        rel.data,
                        Some(uo_ecsr::RelationData::Opinion(score)) if score <= -500
                    )
                    || matches!(
                        rel.data,
                        Some(uo_ecsr::RelationData::Owes(amount)) if amount >= 500
                    );
                let reason = if extraordinary {
                    WakeReason::ExtraordinaryEvent
                } else {
                    WakeReason::SocialChange
                };
                let target_serial = match rel.target {
                    RelationTarget::Entity(s) => Some(s),
                    _ => None,
                };
                let subj_subject = target_serial.unwrap_or(rel.subject);
                self.maybe_wake_for_social(
                    world,
                    rel.subject,
                    reason,
                    subj_subject,
                    tick,
                    extraordinary,
                );
                if let Some(target) = target_serial {
                    self.maybe_wake_for_social(
                        world,
                        target,
                        reason,
                        rel.subject,
                        tick,
                        extraordinary,
                    );
                }
            }
            Fact::SetComponent {
                serial,
                component: SnapshotComponent::Crisis(crisis),
            } => {
                let escalating = crisis.stage >= CrisisStage::Escalation;
                for (mind_serial, mind) in world.minds() {
                    match mind.tier {
                        MindTier::Prominent => {
                            self.enqueue_wake(mind_serial, WakeReason::CrisisShift, *serial, tick);
                        }
                        MindTier::Notable | MindTier::Common if escalating => {
                            if let Ok(snap) = world.mobile_snapshot(mind_serial)
                                && snap.pos.chebyshev_distance(crisis.center) <= crisis.radius
                            {
                                self.enqueue_wake(
                                    mind_serial,
                                    WakeReason::ExtraordinaryEvent,
                                    *serial,
                                    tick,
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
            Fact::SetComponent {
                serial,
                component: SnapshotComponent::Mind(mind),
            } if matches!(mind.tier, MindTier::Notable | MindTier::Prominent)
                && mind.renown >= NOTABLE_RENOWN_THRESHOLD =>
            {
                self.enqueue_wake(*serial, WakeReason::SocialChange, *serial, tick);
            }
            _ => {}
        }
    }

    fn maybe_wake_for_social(
        &mut self,
        world: &EcsrWorld,
        actor: Serial,
        reason: WakeReason,
        subject: Serial,
        tick: u64,
        extraordinary: bool,
    ) {
        let Ok(Some(mind)) = world.mind(actor) else {
            return;
        };
        let wakes = match mind.tier {
            MindTier::Notable | MindTier::Prominent => true,
            MindTier::Common => extraordinary,
            MindTier::Inert | MindTier::Slow | MindTier::Chronicler => false,
        };
        if wakes {
            self.enqueue_wake(actor, reason, subject, tick);
        }
    }

    /// Inserts or coalesces a wake signal for `mind` (max 1 entry per mind in the queue).
    pub fn enqueue_wake(&mut self, mind: Serial, reason: WakeReason, subject: Serial, tick: u64) {
        self.metrics.raw_wake_signals = self.metrics.raw_wake_signals.saturating_add(1);
        match self.queue.get_mut(&mind) {
            Some(entry) => entry.record(reason, subject, tick),
            None => {
                self.queue
                    .insert(mind, WakeEntry::new(reason, subject, tick));
            }
        }
        self.metrics.max_queue_depth = self.metrics.max_queue_depth.max(self.queue.len());
    }

    /// Enqueues scheduled cadence wakes (`Prominent`, `Slow`, and `Notable` minds whose
    /// `plan_due_tick <= tick`). Never wakes `Inert` minds.
    pub fn enqueue_cadence_wakes(&mut self, world: &EcsrWorld, tick: u64) {
        for (serial, mind) in world.minds() {
            let cadence_eligible = matches!(
                mind.tier,
                MindTier::Prominent | MindTier::Slow | MindTier::Notable
            );
            if !cadence_eligible {
                continue;
            }
            if tick >= mind.plan_due_tick
                && tick.saturating_sub(mind.last_wake_tick) >= default_plan_cadence(mind.tier)
            {
                self.metrics.cadence_wakes = self.metrics.cadence_wakes.saturating_add(1);
                self.enqueue_wake(serial, WakeReason::CadenceDue, serial, tick);
            }
        }
    }

    /// Dispatches up to `max_dispatches` coalesced wake entries, prioritized by tier
    /// (`Slow` / `Prominent` first, deterministic tie-breaking by `newest_tick` then `Serial`),
    /// returning [`GameCommand::MindAct`] commands to execute at the tick boundary.
    pub fn dispatch_due(
        &mut self,
        world: &EcsrWorld,
        tick: u64,
        provider: &mut dyn MindProvider,
        max_dispatches: usize,
    ) -> Vec<GameCommand> {
        if self.queue.is_empty() || max_dispatches == 0 {
            return Vec::new();
        }
        let mut ranked: Vec<(Reverse<MindTier>, u64, Serial)> = self
            .queue
            .iter()
            .filter_map(|(&serial, entry)| {
                let mind = world.mind(serial).ok().flatten()?;
                if mind.tier == MindTier::Inert || mind.tier == MindTier::Chronicler {
                    return None;
                }
                Some((Reverse(mind.tier), entry.newest_tick, serial))
            })
            .collect();
        ranked.sort();

        // Drop stale entries for despawned or inert entities.
        self.queue.retain(|serial, _| {
            matches!(
                world.mind(*serial),
                Ok(Some(mind)) if !matches!(mind.tier, MindTier::Inert | MindTier::Chronicler)
            )
        });

        let mut commands = Vec::new();
        for (_, _, serial) in ranked.into_iter().take(max_dispatches) {
            let Some(entry) = self.queue.remove(&serial) else {
                continue;
            };
            let Some(digest) =
                ObservationDigest::from_world(world, serial, &entry, &self.recent_facts, tick)
            else {
                continue;
            };
            self.metrics.coalesced_dispatches = self.metrics.coalesced_dispatches.saturating_add(1);
            if let Some(decision) = provider.decide(&digest) {
                commands.push(GameCommand::MindAct {
                    mobile: serial,
                    based_on_tick: tick,
                    action: decision.action,
                    cause: decision.cause,
                });
            }
        }
        commands
    }

    /// Generates cadenced [`GameCommand::RecomputeCollectiveAggregates`] commands so `Slow`
    /// minds and digests always read fresh cached collective metrics without scanning every tick.
    pub fn aggregate_commands(&mut self, world: &EcsrWorld, tick: u64) -> Vec<GameCommand> {
        if tick < self.next_aggregate_refresh_tick {
            return Vec::new();
        }
        self.next_aggregate_refresh_tick = tick + AGGREGATE_REFRESH_PERIOD;
        world
            .collectives()
            .into_iter()
            .map(|(collective, _)| GameCommand::RecomputeCollectiveAggregates { collective })
            .collect()
    }

    /// Enforces protagonist homeostasis (`social-world.md` §2):
    /// - Promotes high-renown `Common` minds (`renown >= NOTABLE_RENOWN_THRESHOLD`) to `Notable`.
    /// - Keeps the `Prominent` mobile protagonist cast within `3..=4` via logged
    ///   [`GameCommand::SetMindTier`] promotions and demotions with legible diegetic signifiers.
    pub fn homeostasis_commands(&mut self, world: &EcsrWorld, tick: u64) -> Vec<GameCommand> {
        if tick < self.next_homeostasis_tick {
            return Vec::new();
        }
        self.next_homeostasis_tick = tick + HOMEOSTASIS_PERIOD;

        let mobile_minds: Vec<(Serial, Mind)> = world
            .minds()
            .into_iter()
            .filter(|(serial, _)| serial.is_mobile())
            .collect();

        let mut commands = Vec::new();
        // Promote extraordinary Common minds to Notable when their renown rises.
        for &(serial, mind) in &mobile_minds {
            if mind.tier == MindTier::Common && mind.renown >= NOTABLE_RENOWN_THRESHOLD {
                let name = world
                    .entity_name(serial)
                    .unwrap_or_else(|| serial.to_string());
                commands.push(GameCommand::SetMindTier {
                    mobile: serial,
                    new_tier: MindTier::Notable,
                    reason: format!(
                        "{name} earned renown {} through extraordinary events",
                        mind.renown
                    ),
                    diegetic_signifier: format!("Townsfolk speak of {name}'s deeds across Britain"),
                });
            }
        }

        let mut prominent: Vec<(Serial, Mind)> = mobile_minds
            .iter()
            .copied()
            .filter(|(_, mind)| mind.tier == MindTier::Prominent)
            .collect();

        if prominent.len() < PROMINENT_CAST_MIN {
            let needed = PROMINENT_CAST_MIN - prominent.len();
            let mut candidates: Vec<(Serial, Mind)> = mobile_minds
                .iter()
                .copied()
                .filter(|(_, mind)| matches!(mind.tier, MindTier::Notable | MindTier::Common))
                .collect();
            candidates
                .sort_by_key(|&(serial, mind)| (Reverse(mind.renown), Reverse(mind.tier), serial));
            for (serial, mind) in candidates.into_iter().take(needed) {
                let name = world
                    .entity_name(serial)
                    .unwrap_or_else(|| serial.to_string());
                commands.push(GameCommand::SetMindTier {
                    mobile: serial,
                    new_tier: MindTier::Prominent,
                    reason: format!(
                        "protagonist homeostasis below {PROMINENT_CAST_MIN}; promoted top candidate (renown={})",
                        mind.renown
                    ),
                    diegetic_signifier: format!(
                        "Heralds proclaim {name} a Champion of the realm!"
                    ),
                });
            }
        } else if prominent.len() > PROMINENT_CAST_MAX {
            let excess = prominent.len() - PROMINENT_CAST_MAX;
            prominent.sort_by_key(|&(serial, mind)| (mind.renown, mind.last_wake_tick, serial));
            for (serial, mind) in prominent.into_iter().take(excess) {
                let name = world
                    .entity_name(serial)
                    .unwrap_or_else(|| serial.to_string());
                commands.push(GameCommand::SetMindTier {
                    mobile: serial,
                    new_tier: MindTier::Notable,
                    reason: format!(
                        "protagonist homeostasis above {PROMINENT_CAST_MAX}; least active hero stepped back (renown={})",
                        mind.renown
                    ),
                    diegetic_signifier: format!(
                        "{name} retires from the front line to counsel the guild"
                    ),
                });
            }
        }

        commands
    }
}

/// Summary of nearby mobile perceived in [`ObservationDigest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestMobile {
    /// Nearby mobile serial.
    pub serial: Serial,
    /// Display name.
    pub name: String,
    /// Position.
    pub pos: Point3D,
    /// Whether this mobile is a `Prominent` protagonist.
    pub prominent: bool,
}

/// Summary of nearby ground item perceived in [`ObservationDigest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestItem {
    /// Item serial.
    pub serial: Serial,
    /// Display name.
    pub name: String,
    /// Position.
    pub pos: Point3D,
}

/// Compact representation of one social/economic relation in [`ObservationDigest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestRelation {
    /// Relation kind.
    pub kind: RelationKind,
    /// Target key (`serial:0x...` or `faction:...`).
    pub target: RelationTarget,
    /// Signed weight / debt / role summary encoded as an integer (`0` for tags).
    pub weight: i32,
}

/// Read-only, `Serial`-addressed observation digest copied out of `EcsrWorld` (`RFC-0018` §3).
/// Never holds Flecs references and uses strictly deterministic integer fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservationDigest {
    /// Tick at which the digest was captured.
    pub tick: u64,
    /// Acting entity serial.
    pub actor: Serial,
    /// Display name of the actor.
    pub name: String,
    /// Current mind tier.
    pub tier: MindTier,
    /// Current facet, if positioned.
    pub facet: Option<Facet>,
    /// Current tile position, if positioned.
    pub pos: Option<Point3D>,
    /// Accumulated renown.
    pub renown: u32,
    /// Remaining window budget on the component.
    pub budget_remaining: u16,
    /// Coalesced wake counts by reason kind.
    pub wake_counts: [u16; WakeReason::COUNT],
    /// Notable wake subjects.
    pub wake_subjects: Vec<Serial>,
    /// Nearby mobiles from the spatial grid (capped at 12).
    pub nearby_mobiles: Vec<DigestMobile>,
    /// Nearby ground items from the spatial grid (capped at 8).
    pub nearby_items: Vec<DigestItem>,
    /// Strongest social/economic relations (capped at 16).
    pub relations: Vec<DigestRelation>,
    /// Cached collective aggregates relevant to this actor (or all for `Slow` minds).
    pub collectives: Vec<(Serial, Collective)>,
    /// Active crises in the world, sorted by serial.
    pub crises: Vec<(Serial, Crisis)>,
    /// Recent relevant facts (capped at 8).
    pub recent_facts: Vec<String>,
    /// Deterministic 64-bit hash over the digest contents.
    pub digest_hash: u64,
}

impl ObservationDigest {
    /// Copies a bounded, read-only digest for `actor` out of `world`.
    #[must_use]
    pub fn from_world(
        world: &EcsrWorld,
        actor: Serial,
        wake: &WakeEntry,
        recent_facts: &VecDeque<FactNote>,
        tick: u64,
    ) -> Option<Self> {
        let mind = world.mind(actor).ok().flatten()?;
        let name = world
            .entity_name(actor)
            .unwrap_or_else(|| actor.to_string());
        let (facet, pos) = if let Ok(snap) = world.mobile_snapshot(actor) {
            (Some(snap.facet), Some(snap.pos))
        } else if let Ok(Some(crisis)) = world.crisis(actor) {
            (Some(Facet::Felucca), Some(crisis.center))
        } else {
            world
                .entity_placement(actor)
                .map_or((None, None), |(f, p)| (Some(f), Some(p)))
        };

        let mut nearby_mobiles = Vec::new();
        let mut nearby_items = Vec::new();
        if let (Some(f), Some(p)) = (facet, pos) {
            for other in world
                .mobiles_in_range(f, p, WAKE_PROXIMITY_RANGE)
                .into_iter()
                .filter(|&s| s != actor)
                .take(12)
            {
                if let Ok(snap) = world.mobile_snapshot(other) {
                    let prominent = world
                        .mind(other)
                        .ok()
                        .flatten()
                        .is_some_and(|m| m.tier == MindTier::Prominent);
                    nearby_mobiles.push(DigestMobile {
                        serial: other,
                        name: snap.name,
                        pos: snap.pos,
                        prominent,
                    });
                }
            }
            for item in world
                .items_in_range(f, p, WAKE_PROXIMITY_RANGE)
                .into_iter()
                .take(8)
            {
                if let Ok(ground) = world.ground_item(item) {
                    nearby_items.push(DigestItem {
                        serial: item,
                        name: ground.name,
                        pos: ground.pos,
                    });
                }
            }
        }

        let mut relations: Vec<DigestRelation> = world
            .social_relations_of(actor)
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                let weight = match r.data {
                    Some(uo_ecsr::RelationData::Opinion(score)) => i32::from(score),
                    Some(uo_ecsr::RelationData::Owes(amount)) => {
                        i32::try_from(amount).unwrap_or(i32::MAX)
                    }
                    Some(uo_ecsr::RelationData::CollectiveMember(role)) => role as i32 + 1,
                    None => 1,
                };
                DigestRelation {
                    kind: r.kind,
                    target: r.target,
                    weight,
                }
            })
            .collect();
        relations.sort_by_key(|r| (Reverse(r.weight.abs()), r.kind, r.target.object_key()));
        relations.truncate(16);

        let all_collectives = world.collectives();
        let collectives: Vec<(Serial, Collective)> = if mind.tier == MindTier::Slow {
            all_collectives
        } else {
            let member_of: Vec<Serial> = relations
                .iter()
                .filter(|r| r.kind == RelationKind::CollectiveMember)
                .filter_map(|r| match r.target {
                    RelationTarget::Entity(s) => Some(s),
                    _ => None,
                })
                .collect();
            all_collectives
                .into_iter()
                .filter(|(s, _)| member_of.contains(s))
                .collect()
        };

        let crises = world.crises();
        let recent_facts: Vec<String> = recent_facts
            .iter()
            .rev()
            .filter(|note| {
                note.subject == Some(actor)
                    || note.target == Some(actor)
                    || wake.subjects.iter().any(|s| note.subject == Some(*s))
                    || note.summary.starts_with("crisis ")
            })
            .take(8)
            .map(|note| format!("t{}: {}", note.tick, note.summary))
            .collect();

        let mut digest = Self {
            tick,
            actor,
            name,
            tier: mind.tier,
            facet,
            pos,
            renown: mind.renown,
            budget_remaining: mind.budget_remaining,
            wake_counts: wake.counts,
            wake_subjects: wake.subjects.clone(),
            nearby_mobiles,
            nearby_items,
            relations,
            collectives,
            crises,
            recent_facts,
            digest_hash: 0,
        };
        digest.digest_hash = digest.compute_hash();
        Some(digest)
    }

    /// Deterministic 64-bit FNV-1a hash of the digest state.
    fn compute_hash(&self) -> u64 {
        let mut h = FnvHasher::new();
        h.write_u64(self.tick);
        h.write_u32(self.actor.raw());
        h.write_str(self.tier.as_str());
        if let Some(pos) = self.pos {
            h.write_u16(pos.x);
            h.write_u16(pos.y);
            h.write_i8(pos.z);
        }
        h.write_u32(self.renown);
        for &count in &self.wake_counts {
            h.write_u16(count);
        }
        for &s in &self.wake_subjects {
            h.write_u32(s.raw());
        }
        for m in &self.nearby_mobiles {
            h.write_u32(m.serial.raw());
            h.write_u16(m.pos.x);
            h.write_u16(m.pos.y);
        }
        for r in &self.relations {
            h.write_str(r.kind.as_str());
            h.write_str(&r.target.object_key());
            h.write_i32(r.weight);
        }
        for (s, c) in &self.collectives {
            h.write_u32(s.raw());
            h.write_u16(c.threat);
            h.write_i16(c.morale);
            h.write_u64(c.wealth);
        }
        for (s, c) in &self.crises {
            h.write_u32(s.raw());
            h.write_str(c.stage.as_str());
            h.write_u16(c.intensity);
        }
        h.finish()
    }
}

/// Model-agnostic decision returned by a [`MindProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MindDecision {
    /// Action intent to submit through the command bus.
    pub action: MindAction,
    /// Legible causal record logged with `GameCommand::MindAct`.
    pub cause: CausalRecord,
}

/// Model-agnostic decision provider interface (`RFC-0006` A5, `RFC-0018` §4).
pub trait MindProvider {
    /// Provider identifier (e.g., `"rules"`, `"jev-sim"`).
    fn provider_name(&self) -> &'static str;
    /// Pinned release version (e.g., `"v1"`, `"jev-1.14.0-sim"`).
    fn release_name(&self) -> &'static str;
    /// Chooses an action and builds a legible [`CausalRecord`] from `digest`.
    fn decide(&mut self, digest: &ObservationDigest) -> Option<MindDecision>;
}

/// Deterministic zero-I/O rule engine (`provider="rules"`, `release="v1"`). Always available
/// as the base provider for `Common`/`Rules` and as fallback when model budgets exhaust.
#[derive(Debug, Default, Clone, Copy)]
pub struct RulesProvider;

impl MindProvider for RulesProvider {
    fn provider_name(&self) -> &'static str {
        "rules"
    }

    fn release_name(&self) -> &'static str {
        "v1"
    }

    fn decide(&mut self, digest: &ObservationDigest) -> Option<MindDecision> {
        decide_with_rules(digest, self.provider_name(), self.release_name())
    }
}

fn decide_with_rules(
    digest: &ObservationDigest,
    provider: &str,
    release: &str,
) -> Option<MindDecision> {
    if digest.tier == MindTier::Inert || digest.tier == MindTier::Chronicler {
        return None;
    }
    let active_crisis = digest
        .crises
        .iter()
        .find(|(_, c)| c.stage < CrisisStage::Aftermath);

    let (action, question, distribution, summary, diegetic_signifier) = match digest.tier {
        MindTier::Slow => {
            if let Some(&(crisis_serial, crisis)) = active_crisis {
                let next_stage = match crisis.stage {
                    CrisisStage::Seed => Some(CrisisStage::Escalation),
                    CrisisStage::Escalation => Some(CrisisStage::Peak),
                    CrisisStage::Peak => Some(CrisisStage::Resolution),
                    CrisisStage::Resolution => Some(CrisisStage::Aftermath),
                    CrisisStage::Aftermath => None,
                };
                let avg_threat: u32 = if digest.collectives.is_empty() {
                    0
                } else {
                    digest
                        .collectives
                        .iter()
                        .map(|(_, c)| u32::from(c.threat))
                        .sum::<u32>()
                        / u32::try_from(digest.collectives.len()).unwrap_or(1)
                };
                if let Some(stage) = next_stage
                    && digest.tick >= 40
                {
                    (
                        MindAction::AdvanceCrisis {
                            crisis: crisis_serial,
                            stage,
                        },
                        "How should the macro-crisis evolve given collective threat aggregates?",
                        vec![
                            ("AdvanceCrisis".to_string(), 8000),
                            ("Proclaim".to_string(), 2000),
                        ],
                        format!(
                            "Macro aggregates (collectives={}, avg_threat={avg_threat}) shift crisis to {}",
                            digest.collectives.len(),
                            stage.as_str()
                        ),
                        format!("Dark omens gather as the crisis enters {}", stage.as_str()),
                    )
                } else {
                    (
                        MindAction::Proclaim {
                            text: format!("{} weighs the realm's balance", digest.name),
                        },
                        "What macro sign should the slow mind issue?",
                        vec![("Proclaim".to_string(), 10000)],
                        "Slow mind observes realm stability".to_string(),
                        format!("Bells toll quietly over {}", digest.name),
                    )
                }
            } else {
                (
                    MindAction::Proclaim {
                        text: format!("{} holds watch over Britain", digest.name),
                    },
                    "What macro sign should the slow mind issue?",
                    vec![("Proclaim".to_string(), 10000)],
                    "No active crisis requires escalation".to_string(),
                    format!("{} surveys the realm in stillness", digest.name),
                )
            }
        }
        MindTier::Prominent => {
            if let Some(&(crisis_serial, crisis)) = active_crisis
                && let Some(pos) = digest.pos
            {
                if pos.chebyshev_distance(crisis.center) > 2 {
                    let dir = direction_toward(pos, crisis.center);
                    (
                        MindAction::StepToward {
                            direction: dir,
                            running: true,
                        },
                        "How does the protagonist respond to the active crisis?",
                        vec![
                            ("AdjustRenown".to_string(), 1500),
                            ("Proclaim".to_string(), 1500),
                            ("StepToward".to_string(), 7000),
                        ],
                        format!(
                            "{} advances {dir:?} toward crisis {crisis_serial}",
                            digest.name
                        ),
                        format!("{} charges {dir:?} to confront the incursion!", digest.name),
                    )
                } else {
                    (
                        MindAction::AdjustRenown {
                            target: digest.actor,
                            delta: 25,
                        },
                        "How does the protagonist rally at the crisis epicenter?",
                        vec![
                            ("AdjustRenown".to_string(), 7500),
                            ("Proclaim".to_string(), 2500),
                        ],
                        format!(
                            "{} stands firm at crisis epicenter {crisis_serial}",
                            digest.name
                        ),
                        format!("{} raises a banner at the breach!", digest.name),
                    )
                }
            } else if let Some(ally) = digest.nearby_mobiles.first() {
                (
                    MindAction::AdjustOpinion {
                        target: ally.serial,
                        delta: 40,
                    },
                    "How does the protagonist engage nearby townsfolk?",
                    vec![
                        ("AdjustOpinion".to_string(), 7000),
                        ("Proclaim".to_string(), 3000),
                    ],
                    format!("{} strengthens bond with {}", digest.name, ally.name),
                    format!(
                        "{} clasps {}'s shoulder in fellowship",
                        digest.name, ally.name
                    ),
                )
            } else {
                (
                    MindAction::Proclaim {
                        text: format!("{} keeps vigil in Britain", digest.name),
                    },
                    "How does the protagonist mark their vigil?",
                    vec![("Proclaim".to_string(), 10000)],
                    "Patrol vigil".to_string(),
                    format!("{} patrols the square", digest.name),
                )
            }
        }
        MindTier::Notable => {
            if let Some(partner) = digest.nearby_mobiles.first() {
                let already_trading = digest.relations.iter().any(|r| {
                    r.kind == RelationKind::TradesWith
                        && r.target == RelationTarget::Entity(partner.serial)
                });
                if !already_trading
                    && (digest.tick + u64::from(digest.actor.raw())).is_multiple_of(2)
                {
                    (
                        MindAction::SetTrade {
                            target: partner.serial,
                        },
                        "Should the merchant/captain formalize trade with this neighbor?",
                        vec![
                            ("AdjustOpinion".to_string(), 3000),
                            ("SetTrade".to_string(), 7000),
                        ],
                        format!("{} opens trade ledger with {}", digest.name, partner.name),
                        format!("{} strikes a trade pact with {}", digest.name, partner.name),
                    )
                } else {
                    (
                        MindAction::AdjustOpinion {
                            target: partner.serial,
                            delta: 25,
                        },
                        "How does the notable react to nearby company?",
                        vec![
                            ("AdjustOpinion".to_string(), 7500),
                            ("SetTrade".to_string(), 2500),
                        ],
                        format!("{} warms toward {}", digest.name, partner.name),
                        format!("{} greets {} warmly", digest.name, partner.name),
                    )
                }
            } else {
                (
                    MindAction::Proclaim {
                        text: format!("{} tends the ledger", digest.name),
                    },
                    "How does the notable occupy the hour?",
                    vec![("Proclaim".to_string(), 10000)],
                    "Routine civic duty".to_string(),
                    format!("{} inspects the stalls", digest.name),
                )
            }
        }
        MindTier::Common => {
            if let Some((_, crisis)) = active_crisis
                && let Some(pos) = digest.pos
            {
                let away = direction_toward(crisis.center, pos);
                (
                    MindAction::StepToward {
                        direction: away,
                        running: true,
                    },
                    "How does the townsfolk react to the extraordinary crisis?",
                    vec![
                        ("Proclaim".to_string(), 2000),
                        ("StepToward".to_string(), 8000),
                    ],
                    format!("{} retreats {away:?} from crisis hazard", digest.name),
                    format!("{} flees {away:?} shouting a warning!", digest.name),
                )
            } else {
                let neighbor = digest.nearby_mobiles.first()?;
                (
                    MindAction::AdjustOpinion {
                        target: neighbor.serial,
                        delta: 15,
                    },
                    "How does the townsfolk react to the extraordinary social shift?",
                    vec![("AdjustOpinion".to_string(), 10000)],
                    format!("{} acknowledges {}", digest.name, neighbor.name),
                    format!("{} murmurs about {}", digest.name, neighbor.name),
                )
            }
        }
        MindTier::Inert | MindTier::Chronicler => return None,
    };

    Some(MindDecision {
        action,
        cause: CausalRecord {
            provider: provider.to_string(),
            release: release.to_string(),
            question: question.to_string(),
            digest_hash: digest.digest_hash,
            distribution,
            summary,
            diegetic_signifier,
        },
    })
}

/// Hard-cap budget configuration per window (`RFC-0018` §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MindBudgetConfig {
    /// Window length in simulation ticks before window counters reset.
    pub window_ticks: u64,
    /// Hard cap per mind per window (`0` uses `digest.budget_remaining`).
    pub per_mind_cap: u16,
    /// Hard cap per tier per window.
    pub per_tier_caps: BTreeMap<MindTier, u16>,
    /// Hard cap across the entire shard per window.
    pub per_shard_cap: u32,
}

impl Default for MindBudgetConfig {
    fn default() -> Self {
        let mut per_tier_caps = BTreeMap::new();
        per_tier_caps.insert(MindTier::Inert, 0);
        per_tier_caps.insert(MindTier::Common, 4);
        per_tier_caps.insert(MindTier::Notable, 16);
        per_tier_caps.insert(MindTier::Prominent, 40);
        per_tier_caps.insert(MindTier::Slow, 8);
        per_tier_caps.insert(MindTier::Chronicler, 0);
        Self {
            window_ticks: 100,
            per_mind_cap: 10,
            per_tier_caps,
            per_shard_cap: 48,
        }
    }
}

/// Budget & degradation telemetry for [`CalibratedChoiceProvider`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BudgetMetrics {
    /// Total decisions served directly by the calibrated choice provider.
    pub calibrated_calls: u64,
    /// Total requests that degraded gracefully to `RulesProvider` due to exhausted caps.
    pub degraded_to_rules: u64,
    /// Degradations caused specifically by per-mind cap exhaustion.
    pub exhausted_mind: u64,
    /// Degradations caused specifically by per-tier cap exhaustion.
    pub exhausted_tier: u64,
    /// Degradations caused specifically by per-shard window cap exhaustion.
    pub exhausted_shard: u64,
}

/// Deterministic seeded choice-distribution provider (`provider="jev-sim"`,
/// `release="jev-1.14.0-sim"`) emitting calibrated integer basis-point distributions (`0..=10000`)
/// with hard-cap budgets that degrade gracefully to [`RulesProvider`] (`RFC-0018` §4).
#[derive(Debug, Clone)]
pub struct CalibratedChoiceProvider {
    seed: u64,
    config: MindBudgetConfig,
    current_window: u64,
    mind_usage: BTreeMap<Serial, u16>,
    tier_usage: BTreeMap<MindTier, u16>,
    shard_usage: u32,
    /// Budget consumption and fallback metrics.
    pub metrics: BudgetMetrics,
}

impl CalibratedChoiceProvider {
    /// Creates a calibrated choice provider with deterministic `seed` and `config`.
    #[must_use]
    pub fn new(seed: u64, config: MindBudgetConfig) -> Self {
        Self {
            seed,
            config,
            current_window: 0,
            mind_usage: BTreeMap::new(),
            tier_usage: BTreeMap::new(),
            shard_usage: 0,
            metrics: BudgetMetrics::default(),
        }
    }

    fn reset_window_if_needed(&mut self, tick: u64) {
        let window = tick / self.config.window_ticks.max(1);
        if window != self.current_window {
            self.current_window = window;
            self.mind_usage.clear();
            self.tier_usage.clear();
            self.shard_usage = 0;
        }
    }

    fn try_consume_budget(&mut self, digest: &ObservationDigest) -> bool {
        self.reset_window_if_needed(digest.tick);
        let mind_cap = if self.config.per_mind_cap > 0 {
            self.config.per_mind_cap.min(digest.budget_remaining.max(1))
        } else {
            digest.budget_remaining
        };
        let used_mind = self.mind_usage.get(&digest.actor).copied().unwrap_or(0);
        if digest.budget_remaining == 0 || used_mind >= mind_cap {
            self.metrics.exhausted_mind = self.metrics.exhausted_mind.saturating_add(1);
            return false;
        }
        let tier_cap = self
            .config
            .per_tier_caps
            .get(&digest.tier)
            .copied()
            .unwrap_or(0);
        let used_tier = self.tier_usage.get(&digest.tier).copied().unwrap_or(0);
        if used_tier >= tier_cap {
            self.metrics.exhausted_tier = self.metrics.exhausted_tier.saturating_add(1);
            return false;
        }
        if self.shard_usage >= self.config.per_shard_cap {
            self.metrics.exhausted_shard = self.metrics.exhausted_shard.saturating_add(1);
            return false;
        }
        self.mind_usage.insert(digest.actor, used_mind + 1);
        self.tier_usage.insert(digest.tier, used_tier + 1);
        self.shard_usage += 1;
        true
    }
}

impl MindProvider for CalibratedChoiceProvider {
    fn provider_name(&self) -> &'static str {
        "jev-sim"
    }

    fn release_name(&self) -> &'static str {
        "jev-1.14.0-sim"
    }

    fn decide(&mut self, digest: &ObservationDigest) -> Option<MindDecision> {
        if digest.tier == MindTier::Inert || digest.tier == MindTier::Chronicler {
            return None;
        }
        if !self.try_consume_budget(digest) {
            self.metrics.degraded_to_rules = self.metrics.degraded_to_rules.saturating_add(1);
            return RulesProvider.decide(digest);
        }

        self.metrics.calibrated_calls = self.metrics.calibrated_calls.saturating_add(1);
        let draw = splitmix64(
            self.seed ^ digest.digest_hash ^ digest.tick ^ u64::from(digest.actor.raw()),
        );

        let mut base = decide_with_rules(digest, self.provider_name(), self.release_name())?;
        // Build a calibrated integer basis-point distribution (0..=10000, sorted) and select
        // tactical/social variations deterministically without floating point.
        let p_primary: u16 = 5200 + u16::try_from(draw % 2301).unwrap_or(0); // 5200..=7500 bps
        let p_secondary: u16 = 1000 + u16::try_from((draw >> 16) % 1001).unwrap_or(0); // 1000..=2000 bps
        let p_tertiary: u16 = 10_000u16.saturating_sub(p_primary + p_secondary);

        let (action, dist, summary, signifier) = match digest.tier {
            MindTier::Prominent => {
                if let Some(ally) = digest.nearby_mobiles.first()
                    && draw.is_multiple_of(3)
                {
                    (
                        MindAction::AdjustRenown {
                            target: ally.serial,
                            delta: 30,
                        },
                        vec![
                            ("AdjustRenown".to_string(), p_primary),
                            ("Proclaim".to_string(), p_tertiary),
                            ("StepToward".to_string(), p_secondary),
                        ],
                        format!(
                            "Jev calibrated tactical commendation of {} (p={}bps)",
                            ally.name, p_primary
                        ),
                        format!("{} commends {} before the town!", digest.name, ally.name),
                    )
                } else if draw % 4 == 1 {
                    (
                        MindAction::Proclaim {
                            text: format!("{} rallies the defenders of Britain!", digest.name),
                        },
                        vec![
                            ("AdjustRenown".to_string(), p_secondary),
                            ("Proclaim".to_string(), p_primary),
                            ("StepToward".to_string(), p_tertiary),
                        ],
                        format!("Jev calibrated rally cry (p={}bps)", p_primary),
                        format!("{} sounds the horn of Britain!", digest.name),
                    )
                } else {
                    let mut d = base.cause.distribution;
                    d.sort_by(|a, b| a.0.cmp(&b.0));
                    return Some(MindDecision {
                        action: base.action,
                        cause: CausalRecord {
                            provider: self.provider_name().to_string(),
                            release: self.release_name().to_string(),
                            question: base.cause.question,
                            digest_hash: digest.digest_hash,
                            distribution: d,
                            summary: base.cause.summary,
                            diegetic_signifier: base.cause.diegetic_signifier,
                        },
                    });
                }
            }
            MindTier::Notable => {
                if let Some(target) = digest.nearby_mobiles.first() {
                    let op_delta = if draw.is_multiple_of(5) { -50 } else { 35 };
                    (
                        MindAction::AdjustOpinion {
                            target: target.serial,
                            delta: op_delta,
                        },
                        vec![
                            ("AdjustOpinion".to_string(), p_primary),
                            ("Proclaim".to_string(), p_tertiary),
                            ("SetTrade".to_string(), p_secondary),
                        ],
                        format!(
                            "Jev calibrated social appraisal of {} delta={} (p={}bps)",
                            target.name, op_delta, p_primary
                        ),
                        if op_delta >= 0 {
                            format!("{} nods approvingly to {}", digest.name, target.name)
                        } else {
                            format!("{} eyes {} with suspicion", digest.name, target.name)
                        },
                    )
                } else {
                    return Some(base);
                }
            }
            MindTier::Slow | MindTier::Common => {
                base.cause.distribution.sort_by(|a, b| a.0.cmp(&b.0));
                return Some(base);
            }
            MindTier::Inert | MindTier::Chronicler => return None,
        };

        let mut sorted_dist = dist;
        sorted_dist.sort_by(|a, b| a.0.cmp(&b.0));
        Some(MindDecision {
            action,
            cause: CausalRecord {
                provider: self.provider_name().to_string(),
                release: self.release_name().to_string(),
                question: base.cause.question,
                digest_hash: digest.digest_hash,
                distribution: sorted_dist,
                summary,
                diegetic_signifier: signifier,
            },
        })
    }
}

/// Deterministic integer direction from `from` toward `to`.
fn direction_toward(from: Point3D, to: Point3D) -> Direction {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    match (dx.signum(), dy.signum()) {
        (0, -1) => Direction::North,
        (1, -1) => Direction::Right,
        (1, 0) => Direction::East,
        (1, 1) => Direction::Down,
        (0, 1) => Direction::South,
        (-1, 1) => Direction::Left,
        (-1, 0) => Direction::West,
        (-1, -1) => Direction::Up,
        _ => Direction::North,
    }
}

const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Deterministic 64-bit FNV-1a hasher (seed-free across runs and platforms).
struct FnvHasher(u64);

impl FnvHasher {
    const fn new() -> Self {
        Self(0xCBF2_9CE4_8422_2325)
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01B3);
        }
    }

    fn write_str(&mut self, s: &str) {
        self.write_u64(u64::try_from(s.len()).unwrap_or(u64::MAX));
        self.write_bytes(s.as_bytes());
    }

    fn write_i8(&mut self, v: i8) {
        self.write_bytes(&[v.cast_unsigned()]);
    }

    fn write_u16(&mut self, v: u16) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_i16(&mut self, v: i16) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_i32(&mut self, v: i32) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    const fn finish(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn wake_queue_coalesces_multiple_signals_per_mind() {
        let mut world = EcsrWorld::new();
        let npc = world
            .spawn_mobile(
                "Captain",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1500, 1629, 10),
                None,
            )
            .expect("npc");
        world
            .assign_mind(npc, MindTier::Notable, 5, 100)
            .expect("mind");

        let mut sched = MindScheduler::new();
        for t in 1..=10u64 {
            let mover = Serial::new(u32::try_from(t + 10).unwrap_or(11));
            sched.enqueue_wake(npc, WakeReason::NearbyMove, mover, t);
        }
        assert_eq!(sched.queue_len(), 1, "multiple wakes coalesce into 1 entry");
        assert_eq!(sched.metrics.raw_wake_signals, 10);
        assert_eq!(sched.metrics.max_queue_depth, 1);

        let entry = sched.queue.get(&npc).expect("entry");
        assert_eq!(entry.counts[WakeReason::NearbyMove as usize], 10);
        assert_eq!(entry.subjects.len(), MAX_WAKE_SUBJECTS);
        assert_eq!(entry.newest_tick, 10);
    }

    #[test]
    fn calibrated_provider_degrades_gracefully_to_rules_on_budget_exhaustion() {
        let mut world = EcsrWorld::new();
        let hero = world
            .spawn_mobile(
                "Aldric",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1495, 1629, 10),
                None,
            )
            .expect("hero");
        let ally = world
            .spawn_mobile(
                "Brenna",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1496, 1629, 10),
                None,
            )
            .expect("ally");
        world
            .assign_mind(hero, MindTier::Prominent, 2, 10)
            .expect("mind");

        let wake = WakeEntry::new(WakeReason::CadenceDue, hero, 10);
        let recent = VecDeque::new();
        let digest =
            ObservationDigest::from_world(&world, hero, &wake, &recent, 10).expect("digest");
        assert_eq!(digest.nearby_mobiles[0].serial, ally);

        let cfg = MindBudgetConfig {
            per_mind_cap: 2,
            ..Default::default()
        };
        let mut provider = CalibratedChoiceProvider::new(0x18, cfg);

        let d1 = provider.decide(&digest).expect("d1");
        let d2 = provider.decide(&digest).expect("d2");
        let d3 = provider.decide(&digest).expect("d3");

        assert_eq!(d1.cause.provider, "jev-sim");
        assert_eq!(d2.cause.provider, "jev-sim");
        assert_eq!(d3.cause.provider, "rules");
        assert_eq!(provider.metrics.calibrated_calls, 2);
        assert_eq!(provider.metrics.degraded_to_rules, 1);
        assert_eq!(provider.metrics.exhausted_mind, 1);
    }
}
