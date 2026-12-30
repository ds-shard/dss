//! Essences (RFC-0033 §3): defining a kind, a drop, absorbing and taming go through
//! `apply_command`, are logged, and replay with no divergence. The temple's removal is in
//! `inn_temple.rs`.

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
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "an explorer".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }),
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
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(report.commands, 7, "{report}");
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
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a goblin".to_string(),
            key: Some(RuleKey::of("goblin")),
            body: 0x0011,
            hue: 0,
            facet: floor1,
            at: target_at,
            home: target_at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("goblin")?;

    let dmg_before = crate::combat::status_damage(&state.config.content.skills, &state.world, ann);
    let hit_before =
        crate::combat::hit_chance(&state.config.content.skills, &state.world, ann, gob);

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
    let dmg_after = crate::combat::status_damage(&state.config.content.skills, &state.world, ann);
    let hit_after = crate::combat::hit_chance(&state.config.content.skills, &state.world, ann, gob);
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
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: ann,
            target: Some(gob),
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.handle_war_mode(session, true).await;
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
            ..all_in_sight()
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
        GameCommand::Combat(CombatCmd::Attack {
            mobile: ann,
            target: Some(bob),
        }),
    )?;
    let war = GameCommand::Combat(CombatCmd::SetWarMode {
        mobile: ann,
        war_mode: true,
    });
    run(&mut state, war)?;
    Ok((state, rx, ann, bob))
}

/// Ann says "essence 0" and the wind-up runs out. Only the casts run, so nothing else that a
/// whole tick does touches the two.
async fn cast_essence(state: &mut ShardState, ann: Serial) {
    state.hear(ann, "essence 0").await;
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
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a dog".to_string(),
            key: Some(RuleKey::of("dog")),
            body: 0x00D9,
            hue: 0,
            facet,
            at: Point3D::new(at.x, at.y + 1, at.z),
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }),
    )?
    .ok_or("a dog")?;
    run(
        &mut state,
        GameCommand::Creature(CreatureCmd::Tame {
            tamer: bob,
            creature: pet,
        }),
    )?;
    state.world.set_hits(pet, 1).map_err(|e| format!("{e:?}"))?;
    run(
        &mut state,
        GameCommand::Combat(CombatCmd::Attack {
            mobile: ann,
            target: Some(pet),
        }),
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
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a goblin".to_string(),
            key: Some(RuleKey::of("goblin")),
            body: 0x0011,
            hue: 0,
            facet,
            at: Point3D::new(at.x, at.y + 2, at.z),
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a goblin")?;
    // As above: whoever is below its max is looked for on the first tick only.
    state.run_regen().await;
    let watched = state.regen.watching();
    cast_essence(&mut state, ann).await;
    assert!(state.regen.watching() > watched, "Bob regenerates: {bob}");

    state
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: ann,
            target: Some(gob),
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.tick += uo_ecsr::ESSENCE_CAST_COOLDOWN_TICKS;
    cast_essence(&mut state, ann).await;
    assert!(state.world.dead(gob).is_none(), "the goblin survives");
    assert_eq!(state.world.combatant(gob), Some(ann), "and fights back");
    Ok(())
}

#[tokio::test]
async fn an_essence_cast_ends_hiding() -> Result<(), String> {
    // Hiding ends war mode, so only an essence that mends is cast from hiding.
    let (mut state, _rx, ann, _bob) = duel(uo_ecsr::EssenceColor::Blue).await?;
    state
        .apply_command(GameCommand::Hide {
            mobile: ann,
            stealth_steps: 0,
        })
        .map_err(|e| format!("{e:?}"))?;
    cast_essence(&mut state, ann).await;
    assert!(state.world.hidden(ann).is_none(), "casting gives her away");
    Ok(())
}

#[tokio::test]
async fn an_essence_cast_slips_bandages() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    state.bandaging.begin(bob, bob, None, 50, state.tick);
    cast_essence(&mut state, ann).await;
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

/// The caster reads its stamina off its status bar (`0x11`); its party has only `0xA3`.
#[tokio::test]
async fn a_party_is_shown_the_stamina_a_blue_essence_gives_back() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Blue).await?;
    super::rescue::joins(&mut state, ann, SessionId(43), bob).await;
    let tired = state.world.tire(ann, 5).map_err(|e| e.to_string())?.stam;
    sent(&mut rx);
    cast_essence(&mut state, ann).await;
    let now = state.world.vitals_of(ann).map_err(|e| e.to_string())?;
    assert!(now.stam > tired, "it gives stamina back");
    let to_bob = ServerPacket::UpdateStamina {
        serial: ann,
        stam_max: now.stam_max,
        stam: now.stam,
    };
    let shown = super::portals::sent(&mut rx);
    assert!(shown.contains(&(SessionId(43), to_bob)), "Bob's party bar");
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
    state.hear(ann, "essence 0").await;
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

/// What a player's client sends.
async fn from(state: &mut ShardState, session: SessionId, packet: ClientPacket) {
    let version = ClientVersion::default();
    state.handle_packet(session, version, packet).await;
}

