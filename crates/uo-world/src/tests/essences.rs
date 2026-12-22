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

/// [`duel`] with a green essence, for the tests that read no packet.
async fn ann_casting_at_bob() -> Result<(ShardState, Serial, Serial), String> {
    let (state, _, ann, bob) = duel(uo_ecsr::EssenceColor::Green).await?;
    Ok((state, ann, bob))
}

/// Two players two tiles apart in Felucca, under its law: Ann, an explorer who holds a fully
/// tamed (so never drifting) essence of `color` and fights Bob, and Bob, no explorer.
async fn duel(
    color: uo_ecsr::EssenceColor,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(4_096);
    let mut state = ShardState::new(
        ShardConfig {
            explorers: true,
            ..ShardConfig::default()
        },
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let run = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let mut players = Vec::new();
    for (account, name) in [(42, "Ann"), (43, "Bob")] {
        let serial = run(
            &mut state,
            GameCommand::CreateCharacter {
                account,
                slot: 0,
                name: name.to_string(),
                look: None,
            },
        )?
        .ok_or("a character")?;
        run(&mut state, GameCommand::LogIn { mobile: serial })?;
        let session = SessionId(account);
        state.sessions.insert(
            session,
            crate::state::SessionState {
                account: Some(account),
                ..Default::default()
            },
        );
        state.session_to_serial.insert(session, serial);
        state.serial_to_session.insert(serial, session);
        players.push(serial);
    }
    let (ann, bob) = (players[0], players[1]);
    let (facet, at) = state.config.spawn;
    run(
        &mut state,
        GameCommand::Teleport {
            mobile: bob,
            facet,
            to: Point3D::new(at.x + 2, at.y, at.z),
        },
    )?;
    state.enlist_explorer(ann);
    run(
        &mut state,
        GameCommand::DefineEssence {
            name: "Essence_Of_Ann".to_string(),
            props: uo_ecsr::EssenceProps {
                grade: 9,
                color,
                is_guardian: false,
                passive_id: 1,
                active_ids: [1, 0, 0, 0],
                soul_cost: 3,
            },
            graphic: 0x1F1C,
            hue: 0x0044,
        },
    )?;
    let essence = run(
        &mut state,
        GameCommand::SpawnEssenceDrop {
            prefab: "Essence_Of_Ann".to_string(),
            facet,
            pos: at,
            expires_tick: 10_000,
        },
    )?
    .ok_or("a drop")?;
    run(
        &mut state,
        GameCommand::AbsorbEssence {
            explorer: ann,
            essence,
        },
    )?;
    run(
        &mut state,
        GameCommand::AdvanceEssenceTaming {
            explorer: ann,
            essence,
            delta: uo_ecsr::ESSENCE_TAMING_MAX,
        },
    )?;
    run(
        &mut state,
        GameCommand::Attack {
            mobile: ann,
            target: Some(bob),
        },
    )?;
    Ok((state, rx, ann, bob))
}

/// Ann says "essence 0" and the wind-up runs out. Only the casts run, so nothing else that a
/// whole tick does touches the two.
async fn cast_essence(state: &mut ShardState, ann: Serial) {
    state.hear_essence(SessionId(42), ann, "essence 0").await;
    state.tick += crate::essences::ESSENCE_CAST_WINDUP_TICKS;
    state.run_essence_casts().await;
}

fn hits(state: &ShardState, mobile: Serial) -> u16 {
    state.world.vitals_of(mobile).map_or(0, |v| v.hits)
}

#[tokio::test]
async fn an_essence_cast_is_an_attack_the_law_weighs() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    // Ann's `Attack` was applied without the request that weighs it, as when the aggression of
    // the fight's first blow has already expired: only the cast can make it a crime.
    assert!(!state.law.is_criminal(ann, state.tick));
    let full = hits(&state, bob);
    cast_essence(&mut state, ann).await;
    assert!(hits(&state, bob) < full, "the cast landed");
    assert!(state.law.is_criminal(ann, state.tick), "a criminal act");

    state.world.set_hits(bob, 1).map_err(|e| format!("{e:?}"))?;
    state.tick += uo_ecsr::ESSENCE_CAST_COOLDOWN_TICKS;
    cast_essence(&mut state, ann).await;
    assert!(state.world.dead(bob).is_some(), "Bob dies of it");
    assert_eq!(state.world.murders(ann), 1, "and it is a murder");
    Ok(())
}

