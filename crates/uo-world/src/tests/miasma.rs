//! The witch's miasma dimming a player's view on Rafdonia (RFC-0033 §1), and telling the
//! clients that can draw its grey (RFC-0017 §3).

use std::path::Path;

use uo_data::{BlockPos, RafdoniaTerrain};
use uo_ecsr::PhysicalAction;

use super::*;
use crate::alchemy::MIASMA_ANTIDOTE_DURATION_TICKS;
use crate::miasma::{MIASMA_GREY_THRESHOLD, MIASMA_LIGHT};
use crate::replay::replay_op_log_from;
use crate::sky::{DAY_LIGHT, LIGHT_CHECK_TICKS};
use crate::state::SessionState;

/// The first grey cell east of the island's centre, on the centre's row of cells: the tile
/// just west of it is clear, the cell itself is grey.
fn edge_of_the_grey(island: &RafdoniaTerrain) -> Result<Point3D, String> {
    let (ox, oy) = island.origin();
    let side = uo_data::rafdonia::ISLAND_SIDE / 2;
    let row = (oy + side) / 8;
    let first = (ox + side) / 8;
    (first..(ox + 2 * side) / 8)
        .find(|&bx| {
            island.cell_miasma(BlockPos::new(bx, row)) >= MIASMA_GREY_THRESHOLD
                && island.cell_miasma(BlockPos::new(bx - 1, row)) < MIASMA_GREY_THRESHOLD
        })
        .map(|bx| Point3D::new(bx * 8, row * 8 + 4, 0))
        .ok_or_else(|| "no grey cell east of the centre".to_string())
}

/// A config that runs the island over a flat world (no client data, so every step is kept and
/// only the miasma counts), with a grey tile and the clear one just west of it.
fn on_the_island() -> Result<(ShardConfig, Point3D, Point3D), String> {
    let (width, height) = Facet::Felucca.dimensions();
    let island = Arc::new(RafdoniaTerrain::new(0x5EED, width, height).map_err(|e| e.to_string())?);
    let grey = edge_of_the_grey(&island)?;
    let clear = Point3D::new(grey.x - 1, grey.y, 0);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.rafdonia = Some(island);
    Ok((cfg, grey, clear))
}

/// Logs a guest in up to asking for its character, announcing `bits` as the shard client does,
/// and checks the shard's answer to them.
async fn ask_to_enter(
    addr: SocketAddr,
    bits: Option<Capabilities>,
) -> Result<(GameReader, ClientPacket), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, _) = game_login_announcing(addr, "Wanderer", "pw", ver, bits).await?;
    if let Some(announced) = bits {
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::CapabilitiesAccepted {
                accepted: announced
            },
            "the shard uses every bit these tests announce"
        );
    }
    let enter = ClientPacket::LoginCharacter {
        name: "Wanderer".to_string(),
        client_flags: 0,
        slot: 0,
        client_ip: 0x7F00_0001,
    };
    Ok((reader, enter))
}

/// The lights and the grey a client was sent, in order.
fn seen(packets: &[ServerPacket]) -> Vec<(&'static str, u8)> {
    packets
        .iter()
        .filter_map(|packet| match packet {
            ServerPacket::GlobalLight { level } => Some(("global", *level)),
            ServerPacket::PersonalLight { level, .. } => Some(("personal", *level)),
            ServerPacket::MiasmaGrey { grey } => Some(("grey", u8::from(*grey))),
            _ => None,
        })
        .collect()
}

