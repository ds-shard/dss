//! Whom a player sees by where it looks and by what stands between (RFC-0066,
//! `field_of_view.rs`).

use super::floor1::ticks;
use super::law::{PLAZA, law_shard, spawn_player};
use super::portals::{run, sent};
use super::*;
use crate::DEFAULT_AOI_RANGE;
use crate::senses::SHAPE_NAME;
use crate::sky::{DAY_LIGHT, LIGHT_CHECK_TICKS};
use uo_ecsr::Door;

const ANN: SessionId = SessionId(1);
const BOB: SessionId = SessionId(2);
const HERE: Facet = Facet::Felucca;

/// What Ann's client was told of Bob, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    Arrives,
    Moves,
    Gone,
}

fn told(packets: &[(SessionId, ServerPacket)], of: Serial) -> Vec<Told> {
    let of_him = packets.iter().filter_map(|(to, packet)| match packet {
        _ if *to != ANN => None,
        ServerPacket::MobileIncoming { serial, .. } if *serial == of => Some(Told::Arrives),
        ServerPacket::MobileMoving { serial, .. } if *serial == of => Some(Told::Moves),
        ServerPacket::RemoveEntity { serial } if *serial == of => Some(Told::Gone),
        _ => None,
    });
    of_him.collect()
}

/// A shard by day that hides whom a player does not see, with Ann on the plaza, who looks east,
/// and Bob out of her view.
async fn ann_looks_east() -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String>
{
    let (mut state, mut rx) = law_shard(None, false)?;
    state.config.sky.fixed_light = Some(DAY_LIGHT);
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    put(&mut state, bob, (100, 0)).await?;
    state.run_tick(0.05).await;
    state.config.field_of_view = true;
    face(&mut state, ann, Direction::East).await?;
    sent(&mut rx);
    Ok((state, rx, ann, bob))
}

fn beside(at: Point3D, (dx, dy): (i32, i32)) -> Point3D {
    let shifted = |from: u16, by: i32| u16::try_from(i32::from(from) + by).unwrap_or(0);
    Point3D::new(shifted(at.x, dx), shifted(at.y, dy), at.z)
}

/// `who` stands `off` the plaza from now on, and those around are told.
async fn put(state: &mut ShardState, who: Serial, off: (i32, i32)) -> Result<(), String> {
    let before = state.world.mobile_snapshot(who);
    let before = state.others_in_view(&before.map_err(|e| e.to_string())?);
    let moved = state
        .world
        .set_mobile_position(who, HERE, beside(PLAZA, off));
    moved.map_err(|e| e.to_string())?;
    state.announce_move(who, &before).await;
    Ok(())
}

/// `who` turns to look `direction`, and those around are told.
async fn face(state: &mut ShardState, who: Serial, direction: Direction) -> Result<(), String> {
    let me = state.world.mobile_snapshot(who);
    let me = me.map_err(|e| e.to_string())?;
    if me.direction == direction {
        return Ok(());
    }
    let turn = GameCommand::Move {
        mobile: who,
        direction,
        running: false,
    };
    run(state, turn)?;
    let turned = state.world.mobile_snapshot(who);
    let turned = turned.map_err(|e| e.to_string())?;
    assert_eq!((turned.pos, turned.direction), (me.pos, direction));
    let in_view = state.others_in_view(&me);
    state.announce_move(who, &in_view).await;
    Ok(())
}

#[tokio::test]
async fn nobody_is_hidden_unless_the_shard_says_so() -> Result<(), String> {
    let (mut state, mut rx, _, bob) = ann_looks_east().await?;
    state.config.field_of_view = false;
    put(&mut state, bob, (-10, 0)).await?;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Arrives]);
    put(&mut state, bob, (-11, 0)).await?;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Moves]);
    put(&mut state, bob, (-100, 0)).await?;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Gone]);
    Ok(())
}

#[tokio::test]
async fn whoever_stands_behind_is_not_on_the_screen() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = ann_looks_east().await?;
    for behind in [(-10, 0), (-11, 0), (-100, 0)] {
        put(&mut state, bob, behind).await?;
        assert_eq!(told(&sent(&mut rx), bob), [], "{behind:?}");
    }
    put(&mut state, bob, (-10, 0)).await?;
    for (direction, change) in [
        (Direction::West, Told::Arrives),
        (Direction::East, Told::Gone),
        (Direction::West, Told::Arrives),
    ] {
        face(&mut state, ann, direction).await?;
        assert_eq!(told(&sent(&mut rx), bob), [change], "{direction:?}");
    }
    put(&mut state, bob, (-11, 0)).await?;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Moves]);
    let away = i32::from(DEFAULT_AOI_RANGE) + 1;
    put(&mut state, bob, (-away, 0)).await?;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Gone], "out of view");
    Ok(())
}