async fn double_click(state: &mut ShardState, session: SessionId, serial: Serial) {
    let click = ClientPacket::DoubleClick {
        serial,
        paperdoll: false,
    };
    from(state, session, click).await;
}

/// A goblin with one hit left, or `hits`, one tile east of where the first floor begins.
fn goblin(state: &mut ShardState, hits: u16) -> Result<Serial, String> {
    let home = crate::floor1::FLOOR1_HOME;
    let at = Point3D::new(home.x + 1, home.y, home.z);
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a goblin".to_string(),
        key: Some(RuleKey::of("goblin")),
        body: 0x0011,
        hue: 0,
        facet: uo_ecsr::floor_facet(1).ok_or("floor 1")?,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: Some(uo_ecsr::CreatureStats {
            hits,
            stats: uo_ecsr::Stats {
                str_val: 10,
                dex_val: 10,
                int_val: 10,
            },
            damage: uo_ecsr::DamageRange { min: 1, max: 1 },
            skills: Vec::new(),
        }),
    });
    portals::run(state, spawn)?.ok_or_else(|| "a goblin".to_string())
}

/// An essence of `color` and `soul_cost`, `dx` tiles east of where the first floor begins.
fn essence(
    state: &mut ShardState,
    color: uo_ecsr::EssenceColor,
    soul_cost: u16,
    dx: u16,
) -> Result<Serial, String> {
    essence_until(state, color, soul_cost, dx, 1_000_000)
}

/// [`essence`], to fade at `expires_tick`.
fn essence_until(
    state: &mut ShardState,
    color: uo_ecsr::EssenceColor,
    soul_cost: u16,
    dx: u16,
    expires_tick: u64,
) -> Result<Serial, String> {
    let name = format!("Essence_Test_{color:?}_{soul_cost}");
    let define = GameCommand::DefineEssence {
        name: name.clone(),
        props: uo_ecsr::EssenceProps {
            grade: 9,
            color,
            is_guardian: false,
            passive_id: 1,
            active_ids: [1, 0, 0, 0],
            soul_cost,
        },
        graphic: 0x1F1C,
        hue: 0,
    };
    portals::run(state, define)?;
    let home = crate::floor1::FLOOR1_HOME;
    let spawn = GameCommand::SpawnEssenceDrop {
        prefab: name,
        facet: uo_ecsr::floor_facet(1).ok_or("floor 1")?,
        pos: Point3D::new(home.x + dx, home.y, home.z),
        expires_tick,
    };
    portals::run(state, spawn)?.ok_or_else(|| "an essence".to_string())
}

/// Ann and Bob side by side on a first floor with no creatures of its own.
async fn below() -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, mut rx, ann, bob) = portals::plaza().await?;
    state.config.creatures.clear();
    portals::both_below(&mut state, ann, bob)?;
    state.ensure_backpack(ann);
    portals::sent(&mut rx);
    Ok((state, rx, ann, bob))
}

fn told(packets: &[(SessionId, ServerPacket)], to: SessionId, words: &str) -> bool {
    packets.iter().any(|(session, packet)| {
        *session == to
            && matches!(packet, ServerPacket::UnicodeMessage { text, .. } if text.contains(words))
    })
}

/// From the kill to the cast with nothing but what a client sends: Ann attacks goblins until
/// one leaves its essence, double-clicks it and speaks its power at the next goblin.
#[tokio::test]
async fn a_player_kills_absorbs_and_casts_from_its_client() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = below().await?;
    from(
        &mut state,
        portals::ANN,
        ClientPacket::WarModeRequest { war_mode: true },
    )
    .await;
    let mut drop = None;
    let mut kills = 0;
    'kills: for _ in 0..400 {
        let prey = goblin(&mut state, 1)?;
        from(
            &mut state,
            portals::ANN,
            ClientPacket::AttackRequest { serial: prey },
        )
        .await;
        for _ in 0..2_000 {
            state.run_tick(0.05).await;
            if !state.world.contains(prey) {
                kills += 1;
                drop = state.world.essence_drops().first().map(|(e, _)| *e);
                if drop.is_some() {
                    break 'kills;
                }
                break;
            }
        }
        portals::sent(&mut rx);
    }
    let drop = drop.ok_or("no essence in 400 kills")?;
    assert_eq!(
        state.world.species_kills(ann, "Essence_Goblin_Green"),
        Ok(kills),
        "each blow that kills counts once"
    );
    portals::sent(&mut rx);

    double_click(&mut state, portals::ANN, drop).await;
    let held = state.world.held_essences(ann).map_err(|e| e.to_string())?;
    assert_eq!(held.iter().map(|(e, _)| *e).collect::<Vec<_>>(), [drop]);
    let shown = portals::sent(&mut rx);
    assert!(told(&shown, portals::ANN, "say \"essence 0\""), "{shown:?}");
    for session in [portals::ANN, portals::BOB] {
        assert!(
            shown.contains(&(session, ServerPacket::RemoveEntity { serial: drop })),
            "the essence is off the ground on every screen"
        );
    }

    let foe = goblin(&mut state, 200)?;
    from(
        &mut state,
        portals::ANN,
        ClientPacket::AttackRequest { serial: foe },
    )
    .await;
    let speech = ClientPacket::UnicodeSpeechRequest {
        speech_type: 0,
        hue: 0x0035,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: "essence 0".to_string(),
    };
    from(&mut state, portals::ANN, speech).await;
    for _ in 0..=crate::essences::ESSENCE_CAST_WINDUP_TICKS {
        state.run_tick(0.05).await;
    }
    assert!(
        portals::sent(&mut rx)
            .iter()
            .any(|(_, packet)| matches!(packet, ServerPacket::HuedEffect { .. })),
        "the power goes off"
    );
    let taming = state.world.held_essences(ann).map_err(|e| e.to_string())?;
    assert_eq!(
        taming.first().map(|(_, held)| held.taming_progress),
        Some(uo_ecsr::ESSENCE_CAST_TAMING_GAIN)
    );
    Ok(())
}

