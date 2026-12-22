//! Essences (RFC-0033 §3): defining a kind, a drop, absorbing, taming and a temple's removal
//! go through `apply_command`, are logged, and replay with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

#[tokio::test]
async fn essences_replay_without_divergence() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(256);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let at = Point3D::new(1495, 1629, 10);
    let apply = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let explorer = apply(
        &mut state,
        GameCommand::SpawnCreature {
            name: "an explorer".to_string(),
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        },
    )?
    .ok_or("explorer")?;
    apply(
        &mut state,
        GameCommand::DefineEssence {
            name: "Essence_Goblin_Green".to_string(),
            props: uo_ecsr::EssenceProps {
                grade: 9,
                color: uo_ecsr::EssenceColor::Green,
                is_guardian: false,
                passive_id: 7,
                active_ids: [21, 0, 0, 0],
                soul_cost: 0,
            },
            graphic: 0x1F19,
            hue: 0x0044,
        },
    )?;
    let drop = |expires_tick| GameCommand::SpawnEssenceDrop {
        prefab: "Essence_Goblin_Green".to_string(),
        facet: Facet::Felucca,
        pos: at,
        expires_tick,
    };
    let held = apply(&mut state, drop(5_000))?.ok_or("drop")?;
    let other = apply(&mut state, drop(6_000))?.ok_or("drop")?;
    state.run_tick(0.05).await;

    apply(
        &mut state,
        GameCommand::AbsorbEssence {
            explorer,
            essence: held,
        },
    )?;
    let full = GameCommand::AbsorbEssence {
        explorer,
        essence: other,
    };
    assert_eq!(
        state.apply_command(full),
        Err(CommandRejection::Failed),
        "a level-1 explorer holds one essence"
    );
    apply(
        &mut state,
        GameCommand::AdvanceEssenceTaming {
            explorer,
            essence: held,
            delta: 250,
        },
    )?;
    let taming = state
        .world
        .held_essences(explorer)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        taming
            .iter()
            .map(|(_, a)| a.taming_progress)
            .collect::<Vec<_>>(),
        [250]
    );
    apply(
        &mut state,
        GameCommand::RemoveEssence {
            explorer,
            essence: held,
            temple_fee: 40,
        },
    )?;
    apply(
        &mut state,
        GameCommand::AbsorbEssence {
            explorer,
            essence: other,
        },
    )?;
    state.run_tick(0.05).await;

    let source = state
        .db
        .as_ref()
        .ok_or("a database")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(report.commands, 9, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

#[tokio::test]
async fn floor1_essence_combat_loop_casts_effects_interrupts_and_replays() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!(
        "uo-world-essence-combat-loop-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("world.db");

    let (mut db, recovery) =
        open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1 facet")?;
    let config = ShardConfig {
        db_path: Some(path.clone()),
        explorers: true,
        spawn: (floor1, crate::floor1::FLOOR1_HOME),
        ..ShardConfig::default()
    };
    let (tx, mut rx) = mpsc::channel(4_096);
    let mut state = ShardState::new(
        config.clone(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );

    let at = crate::floor1::FLOOR1_HOME;
    let target_at = Point3D::new(at.x + 2, at.y, at.z);
    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 42,
            slot: 0,
            name: "Lyra".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("explorer")?;
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    state
        .apply_command(GameCommand::LogIn { mobile: ann })
        .map_err(|e| format!("{e:?}"))?;
    let session = SessionId(42);
    state.sessions.insert(
        session,
        crate::state::SessionState {
            authenticated: true,
            ..Default::default()
        },
    );
    state.session_to_serial.insert(session, ann);
    state.serial_to_session.insert(ann, session);

    let gob = state
        .apply_command(GameCommand::SpawnCreature {
            name: "a goblin".to_string(),
            body: 0x0011,
            hue: 0,
            facet: floor1,
            at: target_at,
            home: target_at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("goblin")?;

    let dmg_before = crate::combat::status_damage(&state.world, ann);
    let hit_before = crate::combat::hit_chance(&state.world, ann, gob);

    state
        .apply_command(GameCommand::DefineEssence {
            name: "Essence_Goblin_Green".to_string(),
            props: uo_ecsr::EssenceProps {
                grade: 9,
                color: uo_ecsr::EssenceColor::Green,
                is_guardian: false,
                passive_id: 1,
                active_ids: [1, 0, 0, 0],
                soul_cost: 3,
            },
            graphic: 0x1F1C,
            hue: 0x0044,
        })
        .map_err(|e| format!("{e:?}"))?;
    let essence_drop = state
        .apply_command(GameCommand::SpawnEssenceDrop {
            prefab: "Essence_Goblin_Green".to_string(),
            facet: floor1,
            pos: at,
            expires_tick: 10_000,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("essence drop")?;
    state
        .apply_command(GameCommand::AbsorbEssence {
            explorer: ann,
            essence: essence_drop,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(12)
    );

    // Passive modifier boosts combat damage and hit chance immediately after absorption.
    let dmg_after = crate::combat::status_damage(&state.world, ann);
    let hit_after = crate::combat::hit_chance(&state.world, ann, gob);
    assert!(
        dmg_after.0 > dmg_before.0 && dmg_after.1 > dmg_before.1,
        "expected passive damage boost: {dmg_before:?} -> {dmg_after:?}"
    );
    assert!(
        hit_after > hit_before,
        "expected passive hit boost: {hit_before} -> {hit_after}"
    );

    // Target goblin and cast active via `[essence 0`.
    state
        .apply_command(GameCommand::Attack {
            mobile: ann,
            target: Some(gob),
        })
        .map_err(|e| format!("{e:?}"))?;
    let gob_hits_before = state
        .world
        .vitals_of(gob)
        .map(|v| v.hits)
        .map_err(|e| e.to_string())?;
    state
        .handle_unicode_speech(
            session,
            0,
            0,
            3,
            "ENU".to_string(),
            "[essence 0".to_string(),
        )
        .await;
    assert!(state.has_pending_essence_cast(ann), "wind-up queued");

    for _ in 0..=crate::essences::ESSENCE_CAST_WINDUP_TICKS {
        state.run_tick(0.05).await;
    }

    assert!(!state.has_pending_essence_cast(ann), "cast finished");
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(10),
        "active cast spent 2 soul power"
    );
    let taming = state
        .world
        .held_essences(ann)
        .map_err(|e| e.to_string())?
        .first()
        .map(|(_, a)| a.taming_progress);
    assert_eq!(taming, Some(uo_ecsr::ESSENCE_CAST_TAMING_GAIN));
    let gob_hits_after = state
        .world
        .vitals_of(gob)
        .map(|v| v.hits)
        .map_err(|e| e.to_string())?;
    assert!(
        gob_hits_after < gob_hits_before,
        "target took essence damage"
    );

    let mut saw_0x70 = false;
    let mut saw_0xc0 = false;
    let mut saw_0x11 = false;
    let mut saw_0x0b = false;
    while let Ok(cmd) = rx.try_recv() {
        if let NetCommand::Send { packet, .. } = cmd {
            match packet {
                ServerPacket::GraphicalEffect(_) => saw_0x70 = true,
                ServerPacket::HuedEffect { .. } => saw_0xc0 = true,
                ServerPacket::MobileStatus { serial, .. } if serial == ann => saw_0x11 = true,
                ServerPacket::Damage { serial, .. } if serial == gob => saw_0x0b = true,
                _ => {}
            }
        }
    }
    assert!(saw_0x70, "expected 0x70 wind-up visual effect");
    assert!(saw_0xc0, "expected 0xC0 hued cast effect");
    assert!(saw_0x11, "expected 0x11 status sync after SoulPower spent");
    assert!(saw_0x0b, "expected 0x0B damage packet");

    // Casting while on cooldown does not queue or spend soul power.
    state
        .handle_unicode_speech(session, 0, 0, 3, "ENU".to_string(), "essence 0".to_string())
        .await;
    assert!(!state.has_pending_essence_cast(ann), "blocked by cooldown");
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(10)
    );

    // After cooldown expires, starting a cast and interrupting it spends nothing.
    state.tick = state
        .tick
        .saturating_add(uo_ecsr::ESSENCE_CAST_COOLDOWN_TICKS);
    state
        .handle_unicode_speech(
            session,
            0,
            0,
            3,
            "ENU".to_string(),
            "[essence 0".to_string(),
        )
        .await;
    assert!(state.has_pending_essence_cast(ann));
    assert!(state.interrupt_execution(ann).await);
    assert!(!state.has_pending_essence_cast(ann));
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(10),
        "interrupted cast must not spend soul power"
    );

    state.run_tick(0.05).await;
    assert!(state.save_world());
    drop(state);

    let report = crate::replay_op_log_from(&config, 0).map_err(|e| e.to_string())?;
    assert_eq!(report.divergence, None, "{report}");

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
