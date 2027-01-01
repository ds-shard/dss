//! The first rift, the Bloody Citadel (RFC-0033 §1): the monument on the first floor takes 200
//! magic stones and opens one rift; the Castellan's fall leaves its Guardian Essence, closes the
//! rift and opens a way out that lets nobody in, and its visitors leave when they like (RFC-0043
//! §6); the whole run replays with no divergence.

use super::portals::{ANN, BOB, both_below, plaza_of, run, sent};
use super::*;
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::death::Cause;
use crate::floor1::{FLOOR1_HOME, MAGIC_STONE};
use crate::replay::replay;
use crate::rift::{CITADEL, MONUMENT_AT, RIFT_AT};

/// The citadel's creatures of the shipped content, and what its guardian leaves: keys saved
/// worlds hold (RFC-0053), which only the tests name.
pub(super) const KNIGHT: &str = "blood_knight";
pub(super) const GUARDIAN: &str = "bloody_castellan";
const GUARDIAN_ESSENCE: &str = "Essence_Castellan_Red";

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
        .apply_command(GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
            mobile: ann,
            portal: blue,
            dest_pos: FLOOR1_HOME,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.hear(ann, "offer").await;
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
    state.hear(ann, "What do I offer").await;
    assert_eq!(rift(&state), None, "a question is no offering");
    for talk in [
        "A oferenda são 200 pedras",
        "Vamos esperar o grupo antes da oferenda",
        "Eu tenho as pedras da oferenda",
    ] {
        state.hear(ann, talk).await;
        assert_eq!(rift(&state), None, "{talk}");
    }
    state.hear(ann, "Ofereço minhas pedras!").await;
    let portal = rift(&state).ok_or("the offering opened a rift")?;
    assert_eq!(state.world.item_stack(stones).map(|s| s.amount), Ok(50));
    let citadel = |state: &ShardState, key: &str| {
        state
            .world
            .mobiles_in_range(floor, CITADEL, 10)
            .into_iter()
            .filter(|&m| state.world.rule_key(m).is_some_and(|k| k.as_str() == key))
            .collect::<Vec<_>>()
    };
    assert_eq!(citadel(&state, KNIGHT).len(), 6);
    let [guardian] = citadel(&state, GUARDIAN)[..] else {
        return Err("one guardian".to_string());
    };
    state.hear(ann, "offer").await;
    assert_eq!(rift(&state), Some(portal), "one rift at a time");
    assert_eq!(
        state.world.item_stack(stones).map(|s| s.amount),
        Ok(50),
        "nothing taken"
    );

    let beside = state.world.mobile_snapshot(guardian);
    state
        .apply_command(GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
            mobile: ann,
            portal,
            dest_pos: beside.map_err(|e| e.to_string())?.pos,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.run_tick(0.05).await;
    let fallen = state
        .world
        .mobile_snapshot(guardian)
        .map_err(|e| e.to_string())?;
    let creature = state.world.creature(guardian);
    let corpse = state
        .apply_command(GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender: guardian,
            damage: 10_000,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a corpse")?;
    state
        .fall(&fallen, creature, corpse, None, Cause::Blow(ann))
        .await;
    assert_eq!(rift(&state), None, "the rift closed with its guardian");
    let mithril: u16 = state
        .world
        .items_in_container(corpse)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| state.world.item_stack(item).ok())
        .filter(|stack| stack.item_type.as_deref() == Some("MithrilOre"))
        .map(|stack| stack.amount)
        .sum();
    // The catalog's mithril line for the Castellan (2 to 4, Clara's).
    let line = crate::Content::test_embedded()
        .catalog
        .creatures_of(1, crate::catalog::Place::Citadel)
        .find(|creature| creature.key() == GUARDIAN)
        .and_then(|guardian| {
            guardian
                .loot()
                .iter()
                .find(|line| line.item_type == "MithrilOre")
        });
    assert!(
        line.is_some_and(|line| (line.min..=line.max).contains(&mithril)),
        "the Castellan's corpse holds its mithril ore, {mithril}"
    );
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
    assert_eq!(stands(&state, ann), Some(fallen.pos), "nobody is sent back");
    let ends = way_out(&state).ok_or("a way out")?;
    let leave = GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
        mobile: ann,
        portal: ends.inside,
        dest_pos: FLOOR1_HOME,
    });
    run(&mut state, leave)?;
    state.run_tick(0.05).await;

    replays(&state)
}

