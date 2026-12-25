//! The Labyrinth on the shard (RFC-0033 §2.2): a cycle opens by itself on the plaza, a step
//! onto the open Blue portal takes a player to the first floor, and the floor's expulsion
//! brings it back to the Blue portal's tile; the whole run replays with no divergence.

use super::*;
use crate::cavern;
use crate::command::CommandRules;
use crate::config::LabyrinthPlaza;
use crate::floor1::FLOOR1_HOME;
use crate::replay::replay;

#[tokio::test]
async fn a_player_walks_into_the_labyrinth_and_is_cast_back_out() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(65_536);
    let mut config = ShardConfig::default();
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
    let session = SessionId(9);
    state.serial_to_session.insert(ann, session);
    state.session_to_serial.insert(session, ann);
    state.run_tick(0.05).await;
    assert!(
        state.world.active_cycle().is_some(),
        "a cycle opened by itself"
    );

    state
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet,
            to: blue_at,
        })
        .map_err(|e| format!("{e:?}"))?;
    let on_portal = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let (in_view, items) = (
        state.others_in_view(&on_portal),
        state.items_in_view(&on_portal),
    );
    assert!(
        state
            .take_portal(session, ann, &on_portal, &in_view, &items)
            .await,
        "the open Blue portal takes her"
    );
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    assert_eq!(state.world.mobile_snapshot(ann).map(|s| s.facet), Ok(floor));
    state.run_tick(0.05).await;

    let opened = state
        .world
        .active_cycle()
        .map(|(_, c)| c.start_tick)
        .ok_or("cycle")?;
    state.tick = opened + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    let back = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    assert_eq!(
        (back.facet, back.pos),
        (facet, blue_at),
        "cast back to the plaza"
    );
    state.run_tick(0.05).await;
    assert!(
        state.world.active_cycle().is_some(),
        "the next cycle opened"
    );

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

pub(super) const ANN: SessionId = SessionId(1);
pub(super) const BOB: SessionId = SessionId(2);