#[tokio::test]
async fn whoever_comes_close_from_behind_is_noticed() -> Result<(), String> {
    let (mut state, mut rx, _, bob) = ann_looks_east().await?;
    for (away, what) in [
        (5, vec![]),
        (4, vec![]),
        (3, vec![Told::Arrives]),
        (4, vec![Told::Moves]),
        (5, vec![Told::Gone]),
        (4, vec![]),
    ] {
        put(&mut state, bob, (-away, 0)).await?;
        assert_eq!(told(&sent(&mut rx), bob), what, "{away} tiles behind");
    }
    Ok(())
}

/// Ann at (10, 20) of a small land with a ridge along column 11, open at row 20, and Bob beyond.
#[tokio::test]
async fn what_stands_between_hides() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = ann_looks_east().await?;
    let ridge = |x: usize, y: usize| if x == 11 && y != 20 { 40 } else { 0 };
    state.config.terrain = Some(tiny_terrain_of(&[], ridge)?);
    let goes = |mobile, x, y| GameCommand::Teleport {
        mobile,
        facet: HERE,
        to: Point3D::new(x, y, 0),
    };
    run(&mut state, goes(ann, 10, 20))?;
    run(&mut state, goes(bob, 14, 20))?;
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    let in_view = state.others_in_view(&me);
    state.refocus(ANN, &in_view).await;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Arrives], "by the gap");

    run(&mut state, goes(bob, 14, 26))?;
    state.announce_move(bob, &BTreeSet::from([ann])).await;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Gone], "by the ridge");
    // Two tiles off, but with the ridge between them.
    run(&mut state, goes(ann, 10, 26))?;
    run(&mut state, goes(bob, 12, 26))?;
    state.announce_move(bob, &BTreeSet::from([ann])).await;
    assert_eq!(told(&sent(&mut rx), bob), []);
    Ok(())
}

#[tokio::test]
async fn a_door_shows_and_hides_who_is_behind_it() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = ann_looks_east().await?;
    state.config.terrain = Some(walled_terrain(|x, y| x == 11 && y != 20)?);
    let at = Point3D::new(11, 20, 0);
    state.config.doors = vec![Door {
        at,
        graphic: 0x06B3,
        aside: (0, -1),
    }];
    state.open_doors = None;
    for (mobile, to) in [
        (ann, Point3D::new(10, 20, 0)),
        (bob, Point3D::new(14, 20, 0)),
    ] {
        let facet = HERE;
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }
    ticks(&mut state, 1).await;
    let leaf = state.world.shut_door_at(HERE, at).ok_or("a door")?;
    state.look_around(ann).await;
    assert_eq!(told(&sent(&mut rx), bob), []);
    for (what, open) in [(Told::Arrives, true), (Told::Gone, false)] {
        state.use_door(ANN, ann, leaf).await;
        assert_eq!(state.world.is_barrier(leaf), !open);
        assert_eq!(told(&sent(&mut rx), bob), [what], "open: {open}");
    }
    Ok(())
}

/// One hears who is out of sight, but not who it is nor where.
#[tokio::test]
async fn a_voice_from_behind_has_no_name() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = ann_looks_east().await?;
    put(&mut state, bob, (-10, 0)).await?;
    for (direction, name) in [(Direction::East, SHAPE_NAME), (Direction::West, "Bob")] {
        face(&mut state, ann, direction).await?;
        sent(&mut rx);
        let (lang, text) = ("ENU".to_string(), "hail".to_string());
        state.handle_unicode_speech(BOB, 0, 0, 3, lang, text).await;
        let bob_now = state.world.mobile_snapshot(bob);
        let bob_now = bob_now.map_err(|e| e.to_string())?;
        state.play_sound(&bob_now, 0x23).await;
        let seen = name == "Bob";
        let (mut words, mut sounds) = (0, 0);
        for (to, packet) in sent(&mut rx) {
            match packet {
                _ if to != ANN => {}
                ServerPacket::UnicodeMessage {
                    serial, name: by, ..
                } => {
                    assert_eq!(by, name);
                    assert_eq!(serial, if seen { bob } else { Serial::MINUS_ONE });
                    words += 1;
                }
                ServerPacket::PlaySound { .. } => sounds += 1,
                _ => {}
            }
        }
        assert_eq!((words, sounds), (1, 1), "{direction:?}");
        assert_eq!(state.visible_to(ANN, bob).is_some(), seen, "{direction:?}");
    }
    Ok(())
}