/// The rift that stands open, if one does.
pub(super) fn open_rift(state: &ShardState) -> Option<Serial> {
    let gates = state.world.portal_gates();
    let rift = |(_, gate): &(Serial, uo_ecsr::PortalGate)| gate.kind == uo_ecsr::PortalKind::Rift;
    gates.into_iter().find(rift).map(|(portal, _)| portal)
}

/// Both ends of the citadel's way out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WayOut {
    pub(super) inside: Serial,
    pub(super) outside: Serial,
}

/// The way out, if it stands: its open end is in the citadel, and its shut one by the monument.
pub(super) fn way_out(state: &ShardState) -> Option<WayOut> {
    let ends = state.world.portals_of(uo_ecsr::PortalKind::RiftExit);
    let end = |open| {
        let is = |&&end: &&Serial| state.world.portal_gate(end).is_some_and(|g| g.open == open);
        ends.iter().find(is).copied()
    };
    assert!(ends.len() <= 2, "{ends:?}");
    Some(WayOut {
        inside: end(true)?,
        outside: end(false)?,
    })
}

/// Where `item` lies on the first floor.
pub(super) fn lies(state: &ShardState, item: Serial) -> Option<Point3D> {
    let ground = state.world.ground_item(item).ok()?;
    (Some(ground.facet) == uo_ecsr::floor_facet(1)).then_some(ground.pos)
}

/// `mobile` walks onto `to` from the tile west of it, as its client asks: a turn, if it faces
/// elsewhere, and a step.
pub(super) async fn step_onto(
    state: &mut ShardState,
    session: SessionId,
    mobile: Serial,
    to: Point3D,
) -> Result<(), String> {
    let beside = Point3D::new(to.x - 1, to.y, to.z);
    let facet = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let start = GameCommand::Teleport {
        mobile,
        facet,
        to: beside,
    };
    run(state, start)?;
    for _ in 0..2 {
        if stands(state, mobile) == Some(beside) {
            let sequence = state.sessions[&session].expected_move_seq.raw();
            state
                .handle_move_request(session, Direction::East, false, sequence)
                .await;
        }
    }
    Ok(())
}

/// Puts 200 magic stones in `mobile`'s backpack.
fn give_stones(state: &mut ShardState, mobile: Serial) -> Result<Serial, String> {
    state.ensure_backpack(mobile);
    let (pack, _) = state.backpack_of(mobile).ok_or("a backpack")?;
    let stones = GameCommand::SpawnItemIn {
        item_type: MAGIC_STONE.to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 200,
        hue: None,
    };
    run(state, stones)?.ok_or_else(|| "stones".to_string())
}

/// Whether `packets` showed `item` on the ground to `session`.
fn shown(packets: &[(SessionId, ServerPacket)], session: SessionId, item: Serial) -> bool {
    packets.iter().any(|(to, packet)| {
        *to == session
            && matches!(packet, ServerPacket::WorldItem { item: seen, .. } if seen.serial == item)
    })
}

/// Whether `packets` took `item` off the screen of `session`.
fn gone(packets: &[(SessionId, ServerPacket)], session: SessionId, item: Serial) -> bool {
    packets.contains(&(session, ServerPacket::RemoveEntity { serial: item }))
}

/// What the shard logged since it booted replays with no divergence, to the same world.
pub(super) fn replays(state: &ShardState) -> Result<(), String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: &state.config.content,
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