/// Ann and Bob, explorers with a session, on a shard that plays the plaza: its first cycle is
/// open, with the Blue portal three tiles east of where they stand.
pub(super) async fn plaza()
-> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(65_536);
    let mut config = ShardConfig::default();
    let (facet, at) = config.spawn;
    config.explorers = true;
    config.labyrinth = Some(LabyrinthPlaza {
        facet,
        blue_at: Point3D::new(at.x + 3, at.y, at.z),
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
    let ann = enters(&mut state, ANN, "Ann")?;
    let bob = enters(&mut state, BOB, "Bob")?;
    state.run_tick(0.05).await;
    Ok((state, rx, ann, bob))
}

/// `name`, an explorer, comes into the game on `session`, whose number is its account's too.
pub(super) fn enters(
    state: &mut ShardState,
    session: SessionId,
    name: &str,
) -> Result<Serial, String> {
    let account = session.0;
    let create = GameCommand::CreateCharacter {
        account,
        slot: 0,
        name: name.to_string(),
        look: None,
    };
    let serial = run(state, create)?.ok_or("a character")?;
    run(state, GameCommand::LogIn { mobile: serial })?;
    state.enlist_explorer(serial);
    state.sessions.entry(session).or_default().account = Some(account);
    state.session_to_serial.insert(session, serial);
    state.serial_to_session.insert(serial, session);
    Ok(serial)
}

pub(super) fn run(state: &mut ShardState, command: GameCommand) -> Result<Option<Serial>, String> {
    let what = format!("{command:?}");
    let done = state.apply_command(command);
    done.map_err(|e| format!("{what}: {e:?}"))
}

fn portal(state: &ShardState, kind: uo_ecsr::PortalKind) -> Result<Serial, String> {
    let gates = state.world.portal_gates();
    let gate = gates.into_iter().find(|(_, gate)| gate.kind == kind);
    gate.map(|(serial, _)| serial)
        .ok_or_else(|| format!("no {kind:?} portal"))
}

/// Takes both through the Blue portal, side by side on the first floor.
pub(super) fn both_below(state: &mut ShardState, ann: Serial, bob: Serial) -> Result<(), String> {
    let blue = portal(state, uo_ecsr::PortalKind::Blue)?;
    for (mobile, dx) in [(ann, 0), (bob, 1)] {
        run(
            state,
            GameCommand::EnterPortal {
                mobile,
                portal: blue,
                dest_pos: Point3D::new(FLOOR1_HOME.x + dx, FLOOR1_HOME.y, FLOOR1_HOME.z),
            },
        )?;
    }
    Ok(())
}

/// Runs the tick on which the first floor expels everyone.
pub(super) async fn expel(state: &mut ShardState) -> Result<(), String> {
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.tick = cycle.start_tick + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    Ok(())
}

pub(super) fn sent(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<(SessionId, ServerPacket)> {
    let mut packets = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send { session, packet } = command {
            packets.push((session, packet));
        }
    }
    packets
}

/// Whoever is cast back lands on the Blue portal's tile, where the next cycle's portal opens:
/// turning around there is no step into it.
#[tokio::test]
async fn turning_on_a_portal_does_not_take_it() -> Result<(), String> {
    let (mut state, _rx, ann, _) = plaza().await?;
    let (facet, at) = state.config.spawn;
    let blue_at = Point3D::new(at.x + 3, at.y, at.z);
    let place = |state: &ShardState| {
        let seen = state.world.mobile_snapshot(ann);
        seen.map(|s| (s.facet, s.pos)).map_err(|e| e.to_string())
    };
    run(
        &mut state,
        GameCommand::Teleport {
            mobile: ann,
            facet,
            to: blue_at,
        },
    )?;
    let facing = state.world.mobile_snapshot(ann).map(|s| s.direction);
    let turn = if facing == Ok(Direction::West) {
        Direction::North
    } else {
        Direction::West
    };
    state.handle_move_request(ANN, turn, false, 0).await;
    assert_eq!(place(&state)?, (facet, blue_at), "she only turned");
    let back = if turn == Direction::West {
        Direction::East
    } else {
        Direction::South
    };
    for (sequence, direction) in [(1, turn), (2, back), (3, back)] {
        state
            .handle_move_request(ANN, direction, false, sequence)
            .await;
    }
    assert_eq!(Some(place(&state)?.0), uo_ecsr::floor_facet(1), "a step in");
    Ok(())
}

/// A fight, and whatever was being cast in it, ends with the floor: Rafdonia's law would weigh
/// the next blow on the plaza (RFC-0033 Invariant 5).
#[tokio::test]
async fn the_expulsion_ends_the_fights_of_the_floor() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    for (mobile, target) in [(ann, bob), (bob, ann)] {
        run(
            &mut state,
            GameCommand::SetWarMode {
                mobile,
                war_mode: true,
            },
        )?;
        run(
            &mut state,
            GameCommand::Attack {
                mobile,
                target: Some(target),
            },
        )?;
    }
    assert_eq!(state.world.combatants().len(), 2);
    let _ = sent(&mut rx);
    expel(&mut state).await?;
    assert_eq!(state.world.combatants(), []);
    let told = sent(&mut rx).into_iter().filter_map(|(session, packet)| {
        let ServerPacket::ChangeCombatant { combatant } = packet else {
            return None;
        };
        Some((session, combatant))
    });
    let told: Vec<_> = told.collect();
    let none = Serial::ZERO;
    assert_eq!(told, [(ANN, none), (BOB, none)], "their clients too");
    for _ in 0..100 {
        state.run_tick(0.05).await;
    }
    for fighter in [ann, bob] {
        assert!(!state.law.is_criminal(fighter, state.tick));
    }
    Ok(())
}

/// The map change wipes the client, so two who were in view of each other below must be shown
/// to each other again above.
#[tokio::test]
async fn those_expelled_together_see_each_other_on_the_plaza() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    state.run_tick(0.05).await;
    sent(&mut rx);
    expel(&mut state).await?;
    let packets = sent(&mut rx);
    for (session, other) in [(ANN, bob), (BOB, ann)] {
        let mine: Vec<_> = packets.iter().filter(|(to, _)| *to == session).collect();
        let changed = mine
            .iter()
            .position(|(_, p)| matches!(p, ServerPacket::MapChange { .. }))
            .ok_or("a map change")?;
        assert!(
            mine[changed..].iter().any(
                |(_, p)| matches!(p, ServerPacket::MobileIncoming { serial, .. } if *serial == other)
            ),
            "{session:?} is shown the other after its map changed"
        );
    }
    Ok(())
}