/// A player stepping into a grey cell sees the light drop to the miasma's and its personal
/// light put back to 0; stepping out, the day comes back. A client that negotiated the bit is
/// also told of the grey both times, and any other client never is.
#[tokio::test]
async fn walking_into_the_grey_dims_the_light_and_out_restores_it() -> Result<(), String> {
    let (mut cfg, _, clear) = on_the_island()?;
    cfg.spawn = (Facet::Felucca, clear);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let vanilla = vec![
        ("personal", 0),
        ("global", MIASMA_LIGHT),
        ("global", DAY_LIGHT),
    ];
    let told = vec![
        ("personal", 0),
        ("grey", 1),
        ("global", MIASMA_LIGHT),
        ("grey", 0),
        ("global", DAY_LIGHT),
    ];
    for (bits, expected) in [
        (None, vanilla.clone()),
        (Some(Capabilities::BODY_SCALE), vanilla),
        (Some(Capabilities::MIASMA_GREY), told),
    ] {
        let (mut reader, enter) = ask_to_enter(shard.local_addr, bits).await?;
        send(&mut reader, &enter).await?;
        // `read_entry` refuses a packet it does not know, so none about the grey came here.
        let entry = read_entry(&mut reader).await?;
        assert_eq!(entry.light, Some(DAY_LIGHT), "clear air at 8 AM");

        // Turn east, step into the grey; turn west, step back out.
        for (sequence, direction) in [
            Direction::East,
            Direction::East,
            Direction::West,
            Direction::West,
        ]
        .into_iter()
        .enumerate()
        {
            send(
                &mut reader,
                &ClientPacket::MoveRequest {
                    direction,
                    running: false,
                    sequence: u8::try_from(sequence).map_err(|e| e.to_string())?,
                    fastwalk_key: 0,
                },
            )
            .await?;
        }
        send(&mut reader, &ClientPacket::Ping { sequence: 7 }).await?;
        let packets =
            drain_through(&mut reader, |p| matches!(p, ServerPacket::PingAck { .. })).await?;
        assert!(
            !packets
                .iter()
                .any(|p| matches!(p, ServerPacket::MoveReject { .. })),
            "a step was refused"
        );
        assert_eq!(
            seen(&packets),
            expected,
            "into the grey and out again, with {bits:?}"
        );
    }
    shard.shutdown_and_wait().await;
    Ok(())
}

/// A player who logs in inside the grey is told once, after the shard answered its bits: a
/// client ignores the packet before that. The lights are the same for every client.
#[tokio::test]
async fn logging_in_inside_the_grey_tells_the_client_after_the_capability_answer()
-> Result<(), String> {
    let (mut cfg, grey, _) = on_the_island()?;
    cfg.spawn = (Facet::Felucca, grey);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let vanilla = vec![("personal", 0), ("global", MIASMA_LIGHT)];
    let told = vec![("personal", 0), ("grey", 1), ("global", MIASMA_LIGHT)];
    for (bits, expected) in [
        (Some(Capabilities::BODY_SCALE), vanilla.clone()),
        (Some(Capabilities::MIASMA_GREY), told),
        (None, vanilla),
    ] {
        // The answer to the bits is read, and checked, before the character is even asked for.
        let (mut reader, enter) = ask_to_enter(shard.local_addr, bits).await?;
        send(&mut reader, &enter).await?;
        let packets =
            drain_through(&mut reader, |p| matches!(p, ServerPacket::LoginComplete)).await?;
        assert_eq!(seen(&packets), expected, "with {bits:?}");

        // A client that announces its bits only now hears of the grey with the answer.
        if bits.is_none() {
            let announced = Capabilities::MIASMA_GREY;
            send(&mut reader, &ClientPacket::Capabilities { announced }).await?;
            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::CapabilitiesAccepted {
                    accepted: announced
                }
            );
            assert_eq!(
                reader.read_packet().await?,
                ServerPacket::MiasmaGrey { grey: true }
            );
        }
    }
    shard.shutdown_and_wait().await;
    Ok(())
}