/// The citadel's creature known by `key`, while it lives.
fn of_the_citadel(state: &ShardState, key: &str) -> Option<Serial> {
    let floor = uo_ecsr::floor_facet(1)?;
    let near = state.world.mobiles_in_range(floor, CITADEL, 24);
    near.into_iter().find(|&mobile| {
        state
            .world
            .rule_key(mobile)
            .is_some_and(|known| known.as_str() == key)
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
    offered_in(crate::Content::default_embedded()).await
}

/// [`offered`], in the world of `content`.
pub(super) async fn offered_in(
    content: Arc<crate::Content>,
) -> Result<
    (
        ShardState,
        mpsc::Receiver<NetCommand>,
        Serial,
        Serial,
        Serial,
    ),
    String,
> {
    let (mut state, mut rx, ann, bob) = plaza_of(content).await?;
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
    state.hear(ann, "offer").await;
    Ok((state, rx, ann, bob, stones))
}

/// Ann goes through the rift, and stands in the citadel.
pub(super) async fn enter(state: &mut ShardState, ann: Serial) -> Result<(), String> {
    let portal = open_rift(state).ok_or("a rift")?;
    let enter = GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
        mobile: ann,
        portal,
        dest_pos: CITADEL,
    });
    run(state, enter)?;
    state.run_tick(0.05).await;
    Ok(())
}

/// Ann's poison ends the Castellan, as a blow or a cast would. Returns where it fell.
async fn slay(state: &mut ShardState, ann: Serial) -> Result<Point3D, String> {
    slay_the(GUARDIAN, state, ann).await
}

/// [`slay`], of the citadel's creature known by `key`.
pub(super) async fn slay_the(
    key: &str,
    state: &mut ShardState,
    ann: Serial,
) -> Result<Point3D, String> {
    let castellan = of_the_citadel(state, key).ok_or_else(|| format!("no {key}"))?;
    let fallen = state.world.mobile_snapshot(castellan);
    assert!(state.poison_mobile(ann, castellan, 4).await);
    state
        .poison_pulse(castellan, 10_000, Some(ann), false)
        .await;
    assert!(!state.world.contains(castellan), "{key} is dead");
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

pub(super) fn stands(state: &ShardState, mobile: Serial) -> Option<Point3D> {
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

/// Ann takes the essence in her pack, and stays while it is there.
pub(super) async fn take_essence(
    state: &mut ShardState,
    ann: Serial,
    fell_at: Point3D,
) -> Result<Serial, String> {
    let essence = essence_at(state, fell_at).ok_or("the Guardian Essence")?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: essence,
        amount: None,
    };
    run(state, lift)?;
    state.run_tick(0.05).await;
    stow(state, ann, essence)?;
    Ok(essence)
}

/// However the Castellan dies, its rift closes and a way out opens. Nobody is sent back, with the
/// essence or without: Ann walks out when she likes, and cannot walk back in. Both ends are seen
/// coming, and going with the next offering.
#[tokio::test]
async fn the_citadels_way_out_only_leads_out() -> Result<(), String> {
    let (mut state, mut rx, ann, bob, _) = offered().await?;
    let rift = open_rift(&state).ok_or("a rift")?;
    enter(&mut state, ann).await?;
    sent(&mut rx);
    let fell_at = slay(&mut state, ann).await?;
    assert_eq!(open_rift(&state), None, "closed by a death by poison");
    let ends = way_out(&state).ok_or("a way out")?;
    let exit_at = lies(&state, ends.inside).ok_or("its end in the citadel")?;
    assert!(crate::rift::EXITS.contains(&exit_at));
    assert!(exit_at.chebyshev_distance(fell_at) > 1, "off the essence");
    assert_eq!(lies(&state, ends.outside), Some(RIFT_AT));
    let packets = sent(&mut rx);
    assert!(gone(&packets, BOB, rift), "Bob sees the rift close");
    assert!(shown(&packets, BOB, ends.outside), "and the way out's end");
    assert!(shown(&packets, ANN, ends.inside), "Ann sees hers");
    let essence = essence_at(&state, fell_at).ok_or("the Guardian Essence")?;
    assert!(shown(&packets, ANN, essence), "and the essence");
    let props = state.world.essence_props(essence).ok_or("its grants")?;
    assert_ne!(props.active_ids[0], 0, "an essence that can be cast");

    take_essence(&mut state, ann, fell_at).await?;
    for _ in 0..50 {
        state.run_tick(0.05).await;
    }
    assert_eq!(stands(&state, ann), Some(CITADEL), "she stays, with it");
    sent(&mut rx);

    step_onto(&mut state, ANN, ann, exit_at).await?;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME), "by the monument");
    assert!(
        shown(&sent(&mut rx), ANN, ends.outside),
        "sees its other end"
    );
    for (session, mobile) in [(ANN, ann), (BOB, bob)] {
        step_onto(&mut state, session, mobile, RIFT_AT).await?;
        assert_eq!(stands(&state, mobile), Some(RIFT_AT), "no way back in");
        assert!(
            sent(&mut rx).iter().any(|(to, packet)| *to == session
                && matches!(packet, ServerPacket::UnicodeMessage { text, .. }
                    if text.contains("only leads out"))),
            "{session:?} hears why"
        );
    }

    give_stones(&mut state, bob)?;
    state.hear(bob, "offer").await;
    let next = open_rift(&state).ok_or("the next rift")?;
    assert_eq!(way_out(&state), None);
    for end in [ends.inside, ends.outside] {
        assert!(!state.world.contains(end), "both ends are gone");
    }
    let packets = sent(&mut rx);
    for session in [ANN, BOB] {
        assert!(gone(&packets, session, ends.outside), "{session:?} sees it");
        assert!(shown(&packets, session, next), "and the rift in its place");
    }
    state.run_tick(0.05).await;
    replays(&state)
}

