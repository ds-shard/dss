//! Explorers fall instead of dying (RFC-0033 §6): a lethal `Strike` knocks an enlisted
//! explorer out while it has charges, the last fall or an execution leaves its corpse for
//! good, and the whole run replays with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

fn explorers_shard(explorers: bool) -> Result<ShardState, String> {
    heard_shard(explorers).map(|(state, _rx)| state)
}

/// [`explorers_shard`] with the packets it sends.
fn heard_shard(explorers: bool) -> Result<(ShardState, mpsc::Receiver<NetCommand>), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(65_536);
    let state = ShardState::new(
        ShardConfig {
            explorers,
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
    Ok((state, rx))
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

/// Re-runs what `state` logged since its last checkpoint: the same world, no divergence.
fn replays(state: &ShardState) -> Result<(), String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

/// A player character at the shard's spawn, and a creature beside it.
fn ann_and_bob(state: &mut ShardState) -> Result<(Serial, Serial), String> {
    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a character")?;
    let (_, at) = state.config.spawn;
    let bob = spawn(state, "Bob", Point3D::new(at.x + 1, at.y, at.z))?;
    Ok((ann, bob))
}

fn spawn(state: &mut ShardState, name: &str, at: Point3D) -> Result<Serial, String> {
    state
        .apply_command(GameCommand::SpawnCreature {
            name: name.to_string(),
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| format!("no {name}"))
}

#[tokio::test]
async fn an_explorer_falls_three_times_and_the_execution_is_for_good() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, bob) = ann_and_bob(&mut state)?;
    state.enlist_explorer(ann);
    assert!(state.world.is_explorer(ann), "the shard enlists her");
    let blow = GameCommand::Strike {
        attacker: bob,
        defender: ann,
        damage: 10_000,
    };
    for left in [2u8, 1, 0] {
        assert_eq!(state.apply_command(blow.clone()), Ok(None), "no corpse");
        assert!(state.world.downed(ann).is_some());
        assert_eq!(
            state
                .world
                .explorer_progress(ann)
                .map(|p| p.knockout_charges),
            Ok(left)
        );
        assert_eq!(
            state.apply_command(blow.clone()),
            Err(CommandRejection::Failed),
            "no blow lands on the fallen"
        );
        if left > 0 {
            state
                .apply_command(GameCommand::ReviveDowned {
                    mobile: ann,
                    rescuer: bob,
                })
                .map_err(|e| format!("{e:?}"))?;
            state.run_tick(0.05).await;
        }
    }
    let corpse = state
        .apply_command(GameCommand::ExecuteDowned {
            attacker: bob,
            victim: ann,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert!(corpse.is_some(), "her corpse and gear stay where she fell");
    assert!(state.world.permadead(ann).is_some());
    assert!(state.world.dead(ann).is_some(), "her ghost");
    assert_eq!(
        state.apply_command(GameCommand::Resurrect { mobile: ann }),
        Err(CommandRejection::Failed),
        "dead for good"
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
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

#[tokio::test]
async fn without_explorers_a_lethal_blow_still_kills() -> Result<(), String> {
    let mut state = explorers_shard(false)?;
    let (ann, bob) = ann_and_bob(&mut state)?;
    state.enlist_explorer(ann);
    assert!(!state.world.is_explorer(ann), "the shard enlists nobody");
    let corpse = state
        .apply_command(GameCommand::Strike {
            attacker: bob,
            defender: ann,
            damage: 10_000,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert!(corpse.is_some());
    Ok(())
}

/// Ann, an explorer knocked out by Bob, a player in war mode with a session, who then
/// targets her.
async fn bob_over_downed_ann(state: &mut ShardState) -> Result<(Serial, Serial), String> {
    let mut character = |account: u64, name: &str| {
        state
            .apply_command(GameCommand::CreateCharacter {
                account,
                slot: 0,
                name: name.to_string(),
                look: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| format!("no {name}"))
    };
    let ann = character(7, "Ann")?;
    let bob = character(8, "Bob")?;
    state.enlist_explorer(ann);
    state.serial_to_session.insert(bob, SessionId(9));
    for command in [
        GameCommand::SetWarMode {
            mobile: bob,
            war_mode: true,
        },
        GameCommand::Strike {
            attacker: bob,
            defender: ann,
            damage: 10_000,
        },
        GameCommand::Attack {
            mobile: bob,
            target: Some(ann),
        },
    ] {
        state
            .apply_command(command.clone())
            .map_err(|e| format!("{command:?}: {e:?}"))?;
    }
    assert!(state.world.downed(ann).is_some());
    Ok((ann, bob))
}

fn charges(state: &ShardState, ann: Serial) -> Option<u8> {
    state
        .world
        .explorer_progress(ann)
        .ok()
        .map(|progress| progress.knockout_charges)
}

#[tokio::test]
async fn an_execution_lands_after_five_seconds_of_casting() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, bob) = bob_over_downed_ann(&mut state).await?;
    for _ in 0..crate::knockout::EXECUTE_CAST_TICKS {
        state.run_tick(0.05).await;
    }
    assert_eq!(charges(&state, ann), Some(2), "still casting");
    state.run_tick(0.05).await;
    assert_eq!(charges(&state, ann), Some(1), "one charge drained");
    assert!(state.world.execute_cooldown(ann).is_some());
    assert_eq!(state.world.combatant(bob), None, "Bob lets go");
    Ok(())
}

#[tokio::test]
async fn leaving_war_mode_interrupts_the_execution() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, bob) = bob_over_downed_ann(&mut state).await?;
    for _ in 0..10 {
        state.run_tick(0.05).await;
    }
    state
        .apply_command(GameCommand::SetWarMode {
            mobile: bob,
            war_mode: false,
        })
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..2 * crate::knockout::EXECUTE_CAST_TICKS {
        state.run_tick(0.05).await;
    }
    assert_eq!(charges(&state, ann), Some(2), "the cast was interrupted");
    assert!(state.world.execute_cooldown(ann).is_none());
    Ok(())
}

#[tokio::test]
async fn explorers_count_floor_one_kills_and_the_curve_lays_essences() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, _) = ann_and_bob(&mut state)?;
    state.enlist_explorer(ann);
    let (_, at) = state.config.spawn;
    let mut drops = 0;
    for n in 0..600u16 {
        let goblin = spawn(&mut state, "a goblin", Point3D::new(at.x + 1, at.y, at.z))?;
        let fallen = state
            .world
            .mobile_snapshot(goblin)
            .map_err(|e| e.to_string())?;
        let corpse = state
            .apply_command(GameCommand::Strike {
                attacker: ann,
                defender: goblin,
                damage: 10_000,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or("a corpse")?;
        state.floor1_kill(ann, &fallen, corpse).await;
        assert_eq!(
            state.world.species_kills(ann, "Essence_Goblin_Green"),
            Ok(u32::from(n) + 1)
        );
        drops = drops.max(state.world.essence_drops().len());
        state.run_tick(0.05).await;
    }
    assert!(
        drops > 0,
        "the curve laid at least one essence in 600 kills"
    );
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
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

/// A floor-1 creature's corpse holds grade-9 magic stones (RFC-0033 §3.3, provisional): the
/// shard defines their type the first time one is looted, and the pile counts as stones the
/// temple takes.
#[tokio::test]
async fn floor_one_creatures_leave_magic_stones() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, _) = ann_and_bob(&mut state)?;
    let rule = state
        .config
        .creatures
        .iter()
        .find(|rule| rule.name == "a goblin")
        .cloned()
        .ok_or("the goblin rule")?;
    let goblin = state
        .apply_command(GameCommand::SpawnCreature {
            name: rule.name.clone(),
            body: rule.body,
            hue: rule.hue,
            facet: rule.facet,
            at: rule.home,
            home: rule.home,
            range: rule.range,
            temper: rule.temper,
            stats: rule.stats,
        })
        .map_err(|e| format!("spawn {e:?}"))?
        .ok_or("a goblin")?;
    let fallen = state
        .world
        .mobile_snapshot(goblin)
        .map_err(|e| e.to_string())?;
    let creature = state.world.creature(goblin).ok_or("a creature")?;
    state
        .world
        .set_mobile_position(ann, rule.facet, rule.home)
        .map_err(|e| e.to_string())?;
    let corpse = state
        .apply_command(GameCommand::Strike {
            attacker: ann,
            defender: goblin,
            damage: 10_000,
        })
        .map_err(|e| format!("strike {e:?}"))?
        .ok_or("a corpse")?;
    assert!(!state.world.is_item_type(crate::floor1::MAGIC_STONE));
    state.fill_corpse(&creature, &fallen, corpse);
    let piles: Vec<Serial> = state
        .world
        .items_in_container(corpse)
        .unwrap_or_default()
        .into_iter()
        .filter(|&item| state.world.is_magic_stone(item))
        .collect();
    let [pile] = piles[..] else {
        return Err(format!("one pile of stones, not {piles:?}"));
    };
    let units = state
        .world
        .item_stack(pile)
        .map_err(|e| e.to_string())?
        .amount;
    assert!(
        (1..=3).contains(&units),
        "a goblin leaves 1 to 3, not {units}"
    );
    Ok(())
}

/// RFC-0043 §3: poison that takes the last hits of an explorer knocks it out as a blow does,
/// and ends there, bar and all. With no charge left it is the end, the poisoner its cause.
#[tokio::test]
async fn poison_knocks_an_explorer_out_and_ends_there() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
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
    let session = SessionId(9);
    state.sessions.entry(session).or_default().account = Some(7);
    state
        .handle_create_character(session, creation("Ann"))
        .await;
    let ann = *state.session_to_serial.get(&session).ok_or("Ann")?;
    state.enlist_explorer(ann);
    let (_, at) = state.config.spawn;
    let bob = spawn(&mut state, "Bob", Point3D::new(at.x + 1, at.y, at.z))?;
    let mut told = || {
        let mut packets = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send { packet, .. } = command {
                packets.push(packet);
            }
        }
        packets
    };

    for left in [Some(2u8), Some(1), Some(0), None] {
        let hits = state.world.vitals_of(ann).map_err(|e| e.to_string())?.hits;
        // Down to one hit, so that the first pulse takes the last.
        if hits > 1 {
            state
                .apply_command(GameCommand::Strike {
                    attacker: bob,
                    defender: ann,
                    damage: hits - 1,
                })
                .map_err(|e| format!("{e:?}"))?;
        }
        assert!(
            state
                .poison_mobile(bob, ann, uo_ecsr::POISON_LEVEL_MAX)
                .await
        );
        told();
        for _ in 0..=crate::poison::DELAY {
            state.run_tick(0.05).await;
        }
        let packets = told();
        let bar = packets.iter().rev().find_map(|packet| match packet {
            ServerPacket::Healthbar { serial, value, .. } if *serial == ann => Some(*value),
            _ => None,
        });
        assert_eq!(bar, Some(0), "the bar is green no more");
        assert_eq!(state.world.poison_of(ann), None);
        let Some(left) = left else {
            assert!(said(
                &packets,
                "You have fallen for the last time. This explorer is gone for good."
            ));
            break;
        };
        assert!(state.world.downed(ann).is_some(), "out, not dead");
        assert!(state.world.dead(ann).is_none());
        assert_eq!(charges(&state, ann), Some(left));
        let told_of_fall = packets.iter().any(|packet| {
            matches!(packet, ServerPacket::UnicodeMessage { text, .. }
                if text.starts_with("You are knocked out."))
        });
        assert!(told_of_fall, "she is told");
        assert!(
            !state.poison_mobile(bob, ann, 0).await,
            "no poison takes in the fallen"
        );
        state
            .apply_command(GameCommand::ReviveDowned {
                mobile: ann,
                rescuer: bob,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    let end = state.world.permadead(ann).ok_or("the last fall")?;
    assert_eq!(end.cause_serial, Some(bob), "whoever poisoned her");
    assert!(state.world.dead(ann).is_some(), "her ghost");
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
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

/// Knocks `explorer` out with a blow of `by`, then gives it `hits`, as a world saved while the
/// fallen still regenerated has them.
fn fell_with_hits(
    state: &mut ShardState,
    explorer: Serial,
    by: Serial,
    hits: u16,
) -> Result<(), String> {
    state
        .apply_command(GameCommand::Strike {
            attacker: by,
            defender: explorer,
            damage: 10_000,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert!(state.world.downed(explorer).is_some());
    state
        .world
        .set_hits(explorer, hits)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// #300: whoever lies knocked out neither strikes, heals, eats nor regenerates, and no blow or
/// healing reaches it, whatever hits it has. Each refusal leaves the world as it was.
#[tokio::test]
async fn nothing_but_an_execution_reaches_the_fallen() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, bob) = ann_and_bob(&mut state)?;
    state.enlist_explorer(ann);
    let (facet, at) = state.config.spawn;
    state
        .apply_command(GameCommand::DefineItemType {
            item_type: "Bread".to_string(),
            name: "bread".to_string(),
            graphic: 0x103B,
            hue: 0,
            weight: 1,
        })
        .map_err(|e| format!("{e:?}"))?;
    let bread = state
        .apply_command(GameCommand::SpawnItem {
            item_type: "Bread".to_string(),
            facet,
            at,
            amount: 5,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a stack")?;
    state
        .world
        .set_hunger(ann, 5)
        .and_then(|_| state.world.set_hits(bob, 20))
        .and_then(|_| state.world.poison(bob, 0))
        .map_err(|e| e.to_string())?;
    fell_with_hits(&mut state, ann, bob, 5)?;

    let blow = |attacker, defender, damage| GameCommand::Strike {
        attacker,
        defender,
        damage,
    };
    let heal = |actor, patient| GameCommand::Restore {
        actor,
        patient,
        hits: 10,
        stam: 0,
        mana: 0,
    };
    let before = state.world.snapshot();
    for command in [
        blow(bob, ann, 3),
        blow(bob, ann, 10_000),
        blow(ann, bob, 3),
        heal(ann, ann),
        heal(ann, bob),
        heal(bob, ann),
        GameCommand::CurePoison {
            actor: ann,
            mobile: bob,
        },
        GameCommand::Regenerate {
            mobile: ann,
            hits: 1,
            stam: 1,
            mana: 1,
        },
        GameCommand::Eat {
            mobile: ann,
            item: bread,
            fill: 1,
            stam: 5,
        },
        GameCommand::ConsumeItem {
            mobile: ann,
            item: bread,
        },
    ] {
        assert_eq!(
            state.apply_command(command.clone()),
            Err(CommandRejection::Failed),
            "{command:?}"
        );
        assert_eq!(state.world.snapshot(), before, "{command:?}");
    }

    state
        .apply_command(GameCommand::ReviveDowned {
            mobile: ann,
            rescuer: bob,
        })
        .map_err(|e| format!("{e:?}"))?;
    for command in [heal(ann, ann), heal(bob, ann), blow(bob, ann, 3)] {
        state
            .apply_command(command.clone())
            .map_err(|e| format!("{command:?}: {e:?}"))?;
    }
    assert_eq!(state.world.vitals_of(ann).map(|v| v.hits), Ok(22));
    state.run_tick(0.05).await;
    replays(&state)
}

/// #300: an explorer lies there with no hits until its wake tick, gets up with one, and
/// regenerates from then on.
#[tokio::test]
async fn the_fallen_regain_nothing_until_they_wake() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, bob) = ann_and_bob(&mut state)?;
    state.enlist_explorer(ann);
    state
        .apply_command(GameCommand::LogIn { mobile: ann })
        .map_err(|e| format!("{e:?}"))?;
    fell_with_hits(&mut state, ann, bob, 0)?;
    let hits = |state: &ShardState| state.world.vitals_of(ann).map(|v| v.hits);
    let mut down = 0;
    while state.world.downed(ann).is_some() {
        assert_eq!(hits(&state), Ok(0), "after {down} ticks on the ground");
        assert!(down <= uo_ecsr::DOWNED_TICKS, "she wakes on time");
        state.run_tick(0.05).await;
        down += 1;
    }
    assert_eq!(hits(&state), Ok(1), "up again");
    for _ in 0..=crate::regen::HITS_PERIOD {
        state.run_tick(0.05).await;
    }
    assert_eq!(hits(&state), Ok(2), "and mending");
    replays(&state)
}

/// A player who heals as a grandmaster, made by its client on `session`. Returns it and its
/// stack of bandages.
async fn healer(
    state: &mut ShardState,
    session: SessionId,
    name: &str,
) -> Result<(Serial, Serial), String> {
    state.sessions.entry(session).or_default().account = Some(session.0);
    let mut request = creation(name);
    request.skills = vec![(17, 50), (1, 50), (2, 0), (3, 0)];
    state.handle_create_character(session, request).await;
    let healer = *state.session_to_serial.get(&session).ok_or("a healer")?;
    let mut skills = state.world.skills_of(healer).map_err(|e| e.to_string())?;
    for skill in [crate::healing::HEALING, crate::healing::ANATOMY] {
        skills.0[usize::from(skill)].base = uo_types::SKILL_CAP;
    }
    state
        .world
        .set_skills(healer, skills)
        .map_err(|e| e.to_string())?;
    let pack = state
        .world
        .worn_items(healer)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|worn| worn.layer == Layer::Backpack)
        .ok_or("a backpack")?;
    let bandages = state
        .world
        .items_in_container(pack.serial)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x0E21))
        .ok_or("bandages")?;
    Ok((healer, bandages))
}

/// #300: no bandage is finished by or on someone knocked out, and none is wasted on one.
#[tokio::test]
async fn no_bandage_heals_by_or_on_the_fallen() -> Result<(), String> {
    let (mut state, mut rx) = heard_shard(true)?;
    let (of_ann, of_bob) = (SessionId(7), SessionId(8));
    let (ann, _) = healer(&mut state, of_ann, "Ann").await?;
    let (bob, bandages) = healer(&mut state, of_bob, "Bob").await?;
    state.enlist_explorer(ann);
    let hits = |state: &ShardState, mobile| state.world.vitals_of(mobile).map_or(0, |v| v.hits);
    fell_with_hits(&mut state, ann, bob, 5)?;
    state.world.set_hits(bob, 5).map_err(|e| e.to_string())?;

    let unfinished = "You were unable to finish your work before you were knocked out.";
    for (healer, patient, words) in [
        (ann, ann, unfinished),
        (ann, bob, unfinished),
        (bob, ann, crate::uses::NO_BANDAGE_FOR_THE_FALLEN),
    ] {
        sent(&mut rx);
        state.tick = state.bandaging.begin(healer, patient, 50, state.tick);
        state.run_bandages().await;
        assert!(state.bandaging.is_idle(), "the bandage is done with");
        assert_eq!((hits(&state, ann), hits(&state, bob)), (5, 5), "{words}");
        assert!(said(&sent(&mut rx), words), "{words}");
    }

    // Bob picks her with the cursor: told so, and the bandage stays in his pack.
    state.handle_double_click(of_bob, bandages, false).await;
    let cursor = sent(&mut rx)
        .iter()
        .find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        })
        .ok_or("a target cursor")?;
    let pick = ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor,
        flags: 2,
        serial: ann,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };
    state.handle_target_response(of_bob, pick).await;
    assert!(state.bandaging.is_idle(), "no work begins");
    assert_eq!(
        state.world.amount_of(bandages),
        Ok(crate::uses::STARTER_BANDAGES)
    );
    assert!(said(&sent(&mut rx), crate::uses::NO_BANDAGE_FOR_THE_FALLEN));

    // On her feet, the same bandage heals her.
    state
        .apply_command(GameCommand::ReviveDowned {
            mobile: ann,
            rescuer: bob,
        })
        .map_err(|e| format!("{e:?}"))?;
    state.tick = state.bandaging.begin(bob, ann, 50, state.tick);
    state.run_bandages().await;
    assert!(hits(&state, ann) > 5, "a grandmaster never fails");
    Ok(())
}

