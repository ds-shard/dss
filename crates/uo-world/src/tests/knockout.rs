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
pub(super) fn replays(state: &ShardState) -> Result<(), String> {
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
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: name.to_string(),
            key: Some(key_of(name)),
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| format!("no {name}"))
}

#[tokio::test]
async fn an_explorer_falls_three_times_and_the_execution_is_for_good() -> Result<(), String> {
    let mut state = explorers_shard(true)?;
    let (ann, bob) = ann_and_bob(&mut state)?;
    state.enlist_explorer(ann);
    assert!(state.world.is_explorer(ann), "the shard enlists her");
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: bob,
        defender: ann,
        damage: 10_000,
    });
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
                .apply_command(GameCommand::Combat(CombatCmd::ReviveDowned {
                    mobile: ann,
                    rescuer: bob,
                }))
                .map_err(|e| format!("{e:?}"))?;
            state.run_tick(0.05).await;
        }
    }
    let corpse = state
        .apply_command(GameCommand::Combat(CombatCmd::ExecuteDowned {
            attacker: bob,
            victim: ann,
        }))
        .map_err(|e| format!("{e:?}"))?;
    assert!(corpse.is_some(), "her corpse and gear stay where she fell");
    assert!(state.world.permadead(ann).is_some());
    assert!(state.world.dead(ann).is_some(), "her ghost");
    assert_eq!(
        state.apply_command(GameCommand::Combat(CombatCmd::Resurrect { mobile: ann })),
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
        content: crate::Content::test_embedded(),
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
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: bob,
            defender: ann,
            damage: 10_000,
        }))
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
        GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: bob,
            war_mode: true,
        }),
        GameCommand::Combat(CombatCmd::Strike {
            attacker: bob,
            defender: ann,
            damage: 10_000,
        }),
        GameCommand::Combat(CombatCmd::Attack {
            mobile: bob,
            target: Some(ann),
        }),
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

