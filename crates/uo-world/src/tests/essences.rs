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