/// Whoever is on the plaza sees the portals come with a cycle and go with it.
#[tokio::test]
async fn the_plaza_sees_its_portals_come_and_go() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let gates = |state: &ShardState| -> Result<[Serial; 2], String> {
        Ok([
            portal(state, uo_ecsr::PortalKind::Blue)?,
            portal(state, uo_ecsr::PortalKind::Red)?,
        ])
    };
    let shown = |packets: &[(SessionId, ServerPacket)], gate: Serial| {
        packets
            .iter()
            .filter(
                |(_, p)| matches!(p, ServerPacket::WorldItem { item, .. } if item.serial == gate),
            )
            .count()
    };
    let old = gates(&state)?;
    let packets = sent(&mut rx);
    for gate in old {
        assert_eq!(shown(&packets, gate), 2, "both see {gate} open");
    }
    expel(&mut state).await?;
    let packets = sent(&mut rx);
    for gate in old {
        let removed = packets
            .iter()
            .filter(|(_, p)| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == gate))
            .count();
        assert_eq!(removed, 2, "both see {gate} go");
    }
    state.run_tick(0.05).await;
    let packets = sent(&mut rx);
    for gate in gates(&state)? {
        assert_eq!(shown(&packets, gate), 2, "both see the next, {gate}");
    }
    Ok(())
}

/// The Labyrinth's facets are Britannia's by number only: none of its ways out stands there
/// (RFC-0045 §5).
#[tokio::test]
async fn britannias_gates_and_teleporters_do_not_work_with_the_labyrinth() -> Result<(), String> {
    let (mut state, _rx, ann, _) = plaza().await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let gate = crate::moongates::in_range(floor, FLOOR1_HOME, u16::MAX)
        .next()
        .ok_or("a gate of Trammel's")?;
    let (_, gate_at) = gate.place().ok_or("a place")?;
    let teleporter = crate::teleporters::TELEPORTERS
        .iter()
        .find(|t| t.facet == floor)
        .ok_or("a teleporter of Trammel's")?;
    for at in [gate_at, teleporter.at] {
        // One step west of it, facing it.
        run(
            &mut state,
            GameCommand::Teleport {
                mobile: ann,
                facet: floor,
                to: Point3D::new(at.x - 1, at.y, at.z),
            },
        )?;
        let seen = state
            .world
            .mobile_snapshot(ann)
            .map_err(|e| e.to_string())?;
        assert!(!state.items_in_view(&seen).contains(&gate.serial()));
        for _ in 0..2 {
            let sequence = state.sessions[&ANN].expected_move_seq.raw();
            let here = state.world.mobile_snapshot(ann).map(|s| s.pos);
            if here != Ok(at) {
                state
                    .handle_move_request(ANN, Direction::East, false, sequence)
                    .await;
            }
        }
        let now = state
            .world
            .mobile_snapshot(ann)
            .map_err(|e| e.to_string())?;
        assert_eq!((now.facet, now.pos), (floor, at), "she stands on it");
        assert_eq!(state.sessions[&ANN].moongate, None, "no list opened");
    }
    Ok(())
}

/// Nor do its doors, on the island or on the first floor, nor the tunes of its towns.
#[tokio::test]
async fn britannias_doors_and_towns_are_not_there_with_the_labyrinth() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    for facet in [Facet::Felucca, Facet::Trammel] {
        let mut doors = crate::doors::DOORS.iter().enumerate();
        let (door, stands) = doors.find(|(_, d)| d.facet == facet).ok_or("a door")?;
        let by = GameCommand::Teleport {
            mobile: ann,
            facet,
            to: Point3D::new(stands.at.x, stands.at.y + 1, stands.at.z),
        };
        run(&mut state, by)?;
        let me = state.world.mobile_snapshot(ann);
        let me = me.map_err(|e| e.to_string())?;
        let serial = crate::doors::serial_of(door);
        sent(&mut rx);
        state.use_door(ANN, door).await;
        assert!(!state.items_in_view(&me).contains(&serial), "{facet:?}");
        assert!(!state.doors.is_open(door) && sent(&mut rx).is_empty());

        // The same places in Britannia have both.
        let ocllo = Point3D::new(3650, 2500, 0);
        assert!(state.region(facet, ocllo).is_none());
        let labyrinth = state.config.labyrinth.take();
        assert!(state.items_in_view(&me).contains(&serial), "{facet:?}");
        assert_eq!(state.region(facet, ocllo).map(|r| r.name), Some("Ocllo"));
        state.config.labyrinth = labyrinth;
    }
    Ok(())
}

