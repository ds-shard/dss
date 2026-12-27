//! RFC-0018 Phase 1–2 & `social-world.md` §2/§5 Quantitative Experiment:
//! 220+ entity UO RP town (`200` tiered mobiles across `Inert`/`Common`/`Notable`/`Prominent`,
//! `1` `Chronicler`, `5` collectives, `1` active `Crisis` with `Slow` grand plan, `15+` items)
//! running 320 ticks on a real SQLite WAL op-log.
//!
//! Verifies and reports:
//! - Wake coalescing ratio (`raw_wake_signals / coalesced_dispatches`) & bounded queue depth
//! - Stale `MindAct` rejections (`CommandRejection::StaleMindCommand`) logged in `ops`
//! - Budget exhaustion & graceful degradation (`CalibratedChoiceProvider` -> `RulesProvider`)
//! - Protagonist homeostasis convergence (`Prominent` mobile cast stays in `3..=4`)
//! - Read-only WAL sidecar `ChroniclerSidecar` causal audit & physical `chronicle_book` items
//! - `replay_op_log` `Divergence == None` + `world_at_tick` parity + mean/max tick microseconds
#![allow(clippy::expect_used)]

use std::time::Instant;

use uo_db::{LoggedOp, WorldDb};
use uo_ecsr::{
    CausalRecord, CollectiveRole, CommandRejection, CrisisStage, GameCommand, MindAction, MindTier,
    SocialRelation,
};
use uo_types::{Direction, Facet, Point3D, Serial};
use uo_world::{
    ChroniclerSidecar, HeadlessShard, ItemType, MindBudgetConfig, ShardConfig, replay_op_log,
    world_at_tick,
};