/// A refused essence stays where it lies, and the player hears what stands in the way.
#[tokio::test]
async fn a_refused_essence_says_why() -> Result<(), String> {
    use uo_ecsr::EssenceColor::{Blue, Green, Red};
    let (mut state, mut rx, ann, bob) = below().await?;
    let far = essence(&mut state, Red, 17, 3)?;
    let dear = essence(&mut state, Red, 16, 1)?;
    let near = essence(&mut state, Green, 2, 2)?;
    let next = essence(&mut state, Blue, 2, 1)?;

    for (drop, words) in [
        (far, "too far away"),
        (dear, "needs 16 soul power, and you have 15"),
    ] {
        double_click(&mut state, portals::ANN, drop).await;
        assert!(
            told(&portals::sent(&mut rx), portals::ANN, words),
            "{words}"
        );
        assert!(state.world.essence_drop(drop).is_some(), "{words}");
    }

    double_click(&mut state, portals::ANN, near).await;
    assert!(
        state.world.essence_drop(near).is_none(),
        "two tiles is near"
    );
    portals::sent(&mut rx);
    double_click(&mut state, portals::ANN, next).await;
    let shown = portals::sent(&mut rx);
    assert!(
        told(&shown, portals::ANN, "no room for another"),
        "{shown:?}"
    );
    // Bob, who has a place free, cannot absorb what Ann holds.
    double_click(&mut state, portals::BOB, near).await;
    assert_eq!(state.world.held_essences(bob), Ok(Vec::new()));

    // Bob is knocked out beside an essence.
    portals::run(
        &mut state,
        GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: bob,
            damage: 10_000,
        }),
    )?;
    assert!(state.world.downed(bob).is_some());
    portals::sent(&mut rx);
    double_click(&mut state, portals::BOB, next).await;
    let shown = portals::sent(&mut rx);
    assert!(told(&shown, portals::BOB, "knocked out"), "{shown:?}");
    assert!(state.world.essence_drop(next).is_some());
    Ok(())
}

/// An essence picked up first is absorbed out of the pack, and leaves the open pack's window.
#[tokio::test]
async fn an_essence_in_the_pack_is_absorbed() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = below().await?;
    let drop = essence(&mut state, uo_ecsr::EssenceColor::Yellow, 2, 1)?;
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let session = state.sessions.entry(portals::ANN).or_default();
    session.open_containers.insert(pack);
    for command in [
        GameCommand::LiftItem {
            mobile: ann,
            item: drop,
            amount: None,
        },
        GameCommand::DropItem {
            mobile: ann,
            item: drop,
            target: uo_ecsr::DropTarget::Container {
                container: pack,
                pos: None,
            },
        },
    ] {
        portals::run(&mut state, command)?;
    }
    portals::sent(&mut rx);

    // It is Ann's: Bob cannot take it out of her pack.
    double_click(&mut state, portals::BOB, drop).await;
    assert!(state.world.essence_drop(drop).is_some());
    assert!(told(&portals::sent(&mut rx), portals::BOB, "not yours"));

    double_click(&mut state, portals::ANN, drop).await;
    assert_eq!(state.world.held_essences(ann).map(|held| held.len()), Ok(1));
    let shown = portals::sent(&mut rx);
    assert!(shown.contains(&(portals::ANN, ServerPacket::RemoveEntity { serial: drop })));
    assert!(
        shown.iter().any(|(to, packet)| *to == portals::ANN
            && matches!(packet, ServerPacket::MobileStatus { serial, .. } if *serial == ann)),
        "what it gives shows on the status bar"
    );
    Ok(())
}

