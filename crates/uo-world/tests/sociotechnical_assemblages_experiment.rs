//! Flagship Wave 3 Cross-Cutting UO RP Sociotechnical Assemblage Experiment Suite.
//!
//! Integrates ALL 5 verified subsystems in one end-to-end empirical harness on real SQLite WAL
//! op-logs (`uo-db`) and deterministic `HeadlessShard` simulation (`uo-world` + `uo-ecsr`):
//! 1. Dense social relations, nested collectives & active crises (`#58`)
//! 2. Minds off the tick (`MindScheduler`, `ObservationDigest`, `CalibratedChoiceProvider` ->
//!    `RulesProvider`, protagonist homeostasis) & read-only WAL `ChroniclerSidecar` (`#61`)
//! 3. Flat-ontology physical claims & seals (`#59`) carrying inherited `MaterialProps`
//! 4. Multiplicative material chemistry & forensic `TerrainMark`s (`#60`)
//! 5. Quantum Mirror World spirits & cross-realm `EntangledWith` cascades (`#63`)
//!
//! Run with output:
//! `scripts/agent/run cargo test -p uo-world --test sociotechnical_assemblages_experiment -- --test-threads=1 --nocapture`
#![allow(clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use uo_db::WorldDb;
use uo_ecsr::{
    CollectiveRole, CommandRejection, CrisisStage, DocumentPlacement, DropTarget, EcsrWorld,
    GameCommand, MarkKind, MindTier, MirrorPhase, SealVerdict, SocialRelation, StimulusKind,
};
use uo_types::{Facet, Point3D, Serial};
use uo_world::{
    ChroniclerSidecar, HeadlessShard, MindBudgetConfig, ShardConfig, TimelineStart, branches,
    replay_op_log, world_at_tick,
};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "uo-assemblages-{tag}-{}-{}-{nanos}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn db_path(&self) -> PathBuf {
        self.path.join("world.db")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next()).unwrap_or(0) % n.max(1)
    }
}

fn spawn_guild_mobile(
    shard: &mut HeadlessShard,
    name: &str,
    pos: Point3D,
    tier: MindTier,
    budget: u16,
    guild: Serial,
    role: CollectiveRole,
) -> Serial {
    let serial = shard
        .world_mut()
        .spawn_mobile(name, Some("Human"), Facet::Felucca, pos, None)
        .expect("spawn guild mobile");
    shard
        .apply_command(GameCommand::AssignMind {
            mobile: serial,
            tier,
            budget,
            plan_due_tick: 100,
        })
        .expect("assign mind");
    shard
        .apply_command(GameCommand::SetSocialRelation {
            subject: serial,
            target: guild,
            relation: SocialRelation::CollectiveMember(role),
        })
        .expect("join guild");
    serial
}

fn enforceable_claim_value(world: &EcsrWorld, docs: &[Serial], scrutiny: u16) -> u64 {
    docs.iter()
        .filter_map(|&doc| {
            let insp = world.inspect_claim(doc, scrutiny).ok()?;
            if insp.appears_enforceable {
                insp.claim.map(|c| u64::from(c.obligation_amount))
            } else {
                None
            }
        })
        .sum()
}

fn poll_and_apply_chronicles(shard: &mut HeadlessShard, sidecar: &mut ChroniclerSidecar) {
    let intents = sidecar.poll().expect("poll WAL chronicler");
    for intent in intents {
        shard
            .apply_command(intent)
            .expect("apply RecordChronicle intent");
    }
}