/// #300: someone knocked out uses nothing it carries: no potion, no food, no bandage.
#[tokio::test]
async fn the_fallen_use_nothing() -> Result<(), String> {
    let (mut state, mut rx) = heard_shard(true)?;
    let of_ann = SessionId(7);
    let (ann, bandages) = healer(&mut state, of_ann, "Ann").await?;
    state.enlist_explorer(ann);
    let (_, at) = state.config.spawn;
    let bob = spawn(&mut state, "Bob", Point3D::new(at.x + 1, at.y, at.z))?;
    fell_with_hits(&mut state, ann, bob, 5)?;
    sent(&mut rx);
    state.handle_double_click(of_ann, bandages, false).await;
    let packets = sent(&mut rx);
    assert!(said(
        &packets,
        "You cannot do that while you are knocked out."
    ));
    assert!(
        !packets
            .iter()
            .any(|packet| matches!(packet, ServerPacket::TargetCursor { .. })),
        "no cursor opens"
    );
    Ok(())
}

/// The sibling of #303: of two who strike the same explorer in one tick, the first knocks it
/// out and the other's swing, planned before, is dropped. The law weighs only the first.
#[tokio::test]
async fn a_swing_at_someone_who_just_fell_is_no_attack() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let mut players = Vec::new();
    for (account, name) in [(7u64, "Ann"), (8, "Bob"), (9, "Cy")] {
        let (serial, _) = healer(&mut state, SessionId(account), name).await?;
        let mut skills = state.world.skills_of(serial).map_err(|e| e.to_string())?;
        let base = if name == "Ann" {
            0
        } else {
            uo_types::SKILL_CAP
        };
        skills.0[usize::from(crate::weapons::skill::WRESTLING)].base = base;
        state
            .world
            .set_skills(serial, skills)
            .map_err(|e| e.to_string())?;
        players.push(serial);
    }
    let [ann, bob, cy] = players[..] else {
        return Err("three players".to_string());
    };
    state.enlist_explorer(ann);
    state.world.set_hits(ann, 1).map_err(|e| e.to_string())?;
    for mobile in [bob, cy] {
        for command in [
            GameCommand::SetWarMode {
                mobile,
                war_mode: true,
            },
            GameCommand::Attack {
                mobile,
                target: Some(ann),
            },
        ] {
            state.apply_command(command).map_err(|e| format!("{e:?}"))?;
        }
    }
    state.run_combat().await;
    assert!(state.world.downed(ann).is_some(), "Bob never misses her");
    assert_eq!(charges(&state, ann), Some(2), "she falls once");
    assert!(state.law.is_criminal(bob, state.tick));
    assert!(!state.law.is_criminal(cy, state.tick), "Cy struck nobody");
    state.run_tick(0.05).await;
    replays(&state)
}
