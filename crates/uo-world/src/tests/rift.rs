//! The first rift, the Bloody Citadel (RFC-0033 §1): the monument on the first floor takes 200
//! magic stones and opens one rift; the Castellan's fall leaves its Guardian Essence and closes
//! the rift, and its visitors go back to the monument once the essence is taken; the whole run
//! replays with no divergence.

use super::portals::{ANN, BOB, both_below, plaza, run, sent};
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
    run(&mut state, GameCommand::LogIn { mobile: ann })?;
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

    let beside = state.world.mobile_snapshot(guardian);
    state
        .apply_command(GameCommand::EnterPortal {
            mobile: ann,
            portal,
            dest_pos: beside.map_err(|e| e.to_string())?.pos,
        })
        .map_err(|e| format!("{e:?}"))?;
    state.run_tick(0.05).await;
    let fallen = state
        .world
        .mobile_snapshot(guardian)
        .map_err(|e| e.to_string())?;
    let creature = state.world.creature(guardian);
    let corpse = state
        .apply_command(GameCommand::Strike {
            attacker: ann,
            defender: guardian,
            damage: 10_000,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a corpse")?;
    state.fall(&fallen, creature, corpse, None, Some(ann)).await;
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
    let taken = essence_at(&state, fallen.pos).ok_or("the essence")?;
    state
        .apply_command(GameCommand::LiftItem {
            mobile: ann,
            item: taken,
            amount: None,
        })
        .map_err(|e| format!("{e:?}"))?;
    stow(&mut state, ann, taken)?;
    state.run_tick(0.05).await;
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

/// The rift that stands open, if one does.
fn open_rift(state: &ShardState) -> Option<Serial> {
    let gates = state.world.portal_gates();
    let rift = |(_, gate): &(Serial, uo_ecsr::PortalGate)| gate.kind == uo_ecsr::PortalKind::Rift;
    gates.into_iter().find(rift).map(|(portal, _)| portal)
}

/// The citadel's guardian, while it lives.
fn guardian(state: &ShardState) -> Option<Serial> {
    let floor = uo_ecsr::floor_facet(1)?;
    let near = state.world.mobiles_in_range(floor, CITADEL, 24);
    near.into_iter().find(|&mobile| {
        state
            .world
            .mobile_snapshot(mobile)
            .is_ok_and(|m| m.name == GUARDIAN)
    })
}

/// Ann and Bob on the first floor, and the rift Ann's 200 stones opened. Returns the pile she
/// paid with, which is gone, after them.
async fn offered() -> Result<
    (
        ShardState,
        mpsc::Receiver<NetCommand>,
        Serial,
        Serial,
        Serial,
    ),
    String,
> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("a backpack")?;
    let session = state.sessions.entry(ANN).or_default();
    session.open_containers.insert(pack);
    assert!(state.ensure_builtin_type(MAGIC_STONE));
    let stones = run(
        &mut state,
        GameCommand::SpawnItemIn {
            item_type: MAGIC_STONE.to_string(),
            container: pack,
            at: Point3D::new(60, 80, 0),
            amount: 200,
            hue: None,
        },
    )?
    .ok_or("stones")?;
    state.run_tick(0.05).await;
    sent(&mut rx);
    state.hear_monument(ann, "offer").await;
    Ok((state, rx, ann, bob, stones))
}

/// Ann goes through the rift, and stands in the citadel.
async fn enter(state: &mut ShardState, ann: Serial) -> Result<(), String> {
    let portal = open_rift(state).ok_or("a rift")?;
    let enter = GameCommand::EnterPortal {
        mobile: ann,
        portal,
        dest_pos: CITADEL,
    };
    run(state, enter)?;
    state.run_tick(0.05).await;
    Ok(())
}

/// Ann's poison ends the Castellan, as a blow or a cast would. Returns where it fell.
async fn slay(state: &mut ShardState, ann: Serial) -> Result<Point3D, String> {
    let castellan = guardian(state).ok_or("the Castellan")?;
    let fallen = state.world.mobile_snapshot(castellan);
    assert!(state.poison_mobile(ann, castellan, 4).await);
    state
        .poison_pulse(castellan, 10_000, Some(ann), false)
        .await;
    assert!(!state.world.contains(castellan), "the Castellan is dead");
    fallen.map(|m| m.pos).map_err(|e| e.to_string())
}

/// Ann puts what she holds in her backpack.
fn stow(state: &mut ShardState, ann: Serial, item: Serial) -> Result<(), String> {
    let (pack, _) = state.backpack_of(ann).ok_or("a backpack")?;
    let stow = GameCommand::DropItem {
        mobile: ann,
        item,
        target: uo_ecsr::DropTarget::Container {
            container: pack,
            pos: None,
        },
    };
    run(state, stow).map(|_| ())
}

/// The essence lying on the ground at `pos`.
fn essence_at(state: &ShardState, pos: Point3D) -> Option<Serial> {
    let floor = uo_ecsr::floor_facet(1)?;
    let lying = state.world.items_in_range(floor, pos, 0);
    let mut drops = state.world.essence_drops().into_iter().map(|(e, _)| e);
    drops.find(|essence| lying.contains(essence))
}

fn stands(state: &ShardState, mobile: Serial) -> Option<Point3D> {
    state.world.mobile_snapshot(mobile).ok().map(|m| m.pos)
}

#[tokio::test]
async fn a_rift_comes_and_goes_on_the_screens_around_it() -> Result<(), String> {
    let (mut state, mut rx, ann, _, stones) = offered().await?;
    let rift = open_rift(&state).ok_or("a rift")?;
    let shown = sent(&mut rx);
    for session in [ANN, BOB] {
        assert!(
            shown.iter().any(|(to, packet)| *to == session
                && matches!(packet, ServerPacket::WorldItem { item, .. } if item.serial == rift)),
            "{session:?} sees the rift open"
        );
    }
    let gone = |serial| ServerPacket::RemoveEntity { serial };
    assert!(shown.contains(&(ANN, gone(stones))), "the stones are spent");

    enter(&mut state, ann).await?;
    sent(&mut rx);
    slay(&mut state, ann).await?;
    assert_eq!(open_rift(&state), None);
    assert!(
        sent(&mut rx).contains(&(BOB, gone(rift))),
        "Bob, by the monument, sees it close"
    );
    Ok(())
}

/// However the Castellan dies its rift closes, and who fought it has the time to take what it
/// left: the citadel sends them back once its essence is taken.
#[tokio::test]
async fn the_citadel_waits_for_its_essence_to_be_taken() -> Result<(), String> {
    let (mut state, mut rx, ann, bob, _) = offered().await?;
    enter(&mut state, ann).await?;
    sent(&mut rx);
    let fell_at = slay(&mut state, ann).await?;
    assert_eq!(open_rift(&state), None, "closed by a death by poison");
    let essence = essence_at(&state, fell_at).ok_or("the Guardian Essence")?;
    let props = state.world.essence_props(essence).ok_or("its grants")?;
    assert_ne!(props.active_ids[0], 0, "an essence that can be cast");
    assert!(
        sent(&mut rx).iter().any(|(to, packet)| *to == ANN
            && matches!(packet, ServerPacket::WorldItem { item, .. } if item.serial == essence)),
        "Ann sees the essence"
    );
    for _ in 0..5 {
        state.run_tick(0.05).await;
    }
    assert_eq!(stands(&state, ann), Some(CITADEL), "it still lies there");
    let waiting = stands(&state, bob);

    run(
        &mut state,
        GameCommand::LiftItem {
            mobile: ann,
            item: essence,
            amount: None,
        },
    )?;
    state.run_tick(0.05).await;
    assert_eq!(
        stands(&state, ann),
        Some(CITADEL),
        "her pack may refuse it, and it would fall back here"
    );
    stow(&mut state, ann, essence)?;
    state.run_tick(0.05).await;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME), "back, with it");
    assert_eq!(stands(&state, bob), waiting, "nobody else moved");
    Ok(())
}