/// How many tiles [`ShardState::arrival`] may draw within `spread` of `home`, and those of them
/// with no way to `home`.
pub(super) fn arrivals(
    terrain: &uo_data::ClientData,
    floor: Facet,
    home: Point3D,
    spread: u16,
) -> Result<(usize, Vec<Point3D>), String> {
    let (mut drawn, mut stuck) = (0, Vec::new());
    for x in home.x - spread..=home.x + spread {
        for y in home.y - spread..=home.y + spread {
            let ground = terrain.walk_height(floor, x, y, home.z);
            let Some(z) = ground.map_err(|e| e.to_string())? else {
                continue;
            };
            drawn += 1;
            let at = Point3D::new(x, y, z);
            let path = terrain.find_path(floor, at, home, 400);
            if path.map_err(|e| e.to_string())?.is_none() {
                stuck.push(at);
            }
        }
    }
    Ok((drawn, stuck))
}

/// Nobody arrives on a piece of a barrier: not where a party lands, though its tile is drawn, nor
/// around it, though one could walk off from the edge of a fall.
#[tokio::test]
async fn nobody_arrives_on_a_barrier() -> Result<(), String> {
    use crate::portals::ARRIVAL_SPREAD;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut state, _rx, ann, _) = plaza().await?;
    state.config.terrain = Some(floor_lands()?.swap_remove(0));
    assert!(state.ensure_builtin_type("FallenRock"));
    for leader in 0..20 {
        let leader = Serial::new(leader);
        run(&mut state, GameCommand::ClearFloor { facet: floor })?;
        let drawn = state.landing(7, leader);
        // A row of rock over where the party would land, each piece with open floor beside it.
        let row = (drawn.y - 4..=drawn.y + 4).map(|y| (Point3D::new(drawn.x, y, drawn.z), 0x134F));
        let raise = GameCommand::RaiseBarrier {
            item_type: "FallenRock".to_string(),
            facet: floor,
            tiles: row.collect(),
        };
        run(&mut state, raise)?;
        let landing = state.landing(7, leader);
        assert_ne!(landing, drawn);
        assert!(
            state
                .world
                .barrier_at(floor, landing.x, landing.y)
                .is_none()
        );
        for tick in 0..20 {
            state.tick = tick;
            let beside = Point3D::new(drawn.x + 1, drawn.y, drawn.z);
            let at = state.arrival(ann, floor, beside, ARRIVAL_SPREAD);
            assert!(
                state.world.barrier_at(floor, at.x, at.y).is_none(),
                "{at:?}"
            );
        }
    }
    Ok(())
}

/// Wherever a portal of the plaza leads, companions can walk to each other and none is by a nest
/// (RFC-0045 §3, #257). Tunnels, where the next one may be a few tiles away, and chambers are
/// tried alike.
#[tokio::test]
async fn every_arrival_on_the_first_floor_can_be_left() -> Result<(), String> {
    use crate::portals::ARRIVAL_SPREAD;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let plan = cavern::plan().map_err(|e| e.to_string())?;
    let (mut state, _rx, ann, bob) = plaza().await?;
    for (terrain, seed) in floor_lands()?.into_iter().zip(FLOOR_SEEDS) {
        state.config.terrain = Some(Arc::clone(&terrain));
        super::rubble::raise_falls(&mut state, seed)?;
        let barriers = state.world.barriers(floor);
        let mut tried = [0; 2];
        for leader in 0..200 {
            let landing = state.landing(7, Serial::new(leader));
            assert_ne!(landing, FLOOR1_HOME, "no tile found for {leader}");
            let mut spaces = plan.spaces.values();
            let tunnel = !spaces.any(|space| {
                (space.x..space.x + space.width).contains(&landing.x)
                    && (space.y..space.y + space.height).contains(&landing.y)
            });
            let tried = &mut tried[usize::from(tunnel)];
            *tried += 1;
            if *tried > 6 {
                continue;
            }
            let way = |from, to, nodes| {
                let barred = |x, y| barriers.contains(&(x, y));
                let path = terrain.find_path_around(floor, from, to, nodes, barred);
                path.map(|way| way.is_some()).map_err(|e| e.to_string())
            };
            for tick in 0..4 {
                state.tick = tick;
                let [hers, his] =
                    [ann, bob].map(|who| state.arrival(who, floor, landing, ARRIVAL_SPREAD));
                for at in [hers, his] {
                    assert!(!barriers.contains(&(at.x, at.y)), "on a rock at {at:?}");
                    assert!(at.chebyshev_distance(landing) <= ARRIVAL_SPREAD);
                    assert!(
                        !cavern::by_a_nest(at.x, at.y, cavern::CLEAR_OF_NESTS),
                        "{at:?}"
                    );
                }
                assert!(way(hers, his, 800)?, "from {hers:?} to {his:?}");
            }
        }
        assert!(tried.iter().all(|&tried| tried >= 20), "{tried:?}");
    }
    Ok(())
}