/// An execution reaches as far as a blow of the caster's would: two tiles for a giant, three for a
/// colossal body, and past the next tile not through what bars the way.
#[tokio::test]
async fn an_execution_reaches_as_far_as_the_body_that_casts_it() -> Result<(), String> {
    for (scale_pct, away, barred, lands) in [
        (100, 1, false, true),
        (100, 2, false, false),
        (160, 2, false, true),
        (160, 2, true, false),
        (160, 3, false, false),
        (200, 3, false, true),
        (200, 3, true, false),
        (200, 4, false, false),
    ] {
        let mut state = explorers_shard(true)?;
        let (ann, bob) = bob_over_downed_ann(&mut state).await?;
        let (facet, at) = state.config.spawn;
        let run = |state: &mut ShardState, command: GameCommand| {
            let ran = state.apply_command(command.clone());
            ran.map_err(|e| format!("{command:?}: {e:?}"))
        };
        let mobile = bob;
        run(&mut state, GameCommand::SetBodyScale { mobile, scale_pct })?;
        let to = Point3D::new(at.x + away, at.y, at.z);
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
        if barred {
            assert!(state.ensure_builtin_type("FallenRock"));
            let heap = GameCommand::RaiseBarrier {
                item_type: "FallenRock".to_string(),
                facet,
                tiles: vec![(Point3D::new(at.x + 1, at.y, at.z), 0x134F)],
            };
            run(&mut state, heap)?;
        }
        for _ in 0..=crate::knockout::EXECUTE_CAST_TICKS {
            state.run_tick(0.05).await;
        }
        let left = if lands { 1 } else { 2 };
        let what = format!("size {scale_pct}, {away} tiles off, barred: {barred}");
        assert_eq!(charges(&state, ann), Some(left), "{what}");
    }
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
        .apply_command(GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: bob,
            war_mode: false,
        }))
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
            .apply_command(GameCommand::Combat(CombatCmd::Strike {
                attacker: ann,
                defender: goblin,
                damage: 10_000,
            }))
            .map_err(|e| format!("{e:?}"))?
            .ok_or("a corpse")?;
        state.floor_kill(&[ann], &fallen, corpse).await;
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
        content: crate::Content::test_embedded(),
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
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: rule.name.clone(),
            key: Some(rule.key.clone()),
            body: rule.body,
            hue: rule.hue,
            facet: rule.facet,
            at: rule.home,
            home: rule.home,
            range: rule.range,
            temper: rule.temper,
            stats: rule.stats,
        }))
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
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: goblin,
            damage: 10_000,
        }))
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
                .apply_command(GameCommand::Combat(CombatCmd::Strike {
                    attacker: bob,
                    defender: ann,
                    damage: hits - 1,
                }))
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
                "Esta foi a sua última queda, e dela não há volta."
            ));
            break;
        };
        assert!(state.world.downed(ann).is_some(), "out, not dead");
        assert!(state.world.dead(ann).is_none());
        assert_eq!(charges(&state, ann), Some(left));
        let told_of_fall = packets.iter().any(|packet| {
            matches!(packet, ServerPacket::UnicodeMessage { text, .. }
                if text.starts_with("Você desmaiou."))
        });
        assert!(told_of_fall, "she is told");
        assert!(
            !state.poison_mobile(bob, ann, 0).await,
            "no poison takes in the fallen"
        );
        state
            .apply_command(GameCommand::Combat(CombatCmd::ReviveDowned {
                mobile: ann,
                rescuer: bob,
            }))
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
        content: crate::Content::test_embedded(),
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
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: by,
            defender: explorer,
            damage: 10_000,
        }))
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

    let blow = |attacker, defender, damage| {
        GameCommand::Combat(CombatCmd::Strike {
            attacker,
            defender,
            damage,
        })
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
        GameCommand::Combat(CombatCmd::CurePoison {
            actor: ann,
            mobile: bob,
        }),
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
        .apply_command(GameCommand::Combat(CombatCmd::ReviveDowned {
            mobile: ann,
            rescuer: bob,
        }))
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
        skills.set_base(skill, uo_types::SKILL_CAP);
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

/// #300: whoever falls drops the bandage it was applying, on itself or on another, and hears so
/// at once.
#[tokio::test]
async fn whoever_falls_finishes_no_bandage() -> Result<(), String> {
    for on_itself in [true, false] {
        let (mut state, mut rx) = heard_shard(true)?;
        let (ann, _) = healer(&mut state, SessionId(7), "Ann").await?;
        let (bob, _) = healer(&mut state, SessionId(8), "Bob").await?;
        state.enlist_explorer(ann);
        let hits = |state: &ShardState, mobile| state.world.vitals_of(mobile).map_or(0, |v| v.hits);
        state.world.set_hits(bob, 5).map_err(|e| e.to_string())?;
        let patient = if on_itself { ann } else { bob };
        let done = state.bandaging.begin(ann, patient, None, 50, state.tick);
        state.world.poison(ann, 0).map_err(|e| e.to_string())?;
        let left = hits(&state, ann);
        sent(&mut rx);
        state.poison_pulse(ann, left, None, false).await;
        assert!(state.world.downed(ann).is_some());
        assert!(state.bandaging.is_idle(), "the bandage is dropped");
        assert!(said(
            &sent(&mut rx),
            "Você desmaiou antes de terminar o que fazia."
        ));
        state.tick = done;
        state.run_bandages().await;
        assert_eq!((hits(&state, ann), hits(&state, bob)), (0, 5));
    }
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
        "Você não pode fazer isso enquanto não acordar."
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
        skills.set_base(crate::weapons::skill::WRESTLING, base);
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
            GameCommand::Combat(CombatCmd::SetWarMode {
                mobile,
                war_mode: true,
            }),
            GameCommand::Combat(CombatCmd::Attack {
                mobile,
                target: Some(ann),
            }),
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

/// Knocks `mobile` out with no blow, until long after the test and the cycle it plays in.
fn floor(state: &mut ShardState, mobile: Serial) -> Result<(), String> {
    portals::run(
        state,
        GameCommand::Combat(CombatCmd::KnockoutMobile {
            mobile,
            attacker: None,
            wake_tick: state.tick + 10 * uo_ecsr::FLOOR1_EXPULSION_TICKS,
        }),
    )?;
    Ok(())
}

/// Gets `mobile` up again with every charge it had, so a test can knock it out many times.
fn raise(state: &mut ShardState, mobile: Serial, rescuer: Serial) -> Result<(), String> {
    portals::run(
        state,
        GameCommand::Combat(CombatCmd::ReviveDowned { mobile, rescuer }),
    )?;
    portals::run(
        state,
        GameCommand::Combat(CombatCmd::RecoverKnockoutCharge {
            mobile,
            cost_stones: 0,
            paid: Vec::new(),
        }),
    )?;
    Ok(())
}

/// #313: whatever a player does of its own will is refused while it lies knocked out, leaves the
/// world as it was, and is done once it is up. The whole run replays.
#[tokio::test]
async fn the_fallen_do_nothing_of_their_own_will() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = portals::plaza().await?;
    for player in [ann, bob] {
        state.ensure_backpack(player);
    }
    let (pack, _) = state.backpack_of(ann).ok_or("Ann's pack")?;
    let (bobs_pack, _) = state.backpack_of(bob).ok_or("Bob's pack")?;
    let bread = trade::put_in(&mut state, pack, "Bread", 0x103B, 9)?;
    let hat = trade::put_in(&mut state, pack, "Hat", 0x1718, 1)?;
    let (facet, at) = state.config.spawn;
    let horse = portals::run(
        &mut state,
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a horse".to_string(),
            key: Some(RuleKey::of("horse")),
            body: 0x00C8,
            hue: 0,
            facet,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }),
    )?
    .ok_or("a horse")?;
    let spot = Point3D::new(60, 60, 0);
    let one = |pile| uo_ecsr::UnitsTaken { pile, amount: 1 };
    let new_bread = || uo_ecsr::NewStack {
        item_type: "Bread".to_string(),
        amount: 1,
        at: spot,
    };
    let into_pack = uo_ecsr::DropTarget::Container {
        container: pack,
        pos: None,
    };
    let lift = |item, amount| GameCommand::LiftItem {
        mobile: ann,
        item,
        amount,
    };
    // Each is something Ann may do on her feet, one after the other.
    let deeds = [
        lift(bread, None),
        GameCommand::DropItem {
            mobile: ann,
            item: bread,
            target: into_pack,
        },
        lift(hat, None),
        GameCommand::EquipItem {
            mobile: ann,
            item: hat,
            wearer: ann,
            layer: Layer::Helm,
        },
        GameCommand::Economy(EconomyCmd::Craft {
            mobile: ann,
            used: vec![one(bread)],
            made: None,
        }),
        GameCommand::Economy(EconomyCmd::Gather {
            mobile: ann,
            item_type: "Bread".to_string(),
            amount: 1,
            into: pack,
            joins: None,
            at: spot,
        }),
        GameCommand::Economy(EconomyCmd::Buy {
            buyer: ann,
            vendor: bob,
            paid: vec![one(bread)],
            into: pack,
            wares: vec![new_bread()],
        }),
        GameCommand::Economy(EconomyCmd::Sell {
            seller: ann,
            vendor: bob,
            sold: vec![one(bread)],
            into: pack,
            paid: vec![new_bread()],
        }),
        GameCommand::Economy(EconomyCmd::Trade {
            first: uo_ecsr::TradeSide {
                mobile: bob,
                pack: bobs_pack,
                gives: Vec::new(),
            },
            second: uo_ecsr::TradeSide {
                mobile: ann,
                pack,
                gives: vec![bread],
            },
        }),
        GameCommand::Creature(CreatureCmd::Tame {
            tamer: ann,
            creature: horse,
        }),
        GameCommand::Creature(CreatureCmd::OrderPet {
            master: ann,
            pet: horse,
            order: uo_ecsr::PetOrder::Stay,
        }),
        GameCommand::Creature(CreatureCmd::Mount {
            rider: ann,
            mount: horse,
        }),
        GameCommand::Creature(CreatureCmd::ReleasePet {
            master: ann,
            pet: horse,
        }),
        GameCommand::Hide {
            mobile: ann,
            stealth_steps: 0,
        },
    ];
    for deed in deeds {
        floor(&mut state, ann)?;
        let before = state.world.snapshot();
        assert_eq!(
            state.apply_command(deed.clone()),
            Err(CommandRejection::Failed),
            "{deed:?}"
        );
        assert_eq!(state.world.snapshot(), before, "{deed:?}");
        raise(&mut state, ann, bob)?;
        state
            .apply_command(deed.clone())
            .map_err(|e| format!("{deed:?} on her feet: {e:?}"))?;
        if matches!(deed, GameCommand::Creature(CreatureCmd::Mount { .. })) {
            // The shard takes a rider off too, so this one is refused where the player asks.
            portals::run(
                &mut state,
                GameCommand::Creature(CreatureCmd::Dismount { rider: ann }),
            )?;
        }
    }
    state.run_tick(0.05).await;
    replays(&state)
}

