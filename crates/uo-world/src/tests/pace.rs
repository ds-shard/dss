//! How fast a player steps (issue #576).

use super::law::{law_shard, spawn_player};
use super::portals::{run, sent};
use super::*;
use crate::pace::{BURST, HELD_STEPS, ticks_a_step};
use uo_ecsr::PhysicalAction;

const ANN: SessionId = SessionId(1);
const BOB: SessionId = SessionId(2);

/// Every way to go: whether it runs, and whether it rides.
const PACES: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];
/// The 200 ms by which a step may be late, in ticks.
const JITTER: u64 = 4;

/// Ann on a horse or on foot, facing east with nothing before her.
async fn sets_out(
    mounted: bool,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    if mounted {
        let horse = GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a horse".to_string(),
            key: Some(RuleKey::of("horse")),
            body: 0x00C8,
            hue: 0,
            facet: Facet::Felucca,
            at: law::PLAZA,
            home: law::PLAZA,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        });
        let horse = run(&mut state, horse)?.ok_or("a horse")?;
        for command in [
            CreatureCmd::Tame {
                tamer: ann,
                creature: horse,
            },
            CreatureCmd::Mount {
                rider: ann,
                mount: horse,
            },
        ] {
            run(&mut state, GameCommand::Creature(command))?;
        }
        assert_eq!(state.world.mount_of(ann), Some(horse));
    }
    let turn = GameCommand::Move {
        mobile: ann,
        direction: Direction::East,
        running: false,
    };
    if facing(&state, ann) != Some(Direction::East) {
        run(&mut state, turn)?;
    }
    sent(&mut rx);
    Ok((state, rx, ann))
}

fn facing(state: &ShardState, mobile: Serial) -> Option<Direction> {
    let snapshot = state.world.mobile_snapshot(mobile);
    snapshot.ok().map(|snapshot| snapshot.direction)
}

/// How many tiles east of where she set out Ann is.
fn went(state: &ShardState, ann: Serial) -> Result<u64, String> {
    let snapshot = state.world.mobile_snapshot(ann);
    let x = snapshot.map_err(|e| e.to_string())?.pos.x;
    Ok(u64::from(x - law::PLAZA.x))
}

/// The packet for a step arrives, and waits for the next tick.
fn asks(state: &mut ShardState, session: SessionId, step: (Direction, bool), sequence: u8) {
    let (direction, running) = step;
    state.enqueue(NetEvent::Packet {
        session,
        client_version: ClientVersion::default(),
        packet: ClientPacket::MoveRequest {
            direction,
            running,
            sequence,
            fastwalk_key: 0,
        },
    });
}

/// The answers to steps among what was sent since the last look: the sequences accepted, and
/// those refused.
fn answers(rx: &mut mpsc::Receiver<NetCommand>) -> (Vec<u8>, Vec<u8>) {
    let (mut taken, mut refused) = (Vec::new(), Vec::new());
    for (_, packet) in sent(rx) {
        match packet {
            ServerPacket::MoveAck { sequence, .. } => taken.push(sequence),
            ServerPacket::MoveReject { sequence, .. } => refused.push(sequence),
            _ => {}
        }
    }
    (taken, refused)
}

fn next(sequence: u8) -> u8 {
    MoveSequence::new(sequence).next().raw()
}