/// No arrival is cut off from the middle of the floor: every tile one can walk to from there is
/// walked.
#[tokio::test]
#[ignore = "walks half a million tiles; run with --release"]
async fn no_arrival_on_the_first_floor_is_cut_off() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut state, _rx, _, _) = plaza().await?;
    for (terrain, seed) in floor_lands()?.into_iter().zip(FLOOR_SEEDS) {
        super::rubble::raise_falls(&mut state, seed)?;
        let barriers = state.world.barriers(floor);
        let mut walked = std::collections::BTreeSet::from([(FLOOR1_HOME.x, FLOOR1_HOME.y)]);
        let mut ends = vec![FLOOR1_HOME];
        while let Some(from) = ends.pop() {
            for way in [
                Direction::North,
                Direction::East,
                Direction::South,
                Direction::West,
            ] {
                let step = terrain.resolve_step(floor, from, way);
                if let uo_data::StepOutcome::Stepped { position, .. } =
                    step.map_err(|e| e.to_string())?
                    && !barriers.contains(&(position.x, position.y))
                    && walked.insert((position.x, position.y))
                {
                    ends.push(position);
                }
            }
        }
        state.config.terrain = Some(terrain);
        for leader in 0..5_000 {
            let at = state.landing(7, Serial::new(leader));
            assert!(walked.contains(&(at.x, at.y)), "{at:?} is cut off");
        }
    }
    Ok(())
}

/// Companions arrive together, whichever portal and minute each goes in at; whoever is alone
/// has a draw of its own, and over the cycles comes to every quarter of the floor (RFC-0045 §3).
#[tokio::test]
async fn a_party_arrives_together_and_the_others_anywhere() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = plaza().await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let mut apart = 0;
    let mut quarters = std::collections::BTreeSet::new();
    for cycle in 0..24 {
        if cycle == 16 {
            rescue::joins(&mut state, ann, BOB, bob).await;
        }
        let mut stood = Vec::new();
        for (session, who, portal) in [
            (ANN, ann, state.config.labyrinth.ok_or("a plaza")?.blue_at),
            (BOB, bob, state.config.labyrinth.ok_or("a plaza")?.red_at),
        ] {
            let (_, now) = state.world.active_cycle().ok_or("a cycle")?;
            if who == bob {
                // The Red portal opens fifty minutes in.
                state.tick = now.start_tick + 61_000;
                state.run_tick(0.05).await;
            }
            let to_portal = GameCommand::Teleport {
                mobile: who,
                facet: state.config.spawn.0,
                to: portal,
            };
            run(&mut state, to_portal)?;
            let me = state.world.mobile_snapshot(who);
            let me = me.map_err(|e| e.to_string())?;
            let (seen, items) = (state.others_in_view(&me), state.items_in_view(&me));
            assert!(state.take_portal(session, who, &me, &seen, &items).await);
            let below = state.world.mobile_snapshot(who);
            let below = below.map_err(|e| e.to_string())?;
            assert_eq!(below.facet, floor);
            quarters.insert((below.pos.x > FLOOR1_HOME.x, below.pos.y > FLOOR1_HOME.y));
            stood.push(below.pos);
        }
        let between = stood[0].chebyshev_distance(stood[1]);
        if cycle >= 16 {
            assert!(between <= 16, "companions {between} tiles apart");
        } else if between > 16 {
            apart += 1;
        }
        expel(&mut state).await?;
        state.run_tick(0.05).await;
    }
    assert!(apart > 8, "strangers fell apart in {apart} cycles of 16");
    assert_eq!(quarters.len(), 4, "every quarter of the floor");
    Ok(())
}

