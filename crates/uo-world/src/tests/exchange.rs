//! Exchange House NPC, metal-tier crafting data table, and miasma alchemy tests
//! (RFC-0033 §3.1, §3.3, §7).

use uo_data::{BlockPos, RafdoniaTerrain};
use uo_ecsr::{ExplorerProgress, MagicStone, SnapshotComponent};

use super::*;
use crate::alchemy::{
    self, ALCHEMY_RECIPES, AlchemyKind, MAGIC_WATER_GRAPHIC, MIASMA_ANTIDOTE_DURATION_TICKS,
    MIASMA_ANTIDOTE_GRAPHIC,
};
use crate::exchange::{self, EXCHANGE_RANGE};
use crate::metal_tiers::{self, ALL_METAL_TIERS, MetalTier};
use crate::miasma::{MIASMA_GREY_THRESHOLD, MIASMA_LIGHT};
use crate::replay::replay_op_log_from;
use crate::state::SessionState;
use crate::{smelting, weight};

fn broker_npc(facet: Facet, home: Point3D) -> NpcSpawn {
    NpcSpawn {
        name: "Bram the exchange broker".to_string(),
        role: Some(NpcRole::ExchangeBroker),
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

fn define_stone(world: &mut EcsrWorld, item_type: &str, grade: u8) -> Result<(), String> {
    world
        .define_item_type(
            item_type,
            &[
                SnapshotComponent::Body(uo_ecsr::Body(0x1F19)),
                SnapshotComponent::MagicStone(MagicStone { grade }),
            ],
        )
        .map_err(|e| e.to_string())
}

fn grey_tile(island: &RafdoniaTerrain) -> Result<Point3D, String> {
    let (ox, oy) = island.origin();
    let side = uo_data::rafdonia::ISLAND_SIDE / 2;
    let row = (oy + side) / 8;
    let first = (ox + side) / 8;
    (first..(ox + 2 * side) / 8)
        .find(|&bx| island.cell_miasma(BlockPos::new(bx, row)) >= MIASMA_GREY_THRESHOLD)
        .map(|bx| Point3D::new(bx * 8, row * 8 + 4, 0))
        .ok_or_else(|| "no grey cell east of island centre".to_string())
}

async fn test_shard(
    config: ShardConfig,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(4_096);
    let state = ShardState::new(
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
    Ok((state, rx))
}

fn attach_session(state: &mut ShardState, session: SessionId, serial: Serial) {
    state.sessions.insert(session, SessionState::default());
    state.session_to_serial.insert(session, serial);
    state.serial_to_session.insert(serial, session);
}

fn drain_texts(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<String> {
    let mut texts = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let NetCommand::Send {
            packet: ServerPacket::UnicodeMessage { text, .. },
            ..
        } = cmd
        {
            texts.push(text);
        }
    }
    texts
}

#[tokio::test]
async fn exchange_broker_converts_grades_9_8_7_and_rejects_empty_or_far() -> Result<(), String> {
    assert_eq!(NpcRole::parse("exchange"), Some(NpcRole::ExchangeBroker));
    assert_eq!(NpcRole::ExchangeBroker.as_str(), "exchange");
    assert_eq!(NpcRole::ExchangeBroker.title(), "the exchange broker");
    assert_eq!(exchange::gold_for_grade(9), Some(20));
    assert_eq!(exchange::gold_for_grade(8), Some(100));
    assert_eq!(exchange::gold_for_grade(7), Some(500));
    assert_eq!(exchange::gold_for_grade(6), None);

    let mut config = ShardConfig::default();
    let (facet, spawn) = config.spawn;
    let broker_pos = Point3D::new(spawn.x, spawn.y + 2, spawn.z);
    config.npcs = vec![broker_npc(facet, broker_pos)];
    let (mut state, mut rx) = test_shard(config).await?;

    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 1,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ann character")?;
    state
        .apply_command(GameCommand::LogIn { mobile: ann })
        .map_err(|e| format!("{e:?}"))?;
    state.ensure_backpack(ann);
    let session = SessionId(1);
    attach_session(&mut state, session, ann);
    state.run_tick(0.05).await;
    let _ = drain_texts(&mut rx);

    // Empty backpack -> polite 0xAE refusal.
    state.hear_exchange(ann, "exchange").await;
    let replies = drain_texts(&mut rx);
    assert!(
        replies
            .iter()
            .any(|t| t.contains("no magic stones to exchange")),
        "expected empty reply, got {replies:?}"
    );

    // Give grade 9 (3), grade 8 (2), grade 7 (1), and unsupported grade 6 (4).
    define_stone(&mut state.world, "MagicStone9", 9)?;
    define_stone(&mut state.world, "MagicStone8", 8)?;
    define_stone(&mut state.world, "MagicStone7", 7)?;
    define_stone(&mut state.world, "MagicStone6", 6)?;
    let (pack, _) = state.backpack_of(ann).ok_or("pack")?;
    let spot = Point3D::new(60, 80, 0);
    let s9 = state
        .world
        .gather(ann, "MagicStone9", 3, pack, None, spot)
        .map_err(|e| e.to_string())?;
    let s8 = state
        .world
        .gather(ann, "MagicStone8", 2, pack, None, spot)
        .map_err(|e| e.to_string())?;
    let s7 = state
        .world
        .gather(ann, "MagicStone7", 1, pack, None, spot)
        .map_err(|e| e.to_string())?;
    let s6 = state
        .world
        .gather(ann, "MagicStone6", 4, pack, None, spot)
        .map_err(|e| e.to_string())?;

    // Out of reach -> ignored completely.
    let far = Point3D::new(
        broker_pos.x + EXCHANGE_RANGE + 1,
        broker_pos.y,
        broker_pos.z,
    );
    state
        .world
        .set_mobile_position(ann, facet, far)
        .map_err(|e| e.to_string())?;
    state.hear_exchange(ann, "exchange").await;
    assert_eq!(weight::gold_inside(&state.world, pack), 0);
    assert!(state.world.contains(s9));
    assert!(drain_texts(&mut rx).is_empty());

    // Step back within reach and exchange: 3*20 + 2*100 + 1*500 = 760 gold for 6 stones.
    state
        .world
        .set_mobile_position(ann, facet, spawn)
        .map_err(|e| e.to_string())?;
    // Asked, the broker says its price and takes nothing.
    state.hear_exchange(ann, "Exchange?").await;
    assert_eq!(weight::gold_inside(&state.world, pack), 0);
    let offer = "I give 760 gold for thy 6 magic stones. Say \"exchange\".";
    assert_eq!(drain_texts(&mut rx), [offer]);
    // So does a line that only happens to have the word.
    state.hear_exchange(ann, "Vou trocar de arma").await;
    assert_eq!(weight::gold_inside(&state.world, pack), 0);
    assert_eq!(drain_texts(&mut rx), [offer]);
    state
        .hear_exchange(ann, "Quero trocar minhas pedras!")
        .await;
    assert_eq!(weight::gold_inside(&state.world, pack), 760);
    assert!(!state.world.contains(s9));
    assert!(!state.world.contains(s8));
    assert!(!state.world.contains(s7));
    assert!(
        state.world.contains(s6),
        "unsupported grade 6 stone remains untouched"
    );
    let replies = drain_texts(&mut rx);
    assert!(
        replies
            .iter()
            .any(|t| t.contains("6 magic stones") && t.contains("760 gold")),
        "expected success summary, got {replies:?}"
    );

    // Gold splitting stays within MAX_STACK.
    let chunks = exchange::gold_stacks(u32::from(uo_ecsr::MAX_STACK) + 250, spot);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].amount, uo_ecsr::MAX_STACK);
    assert_eq!(chunks[1].amount, 250);
    Ok(())
}

#[test]
fn metal_tiers_progress_monotonically_with_distinct_material_props() -> Result<(), String> {
    assert_eq!(ALL_METAL_TIERS.len(), 4);
    assert_eq!(
        ALL_METAL_TIERS.map(|s| s.tier),
        [
            MetalTier::Steel,
            MetalTier::Lythinium,
            MetalTier::Iridium,
            MetalTier::Mithril,
        ]
    );
    assert_eq!(metal_tiers::tier_for_ingot("IronIngot"), None);
    assert_eq!(metal_tiers::tier_by_name("steel"), Some(MetalTier::Steel));
    assert_eq!(
        metal_tiers::tier_by_name("MITHRIL"),
        Some(MetalTier::Mithril)
    );
    assert_eq!(metal_tiers::tier_by_name("unknown"), None);

    let mut hues = BTreeSet::new();
    let mut props_set = Vec::new();
    for pair in ALL_METAL_TIERS.windows(2) {
        let (lo, hi) = (pair[0], pair[1]);
        assert!(lo.props.is_valid() && hi.props.is_valid());
        assert_eq!(lo.props.flammability, 0);
        assert_eq!(hi.props.flammability, 0);
        assert!(
            lo.props.brittleness > hi.props.brittleness,
            "hardness increases"
        );
        assert!(lo.props.conductivity < hi.props.conductivity);
        assert!(lo.props.porosity > hi.props.porosity);
        assert!(lo.props.thermal_resistance < hi.props.thermal_resistance);
        assert!(lo.props.max_integrity < hi.props.max_integrity);
        assert!(lo.min_skill_tenths < hi.min_skill_tenths);
        assert!(lo.max_skill_tenths < hi.max_skill_tenths);
    }

    for spec in ALL_METAL_TIERS {
        assert_eq!(
            metal_tiers::tier_for_ingot(spec.ingot_type),
            Some(spec.tier)
        );
        assert_eq!(metal_tiers::material_props_for(spec.tier), spec.props);
        assert!(hues.insert(spec.hue), "distinct hue per tier");
        assert!(
            !props_set.contains(&spec.props),
            "distinct MaterialProps per tier"
        );
        props_set.push(spec.props);
        let item_type = smelting::builtin_type(spec.ingot_type).ok_or("tier ingot builtin_type")?;
        assert_eq!(item_type.graphic, smelting::INGOT_GRAPHIC);
        assert_eq!(item_type.hue, spec.hue);
        let stack = uo_ecsr::ItemStack {
            item_type: Some(spec.ingot_type.to_string()),
            graphic: item_type.graphic,
            hue: item_type.hue,
            amount: 25,
            weight: item_type.weight,
        };
        assert_eq!(weight::pile_weight(&stack), 3, "0.1 stone per ingot");
    }

    // IronIngot remains intact.
    assert_eq!(
        smelting::builtin_type(smelting::INGOT).map(|t| t.hue),
        Some(0)
    );
    Ok(())
}

#[tokio::test]
async fn magic_water_caps_soul_power_and_antidote_shields_miasma_until_expiry() -> Result<(), String>
{
    // Pure recipe & soul power clamping checks.
    assert_eq!(ALCHEMY_RECIPES.len(), 2);
    assert_eq!(
        alchemy::alchemy_of(MAGIC_WATER_GRAPHIC, "Magic Water"),
        Some(AlchemyKind::MagicWater)
    );
    assert_eq!(
        alchemy::alchemy_of(MIASMA_ANTIDOTE_GRAPHIC, "miasma antidote"),
        Some(AlchemyKind::MiasmaAntidote)
    );
    assert_eq!(
        alchemy::alchemy_of(MAGIC_WATER_GRAPHIC, "blue bottle"),
        None
    );
    assert_eq!(alchemy::alchemy_of(0x0F0C, "heal potion"), None);

    let (width, height) = Facet::Felucca.dimensions();
    let island = Arc::new(RafdoniaTerrain::new(0x5EED, width, height).map_err(|e| e.to_string())?);
    let grey = grey_tile(&island)?;
    let config = ShardConfig {
        rafdonia: Some(island),
        spawn: (Facet::Felucca, grey),
        explorers: true,
        ..ShardConfig::default()
    };
    let (mut state, mut rx) = test_shard(config).await?;

    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 2,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ann character")?;
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    let session = SessionId(2);
    attach_session(&mut state, session, ann);
    assert!(state.ensure_builtin_type("MagicWater"));
    assert!(state.ensure_builtin_type("MiasmaAntidote"));

    let (pack, _) = state.backpack_of(ann).ok_or("pack")?;
    let spot = Point3D::new(60, 80, 0);
    let water = state
        .world
        .gather(ann, "MagicWater", 2, pack, None, spot)
        .map_err(|e| e.to_string())?;
    let antidote = state
        .world
        .gather(ann, "MiasmaAntidote", 1, pack, None, spot)
        .map_err(|e| e.to_string())?;

    // Full soul power refuses MagicWater without consuming it.
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(ExplorerProgress::NEW.soul_power_max)
    );
    assert!(state.use_item(session, water).await);
    assert_eq!(state.world.item_stack(water).map(|s| s.amount), Ok(2));
    let _ = drain_texts(&mut rx);

    // Spend 12 soul power (15 -> 3). First bottle restores +10 (3 -> 13) and leaves 1 bottle;
    // second bottle clamps +10 to max (13 -> 15) and consumes the last bottle.
    state
        .world
        .define_essence(
            "Essence_Test_Water",
            uo_ecsr::EssenceProps {
                grade: 9,
                color: uo_ecsr::EssenceColor::Blue,
                is_guardian: false,
                passive_id: 0,
                active_ids: [0; 4],
                soul_cost: 12,
            },
            0x1F1C,
            0,
        )
        .map_err(|e| e.to_string())?;
    let drop = state
        .world
        .spawn_essence_drop("Essence_Test_Water", Facet::Felucca, grey, 10_000)
        .map_err(|e| e.to_string())?;
    let remaining = state
        .world
        .absorb_essence(ann, drop, state.tick)
        .map_err(|e| e.to_string())?;
    assert_eq!(remaining, 3);
    assert!(state.use_item(session, water).await);
    assert_eq!(state.world.item_stack(water).map(|s| s.amount), Ok(1));
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(13)
    );
    let mut saw_status = false;
    let mut replies = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            NetCommand::Send {
                packet: ServerPacket::MobileStatus { serial, .. },
                ..
            } if serial == ann => saw_status = true,
            NetCommand::Send {
                packet: ServerPacket::UnicodeMessage { text, .. },
                ..
            } => replies.push(text),
            _ => {}
        }
    }
    assert!(saw_status, "drinking magic water should sync mobile status");
    assert!(
        replies
            .iter()
            .any(|t| t == "The magic water restores 10 soul power (13/15)."),
        "expected restore feedback, got {replies:?}"
    );

    assert!(state.use_item(session, water).await);
    assert!(
        !state.world.contains(water),
        "last magic water bottle consumed"
    );
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(15)
    );
    let replies = drain_texts(&mut rx);
    assert!(
        replies
            .iter()
            .any(|t| t == "The magic water restores 2 soul power (15/15)."),
        "expected clamped restore feedback, got {replies:?}"
    );

    // Dead explorer refuses MagicWater without consuming it.
    let bo = state
        .apply_command(GameCommand::CreateCharacter {
            account: 3,
            slot: 0,
            name: "Bo".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("bo character")?;
    state.ensure_backpack(bo);
    state.enlist_explorer(bo);
    let bo_session = SessionId(3);
    attach_session(&mut state, bo_session, bo);
    let (bo_pack, _) = state.backpack_of(bo).ok_or("bo pack")?;
    let bo_water = state
        .world
        .gather(bo, "MagicWater", 1, bo_pack, None, spot)
        .map_err(|e| e.to_string())?;
    let bo_drop = state
        .world
        .spawn_essence_drop("Essence_Test_Water", Facet::Felucca, grey, 10_000)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        state
            .world
            .absorb_essence(bo, bo_drop, state.tick)
            .map_err(|e| e.to_string())?,
        3
    );
    state.world.kill(bo).map_err(|e| e.to_string())?;
    assert!(state.use_item(bo_session, bo_water).await);
    assert!(
        state.world.contains(bo_water),
        "dead explorer must not consume magic water"
    );
    assert_eq!(
        state.world.explorer_progress(bo).map(|p| p.soul_power),
        Ok(3)
    );
    let _ = drain_texts(&mut rx);

    // Without antidote, standing in the grey dims light to MIASMA_LIGHT.
    let snap = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    assert!(state.note_miasma(session, &snap).await);
    assert_eq!(
        crate::miasma::dim(crate::sky::DAY_LIGHT, true),
        MIASMA_LIGHT
    );

    // Drinking MiasmaAntidote consumes it via op-log and shields while tick < until_tick.
    let drink_tick = state.tick;
    let until_tick = drink_tick + MIASMA_ANTIDOTE_DURATION_TICKS;
    assert!(state.use_item(session, antidote).await);
    assert!(!state.world.contains(antidote), "antidote consumed");
    assert!(crate::alchemy::is_shielded(&state.world, ann, drink_tick));
    assert!(crate::alchemy::is_shielded(
        &state.world,
        ann,
        until_tick - 1
    ));
    assert!(
        !state.note_miasma(session, &snap).await,
        "shielded from grey"
    );
    assert_eq!(
        state.sessions.get(&session).and_then(|s| s.light),
        Some(crate::sky::DAY_LIGHT),
        "light lifts immediately when drinking antidote"
    );

    // At tick >= until_tick, protection expires deterministically and grey dimming returns.
    state.tick = until_tick;
    assert!(!crate::alchemy::is_shielded(&state.world, ann, state.tick));
    assert!(
        state.note_miasma(session, &snap).await,
        "grey returns on expiry"
    );
    Ok(())
}