/// Absorbing out of an innocent's corpse is looting, as lifting out of it is.
#[tokio::test]
async fn absorbing_out_of_an_innocents_corpse_is_looting() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = portals::plaza().await?;
    let drop = essence(&mut state, uo_ecsr::EssenceColor::Green, 2, 0)?;
    let (facet, at) = state.config.spawn;
    let prey = goblin(&mut state, 1)?;
    for mobile in [prey, ann] {
        let to = GameCommand::Teleport {
            mobile,
            facet,
            to: at,
        };
        portals::run(&mut state, to)?;
    }
    let strike = GameCommand::Combat(CombatCmd::Strike {
        attacker: ann,
        defender: prey,
        damage: 10,
    });
    let corpse = portals::run(&mut state, strike)?.ok_or("a corpse")?;
    // As if it were Bob's, who fell innocent.
    state.law.corpse_fell(&state.world, bob, corpse, state.tick);
    let stowed = state.world.put_in_container(drop, corpse);
    stowed.map_err(|e| e.to_string())?;

    assert!(!state.law.is_criminal(ann, state.tick));
    double_click(&mut state, portals::ANN, drop).await;
    assert_eq!(state.world.held_essences(ann).map(|held| held.len()), Ok(1));
    assert!(state.law.is_criminal(ann, state.tick));
    Ok(())
}

/// Re-runs what `state` logged since its last checkpoint: the same world, no divergence.
fn replays(state: &ShardState) -> Result<(), String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

fn lift(state: &mut ShardState, mobile: Serial, item: Serial) -> Result<(), String> {
    let lift = GameCommand::LiftItem {
        mobile,
        item,
        amount: None,
    };
    portals::run(state, lift).map(|_| ())
}

fn put_down(
    state: &mut ShardState,
    mobile: Serial,
    item: Serial,
    target: uo_ecsr::DropTarget,
) -> Result<(), String> {
    let drop = GameCommand::DropItem {
        mobile,
        item,
        target,
    };
    portals::run(state, drop).map(|_| ())
}

/// An essence nobody takes leaves the world on its tick, not before, and every screen it was
/// on; one with time left stays.
#[tokio::test]
async fn an_essence_on_the_ground_fades_on_its_tick() -> Result<(), String> {
    let (mut state, mut rx, _, _) = below().await?;
    let due = state.tick + 3;
    let fading = essence_until(&mut state, uo_ecsr::EssenceColor::Green, 2, 1, due)?;
    let later = essence_until(&mut state, uo_ecsr::EssenceColor::Red, 2, 1, due + 100)?;
    let gone = ServerPacket::RemoveEntity { serial: fading };
    for _ in 0..2 {
        state.run_tick(0.05).await;
        assert!(state.world.contains(fading), "at tick {}", state.tick);
    }
    assert!(!portals::sent(&mut rx).iter().any(|(_, p)| *p == gone));

    state.run_tick(0.05).await;
    assert_eq!(state.tick, due);
    assert!(!state.world.contains(fading), "its time is up");
    let shown = portals::sent(&mut rx);
    for session in [portals::ANN, portals::BOB] {
        let times = shown.iter().filter(|(to, p)| *to == session && *p == gone);
        assert_eq!(times.count(), 1, "{session:?} loses sight of it once");
    }
    assert!(state.world.contains(later));
    replays(&state)
}

/// What is not on the ground does not fade: an essence on a cursor, in a pack or in a corpse
/// keeps, and so does one absorbed. The clock still runs, so one put back on the ground past
/// its time goes at once.
#[tokio::test]
async fn an_essence_fades_only_on_the_ground() -> Result<(), String> {
    use uo_ecsr::EssenceColor::{Black, Blue, Green, Red};
    let (mut state, mut rx, ann, bob) = below().await?;
    let due = state.tick + 2;
    let on_cursor = essence_until(&mut state, Red, 2, 1, due)?;
    let in_pack = essence_until(&mut state, Blue, 2, 1, due)?;
    let in_corpse = essence_until(&mut state, Black, 2, 1, due)?;
    let absorbed = essence_until(&mut state, Green, 2, 1, due)?;
    let prey = goblin(&mut state, 1)?;
    let strike = GameCommand::Combat(CombatCmd::Strike {
        attacker: ann,
        defender: prey,
        damage: 10,
    });
    let corpse = portals::run(&mut state, strike)?.ok_or("a corpse")?;
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    for (item, container) in [(in_pack, pack), (in_corpse, corpse)] {
        lift(&mut state, ann, item)?;
        let into = uo_ecsr::DropTarget::Container {
            container,
            pos: None,
        };
        put_down(&mut state, ann, item, into)?;
    }
    portals::run(
        &mut state,
        GameCommand::AbsorbEssence {
            explorer: bob,
            essence: absorbed,
        },
    )?;
    lift(&mut state, ann, on_cursor)?;
    for _ in 0..10 {
        state.run_tick(0.05).await;
    }
    for essence in [on_cursor, in_pack, in_corpse, absorbed] {
        assert!(state.world.contains(essence), "{essence} is not lying");
    }

    portals::sent(&mut rx);
    let at = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let ground = uo_ecsr::DropTarget::Ground {
        facet: at.facet,
        pos: at.pos,
    };
    put_down(&mut state, ann, on_cursor, ground)?;
    state.run_tick(0.05).await;
    assert!(!state.world.contains(on_cursor), "back on the ground, late");
    let gone = ServerPacket::RemoveEntity { serial: on_cursor };
    assert!(portals::sent(&mut rx).contains(&(portals::BOB, gone)));
    for essence in [in_pack, in_corpse, absorbed] {
        assert!(state.world.contains(essence));
    }
    replays(&state)
}