/// The monument and its rift can be walked to from the floor's home; the citadel has ground for
/// its creatures, its visitors and its way out, and none of it leads to the cavern.
#[test]
fn the_citadel_can_be_walked_but_not_left() -> Result<(), String> {
    use crate::rift::{CITADEL, CITADEL_SPREAD, EXITS, MONUMENT_AT, RIFT_AT};
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    for terrain in floor_lands()? {
        let way = |from: Point3D, to: Point3D| {
            let path = terrain.find_path(floor, from, to, 20_000);
            path.map(|way| way.is_some()).map_err(|e| e.to_string())
        };
        for to in [MONUMENT_AT, RIFT_AT] {
            assert!(way(FLOOR1_HOME, to)?, "a way to {to:?}");
        }
        for at in [CITADEL, EXITS[0], EXITS[1]] {
            let ground = terrain.walk_height(floor, at.x, at.y, at.z);
            assert_eq!(ground.map_err(|e| e.to_string())?, Some(at.z), "{at:?}");
            assert!(way(CITADEL, at)?, "a way to {at:?}");
        }
        assert!(!way(CITADEL, FLOOR1_HOME)?, "out of the citadel on foot");
        let (standable, stuck) = arrivals(&terrain, floor, CITADEL, CITADEL_SPREAD)?;
        assert_eq!(stuck, [], "of {standable} tiles, these cannot be left");
        assert_eq!(standable, usize::from(2 * CITADEL_SPREAD + 1).pow(2));
    }
    Ok(())
}

/// A post four tiles or less from where `plaza` puts the players.
fn keeper(state: &ShardState, name: &str, role: NpcRole, dy: u16) -> NpcSpawn {
    let (facet, at) = state.config.spawn;
    NpcSpawn {
        name: name.to_string(),
        role: Some(role),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: Point3D::new(at.x, at.y + dy, at.z),
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }
}

/// `mobile`, `cycles` cycles into its residence and with `charges` left, as a logged fact
/// would set it.
pub(super) fn progress(
    state: &mut ShardState,
    mobile: Serial,
    set: impl FnOnce(&mut uo_ecsr::ExplorerProgress),
) -> Result<(), String> {
    let mut progress = state
        .world
        .explorer_progress(mobile)
        .map_err(|e| e.to_string())?;
    set(&mut progress);
    state
        .world
        .apply_fact(&Fact::SetComponent {
            serial: mobile,
            component: SnapshotComponent::ExplorerProgress(progress),
        })
        .map_err(|e| e.to_string())
}

/// Going through the plaza's portal is what counts a residence cycle: the one that ends the
/// year brings the Crown's assessment.
#[tokio::test]
async fn the_portal_that_ends_a_year_brings_the_tax() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let (facet, at) = state.config.spawn;
    for (mobile, cycles) in [
        (ann, crate::taxes::YEAR_CYCLES - 1),
        (bob, crate::taxes::YEAR_CYCLES - 2),
    ] {
        progress(&mut state, mobile, |p| p.cycles_entered = cycles)?;
    }
    for (session, mobile) in [(ANN, ann), (BOB, bob)] {
        run(
            &mut state,
            GameCommand::Teleport {
                mobile,
                facet,
                to: Point3D::new(at.x + 2, at.y, at.z),
            },
        )?;
        for sequence in 0..2 {
            state
                .handle_move_request(session, Direction::East, false, sequence)
                .await;
        }
        let now = state.world.mobile_snapshot(mobile);
        assert_eq!(now.ok().map(|s| s.facet), uo_ecsr::floor_facet(1));
    }
    let crown = state.crown().ok_or("the Crown")?;
    let owes = |mobile| state.world.owes(mobile, crown).ok().flatten();
    assert_eq!(owes(ann), Some(crate::taxes::ANNUAL_TAX));
    assert_eq!(owes(bob), None, "one cycle short of a year");
    let told: Vec<SessionId> = sent(&mut rx)
        .into_iter()
        .filter(|(_, packet)| {
            matches!(packet, ServerPacket::UnicodeMessage { text, .. }
                if text.starts_with("A year in Rafdonia has passed."))
        })
        .map(|(session, _)| session)
        .collect();
    assert_eq!(told, [ANN]);
    Ok(())
}