#[tokio::test]
async fn rfc0018_minds_off_tick_320_tick_town_experiment() {
    let dir = std::env::temp_dir().join(format!("uo-world-minds-exp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let db_path = dir.join("town.db");

    let config = ShardConfig {
        db_path: Some(db_path.clone()),
        item_types: vec![ItemType {
            item_type: "TownCrate".to_string(),
            name: "supply crate".to_string(),
            graphic: 0x0E3C,
            hue: 0,
            weight: 10,
        }],
        ..ShardConfig::default()
    };

    let mut shard = HeadlessShard::open(config.clone()).expect("open headless shard");

    // Tight window budget so CalibratedChoiceProvider hits caps and degrades gracefully to Rules.
    let mut tier_caps = std::collections::BTreeMap::new();
    tier_caps.insert(MindTier::Inert, 0);
    tier_caps.insert(MindTier::Common, 2);
    tier_caps.insert(MindTier::Notable, 8);
    tier_caps.insert(MindTier::Prominent, 12);
    tier_caps.insert(MindTier::Slow, 4);
    tier_caps.insert(MindTier::Chronicler, 0);
    shard.configure_calibrated_minds(
        0x0018_2026,
        MindBudgetConfig {
            window_ticks: 80,
            per_mind_cap: 3,
            per_tier_caps: tier_caps,
            per_shard_cap: 20,
        },
        16,
    );

    let mut common_mobiles = Vec::new();
    let mut notable_mobiles = Vec::new();
    let mut prominent_mobiles = Vec::new();
    let mut inert_mobiles = Vec::new();

    // 1. Spawn 5 collectives + 1 active Slow Crisis.
    let collective_specs = [
        ("BritainGuard", "guild"),
        ("MerchantsGuild", "guild"),
        ("HealersOrder", "guild"),
        ("MinersUnion", "market"),
        ("BritainPolity", "polity"),
    ];
    let mut collectives = Vec::with_capacity(collective_specs.len());
    for (name, kind) in collective_specs {
        let serial = shard
            .apply_command(GameCommand::SpawnCollective {
                name: name.to_string(),
                kind: kind.to_string(),
            })
            .expect("spawn collective")
            .expect("collective serial");
        collectives.push(serial);
    }
    let crisis = shard
        .apply_command(GameCommand::SpawnCrisis {
            name: "GoblinIncursion".to_string(),
            facet: Some(Facet::Felucca),
            center: Point3D::new(1502, 1632, 10),
            radius: 28,
            intensity: 450,
            stage: CrisisStage::Seed,
        })
        .expect("spawn crisis")
        .expect("crisis serial");
    shard
        .apply_command(GameCommand::AssignMind {
            mobile: crisis,
            tier: MindTier::Slow,
            budget: 8,
            plan_due_tick: 40,
        })
        .expect("assign crisis mind");

    // 2. Spawn 200 tiered mobiles (80 Inert, 88 Common, 28 Notable, 4 Prominent) + 1 Chronicler.
    for i in 0..200u16 {
        let (tier, budget, label) = if i < 4 {
            (MindTier::Prominent, 12, format!("Hero_{i}"))
        } else if i < 32 {
            (MindTier::Notable, 6, format!("Notable_{i}"))
        } else if i < 120 {
            (MindTier::Common, 2, format!("Villager_{i}"))
        } else {
            (MindTier::Inert, 0, format!("Guard_{i}"))
        };
        let pos = Point3D::new(1490 + (i % 15), 1624 + ((i / 15) % 15), 10);
        let serial = shard
            .world_mut()
            .spawn_mobile(label, Some("Human"), Facet::Felucca, pos, None)
            .expect("spawn mobile");
        shard
            .apply_command(GameCommand::AssignMind {
                mobile: serial,
                tier,
                budget,
                plan_due_tick: 10 + u64::from(i % 20),
            })
            .expect("assign mind");

        let collective = collectives[usize::from(i) % collectives.len()];
        let role = match tier {
            MindTier::Prominent => CollectiveRole::Founder,
            MindTier::Notable => CollectiveRole::Officer,
            _ => CollectiveRole::Member,
        };
        shard
            .apply_command(GameCommand::SetSocialRelation {
                subject: serial,
                target: collective,
                relation: SocialRelation::CollectiveMember(role),
            })
            .expect("join collective");

        match tier {
            MindTier::Prominent => prominent_mobiles.push(serial),
            MindTier::Notable => notable_mobiles.push(serial),
            MindTier::Common => common_mobiles.push(serial),
            MindTier::Inert => inert_mobiles.push(serial),
            _ => {}
        }
    }

    // Seed dense social ties across town notables and protagonists.
    for (idx, &a) in notable_mobiles.iter().enumerate() {
        let b = notable_mobiles[(idx + 1) % notable_mobiles.len()];
        shard
            .apply_command(GameCommand::SetSocialRelation {
                subject: a,
                target: b,
                relation: SocialRelation::Knows,
            })
            .expect("knows");
        shard
            .apply_command(GameCommand::SetSocialRelation {
                subject: a,
                target: b,
                relation: SocialRelation::Opinion(250),
            })
            .expect("opinion");
        if idx % 3 == 0 {
            shard
                .apply_command(GameCommand::SetSocialRelation {
                    subject: a,
                    target: collectives[idx % collectives.len()],
                    relation: SocialRelation::Owes(300),
                })
                .expect("owes");
        }
    }

    // Spawn 1 Chronicler mobile and 15 physical ground items so total entity count >= 220.
    let chronicler = shard
        .world_mut()
        .spawn_mobile(
            "Cassian the Chronicler",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1495, 1629, 10),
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

    shard
        .apply_command(GameCommand::DefineItemType {
            item_type: "TownCrate".to_string(),
            name: "supply crate".to_string(),
            graphic: 0x0E3C,
            hue: 0,
            weight: 10,
        })
        .expect("define crate");
    for i in 0..15u16 {
        shard
            .apply_command(GameCommand::SpawnItem {
                item_type: "TownCrate".to_string(),
                facet: Facet::Felucca,
                at: Point3D::new(1490 + i, 1628, 10),
                amount: 1,
                hue: None,
            })
            .expect("spawn crate");
    }

    let initial_entity_count = shard.world().snapshot().entities.len();
    assert!(
        initial_entity_count >= 220,
        "expected >= 220 entities, got {initial_entity_count}"
    );

    // Boot checkpoint at tick 0 after setup, then open read-only WAL sidecar Chronicler.
    shard.step_tick(0.05).await;
    assert!(shard.save_checkpoint());
    let mut sidecar = ChroniclerSidecar::open(
        &db_path,
        chronicler,
        Facet::Felucca,
        Point3D::new(1495, 1629, 10),
    )
    .expect("open read-only chronicler sidecar");

    // 3. Run 320 ticks with bursts of movement, crisis shifts, homeostasis stress, and stale ops.
    let mut tick_durations_us: Vec<u128> = Vec::with_capacity(320);
    let mut stale_rejections_observed = 0u64;
    let mut snapshot_at_160 = None;
    let mut prominent_counts_after_homeostasis = Vec::new();

    for step in 0..320u64 {
        let cur_tick = shard.tick();

        // Generate bursty movement signals around notables/protagonists to exercise coalescing.
        if step % 3 == 0 {
            for idx in 0..4 {
                let mover = common_mobiles
                    [(usize::try_from(step).unwrap_or(0) + idx) % common_mobiles.len()];
                let dir = match (step + u64::try_from(idx).unwrap_or(0)) % 4 {
                    0 => Direction::North,
                    1 => Direction::East,
                    2 => Direction::South,
                    _ => Direction::West,
                };
                let _ = shard.apply_command(GameCommand::Move {
                    mobile: mover,
                    direction: dir,
                    running: false,
                });
            }
        }

        // Tick 45: elevate an extraordinary villager's renown and trigger Escalation.
        if step == 45 {
            let star_villager = common_mobiles[0];
            shard
                .world_mut()
                .adjust_renown(star_villager, 120)
                .expect("boost villager renown");
            shard
                .apply_command(GameCommand::SetCrisisStage {
                    crisis,
                    stage: CrisisStage::Escalation,
                    intensity: Some(720),
                })
                .expect("escalate crisis");
        }

        // Tick 70: two Prominent heroes fall (despawned), testing under-population homeostasis.
        if step == 70 {
            for fallen in prominent_mobiles.drain(0..2) {
                shard
                    .apply_command(GameCommand::LeaveWorld { mobile: fallen })
                    .expect("hero falls");
            }
        }

        // Tick 130: inject excess Prominent promotions (6 total) to test over-population demotion.
        if step == 130 {
            for &candidate in notable_mobiles.iter().take(3) {
                if shard
                    .world()
                    .mind(candidate)
                    .expect("mind")
                    .is_some_and(|m| m.tier != MindTier::Prominent)
                {
                    shard
                        .apply_command(GameCommand::SetMindTier {
                            mobile: candidate,
                            new_tier: MindTier::Prominent,
                            reason: "temporary war council emergency appointment".to_string(),
                            diegetic_signifier: "Banners raised for emergency council".to_string(),
                        })
                        .expect("promote excess hero");
                }
            }
        }

        // Tick 90, 180, 240: inject stale MindAct commands and verify StaleMindCommand rejections.
        if step == 90 {
            let actor = notable_mobiles[5];
            let res = shard.apply_command(GameCommand::MindAct {
                mobile: actor,
                based_on_tick: cur_tick.saturating_sub(70),
                action: MindAction::Proclaim {
                    text: "Stale rumor!".to_string(),
                },
                cause: CausalRecord {
                    provider: "jev-sim".to_string(),
                    release: "jev-1.14.0-sim".to_string(),
                    question: "Should actor proclaim?".to_string(),
                    digest_hash: 0xDEAD_BEEF,
                    distribution: vec![("Proclaim".to_string(), 10_000)],
                    summary: "Expired digest".to_string(),
                    diegetic_signifier: "Old rumor".to_string(),
                },
            });
            assert_eq!(res, Err(CommandRejection::StaleMindCommand));
            stale_rejections_observed += 1;
        }
        if step == 180 {
            let actor = notable_mobiles[6];
            let dead_target = Serial::new(0x0000_9999);
            let res = shard.apply_command(GameCommand::MindAct {
                mobile: actor,
                based_on_tick: cur_tick,
                action: MindAction::AdjustOpinion {
                    target: dead_target,
                    delta: 50,
                },
                cause: CausalRecord {
                    provider: "rules".to_string(),
                    release: "v1".to_string(),
                    question: "Opinion target check?".to_string(),
                    digest_hash: 0xCAFE_BABE,
                    distribution: vec![("AdjustOpinion".to_string(), 10_000)],
                    summary: "Missing target".to_string(),
                    diegetic_signifier: "Speaks to an empty chair".to_string(),
                },
            });
            assert_eq!(res, Err(CommandRejection::StaleMindCommand));
            stale_rejections_observed += 1;
        }
        if step == 240 {
            let actor = notable_mobiles[7];
            let res = shard.apply_command(GameCommand::MindAct {
                mobile: actor,
                based_on_tick: cur_tick,
                action: MindAction::AdvanceCrisis {
                    crisis,
                    stage: CrisisStage::Seed,
                },
                cause: CausalRecord {
                    provider: "rules".to_string(),
                    release: "v1".to_string(),
                    question: "Crisis regression check?".to_string(),
                    digest_hash: 0x1111_2222,
                    distribution: vec![("AdvanceCrisis".to_string(), 10_000)],
                    summary: "Stale stage regression".to_string(),
                    diegetic_signifier: "Belated dispatch".to_string(),
                },
            });
            assert_eq!(res, Err(CommandRejection::StaleMindCommand));
            stale_rejections_observed += 1;
        }

        let t0 = Instant::now();
        shard.step_tick(0.05).await;
        tick_durations_us.push(t0.elapsed().as_micros());

        // Check homeostasis convergence on post-homeostasis ticks.
        if step == 85 || step == 155 || step == 319 {
            let p_count = shard
                .world()
                .minds()
                .into_iter()
                .filter(|(s, m)| s.is_mobile() && m.tier == MindTier::Prominent)
                .count();
            prominent_counts_after_homeostasis.push(p_count);
            assert!(
                (3..=4).contains(&p_count),
                "step {step}: expected Prominent mobile cast in 3..=4, got {p_count}"
            );
        }

        // Poll read-only WAL sidecar Chronicler every 10 ticks and submit chronicle intents.
        if step % 10 == 9 || step == 319 {
            let intents = sidecar.poll().expect("sidecar poll");
            for intent in intents {
                shard
                    .apply_command(intent)
                    .expect("apply RecordChronicle intent");
            }
        }

        if shard.tick() == 160 {
            snapshot_at_160 = Some(shard.world().snapshot());
        }
    }

    // Final WAL poll for any remaining ops from the final tick.
    for intent in sidecar.poll().expect("final sidecar poll") {
        shard
            .apply_command(intent)
            .expect("apply final RecordChronicle");
    }
    shard.step_tick(0.05).await;
    let final_snapshot = shard.world().snapshot();
    let final_tick = shard.tick();

    // 4. Verify Inert minds never acted.
    for inert in &inert_mobiles {
        let m = shard.world().mind(*inert).expect("mind").expect("has mind");
        assert_eq!(m.last_wake_tick, 0, "Inert mind {inert} must never act");
    }

    // 5. Verify physical readable chronicle_book items exist in the world with graphic < 0x4000.
    let chronicle_books = shard.world().chronicle_entries();
    assert!(
        !chronicle_books.is_empty(),
        "expected physical chronicle_book items in world"
    );
    for (book_serial, entry) in &chronicle_books {
        let ground = shard
            .world()
            .ground_item(*book_serial)
            .expect("chronicle book on ground");
        assert!(
            ground.graphic < 0x4000,
            "chronicle book graphic must be < 0x4000 for UO clients, got 0x{:04X}",
            ground.graphic
        );
        assert_eq!(ground.item_type.as_deref(), Some("chronicle_book"));
        assert!(!entry.body.is_empty());
    }

    // 6. Verify replay_op_log reproduces every command and fact with Divergence == None!
    let report = replay_op_log(&config).expect("replay op-log");
    assert_eq!(report.divergence, None, "replay diverged: {report}");
    assert!(report.commands > 50, "expected many replayed commands");

    // Verify logged StaleMindCommand rejections directly in SQLite ops.
    let ro_db = WorldDb::open_read_only(&db_path).expect("open ro");
    let ops = ro_db.ops_after(0).expect("ops");
    let logged_stale = ops
        .iter()
        .filter(|op| {
            matches!(
                op,
                LoggedOp::Command(cmd)
                    if cmd.record.result == Err(CommandRejection::StaleMindCommand)
            )
        })
        .count();
    assert_eq!(logged_stale, 3, "expected 3 logged StaleMindCommand ops");

    // Verify world_at_tick parity at mid-run tick 160 and final tick.
    let at_160 = world_at_tick(&config, 160).expect("world at tick 160");
    assert_eq!(Some(at_160.world), snapshot_at_160);
    let at_end = world_at_tick(&config, final_tick).expect("world at final tick");
    assert_eq!(at_end.world, final_snapshot);

    // 7. Compute & assert quantitative metrics.
    let sched = shard.scheduler_metrics();
    let budget = shard.budget_metrics().expect("budget metrics");
    assert!(
        sched.raw_wake_signals > sched.coalesced_dispatches,
        "expected coalescing: raw={} dispatches={}",
        sched.raw_wake_signals,
        sched.coalesced_dispatches
    );
    assert!(
        sched.max_queue_depth <= 202,
        "wake queue depth {} exceeded mind count",
        sched.max_queue_depth
    );
    assert!(budget.calibrated_calls > 0, "expected Jev-sim calls");
    assert!(
        budget.degraded_to_rules > 0,
        "expected graceful degradation to RulesProvider on budget exhaustion"
    );
    assert!(
        sidecar.audit.causal_records_verified > 0 && sidecar.audit.causal_records_invalid == 0,
        "invalid causal records: {:?}",
        sidecar.audit
    );
    assert!(sidecar.audit.promotions_seen > 0);
    assert!(sidecar.audit.demotions_seen > 0);
    assert!(sidecar.audit.crisis_shifts_seen > 0);

    let sum_us: u128 = tick_durations_us.iter().sum();
    let mean_tick_us = sum_us / u128::try_from(tick_durations_us.len()).unwrap_or(1);
    let max_tick_us = tick_durations_us.iter().copied().max().unwrap_or(0);
    let coalescing_ratio_x100 = (sched.raw_wake_signals * 100) / sched.coalesced_dispatches.max(1);

    println!("=== RFC-0018 Minds Off the Tick — Quantitative Experiment Metrics ===");
    println!(
        "entities_initial={initial_entity_count}, entities_final={}, ticks=320, ops_logged={}",
        final_snapshot.entities.len(),
        ops.len()
    );
    println!(
        "wake_raw_signals={}, wake_coalesced_dispatches={}, coalescing_ratio={}.{:02}x, max_queue_depth={}",
        sched.raw_wake_signals,
        sched.coalesced_dispatches,
        coalescing_ratio_x100 / 100,
        coalescing_ratio_x100 % 100,
        sched.max_queue_depth
    );
    println!(
        "budget_calibrated_calls={}, budget_degraded_to_rules={} (mind={}, tier={}, shard={})",
        budget.calibrated_calls,
        budget.degraded_to_rules,
        budget.exhausted_mind,
        budget.exhausted_tier,
        budget.exhausted_shard
    );
    println!(
        "stale_mind_commands_rejected={stale_rejections_observed} (logged_in_ops={logged_stale}), prominent_cast_checkpoints={prominent_counts_after_homeostasis:?}"
    );
    println!(
        "chronicler_audit: ops_scanned={}, mind_cmds={}, causal_verified={}, causal_invalid={}, promotions={}, demotions={}, crisis_shifts={}, chronicle_books={}",
        sidecar.audit.ops_scanned,
        sidecar.audit.mind_commands_seen,
        sidecar.audit.causal_records_verified,
        sidecar.audit.causal_records_invalid,
        sidecar.audit.promotions_seen,
        sidecar.audit.demotions_seen,
        sidecar.audit.crisis_shifts_seen,
        chronicle_books.len()
    );
    for (idx, (title, body)) in sidecar.audit.sample_chronicles.iter().take(3).enumerate() {
        println!("sample_chronicle_{idx}: [{title}] {body}");
    }
    println!(
        "replay_commands={}, replay_facts={}, replay_divergence={:?}, mean_tick_us={mean_tick_us}, max_tick_us={max_tick_us}",
        report.commands, report.facts, report.divergence
    );

    drop(ro_db);
    drop(sidecar);
    drop(shard);
    let _ = std::fs::remove_dir_all(&dir);
}
