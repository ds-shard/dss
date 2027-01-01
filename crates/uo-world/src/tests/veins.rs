//! Where the metal tiers are mined (RFC-0033 §3.3).

use super::*;
use crate::harvest::{HARVEST_DELAY_TICKS, MINING, MINING_DEFINITION};
use crate::metal_tiers::{self, MetalTier};

/// On the Labyrinth's first floor a vein holds one metal. A miner at 50.0 digs lythinium
/// (from 45.0) out of a lythinium vein, named in the message and in its tier's hue, through a
/// logged `Gather`; out of an iridium vein (from 70.0) the same miner digs iron.
#[tokio::test]
async fn a_floor1_vein_gives_its_metal_to_a_miner_skilled_enough() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
    let config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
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
    let session = SessionId(9);
    state.sessions.entry(session).or_default().account = Some(7);
    let mut request = creation("Digger");
    request.skills = vec![
        (classic(MINING), 50),
        (classic(crate::harvest::LUMBERJACKING), 50),
        (2, 0),
        (3, 0),
    ];
    state.handle_create_character(session, request).await;
    let digger = *state
        .session_to_serial
        .get(&session)
        .ok_or("the digger is in the world")?;
    let pack = state.worn_backpack(digger).ok_or("a backpack")?;
    let pickaxe = state
        .world
        .items_in_container(pack)
        .unwrap_or_default()
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x0E86))
        .ok_or("a miner starts with a pickaxe")?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1 has a facet")?;
    let vein_of = |state: &ShardState, metal| {
        (0..200_u16).find_map(|bx| {
            (crate::veins::vein_metal(&state.config, floor, (bx, 150)) == metal).then(|| {
                Point3D::new(
                    bx * MINING_DEFINITION.bank_width + 2,
                    150 * MINING_DEFINITION.bank_height + 2,
                    0,
                )
            })
        })
    };

    for (vein, dug) in [
        (Some(MetalTier::Lythinium), Some(MetalTier::Lythinium)),
        (Some(MetalTier::Iridium), None),
    ] {
        let at = vein_of(&state, vein).ok_or("a vein of the metal")?;
        state
            .apply_command(GameCommand::Teleport {
                mobile: digger,
                facet: floor,
                to: Point3D::new(at.x - 1, at.y, at.z),
            })
            .map_err(|e| format!("{e:?}"))?;
        let (item_type, hue, name) = match dug {
            Some(tier) => {
                let spec = crate::Content::test_embedded().metals.of(tier);
                (
                    metal_tiers::ore_type_for(tier),
                    spec.hue,
                    spec.name.as_str(),
                )
            }
            None => ("IronOre", 0, "ferro"),
        };
        let mut ore = None;
        for _ in 0..30 {
            while rx.try_recv().is_ok() {}
            state.handle_double_click(session, pickaxe, false).await;
            let mut cursor = None;
            while let Ok(command) = rx.try_recv() {
                if let NetCommand::Send {
                    packet: ServerPacket::TargetCursor { cursor: c, .. },
                    ..
                } = command
                {
                    cursor = Some(c);
                }
            }
            let cursor = cursor.ok_or("a digging cursor")?;
            state
                .handle_target_response(
                    session,
                    ClientPacket::TargetResponse {
                        cursor_type: uo_protocol::TARGET_GROUND,
                        cursor,
                        flags: 0,
                        serial: Serial::ZERO,
                        x: at.x,
                        y: at.y,
                        z: at.z,
                        graphic: 0x053B,
                    },
                )
                .await;
            assert!(!state.harvesting.is_idle(), "the swing started");
            for _ in 0..=HARVEST_DELAY_TICKS {
                state.run_tick(0.05).await;
            }
            let said: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
                .filter_map(|command| match command {
                    NetCommand::Send {
                        packet: ServerPacket::UnicodeMessage { text, .. },
                        ..
                    } => Some(text),
                    _ => None,
                })
                .collect();
            ore = state
                .world
                .items_in_container(pack)
                .unwrap_or_default()
                .into_iter()
                .find(|&item| {
                    state
                        .world
                        .item_stack(item)
                        .is_ok_and(|stack| stack.item_type.as_deref() == Some(item_type))
                });
            if ore.is_some() {
                let success =
                    format!("Você tira um pouco de minério de {name} e guarda na mochila.");
                assert!(said.contains(&success), "{said:?}");
                break;
            }
        }
        let ore = ore.ok_or("thirty swings at 50.0 Mining dig some ore")?;
        let stack = state.world.item_stack(ore).map_err(|e| e.to_string())?;
        assert_eq!(stack.hue, hue, "{item_type} in its tier's hue");
    }

    let db = state.db.as_ref().ok_or("a database")?;
    let gathered: Vec<String> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter_map(|logged| match logged.record.command {
            GameCommand::Economy(EconomyCmd::Gather { item_type, .. }) => Some(item_type),
            _ => None,
        })
        .collect();
    assert_eq!(gathered, ["LythiniumOre", "IronOre"]);
    Ok(())
}
