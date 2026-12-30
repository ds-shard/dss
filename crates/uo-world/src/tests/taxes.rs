//! The annual residence tax (RFC-0033 §9): a residence year of cycles entered brings the
//! Crown's assessment, and the collector takes it in magic stones.

use super::*;
use crate::command::CommandRules;
use crate::replay::replay;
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
        key: RuleKey::of("odo_the_crown_s_collector"),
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
    super::exchange::attach_session(&mut state, SessionId(7), ann);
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

    state.hear(ann, "pay tax").await;
    assert_eq!(owed(&mut state)?, Some(2 * ANNUAL_TAX), "no stones carried");
    assert!(state.ensure_builtin_type(crate::floor1::MAGIC_STONE));
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let spot = Point3D::new(60, 80, 0);
    let stones = state
        .world
        .gather(ann, crate::floor1::MAGIC_STONE, 300, pack, None, spot)
        .map_err(|e| e.to_string())?;
    for asked in [
        "Do I have to pay the tax",
        "pay tax?",
        "tax",
        "o imposto está pago",
        "vou pagar o imposto do Beto",
    ] {
        state.hear(ann, asked).await;
        assert_eq!(owed(&mut state)?, Some(2 * ANNUAL_TAX), "{asked}");
    }
    state.hear(ann, "Vou pagar meu imposto").await;
    assert_eq!(owed(&mut state)?, Some(200), "300 of 500 paid");
    assert!(state.world.item_stack(stones).is_err(), "the pile is gone");
    let stones = state
        .world
        .gather(ann, crate::floor1::MAGIC_STONE, 250, pack, None, spot)
        .map_err(|e| e.to_string())?;
    state.hear(ann, "pay tax").await;
    assert_eq!(owed(&mut state)?, None, "paid off");
    assert_eq!(state.world.item_stack(stones).map(|s| s.amount), Ok(50));
    Ok(())
}

/// A tax assessed and half paid replays as it was played and outlives a restart, after which the
/// Crown is the same one: a second would be owed nothing. The collector hears nobody from afar.
#[tokio::test]
async fn a_tax_half_paid_outlives_a_restart() -> Result<(), String> {
    let (mut state, _rx, ann, _) = super::portals::plaza().await?;
    let (facet, at) = state.config.spawn;
    let post = Point3D::new(at.x, at.y + 2, at.z);
    state.config.npcs = vec![NpcSpawn {
        name: "Odo the Crown's collector".to_string(),
        key: RuleKey::of("odo_the_crown_s_collector"),
        role: Some(NpcRole::TaxCollector),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: post,
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }];
    let run = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    state.ensure_backpack(ann);
    let posted = |state: &ShardState| {
        let collector = NpcRole::TaxCollector;
        crate::npcs::near(&state.world, &state.config.npcs, collector, facet, post, 0)
    };
    for _ in 0..400 {
        state.run_tick(0.05).await;
        if !posted(&state).is_empty() {
            break;
        }
    }
    assert_eq!(posted(&state).len(), 1, "the collector is at its post");
    let polity = state.crown().ok_or("the Crown")?;
    let assess = GameCommand::Economy(EconomyCmd::AssessAnnualTax {
        polity,
        resident: ann,
        amount: ANNUAL_TAX,
    });
    run(&mut state, assess)?;
    assert!(state.ensure_builtin_type(crate::floor1::MAGIC_STONE));
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let stones = GameCommand::SpawnItemIn {
        item_type: crate::floor1::MAGIC_STONE.to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 100,
        hue: None,
    };
    run(&mut state, stones)?;

    let stand = |mobile, dy| GameCommand::Teleport {
        mobile,
        facet,
        to: Point3D::new(post.x, post.y + dy, post.z),
    };
    run(&mut state, stand(ann, 5))?;
    state.hear(ann, "pay tax").await;
    assert_eq!(state.world.owes(ann, polity), Ok(Some(250)), "too far off");
    run(&mut state, stand(ann, 4))?;
    state.hear(ann, "pay tax").await;
    assert_eq!(state.world.owes(ann, polity), Ok(Some(150)));
    state.run_tick(0.05).await;

    let mut db = state.db.take().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, _) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    let config = state.config.clone();
    drop(state);

    let recovery = db.load_recovery().map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(Some(&mut db), recovery.as_ref(), None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(4_096);
    let mut state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    assert_eq!(state.crown(), Some(polity));
    assert_eq!(state.world.owes(ann, polity), Ok(Some(150)));
    Ok(())
}