/// ClassicUO on a line that brings each step after `late` ticks, and never one before another: it
/// waits out each step before it asks for the next, and leaves no more than [`HELD_STEPS`]
/// unanswered. Asserts that none is held or refused, and returns how many it was let ask for.
async fn walks(
    (running, mounted): (bool, bool),
    ticks: u64,
    mut late: impl FnMut(u64) -> u64,
) -> Result<u64, String> {
    let (mut state, mut rx, ann) = sets_out(mounted).await?;
    let mut line: Vec<(u64, u8)> = Vec::new();
    let (mut may_ask, mut arrived, mut sequence) = (0, 0, 0);
    let (mut unanswered, mut asked) = (0, 0);
    // Past `ticks` it asks for no more, and what is on the line arrives.
    for now in 0..ticks + 100 {
        if now < ticks && now >= may_ask && unanswered < HELD_STEPS {
            arrived = arrived.max(now + late(now));
            line.push((arrived, sequence));
            sequence = next(sequence);
            may_ask = now + ticks_a_step(running, mounted);
            unanswered += 1;
            asked += 1;
        }
        for (_, sequence) in line.extract_if(.., |(at, _)| *at <= now) {
            asks(&mut state, ANN, (Direction::East, running), sequence);
        }
        state.run_tick(0.05).await;
        let (taken, refused) = answers(&mut rx);
        assert!(refused.is_empty(), "running {running}, mounted {mounted}");
        unanswered -= taken.len();
    }
    assert_eq!(unanswered, 0);
    assert_eq!(went(&state, ann)?, asked);
    let metrics = &state.metrics;
    let kept = (metrics.steps_held, metrics.steps_refused);
    assert_eq!(kept, (0, 0), "running {running}, mounted {mounted}");
    Ok(asked)
}

/// A client that sends a hundred steps at once goes as far as an honest one does after its line
/// stalled, is refused once, and is heard again when it starts over.
#[tokio::test]
async fn a_hundred_steps_at_once_go_no_further_than_a_burst() -> Result<(), String> {
    let (mut state, mut rx, ann) = sets_out(false).await?;
    for sequence in 0..100 {
        asks(&mut state, ANN, (Direction::East, true), sequence);
    }
    state.run_tick(0.05).await;
    assert_eq!(went(&state, ann)?, BURST);
    let (taken, refused) = answers(&mut rx);
    assert_eq!(taken, [0, 1, 2, 3, 4, 5]);
    assert_eq!(refused, [11], "one refusal, and silence");
    let metrics = state.metrics_snapshot();
    assert_eq!(metrics.steps_held, 5);
    assert_eq!(metrics.steps_refused, 1);

    for _ in 0..20 {
        state.run_tick(0.05).await;
    }
    assert_eq!(went(&state, ann)?, BURST, "what was held went with it");
    asks(&mut state, ANN, (Direction::East, true), 0);
    state.run_tick(0.05).await;
    assert_eq!(answers(&mut rx), (vec![0], vec![]));
    assert_eq!(went(&state, ann)?, BURST + 1);
    Ok(())
}

/// Steps at their pace, each up to 200 ms late, are taken as they come. The sequence numbers wrap
/// on the way.
#[tokio::test]
async fn an_honest_pace_is_never_held() -> Result<(), String> {
    for pace in PACES {
        for seed in 1..=4u64 {
            let mut roll = seed;
            let asked = walks(pace, 600, |_| {
                roll = roll.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                (roll >> 33) % (JITTER + 1)
            })
            .await?;
            let (running, mounted) = pace;
            let full = 600 / ticks_a_step(running, mounted);
            // A step that finds five before it unanswered waits for them.
            assert!(asked > full * 9 / 10, "{asked} of {full}");
        }
    }
    Ok(())
}

/// The line stalls for a while and then brings at once all that was sent: the most an honest
/// client can bring together, however long it took.
#[tokio::test]
async fn what_a_stalled_line_brings_at_once_is_taken() -> Result<(), String> {
    for pace in PACES {
        for stall in [10, 40, 200] {
            let until = 60 + stall;
            walks(pace, until + 100, |now| {
                if now < 60 {
                    0
                } else {
                    until.saturating_sub(now)
                }
            })
            .await?;
        }
    }
    Ok(())
}

/// A client that asks for a step every tick, and starts over whenever it is refused, gets ahead
/// by one burst and then goes as fast as any other.
#[tokio::test]
async fn a_client_that_does_not_wait_gets_no_further() -> Result<(), String> {
    const TICKS: u64 = 400;
    for (running, mounted) in PACES {
        let (mut state, mut rx, ann) = sets_out(mounted).await?;
        let mut sequence = 0;
        for _ in 0..TICKS {
            asks(&mut state, ANN, (Direction::East, running), sequence);
            sequence = next(sequence);
            state.run_tick(0.05).await;
            if !answers(&mut rx).1.is_empty() {
                sequence = 0;
            }
        }
        let honest = TICKS / ticks_a_step(running, mounted);
        let went = went(&state, ann)?;
        assert!(
            went <= honest + BURST,
            "running {running}, mounted {mounted}: {went} tiles, not {honest}"
        );
        assert!(state.metrics.steps_refused > 0);
    }
    Ok(())
}