/// The way out opens away from where the Castellan fell, so nobody who goes for the essence walks
/// out by mistake.
#[tokio::test]
async fn the_way_out_opens_away_from_the_essence() -> Result<(), String> {
    let [north, south] = crate::rift::EXITS;
    for (falls, opens) in [(north, south), (south, north)] {
        let (mut state, _rx, ann, _, _) = offered().await?;
        enter(&mut state, ann).await?;
        let there = GameCommand::Teleport {
            mobile: of_the_citadel(&state, GUARDIAN).ok_or("the Castellan")?,
            facet: uo_ecsr::floor_facet(1).ok_or("floor 1")?,
            to: falls,
        };
        run(&mut state, there)?;
        assert_eq!(slay(&mut state, ann).await?, falls);
        let ends = way_out(&state).ok_or("a way out")?;
        assert_eq!(lies(&state, ends.inside), Some(opens));
    }
    Ok(())
}

/// Whoever is still in the citadel leaves with the floor, and both ends of the way out go.
#[tokio::test]
async fn the_expulsion_takes_whoever_stayed_and_the_way_out() -> Result<(), String> {
    let (mut state, mut rx, ann, bob, _) = offered().await?;
    enter(&mut state, ann).await?;
    slay(&mut state, ann).await?;
    let ends = way_out(&state).ok_or("a way out")?;
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.run_tick(0.05).await;
    // The essence fades hours before the floor closes, and that sends nobody back either.
    state.tick += crate::Content::test_embedded()
        .metals
        .essence_drop
        .fade_ticks;
    for _ in 0..3 {
        state.run_tick(0.05).await;
    }
    assert_eq!(state.world.essence_drops(), [], "it faded");
    assert_eq!(stands(&state, ann), Some(CITADEL));
    state.tick = cycle.floor1_expulsion_tick - 1;
    sent(&mut rx);
    state.run_tick(0.05).await;
    let plaza = state.config.labyrinth.ok_or("a plaza")?;
    for player in [ann, bob] {
        let there = state.world.mobile_snapshot(player);
        let there = there.map(|m| (m.facet, m.pos));
        assert_eq!(there, Ok((plaza.facet, plaza.blue_at)));
    }
    for end in [ends.inside, ends.outside] {
        assert!(!state.world.contains(end), "both ends are gone");
    }
    let packets = sent(&mut rx);
    // A client forgets what lay on the floor with its map (RFC-0021 §5).
    for session in [ANN, BOB] {
        let map = ServerPacket::MapChange { facet: plaza.facet };
        assert!(
            packets.contains(&(session, map)),
            "off {session:?}'s screen"
        );
    }
    state.run_tick(0.05).await;
    replays(&state)
}