/// Magic stones paid to the temple or the Crown leave the open backpack of who paid: a pile
/// taken whole goes, and one taken in part shows what is left.
#[tokio::test]
async fn stones_paid_leave_the_payers_screen() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    state.config.npcs = vec![
        keeper(&state, "Pia", NpcRole::Priest, 2),
        keeper(&state, "Odo", NpcRole::TaxCollector, 3),
    ];
    for _ in 0..=crate::creatures::SPAWN_PERIOD {
        state.run_tick(0.05).await;
    }
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("a backpack")?;
    state
        .sessions
        .entry(ANN)
        .or_default()
        .open_containers
        .insert(pack);
    assert!(state.ensure_builtin_type(crate::floor1::MAGIC_STONE));
    let crown = state.crown().ok_or("the Crown")?;
    run(
        &mut state,
        GameCommand::AssessAnnualTax {
            polity: crown,
            resident: ann,
            amount: 100,
        },
    )?;
    progress(&mut state, ann, |p| p.knockout_charges = 0)?;
    for word in ["recover", "pay tax"] {
        let mut piles = Vec::new();
        for (units, x) in [(60, 50), (50, 90)] {
            let pile = run(
                &mut state,
                GameCommand::SpawnItemIn {
                    item_type: crate::floor1::MAGIC_STONE.to_string(),
                    container: pack,
                    at: Point3D::new(x, 80, 0),
                    amount: units,
                    hue: None,
                },
            )?;
            piles.push(pile.ok_or("a pile")?);
        }
        sent(&mut rx);
        match word {
            "recover" => state.hear_priest(ann, word).await,
            _ => state.hear_collector(ann, word).await,
        }
        assert!(!state.world.contains(piles[0]), "{word}: 100 of 110 paid");
        let shown = sent(&mut rx);
        assert!(
            shown.contains(&(ANN, ServerPacket::RemoveEntity { serial: piles[0] })),
            "{word}: the pile taken whole is still shown"
        );
        let left = shown.iter().find_map(|(session, packet)| match packet {
            ServerPacket::ContainerItem { item, .. }
                if *session == ANN && item.serial == piles[1] =>
            {
                Some(item.amount)
            }
            _ => None,
        });
        assert_eq!(left, Some(10), "{word}: the units left of the other pile");
        for _ in 0..10 {
            run(
                &mut state,
                GameCommand::ConsumeItem {
                    mobile: ann,
                    item: piles[1],
                },
            )?;
        }
    }
    Ok(())
}

/// The curve lays an essence beside whoever killed for it, who sees it lie there.
#[tokio::test]
async fn an_essence_a_kill_leaves_is_shown() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    for _ in 0..600 {
        let goblin = run(
            &mut state,
            GameCommand::SpawnCreature {
                name: "a goblin".to_string(),
                body: 0x0004,
                hue: 0,
                facet: floor,
                at: FLOOR1_HOME,
                home: FLOOR1_HOME,
                range: 0,
                temper: uo_ecsr::Temper::Calm,
                stats: None,
            },
        )?
        .ok_or("a goblin")?;
        let fallen = state.world.mobile_snapshot(goblin);
        let fallen = fallen.map_err(|e| e.to_string())?;
        let strike = GameCommand::Strike {
            attacker: ann,
            defender: goblin,
            damage: 10_000,
        };
        let corpse = run(&mut state, strike)?.ok_or("a corpse")?;
        sent(&mut rx);
        state.floor_kill(&[ann], &fallen, corpse).await;
        let Some(&(essence, _)) = state.world.essence_drops().first() else {
            continue;
        };
        assert!(sent(&mut rx).iter().any(|(to, packet)| *to == ANN
            && matches!(packet, ServerPacket::WorldItem { item, .. } if item.serial == essence)));
        return Ok(());
    }
    Err("no essence in 600 kills".to_string())
}

