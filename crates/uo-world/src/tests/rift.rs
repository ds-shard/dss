//! The first rift, the Bloody Citadel (RFC-0033 §1): the monument on the first floor takes 200
//! magic stones and opens one rift; the Castellan's fall leaves its Guardian Essence, closes the
//! rift and sends its visitors back to the monument; the whole run replays with no divergence.

use super::*;
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::floor1::{FLOOR1_HOME, MAGIC_STONE};
use crate::replay::replay;
use crate::rift::{CITADEL, GUARDIAN, GUARDIAN_ESSENCE, KNIGHT, MONUMENT_AT};

#[tokio::test]
async fn an_offering_opens_the_citadel_and_its_guardian_closes_it() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(65_536);
    let mut config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    let blue_at = Point3D::new(at.x + 3, at.y, at.z);
    config.labyrinth = Some(LabyrinthPlaza {
        facet,
        blue_at,
        red_at: Point3D::new(at.x + 6, at.y, at.z),
    });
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
    let session = SessionId(9);
    state.serial_to_session.insert(ann, session);
    state.session_to_serial.insert(session, ann);
    state.run_tick(0.05).await;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    assert!(
        state
            .world
            .items_in_range(floor, MONUMENT_AT, 0)
            .into_iter()
            .any(|item| state.world.item_graphic(item) == Ok(0x1184)),
        "the cycle put the monument on the first floor"
    );

    let (blue, _) = state
        .world
        .portal_gates()
        .into_iter()
        .find(|(_, gate)| gate.kind == uo_ecsr::PortalKind::Blue)
        .ok_or("the Blue portal")?;
    state
        .apply_command(GameCommand::EnterPortal {
            mobile: ann,
            portal: blue,
            dest_pos: FLOOR1_HOME,
        })
        .map_err(|e| format!("{e:?}"))?;
    state.hear_monument(ann, "offer").await;
    let rift = |state: &ShardState| {
        state
            .world
            .portal_gates()
            .into_iter()
            .find(|(_, gate)| gate.kind == uo_ecsr::PortalKind::Rift)
            .map(|(portal, _)| portal)
    };
    assert_eq!(rift(&state), None, "no stones, no rift");

    assert!(state.ensure_builtin_type(MAGIC_STONE));
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let stones = state
        .world
        .gather(ann, MAGIC_STONE, 250, pack, None, Point3D::new(60, 80, 0))
        .map_err(|e| e.to_string())?;
    state.hear_monument(ann, "I offer my stones").await;
    let portal = rift(&state).ok_or("the offering opened a rift")?;
    assert_eq!(state.world.item_stack(stones).map(|s| s.amount), Ok(50));
    let citadel = |state: &ShardState, name: &str| {
        state
            .world
            .mobiles_in_range(floor, CITADEL, 10)
            .into_iter()
            .filter(|&m| state.world.mobile_snapshot(m).is_ok_and(|s| s.name == name))
            .collect::<Vec<_>>()
    };
    assert_eq!(citadel(&state, KNIGHT).len(), 6);
    let [guardian] = citadel(&state, GUARDIAN)[..] else {
        return Err("one guardian".to_string());
    };
    state.hear_monument(ann, "offer").await;
    assert_eq!(rift(&state), Some(portal), "one rift at a time");
    assert_eq!(
        state.world.item_stack(stones).map(|s| s.amount),
        Ok(50),
        "nothing taken"
    );

    state
        .apply_command(GameCommand::EnterPortal {
            mobile: ann,
            portal,
            dest_pos: CITADEL,
        })
        .map_err(|e| format!("{e:?}"))?;
    state.run_tick(0.05).await;
    let fallen = state
        .world
        .mobile_snapshot(guardian)
        .map_err(|e| e.to_string())?;
    state
        .apply_command(GameCommand::Strike {
            attacker: ann,
            defender: guardian,
            damage: 10_000,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a corpse")?;
    state.rift_kill(ann, &fallen).await;
    assert_eq!(rift(&state), None, "the rift closed with its guardian");
    assert!(
        state.world.essence_drops().iter().any(|(drop, _)| state
            .world
            .entity_name(*drop)
            .is_some()
            && state.world.item_root(*drop).is_ok_and(|root| matches!(
                root,
                uo_ecsr::ItemRoot::Ground { pos, .. } if pos == fallen.pos
            ))),
        "the Guardian Essence lies where the Castellan fell"
    );
    assert!(state.world.prefab_definition(GUARDIAN_ESSENCE).is_some());
    let back = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        (back.facet, back.pos),
        (floor, FLOOR1_HOME),
        "back by the monument"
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