/// Nobody is told of a crime by one who looked away.
#[tokio::test]
async fn whoever_looks_away_is_no_witness() -> Result<(), String> {
    for (direction, knows) in [(Direction::West, true), (Direction::East, false)] {
        let (mut state, _rx, ann, bob) = ann_looks_east().await?;
        let cid = spawn_player(&mut state, 3, "Cid", SessionId(3))?;
        put(&mut state, bob, (-8, 0)).await?;
        put(&mut state, cid, (-9, 0)).await?;
        face(&mut state, ann, direction).await?;
        state.harm(bob, cid).await;
        let known = state.law.knows_criminal(ann, bob, state.tick);
        assert_eq!(known, knows, "{direction:?}");
    }
    Ok(())
}

/// One's party is seen wherever it stands.
#[tokio::test]
async fn ones_party_is_never_out_of_sight() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = ann_looks_east().await?;
    put(&mut state, bob, (10, 0)).await?;
    rescue::joins(&mut state, ann, BOB, bob).await;
    sent(&mut rx);
    put(&mut state, bob, (-10, 0)).await?;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Moves]);
    put(&mut state, bob, (-100, 0)).await?;
    sent(&mut rx);
    put(&mut state, bob, (-10, 0)).await?;
    assert_eq!(told(&sent(&mut rx), bob), [Told::Arrives]);
    Ok(())
}

/// Who hid and shows itself behind one's back is not shown to one.
#[tokio::test]
async fn whoever_comes_out_of_hiding_behind_is_not_seen() -> Result<(), String> {
    for (off, change) in [((10, 0), vec![Told::Arrives]), ((-10, 0), vec![])] {
        let (mut state, mut rx, _, bob) = ann_looks_east().await?;
        put(&mut state, bob, off).await?;
        sent(&mut rx);
        // Nobody saw him a moment ago: he was hidden.
        if let Some(ann) = state.sessions.get_mut(&ANN) {
            ann.in_sight.remove(&bob);
        }
        state.show_change(bob, &BTreeSet::new()).await;
        assert_eq!(told(&sent(&mut rx), bob), change, "{off:?}");
    }
    Ok(())
}

/// A client that can darken what its player does not see is told how it sees, once it has the
/// answer about its bits; another client, or a shard that hides nobody, says nothing.
#[tokio::test]
async fn only_a_client_that_draws_it_is_told_how_one_sees() -> Result<(), String> {
    let both = Capabilities::FIELD_OF_VIEW.union(Capabilities::BODY_SCALE);
    for (hides, bits, hears) in [
        (true, both, true),
        (true, Capabilities::BODY_SCALE, false),
        (false, both, false),
    ] {
        let (mut state, mut rx, ..) = ann_looks_east().await?;
        state.config.field_of_view = hides;
        if let Some(ann) = state.sessions.get_mut(&ANN) {
            ann.announced_capabilities = Some(bits);
        }
        state.answer_capabilities(ANN).await;
        let heard: Vec<ServerPacket> = sent(&mut rx).into_iter().map(|(_, sent)| sent).collect();
        let mut expected = vec![ServerPacket::CapabilitiesAccepted { accepted: bits }];
        if hears {
            expected.push(ServerPacket::FieldOfView { cone: 144, near: 7 });
        }
        assert_eq!(heard, expected, "{hides} {bits}");
    }
    Ok(())
}

/// Its client has its own body since the login, so it hears of what changes on it and is never
/// shown it as somebody who arrives.
#[tokio::test]
async fn ones_own_body_never_comes_into_sight() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = ann_looks_east().await?;
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    state.show_moving(ANN, ann, &me).await;
    assert_eq!(told(&sent(&mut rx), ann), [Told::Moves]);
    Ok(())
}