/// #313: whatever a player asks for with its client while knocked out, it hears why not, and
/// nothing is left on its cursor. It still talks, looks into its pack and invites to a party.
#[tokio::test]
async fn the_fallen_hear_why_they_do_nothing() -> Result<(), String> {
    use crate::knockout::KNOCKED_OUT;
    use crate::targeting::Purpose;

    let (mut state, mut rx, ann, bob) = portals::plaza().await?;
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("Ann's pack")?;
    let bread = trade::put_in(&mut state, pack, "Bread", 0x103B, 9)?;
    let hat = trade::put_in(&mut state, pack, "Hat", 0x1718, 1)?;
    let (_, at) = state.config.spawn;
    let horse = spawn(&mut state, "a horse", at)?;
    state
        .world
        .set_body(horse, 0x00C8, 0)
        .map_err(|e| e.to_string())?;
    portals::run(
        &mut state,
        GameCommand::Creature(CreatureCmd::Tame {
            tamer: ann,
            creature: horse,
        }),
    )?;
    portals::run(
        &mut state,
        GameCommand::LiftItem {
            mobile: ann,
            item: hat,
            amount: None,
        },
    )?;
    floor(&mut state, ann)?;
    let version = ClientVersion::default();
    let raw = |packet_id: u8, rest: &[&[u8]]| {
        let mut raw = vec![packet_id];
        raw.extend(rest.concat());
        ClientPacket::Unknown { packet_id, raw }
    };
    let (bread_id, hat_id) = (bread.raw().to_be_bytes(), hat.raw().to_be_bytes());
    let bob_id = bob.raw().to_be_bytes();
    let click = |serial| ClientPacket::DoubleClick {
        serial,
        paperdoll: false,
    };
    let say = |text: &str| ClientPacket::UnicodeSpeechRequest {
        speech_type: 0,
        hue: 0x34,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: text.to_string(),
    };
    let skill = |skill: u8| ClientPacket::TextCommand {
        kind: uo_protocol::TEXT_COMMAND_USE_SKILL,
        text: format!("{skill} 0"),
    };
    let by_catalog =
        |skill| ClientPacket::SkillsExt(uo_protocol::SkillsExtClient::UseSkill { skill });
    let pick = |state: &ShardState| ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor: state.next_cursor,
        flags: 0,
        serial: bob,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };

    // The hat she held goes back into the pack at her first try to put it down.
    let drop = raw(
        0x08,
        &[
            &hat_id,
            &[0, 40, 0, 40, 0, 0],
            &Serial::MINUS_ONE.raw().to_be_bytes(),
        ],
    );
    sent(&mut rx);
    state.handle_packet(portals::ANN, version, drop).await;
    let packets = sent(&mut rx);
    assert!(said(&packets, KNOCKED_OUT));
    assert_eq!(lift_rejects(&packets), [LiftRejectReason::CannotLift]);
    assert_eq!(state.world.held_item(ann), None);
    assert_eq!(
        state.world.contained_item(hat).map(|held| held.container),
        Ok(pack)
    );

    let before = state.world.snapshot();
    let lift = raw(0x07, &[&bread_id, &[0, 1]]);
    for packet in [
        lift.clone(),
        raw(0x9F, &[&[0, 15], &bob_id, &[0, 1], &bread_id, &[0, 1]]),
        skill(classic(crate::hiding::HIDING)),
        skill(classic(crate::taming::ANIMAL_TAMING)),
        by_catalog(crate::hiding::HIDING),
        by_catalog(crate::taming::ANIMAL_TAMING),
        click(bread),
        click(horse),
        ClientPacket::AttackRequest { serial: bob },
        ClientPacket::GumpResponse {
            serial: ann,
            gump_id: crate::crafting::CRAFT_GUMP,
            button: 1,
            switches: Vec::new(),
            texts: Vec::new(),
        },
        say("all stay"),
        say("throw"),
        say("essence 0"),
    ] {
        state
            .handle_packet(portals::ANN, version, packet.clone())
            .await;
        assert!(said(&sent(&mut rx), KNOCKED_OUT), "{packet:?}");
        assert!(state.targets.is_empty(), "no cursor opens: {packet:?}");
        assert_eq!(state.world.snapshot(), before, "{packet:?}");
    }
    for (purpose, refused) in [(Purpose::Tame, true), (Purpose::PartyInvite, false)] {
        let flags = uo_protocol::TargetFlags::Neutral;
        state.ask_target(portals::ANN, purpose, flags, false).await;
        let answer = pick(&state);
        state.handle_packet(portals::ANN, version, answer).await;
        assert_eq!(said(&sent(&mut rx), KNOCKED_OUT), refused, "{purpose:?}");
    }
    for packet in [click(pack), click(bob), say("Help! Come here, Bob.")] {
        state
            .handle_packet(portals::ANN, version, packet.clone())
            .await;
        assert!(!said(&sent(&mut rx), KNOCKED_OUT), "{packet:?}");
    }

    // Up again, she lifts.
    raise(&mut state, ann, bob)?;
    state.handle_packet(portals::ANN, version, lift).await;
    assert_eq!(state.world.held_item(ann), Some(bread));
    Ok(())
}

