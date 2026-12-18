//! Quantitative UO RP sociotechnical experiment: "The Forged Charter & Stolen Debt"
//! (RFC-0006 Pillar B2 & B3 — flat-ontology physical claims + RFC-0008 timeline branching).
//!
//! Simulates a Merchant Guildmaster, Bailiff, Scribe, Debtor, and Thief contesting physical
//! debt IOUs and market stall deeds across containers, pickups, theft, forgery (varying
//! craftsmanship quality vs bailiff scrutiny), seal breaking, and document destruction, then
//! forks a counterfactual timeline branch from tick T using the real `uo-db` op-log.
#![allow(clippy::expect_used)]

use uo_ecsr::{ClaimControl, DocumentPlacement, DropTarget, GameCommand, SealVerdict};
use uo_types::{Direction, Facet, Layer, Point3D, Serial};
use uo_world::{HeadlessShard, ShardConfig, TimelineStart, branches, replay_op_log, world_at_tick};

#[derive(Debug, Default)]
struct ScrutinyStats {
    scrutiny: u16,
    forgeries_audited: usize,
    detected: usize,
    convincing: usize,
    falsely_enforced_gp: u32,
}

impl ScrutinyStats {
    fn detection_rate_pct(&self) -> f64 {
        if self.forgeries_audited == 0 {
            0.0
        } else {
            (self.detected as f64 / self.forgeries_audited as f64) * 100.0
        }
    }
}

fn create_online_townsperson(
    shard: &mut HeadlessShard,
    account: u64,
    name: &str,
    bag_type: &str,
    pos: Point3D,
) -> (Serial, Serial) {
    let mobile = shard
        .apply_command(GameCommand::CreateCharacter {
            account,
            slot: 0,
            name: name.to_string(),
            look: None,
        })
        .expect("create townsperson")
        .expect("mobile serial");
    shard
        .apply_command(GameCommand::LogIn { mobile })
        .expect("log in");
    let bag = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: bag_type.to_string(),
            facet: Facet::Felucca,
            at: pos,
            amount: 1,
            hue: None,
        })
        .expect("spawn bag")
        .expect("bag serial");
    shard
        .apply_command(GameCommand::EquipItem {
            mobile,
            item: bag,
            wearer: mobile,
            layer: Layer::Backpack,
        })
        .expect("equip backpack");
    (mobile, bag)
}