/// A world saved with an essence long past its time (every one saved before they faded) loses
/// it on the first tick after a boot.
#[tokio::test]
async fn an_overdue_essence_fades_on_the_first_tick_after_a_boot() -> Result<(), String> {
    let (mut state, _rx, _, _) = below().await?;
    let due = state.tick + 50;
    let essence = essence_until(&mut state, uo_ecsr::EssenceColor::Green, 2, 1, due)?;
    state.run_tick(0.05).await;
    state.tick = due + 10_000;
    assert!(state.save_world());
    let mut db = state.db.take().ok_or("a database")?;
    drop(state);

    let recovery = db.load_recovery().map_err(|e| e.to_string())?;
    let recovery = recovery.ok_or("a checkpoint")?;
    let (world, tick) =
        build_world(Some(&mut db), Some(&recovery), None).map_err(|e| e.to_string())?;
    assert!(world.essence_drop(essence).is_some(), "saved with it");
    let (tx, _rx) = mpsc::channel(65_536);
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
    state.log_out_characters();
    state.run_tick(0.05).await;
    assert!(!state.world.contains(essence));
    replays(&state)
}

/// Poison kills for whoever gave it, as a blow does: the kill counts for the species, and the
/// curve may lay its essence.
#[tokio::test]
async fn a_kill_by_poison_counts_and_may_leave_an_essence() -> Result<(), String> {
    let kind = "Essence_Goblin_Green";
    let (mut state, mut rx, ann, _) = below().await?;
    let prey = goblin(&mut state, 5)?;
    assert!(state.poison_mobile(ann, prey, 4).await);
    for _ in 0..=crate::poison::DELAY {
        state.run_tick(0.05).await;
    }
    assert!(!state.world.contains(prey), "the poison killed it");
    assert_eq!(state.world.species_kills(ann, kind), Ok(1));

    for kills in 2..=600 {
        let prey = goblin(&mut state, 5)?;
        assert!(state.poison_mobile(ann, prey, 4).await);
        portals::sent(&mut rx);
        state.poison_pulse(prey, 10, Some(ann), false).await;
        assert_eq!(state.world.species_kills(ann, kind), Ok(kills));
        if let Some(&(essence, _)) = state.world.essence_drops().first() {
            assert!(portals::sent(&mut rx).iter().any(|(to, packet)| *to
                == portals::ANN
                && matches!(packet, ServerPacket::WorldItem { item, .. } if item.serial == essence)));
            state.run_tick(0.05).await;
            return replays(&state);
        }
    }
    Err("no essence in 600 kills".to_string())
}

/// Ann below with a goblin of `hits` as her foe, holding a tamed essence of `color`: it never
/// drifts, so its power lands whole.
async fn ann_casting_at_a_goblin(
    color: uo_ecsr::EssenceColor,
    hits: u16,
) -> Result<(ShardState, Serial, Serial), String> {
    let (mut state, _rx, ann, _) = below().await?;
    let power = essence(&mut state, color, 2, 1)?;
    double_click(&mut state, portals::ANN, power).await;
    portals::run(
        &mut state,
        GameCommand::AdvanceEssenceTaming {
            explorer: ann,
            essence: power,
            delta: uo_ecsr::ESSENCE_TAMING_MAX,
        },
    )?;
    state.run_tick(0.05).await;
    let prey = goblin(&mut state, hits)?;
    let attack = ClientPacket::AttackRequest { serial: prey };
    from(&mut state, portals::ANN, attack).await;
    state.handle_war_mode(portals::ANN, true).await;
    Ok((state, ann, prey))
}

/// A kill by an essence's power counts once too.
#[tokio::test]
async fn a_kill_by_a_cast_counts_once() -> Result<(), String> {
    let (mut state, ann, prey) = ann_casting_at_a_goblin(uo_ecsr::EssenceColor::Red, 1).await?;
    cast_essence(&mut state, ann).await;
    assert!(!state.world.contains(prey), "the bolt killed it");
    let kills = state.world.species_kills(ann, "Essence_Goblin_Green");
    assert_eq!(kills, Ok(1));
    state.run_tick(0.05).await;
    replays(&state)
}