/// #313: whoever falls loses the work it had under way, and shows itself if it hid. A trade it
/// was in closes, and nobody opens one with it.
#[tokio::test]
async fn a_fall_ends_what_the_fallen_was_doing() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = portals::plaza().await?;
    for player in [ann, bob] {
        state.ensure_backpack(player);
    }
    let (bobs_pack, _) = state.backpack_of(bob).ok_or("Bob's pack")?;
    let bread = trade::put_in(&mut state, bobs_pack, "Bread", 0x103B, 9)?;
    let version = ClientVersion::default();
    let offer = |serial: Serial| {
        let mut raw = vec![0x08u8];
        raw.extend(bread.raw().to_be_bytes());
        raw.extend([0, 40, 0, 40, 0, 0]);
        raw.extend(serial.raw().to_be_bytes());
        ClientPacket::Unknown {
            packet_id: 0x08,
            raw,
        }
    };
    let lift = GameCommand::LiftItem {
        mobile: bob,
        item: bread,
        amount: None,
    };
    portals::run(&mut state, lift.clone())?;
    sent(&mut rx);
    state.handle_packet(portals::BOB, version, offer(ann)).await;
    assert!(trade_boxes(&sent(&mut rx)).is_some(), "a trade opens");

    let (_, at) = state.config.spawn;
    let horse = spawn(&mut state, "a horse", at)?;
    state.taming.begin(ann, horse, state.tick);
    let (facet, pos) = state.config.spawn;
    let digging = crate::harvest::Work {
        tool: horse,
        resource: crate::harvest::Resource::Ore,
        facet,
        pos,
        struck: None,
        done_at: state.tick + 50,
    };
    state.harvesting.begin(ann, digging);
    let hide = GameCommand::Hide {
        mobile: ann,
        stealth_steps: 0,
    };
    portals::run(&mut state, hide)?;
    let hits = state.world.vitals_of(ann).map_err(|e| e.to_string())?.hits;
    state.world.poison(ann, 0).map_err(|e| e.to_string())?;
    state.poison_pulse(ann, hits, None, false).await;
    assert!(state.world.downed(ann).is_some());
    assert_eq!(state.world.hidden(ann), None, "whoever is near finds her");
    assert_eq!(state.taming.tamer_of(horse), None, "no more taming");
    assert!(!state.harvesting.busy(ann), "nor digging");

    state.run_trades().await;
    let packets = sent(&mut rx);
    let closed = |packet: &&ServerPacket| matches!(packet, ServerPacket::TradeClose { .. });
    assert_eq!(packets.iter().filter(closed).count(), 2, "both windows");
    portals::run(&mut state, lift)?;
    state.handle_packet(portals::BOB, version, offer(ann)).await;
    let packets = sent(&mut rx);
    assert!(trade_boxes(&packets).is_none());
    assert!(said(&packets, "Essa pessoa está desmaiada."));
    Ok(())
}