/// A way out is part of the world: a shard that stops with one open comes back with it, and
/// whoever logged out in the citadel finds it there.
#[tokio::test]
async fn a_restart_keeps_the_way_out() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    enter(&mut state, ann).await?;
    slay(&mut state, ann).await?;
    let ends = way_out(&state).ok_or("a way out")?;
    state.run_tick(0.05).await;

    let mut db = state.db.take().ok_or("a database")?;
    let recovery = db.load_recovery().map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(Some(&mut db), recovery.as_ref(), None).map_err(|e| e.to_string())?;
    let config = ShardConfig {
        creatures: Vec::new(),
        ..state.config.clone()
    };
    drop(state);
    let (tx, mut rx) = mpsc::channel(65_536);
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
    state.log_out_characters();
    for _ in 0..5 {
        state.run_tick(0.05).await;
    }
    assert_eq!(
        way_out(&state),
        Some(ends),
        "the same two ends, as they were"
    );

    run(&mut state, GameCommand::LogIn { mobile: ann })?;
    state.sessions.entry(ANN).or_default().account = Some(ANN.0);
    state.session_to_serial.insert(ANN, ann);
    state.serial_to_session.insert(ann, ANN);
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    assert!(state.items_in_view(&me).contains(&ends.inside));
    let exit_at = lies(&state, ends.inside).ok_or("its end in the citadel")?;
    step_onto(&mut state, ANN, ann, exit_at).await?;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME));
    assert!(shown(&sent(&mut rx), ANN, ends.outside));
    state.run_tick(0.05).await;
    replays(&state)
}

/// A ghost walks out of the citadel like the living, so one death there does not hold the
/// monument until the floor closes.
#[tokio::test]
async fn a_ghost_walks_out_of_the_citadel() -> Result<(), String> {
    let (mut state, _rx, ann, bob, _) = offered().await?;
    enter(&mut state, ann).await?;
    slay(&mut state, ann).await?;
    state.world.kill(ann).map_err(|e| e.to_string())?;
    give_stones(&mut state, bob)?;
    state.hear(bob, "offer").await;
    assert_eq!(open_rift(&state), None, "someone is still in there");
    let ends = way_out(&state).ok_or("a way out")?;
    let exit_at = lies(&state, ends.inside).ok_or("its end in the citadel")?;
    step_onto(&mut state, ANN, ann, exit_at).await?;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME));
    state.hear(bob, "offer").await;
    assert!(open_rift(&state).is_some(), "nobody is left in there");
    Ok(())
}

/// Absorbing the Guardian Essence where it lies takes it too, and sends nobody back.
#[tokio::test]
async fn whoever_absorbs_the_essence_stays_in_the_citadel() -> Result<(), String> {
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
    for _ in 0..5 {
        state.run_tick(0.05).await;
    }
    assert_eq!(stands(&state, ann), Some(to));
    assert!(way_out(&state).is_some());
    Ok(())
}

/// The next offering finds the knights a rift before left alive replaced, not added to.
#[tokio::test]
async fn each_rift_raises_the_citadel_anew() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    enter(&mut state, ann).await?;
    slay(&mut state, ann).await?;
    let ends = way_out(&state).ok_or("a way out")?;
    let exit_at = lies(&state, ends.inside).ok_or("its end in the citadel")?;
    step_onto(&mut state, ANN, ann, exit_at).await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    give_stones(&mut state, ann)?;
    state.hear(ann, "offer").await;
    assert!(open_rift(&state).is_some(), "a second rift in the cycle");
    let risen = state.world.mobiles_in_range(floor, CITADEL, 24);
    assert_eq!(risen.len(), 7, "six knights and the guardian");
    Ok(())
}