#[tokio::test]
async fn forged_charter_and_stolen_debt_counterfactual_experiment() {
    let dir = std::env::temp_dir().join(format!(
        "uo-physical-claims-experiment-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let db_path = dir.join("market_town.db");

    let base_config = ShardConfig {
        db_path: Some(db_path.clone()),
        history_retention: None,
        ..ShardConfig::default()
    };

    // ---- Phase 1: Shared Main Timeline up to Fork Tick T ----
    let mut shard = HeadlessShard::boot(base_config.clone()).expect("boot main branch");
    let plaza = Point3D::new(1495, 1629, 10);
    let strongbox_pos = Point3D::new(1496, 1629, 10);

    for (item_type, name, graphic, hue, weight) in [
        ("Strongbox", "guild strongbox", 0x0E42, 0x0000, 15),
        ("Backpack", "backpack", 0x0E75, 0x0000, 3),
        ("Satchel", "merchant satchel", 0x0E76, 0x0482, 2),
    ] {
        shard
            .apply_command(GameCommand::DefineItemType {
                item_type: item_type.to_string(),
                name: name.to_string(),
                graphic,
                hue,
                weight,
            })
            .expect("define container type");
    }

    let (guildmaster, _gm_pack) =
        create_online_townsperson(&mut shard, 1, "Guildmaster Thorne", "Backpack", plaza);
    let (bailiff, _bailiff_pack) =
        create_online_townsperson(&mut shard, 2, "Bailiff Vance", "Backpack", plaza);
    let (scribe, _scribe_pack) =
        create_online_townsperson(&mut shard, 3, "Scribe Corin", "Backpack", plaza);
    let (debtor, debtor_satchel) =
        create_online_townsperson(&mut shard, 4, "Debtor Miller", "Satchel", plaza);
    let (thief, thief_pack) =
        create_online_townsperson(&mut shard, 5, "Thief Rook", "Backpack", plaza);

    let strongbox = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "Strongbox".to_string(),
            facet: Facet::Felucca,
            at: strongbox_pos,
            amount: 1,
            hue: None,
        })
        .expect("spawn strongbox")
        .expect("strongbox serial");
    shard.step_default_tick().await; // Tick 1

    // Tick 2: Issue & seal authentic physical claims.
    let mut claims_issued = 0usize;
    let debt_iou = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: scribe,
            prefab: Some("contract".to_string()),
            name: "Miller Debt IOU".to_string(),
            subject: debtor,
            beneficiary: guildmaster,
            obligation_amount: 500,
            claim_label: "Debt IOU: 500gp".to_string(),
            placement: DocumentPlacement::Container {
                container: strongbox,
            },
        })
        .expect("issue debt IOU")
        .expect("iou serial");
    claims_issued += 1;

    let stall_deed = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: guildmaster,
            prefab: Some("deed".to_string()),
            name: "Market Stall #3 Deed".to_string(),
            subject: debtor,
            beneficiary: guildmaster,
            obligation_amount: 1200,
            claim_label: "Market Stall #3 Lease".to_string(),
            placement: DocumentPlacement::Container {
                container: debtor_satchel,
            },
        })
        .expect("issue stall deed")
        .expect("deed serial");
    claims_issued += 1;

    let guild_charter = shard
        .apply_command(GameCommand::IssueDocument {
            issuer: guildmaster,
            prefab: Some("charter".to_string()),
            name: "Market Trade Charter".to_string(),
            subject: guildmaster,
            beneficiary: guildmaster,
            obligation_amount: 300,
            claim_label: "East Gate Trade Charter".to_string(),
            placement: DocumentPlacement::Container {
                container: strongbox,
            },
        })
        .expect("issue charter")
        .expect("charter serial");
    claims_issued += 1;

    for doc in [debt_iou, stall_deed, guild_charter] {
        shard
            .apply_command(GameCommand::SealDocument {
                issuer: guildmaster,
                document: doc,
            })
            .expect("seal authentic document");
        shard
            .apply_command(GameCommand::VerifyClaim {
                verifier: bailiff,
                document: doc,
                scrutiny_skill: 500,
            })
            .expect("initial authentic audit succeeds");
    }
    assert_eq!(
        shard.world().claims_backing(debtor).expect("backing"),
        vec![debt_iou, stall_deed]
    );
    let baseline_iou_trace = shard
        .world()
        .inspect_claim(debt_iou, 500)
        .expect("inspect initial iou");
    assert_eq!(
        baseline_iou_trace.holder,
        ClaimControl::OnGround {
            facet: Facet::Felucca,
            pos: strongbox_pos,
            via_container: Some(strongbox),
        }
    );
    shard.step_default_tick().await; // Tick 2

    // Tick 3: Thief moves east toward strongbox, lifts the physical Debt IOU, stashes it in pack.
    shard
        .apply_command(GameCommand::Move {
            mobile: thief,
            direction: Direction::East,
            running: false,
        })
        .expect("turn east");
    shard
        .apply_command(GameCommand::Move {
            mobile: thief,
            direction: Direction::East,
            running: false,
        })
        .expect("step east");
    shard
        .apply_command(GameCommand::LiftItem {
            mobile: thief,
            item: debt_iou,
            amount: None,
        })
        .expect("lift debt iou");
    assert_eq!(
        shard
            .world()
            .effective_claim_holder(debt_iou)
            .expect("held"),
        ClaimControl::HeldOnCursor {
            mobile: thief,
            via_container: None,
        }
    );
    shard
        .apply_command(GameCommand::DropItem {
            mobile: thief,
            item: debt_iou,
            target: DropTarget::Container {
                container: thief_pack,
                pos: None,
            },
        })
        .expect("stash iou in backpack");
    let stolen_trace = shard
        .world()
        .inspect_claim(debt_iou, 500)
        .expect("inspect stolen iou");
    assert_eq!(
        stolen_trace.holder,
        ClaimControl::PossessedBy {
            mobile: thief,
            via_container: Some(thief_pack),
        }
    );
    shard.step_default_tick().await; // Tick 3 == Fork Point T!

    let fork_tick = shard.tick();
    assert_eq!(fork_tick, 3);
    let fork_snapshot = shard.world().snapshot();

    // ---- Branch A (Baseline Timeline 0): Thief destroys physical IOU ----
    shard
        .apply_command(GameCommand::BreakSeal {
            actor: thief,
            document: debt_iou,
        })
        .expect("break seal before destruction");
    let broken_trace = shard
        .world()
        .inspect_claim(debt_iou, 500)
        .expect("inspect broken iou");
    assert_eq!(broken_trace.verdict, SealVerdict::AuthenticBroken);
    assert!(!broken_trace.appears_enforceable);

    shard
        .apply_command(GameCommand::DestroyDocument {
            actor: thief,
            document: debt_iou,
        })
        .expect("destroy debt iou");
    assert!(!shard.world().contains(debt_iou));
    assert_eq!(
        shard.world().claims_backing(debtor).expect("backing"),
        vec![stall_deed],
        "Flecs cleanup removed BackedBy link to destroyed debt IOU"
    );

    let branch_a_audit = shard.apply_command(GameCommand::VerifyClaim {
        verifier: bailiff,
        document: debt_iou,
        scrutiny_skill: 500,
    });
    assert!(
        branch_a_audit.is_err(),
        "Branch A: destroyed debt IOU makes debt unenforceable"
    );
    shard.step_default_tick().await; // Tick 4 on Branch 0
    drop(shard);

    // Replay Branch 0 end-to-end and verify 0 divergence.
    let replay_a = replay_op_log(&base_config).expect("replay branch A");
    assert_eq!(replay_a.divergence, None, "{replay_a}");

    // ---- Branch B (Counterfactual Fork at Tick T): Counterfeit Debt & Scrutiny Sweep ----
    let fork_config = ShardConfig {
        timeline: TimelineStart {
            branch: Some(0),
            rewind_to: Some(fork_tick),
        },
        ..base_config.clone()
    };
    let mut fork_shard = HeadlessShard::boot(fork_config).expect("fork branch B at tick T");
    assert_eq!(fork_shard.tick(), fork_tick);
    assert_eq!(
        fork_shard.world().snapshot(),
        fork_snapshot,
        "Forked Branch B matches Branch 0 snapshot at tick T"
    );
    assert!(
        fork_shard.world().contains(debt_iou),
        "At tick T on counterfactual branch B, the stolen IOU still exists"
    );

    // Thief destroys original IOU and plants 3 forged replacement IOUs of varying quality,
    // plus breaks the seal on Debtor's authentic Market Stall Deed.
    fork_shard
        .apply_command(GameCommand::DestroyDocument {
            actor: thief,
            document: debt_iou,
        })
        .expect("destroy original iou on branch B");
    fork_shard
        .apply_command(GameCommand::BreakSeal {
            actor: thief,
            document: stall_deed,
        })
        .expect("break seal on stall deed");

    let forged_specs = [
        ("Crude Forged IOU", 300_u16, 400_u32),
        ("Skilled Forged IOU", 650_u16, 500_u32),
        ("Masterwork Forged IOU", 900_u16, 850_u32),
    ];
    let mut forged_docs = Vec::new();
    for (label, quality, amount) in forged_specs {
        let doc = fork_shard
            .apply_command(GameCommand::ForgeDocument {
                forger: thief,
                purported_issuer: guildmaster,
                prefab: Some("contract".to_string()),
                name: label.to_string(),
                subject: debtor,
                beneficiary: thief,
                obligation_amount: amount,
                claim_label: format!("{label}: {amount}gp"),
                forged_quality: quality,
                placement: DocumentPlacement::Container {
                    container: strongbox,
                },
            })
            .expect("forge replacement document")
            .expect("forged doc serial");
        forged_docs.push((doc, quality, amount));
    }
    fork_shard.step_default_tick().await; // Tick 4 on Branch 1

    // Sweep Bailiff scrutiny across [200, 500, 800] via causal VerifyClaim commands.
    let scrutiny_levels = [200_u16, 500, 800];
    let mut sweep_metrics = Vec::new();
    let mut causal_traces = Vec::new();
    for scrutiny in scrutiny_levels {
        let mut stats = ScrutinyStats {
            scrutiny,
            ..ScrutinyStats::default()
        };
        for &(doc, quality, amount) in &forged_docs {
            stats.forgeries_audited += 1;
            let inspection = fork_shard
                .world()
                .inspect_claim(doc, scrutiny)
                .expect("inspect forged doc");
            let cmd_res = fork_shard.apply_command(GameCommand::VerifyClaim {
                verifier: bailiff,
                document: doc,
                scrutiny_skill: scrutiny,
            });
            match inspection.verdict {
                SealVerdict::DetectedForgery { quality: q } => {
                    assert_eq!(q, quality);
                    assert!(cmd_res.is_err());
                    stats.detected += 1;
                }
                SealVerdict::ConvincingForgery { quality: q } => {
                    assert_eq!(q, quality);
                    assert!(cmd_res.is_ok());
                    stats.convincing += 1;
                    stats.falsely_enforced_gp += amount;
                }
                other => panic!("unexpected verdict for forged doc: {other:?}"),
            }
            if scrutiny == 500 {
                causal_traces.push(inspection.description);
            }
        }
        // Broken stall deed must fail audit regardless of scrutiny.
        assert!(
            fork_shard
                .apply_command(GameCommand::VerifyClaim {
                    verifier: bailiff,
                    document: stall_deed,
                    scrutiny_skill: scrutiny,
                })
                .is_err(),
            "broken stall deed must never enforce"
        );
        sweep_metrics.push(stats);
    }
    fork_shard.step_default_tick().await; // Tick 5 on Branch 1

    let branch_b_intact_authentic = [guild_charter]
        .into_iter()
        .filter(|&d| {
            fork_shard
                .world()
                .inspect_claim(d, 500)
                .is_ok_and(|i| i.objectively_authentic)
        })
        .count();
    let broken_stall_trace = fork_shard
        .world()
        .inspect_claim(stall_deed, 500)
        .expect("inspect broken stall deed");
    drop(fork_shard);

    // Assert quantitative detection curve across scrutiny 200 / 500 / 800.
    assert_eq!(sweep_metrics[0].detected, 0);
    assert_eq!(sweep_metrics[0].convincing, 3);
    assert_eq!(sweep_metrics[0].falsely_enforced_gp, 1750);

    assert_eq!(sweep_metrics[1].detected, 1);
    assert_eq!(sweep_metrics[1].convincing, 2);
    assert_eq!(sweep_metrics[1].falsely_enforced_gp, 1350);

    assert_eq!(sweep_metrics[2].detected, 2);
    assert_eq!(sweep_metrics[2].convincing, 1);
    assert_eq!(sweep_metrics[2].falsely_enforced_gp, 850);

    // Verify deterministic op-log replay on Branch B (active branch 1) AND Branch A (branch 0).
    let replay_b = replay_op_log(&base_config).expect("replay branch B");
    assert_eq!(replay_b.divergence, None, "{replay_b}");

    let branch_list = branches(&base_config).expect("list branches");
    assert_eq!(branch_list.len(), 2);
    assert_eq!(
        branch_list[1].fork.map(|f| (f.parent, f.tick)),
        Some((0, 3))
    );

    // Verify world_at_tick on Branch 0 tick T matches fork_snapshot.
    let past_t = world_at_tick(
        &ShardConfig {
            timeline: TimelineStart {
                branch: Some(0),
                rewind_to: None,
            },
            ..base_config.clone()
        },
        fork_tick,
    )
    .expect("world at fork tick");
    assert_eq!(past_t.world, fork_snapshot);

    // Switch back to Branch 0 and verify replay_op_log on Branch 0 is still green.
    let switch_back = HeadlessShard::boot(ShardConfig {
        timeline: TimelineStart {
            branch: Some(0),
            rewind_to: None,
        },
        ..base_config.clone()
    })
    .expect("switch back to branch 0");
    drop(switch_back);
    let replay_a_after_switch = replay_op_log(&base_config).expect("replay branch A after switch");
    assert_eq!(
        replay_a_after_switch.divergence, None,
        "{replay_a_after_switch}"
    );

    // Emit structured, reproducible quantitative metrics and diegetic causal log traces.
    println!("=== PHYSICAL CLAIMS EXPERIMENT: The Forged Charter & Stolen Debt ===");
    println!(
        "fork_tick={fork_tick} claims_issued={claims_issued} intact_authentic_on_branch_b={branch_b_intact_authentic}"
    );
    println!(
        "replay_branch_a_divergence=0 commands_replayed={} facts_replayed={}",
        replay_a.commands, replay_a.facts
    );
    println!(
        "replay_branch_b_divergence=0 commands_replayed={} facts_replayed={}",
        replay_b.commands, replay_b.facts
    );
    println!("custody_shift_initial: {}", baseline_iou_trace.description);
    println!("custody_shift_stolen:  {}", stolen_trace.description);
    println!("branch_a_broken_seal:  {}", broken_trace.description);
    println!("branch_b_broken_deed:  {}", broken_stall_trace.description);
    for m in &sweep_metrics {
        println!(
            "scrutiny={} audited={} detected={} convincing={} detection_rate={:.1}% falsely_enforced_gp={}",
            m.scrutiny,
            m.forgeries_audited,
            m.detected,
            m.convincing,
            m.detection_rate_pct(),
            m.falsely_enforced_gp
        );
    }
    for trace in &causal_traces {
        println!("audit_trace@500: {trace}");
    }

    std::fs::remove_dir_all(&dir).expect("cleanup");
}