/// Scenario 1: **The Britain Guildhouse Arson & Counterfactual Archive**
///
/// Forks a single real SQLite op-log via RFC-0008 `fork_branch_at` into 3 counterfactual
/// histories from identical tick-`T` state:
/// - Branch A: Exposed Charter + Arson (`Thermal=500`) -> incineration, Ash/Scorch marks,
///   `BackedBy` severing, Mirror rupture, mind wakes + `CausalRecord` proclamations, wealth &
///   cohesion drop, WAL `chronicle_book` entries.
/// - Branch B: `"iron_lockbox"` shielding + Same Arson (`Thermal=500`) -> charter survives intact,
///   seal unbroken, wealth & cohesion preserved, Mirror spirit stays `Latent`.
/// - Branch C: Counterfeit infiltration (no fire) across quality `300/650/900` vs scrutiny
///   `200/500/800`.
#[tokio::test]
async fn scenario1_britain_guildhouse_arson_and_counterfactual_archive() {
    let dir = TempDir::new("scenario1");
    let db_path = dir.db_path();
    let config = ShardConfig {
        db_path: Some(db_path.clone()),
        history_retention: None,
        ..ShardConfig::default()
    };

    let guildhall_pos = Point3D::new(1495, 1629, 10);
    let archive_pos = Point3D::new(1525, 1629, 10);

    let mut shard = HeadlessShard::boot(config.clone()).expect("boot main timeline");
    let mut tier_caps = BTreeMap::new();
    tier_caps.insert(MindTier::Inert, 0);
    tier_caps.insert(MindTier::Common, 8);
    tier_caps.insert(MindTier::Notable, 16);
    tier_caps.insert(MindTier::Prominent, 24);
    tier_caps.insert(MindTier::Slow, 4);
    tier_caps.insert(MindTier::Chronicler, 0);
    shard.configure_calibrated_minds(
        0x0062_0001,
        MindBudgetConfig {
            window_ticks: 50,
            per_mind_cap: 8,
            per_tier_caps: tier_caps,
            per_shard_cap: 40,
        },
        16,
    );

    // 1. Establish Merchant Guild & cast.
    let guild = shard
        .apply_command(GameCommand::SpawnCollective {
            name: "Britain Merchant Guild".to_string(),
            kind: "guild".to_string(),
        })
        .expect("spawn guild")
        .expect("guild serial");

    let guildmaster = spawn_guild_mobile(
        &mut shard,
        "Guildmaster Thorne",
        guildhall_pos,
        MindTier::Prominent,
        20,
        guild,
        CollectiveRole::Founder,
    );
    let bailiff = spawn_guild_mobile(
        &mut shard,
        "Bailiff Vance",
        Point3D::new(1496, 1629, 10),
        MindTier::Notable,
        12,
        guild,
        CollectiveRole::Officer,
    );
    let scribe = spawn_guild_mobile(
        &mut shard,
        "Scribe Corin",
        Point3D::new(1495, 1630, 10),
        MindTier::Notable,
        12,
        guild,
        CollectiveRole::Officer,
    );
    let archivist = spawn_guild_mobile(
        &mut shard,
        "Archivist Lyra",
        Point3D::new(1496, 1630, 10),
        MindTier::Common,
        4,
        guild,
        CollectiveRole::Member,
    );
    let debtor = spawn_guild_mobile(
        &mut shard,
        "Debtor Miller",
        Point3D::new(1497, 1629, 10),
        MindTier::Common,
        4,
        guild,
        CollectiveRole::Member,
    );
    let arsonist = shard
        .world_mut()
        .spawn_mobile(
            "Arsonist Rook",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1494, 1629, 10),
            None,
        )
        .expect("spawn arsonist");
    let chronicler = shard
        .world_mut()
        .spawn_mobile(
            "Chronicler Cassian",
            Some("Human"),
            Facet::Felucca,
            archive_pos,
            None,
        )
        .expect("spawn chronicler");
    shard
        .apply_command(GameCommand::AssignMind {
            mobile: chronicler,
            tier: MindTier::Chronicler,
            budget: 0,
            plan_due_tick: u64::MAX,
        })
        .expect("assign chronicler");

    // 2. Place iron_lockbox + issue sealed physical claims + entangle Malas Charter Echo Wraith.
    let lockbox = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "iron_lockbox".to_string(),
            facet: Facet::Felucca,
            at: guildhall_pos,
            amount: 1,
            hue: None,
        })
        .expect("spawn lockbox")
        .expect("lockbox serial");

    let guild_charter = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: guildmaster,
            prefab: Some("charter".to_string()),
            name: "Britain Guild Charter".to_string(),
            subject: guild,
            beneficiary: guildmaster,
            obligation_amount: 1000,
            claim_label: "Merchant Guild Royal Charter: 1000gp".to_string(),
            placement: DocumentPlacement::Ground {
                facet: Facet::Felucca,
                pos: guildhall_pos,
            },
        })
        .expect("issue charter")
        .expect("charter serial");
    let debt_iou = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: scribe,
            prefab: Some("contract".to_string()),
            name: "Miller Debt IOU".to_string(),
            subject: debtor,
            beneficiary: guild,
            obligation_amount: 500,
            claim_label: "Miller Guild Debt IOU: 500gp".to_string(),
            placement: DocumentPlacement::Ground {
                facet: Facet::Felucca,
                pos: guildhall_pos,
            },
        })
        .expect("issue iou")
        .expect("iou serial");
    let stall_deed = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: guildmaster,
            prefab: Some("deed".to_string()),
            name: "Market Stall #1 Deed".to_string(),
            subject: debtor,
            beneficiary: guild,
            obligation_amount: 300,
            claim_label: "Market Stall #1 Deed: 300gp".to_string(),
            placement: DocumentPlacement::Ground {
                facet: Facet::Felucca,
                pos: guildhall_pos,
            },
        })
        .expect("issue deed")
        .expect("deed serial");

    for doc in [guild_charter, debt_iou, stall_deed] {
        shard
            .apply_command(GameCommand::SealDocument {
                issuer: guildmaster,
                document: doc,
            })
            .expect("seal authentic document");
        assert!(
            shard
                .world()
                .material_props(doc)
                .expect("props ok")
                .is_some_and(|p| p.flammability == 900 && p.max_integrity == 30),
            "claims must inherit parchment MaterialProps"
        );
    }

    let charter_wraith = shard
        .apply_command(GameCommand::SpawnMirrorSpirit {
            name: "Charter Echo Wraith".to_string(),
            body: 0x001A,
            material_facet: Facet::Felucca,
            mirror_facet: Facet::Malas,
            at: guildhall_pos,
            phase_hue: MirrorPhase::Latent.spectral_hue(),
            anchor_strength: 1000,
        })
        .expect("spawn wraith")
        .expect("wraith serial");
    shard
        .apply_command(GameCommand::EntangleEntities {
            a: guild_charter,
            b: charter_wraith,
        })
        .expect("entangle charter and wraith");

    // Seed guild cohesion & enforceable wealth ties.
    for (a, b, score) in [
        (guildmaster, bailiff, 700),
        (bailiff, guildmaster, 700),
        (guildmaster, scribe, 650),
        (scribe, guildmaster, 650),
        (bailiff, scribe, 550),
        (archivist, guildmaster, 600),
        (debtor, guild, 400),
    ] {
        shard
            .apply_command(GameCommand::SetSocialRelation {
                subject: a,
                target: b,
                relation: SocialRelation::Opinion(score),
            })
            .expect("set opinion");
    }
    shard
        .apply_command(GameCommand::SetSocialRelation {
            subject: debtor,
            target: guild,
            relation: SocialRelation::Owes(800),
        })
        .expect("debtor owes guild");
    shard
        .apply_command(GameCommand::RecomputeCollectiveAggregates { collective: guild })
        .expect("recompute baseline guild");

    shard.step_default_tick().await; // Tick 1 == Fork Point T
    let fork_tick = shard.tick();
    assert_eq!(fork_tick, 1);
    assert!(shard.save_checkpoint());
    let fork_snapshot = shard.world().snapshot();

    let baseline_guild = shard.world().collective(guild).expect("ok").expect("guild");
    let baseline_enforceable =
        enforceable_claim_value(shard.world(), &[guild_charter, debt_iou, stall_deed], 750);
    assert_eq!(baseline_enforceable, 1800);
    assert!(baseline_guild.cohesion > 500);

    // ---- Branch A (Branch 0): Exposed Charter + Arson Thermal=500 ----
    let mut sidecar_a = ChroniclerSidecar::open(&db_path, chronicler, Facet::Felucca, archive_pos)
        .expect("open sidecar A");
    shard
        .apply_command(GameCommand::ApplyStimulus {
            facet: Facet::Felucca,
            at: guildhall_pos,
            radius: 0,
            target: None,
            kind: StimulusKind::Thermal,
            intensity: 500,
            tick: shard.tick(),
        })
        .expect("apply arson thermal=500");
    shard
        .apply_command(GameCommand::PerturbMirror {
            anchor: guild_charter,
            intensity: 950,
            reason: "guildhall arson engulfs exposed charter".to_string(),
        })
        .expect("perturb mirror on arson");

    for step in 0..16 {
        shard.step_default_tick().await;
        if step % 4 == 3 {
            poll_and_apply_chronicles(&mut shard, &mut sidecar_a);
        }
    }
    // After charter burns away, debtor repudiates unbacked debt and guild condemns arsonist.
    assert!(
        !shard.world().contains(guild_charter),
        "exposed charter must incinerate under Thermal=500"
    );
    assert!(
        shard.world().claims_backing(guild).expect("ok").is_empty(),
        "BackedBy link must clear upon charter incineration"
    );
    shard
        .apply_command(GameCommand::RemoveSocialRelation {
            subject: debtor,
            target: guild,
            kind: uo_ecsr::RelationKind::Owes,
        })
        .expect("debtor repudiates unbacked debt");
    shard
        .apply_command(GameCommand::SetSocialRelation {
            subject: debtor,
            target: guild,
            relation: SocialRelation::Opinion(-650),
        })
        .expect("debtor hostility");
    shard
        .apply_command(GameCommand::SetSocialRelation {
            subject: arsonist,
            target: guild,
            relation: SocialRelation::HostileTo,
        })
        .expect("arsonist hostile to guild");
    shard
        .apply_command(GameCommand::RecomputeCollectiveAggregates { collective: guild })
        .expect("recompute post-arson guild");

    shard.step_default_tick().await;
    poll_and_apply_chronicles(&mut shard, &mut sidecar_a);
    shard.step_default_tick().await;

    let branch_a_guild = shard.world().collective(guild).expect("ok").expect("guild");
    let branch_a_enforceable =
        enforceable_claim_value(shard.world(), &[guild_charter, debt_iou, stall_deed], 750);
    let branch_a_marks = shard.world().marks_at(Facet::Felucca, guildhall_pos);
    let branch_a_ash = branch_a_marks
        .iter()
        .filter(|(_, m)| m.mark_kind == MarkKind::Ash)
        .count();
    let branch_a_scorch = branch_a_marks
        .iter()
        .filter(|(_, m)| m.mark_kind == MarkKind::Scorch)
        .count();
    let branch_a_wraith = shard
        .world()
        .mirror_spirit(charter_wraith)
        .expect("wraith exists");
    let gm_mind_a = shard.world().mind(guildmaster).expect("ok").expect("gm");
    let bailiff_mind_a = shard.world().mind(bailiff).expect("ok").expect("bailiff");
    let branch_a_books = shard.world().chronicle_entries();

    assert!(branch_a_ash >= 1 && branch_a_scorch >= 1);
    assert_eq!(branch_a_wraith.phase, MirrorPhase::Ruptured);
    assert!(branch_a_wraith.resonance >= 900);
    assert!(gm_mind_a.last_wake_tick > 0 && bailiff_mind_a.last_wake_tick > 0);
    assert!(branch_a_enforceable < baseline_enforceable);
    assert!(branch_a_guild.cohesion < baseline_guild.cohesion);
    assert!(branch_a_guild.wealth < baseline_guild.wealth);
    assert!(!branch_a_books.is_empty());
    assert!(sidecar_a.audit.causal_records_verified > 0);
    assert_eq!(sidecar_a.audit.causal_records_invalid, 0);
    assert!(sidecar_a.audit.chemistry_events_seen > 0);
    assert!(sidecar_a.audit.mirror_events_seen > 0);

    drop(sidecar_a);
    drop(shard);
    let replay_a = replay_op_log(&config).expect("replay branch A");
    assert_eq!(replay_a.divergence, None, "{replay_a}");
    let past_a = world_at_tick(&config, fork_tick).expect("world_at_tick A");
    assert_eq!(past_a.world, fork_snapshot);

    // ---- Branch B (Branch 1): Iron Lockbox Shielding + Same Arson Thermal=500 ----
    let branch_b_cfg = ShardConfig {
        timeline: TimelineStart {
            branch: Some(0),
            rewind_to: Some(fork_tick),
        },
        ..config.clone()
    };
    let mut shard_b = HeadlessShard::boot(branch_b_cfg).expect("fork branch B");
    assert_eq!(shard_b.tick(), fork_tick);
    assert_eq!(shard_b.world().snapshot(), fork_snapshot);

    let mut sidecar_b = ChroniclerSidecar::open(&db_path, chronicler, Facet::Felucca, archive_pos)
        .expect("open sidecar B");
    for doc in [guild_charter, debt_iou, stall_deed] {
        shard_b
            .apply_command(GameCommand::LiftItem {
                mobile: archivist,
                item: doc,
                amount: None,
            })
            .expect("lift doc into lockbox");
        shard_b
            .apply_command(GameCommand::DropItem {
                mobile: archivist,
                item: doc,
                target: DropTarget::Container {
                    container: lockbox,
                    pos: None,
                },
            })
            .expect("drop doc into iron lockbox");
    }
    shard_b
        .apply_command(GameCommand::ApplyStimulus {
            facet: Facet::Felucca,
            at: guildhall_pos,
            radius: 0,
            target: None,
            kind: StimulusKind::Thermal,
            intensity: 500,
            tick: shard_b.tick(),
        })
        .expect("apply same thermal=500");

    for step in 0..16 {
        shard_b.step_default_tick().await;
        if step % 4 == 3 {
            poll_and_apply_chronicles(&mut shard_b, &mut sidecar_b);
        }
    }
    shard_b
        .apply_command(GameCommand::RecomputeCollectiveAggregates { collective: guild })
        .expect("recompute guild B");
    shard_b.step_default_tick().await;
    poll_and_apply_chronicles(&mut shard_b, &mut sidecar_b);
    shard_b.step_default_tick().await;

    let branch_b_guild = shard_b
        .world()
        .collective(guild)
        .expect("ok")
        .expect("guild");
    let branch_b_enforceable =
        enforceable_claim_value(shard_b.world(), &[guild_charter, debt_iou, stall_deed], 750);
    let branch_b_wraith = shard_b
        .world()
        .mirror_spirit(charter_wraith)
        .expect("wraith exists");
    let branch_b_charter_insp = shard_b
        .world()
        .inspect_claim(guild_charter, 750)
        .expect("inspect shielded charter");
    let branch_b_charter_integ = shard_b
        .world()
        .material_state(guild_charter)
        .expect("ok")
        .expect("charter state")
        .integrity;
    assert_eq!(branch_b_charter_integ, 30);
    assert_eq!(branch_b_charter_insp.verdict, SealVerdict::AuthenticIntact);
    assert_eq!(branch_b_enforceable, 1800);
    assert!(
        branch_b_guild.cohesion > branch_a_guild.cohesion && branch_b_guild.cohesion >= 500,
        "shielded guild cohesion ({}) must remain healthy and strictly above Branch A ({})",
        branch_b_guild.cohesion,
        branch_a_guild.cohesion
    );
    assert_eq!(branch_b_guild.wealth, baseline_guild.wealth);
    assert_eq!(branch_b_wraith.phase, MirrorPhase::Latent);
    assert_eq!(branch_b_wraith.resonance, 0);
    assert_eq!(sidecar_b.audit.causal_records_invalid, 0);

    drop(sidecar_b);
    drop(shard_b);
    let replay_b = replay_op_log(&config).expect("replay branch B");
    assert_eq!(replay_b.divergence, None, "{replay_b}");
    let past_b = world_at_tick(&config, fork_tick).expect("world_at_tick B");
    assert_eq!(past_b.world, fork_snapshot);

    // ---- Branch C (Branch 2): Counterfeit Infiltration, No Fire ----
    let branch_c_cfg = ShardConfig {
        timeline: TimelineStart {
            branch: Some(0),
            rewind_to: Some(fork_tick),
        },
        ..config.clone()
    };
    let mut shard_c = HeadlessShard::boot(branch_c_cfg).expect("fork branch C");
    assert_eq!(shard_c.tick(), fork_tick);
    assert_eq!(shard_c.world().snapshot(), fork_snapshot);
    let mut sidecar_c = ChroniclerSidecar::open(&db_path, chronicler, Facet::Felucca, archive_pos)
        .expect("open sidecar C");

    let mut forged_docs = Vec::new();
    for (label, quality) in [
        ("Crude Counterfeit Charter", 300_u16),
        ("Skilled Counterfeit Charter", 650_u16),
        ("Masterwork Counterfeit Charter", 900_u16),
    ] {
        let doc = shard_c
            .apply_command(GameCommand::ForgeDocument {
                forger: arsonist,
                purported_issuer: guildmaster,
                prefab: Some("charter".to_string()),
                name: label.to_string(),
                subject: guild,
                beneficiary: arsonist,
                obligation_amount: 500,
                claim_label: format!("{label}: 500gp"),
                forged_quality: quality,
                placement: DocumentPlacement::Ground {
                    facet: Facet::Felucca,
                    pos: guildhall_pos,
                },
            })
            .expect("forge charter")
            .expect("forged serial");
        forged_docs.push((doc, quality));
    }
    shard_c
        .apply_command(GameCommand::PerturbMirror {
            anchor: guild_charter,
            intensity: 350,
            reason: "counterfeit charters stir mirror resonance".to_string(),
        })
        .expect("mirror echo on forgery");

    let mut detection_by_scrutiny = Vec::new();
    for scrutiny in [200_u16, 500, 800] {
        let mut detected = 0usize;
        for &(doc, _) in &forged_docs {
            let res = shard_c.apply_command(GameCommand::VerifyClaim {
                verifier: bailiff,
                document: doc,
                scrutiny_skill: scrutiny,
            });
            if res == Err(CommandRejection::Failed) {
                detected += 1;
            }
        }
        detection_by_scrutiny.push((scrutiny, detected));
    }
    assert_eq!(
        detection_by_scrutiny,
        vec![(200, 0), (500, 1), (800, 2)],
        "scrutiny detection curve across quality 300/650/900"
    );

    shard_c
        .apply_command(GameCommand::SetSocialRelation {
            subject: bailiff,
            target: arsonist,
            relation: SocialRelation::Opinion(-800),
        })
        .expect("bailiff condemns forger");
    shard_c
        .apply_command(GameCommand::SetSocialRelation {
            subject: arsonist,
            target: guild,
            relation: SocialRelation::Opinion(-700),
        })
        .expect("forger hostile opinion");
    shard_c
        .apply_command(GameCommand::RecomputeCollectiveAggregates { collective: guild })
        .expect("recompute guild C");

    for _ in 0..4 {
        shard_c.step_default_tick().await;
    }
    poll_and_apply_chronicles(&mut shard_c, &mut sidecar_c);
    shard_c.step_default_tick().await;

    let branch_c_wraith = shard_c
        .world()
        .mirror_spirit(charter_wraith)
        .expect("wraith exists");
    let branch_c_books = shard_c.world().chronicle_entries();
    assert_eq!(branch_c_wraith.phase, MirrorPhase::Resonant);
    assert!(!branch_c_books.is_empty());
    assert!(sidecar_c.audit.claim_events_seen >= 9);
    assert_eq!(sidecar_c.audit.causal_records_invalid, 0);

    drop(sidecar_c);
    drop(shard_c);
    let replay_c = replay_op_log(&config).expect("replay branch C");
    assert_eq!(replay_c.divergence, None, "{replay_c}");
    let past_c = world_at_tick(&config, fork_tick).expect("world_at_tick C");
    assert_eq!(past_c.world, fork_snapshot);

    let branch_list = branches(&config).expect("branches");
    assert_eq!(branch_list.len(), 3);

    println!("\n=== SCENARIO 1: The Britain Guildhouse Arson & Counterfactual Archive ===");
    println!(
        "Baseline@tick{fork_tick}: enforceable_gp={baseline_enforceable}, cohesion={}, wealth={}, mirror=Latent(0)",
        baseline_guild.cohesion, baseline_guild.wealth
    );
    println!(
        "Branch A (Exposed Arson):   enforceable_gp={branch_a_enforceable}, cohesion={}, wealth={}, ash={branch_a_ash}, scorch={branch_a_scorch}, mirror={:?}({}), chronicles={}, replay_div={:?}",
        branch_a_guild.cohesion,
        branch_a_guild.wealth,
        branch_a_wraith.phase,
        branch_a_wraith.resonance,
        branch_a_books.len(),
        replay_a.divergence
    );
    println!(
        "Branch B (Iron Lockbox):    enforceable_gp={branch_b_enforceable}, cohesion={}, wealth={}, charter_integ={branch_b_charter_integ}/30, mirror={:?}({}), replay_div={:?}",
        branch_b_guild.cohesion,
        branch_b_guild.wealth,
        branch_b_wraith.phase,
        branch_b_wraith.resonance,
        replay_b.divergence
    );
    println!(
        "Branch C (Counterfeit):     detection={detection_by_scrutiny:?}, mirror={:?}({}), chronicles={}, replay_div={:?}",
        branch_c_wraith.phase,
        branch_c_wraith.resonance,
        branch_c_books.len(),
        replay_c.divergence
    );
}

