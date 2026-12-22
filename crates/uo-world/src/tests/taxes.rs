//! The annual residence tax (RFC-0033 §9): a residence year of cycles entered brings the
//! Crown's assessment, and the collector takes it in magic stones.

use super::*;
use crate::taxes::{ANNUAL_TAX, YEAR_CYCLES};

#[tokio::test]
async fn a_residence_year_owes_the_crown_and_the_collector_takes_stones() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(4_096);
    let mut config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    config.npcs = vec![NpcSpawn {
        name: "Odo the Crown's collector".to_string(),
        role: Some(NpcRole::TaxCollector),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: Point3D::new(at.x, at.y + 2, at.z),
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }];
    let mut state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world,
            tick,
        },
    );
    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a character")?;
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    state.run_tick(0.05).await;
    let set_entered = |state: &mut ShardState, cycles: u32| -> Result<(), String> {
        let mut progress = state
            .world
            .explorer_progress(ann)
            .map_err(|e| e.to_string())?;
        progress.cycles_entered = cycles;
        state
            .world
            .apply_fact(&Fact::SetComponent {
                serial: ann,
                component: SnapshotComponent::ExplorerProgress(progress),
            })
            .map_err(|e| e.to_string())
    };
    let owed = |state: &mut ShardState| -> Result<Option<u32>, String> {
        let crown = state.crown().ok_or("the Crown")?;
        state.world.owes(ann, crown).map_err(|e| e.to_string())
    };

    set_entered(&mut state, YEAR_CYCLES - 1)?;
    state.count_residence(ann).await;
    assert_eq!(owed(&mut state)?, None, "not a year yet");
    set_entered(&mut state, YEAR_CYCLES)?;
    state.count_residence(ann).await;
    assert_eq!(owed(&mut state)?, Some(ANNUAL_TAX));
    set_entered(&mut state, 2 * YEAR_CYCLES)?;
    state.count_residence(ann).await;
    assert_eq!(owed(&mut state)?, Some(2 * ANNUAL_TAX), "two years unpaid");

    state.hear_collector(ann, "pay tax").await;
    assert_eq!(owed(&mut state)?, Some(2 * ANNUAL_TAX), "no stones carried");
    assert!(state.ensure_builtin_type(crate::floor1::MAGIC_STONE));
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let spot = Point3D::new(60, 80, 0);
    let stones = state
        .world
        .gather(ann, crate::floor1::MAGIC_STONE, 300, pack, None, spot)
        .map_err(|e| e.to_string())?;
    state.hear_collector(ann, "I'll pay my tax").await;
    assert_eq!(owed(&mut state)?, Some(200), "300 of 500 paid");
    assert!(state.world.item_stack(stones).is_err(), "the pile is gone");
    let stones = state
        .world
        .gather(ann, crate::floor1::MAGIC_STONE, 250, pack, None, spot)
        .map_err(|e| e.to_string())?;
    state.hear_collector(ann, "pay tax").await;
    assert_eq!(owed(&mut state)?, None, "paid off");
    assert_eq!(state.world.item_stack(stones).map(|s| s.amount), Ok(50));
    Ok(())
}