/// #313: a pet leaves the fallen alone, so its master is weighed for no attack.
#[tokio::test]
async fn a_pet_sent_after_the_fallen_is_no_attack() -> Result<(), String> {
    use crate::targeting::Picked;

    let (mut state, mut rx, ann, bob) = portals::plaza().await?;
    let (_, at) = state.config.spawn;
    let wolf = spawn(&mut state, "a wolf", at)?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: bob,
        creature: wolf,
    });
    portals::run(&mut state, tame)?;
    floor(&mut state, ann)?;
    sent(&mut rx);
    state
        .pet_order_target(portals::BOB, true, None, Picked::Object(ann))
        .await;
    assert!(said(
        &sent(&mut rx),
        "Your pets leave alone whoever is knocked out."
    ));
    assert!(!state.law.is_criminal(bob, state.tick), "no attack");
    assert_eq!(state.world.combatant(wolf), None);
    let order = |order| {
        GameCommand::Creature(CreatureCmd::OrderPet {
            master: bob,
            pet: wolf,
            order,
        })
    };
    assert_eq!(
        state.apply_command(order(uo_ecsr::PetOrder::Attack(ann))),
        Err(CommandRejection::Failed),
        "nor by the world's own rule"
    );

    // Up again, she can be attacked, and that is weighed.
    raise(&mut state, ann, bob)?;
    state
        .pet_order_target(portals::BOB, true, None, Picked::Object(ann))
        .await;
    assert_eq!(state.world.combatant(wolf), Some(ann));
    assert!(state.law.is_criminal(bob, state.tick));
    state.run_tick(0.05).await;
    replays(&state)
}