/// The way a player poisons: a Green essence's power wounds a goblin and leaves poison in it,
/// and the poison's own pulse, with Ann no longer fighting, is the kill that counts, once.
#[tokio::test]
async fn a_kill_by_the_poison_of_a_cast_counts_once() -> Result<(), String> {
    let (mut state, ann, prey) = ann_casting_at_a_goblin(uo_ecsr::EssenceColor::Green, 10).await?;
    cast_essence(&mut state, ann).await;
    assert_eq!(state.world.poison_of(prey), Some(0), "poisoned");
    assert!(hits(&state, prey) > 0, "and alive");
    portals::run(
        &mut state,
        GameCommand::Combat(CombatCmd::Attack {
            mobile: ann,
            target: None,
        }),
    )?;
    for _ in 0..crate::poison::DELAY {
        state.run_tick(0.05).await;
        assert!(state.world.contains(prey), "nothing else hurts it");
    }
    state.run_tick(0.05).await;
    assert!(!state.world.contains(prey), "the first pulse killed it");
    let kills = state.world.species_kills(ann, "Essence_Goblin_Green");
    assert_eq!(kills, Ok(1));
    replays(&state)
}

/// Poison outlives whoever gave it: an explorer dead for good by the time it kills earns
/// neither the kill nor an essence.
#[tokio::test]
async fn the_dead_for_good_earn_nothing_from_their_poison() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = below().await?;
    while state.world.permadead(ann).is_none() {
        for command in [
            GameCommand::Combat(CombatCmd::Strike {
                attacker: bob,
                defender: ann,
                damage: 10_000,
            }),
            GameCommand::Combat(CombatCmd::ReviveDowned {
                mobile: ann,
                rescuer: bob,
            }),
        ] {
            let _ = state.apply_command(command);
        }
    }
    for _ in 0..600 {
        let prey = goblin(&mut state, 5)?;
        portals::run(
            &mut state,
            GameCommand::Combat(CombatCmd::Poison {
                actor: ann,
                mobile: prey,
                level: 4,
            }),
        )?;
        state.poison_pulse(prey, 10, Some(ann), false).await;
        assert!(!state.world.contains(prey));
    }
    assert_eq!(state.world.essence_drops(), []);
    Ok(())
}

/// #300: a cast that reaches its target after it was knocked out is refused before it costs or
/// does anything, though the target has hits it could take, and the law does not weigh it.
#[tokio::test]
async fn a_cast_at_someone_knocked_out_changes_nothing() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = duel(uo_ecsr::EssenceColor::Red).await?;
    state.enlist_explorer(bob);
    state.hear(ann, "essence 0").await;
    let fall = GameCommand::Combat(CombatCmd::KnockoutMobile {
        mobile: bob,
        attacker: None,
        wake_tick: 10_000,
    });
    state.apply_command(fall).map_err(|e| format!("{e:?}"))?;
    state.world.set_hits(bob, 5).map_err(|e| e.to_string())?;
    let soul = state.world.explorer_progress(ann).map(|p| p.soul_power);
    for _ in 0..=crate::essences::ESSENCE_CAST_WINDUP_TICKS {
        state.run_tick(0.05).await;
    }
    assert!(!state.has_pending_essence_cast(ann), "the wind-up ran out");
    assert_eq!(hits(&state, bob), 5, "nothing lands");
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        soul,
        "and nothing is spent"
    );
    assert!(!state.law.is_criminal(ann, state.tick), "nor is it a crime");
    replays(&state)
}

/// An essence still winding up is lost as its caster falls, by poison as by a blow, and not
/// only refused once it is due: someone may have got the caster up by then.
#[tokio::test]
async fn a_cast_under_way_ends_with_the_fall_of_its_caster() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Red).await?;
    state.enlist_explorer(ann);
    let full = hits(&state, bob);
    state.hear(ann, "essence 0").await;
    assert!(state.has_pending_essence_cast(ann));
    let poison = GameCommand::Combat(CombatCmd::Poison {
        actor: bob,
        mobile: ann,
        level: 0,
    });
    state.apply_command(poison).map_err(|e| format!("{e:?}"))?;
    let left = hits(&state, ann);
    state.poison_pulse(ann, left, Some(bob), false).await;
    assert!(state.world.downed(ann).is_some());
    let mut heard = false;
    while let Ok(command) = rx.try_recv() {
        heard |= matches!(command, NetCommand::Send {
            session: SessionId(42),
            packet: ServerPacket::UnicodeMessage { text, .. },
        } if text == "Your essence cast is interrupted.");
    }
    assert!(heard, "she is told");
    let revive = GameCommand::Combat(CombatCmd::ReviveDowned {
        mobile: ann,
        rescuer: bob,
    });
    state.apply_command(revive).map_err(|e| format!("{e:?}"))?;
    for _ in 0..=crate::essences::ESSENCE_CAST_WINDUP_TICKS {
        state.run_tick(0.05).await;
    }
    assert_eq!(hits(&state, bob), full, "nothing lands");
    replays(&state)
}