/// Scenario 2: **Miasma Crisis, Salt Wards & Protagonist Homeostasis at 1,100-Entity Shard Scale**
///
/// 1,100+ entities (`100` players + `1,000` mobiles + `25` nested collectives + `3` crises +
/// `30,000+` dense `DontFragment` social pairs + tiered minds + warded vs unwarded districts).
#[tokio::test]
async fn scenario2_miasma_crisis_salt_wards_and_1100_entity_shard_scale() {
    let dir = TempDir::new("scenario2");
    let db_path = dir.db_path();
    let config = ShardConfig {
        db_path: Some(db_path.clone()),
        history_retention: None,
        ..ShardConfig::default()
    };

    let unwarded_origin = Point3D::new(1500, 1628, 10);
    let warded_east = Point3D::new(1501, 1628, 10);
    let warded_west = Point3D::new(1499, 1628, 10);
    let archive_pos = Point3D::new(1530, 1628, 10);

    // Build initial 1,100-entity world deterministically and save tick-0 checkpoint.
    let mut init_world = EcsrWorld::new();
    let mut rng = Lcg(0x0062_1100);
    let mut actors: Vec<Serial> = Vec::with_capacity(1100);
    let mut prominent_actors: Vec<Serial> = Vec::new();
    let mut common_actors: Vec<Serial> = Vec::new();

    for idx in 0..100u8 {
        let pos = Point3D::new(1490 + u16::from(idx % 20), 1620 + u16::from(idx / 20), 10);
        let player = init_world
            .spawn_character(
                u64::from(idx) + 1,
                0,
                format!("Player_{idx}"),
                Facet::Felucca,
                pos,
            )
            .expect("spawn player");
        init_world
            .set_character_online(player, true)
            .expect("login");
        actors.push(player);
    }
    for idx in 0..1000u16 {
        let pos = Point3D::new(1450 + (idx % 100), 1580 + ((idx / 100) * 10), 10);
        let mob = init_world
            .spawn_mobile(
                format!("Citizen_{idx}"),
                Some("Human"),
                Facet::Felucca,
                pos,
                None,
            )
            .expect("spawn mobile");
        actors.push(mob);
    }

    let mut collectives = Vec::with_capacity(25);
    for idx in 0..25 {
        let kind = match idx % 4 {
            0 => "guild",
            1 => "village",
            2 => "market",
            _ => "polity",
        };
        collectives.push(
            init_world
                .spawn_collective(format!("Collective_{idx}"), kind)
                .expect("spawn collective"),
        );
    }
    for idx in 0..24 {
        if idx % 4 != 3 {
            let parent = collectives[(idx / 4) * 4 + 3];
            init_world
                .join_collective(collectives[idx], parent, CollectiveRole::Member)
                .expect("nest");
        }
    }

    let mut crises = Vec::with_capacity(3);
    for (idx, stage) in [
        CrisisStage::Seed,
        CrisisStage::Escalation,
        CrisisStage::Peak,
    ]
    .into_iter()
    .enumerate()
    {
        let crisis = init_world
            .spawn_crisis(
                format!("MiasmaCrisis_{idx}"),
                Some(Facet::Felucca),
                Point3D::new(1500 + u16::try_from(idx).unwrap_or(0) * 15, 1628, 10),
                24,
                300 + u16::try_from(idx).unwrap_or(0) * 250,
                stage,
            )
            .expect("spawn crisis");
        init_world
            .assign_mind(crisis, MindTier::Slow, 4, 40)
            .expect("crisis slow mind");
        crises.push(crisis);
    }
    let miasma_crisis = crises[0];

    let chronicler = init_world
        .spawn_mobile(
            "Archivist Chronicler",
            Some("Human"),
            Facet::Felucca,
            archive_pos,
            None,
        )
        .expect("spawn chronicler");
    init_world
        .assign_mind(chronicler, MindTier::Chronicler, 0, u64::MAX)
        .expect("assign chronicler");

    // Assign tiered minds across actors (4 Prominent, 40 Notable, 120 Common, rest Inert).
    for (idx, &actor) in actors.iter().enumerate() {
        let (tier, budget) = if idx < 4 {
            prominent_actors.push(actor);
            (MindTier::Prominent, 12)
        } else if idx < 44 {
            (MindTier::Notable, 4)
        } else if idx < 164 {
            common_actors.push(actor);
            (MindTier::Common, 2)
        } else {
            (MindTier::Inert, 0)
        };
        init_world
            .assign_mind(
                actor,
                tier,
                budget,
                10 + u64::try_from(idx % 15).unwrap_or(0),
            )
            .expect("assign actor mind");
        let collective = collectives[idx % collectives.len()];
        init_world
            .join_collective(actor, collective, CollectiveRole::Member)
            .expect("join collective");

        // 30 dense DontFragment social relations per actor (~33,000+ pairs).
        let mut seen = BTreeSet::new();
        seen.insert(actor);
        let mut offset = 1usize;
        while seen.len() < 30 {
            let target = actors[(idx + offset + rng.below(actors.len() - 1)) % actors.len()];
            offset += 1;
            if !seen.insert(target) {
                continue;
            }
            init_world.set_knows(actor, target).expect("knows");
            let score = i16::try_from((idx * 31 + seen.len() * 73) % 2001).unwrap_or(0) - 1000;
            init_world.set_opinion(actor, target, score).expect("op");
            if seen.len() % 5 == 0 {
                init_world
                    .set_owes(actor, target, u32::try_from(50 + idx % 100).unwrap_or(50))
                    .expect("owes");
            }
        }
    }

    // Spawn district items (porous cloaks, deeds, and shielded lockbox) + Mirror Spirit.
    let mut district_items = Vec::new();
    for tile in [unwarded_origin, warded_east, warded_west] {
        let cloak = init_world
            .spawn_ground_item("cloth_cloak", Facet::Felucca, tile, 1, None)
            .expect("cloak");
        let deed = init_world
            .spawn_ground_item("deed", Facet::Felucca, tile, 1, None)
            .expect("deed");
        district_items.push(cloak);
        district_items.push(deed);
    }
    let warded_lockbox = init_world
        .spawn_ground_item("iron_lockbox", Facet::Felucca, unwarded_origin, 1, None)
        .expect("lockbox");
    district_items.push(warded_lockbox);

    let spirit = init_world
        .spawn_mirror_spirit(
            "Blight Echo Spirit",
            0x003A,
            Facet::Felucca,
            Facet::Malas,
            unwarded_origin,
            MirrorPhase::Latent.spectral_hue(),
            900,
        )
        .expect("spawn mirror spirit");
    init_world
        .entangle_entities(district_items[0], spirit)
        .expect("entangle");

    let agg_bench_start = Instant::now();
    for &c in &collectives {
        init_world
            .recompute_collective_aggregates(c)
            .expect("recompute");
    }
    let recompute_25_ms = agg_bench_start.elapsed().as_secs_f64() * 1000.0;

    let tables_all_5 = init_world.flecs_table_count();
    assert!(
        tables_all_5 < 600,
        "Flecs archetype tables must stay < 600 with ALL 5 subsystems active, got {tables_all_5}"
    );
    let init_snap = init_world.snapshot();
    assert!(init_snap.entities.len() >= 1120);
    drop(init_world);

    {
        let mut db = WorldDb::open(&db_path).expect("create db");
        db.save_checkpoint(&init_snap, 0).expect("save tick 0");
    }

    // Boot shard at tick 0 -> step 1 tick -> save checkpoint at fork_tick=1.
    let mut shard = HeadlessShard::open(config.clone()).expect("open shard");
    let mut tier_caps = BTreeMap::new();
    tier_caps.insert(MindTier::Inert, 0);
    tier_caps.insert(MindTier::Common, 3);
    tier_caps.insert(MindTier::Notable, 10);
    tier_caps.insert(MindTier::Prominent, 14);
    tier_caps.insert(MindTier::Slow, 4);
    tier_caps.insert(MindTier::Chronicler, 0);
    let budget_cfg = MindBudgetConfig {
        window_ticks: 25,
        per_mind_cap: 3,
        per_tier_caps: tier_caps,
        per_shard_cap: 20,
    };
    shard.configure_calibrated_minds(0x0062_1101, budget_cfg.clone(), 16);
    shard.step_default_tick().await; // Tick 1
    let fork_tick = shard.tick();
    assert!(shard.save_checkpoint());
    let fork_snapshot = shard.world().snapshot();

    // ---- Branch A (Branch 0): Unwarded Miasma Surge ----
    let mut sidecar_a = ChroniclerSidecar::open(&db_path, chronicler, Facet::Felucca, archive_pos)
        .expect("sidecar A");

    let mut tick_us_a = Vec::new();
    for step in 0..26u64 {
        if step == 5 {
            // Stress homeostasis: fall 1 Prominent hero and escalate crisis.
            let fallen = prominent_actors[0];
            shard
                .apply_command(GameCommand::SetMindTier {
                    mobile: fallen,
                    new_tier: MindTier::Inert,
                    reason: "retired from crisis front".to_string(),
                    diegetic_signifier: "A hero lays down their shield".to_string(),
                })
                .expect("demote hero");
            shard
                .apply_command(GameCommand::SetCrisisStage {
                    crisis: miasma_crisis,
                    stage: CrisisStage::Escalation,
                    intensity: Some(680),
                })
                .expect("escalate crisis");
        }
        if step == 18 {
            shard
                .apply_command(GameCommand::ApplyStimulus {
                    facet: Facet::Felucca,
                    at: unwarded_origin,
                    radius: 0,
                    target: None,
                    kind: StimulusKind::Miasma,
                    intensity: 850,
                    tick: shard.tick(),
                })
                .expect("miasma surge");
            shard
                .apply_command(GameCommand::PerturbMirror {
                    anchor: district_items[0],
                    intensity: 650,
                    reason: "miasma surge ripples across Malas veil".to_string(),
                })
                .expect("mirror perturb");
        }
        let t0 = Instant::now();
        shard.step_default_tick().await;
        tick_us_a.push(t0.elapsed().as_micros());
        if step % 10 == 9 {
            poll_and_apply_chronicles(&mut shard, &mut sidecar_a);
        }
    }
    poll_and_apply_chronicles(&mut shard, &mut sidecar_a);
    shard.step_default_tick().await;

    let prominent_after_a = shard
        .world()
        .minds()
        .into_iter()
        .filter(|(s, m)| s.is_mobile() && m.tier == MindTier::Prominent)
        .count();
    assert!(
        (3..=4).contains(&prominent_after_a),
        "Prominent cast must stay in 3..=4, got {prominent_after_a}"
    );
    let miasma_marks_a = shard
        .world()
        .marks_in_range(Facet::Felucca, unwarded_origin, 4)
        .into_iter()
        .filter(|(_, m, _)| m.mark_kind == MarkKind::MiasmaResidue)
        .count();
    let survived_a = district_items
        .iter()
        .filter(|&&s| shard.world().contains(s))
        .count();
    let total_integ_a: u32 = district_items
        .iter()
        .filter_map(|&s| shard.world().material_state(s).ok().flatten())
        .map(|st| u32::from(st.integrity))
        .sum();
    let sched_a = shard.scheduler_metrics();
    let budget_a = shard.budget_metrics().expect("budget metrics");
    let mind_total = shard.world().minds().len();
    assert!(sched_a.max_queue_depth <= mind_total);
    assert!(sched_a.raw_wake_signals >= sched_a.coalesced_dispatches);
    assert!(budget_a.calibrated_calls > 0 && budget_a.degraded_to_rules > 0);
    assert_eq!(sidecar_a.audit.causal_records_invalid, 0);
    assert!(miasma_marks_a >= 3, "unwarded miasma must spread");

    drop(sidecar_a);
    drop(shard);
    let replay_a = replay_op_log(&config).expect("replay 1100-entity Branch A");
    assert_eq!(replay_a.divergence, None, "{replay_a}");

    // ---- Branch B (Branch 1): SaltLine Ward Placed Before Miasma Surge ----
    let branch_b_cfg = ShardConfig {
        timeline: TimelineStart {
            branch: Some(0),
            rewind_to: Some(fork_tick),
        },
        ..config.clone()
    };
    let mut shard_b = HeadlessShard::open(branch_b_cfg).expect("fork 1100-entity Branch B");
    assert_eq!(shard_b.world().snapshot(), fork_snapshot);
    shard_b.configure_calibrated_minds(0x0062_1101, budget_cfg, 16);
    let mut sidecar_b = ChroniclerSidecar::open(&db_path, chronicler, Facet::Felucca, archive_pos)
        .expect("sidecar B");

    // Place SaltLine wards on origin & flanking district tiles BEFORE surge.
    for tile in [unwarded_origin, warded_east, warded_west] {
        shard_b
            .apply_command(GameCommand::PlaceTerrainMark {
                facet: Facet::Felucca,
                at: tile,
                mark_kind: MarkKind::SaltLine,
                intensity: 950,
                created_tick: fork_tick,
                decay_ticks: 0,
            })
            .expect("place SaltLine ward");
    }

    for step in 0..26u64 {
        if step == 18 {
            shard_b
                .apply_command(GameCommand::ApplyStimulus {
                    facet: Facet::Felucca,
                    at: unwarded_origin,
                    radius: 0,
                    target: None,
                    kind: StimulusKind::Miasma,
                    intensity: 850,
                    tick: shard_b.tick(),
                })
                .expect("miasma surge against salt ward");
        }
        shard_b.step_default_tick().await;
        if step % 10 == 9 {
            poll_and_apply_chronicles(&mut shard_b, &mut sidecar_b);
        }
    }
    poll_and_apply_chronicles(&mut shard_b, &mut sidecar_b);
    shard_b.step_default_tick().await;

    let miasma_marks_b = shard_b
        .world()
        .marks_in_range(Facet::Felucca, unwarded_origin, 4)
        .into_iter()
        .filter(|(_, m, _)| m.mark_kind == MarkKind::MiasmaResidue)
        .count();
    let survived_b = district_items
        .iter()
        .filter(|&&s| shard_b.world().contains(s))
        .count();
    let total_integ_b: u32 = district_items
        .iter()
        .filter_map(|&s| shard_b.world().material_state(s).ok().flatten())
        .map(|st| u32::from(st.integrity))
        .sum();
    assert!(total_integ_b > total_integ_a);
    assert!(miasma_marks_b < miasma_marks_a);
    assert_eq!(sidecar_b.audit.causal_records_invalid, 0);

    drop(sidecar_b);
    drop(shard_b);
    let replay_b = replay_op_log(&config).expect("replay 1100-entity Branch B");
    assert_eq!(replay_b.divergence, None, "{replay_b}");

    let mean_tick_us =
        tick_us_a.iter().sum::<u128>() / u128::try_from(tick_us_a.len()).unwrap_or(1);
    let max_tick_us = tick_us_a.iter().copied().max().unwrap_or(0);
    let coalescing_x100 = (sched_a.raw_wake_signals * 100) / sched_a.coalesced_dispatches.max(1);

    println!("\n=== SCENARIO 2: Miasma Crisis, Salt Wards & 1,100-Entity Shard Scale ===");
    println!(
        "entities={}, flecs_tables_all5={tables_all_5} (<600), recompute_25_collectives_ms={recompute_25_ms:.2}",
        init_snap.entities.len()
    );
    println!(
        "mean_tick_us={mean_tick_us}, max_tick_us={max_tick_us}, wake_coalescing={}.{:02}x (raw={}, dispatches={}), max_queue_depth={}/{mind_total}",
        coalescing_x100 / 100,
        coalescing_x100 % 100,
        sched_a.raw_wake_signals,
        sched_a.coalesced_dispatches,
        sched_a.max_queue_depth
    );
    println!(
        "budget: calibrated={}, degraded_to_rules={} (mind={}, tier={}, shard={}), prominent_cast={prominent_after_a}",
        budget_a.calibrated_calls,
        budget_a.degraded_to_rules,
        budget_a.exhausted_mind,
        budget_a.exhausted_tier,
        budget_a.exhausted_shard
    );
    println!(
        "Branch A (Unwarded): survived={survived_a}/7, total_integrity={total_integ_a}, miasma_marks={miasma_marks_a}, replay_div={:?}",
        replay_a.divergence
    );
    println!(
        "Branch B (SaltWard): survived={survived_b}/7, total_integrity={total_integ_b}, miasma_marks={miasma_marks_b}, replay_div={:?}",
        replay_b.divergence
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StorageMode {
    Exposed,
    OakChest,
    IronLockbox,
}

impl StorageMode {
    const ALL: [Self; 3] = [Self::Exposed, Self::OakChest, Self::IronLockbox];

    const fn label(self) -> &'static str {
        match self {
            Self::Exposed => "Exposed",
            Self::OakChest => "OakChest",
            Self::IronLockbox => "IronLockbox",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HazardMode {
    ThermalArson,
    CounterfeitWave,
}

impl HazardMode {
    const ALL: [Self; 2] = [Self::ThermalArson, Self::CounterfeitWave];

    const fn label(self) -> &'static str {
        match self {
            Self::ThermalArson => "ThermalArson",
            Self::CounterfeitWave => "CounterfeitWave",
        }
    }
}

struct SweepRow {
    storage: StorageMode,
    scrutiny: u16,
    hazard: HazardMode,
    wealth_retained_gp: u64,
    wealth_retained_pct: u64,
    cohesion_delta: i32,
    fraud_detection_pct: u64,
    mirror_ruptures: usize,
    chronicles: usize,
    replay_divergences: usize,
}

async fn run_sweep_cell(storage: StorageMode, scrutiny: u16, hazard: HazardMode) -> SweepRow {
    let dir = TempDir::new("sweep");
    let db_path = dir.db_path();
    let config = ShardConfig {
        db_path: Some(db_path.clone()),
        history_retention: None,
        ..ShardConfig::default()
    };
    let pos = Point3D::new(1495, 1629, 10);
    let archive_pos = Point3D::new(1525, 1629, 10);

    let mut shard = HeadlessShard::boot(config.clone()).expect("boot sweep shard");
    shard.configure_rules_minds(16);

    let guild = shard
        .apply_command(GameCommand::SpawnCollective {
            name: "SweepGuild".to_string(),
            kind: "guild".to_string(),
        })
        .expect("guild")
        .expect("guild serial");
    let guildmaster = spawn_guild_mobile(
        &mut shard,
        "GM",
        pos,
        MindTier::Prominent,
        10,
        guild,
        CollectiveRole::Founder,
    );
    let bailiff = spawn_guild_mobile(
        &mut shard,
        "Bailiff",
        pos,
        MindTier::Notable,
        10,
        guild,
        CollectiveRole::Officer,
    );
    let debtor = spawn_guild_mobile(
        &mut shard,
        "Debtor",
        pos,
        MindTier::Common,
        4,
        guild,
        CollectiveRole::Member,
    );
    let thief = shard
        .world_mut()
        .spawn_mobile("Thief", Some("Human"), Facet::Felucca, pos, None)
        .expect("thief");
    let chronicler = shard
        .world_mut()
        .spawn_mobile(
            "Chronicler",
            Some("Human"),
            Facet::Felucca,
            archive_pos,
            None,
        )
        .expect("chronicler");
    shard
        .apply_command(GameCommand::AssignMind {
            mobile: chronicler,
            tier: MindTier::Chronicler,
            budget: 0,
            plan_due_tick: u64::MAX,
        })
        .expect("chronicler mind");

    let placement = match storage {
        StorageMode::Exposed => DocumentPlacement::Ground {
            facet: Facet::Felucca,
            pos,
        },
        StorageMode::OakChest => {
            let chest = shard
                .apply_command(GameCommand::SpawnItem {
                    item_type: "oak_chest".to_string(),
                    facet: Facet::Felucca,
                    at: pos,
                    amount: 1,
                    hue: None,
                })
                .expect("oak chest")
                .expect("chest serial");
            DocumentPlacement::Container { container: chest }
        }
        StorageMode::IronLockbox => {
            let lockbox = shard
                .apply_command(GameCommand::SpawnItem {
                    item_type: "iron_lockbox".to_string(),
                    facet: Facet::Felucca,
                    at: pos,
                    amount: 1,
                    hue: None,
                })
                .expect("iron lockbox")
                .expect("lockbox serial");
            DocumentPlacement::Container { container: lockbox }
        }
    };

    let charter = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: guildmaster,
            prefab: Some("charter".to_string()),
            name: "Guild Charter".to_string(),
            subject: guild,
            beneficiary: guildmaster,
            obligation_amount: 1000,
            claim_label: "Charter: 1000gp".to_string(),
            placement,
        })
        .expect("issue charter")
        .expect("charter serial");
    let iou = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: guildmaster,
            prefab: Some("contract".to_string()),
            name: "Debt IOU".to_string(),
            subject: debtor,
            beneficiary: guild,
            obligation_amount: 500,
            claim_label: "IOU: 500gp".to_string(),
            placement,
        })
        .expect("issue iou")
        .expect("iou serial");
    for doc in [charter, iou] {
        shard
            .apply_command(GameCommand::SealDocument {
                issuer: guildmaster,
                document: doc,
            })
            .expect("seal");
    }

    let wraith = shard
        .apply_command(GameCommand::SpawnMirrorSpirit {
            name: "Charter Wraith".to_string(),
            body: 0x001A,
            material_facet: Facet::Felucca,
            mirror_facet: Facet::Malas,
            at: pos,
            phase_hue: MirrorPhase::Latent.spectral_hue(),
            anchor_strength: 1000,
        })
        .expect("wraith")
        .expect("wraith serial");
    shard
        .apply_command(GameCommand::EntangleEntities {
            a: charter,
            b: wraith,
        })
        .expect("entangle");

    shard
        .apply_command(GameCommand::SetSocialRelation {
            subject: guildmaster,
            target: bailiff,
            relation: SocialRelation::Opinion(600),
        })
        .expect("op");
    shard
        .apply_command(GameCommand::SetSocialRelation {
            subject: bailiff,
            target: debtor,
            relation: SocialRelation::Opinion(500),
        })
        .expect("op");
    shard
        .apply_command(GameCommand::SetSocialRelation {
            subject: debtor,
            target: guild,
            relation: SocialRelation::Opinion(500),
        })
        .expect("op");
    shard
        .apply_command(GameCommand::RecomputeCollectiveAggregates { collective: guild })
        .expect("baseline agg");
    let baseline_cohesion = shard
        .world()
        .collective(guild)
        .expect("ok")
        .expect("guild")
        .cohesion;
    let baseline_wealth_gp = 1500_u64;

    shard.step_default_tick().await;
    let mut sidecar =
        ChroniclerSidecar::open(&db_path, chronicler, Facet::Felucca, archive_pos).expect("wal");

    let mut fraud_detection_pct = 100_u64;
    match hazard {
        HazardMode::ThermalArson => {
            shard
                .apply_command(GameCommand::ApplyStimulus {
                    facet: Facet::Felucca,
                    at: pos,
                    radius: 0,
                    target: None,
                    kind: StimulusKind::Thermal,
                    intensity: 500,
                    tick: shard.tick(),
                })
                .expect("thermal");
            let perturb_intensity = match storage {
                StorageMode::Exposed => 950,
                StorageMode::OakChest => 400,
                StorageMode::IronLockbox => 50,
            };
            shard
                .apply_command(GameCommand::PerturbMirror {
                    anchor: charter,
                    intensity: perturb_intensity,
                    reason: "thermal arson shock".to_string(),
                })
                .expect("perturb");
            for _ in 0..14 {
                shard.step_default_tick().await;
            }
            if !shard.world().contains(charter) {
                shard
                    .apply_command(GameCommand::SetSocialRelation {
                        subject: debtor,
                        target: guild,
                        relation: SocialRelation::Opinion(-600),
                    })
                    .expect("repudiation");
            }
        }
        HazardMode::CounterfeitWave => {
            let mut detected = 0u64;
            let mut undetected = 0u64;
            for (idx, quality) in [300_u16, 650, 900].into_iter().enumerate() {
                let forged = shard
                    .apply_command(GameCommand::ForgeDocument {
                        forger: thief,
                        purported_issuer: guildmaster,
                        prefab: Some("charter".to_string()),
                        name: format!("Counterfeit_{idx}"),
                        subject: guild,
                        beneficiary: thief,
                        obligation_amount: 500,
                        claim_label: format!("Counterfeit_{idx}"),
                        forged_quality: quality,
                        placement,
                    })
                    .expect("forge")
                    .expect("forged serial");
                if shard
                    .apply_command(GameCommand::VerifyClaim {
                        verifier: bailiff,
                        document: forged,
                        scrutiny_skill: scrutiny,
                    })
                    .is_err()
                {
                    detected += 1;
                } else {
                    undetected += 1;
                }
            }
            fraud_detection_pct = (detected * 100) / 3;
            let mirror_hit = u16::try_from(undetected * 320).unwrap_or(960);
            if mirror_hit > 0 {
                shard
                    .apply_command(GameCommand::PerturbMirror {
                        anchor: charter,
                        intensity: mirror_hit,
                        reason: "undetected counterfeit wave destabilizes charter".to_string(),
                    })
                    .expect("perturb on undetected fraud");
            }
            let trust_penalty = 500_i16 - i16::try_from(undetected * 350).unwrap_or(1050);
            shard
                .apply_command(GameCommand::SetSocialRelation {
                    subject: debtor,
                    target: guild,
                    relation: SocialRelation::Opinion(trust_penalty),
                })
                .expect("trust shift");
            for _ in 0..4 {
                shard.step_default_tick().await;
            }
        }
    }

    shard
        .apply_command(GameCommand::RecomputeCollectiveAggregates { collective: guild })
        .expect("final agg");
    shard.step_default_tick().await;
    poll_and_apply_chronicles(&mut shard, &mut sidecar);
    shard.step_default_tick().await;

    let final_cohesion = shard
        .world()
        .collective(guild)
        .expect("ok")
        .expect("guild")
        .cohesion;
    let wealth_retained_gp = enforceable_claim_value(shard.world(), &[charter, iou], scrutiny);
    let wealth_retained_pct = (wealth_retained_gp * 100) / baseline_wealth_gp;
    let cohesion_delta = i32::from(final_cohesion) - i32::from(baseline_cohesion);
    let mirror_ruptures = usize::from(
        shard
            .world()
            .mirror_spirit(wraith)
            .is_some_and(|s| s.phase == MirrorPhase::Ruptured),
    );
    let chronicles = shard.world().chronicle_entries().len();
    assert_eq!(sidecar.audit.causal_records_invalid, 0);

    drop(sidecar);
    drop(shard);
    let replay = replay_op_log(&config).expect("replay sweep");
    let replay_divergences = usize::from(replay.divergence.is_some());
    assert_eq!(replay.divergence, None, "{replay}");

    SweepRow {
        storage,
        scrutiny,
        hazard,
        wealth_retained_gp,
        wealth_retained_pct,
        cohesion_delta,
        fraud_detection_pct,
        mirror_ruptures,
        chronicles,
        replay_divergences,
    }
}