/// Someone knocked out neither loads, unloads nor opens its pack animal (RFC-0033 §1). Thrown
/// out with the floor, it is still down, and the animal that follows it comes along.
#[tokio::test]
async fn the_fallen_do_not_load_their_pack_animal() -> Result<(), String> {
    use crate::knockout::KNOCKED_OUT;

    let (mut state, mut rx, ann, bob) = portals::plaza().await?;
    portals::both_below(&mut state, ann, bob)?;
    state.run_tick(0.05).await;
    state.ensure_backpack(ann);
    let (own_pack, _) = state.backpack_of(ann).ok_or("Ann's pack")?;
    let hat = trade::put_in(&mut state, own_pack, "Hat", 0x1718, 1)?;
    let here = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let horse = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a pack horse".to_string(),
        key: Some(RuleKey::of("pack_horse")),
        body: 0x0123,
        hue: 0,
        facet: here.facet,
        at: here.pos,
        home: here.pos,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    });
    let mut tamed = Vec::new();
    for _ in 0..2 {
        let horse = portals::run(&mut state, horse.clone())?.ok_or("a pack horse")?;
        let tame = GameCommand::Creature(CreatureCmd::Tame {
            tamer: ann,
            creature: horse,
        });
        portals::run(&mut state, tame)?;
        tamed.push(horse);
    }
    let (horse, without_pack) = (tamed[0], tamed[1]);
    let pack = state.pack_of(horse).ok_or("its pack")?;
    let bread = trade::put_in(&mut state, pack, "Bread", 0x103B, 9)?;
    let raw = |packet_id: u8, item: Serial, rest: &[u8]| {
        let mut raw = vec![packet_id];
        raw.extend(item.raw().to_be_bytes());
        raw.extend(rest);
        ClientPacket::Unknown { packet_id, raw }
    };
    let mut onto_horse = vec![0xFF, 0xFF, 0xFF, 0xFF, 0, 0];
    onto_horse.extend(horse.raw().to_be_bytes());
    let load = raw(0x08, hat, &onto_horse);
    let version = ClientVersion::default();

    // She falls with the hat in her hand.
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: hat,
        amount: None,
    };
    portals::run(&mut state, lift)?;
    floor(&mut state, ann)?;
    for (packet, what) in [(load, "load"), (raw(0x07, bread, &[0, 1]), "unload")] {
        sent(&mut rx);
        state.handle_packet(portals::ANN, version, packet).await;
        assert!(said(&sent(&mut rx), KNOCKED_OUT), "{what}");
        assert_eq!(state.world.held_item(ann), None, "{what}");
        assert_eq!(state.world.items_in_container(pack), Ok(vec![bread]));
    }
    // Opening the pack of the other would also make it one. The pack itself is on her screen
    // when she opened it before she fell.
    for clicked in [horse, without_pack, pack] {
        let look = ClientPacket::DoubleClick {
            serial: clicked,
            paperdoll: false,
        };
        let before = state.world.snapshot();
        state.handle_packet(portals::ANN, version, look).await;
        let packets = sent(&mut rx);
        assert!(clicked == pack || said(&packets, KNOCKED_OUT));
        let opened = |packet: &ServerPacket| matches!(packet, ServerPacket::OpenContainer { .. });
        assert!(!packets.iter().any(opened));
        assert_eq!(state.world.snapshot(), before);
    }

    state.run_tick(0.05).await;
    portals::expel(&mut state).await?;
    let (above, _) = state.config.spawn;
    for mobile in [ann, horse] {
        let seen = state.world.mobile_snapshot(mobile);
        assert_eq!(seen.map(|seen| seen.facet), Ok(above));
    }
    assert!(
        state.world.downed(ann).is_some(),
        "the way out heals nobody"
    );
    replays(&state)
}

