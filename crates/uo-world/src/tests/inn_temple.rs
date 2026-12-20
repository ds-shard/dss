//! Getting knockout charges back (RFC-0033 §6.2): the priest takes the temple's fee in magic
//! stones, and the innkeeper gives one back for free after a day's rest by it.

use super::*;
use crate::inn_temple::INN_REST_TICKS;
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};

fn npc(name: &str, role: NpcRole, facet: Facet, home: Point3D) -> NpcSpawn {
    NpcSpawn {
        name: name.to_string(),
        role: Some(role),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home,
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }
}

#[tokio::test]
async fn the_priest_takes_the_fee_and_the_inn_rests_for_free() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(4_096);
    let mut config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    config.npcs = vec![
        npc(
            "Pia the priest",
            NpcRole::Priest,
            facet,
            Point3D::new(at.x, at.y + 2, at.z),
        ),
        npc(
            "Ike the innkeeper",
            NpcRole::Innkeeper,
            facet,
            Point3D::new(at.x, at.y + 3, at.z),
        ),
    ];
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
    for now in [10, 20] {
        state
            .world
            .knock_out(ann, None, now, now)
            .map_err(|e| e.to_string())?;
        state
            .world
            .revive_downed(ann, ann, now)
            .map_err(|e| e.to_string())?;
    }
    let charges = |state: &ShardState| {
        state
            .world
            .explorer_progress(ann)
            .map(|p| p.knockout_charges)
            .ok()
    };
    assert_eq!(charges(&state), Some(1));

    state
        .world
        .define_item_type(
            "MagicStone9",
            &[
                uo_ecsr::SnapshotComponent::Body(uo_ecsr::Body(0x1F19)),
                uo_ecsr::SnapshotComponent::MagicStone(uo_ecsr::MagicStone { grade: 9 }),
            ],
        )
        .map_err(|e| e.to_string())?;
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let spot = Point3D::new(60, 80, 0);
    let stones = state
        .world
        .gather(ann, "MagicStone9", 50, pack, None, spot)
        .map_err(|e| e.to_string())?;
    state.hear_priest(ann, "recover").await;
    assert_eq!(charges(&state), Some(1), "50 stones are short of 100");
    state
        .world
        .gather(ann, "MagicStone9", 250, pack, Some(stones), spot)
        .map_err(|e| e.to_string())?;
    state.hear_priest(ann, "please recover me").await;
    assert_eq!(charges(&state), Some(2));
    assert_eq!(
        state.world.item_stack(stones).map(|s| s.amount),
        Ok(200),
        "the fee was 100"
    );

    state.hear_innkeeper(ann, "rest").await;
    state.run_tick(0.05).await;
    assert_eq!(charges(&state), Some(2), "a day's rest first");
    state.tick += INN_REST_TICKS;
    state.run_tick(0.05).await;
    assert_eq!(charges(&state), Some(3), "rested");
    assert_eq!(
        state
            .world
            .explorer_progress(ann)
            .map(|p| p.temple_recoveries),
        Ok(1),
        "the inn leaves the temple's fee alone"
    );
    Ok(())
}