/// A shard off the network with one character standing on `at`, whose sessions come from
/// [`played_by`].
async fn shard_with_ann(
    cfg: ShardConfig,
    at: Point3D,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(4_096);
    let cfg = ShardConfig {
        spawn: (Facet::Felucca, at),
        ..cfg
    };
    let mut state = ShardState::new(
        cfg,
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
            account: 2,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ann character")?;
    state.ensure_backpack(ann);
    Ok((state, rx, ann))
}

const ANN: SessionId = SessionId(2);

/// Gives `mobile` a fresh session that negotiated `bits`.
fn played_by(state: &mut ShardState, mobile: Serial, bits: Capabilities) {
    let session = SessionState {
        capabilities: bits,
        ..SessionState::default()
    };
    state.sessions.insert(ANN, session);
    state.session_to_serial.insert(ANN, mobile);
    state.serial_to_session.insert(mobile, ANN);
}

/// What the client was told of the grey since the last look.
fn told(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<bool> {
    let mut greys = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            packet: ServerPacket::MiasmaGrey { grey },
            ..
        } = command
        {
            greys.push(grey);
        }
    }
    greys
}

/// A teleport or a change of facet into the grey or out of it tells the client; one from grey
/// to grey does not, and a session without the bit hears nothing.
#[tokio::test]
async fn a_teleport_tells_the_client_only_when_the_grey_changes() -> Result<(), String> {
    let (cfg, grey, clear) = on_the_island()?;
    let (mut state, mut rx, ann) = shard_with_ann(cfg, clear).await?;
    let deeper = Point3D::new(grey.x + 1, grey.y, 0);
    let trips: [(Facet, Point3D, &[bool]); 6] = [
        (Facet::Felucca, grey, &[true]),
        (Facet::Felucca, deeper, &[]),
        (Facet::Trammel, deeper, &[false]),
        (Facet::Trammel, clear, &[]),
        (Facet::Felucca, grey, &[true]),
        (Facet::Felucca, clear, &[false]),
    ];
    for bits in [Capabilities::MIASMA_GREY, Capabilities::BODY_SCALE] {
        played_by(&mut state, ann, bits);
        for (step, (facet, to, expected)) in trips.iter().enumerate() {
            let nobody = BTreeSet::new();
            assert!(
                state
                    .move_player(ANN, ann, *facet, *to, &nobody, &nobody)
                    .await
            );
            let expected = if bits == Capabilities::MIASMA_GREY {
                *expected
            } else {
                &[]
            };
            assert_eq!(told(&mut rx), expected, "trip {step} with {bits}");
        }
    }
    Ok(())
}

/// A player shoved across the edge of the grey is told at once, both ways, and sees the light
/// change with it: nothing waits for the next light check.
#[tokio::test]
async fn a_shove_across_the_edge_of_the_grey_tells_the_pushed_player() -> Result<(), String> {
    let (cfg, grey, clear) = on_the_island()?;
    let (mut state, mut rx, ann) = shard_with_ann(cfg, clear).await?;
    played_by(&mut state, ann, Capabilities::MIASMA_GREY);
    state.enter_world(ANN, Ok(Some(ann)), 0).await;
    assert_eq!(told(&mut rx), Vec::<bool>::new(), "it starts in clear air");

    let west = Point3D::new(clear.x - 1, clear.y, 0);
    let east = Point3D::new(grey.x + 1, grey.y, 0);
    for (from, direction, lands, in_grey, light) in [
        (west, Direction::East, grey, true, MIASMA_LIGHT),
        (east, Direction::West, clear, false, DAY_LIGHT),
    ] {
        let shover = state
            .world
            .spawn_mobile("Shover", Some("Human"), Facet::Felucca, from, None)
            .map_err(|e| e.to_string())?;
        let shove = PhysicalAction::Shove {
            target: ann,
            direction,
        };
        state
            .perform_action(shover, shove)
            .await
            .map_err(|e| format!("{e:?}"))?;
        let at = state
            .world
            .mobile_snapshot(ann)
            .map_err(|e| e.to_string())?
            .pos;
        assert_eq!(at, lands);
        assert_eq!(told(&mut rx), [in_grey], "shoved {direction:?}");
        assert_eq!(
            state.sessions.get(&ANN).and_then(|s| s.light),
            Some(light),
            "shoved {direction:?}"
        );
    }
    Ok(())
}