/// Absorbing the Guardian Essence where it lies takes it too: the citadel sends Ann back.
#[tokio::test]
async fn the_citadel_ends_once_its_essence_is_absorbed() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    enter(&mut state, ann).await?;
    let to = slay(&mut state, ann).await?;
    let essence = essence_at(&state, to).ok_or("the Guardian Essence")?;
    let facet = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let beside = GameCommand::Teleport {
        mobile: ann,
        facet,
        to,
    };
    run(&mut state, beside)?;
    super::portals::progress(&mut state, ann, |p| p.soul_power = 100)?;
    let click = ClientPacket::DoubleClick {
        serial: essence,
        paperdoll: false,
    };
    state
        .handle_packet(ANN, ClientVersion::default(), click)
        .await;
    assert!(state.world.essence_drop(essence).is_none(), "absorbed");
    state.run_tick(0.05).await;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME));
    Ok(())
}

/// An essence nobody takes holds the citadel only until it fades, and whoever logs in there
/// later is not left behind.
#[tokio::test]
async fn nobody_is_left_in_a_citadel_that_faded() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    enter(&mut state, ann).await?;
    slay(&mut state, ann).await?;
    state.run_tick(0.05).await;
    assert_eq!(stands(&state, ann), Some(CITADEL));
    state.tick += crate::floor1::ESSENCE_FADE_TICKS;
    state.run_tick(0.05).await;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME), "the essence faded");

    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let back = GameCommand::Teleport {
        mobile: ann,
        facet: floor,
        to: CITADEL,
    };
    run(&mut state, back)?;
    state.run_tick(0.05).await;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME), "she had logged out");
    Ok(())
}