/// Whoever dies, goes to the stable or leaves the shard is taken off the screen once, and only off
/// a screen it was on.
#[tokio::test]
async fn whoever_leaves_the_world_leaves_the_screen_it_was_on() -> Result<(), String> {
    let (mut state, mut rx, _, bob) = ann_looks_east().await?;
    for (at, left) in [((5, 0), vec![Told::Gone]), ((-10, 0), vec![])] {
        put(&mut state, bob, at).await?;
        sent(&mut rx);
        for left in [left, vec![]] {
            state.remove_from_others_view(bob).await;
            assert_eq!(told(&sent(&mut rx), bob), left, "{at:?}");
        }
    }
    Ok(())
}

/// A wall hides both from each other, whoever of them moves, and what one step learnt of a line
/// is not believed at the next.
#[tokio::test]
async fn a_line_is_as_open_from_either_end() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = ann_looks_east().await?;
    face(&mut state, bob, Direction::West).await?;
    let goes = |mobile, x, y| GameCommand::Teleport {
        mobile,
        facet: HERE,
        to: Point3D::new(x, y, 0),
    };
    let ridge = |x: usize, y: usize| {
        if x == 11 && !y.is_multiple_of(5) {
            40
        } else {
            0
        }
    };
    let ridge = tiny_terrain_of(&[], ridge)?;
    run(&mut state, goes(ann, 8, 20))?;
    let mut both = BTreeSet::new();
    for y in 14..27 {
        // The same step with and without the ridge: only what stands now counts.
        for terrain in [None, Some(ridge.clone())] {
            let walled = terrain.is_some();
            state.config.terrain = terrain;
            run(&mut state, goes(bob, 14, y))?;
            state.announce_move(bob, &BTreeSet::from([ann])).await;
            let on_screen = |of: SessionId, who| {
                let state = state.sessions.get(&of);
                state.is_some_and(|state| state.in_sight.contains(&who))
            };
            let (by_ann, by_bob) = (on_screen(ANN, bob), on_screen(BOB, ann));
            assert_eq!(by_ann, by_bob, "row {y}, walled: {walled}");
            assert!(walled || by_ann, "row {y}");
            both.insert((walled, by_ann));
        }
    }
    assert_eq!(both.len(), 3, "the ridge hides some rows and not others");
    sent(&mut rx);
    Ok(())
}

/// What one tick sends, read while it runs: a crowd is sent more than the channel holds.
async fn sent_in_a_tick(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
) -> Vec<NetCommand> {
    let mut sent = Vec::new();
    let mut tick = std::pin::pin!(state.run_tick(0.05));
    loop {
        tokio::select! {
            biased;
            Some(command) = rx.recv() => sent.push(command),
            () = &mut tick => break,
        }
    }
    sent.extend(std::iter::from_fn(|| rx.try_recv().ok()));
    sent
}

/// Everyone looks again between two checks of the light, but a crowd not in one tick (issue #621).
#[tokio::test]
async fn a_crowd_looks_again_a_few_at_a_time() -> Result<(), String> {
    const CROWD: i32 = 30;
    let (mut state, mut rx, _, bob) = ann_looks_east().await?;
    let mut crowd = BTreeSet::from([ANN]);
    for (n, id) in (0..CROWD).zip(100..) {
        let one = spawn_player(&mut state, id, "Cid", SessionId(id))?;
        put(&mut state, one, (-(n % 6), n / 6)).await?;
        face(&mut state, one, Direction::East).await?;
        sent(&mut rx);
        crowd.insert(SessionId(id));
    }
    // Past the check that is due, so that the next one is whole.
    for _ in 0..LIGHT_CHECK_TICKS {
        sent_in_a_tick(&mut state, &mut rx).await;
    }
    // He is there and nobody was told, as when a pile that hid him falls.
    let there = beside(PLAZA, (8, 2));
    let moved = state.world.set_mobile_position(bob, HERE, there);
    moved.map_err(|e| e.to_string())?;
    let (mut found, mut most) = (BTreeSet::new(), 0);
    for _ in 0..2 * LIGHT_CHECK_TICKS {
        let commands = sent_in_a_tick(&mut state, &mut rx).await;
        let looked = commands.into_iter().filter_map(|command| match command {
            NetCommand::Send {
                session,
                packet: ServerPacket::MobileIncoming { serial, .. },
            } if serial == bob => Some(session),
            _ => None,
        });
        let looked: Vec<_> = looked.collect();
        most = most.max(looked.len());
        found.extend(looked);
    }
    assert_eq!(found, crowd);
    assert_eq!(most, 1, "in one tick");
    Ok(())
}