/// An antidote drunk in the grey gives the client its colours back at once, and takes them
/// away again at the first look at the light after it runs out.
#[tokio::test]
async fn an_antidote_lifts_the_grey_until_it_runs_out() -> Result<(), String> {
    let (cfg, grey, _) = on_the_island()?;
    let (mut state, mut rx, ann) = shard_with_ann(cfg, grey).await?;
    assert!(state.ensure_builtin_type("MiasmaAntidote"));
    for bits in [Capabilities::MIASMA_GREY, Capabilities::NONE] {
        let hears = |grey: bool| {
            if bits == Capabilities::MIASMA_GREY {
                vec![grey]
            } else {
                Vec::new()
            }
        };
        played_by(&mut state, ann, bits);
        let (pack, _) = state.backpack_of(ann).ok_or("pack")?;
        let antidote = state
            .world
            .gather(
                ann,
                "MiasmaAntidote",
                1,
                pack,
                None,
                Point3D::new(60, 80, 0),
            )
            .map_err(|e| e.to_string())?;
        state.next_light_check = state.tick;
        state.run_sky().await;
        assert_eq!(told(&mut rx), hears(true), "it stands in the grey");

        assert!(state.use_item(ANN, antidote).await);
        assert_eq!(told(&mut rx), hears(false), "the antidote starts");
        let ends = state.tick + MIASMA_ANTIDOTE_DURATION_TICKS;
        state.tick = ends - 1;
        state.run_sky().await;
        assert_eq!(told(&mut rx), Vec::<bool>::new(), "its last tick");
        for _ in 0..LIGHT_CHECK_TICKS {
            state.tick += 1;
            state.run_sky().await;
        }
        assert_eq!(told(&mut rx), hears(true), "the antidote ran out");
    }
    Ok(())
}