/// The Guardian Essence fades where it lies, and the citadel lets Ann go by the tick after.
#[tokio::test]
async fn the_citadel_ends_once_its_essence_fades() -> Result<(), String> {
    let (mut state, mut rx, ann, _, _) = offered().await?;
    enter(&mut state, ann).await?;
    let fell_at = slay(&mut state, ann).await?;
    let essence = essence_at(&state, fell_at).ok_or("the Guardian Essence")?;
    let drop = state.world.essence_drop(essence).ok_or("its clock")?;
    state.tick = drop.expires_tick - 2;
    state.run_tick(0.05).await;
    assert!(state.world.contains(essence), "a tick left");
    assert_eq!(stands(&state, ann), Some(CITADEL));
    sent(&mut rx);
    state.run_tick(0.05).await;
    assert!(!state.world.contains(essence), "faded");
    let gone = ServerPacket::RemoveEntity { serial: essence };
    assert!(sent(&mut rx).contains(&(ANN, gone)));
    state.run_tick(0.05).await;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME));
    Ok(())
}

/// An essence on a cursor does not fade, but past its time it no longer holds the citadel: it
/// goes back to the monument with whoever holds it, and fades once put down.
#[tokio::test]
async fn an_essence_held_past_its_time_does_not_hold_the_citadel() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    enter(&mut state, ann).await?;
    let fell_at = slay(&mut state, ann).await?;
    let essence = essence_at(&state, fell_at).ok_or("the Guardian Essence")?;
    let drop = state.world.essence_drop(essence).ok_or("its clock")?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: essence,
        amount: None,
    };
    run(&mut state, lift)?;
    state.tick = drop.expires_tick - 2;
    state.run_tick(0.05).await;
    assert_eq!(stands(&state, ann), Some(CITADEL), "a tick left");
    for _ in 0..2 {
        state.run_tick(0.05).await;
    }
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME));
    assert_eq!(state.world.held_item(ann), Some(essence));
    let put_down = GameCommand::DropItem {
        mobile: ann,
        item: essence,
        target: uo_ecsr::DropTarget::Ground {
            facet: uo_ecsr::floor_facet(1).ok_or("floor 1")?,
            pos: FLOOR1_HOME,
        },
    };
    run(&mut state, put_down)?;
    state.run_tick(0.05).await;
    assert!(!state.world.contains(essence));
    Ok(())
}

