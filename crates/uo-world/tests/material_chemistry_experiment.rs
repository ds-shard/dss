//! Quantitative Multiplicative Material Chemistry & Forensic Scars Experiment Suite.
//!
//! Covers RFC-0006 Pillar B1 (multiplicative integer physics, zero item-vs-item branches) and
//! RFC-0009 (spatial `TerrainMark` forensic footprints) end-to-end through `uo-world` commands,
//! `uo-ecsr`, and `uo-db` op-log replay.
#![allow(clippy::expect_used)]

use std::path::PathBuf;

use uo_db::WorldDb;
use uo_ecsr::{
    AMBIENT_TEMPERATURE_C, EcsrWorld, GameCommand, MarkKind, MaterialProps, StimulusKind,
    effective_conductivity, effective_flammability,
};
use uo_types::{Facet, Point3D, Serial};
use uo_world::{HeadlessShard, ShardConfig, replay_op_log, world_at_tick};

fn temp_db_path(label: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("uo-world-chem-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("world.db");
    (dir, path)
}

/// Experiment A: **Shielding & Wetness Phase Transition**
///
/// Applies an identical Thermal stimulus (`intensity = 500`) across:
/// 1. Exposed `"parchment"` across wetness `0..=1000` step `100`
/// 2. Rain-soaked `"parchment"` (`Moisture` stimulus `900`)
/// 3. `"parchment"` contained inside `"oak_chest"` (`thermal_resistance = 500`)
/// 4. `"parchment"` contained inside `"iron_lockbox"` (`thermal_resistance = 880`)
#[test]
fn experiment_a_shielding_and_wetness_phase_transition() {
    const THERMAL_INTENSITY: u16 = 500;
    const STEPS: u64 = 15;
    let pos = Point3D::new(100, 100, 0);

    println!(
        "\n=== EXPERIMENT A: Shielding & Wetness Phase Transition (Thermal={THERMAL_INTENSITY}) ==="
    );
    println!(
        "{:<24} | {:>7} | {:>7} | {:>8} | {:>9} | {:>12} | {:>11}",
        "Scenario", "Wetness", "Ignited", "PeakTemp", "SurvTick", "IntegrityRem", "Ash/Scorch"
    );
    println!("{}", "-".repeat(94));

    let mut ignited_wetnesses = Vec::new();
    let mut survived_wetnesses = Vec::new();

    for wetness in (0..=1000u16).step_by(100) {
        let mut world = EcsrWorld::new();
        let deed = world
            .spawn_ground_item("parchment", Facet::Felucca, pos, 1, None)
            .expect("spawn parchment");
        let mut st = world.material_state(deed).expect("ok").expect("state");
        st.wetness = wetness;
        world.set_material_state(deed, st).expect("set wetness");

        world
            .apply_stimulus(
                Facet::Felucca,
                pos,
                0,
                None,
                StimulusKind::Thermal,
                THERMAL_INTENSITY,
                1,
            )
            .expect("thermal");

        let mut ever_ignited = false;
        let mut peak_temp = AMBIENT_TEMPERATURE_C;
        let mut survival_tick: Option<u64> = None;

        if let Some(s) = world.material_state(deed).ok().flatten() {
            ever_ignited |= s.ignited;
            peak_temp = peak_temp.max(s.temperature);
        } else {
            survival_tick = Some(1);
        }

        for tick in 2..=STEPS {
            world.step_chemistry(tick).expect("step");
            if let Some(s) = world.material_state(deed).ok().flatten() {
                ever_ignited |= s.ignited;
                peak_temp = peak_temp.max(s.temperature);
            } else if survival_tick.is_none() {
                survival_tick = Some(tick);
            }
        }

        let rem_integrity = world
            .material_state(deed)
            .ok()
            .flatten()
            .map_or(0, |s| s.integrity);
        let marks = world.marks_at(Facet::Felucca, pos);
        let ash_count = marks
            .iter()
            .filter(|(_, m)| m.mark_kind == MarkKind::Ash)
            .count();
        let scorch_count = marks
            .iter()
            .filter(|(_, m)| m.mark_kind == MarkKind::Scorch)
            .count();

        println!(
            "{:<24} | {:>7} | {:>7} | {:>7}C | {:>9} | {:>9}/30 | {:>5}/{:<5}",
            format!("exposed(wet={wetness})"),
            wetness,
            ever_ignited,
            peak_temp,
            survival_tick.map_or_else(|| "survived".to_string(), |t| format!("tick {t}")),
            rem_integrity,
            ash_count,
            scorch_count
        );

        if ever_ignited {
            ignited_wetnesses.push(wetness);
        } else {
            survived_wetnesses.push(wetness);
        }
    }

    // Verify sharp wetness phase transition: dry ignites & burns away, soaked suppresses & survives.
    assert!(
        ignited_wetnesses.contains(&0) && ignited_wetnesses.contains(&500),
        "dry/damp exposed parchment must ignite: {ignited_wetnesses:?}"
    );
    assert!(
        survived_wetnesses.contains(&600) && survived_wetnesses.contains(&1000),
        "wetness >= 600 must suppress ignition: {survived_wetnesses:?}"
    );

    // Rain-soaked (Moisture stimulus) vs oak_chest vs iron_lockbox.
    let mut rain_world = EcsrWorld::new();
    let rain_deed = rain_world
        .spawn_ground_item("parchment", Facet::Felucca, pos, 1, None)
        .expect("spawn");
    rain_world
        .apply_stimulus(Facet::Felucca, pos, 0, None, StimulusKind::Moisture, 900, 0)
        .expect("rain");
    rain_world
        .apply_stimulus(
            Facet::Felucca,
            pos,
            0,
            None,
            StimulusKind::Thermal,
            THERMAL_INTENSITY,
            1,
        )
        .expect("fire");
    let mut rain_ignited = false;
    let mut rain_peak = AMBIENT_TEMPERATURE_C;
    for tick in 2..=STEPS {
        if let Some(s) = rain_world.material_state(rain_deed).expect("ok") {
            rain_ignited |= s.ignited;
            rain_peak = rain_peak.max(s.temperature);
        }
        rain_world.step_chemistry(tick).expect("step");
    }
    let rain_rem = rain_world
        .material_state(rain_deed)
        .expect("ok")
        .expect("rain deed survives")
        .integrity;
    assert!(!rain_ignited);
    assert_eq!(rain_rem, 30);
    println!(
        "{:<24} | {:>7} | {:>7} | {:>7}C | {:>9} | {:>9}/30 | {:>5}/{:<5}",
        "rain_soaked_parchment", "viaWet", rain_ignited, rain_peak, "survived", rain_rem, 0, 0
    );

    for (label, container_prefab) in [
        ("inside_oak_chest", "oak_chest"),
        ("inside_iron_lockbox", "iron_lockbox"),
    ] {
        let mut world = EcsrWorld::new();
        let chest = world
            .spawn_ground_item(container_prefab, Facet::Felucca, pos, 1, None)
            .expect("spawn container");
        let deed = world
            .spawn_item("deed", Some("parchment"), None)
            .expect("spawn deed");
        world.put_in_container(deed, chest).expect("contain");

        world
            .apply_stimulus(
                Facet::Felucca,
                pos,
                0,
                None,
                StimulusKind::Thermal,
                THERMAL_INTENSITY,
                1,
            )
            .expect("fire");

        let mut deed_ignited = false;
        let mut deed_peak = AMBIENT_TEMPERATURE_C;
        if let Some(s) = world.material_state(deed).expect("ok") {
            deed_ignited |= s.ignited;
            deed_peak = deed_peak.max(s.temperature);
        }
        for tick in 2..=STEPS {
            world.step_chemistry(tick).expect("step");
            if let Some(s) = world.material_state(deed).expect("ok") {
                deed_ignited |= s.ignited;
                deed_peak = deed_peak.max(s.temperature);
            }
        }
        let deed_rem = world
            .material_state(deed)
            .expect("ok")
            .expect("contained deed survives")
            .integrity;
        assert!(!deed_ignited, "{label} should shield deed from ignition");
        assert_eq!(deed_rem, 30, "{label} deed should retain full integrity");

        let marks = world.marks_at(Facet::Felucca, pos);
        let ash = marks
            .iter()
            .filter(|(_, m)| m.mark_kind == MarkKind::Ash)
            .count();
        let scorch = marks
            .iter()
            .filter(|(_, m)| m.mark_kind == MarkKind::Scorch)
            .count();
        println!(
            "{:<24} | {:>7} | {:>7} | {:>7}C | {:>9} | {:>9}/30 | {:>5}/{:<5}",
            label, 0, deed_ignited, deed_peak, "survived", deed_rem, ash, scorch
        );
    }

    // Also verify oil contamination amplifies effective flammability so even a mild spark ignites oiled parchment.
    let mut oil_world = EcsrWorld::new();
    let oiled_deed = oil_world
        .spawn_ground_item("parchment", Facet::Felucca, pos, 1, None)
        .expect("spawn");
    let dry_props = oil_world
        .material_props(oiled_deed)
        .expect("ok")
        .expect("props");
    let dry_state = oil_world
        .material_state(oiled_deed)
        .expect("ok")
        .expect("state");
    let base_flam = effective_flammability(&dry_props, &dry_state);
    oil_world
        .apply_stimulus(Facet::Felucca, pos, 0, None, StimulusKind::Oil, 800, 1)
        .expect("oil");
    let oiled_state = oil_world
        .material_state(oiled_deed)
        .expect("ok")
        .expect("state");
    let boosted_flam = effective_flammability(&dry_props, &oiled_state);
    assert!(
        boosted_flam > base_flam,
        "oil must boost effective flammability"
    );
    oil_world
        .apply_stimulus(Facet::Felucca, pos, 0, None, StimulusKind::Thermal, 220, 2)
        .expect("spark");
    assert!(
        oil_world
            .material_state(oiled_deed)
            .expect("ok")
            .expect("state")
            .ignited,
        "oiled parchment ignites from a mild 220 spark that leaves dry parchment unignited"
    );
}

/// Experiment B: **Wet-Floor Electrical Cascade**
///
/// Places porous items (`"cloth_cloak"` / `"parchment"`) along a 5-tile corridor `(100..=104, 100)`
/// across dry tiles vs `Puddle`-marked tiles and triggers a single `Electric` stimulus (`900`)
/// at `(100, 100, 0)`. Measures propagation hops, energy transferred, and integrity loss.
#[test]
fn experiment_b_wet_floor_electrical_cascade() {
    const CORRIDOR_LEN: u16 = 5;
    const ELECTRIC_INTENSITY: u16 = 900;

    let run_corridor = |with_puddles: bool, pre_wet: bool| {
        let mut world = EcsrWorld::new();
        let mut items = Vec::new();
        for dx in 0..CORRIDOR_LEN {
            let pos = Point3D::new(100 + dx, 100, 0);
            if with_puddles {
                world
                    .place_terrain_mark(Facet::Felucca, pos, MarkKind::Puddle, 900, 1, 40)
                    .expect("puddle");
            }
            let item = world
                .spawn_ground_item("cloth_cloak", Facet::Felucca, pos, 1, None)
                .expect("cloak");
            if pre_wet {
                world
                    .apply_stimulus(Facet::Felucca, pos, 0, None, StimulusKind::Moisture, 900, 1)
                    .expect("wet");
            }
            items.push(item);
        }

        let before: Vec<u16> = items
            .iter()
            .map(|&s| {
                world
                    .material_state(s)
                    .expect("ok")
                    .expect("state")
                    .integrity
            })
            .collect();
        let eff_cond_0 = effective_conductivity(
            &world.material_props(items[0]).expect("ok").expect("props"),
            &world.material_state(items[0]).expect("ok").expect("state"),
        );

        let report = world
            .apply_stimulus(
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                0,
                None,
                StimulusKind::Electric,
                ELECTRIC_INTENSITY,
                2,
            )
            .expect("electric");

        let per_tile_loss: Vec<u16> = items
            .iter()
            .zip(before.iter())
            .map(|(&s, &prev)| {
                let now = world
                    .material_state(s)
                    .ok()
                    .flatten()
                    .map_or(0, |st| st.integrity);
                prev.saturating_sub(now)
            })
            .collect();

        (report, eff_cond_0, per_tile_loss)
    };

    let (dry_rep, dry_cond, dry_losses) = run_corridor(false, false);
    let (puddle_rep, puddle_cond, puddle_losses) = run_corridor(true, false);
    let (soaked_rep, soaked_cond, soaked_losses) = run_corridor(true, true);

    println!(
        "\n=== EXPERIMENT B: Wet-Floor Electrical Cascade (Electric={ELECTRIC_INTENSITY}) ==="
    );
    println!(
        "{:<24} | {:>8} | {:>5} | {:>10} | {:>10} | PerTileLoss [0..4]",
        "Configuration", "EffCond0", "Hops", "EnergyXfer", "IntegLost"
    );
    println!("{}", "-".repeat(92));
    println!(
        "{:<24} | {:>8} | {:>5} | {:>10} | {:>10} | {:?}",
        "dry_tiles_dry_cloth",
        dry_cond,
        dry_rep.electric_hops,
        dry_rep.total_energy_transferred,
        dry_rep.total_integrity_lost,
        dry_losses
    );
    println!(
        "{:<24} | {:>8} | {:>5} | {:>10} | {:>10} | {:?}",
        "puddle_tiles_dry_cloth",
        puddle_cond,
        puddle_rep.electric_hops,
        puddle_rep.total_energy_transferred,
        puddle_rep.total_integrity_lost,
        puddle_losses
    );
    println!(
        "{:<24} | {:>8} | {:>5} | {:>10} | {:>10} | {:?}",
        "puddle_tiles_wet_cloth",
        soaked_cond,
        soaked_rep.electric_hops,
        soaked_rep.total_energy_transferred,
        soaked_rep.total_integrity_lost,
        soaked_losses
    );

    assert_eq!(
        dry_rep.electric_hops, 0,
        "dry non-conductive tiles must not chain"
    );
    assert_eq!(&dry_losses[1..], &[0, 0, 0, 0]);
    assert_eq!(
        puddle_rep.electric_hops, 4,
        "puddle corridor must propagate across all 4 hops"
    );
    assert!(puddle_rep.total_energy_transferred > dry_rep.total_energy_transferred);
    assert!(
        soaked_cond > dry_cond,
        "wetness * porosity amplifies conductivity"
    );
    assert!(
        soaked_rep.total_integrity_lost > puddle_rep.total_integrity_lost,
        "soaked cloth absorbs more electrical damage than dry cloth on puddles"
    );
    assert!(
        soaked_losses.iter().all(|&loss| loss > 0),
        "every tile along the wet puddle chain must take shock damage: {soaked_losses:?}"
    );
}

/// Experiment C: **Miasma Contamination & Forensic Persistence + Op-Log Replay**
///
/// Runs multi-tick Miasma spread leaving `MiasmaResidue` marks (blocked by `SaltLine`), custom
/// `DefineMaterialPrefab`, mid-run checkpointing, `replay_op_log` determinism (`Divergence == None`),
/// and `world_at_tick` / `load_recovery` equivalence across ticks.
#[tokio::test]
async fn experiment_c_miasma_forensic_persistence_and_replay() -> Result<(), String> {
    let (dir, db_path) = temp_db_path("exp-c");
    let config = ShardConfig {
        db_path: Some(db_path.clone()),
        ..ShardConfig::default()
    };

    let mut shard = HeadlessShard::open(config.clone()).map_err(|e| e.to_string())?;
    let mut per_tick_snapshots = vec![shard.world().snapshot()];
    let origin = Point3D::new(200, 200, 0);
    let east_neighbor = Point3D::new(201, 200, 0);
    let salted_west = Point3D::new(199, 200, 0);

    // 1. Define a custom material prefab via CommandKind 143 (`DefineMaterialPrefab`).
    shard
        .apply_command(GameCommand::DefineMaterialPrefab {
            name: "wax_seal".to_string(),
            display_name: "wax seal".to_string(),
            graphic: 0x1004,
            hue: 0x0021,
            weight: 1,
            props: MaterialProps {
                flammability: 700,
                conductivity: 0,
                brittleness: 600,
                buoyancy: 400,
                porosity: 50,
                thermal_resistance: 20,
                max_integrity: 20,
            },
        })
        .map_err(|e| format!("{e:?}"))?;

    // 2. Spawn items on origin, east neighbor, and salted west tile.
    let origin_cloak = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "cloth_cloak".to_string(),
            facet: Facet::Felucca,
            at: origin,
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .expect("cloak serial");
    let east_parchment = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "parchment".to_string(),
            facet: Facet::Felucca,
            at: east_neighbor,
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .expect("east parchment serial");
    let west_parchment = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "parchment".to_string(),
            facet: Facet::Felucca,
            at: salted_west,
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .expect("west parchment serial");
    let lockbox = shard
        .apply_command(GameCommand::SpawnItem {
            item_type: "iron_lockbox".to_string(),
            facet: Facet::Felucca,
            at: origin,
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .expect("lockbox serial");

    // Place a SaltLine barrier at `salted_west` (`CommandKind` 142).
    shard
        .apply_command(GameCommand::PlaceTerrainMark {
            facet: Facet::Felucca,
            at: salted_west,
            mark_kind: MarkKind::SaltLine,
            intensity: 900,
            created_tick: 0,
            decay_ticks: 0,
        })
        .map_err(|e| format!("{e:?}"))?;

    shard.step_default_tick().await;
    per_tick_snapshots.push(shard.world().snapshot());

    // Apply Miasma at `origin` (`CommandKind` 140).
    shard
        .apply_command(GameCommand::ApplyStimulus {
            facet: Facet::Felucca,
            at: origin,
            radius: 0,
            target: None,
            kind: StimulusKind::Miasma,
            intensity: 650,
            tick: shard.tick(),
        })
        .map_err(|e| format!("{e:?}"))?;

    println!("\n=== EXPERIMENT C: Miasma Spread, Forensic Persistence & Op-Log Replay ===");
    println!(
        "{:>4} | {:>12} | {:>12} | {:>12} | {:>10} | {:>12}",
        "Tick", "CloakInteg", "EastParch", "WestParch", "Lockbox", "MiasmaMarks"
    );
    println!("{}", "-".repeat(76));

    let log_row = |tick: u64, w: &EcsrWorld| {
        let fmt_int = |s: Serial| {
            w.material_state(s).ok().flatten().map_or_else(
                || "despawned".to_string(),
                |st| format!("{}/{}", st.integrity, st.contamination),
            )
        };
        let marks = w
            .marks_in_range(Facet::Felucca, origin, 5)
            .into_iter()
            .filter(|(_, m, _)| m.mark_kind == MarkKind::MiasmaResidue)
            .count();
        println!(
            "{:>4} | {:>12} | {:>12} | {:>12} | {:>10} | {:>12}",
            tick,
            fmt_int(origin_cloak),
            fmt_int(east_parchment),
            fmt_int(west_parchment),
            fmt_int(lockbox),
            marks
        );
    };
    log_row(shard.tick(), shard.world());
    shard.step_default_tick().await;
    per_tick_snapshots.push(shard.world().snapshot());
    log_row(shard.tick(), shard.world());

    for t in 0..8 {
        if t == 3 {
            assert!(shard.save_checkpoint(), "mid-run checkpoint must succeed");
        }
        shard.step_default_tick().await;
        per_tick_snapshots.push(shard.world().snapshot());
        log_row(shard.tick(), shard.world());
    }

    // Verify forensic legibility on origin & east neighbor, and SaltLine protection on west tile.
    let origin_forensics = shard.world().inspect_forensics(Facet::Felucca, origin);
    assert!(
        !origin_forensics.is_empty(),
        "origin tile must expose readable forensic evidence"
    );
    let east_marks = shard.world().marks_at(Facet::Felucca, east_neighbor);
    assert!(
        east_marks
            .iter()
            .any(|(_, m)| m.mark_kind == MarkKind::MiasmaResidue),
        "miasma must spread into unsalted east neighbor"
    );
    let west_marks = shard.world().marks_at(Facet::Felucca, salted_west);
    assert!(
        !west_marks
            .iter()
            .any(|(_, m)| m.mark_kind == MarkKind::MiasmaResidue),
        "SaltLine barrier must block miasma spread into west neighbor"
    );
    assert_eq!(
        shard
            .world()
            .material_state(west_parchment)
            .expect("ok")
            .expect("west parchment intact")
            .integrity,
        30,
        "parchment behind SaltLine must keep full integrity"
    );
    assert!(
        shard
            .world()
            .material_state(east_parchment)
            .ok()
            .flatten()
            .is_none_or(|s| s.integrity < 30),
        "unsalted east parchment must be corroded by spreading miasma"
    );
    let lockbox_integ = shard
        .world()
        .material_state(lockbox)
        .expect("ok")
        .expect("lockbox survives")
        .integrity;
    assert!(
        lockbox_integ >= 490,
        "non-porous iron_lockbox resists miasma corrosion: {lockbox_integ}"
    );

    let live_snapshot = shard.world().snapshot();
    drop(shard);

    // Verify 100% op-log command replay determinism (`Divergence == None`).
    let report = replay_op_log(&config).map_err(|e| e.to_string())?;
    println!("\nReplay report: {report}");
    assert_eq!(report.divergence, None, "{report}");
    assert!(
        report.commands >= 5,
        "expected chemistry commands in replay"
    );

    // Verify `world_at_tick` equivalence for every recorded tick!
    for (tick, expected_snap) in per_tick_snapshots.iter().enumerate() {
        let past = world_at_tick(&config, tick as u64).map_err(|e| e.to_string())?;
        assert_eq!(
            &past.world, expected_snap,
            "history rebuild diverged at tick {tick}"
        );
    }

    // Verify `WorldDb::load_recovery` rebuilds the exact final live snapshot.
    let db = WorldDb::open_read_only(&db_path).map_err(|e| e.to_string())?;
    let recovery = db
        .load_recovery()
        .map_err(|e| e.to_string())?
        .ok_or("recovery")?;
    let mut recovered = EcsrWorld::from_snapshot(&recovery.snapshot).map_err(|e| e.to_string())?;
    for fact in &recovery.facts {
        recovered
            .apply_fact(&fact.fact)
            .map_err(|e| e.to_string())?;
    }
    assert_eq!(recovered.snapshot(), live_snapshot);

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