/// Steps held are taken in the order they came, each at its tick, and a turn among them waits
/// for those before it.
#[tokio::test]
async fn held_steps_are_taken_in_turn() -> Result<(), String> {
    let (mut state, mut rx, ann) = sets_out(false).await?;
    let steps = [Direction::East; BURST as usize + 2];
    let turn_and_step = [Direction::South; 2];
    for (sequence, &direction) in (0..).zip(steps.iter().chain(&turn_and_step)) {
        asks(&mut state, ANN, (direction, true), sequence);
    }
    state.run_tick(0.05).await;
    assert_eq!(answers(&mut rx), (vec![0, 1, 2, 3, 4, 5], vec![]));
    let mut came = Vec::new();
    for tick in 1..=20u64 {
        state.run_tick(0.05).await;
        let (taken, refused) = answers(&mut rx);
        assert!(refused.is_empty());
        came.extend(taken.into_iter().map(|sequence| (tick, sequence)));
    }
    assert_eq!(came, [(4, 6), (8, 7), (8, 8), (12, 9)]);
    assert_eq!(went(&state, ann)?, BURST + 2);
    assert_eq!(state.metrics.steps_held, 4);
    Ok(())
}

/// The steps on their way when one was refused get no answer, for each refusal would put the
/// client back again (RFC-0005 §3).
#[tokio::test]
async fn after_a_refusal_there_is_silence_until_the_client_starts_again() -> Result<(), String> {
    let (mut state, mut rx, ann) = sets_out(false).await?;
    for sequence in [0, 50, 51, 52, 0, 1] {
        asks(&mut state, ANN, (Direction::East, false), sequence);
    }
    state.run_tick(0.05).await;
    assert_eq!(answers(&mut rx), (vec![0, 0, 1], vec![50]));
    assert_eq!(went(&state, ann)?, 3);
    Ok(())
}

/// A step that something stops took no time: whoever pushes against a wall is not held when the
/// way opens.
#[tokio::test]
async fn a_blocked_step_costs_nothing() -> Result<(), String> {
    let (mut state, mut rx, ann) = sets_out(false).await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let does = |action| GameCommand::PerformAction { actor: bob, action };
    run(&mut state, does(PhysicalAction::Grapple { target: ann }))?;
    for _ in 0..20 {
        asks(&mut state, ANN, (Direction::East, true), 0);
    }
    state.run_tick(0.05).await;
    let (taken, refused) = answers(&mut rx);
    assert_eq!((taken.len(), refused.len()), (0, 20));
    run(&mut state, does(PhysicalAction::LetGo))?;
    for sequence in 0..=u8::try_from(BURST).unwrap_or(0) {
        asks(&mut state, ANN, (Direction::East, true), sequence);
    }
    state.run_tick(0.05).await;
    assert_eq!(went(&state, ann)?, BURST);
    assert_eq!(state.metrics.steps_held, 1);
    Ok(())
}

/// The shard puts the player somewhere, and what it had asked for from where it was is forgotten.
#[tokio::test]
async fn whoever_is_put_somewhere_takes_no_step_held_before() -> Result<(), String> {
    let (mut state, mut rx, ann) = sets_out(false).await?;
    for sequence in 0..10 {
        asks(&mut state, ANN, (Direction::East, true), sequence);
    }
    state.run_tick(0.05).await;
    let snapshot = state.world.mobile_snapshot(ann);
    let snapshot = snapshot.map_err(|e| e.to_string())?;
    state.send_draw_game_player(ANN, &snapshot).await;
    sent(&mut rx);
    for _ in 0..20 {
        state.run_tick(0.05).await;
    }
    assert_eq!(answers(&mut rx), (vec![], vec![]));
    assert_eq!(went(&state, ann)?, BURST);
    Ok(())
}