#[tokio::test]
async fn magic_water_restore_soul_power_replays_from_boot() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!(
        "uo-world-magic-water-replay-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("world.db");

    let (mut db, recovery) =
        open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
    let config = ShardConfig {
        db_path: Some(path.clone()),
        ..ShardConfig::default()
    };
    let (facet, spawn) = config.spawn;
    let (tx, _rx) = mpsc::channel(4_096);
    let mut state = ShardState::new(
        config.clone(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );

    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 10,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ann character")?;
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("pack")?;
    state
        .apply_command(GameCommand::DefineItemType {
            item_type: "MagicWater".to_string(),
            name: "magic water".to_string(),
            graphic: MAGIC_WATER_GRAPHIC,
            hue: 0x0481,
            weight: 1,
        })
        .map_err(|e| format!("{e:?}"))?;
    let water = state
        .apply_command(GameCommand::SpawnItemIn {
            item_type: "MagicWater".to_string(),
            container: pack,
            at: Point3D::new(60, 80, 0),
            amount: 1,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("water item")?;
    state
        .apply_command(GameCommand::DefineEssence {
            name: "Essence_Replay_Water".to_string(),
            props: uo_ecsr::EssenceProps {
                grade: 9,
                color: uo_ecsr::EssenceColor::Blue,
                is_guardian: false,
                passive_id: 0,
                active_ids: [0; 4],
                soul_cost: 12,
            },
            graphic: 0x1F1C,
            hue: 0,
        })
        .map_err(|e| format!("{e:?}"))?;
    let essence_drop = state
        .apply_command(GameCommand::SpawnEssenceDrop {
            prefab: "Essence_Replay_Water".to_string(),
            facet,
            pos: spawn,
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
    let session = SessionId(10);
    attach_session(&mut state, session, ann);
    assert!(state.use_item(session, water).await);
    assert!(!state.world.contains(water));
    assert_eq!(
        state.world.explorer_progress(ann).map(|p| p.soul_power),
        Ok(13)
    );
    // Refusal path also logs cleanly and replays.
    assert!(
        state
            .apply_command(GameCommand::RestoreSoulPower {
                explorer: Serial::new(0x0009_9999),
                amount: 5,
            })
            .is_err()
    );
    state.run_tick(0.05).await;
    assert!(state.save_world());
    drop(state);

    let report = replay_op_log_from(&config, 0).map_err(|e| e.to_string())?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(report.checkpoint_tick, 0);

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