#[tokio::test]
async fn killing_a_players_pet_with_one_cast_is_a_crime() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    let (facet, at) = state.config.spawn;
    let run = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let pet = run(
        &mut state,
        GameCommand::SpawnCreature {
            name: "a dog".to_string(),
            body: 0x00D9,
            hue: 0,
            facet,
            at: Point3D::new(at.x, at.y + 1, at.z),
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        },
    )?
    .ok_or("a dog")?;
    run(
        &mut state,
        GameCommand::Tame {
            tamer: bob,
            creature: pet,
        },
    )?;
    state.world.set_hits(pet, 1).map_err(|e| format!("{e:?}"))?;
    run(
        &mut state,
        GameCommand::Attack {
            mobile: ann,
            target: Some(pet),
        },
    )?;
    cast_essence(&mut state, ann).await;
    assert_eq!(hits(&state, pet), 0, "the dog dies");
    assert!(state.law.is_criminal(ann, state.tick), "and it was Bob's");
    Ok(())
}

#[tokio::test]
async fn a_green_essence_poison_bites_and_names_its_caster() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    // The planner looks for the poisoned of a save on its first tick, not again.
    state.run_poison().await;
    cast_essence(&mut state, ann).await;
    assert_eq!(state.world.poison_of(bob), Some(0), "poisoned");
    let struck = hits(&state, bob);
    state.tick += crate::law::AGGRESSION_TICKS;
    state.run_poison().await;
    assert!(hits(&state, bob) < struck, "the poison bites");
    assert!(
        state.law.is_criminal(ann, state.tick),
        "the bite is its caster's harm"
    );
    Ok(())
}

/// Poison cast on a floor is no crime, there or where it bites later (RFC-0033 Invariant 5).
#[tokio::test]
async fn an_essence_poison_cast_on_a_floor_is_no_crime_in_the_plaza() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    state.run_poison().await;
    let (plaza, at) = state.config.spawn;
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let both_to = |state: &mut ShardState, facet| {
        [ann, bob].into_iter().try_for_each(|mobile| {
            state
                .apply_command(GameCommand::Teleport {
                    mobile,
                    facet,
                    to: at,
                })
                .map(|_| ())
                .map_err(|e| format!("{e:?}"))
        })
    };
    both_to(&mut state, floor1)?;
    cast_essence(&mut state, ann).await;
    assert_eq!(state.world.poison_of(bob), Some(0), "poisoned");
    both_to(&mut state, plaza)?;
    let struck = hits(&state, bob);
    state.tick += crate::law::AGGRESSION_TICKS;
    state.run_poison().await;
    assert!(hits(&state, bob) < struck, "the poison bites");
    assert!(!state.law.is_criminal(ann, state.tick));
    Ok(())
}

#[tokio::test]
async fn whoever_an_essence_strikes_recovers_and_a_creature_fights_back() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    let (facet, at) = state.config.spawn;
    let gob = state
        .apply_command(GameCommand::SpawnCreature {
            name: "a goblin".to_string(),
            body: 0x0011,
            hue: 0,
            facet,
            at: Point3D::new(at.x, at.y + 2, at.z),
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a goblin")?;
    // As above: whoever is below its max is looked for on the first tick only.
    state.run_regen().await;
    let watched = state.regen.watching();
    cast_essence(&mut state, ann).await;
    assert!(state.regen.watching() > watched, "Bob regenerates: {bob}");

    state
        .apply_command(GameCommand::Attack {
            mobile: ann,
            target: Some(gob),
        })
        .map_err(|e| format!("{e:?}"))?;
    state.tick += uo_ecsr::ESSENCE_CAST_COOLDOWN_TICKS;
    cast_essence(&mut state, ann).await;
    assert!(state.world.dead(gob).is_none(), "the goblin survives");
    assert_eq!(state.world.combatant(gob), Some(ann), "and fights back");
    Ok(())
}

#[tokio::test]
async fn an_essence_cast_slips_bandages_and_ends_hiding() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    state.bandaging.begin(bob, bob, 50, state.tick);
    state
        .apply_command(GameCommand::Hide {
            mobile: ann,
            stealth_steps: 0,
        })
        .map_err(|e| format!("{e:?}"))?;
    cast_essence(&mut state, ann).await;
    assert!(state.world.hidden(ann).is_none(), "casting gives her away");
    assert_eq!(
        state.bandaging.work_of(bob).map(|work| work.slips),
        Some(1),
        "Bob's fingers slip"
    );
    Ok(())
}