/// One of the guardian's kind that no rift raised leaves nothing and closes nothing.
#[tokio::test]
async fn a_namesake_of_the_castellan_is_not_the_guardian() -> Result<(), String> {
    let (mut state, _rx, ann, _, _) = offered().await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let namesake = run(
        &mut state,
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "the Bloody Castellan".to_string(),
            key: Some(RuleKey::of(GUARDIAN)),
            body: 0x0018,
            hue: 0,
            facet: floor,
            at: FLOOR1_HOME,
            home: FLOOR1_HOME,
            range: 0,
            temper: uo_ecsr::Temper::Calm,
            stats: None,
        }),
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
    let stones = give_stones(&mut state, bob)?;
    sent(&mut rx);
    state.hear(bob, "offer").await;
    assert_eq!(open_rift(&state), None);
    assert!(way_out(&state).is_some(), "she can still leave");
    assert_eq!(of_the_citadel(&state, GUARDIAN), None);
    let kept = state.world.item_stack(stones).map(|s| s.amount);
    assert_eq!(kept, Ok(200), "nothing taken");
    assert!(
        sent(&mut rx).iter().any(|(to, _)| *to == BOB),
        "and he hears why"
    );
    Ok(())
}

/// Ann comes back into the game, as her client does. Returns where she stands.
async fn comes_back(
    state: &mut ShardState,
    ann: Serial,
) -> Result<Option<(Facet, Point3D)>, String> {
    let back = run(state, GameCommand::LogIn { mobile: ann }).map(|_| Some(ann));
    state.sessions.entry(ANN).or_default().account = Some(ANN.0);
    state.enter_world(ANN, Ok(back?), 0).await;
    let there = state.world.mobile_snapshot(ann);
    Ok(there.ok().map(|m| (m.facet, m.pos)))
}

/// Whoever logged out in the citadel neither holds the monument for the others nor comes back
/// shut in with the next guardian (issue #309), however it was when it left.
#[tokio::test]
async fn whoever_is_away_when_the_next_rift_opens_comes_back_by_the_monument() -> Result<(), String>
{
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    for left in ["well", "knocked out", "dead"] {
        let (mut state, _rx, ann, bob, _) = offered().await?;
        enter(&mut state, ann).await?;
        slay(&mut state, ann).await?;
        match left {
            "knocked out" => {
                let brute = GameCommand::Creature(CreatureCmd::SpawnCreature {
                    name: "a brute".to_string(),
                    key: Some(RuleKey::of("brute")),
                    body: 0x0190,
                    hue: 0,
                    facet: floor,
                    at: CITADEL,
                    home: CITADEL,
                    range: 0,
                    temper: uo_ecsr::Temper::Calm,
                    stats: None,
                });
                let attacker = run(&mut state, brute)?.ok_or("a brute")?;
                let blow = GameCommand::Combat(CombatCmd::Strike {
                    attacker,
                    defender: ann,
                    damage: 10_000,
                });
                run(&mut state, blow)?;
                assert!(state.world.downed(ann).is_some());
            }
            "dead" => {
                state.world.kill(ann).map_err(|e| e.to_string())?;
            }
            _ => {}
        }
        state.handle_disconnect(ANN).await;
        assert_eq!(stands(&state, ann), Some(CITADEL));
        give_stones(&mut state, bob)?;
        state.hear(bob, "offer").await;
        assert!(open_rift(&state).is_some(), "{left}: she holds nobody up");
        assert!(of_the_citadel(&state, GUARDIAN).is_some());

        let there = comes_back(&mut state, ann).await?;
        assert_eq!(there, Some((floor, FLOOR1_HOME)), "{left}");
        assert_eq!(state.world.downed(ann).is_some(), left == "knocked out");
        assert_eq!(state.world.dead(ann).is_some(), left == "dead");
        state.run_tick(0.05).await;
        replays(&state)?;
    }
    Ok(())
}