/// A guest who leaves while knocked out on its mount is taken off it as any other: whoever is
/// near sees the horse at once (RFC-0032 §4). It could not get off by itself.
#[tokio::test]
async fn a_fallen_guest_leaves_its_mount_in_view() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = portals::plaza().await?;
    state.sessions.entry(portals::ANN).or_default().account = None;
    let (_, at) = state.config.spawn;
    let horse = spawn(&mut state, "a horse", at)?;
    state
        .world
        .set_body(horse, 0x00C8, 0)
        .map_err(|e| e.to_string())?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: horse,
    });
    portals::run(&mut state, tame)?;
    let mount = GameCommand::Creature(CreatureCmd::Mount {
        rider: ann,
        mount: horse,
    });
    portals::run(&mut state, mount)?;
    floor(&mut state, ann)?;
    let off = ClientPacket::DoubleClick {
        serial: ann,
        paperdoll: false,
    };
    let version = ClientVersion::default();
    state.handle_packet(portals::ANN, version, off).await;
    assert!(said(&sent(&mut rx), crate::knockout::KNOCKED_OUT));
    assert_eq!(state.world.mount_of(ann), Some(horse), "not by herself");

    state.handle_disconnect(portals::ANN).await;
    assert!(!state.world.contains(ann), "a guest goes with its session");
    let shown = portals::sent(&mut rx).into_iter().any(|(to, packet)| {
        to == portals::BOB
            && matches!(packet, ServerPacket::MobileIncoming { serial, .. } if serial == horse)
    });
    assert!(shown, "Bob sees the horse");
    Ok(())
}