/// #303: the priest takes the essence out while its caster still winds up: the cast does
/// nothing, so it is no attack.
#[tokio::test]
async fn an_essence_taken_out_during_its_cast_is_no_attack() -> Result<(), String> {
    let (mut state, ann, bob) = ann_casting_at_bob().await?;
    let full = hits(&state, bob);
    state.hear(ann, "essence 0").await;
    let (essence, _) = state.world.held_essences(ann).map_err(|e| e.to_string())?[0];
    state
        .world
        .remove_essence(ann, essence)
        .map_err(|e| e.to_string())?;
    for _ in 0..=crate::essences::ESSENCE_CAST_WINDUP_TICKS {
        state.run_tick(0.05).await;
    }
    assert!(!state.has_pending_essence_cast(ann), "the wind-up ran out");
    assert_eq!(hits(&state, bob), full, "nothing lands");
    assert!(!state.law.is_criminal(ann, state.tick), "nor is it a crime");
    replays(&state)
}

/// An essence does not go through what stands between its caster and its target, neither as the
/// cast begins nor as it lands, and one that goes nowhere is no attack.
#[tokio::test]
async fn an_essence_does_not_reach_whoever_is_out_of_sight() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Red).await?;
    state.config.terrain = Some(ridge_terrain()?);
    let stand = |state: &mut ShardState, mobile, x| {
        let to = Point3D::new(x, 10, 0);
        let facet = Facet::Felucca;
        let go = GameCommand::Teleport { mobile, facet, to };
        let gone = state.apply_command(go);
        gone.map(|_| ()).map_err(|e| format!("{e:?}"))
    };
    let refusals = |rx: &mut mpsc::Receiver<NetCommand>| {
        let packets = sent(rx).into_iter();
        let refusal = |packet: &ServerPacket| {
            matches!(packet, ServerPacket::UnicodeMessage { text, .. }
                if text == "You cannot see your target.")
        };
        packets.filter(refusal).count()
    };
    let full = hits(&state, bob);
    // The ridge runs along x = 12.
    stand(&mut state, ann, 9)?;
    stand(&mut state, bob, 15)?;
    state.hear(ann, "essence 0").await;
    assert!(!state.has_pending_essence_cast(ann));
    assert_eq!(refusals(&mut rx), 1);

    stand(&mut state, bob, 7)?;
    state.hear(ann, "essence 0").await;
    assert!(state.has_pending_essence_cast(ann), "in the open");
    stand(&mut state, bob, 15)?;
    state.tick += crate::essences::ESSENCE_CAST_WINDUP_TICKS;
    state.run_essence_casts().await;
    assert_eq!(refusals(&mut rx), 1, "he got behind the ridge");
    assert_eq!(hits(&state, bob), full);
    assert!(!state.law.is_criminal(ann, state.tick));

    stand(&mut state, bob, 7)?;
    cast_essence(&mut state, ann).await;
    assert!(hits(&state, bob) < full, "no time lost to recharge");
    Ok(())
}

/// What the shard has told Ann since `rx` was last read.
fn told_ann(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<String> {
    let mut words = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            session: SessionId(42),
            packet: ServerPacket::UnicodeMessage { text, .. },
        } = command
        {
            words.push(text);
        }
    }
    words
}

/// Poison's bite breaks a cast under way, as a blow does.
#[tokio::test]
async fn a_poison_bite_breaks_a_cast() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Red).await?;
    let poison = GameCommand::Combat(CombatCmd::Poison {
        actor: bob,
        mobile: ann,
        level: 0,
    });
    state.apply_command(poison).map_err(|e| format!("{e:?}"))?;
    state.hear(ann, "essence 0").await;
    assert!(state.has_pending_essence_cast(ann));
    state.poison_pulse(ann, 1, Some(bob), false).await;
    assert!(!state.has_pending_essence_cast(ann));
    let words = told_ann(&mut rx);
    assert!(words.contains(&"Your essence cast is interrupted.".to_string()));
    Ok(())
}

/// Said again during its wind-up, an essence lands when it would have.
#[tokio::test]
async fn an_essence_said_again_does_not_start_over() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Red).await?;
    let full = hits(&state, bob);
    state.hear(ann, "essence 0").await;
    state.tick += crate::essences::ESSENCE_CAST_WINDUP_TICKS - 1;
    state.run_essence_casts().await;
    assert_eq!(hits(&state, bob), full, "not yet");
    state.hear(ann, "essence 0").await;
    assert_eq!(told_ann(&mut rx), ["You are already invoking an essence."]);
    state.tick += 1;
    state.run_essence_casts().await;
    assert!(hits(&state, bob) < full);
    Ok(())
}