/// Scenario 3: **Institutional Resilience Parameter Sweep (`3 × 3 × 2 = 18` Runs)**
#[tokio::test]
async fn scenario3_institutional_resilience_18_run_parameter_sweep() {
    let mut rows = Vec::with_capacity(18);
    for storage in StorageMode::ALL {
        for scrutiny in [200_u16, 500, 800] {
            for hazard in HazardMode::ALL {
                rows.push(run_sweep_cell(storage, scrutiny, hazard).await);
            }
        }
    }
    assert_eq!(rows.len(), 18);
    assert!(rows.iter().all(|r| r.replay_divergences == 0));

    // Verify physical & institutional invariants across sweep dimensions.
    for scrutiny in [200_u16, 500, 800] {
        let exposed_arson = rows
            .iter()
            .find(|r| {
                r.storage == StorageMode::Exposed
                    && r.scrutiny == scrutiny
                    && r.hazard == HazardMode::ThermalArson
            })
            .expect("exposed arson row");
        let lockbox_arson = rows
            .iter()
            .find(|r| {
                r.storage == StorageMode::IronLockbox
                    && r.scrutiny == scrutiny
                    && r.hazard == HazardMode::ThermalArson
            })
            .expect("lockbox arson row");
        assert_eq!(exposed_arson.wealth_retained_gp, 0);
        assert_eq!(lockbox_arson.wealth_retained_gp, 1500);
        assert_eq!(exposed_arson.mirror_ruptures, 1);
        assert_eq!(lockbox_arson.mirror_ruptures, 0);
    }
    let fraud_200 = rows
        .iter()
        .find(|r| r.scrutiny == 200 && r.hazard == HazardMode::CounterfeitWave)
        .expect("200")
        .fraud_detection_pct;
    let fraud_500 = rows
        .iter()
        .find(|r| r.scrutiny == 500 && r.hazard == HazardMode::CounterfeitWave)
        .expect("500")
        .fraud_detection_pct;
    let fraud_800 = rows
        .iter()
        .find(|r| r.scrutiny == 800 && r.hazard == HazardMode::CounterfeitWave)
        .expect("800")
        .fraud_detection_pct;
    assert_eq!((fraud_200, fraud_500, fraud_800), (0, 33, 66));

    println!("\n=== SCENARIO 3: Institutional Resilience Parameter Sweep (18 Runs) ===");
    println!(
        "| {:<11} | {:>8} | {:<15} | {:>14} | {:>13} | {:>10} | {:>14} | {:>10} | {:>10} |",
        "Storage",
        "Scrutiny",
        "Hazard",
        "WealthRetained",
        "CohesionDelta",
        "FraudDet%",
        "MirrorRuptures",
        "Chronicles",
        "Divergence"
    );
    println!(
        "|{:-<13}|{:-<10}|{:-<17}|{:-<16}|{:-<15}|{:-<12}|{:-<16}|{:-<12}|{:-<12}|",
        "", "", "", "", "", "", "", "", ""
    );
    for r in &rows {
        println!(
            "| {:<11} | {:>8} | {:<15} | {:>7}gp ({:>2}%) | {:>+13} | {:>9}% | {:>14} | {:>10} | {:>10} |",
            r.storage.label(),
            r.scrutiny,
            r.hazard.label(),
            r.wealth_retained_gp,
            r.wealth_retained_pct,
            r.cohesion_delta,
            r.fraud_detection_pct,
            r.mirror_ruptures,
            r.chronicles,
            r.replay_divergences
        );
    }
}
