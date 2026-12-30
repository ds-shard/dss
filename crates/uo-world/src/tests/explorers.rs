//! Explorers (RFC-0033 §3, §6): every knockout, execution and kill-record command goes through
//! `apply_command`, is logged, and replays with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;

#[tokio::test]
async fn knockouts_executions_and_first_kills_replay_without_divergence() -> Result<(), String> {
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
    let spawn = |name: &str, dx: u16| {
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: name.to_string(),
            key: Some(key_of(name)),
            body: 0x0190,
            hue: 0,
            facet: Facet::Felucca,
            at: Point3D::new(1495 + dx, 1629, 10),
            home: Point3D::new(1495 + dx, 1629, 10),
            range: 0,
            temper: Temper::Calm,
            stats: None,
        })
    };
    let apply = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let ann = apply(&mut state, spawn("Ann", 0))?.ok_or("ann")?;
    let rook = apply(&mut state, spawn("Rook", 1))?.ok_or("rook")?;
    apply(
        &mut state,
        GameCommand::DefineItemType {
            item_type: "Goblin".to_string(),
            name: "goblin".to_string(),
            graphic: 0x0011,
            hue: 0,
            weight: 0,
        },
    )?;
    state.run_tick(0.05).await;

    let now = state.tick;
    apply(
        &mut state,
        GameCommand::RecordFirstKill {
            explorer: ann,
            species_prefab: "Goblin".to_string(),
            xp_awarded: 50,
        },
    )?;
    let again = GameCommand::RecordFirstKill {
        explorer: ann,
        species_prefab: "Goblin".to_string(),
        xp_awarded: 50,
    };
    assert_eq!(state.apply_command(again), Err(CommandRejection::Failed));
    for _ in 0..2 {
        apply(
            &mut state,
            GameCommand::CountSpeciesKill {
                explorer: ann,
                species_prefab: "Goblin".to_string(),
            },
        )?;
    }
    apply(
        &mut state,
        GameCommand::AwardAchievement {
            explorer: ann,
            achievement_id: 3,
            xp_awarded: 100,
        },
    )?;
    apply(
        &mut state,
        GameCommand::Combat(CombatCmd::KnockoutMobile {
            mobile: ann,
            attacker: Some(rook),
            wake_tick: now + uo_ecsr::DOWNED_TICKS,
        }),
    )?;
    apply(
        &mut state,
        GameCommand::Combat(CombatCmd::ExecuteDowned {
            attacker: rook,
            victim: ann,
        }),
    )?;
    let twice = GameCommand::Combat(CombatCmd::ExecuteDowned {
        attacker: rook,
        victim: ann,
    });
    assert_eq!(
        state.apply_command(twice),
        Err(CommandRejection::Failed),
        "the cooldown guards the body"
    );
    let early = GameCommand::Combat(CombatCmd::ReviveDowned {
        mobile: ann,
        rescuer: ann,
    });
    assert_eq!(state.apply_command(early), Err(CommandRejection::Failed));
    apply(
        &mut state,
        GameCommand::Combat(CombatCmd::ReviveDowned {
            mobile: ann,
            rescuer: rook,
        }),
    )?;
    apply(
        &mut state,
        GameCommand::Combat(CombatCmd::RecoverKnockoutCharge {
            mobile: ann,
            cost_stones: 0,
            paid: Vec::new(),
        }),
    )?;
    state.run_tick(0.05).await;

    let progress = state
        .world
        .explorer_progress(ann)
        .map_err(|e| e.to_string())?;
    assert_eq!((progress.xp, progress.knockout_charges), (150, 2));
    assert_eq!(state.world.species_kills(ann, "Goblin"), Ok(2));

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
    assert_eq!(report.commands, 14, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}