/// What someone holds on its cursor as it falls is never lost nor doubled, however the fall
/// ends: a rescue and an execution that takes a charge leave it in hand, logging out puts it
/// back where it was, and an execution for good leaves it in the corpse with the rest.
#[tokio::test]
async fn what_the_fallen_holds_is_neither_lost_nor_doubled() -> Result<(), String> {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum End {
        Rescued,
        LosesACharge,
        LogsOut,
        ForGood,
    }
    for end in [End::Rescued, End::LosesACharge, End::LogsOut, End::ForGood] {
        let (mut state, _rx, ann, bob) = portals::plaza().await?;
        state.ensure_backpack(ann);
        let (pack, _) = state.backpack_of(ann).ok_or("Ann's pack")?;
        let bread = trade::put_in(&mut state, pack, "Bread", 0x103B, 9)?;
        let lift = GameCommand::LiftItem {
            mobile: ann,
            item: bread,
            amount: Some(4),
        };
        portals::run(&mut state, lift)?;
        if end == End::ForGood {
            let charges = state.world.explorer_progress(ann);
            for _ in 1..charges.map_err(|e| e.to_string())?.knockout_charges {
                floor(&mut state, ann)?;
                let revive = GameCommand::Combat(CombatCmd::ReviveDowned {
                    mobile: ann,
                    rescuer: bob,
                });
                portals::run(&mut state, revive)?;
            }
        }
        floor(&mut state, ann)?;
        assert_eq!(state.world.held_item(ann), Some(bread), "{end:?}: in hand");
        let execute = GameCommand::Combat(CombatCmd::ExecuteDowned {
            attacker: bob,
            victim: ann,
        });
        let holder = match end {
            End::Rescued => {
                raise(&mut state, ann, bob)?;
                None
            }
            End::LosesACharge => portals::run(&mut state, execute)?,
            End::LogsOut => {
                state.handle_disconnect(portals::ANN).await;
                Some(pack)
            }
            End::ForGood => {
                let corpse = portals::run(&mut state, execute)?;
                assert!(state.world.permadead(ann).is_some());
                corpse
            }
        };
        match holder {
            None => assert_eq!(state.world.held_item(ann), Some(bread), "{end:?}"),
            Some(holder) => {
                assert_eq!(state.world.held_item(ann), None, "{end:?}");
                let lies = state.world.contained_item(bread).map(|item| item.container);
                assert_eq!(lies, Ok(holder), "{end:?}");
            }
        }
        // Four in hand and five left behind, before and after.
        let piles = state.world.snapshot().entities.into_iter();
        let units: u32 = piles
            .filter(|entity| state.world.item_graphic(entity.serial) == Ok(0x103B))
            .map(|entity| u32::from(state.world.amount_of(entity.serial).unwrap_or(0)))
            .sum();
        assert_eq!(units, 9, "{end:?}");
        state.run_tick(0.05).await;
        replays(&state).map_err(|e| format!("{end:?}: {e}"))?;
    }
    Ok(())
}