/// The offering moves everyone who is away, and with each the pets at its heels, which Bob sees
/// come. A pet told to stay stays, as it does at a portal.
#[tokio::test]
async fn all_who_are_away_go_and_their_pets_with_them() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut state, mut rx, ann, bob, _) = offered().await?;
    let cid = GameCommand::CreateCharacter {
        account: 3,
        slot: 0,
        name: "Cid".to_string(),
        look: None,
    };
    let cid = run(&mut state, cid)?.ok_or("a character")?;
    let below = GameCommand::Teleport {
        mobile: cid,
        facet: floor,
        to: CITADEL,
    };
    run(&mut state, below)?;
    enter(&mut state, ann).await?;
    let mut pets = Vec::new();
    for (tamer, name) in [(ann, "Dusk"), (cid, "Dawn"), (ann, "Stays")] {
        let horse = GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: name.to_string(),
            key: Some(key_of(name)),
            body: 0x00C8,
            hue: 0,
            facet: floor,
            at: CITADEL,
            home: CITADEL,
            range: 0,
            temper: uo_ecsr::Temper::Calm,
            stats: None,
        });
        let creature = run(&mut state, horse)?.ok_or("a horse")?;
        run(
            &mut state,
            GameCommand::Creature(CreatureCmd::Tame { tamer, creature }),
        )?;
        pets.push(creature);
    }
    let stay = GameCommand::Creature(CreatureCmd::OrderPet {
        master: ann,
        pet: pets[2],
        order: uo_ecsr::PetOrder::Stay,
    });
    run(&mut state, stay)?;
    slay(&mut state, ann).await?;
    state.handle_disconnect(ANN).await;
    give_stones(&mut state, bob)?;
    sent(&mut rx);
    state.hear(bob, "offer").await;
    assert!(open_rift(&state).is_some());
    for (who, name) in [
        (ann, "Ann"),
        (cid, "Cid"),
        (pets[0], "Dusk"),
        (pets[1], "Dawn"),
    ] {
        assert_eq!(stands(&state, who), Some(FLOOR1_HOME), "{name}");
    }
    assert_eq!(stands(&state, pets[2]), Some(CITADEL), "Stays");
    let shown: BTreeSet<Serial> = sent(&mut rx)
        .into_iter()
        .filter_map(|(to, packet)| match packet {
            ServerPacket::MobileIncoming { serial, .. } if to == BOB => Some(serial),
            _ => None,
        })
        .collect();
    assert_eq!(shown, BTreeSet::from([pets[0], pets[1]]), "Bob sees them");
    state.run_tick(0.05).await;
    replays(&state)
}

/// Until then she comes back where she left: to the fight while her rift is open, and to its way
/// out once the Castellan fell without her.
#[tokio::test]
async fn whoever_is_away_comes_back_to_its_own_rift() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut state, _rx, ann, bob, _) = offered().await?;
    enter(&mut state, ann).await?;
    state.handle_disconnect(ANN).await;
    give_stones(&mut state, bob)?;
    let rift = open_rift(&state);
    state.hear(bob, "offer").await;
    assert_eq!(open_rift(&state), rift, "one rift at a time");
    let there = comes_back(&mut state, ann).await?;
    assert_eq!(there, Some((floor, CITADEL)));

    state.handle_disconnect(ANN).await;
    slay(&mut state, bob).await?;
    let there = comes_back(&mut state, ann).await?;
    assert_eq!(there, Some((floor, CITADEL)));
    let ends = way_out(&state).ok_or("a way out")?;
    let exit_at = lies(&state, ends.inside).ok_or("its end in the citadel")?;
    step_onto(&mut state, ANN, ann, exit_at).await?;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME));
    Ok(())
}

/// The floor's end takes those who are away too: they come back on the plaza, whether or not
/// the next cycle began.
#[tokio::test]
async fn whoever_is_away_when_the_floor_closes_comes_back_on_the_plaza() -> Result<(), String> {
    for ticks in [1, 3] {
        let (mut state, _rx, ann, _, _) = offered().await?;
        enter(&mut state, ann).await?;
        state.handle_disconnect(ANN).await;
        let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
        state.tick = cycle.floor1_expulsion_tick - 1;
        for _ in 0..ticks {
            state.run_tick(0.05).await;
        }
        let next = state.world.active_cycle().map(|(_, cycle)| cycle.cycle_id);
        assert_eq!(next, (ticks > 1).then_some(cycle.cycle_id + 1));
        let plaza = state.config.labyrinth.ok_or("a plaza")?;
        let there = comes_back(&mut state, ann).await?;
        assert_eq!(there, Some((plaza.facet, plaza.blue_at)));
    }
    Ok(())
}
