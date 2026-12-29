//! RFC-0006 Pillar B4 Quantitative Counterfactual Experiment:
//! Quantum Mirror World Spirits & Cross-Realm Entanglement on a real `uo-db` op-log with
//! RFC-0008 timeline branching (`fork_branch_at` / `load_at_tick`).
//!
//! Run with output:
//! `cargo test -p uo-world --test mirror_entanglement_experiment -- --nocapture`
#![allow(clippy::expect_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use uo_ecsr::{CreatureCmd, GameCommand, MirrorPhase, WorldSnapshot};
use uo_types::{Facet, Point3D, Serial};
use uo_world::{HeadlessShard, ShardConfig, TimelineStart, branches, replay_op_log, world_at_tick};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Result<Self, String> {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "uo-world-{tag}-{}-{}-{nanos}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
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

#[derive(Debug, Clone)]
struct SpiritMetrics {
    name: &'static str,
    serial: Serial,
    resonance: u16,
    phase: MirrorPhase,
    hue: u16,
    echo: String,
}

fn collect_metrics(
    shard: &HeadlessShard,
    spirits: &[(&'static str, Serial)],
) -> Result<Vec<SpiritMetrics>, String> {
    let mut out = Vec::with_capacity(spirits.len());
    for &(name, serial) in spirits {
        let spirit = shard
            .world()
            .mirror_spirit(serial)
            .ok_or_else(|| format!("missing spirit {name} ({serial})"))?;
        let snap = shard
            .world()
            .mobile_snapshot(serial)
            .map_err(|e| e.to_string())?;
        let echo = shard
            .world()
            .inspect_mirror_echo(serial)
            .map_err(|e| e.to_string())?;
        out.push(SpiritMetrics {
            name,
            serial,
            resonance: spirit.resonance,
            phase: spirit.phase,
            hue: snap.hue,
            echo,
        });
    }
    Ok(out)
}

#[tokio::test]
async fn counterfactual_mirror_entanglement_rupture_vs_severing() -> Result<(), String> {
    let dir = TempDir::new("mirror-exp")?;
    let db_path = dir.db_path();
    let config = ShardConfig {
        db_path: Some(db_path.clone()),
        history_retention: None,
        ..ShardConfig::default()
    };

    // Congruent Felucca <-> Malas coordinates for Shrine & Guild Archive.
    let obelisk_pos = Point3D::new(1495, 1629, 10);
    let charter_pos = Point3D::new(1497, 1629, 10);
    let warden_pos = Point3D::new(1496, 1630, 10);

    let mut branch_a_snapshots: Vec<WorldSnapshot> = Vec::new();

    // ---- Tick 0 -> Tick 1: Shrine & Guild Archive setup across Felucca and Malas ----
    let mut shard = HeadlessShard::open(config.clone()).map_err(|e| e.to_string())?;
    branch_a_snapshots.push(shard.saved_snapshot());

    shard
        .apply_command(GameCommand::DefineItemType {
            item_type: "ShrineObelisk".to_string(),
            name: "shrine obelisk".to_string(),
            graphic: 0x1183,
            hue: 0x0000,
            weight: 250,
        })
        .map_err(|e| format!("{e:?}"))?;
    shard
        .apply_command(GameCommand::DefineItemType {
            item_type: "GuildCharter".to_string(),
            name: "guild charter".to_string(),
            graphic: 0x14F0,
            hue: 0x0481,
            weight: 1,
        })
        .map_err(|e| format!("{e:?}"))?;

    let obelisk = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "ShrineObelisk".to_string(),
            facet: Facet::Felucca,
            at: obelisk_pos,
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("obelisk serial")?;
    let charter = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "GuildCharter".to_string(),
            facet: Facet::Felucca,
            at: charter_pos,
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("charter serial")?;
    let warden = shard
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "Warden Aldric".to_string(),
            key: None,
            body: 0x0190,
            hue: 0x03EA,
            facet: Facet::Felucca,
            at: warden_pos,
            home: warden_pos,
            range: 2,
            temper: uo_world::Temper::Calm,
            stats: None,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("warden serial")?;

    // Congruent Malas Mirror Spirits (zero extra art assets: standard UO bodies + phase hue).
    let obelisk_wisp = shard
        .apply_command(GameCommand::SpawnMirrorSpirit {
            name: "Obelisk Echo Wisp".to_string(),
            body: 0x003A,
            material_facet: Facet::Felucca,
            mirror_facet: Facet::Malas,
            at: obelisk_pos,
            phase_hue: MirrorPhase::Latent.spectral_hue(),
            anchor_strength: 1000,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("obelisk_wisp serial")?;
    let charter_wraith = shard
        .apply_command(GameCommand::SpawnMirrorSpirit {
            name: "Charter Echo Wraith".to_string(),
            body: 0x001A,
            material_facet: Facet::Felucca,
            mirror_facet: Facet::Malas,
            at: charter_pos,
            phase_hue: MirrorPhase::Latent.spectral_hue(),
            anchor_strength: 900,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("charter_wraith serial")?;
    let veil_sentinel = shard
        .apply_command(GameCommand::SpawnMirrorSpirit {
            name: "Malas Veil Sentinel".to_string(),
            body: 0x03CA,
            material_facet: Facet::Felucca,
            mirror_facet: Facet::Malas,
            at: obelisk_pos,
            phase_hue: MirrorPhase::Latent.spectral_hue(),
            anchor_strength: 800,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("veil_sentinel serial")?;

    // Entangle Felucca anchors with Malas spirits + secondary spirit chain (wisp -> sentinel).
    shard
        .apply_command(GameCommand::EntangleEntities {
            a: obelisk,
            b: obelisk_wisp,
        })
        .map_err(|e| format!("{e:?}"))?;
    shard
        .apply_command(GameCommand::EntangleEntities {
            a: obelisk_wisp,
            b: veil_sentinel,
        })
        .map_err(|e| format!("{e:?}"))?;
    shard
        .apply_command(GameCommand::EntangleEntities {
            a: charter,
            b: charter_wraith,
        })
        .map_err(|e| format!("{e:?}"))?;
    shard
        .apply_command(GameCommand::EntangleEntities {
            a: warden,
            b: charter_wraith,
        })
        .map_err(|e| format!("{e:?}"))?;

    // Congruent facet isolation check: Malas spirits exist at identical (x, y), invisible in Felucca.
    assert!(
        !shard
            .world()
            .mobiles_in_range(Facet::Felucca, obelisk_pos, 0)
            .contains(&obelisk_wisp)
    );
    assert!(
        shard
            .world()
            .mobiles_in_range(Facet::Malas, obelisk_pos, 0)
            .contains(&obelisk_wisp)
    );

    shard.step_tick(0.05).await;
    assert_eq!(shard.tick(), 1);
    branch_a_snapshots.push(shard.saved_snapshot());

    // ---- Tick 2: First material trauma -> Latent -> Resonant ----
    shard
        .apply_command(GameCommand::PerturbMirror {
            anchor: obelisk,
            intensity: 350,
            reason: "seismic tremor beneath Felucca Shrine Obelisk".to_string(),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard
        .apply_command(GameCommand::PerturbMirror {
            anchor: charter,
            intensity: 400,
            reason: "cursed wax seal pressed onto Guild Charter".to_string(),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard.step_tick(0.05).await;
    assert_eq!(shard.tick(), 2);
    branch_a_snapshots.push(shard.saved_snapshot());

    let wisp_t2 = shard
        .world()
        .mirror_spirit(obelisk_wisp)
        .ok_or("obelisk_wisp")?;
    assert_eq!(
        (wisp_t2.resonance, wisp_t2.phase),
        (350, MirrorPhase::Resonant)
    );
    let charter_echo_t2 = shard
        .world()
        .inspect_mirror_echo(charter)
        .map_err(|e| e.to_string())?;
    assert!(charter_echo_t2.contains("Resonant across the Malas veil"));

    // ---- Tick 3 (Critical Pre-Rupture Fork Point): Resonant -> Manifest ----
    shard
        .apply_command(GameCommand::PerturbMirror {
            anchor: obelisk,
            intensity: 350,
            reason: "arcane surge fractures Shrine Obelisk plinth".to_string(),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard.step_tick(0.05).await;
    assert_eq!(shard.tick(), 3);
    branch_a_snapshots.push(shard.saved_snapshot());

    let fork_tick = 3_u64;
    let spirit_list = [
        ("Obelisk Echo Wisp", obelisk_wisp),
        ("Charter Echo Wraith", charter_wraith),
        ("Malas Veil Sentinel", veil_sentinel),
    ];
    let pre_rupture_metrics = collect_metrics(&shard, &spirit_list)?;
    assert_eq!(pre_rupture_metrics[0].phase, MirrorPhase::Manifest);
    assert_eq!(pre_rupture_metrics[0].resonance, 700);
    assert_eq!(
        pre_rupture_metrics[0].hue,
        MirrorPhase::Manifest.spectral_hue()
    );

    // ---- Branch A (Ticks 4..=6): Unchecked Perturbations -> Rupture ----
    shard
        .apply_command(GameCommand::PerturbMirror {
            anchor: obelisk,
            intensity: 300,
            reason: "unchecked blood-rite at Shrine Obelisk".to_string(),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard
        .apply_command(GameCommand::PerturbMirror {
            anchor: warden,
            intensity: 300,
            reason: "warden proximity shock echoing into Guild Charter".to_string(),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard.step_tick(0.05).await;
    assert_eq!(shard.tick(), 4);
    branch_a_snapshots.push(shard.saved_snapshot());

    for expected_tick in [5_u64, 6] {
        shard
            .apply_command(GameCommand::StepMirrorPhase { decay: 100 })
            .map_err(|e| format!("{e:?}"))?;
        shard.step_tick(0.05).await;
        assert_eq!(shard.tick(), expected_tick);
        branch_a_snapshots.push(shard.saved_snapshot());
    }

    let branch_a_metrics = collect_metrics(&shard, &spirit_list)?;
    let branch_a_ruptured = branch_a_metrics
        .iter()
        .filter(|m| m.phase == MirrorPhase::Ruptured)
        .count();
    let branch_a_total_resonance: u32 = branch_a_metrics
        .iter()
        .map(|m| u32::from(m.resonance))
        .sum();
    let branch_a_obelisk_echo = shard
        .world()
        .inspect_mirror_echo(obelisk)
        .map_err(|e| e.to_string())?;
    assert_eq!(branch_a_ruptured, 1, "obelisk_wisp must remain Ruptured");
    assert_eq!(branch_a_metrics[0].resonance, 1000);
    assert_eq!(
        branch_a_metrics[0].hue,
        MirrorPhase::Ruptured.spectral_hue()
    );
    assert!(branch_a_obelisk_echo.contains("Ruptured"));

    drop(shard);

    // Verify Branch A op-log replay & world_at_tick parity across ticks 0..=6.
    let report_a = replay_op_log(&config).map_err(|e| e.to_string())?;
    assert_eq!(report_a.divergence, None, "{report_a}");
    for (t, expected) in branch_a_snapshots.iter().enumerate() {
        let past = world_at_tick(&config, t as u64).map_err(|e| e.to_string())?;
        assert_eq!(
            &past.world, expected,
            "Branch A parity mismatch at tick {t}"
        );
    }

    // ---- Branch B (RFC-0008 Timeline Fork at tick 3 -> Sever Anchor -> Decay to Latent) ----
    let fork_config = ShardConfig {
        timeline: TimelineStart {
            branch: Some(0),
            rewind_to: Some(fork_tick),
        },
        ..config.clone()
    };
    let mut branch_b = HeadlessShard::open(fork_config).map_err(|e| e.to_string())?;
    assert_eq!(
        branch_b.active_branch().map_err(|e| e.to_string())?,
        Some(1)
    );
    assert_eq!(branch_b.tick(), fork_tick);
    assert_eq!(branch_b.saved_snapshot(), branch_a_snapshots[3]);

    let mut branch_b_snapshots: Vec<WorldSnapshot> = branch_a_snapshots[..=3].to_vec();

    // Tick 4: Warden severs primary obelisk entanglement & personal link BEFORE the trauma hits.
    branch_b
        .apply_command(GameCommand::SeverEntanglement {
            a: obelisk,
            b: obelisk_wisp,
        })
        .map_err(|e| format!("{e:?}"))?;
    branch_b
        .apply_command(GameCommand::SeverEntanglement {
            a: warden,
            b: charter_wraith,
        })
        .map_err(|e| format!("{e:?}"))?;
    branch_b
        .apply_command(GameCommand::PerturbMirror {
            anchor: obelisk,
            intensity: 300,
            reason: "unchecked blood-rite at Shrine Obelisk".to_string(),
        })
        .map_err(|e| format!("{e:?}"))?;
    branch_b
        .apply_command(GameCommand::PerturbMirror {
            anchor: warden,
            intensity: 300,
            reason: "warden proximity shock echoing into Guild Charter".to_string(),
        })
        .map_err(|e| format!("{e:?}"))?;
    branch_b.step_tick(0.05).await;
    assert_eq!(branch_b.tick(), 4);
    branch_b_snapshots.push(branch_b.saved_snapshot());

    // Severed anchors must prevent trauma propagation completely.
    assert_eq!(
        branch_b
            .world()
            .mirror_spirit(obelisk_wisp)
            .ok_or("obelisk_wisp")?
            .resonance,
        700
    );
    assert_eq!(
        branch_b
            .world()
            .mirror_spirit(charter_wraith)
            .ok_or("charter_wraith")?
            .resonance,
        360
    );

    // Ticks 5..=8: Decay returns all spirits safely to Latent (0 ruptures).
    for expected_tick in 5_u64..=8 {
        branch_b
            .apply_command(GameCommand::StepMirrorPhase { decay: 150 })
            .map_err(|e| format!("{e:?}"))?;
        branch_b.step_tick(0.05).await;
        assert_eq!(branch_b.tick(), expected_tick);
        branch_b_snapshots.push(branch_b.saved_snapshot());
    }

    let branch_b_metrics = collect_metrics(&branch_b, &spirit_list)?;
    let branch_b_ruptured = branch_b_metrics
        .iter()
        .filter(|m| m.phase == MirrorPhase::Ruptured)
        .count();
    let branch_b_total_resonance: u32 = branch_b_metrics
        .iter()
        .map(|m| u32::from(m.resonance))
        .sum();
    let branch_b_obelisk_echo = branch_b
        .world()
        .inspect_mirror_echo(obelisk)
        .map_err(|e| e.to_string())?;
    for m in &branch_b_metrics {
        assert_eq!(
            m.phase,
            MirrorPhase::Latent,
            "{} must decay to Latent",
            m.name
        );
        assert_eq!(m.hue, MirrorPhase::Latent.spectral_hue());
    }
    assert_eq!(branch_b_ruptured, 0);
    assert!(branch_b_obelisk_echo.contains("no mirror entanglement stirs"));

    drop(branch_b);

    // Verify Branch B op-log replay & world_at_tick parity across ancestor + forked ticks 0..=8.
    let report_b = replay_op_log(&config).map_err(|e| e.to_string())?;
    assert_eq!(report_b.divergence, None, "{report_b}");
    for (t, expected) in branch_b_snapshots.iter().enumerate() {
        let past = world_at_tick(&config, t as u64).map_err(|e| e.to_string())?;
        assert_eq!(
            &past.world, expected,
            "Branch B parity mismatch at tick {t}"
        );
    }

    let listed = branches(&config).map_err(|e| e.to_string())?;
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].head_tick, 6);
    assert_eq!(listed[1].fork.map(|f| (f.parent, f.tick)), Some((0, 3)));
    assert_eq!(listed[1].head_tick, 8);
    assert!(listed[1].active);

    println!("=== Mirror Entanglement Counterfactual Experiment (RFC-0006 B4 / RFC-0008) ===");
    println!(
        "Fork point: branch=0 tick={} | replay_a: commands={} facts={} div={:?} | replay_b: commands={} facts={} div={:?}",
        fork_tick,
        report_a.commands,
        report_a.facts,
        report_a.divergence,
        report_b.commands,
        report_b.facts,
        report_b.divergence
    );
    println!(
        "Branch A (Unchecked Rupture): total_resonance={branch_a_total_resonance} ruptured_spirits={branch_a_ruptured}/3"
    );
    for m in &branch_a_metrics {
        println!(
            "  [A] {} ({}) res={}/1000 phase={:?} hue=0x{:04X} | {}",
            m.name, m.serial, m.resonance, m.phase, m.hue, m.echo
        );
    }
    println!("  [A] Anchor echo (obelisk): {branch_a_obelisk_echo}");
    println!(
        "Branch B (Severed Anchor):    total_resonance={branch_b_total_resonance} ruptured_spirits={branch_b_ruptured}/3"
    );
    for m in &branch_b_metrics {
        println!(
            "  [B] {} ({}) res={}/1000 phase={:?} hue=0x{:04X} | {}",
            m.name, m.serial, m.resonance, m.phase, m.hue, m.echo
        );
    }
    println!("  [B] Anchor echo (obelisk): {branch_b_obelisk_echo}");

    Ok(())
}