/// Every packet sent so far.
fn sent(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<ServerPacket> {
    let mut packets = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send { packet, .. } = command {
            packets.push(packet);
        }
    }
    packets
}

#[tokio::test]
async fn a_yellow_essence_bolt_falls_on_its_target() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Yellow).await?;
    cast_essence(&mut state, ann).await;
    let at = state.world.mobile_snapshot(bob).map(|b| b.pos);
    let bolts: Vec<_> = sent(&mut rx)
        .into_iter()
        .filter_map(|packet| match packet {
            ServerPacket::HuedEffect { effect, .. }
                if effect.kind == uo_protocol::EffectKind::Lightning =>
            {
                Some(effect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(bolts.len(), 2, "each of the two sees it");
    for bolt in bolts {
        assert_eq!(bolt.source, bob, "the client strikes the source");
        assert_eq!(Ok(bolt.from), at);
    }
    Ok(())
}

/// The living do not see a ghost, yet they see the bolt that made it one.
#[tokio::test]
async fn the_caster_sees_the_bolt_that_kills_its_target() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Yellow).await?;
    state.world.set_hits(bob, 1).map_err(|e| e.to_string())?;
    cast_essence(&mut state, ann).await;
    assert!(state.world.dead(bob).is_some(), "the bolt killed Bob");
    let bolts = sent(&mut rx)
        .iter()
        .filter(|packet| {
            matches!(packet, ServerPacket::HuedEffect { effect, .. }
                if effect.kind == uo_protocol::EffectKind::Lightning)
        })
        .count();
    assert_eq!(bolts, 2, "Ann sees it as Bob does");
    Ok(())
}

#[tokio::test]
async fn a_blue_essence_cure_clears_the_poisoned_bar() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Blue).await?;
    assert!(state.poison_mobile(bob, ann, 0).await, "Ann is poisoned");
    sent(&mut rx);
    cast_essence(&mut state, ann).await;
    assert_eq!(state.world.poison_of(ann), None, "cured");
    assert!(
        sent(&mut rx).iter().any(|packet| matches!(
            packet,
            ServerPacket::Healthbar { serial, value: 0, .. } if *serial == ann
        )),
        "and shown so"
    );
    Ok(())
}

#[tokio::test]
async fn no_essence_strikes_a_character_whose_player_logged_out() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    let full = hits(&state, bob);
    let soul = state.world.explorer_progress(ann).map(|p| p.soul_power);
    state.handle_disconnect(SessionId(43)).await;
    assert_eq!(state.world.combatant(ann), Some(bob), "still her foe");
    cast_essence(&mut state, ann).await;
    assert!(full > 0 && hits(&state, bob) == full, "nothing lands");
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        soul,
        "and nothing is spent"
    );
    assert!(!state.law.is_criminal(ann, state.tick), "nor is it a crime");
    Ok(())
}

#[tokio::test]
async fn an_essence_cast_ends_with_its_caster_gone() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    let full = hits(&state, bob);
    let soul = state.world.explorer_progress(ann).map(|p| p.soul_power);
    state.hear_essence(SessionId(42), ann, "essence 0").await;
    state.handle_disconnect(SessionId(42)).await;
    state.tick += crate::essences::ESSENCE_CAST_WINDUP_TICKS;
    state.run_essence_casts().await;
    assert_eq!(hits(&state, bob), full, "nothing lands");
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        soul,
        "and nothing is spent"
    );
    Ok(())
}