/// The next offering finds the knights a rift before left alive replaced, not added to.
#[tokio::test]
async fn each_rift_raises_the_citadel_anew() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    enter(&mut state, ann).await?;
    let fell_at = slay(&mut state, ann).await?;
    let essence = essence_at(&state, fell_at).ok_or("the Guardian Essence")?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: essence,
        amount: None,
    };
    run(&mut state, lift)?;
    state.run_tick(0.05).await;
    stow(&mut state, ann, essence)?;
    state.run_tick(0.05).await;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (pack, _) = state.backpack_of(ann).ok_or("a backpack")?;
    let more = GameCommand::SpawnItemIn {
        item_type: MAGIC_STONE.to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 200,
        hue: None,
    };
    run(&mut state, more)?;
    state.hear_monument(ann, "offer").await;
    assert!(open_rift(&state).is_some(), "a second rift in the cycle");
    let risen = state.world.mobiles_in_range(floor, CITADEL, 24);
    assert_eq!(risen.len(), 7, "six knights and the guardian");
    Ok(())
}

/// A creature that only bears the guardian's name leaves nothing and closes nothing.
#[tokio::test]
async fn a_namesake_of_the_castellan_is_not_the_guardian() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let namesake = run(
        &mut state,
        GameCommand::SpawnCreature {
            name: GUARDIAN.to_string(),
            body: 0x0018,
            hue: 0,
            facet: floor,
            at: FLOOR1_HOME,
            home: FLOOR1_HOME,
            range: 0,
            temper: uo_ecsr::Temper::Calm,
            stats: None,
        },
    )?
    .ok_or("a creature")?;
    assert!(state.poison_mobile(ann, namesake, 4).await);
    state.poison_pulse(namesake, 10_000, Some(ann), false).await;
    assert!(!state.world.contains(namesake));
    assert!(open_rift(&state).is_some(), "the rift stays open");
    assert_eq!(essence_at(&state, FLOOR1_HOME), None);
    Ok(())
}

#[tokio::test]
async fn the_monument_stays_where_it_stands() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let monument = state
        .world
        .items_in_range(floor, MONUMENT_AT, 0)
        .into_iter()
        .next()
        .ok_or("the monument")?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: monument,
        amount: None,
    };
    assert!(state.apply_command(lift).is_err(), "nobody carries it off");
    let at = Point3D::new(MONUMENT_AT.x, MONUMENT_AT.y + 1, MONUMENT_AT.z);
    let throw = state.world.throw_target(ann, monument, at, state.tick);
    assert!(throw.is_err(), "nor throws it");
    Ok(())
}

/// While whoever slew the Castellan is still in the citadel, the monument takes no offering: a
/// new rift would raise the next guardian over them and shut them in with it.
#[tokio::test]
async fn no_rift_opens_over_the_visitors_of_the_last() -> Result<(), String> {
    let (mut state, mut rx, ann, bob, _) = offered().await?;
    enter(&mut state, ann).await?;
    slay(&mut state, ann).await?;
    state.ensure_backpack(bob);
    let (pack, _) = state.backpack_of(bob).ok_or("a backpack")?;
    let stones = GameCommand::SpawnItemIn {
        item_type: MAGIC_STONE.to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 200,
        hue: None,
    };
    let stones = run(&mut state, stones)?.ok_or("stones")?;
    sent(&mut rx);
    state.hear_monument(bob, "offer").await;
    assert_eq!(open_rift(&state), None);
    assert_eq!(guardian(&state), None);
    let kept = state.world.item_stack(stones).map(|s| s.amount);
    assert_eq!(kept, Ok(200), "nothing taken");
    assert!(
        sent(&mut rx).iter().any(|(to, _)| *to == BOB),
        "and he hears why"
    );
    Ok(())
}