/// A pet that follows its master goes down the Blue portal with it and comes back with the
/// floor's expulsion (RFC-0033, Phase 2); one told to stay keeps to the plaza.
#[tokio::test]
async fn following_pets_go_through_the_portal_and_come_back() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(65_536);
    let mut config = ShardConfig::default();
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
    let session = SessionId(9);
    state.serial_to_session.insert(ann, session);
    state.session_to_serial.insert(session, ann);
    state.run_tick(0.05).await;
    let animal = |state: &mut ShardState, name: &str, dx: u16| {
        state
            .apply_command(GameCommand::SpawnCreature {
                name: name.to_string(),
                body: 0x00C8,
                hue: 0,
                facet,
                at: Point3D::new(blue_at.x + dx, blue_at.y, blue_at.z),
                home: Point3D::new(blue_at.x + dx, blue_at.y, blue_at.z),
                range: 0,
                temper: Temper::Calm,
                stats: None,
            })
            .map_err(|e| format!("{e:?}"))?
            .ok_or_else(|| format!("no {name}"))
    };
    let (dusk, stays) = (
        animal(&mut state, "Dusk", 1)?,
        animal(&mut state, "Stays", 2)?,
    );
    for pet in [dusk, stays] {
        state
            .apply_command(GameCommand::Tame {
                tamer: ann,
                creature: pet,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    state
        .apply_command(GameCommand::OrderPet {
            master: ann,
            pet: stays,
            order: uo_ecsr::PetOrder::Stay,
        })
        .map_err(|e| format!("{e:?}"))?;
    state
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet,
            to: blue_at,
        })
        .map_err(|e| format!("{e:?}"))?;
    let foe = GameCommand::Attack {
        mobile: dusk,
        target: Some(stays),
    };
    run(&mut state, foe)?;
    let on_portal = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let (in_view, items) = (
        state.others_in_view(&on_portal),
        state.items_in_view(&on_portal),
    );
    assert!(
        state
            .take_portal(session, ann, &on_portal, &in_view, &items)
            .await
    );
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let place = |state: &ShardState, mobile| {
        state
            .world
            .mobile_snapshot(mobile)
            .map(|s| (s.facet, s.pos))
            .map_err(|e| e.to_string())
    };
    let down = place(&state, ann)?;
    assert_eq!(down.0, floor);
    assert_eq!(place(&state, dusk)?, down, "Dusk went down with Ann");
    assert_eq!(state.world.combatant(dusk), None, "and left its foe there");
    assert_eq!(
        place(&state, stays)?.0,
        facet,
        "the pet told to stay stayed"
    );

    let opened = state
        .world
        .active_cycle()
        .map(|(_, c)| c.start_tick)
        .ok_or("cycle")?;
    state.tick = opened + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    state.run_tick(0.05).await;
    let back = place(&state, ann)?;
    assert_eq!(back, (facet, blue_at), "cast back to the plaza");
    assert_eq!(place(&state, dusk)?, back, "and Dusk with her");
    Ok(())
}

/// A calm horse of `master`'s at `at` on `facet`, told to stay there.
pub(super) fn pet_left_at(
    state: &mut ShardState,
    master: Serial,
    facet: Facet,
    at: Point3D,
) -> Result<Serial, String> {
    let horse = GameCommand::SpawnCreature {
        name: "a horse".to_string(),
        body: 0x00C8,
        hue: 0,
        facet,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    };
    let creature = run(state, horse)?.ok_or("a horse")?;
    let tamer = master;
    run(state, GameCommand::Tame { tamer, creature })?;
    let stay = GameCommand::OrderPet {
        master,
        pet: creature,
        order: uo_ecsr::PetOrder::Stay,
    };
    run(state, stay)?;
    Ok(creature)
}

/// A floor that closes keeps no pet: neither one told to stay far from its master, who is cast
/// out without it, nor one whose master is not in play.
#[tokio::test]
async fn a_closing_floor_casts_out_the_pets_left_on_it() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let far = |dx| Point3D::new(FLOOR1_HOME.x + dx, FLOOR1_HOME.y, FLOOR1_HOME.z);
    let anns = pet_left_at(&mut state, ann, floor, far(30))?;
    let bobs = pet_left_at(&mut state, bob, floor, far(31))?;
    for (mobile, target) in [(anns, bobs), (bobs, anns)] {
        let target = Some(target);
        run(&mut state, GameCommand::Attack { mobile, target })?;
    }
    state.handle_disconnect(BOB).await;
    expel(&mut state).await?;
    let plaza = state.config.labyrinth.ok_or("a plaza")?;
    for pet in [anns, bobs] {
        let now = state.world.entity_placement(pet);
        assert_eq!(now, Some((plaza.facet, plaza.blue_at)));
    }
    assert_eq!(state.world.controlled_by(anns), Some(ann));
    assert_eq!(state.world.combatants(), [], "their fight stays below");
    Ok(())
}

/// The portals of the plaza take each explorer once a cycle, and say so to one who tries again.
#[tokio::test]
async fn a_portal_says_why_it_takes_nobody_twice() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    let plaza = state.config.labyrinth.ok_or("a plaza")?;
    let back = GameCommand::Teleport {
        mobile: ann,
        facet: plaza.facet,
        to: plaza.blue_at,
    };
    run(&mut state, back)?;
    let _ = sent(&mut rx);
    let here = state.world.mobile_snapshot(ann);
    let here = here.map_err(|e| e.to_string())?;
    let (in_view, items) = (state.others_in_view(&here), state.items_in_view(&here));
    assert!(!state.take_portal(ANN, ann, &here, &in_view, &items).await);
    let told: Vec<String> = sent(&mut rx)
        .into_iter()
        .filter_map(|(_, packet)| match packet {
            ServerPacket::UnicodeMessage { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(told, ["The Labyrinth lets nobody in twice in one cycle."]);
    Ok(())
}