/// Out of war mode an old foe is struck by no essence, as by no blade.
#[tokio::test]
async fn an_essence_strikes_only_in_war_mode() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = duel(uo_ecsr::EssenceColor::Red).await?;
    let peace = GameCommand::Combat(CombatCmd::SetWarMode {
        mobile: ann,
        war_mode: false,
    });
    state.apply_command(peace).map_err(|e| format!("{e:?}"))?;
    assert_eq!(state.world.combatant(ann), Some(bob), "still her foe");
    state.hear(ann, "essence 0").await;
    assert!(!state.has_pending_essence_cast(ann));
    let refused = ["You must be in war mode to invoke that essence."];
    assert_eq!(told_ann(&mut rx), refused);

    // Nor when she makes peace while it winds up, and that is no attack.
    let full = hits(&state, bob);
    state.handle_war_mode(SessionId(42), true).await;
    state.hear(ann, "essence 0").await;
    assert!(state.has_pending_essence_cast(ann));
    state.handle_war_mode(SessionId(42), false).await;
    state.tick += crate::essences::ESSENCE_CAST_WINDUP_TICKS;
    state.run_essence_casts().await;
    assert_eq!(told_ann(&mut rx), refused);
    assert_eq!(hits(&state, bob), full);
    assert!(!state.law.is_criminal(ann, state.tick));
    Ok(())
}

/// An essence that mends asks for no foe and no war mode, and what is shown of it lasts as long
/// as its animations do in the client: 16 frames of 50 ms, and 16 of 100.
#[tokio::test]
async fn a_mending_essence_is_shown_whole() -> Result<(), String> {
    let (mut state, mut rx, ann, _bob) = duel(uo_ecsr::EssenceColor::Blue).await?;
    let peace = GameCommand::Combat(CombatCmd::SetWarMode {
        mobile: ann,
        war_mode: false,
    });
    state.apply_command(peace).map_err(|e| format!("{e:?}"))?;
    cast_essence(&mut state, ann).await;
    let mut shown: Vec<_> = sent(&mut rx)
        .into_iter()
        .filter_map(|packet| match packet {
            ServerPacket::GraphicalEffect(effect) | ServerPacket::HuedEffect { effect, .. } => {
                Some((effect.item_id, effect.speed, effect.duration))
            }
            _ => None,
        })
        .collect();
    shown.dedup();
    assert_eq!(shown, [(0x373A, 5, 16), (0x376A, 5, 32)]);
    Ok(())
}

/// Whoever leaves the game in war mode comes back in it, and its client, which starts at peace,
/// is told so: an essence or a blow would surprise it otherwise.
#[tokio::test]
async fn a_player_comes_back_in_the_war_mode_it_left_in() -> Result<(), String> {
    for war_mode in [true, false] {
        let (mut state, mut rx, ann, _bob) = duel(uo_ecsr::EssenceColor::Red).await?;
        state.handle_war_mode(SessionId(42), war_mode).await;
        state.handle_disconnect(SessionId(42)).await;
        let _ = sent(&mut rx);
        let back = GameCommand::LogIn { mobile: ann };
        state.apply_command(back).map_err(|e| format!("{e:?}"))?;
        state.sessions.entry(SessionId(42)).or_default().account = Some(42);
        state.enter_world(SessionId(42), Ok(Some(ann)), 0).await;
        let stance = state.world.mobile_snapshot(ann).map(|me| me.war_mode);
        assert_eq!(stance, Ok(war_mode));
        let packets = sent(&mut rx).into_iter();
        let told = packets.filter(|p| matches!(p, ServerPacket::WarModeAck { war_mode: true }));
        assert_eq!(told.count(), usize::from(war_mode));
    }
    Ok(())
}

/// The stones a creature leaves are of a grade that is paid with, from the first corpse, which
/// brings their type to the world, to the next, and they replay as they fell.
#[tokio::test]
async fn corpses_leave_stones_of_a_grade() -> Result<(), String> {
    let (mut state, _rx, ann, _) = below().await?;
    let first = goblin(&mut state, 5)?;
    let stands = state.world.mobile_snapshot(first);
    let stands = stands.map_err(|e| e.to_string())?;
    state.config.creatures = vec![crate::CreatureSpawn {
        key: key_of(&stands.name),
        name: stands.name,
        body: stands.body,
        hue: 0,
        temper: Temper::Calm,
        facet: stands.facet,
        home: stands.pos,
        range: 0,
        count: 0,
        loot: vec![crate::Loot {
            item_type: crate::floor1::MAGIC_STONE.to_string(),
            chance: 100,
            min: 3,
            max: 3,
        }],
        stats: None,
        poison: None,
    }];
    assert!(!state.world.is_item_type(crate::floor1::MAGIC_STONE));
    let second = goblin(&mut state, 5)?;
    for prey in [first, second] {
        assert!(state.poison_mobile(ann, prey, 4).await);
        state.poison_pulse(prey, 10, Some(ann), false).await;
        assert!(!state.world.contains(prey));
    }
    let around = state.world.items_in_range(stands.facet, stands.pos, 1);
    let piles: Vec<_> = around
        .into_iter()
        .flat_map(|corpse| crate::weight::stone_piles(&state.world, corpse))
        .collect();
    assert_eq!(piles.len(), 2, "one in each corpse");
    for (pile, units) in piles {
        assert_eq!(units, 3);
        assert_eq!(crate::exchange::stone_grade(&state.world, pile), Some(9));
    }
    state.run_tick(0.05).await;
    replays(&state)
}