/// `cfg`'s shard on the database at `path`, off the network, as a boot finds it. Dropping it is
/// a crash.
fn boot(
    cfg: &ShardConfig,
    path: &Path,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>), String> {
    let (mut db, recovery) =
        open_db(Some(path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(4_096);
    let state = ShardState::new(
        cfg.clone(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );
    Ok((state, rx))
}

/// Makes a character for `account`, with a pack that holds `bottles` antidotes.
fn drinker(state: &mut ShardState, account: u64, bottles: u16) -> Result<(Serial, Serial), String> {
    let mobile = state
        .apply_command(GameCommand::CreateCharacter {
            account,
            slot: 0,
            name: "Drinker".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a character")?;
    state.ensure_backpack(mobile);
    let (pack, _) = state.backpack_of(mobile).ok_or("a pack")?;
    assert!(state.ensure_builtin_type("MiasmaAntidote"));
    let antidotes = state
        .apply_command(GameCommand::SpawnItemIn {
            item_type: "MiasmaAntidote".to_string(),
            container: pack,
            at: Point3D::new(60, 80, 0),
            amount: bottles,
            hue: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("the bottles")?;
    Ok((mobile, antidotes))
}

/// Whether an antidote works on `mobile` now and stops exactly at tick `expected`.
fn shielded_until(state: &ShardState, mobile: Serial, expected: u64) -> bool {
    crate::alchemy::is_shielded(&state.world, mobile, state.tick)
        && crate::alchemy::is_shielded(&state.world, mobile, expected - 1)
        && !crate::alchemy::is_shielded(&state.world, mobile, expected)
}

/// An antidote works for all of its five minutes across a crash and across a saved world, and a
/// replay of the whole log finds what the shard did.
#[tokio::test]
async fn an_antidote_still_works_after_a_restart() -> Result<(), String> {
    let (mut cfg, grey, _) = on_the_island()?;
    let (dir, path) = temp_db("antidote-restart")?;
    cfg.spawn = (Facet::Felucca, grey);
    cfg.db_path = Some(path.clone());
    let (mut state, _) = boot(&cfg, &path)?;
    let (ann, bottles) = drinker(&mut state, 2, 1)?;
    played_by(&mut state, ann, Capabilities::MIASMA_GREY);
    let ends = state.tick + MIASMA_ANTIDOTE_DURATION_TICKS;
    assert!(state.use_item(ANN, bottles).await);
    assert!(!state.world.contains(bottles), "the bottle is empty");
    state.run_tick(0.05).await;

    for saved in [false, true] {
        if saved {
            assert!(state.save_world());
        }
        drop(state);
        let mut rx;
        (state, rx) = boot(&cfg, &path)?;
        assert!(state.tick > 0, "the world came back");
        assert!(!state.world.contains(bottles), "the bottle stays empty");
        assert!(
            shielded_until(&state, ann, ends),
            "still shielded (saved: {saved})"
        );
        played_by(&mut state, ann, Capabilities::MIASMA_GREY);
        state.enter_world(ANN, Ok(Some(ann)), 0).await;
        assert_eq!(told(&mut rx), Vec::<bool>::new(), "no grey to draw");
        if saved {
            state.tick = ends;
            state.next_light_check = ends;
            state.run_sky().await;
            assert_eq!(told(&mut rx), [true], "the antidote ran out");
        }
    }
    drop(state);

    let report = replay_op_log_from(&cfg, 0).map_err(|e| e.to_string())?;
    assert_eq!(report.divergence, None, "{report}");
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())
}

/// What becomes of a working antidote: a second one starts the five minutes again, and going
/// away, a fall and a death leave it running.
#[tokio::test]
async fn an_antidote_runs_on_whatever_becomes_of_its_drinker() -> Result<(), String> {
    let (cfg, grey, _) = on_the_island()?;
    let (mut state, _rx, _) = shard_with_ann(cfg, grey).await?;
    let (cy, bottles) = drinker(&mut state, 3, 4)?;
    played_by(&mut state, cy, Capabilities::NONE);
    let left = |state: &ShardState| state.world.item_stack(bottles).map(|s| s.amount);
    let apply = |state: &mut ShardState, command| {
        state
            .apply_command(command)
            .map(|_| ())
            .map_err(|e| format!("{e:?}"))
    };
    assert!(state.use_item(ANN, bottles).await);
    assert!(shielded_until(
        &state,
        cy,
        state.tick + MIASMA_ANTIDOTE_DURATION_TICKS
    ));

    // The second does not add its five minutes to what was left of the first.
    state.tick += 1_000;
    let ends = state.tick + MIASMA_ANTIDOTE_DURATION_TICKS;
    assert!(state.use_item(ANN, bottles).await);
    assert_eq!(left(&state), Ok(2));
    assert!(shielded_until(&state, cy, ends), "a second dose");

    // The clock runs while nobody plays the character.
    apply(&mut state, GameCommand::LogIn { mobile: cy })?;
    apply(&mut state, GameCommand::LogOut { mobile: cy })?;
    state.tick += 1_000;
    assert!(shielded_until(&state, cy, ends), "logged out");
    apply(&mut state, GameCommand::LogIn { mobile: cy })?;
    assert!(shielded_until(&state, cy, ends), "back in");

    // Knocked out, it keeps what it drank and cannot drink more.
    state.enlist_explorer(cy);
    let wake_tick = state.tick + 1_200;
    apply(
        &mut state,
        GameCommand::Combat(CombatCmd::KnockoutMobile {
            mobile: cy,
            attacker: None,
            wake_tick,
        }),
    )?;
    assert!(shielded_until(&state, cy, ends), "knocked out");
    assert!(state.use_item(ANN, bottles).await);
    assert_eq!(left(&state), Ok(2), "no bottle for whoever lies down");
    assert!(shielded_until(&state, cy, ends), "and no more time");

    // A ghost keeps it too.
    let (dee, one) = drinker(&mut state, 4, 1)?;
    played_by(&mut state, dee, Capabilities::NONE);
    let ends = state.tick + MIASMA_ANTIDOTE_DURATION_TICKS;
    assert!(state.use_item(ANN, one).await);
    state.world.kill(dee).map_err(|e| e.to_string())?;
    assert!(shielded_until(&state, dee, ends), "a ghost");
    Ok(())
}

/// A client that enters the world again on the same connection still has what it was last told,
/// so it hears only of a difference.
#[tokio::test]
async fn entering_the_world_again_tells_only_what_changed() -> Result<(), String> {
    let (cfg, grey, clear) = on_the_island()?;
    let (mut state, mut rx, ann) = shard_with_ann(cfg, grey).await?;
    played_by(&mut state, ann, Capabilities::MIASMA_GREY);
    state.enter_world(ANN, Ok(Some(ann)), 0).await;
    assert_eq!(told(&mut rx), [true]);
    state.enter_world(ANN, Ok(Some(ann)), 0).await;
    assert_eq!(told(&mut rx), Vec::<bool>::new(), "still in the grey");
    state
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Felucca,
            to: clear,
        })
        .map_err(|e| format!("{e:?}"))?;
    state.enter_world(ANN, Ok(Some(ann)), 0).await;
    assert_eq!(told(&mut rx), [false], "and now out of it");
    Ok(())
}

/// In a flooded tunnel of the first floor (RFC-0040 §2) the view is grey as on the island, tile
/// for tile where the floor shows it, and no longer once one walks out.
#[tokio::test]
async fn a_flooded_tunnel_is_grey() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut cfg, _, clear) = on_the_island()?;
    cfg.live_map = true;
    let (mut state, mut rx, ann) = shard_with_ann(cfg, clear).await?;
    played_by(&mut state, ann, Capabilities::MIASMA_GREY);
    let opened = floor_lands()?.swap_remove(0);
    state.opened_land = Some(opened);
    let next = state.next_floor1(1);
    let land = next.land.ok_or("a floor")?;
    state.config.terrain = Some(Arc::clone(&land));
    state.build_floor1(next.built);

    let plan = state.world.floor_plan(floor);
    let flooded: Vec<_> = plan.openings.iter().filter(|(_, it)| it.flooded).collect();
    assert!(!flooded.is_empty(), "this floor has some");
    let mut grey = 0;
    let mut deep = None;
    for piece in flooded.iter().flat_map(|(_, it)| &it.corridor) {
        for y in piece.min_y..=piece.max_y {
            for x in piece.min_x..=piece.max_x {
                let at = Point3D::new(x, y, 0);
                let shown = land.land(floor, x, y).map_err(|e| e.to_string())?;
                let wet = (0x03E9..=0x03EC).contains(&shown.id);
                assert_eq!(state.world.is_flooded(floor, at), wet, "at {at:?}");
                if wet {
                    grey += 1;
                    deep = Some(at);
                }
            }
        }
    }
    assert!(grey > 100, "{grey} tiles");

    let nobody = BTreeSet::new();
    let deep = deep.ok_or("a flooded tile")?;
    let (_, hall) = plan.spaces.first().ok_or("a chamber")?;
    let hall = Point3D::new(hall.area.min_x, hall.area.min_y, 0);
    let mut go = async |state: &mut ShardState, to| {
        state
            .move_player(ANN, ann, floor, to, &nobody, &nobody)
            .await;
        told(&mut rx)
    };
    assert!(go(&mut state, hall).await.is_empty());
    assert_eq!(go(&mut state, deep).await, [true]);
    assert_eq!(go(&mut state, hall).await, [false]);
    Ok(())
}
