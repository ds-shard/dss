//! The day of the townsfolk (RFC-0018 §1): where each is by the hour, who holds it back, and how
//! players find it.

use super::plaza::{PLAZA, shard};
use super::portals::{ANN, run, sent};
use super::*;
use crate::DEFAULT_SPEECH_RANGE;
use crate::command::CommandRules;
use crate::creatures::WAKE_RANGE;
use crate::npcs;
use crate::plaza::play_rafdonia_plaza;
use crate::replay::replay;
use crate::routines::Activity;
use crate::sky::time_at;

/// Ticks of an hour of the world.
const HOUR: u64 = 6_000;
/// Ticks between two looks of the scheduler.
const LOOK: u64 = 200;

/// The first tick after `after` at which it is `hour` and a half on the plaza of `state`: past
/// how late anybody may be.
fn half_past(state: &ShardState, hour: u8) -> Result<u64, String> {
    let (facet, at) = state.config.spawn;
    (state.tick + 1..=state.tick + 24 * HOUR + 100)
        .find(|&tick| time_at(tick, facet, at.x) == (hour, 30))
        .ok_or_else(|| format!("no {hour}:30"))
}

/// The plaza with no Labyrinth by it, so that nothing but the hour rules the day.
fn quiet() -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial), String> {
    let (mut state, rx, ann) = shard()?;
    state.config.labyrinth = None;
    Ok((state, rx, ann))
}

/// Leaps to half past `hour` and plays a tick there.
async fn at_hour(state: &mut ShardState, hour: u8) -> Result<(), String> {
    state.tick = half_past(state, hour)?;
    state.run_tick(0.05).await;
    Ok(())
}

/// Whoever keeps the post of `role`, and that post.
fn keeper(state: &ShardState, role: NpcRole) -> Result<(Serial, Point3D), String> {
    npcs::at_their_posts(&state.world, &state.config.npcs)
        .into_iter()
        .map(|(npc, post)| (npc, &state.config.npcs[post]))
        .find(|(_, post)| post.role == Some(role))
        .map(|(npc, post)| (npc, post.home))
        .ok_or_else(|| format!("no {role:?}"))
}

fn pos(state: &ShardState, mobile: Serial) -> Result<Point3D, String> {
    let snapshot = state.world.mobile_snapshot(mobile);
    Ok(snapshot.map_err(|e| e.to_string())?.pos)
}

/// `(dx, dy)` from the middle of the plaza.
fn off((dx, dy): (i16, i16)) -> Point3D {
    let (x, y) = (PLAZA.x, PLAZA.y);
    Point3D::new(x.saturating_add_signed(dx), y.saturating_add_signed(dy), 0)
}

fn go(state: &mut ShardState, mobile: Serial, to: Point3D) -> Result<(), String> {
    let facet = Facet::Felucca;
    run(state, GameCommand::Teleport { mobile, facet, to })?;
    Ok(())
}

/// What `ANN` was told since the last look, by whom.
fn heard(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<(Serial, String)> {
    let lines = sent(rx).into_iter().filter(|(who, _)| *who == ANN);
    lines
        .filter_map(|(_, packet)| match packet {
            ServerPacket::UnicodeMessage { serial, text, .. } => Some((serial, text)),
            _ => None,
        })
        .collect()
}

/// What `ANN` hears back after saying `text`.
async fn asks(state: &mut ShardState, rx: &mut mpsc::Receiver<NetCommand>, text: &str) -> String {
    let _ = heard(rx);
    state
        .handle_unicode_speech(ANN, 0, 0, 3, "PTB".to_string(), text.to_string())
        .await;
    let answers = heard(rx).into_iter().filter(|(_, line)| line != text);
    answers
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Every place of a routine is a tile of its own that nothing of the plaza takes, on the open
/// ground around it, and whoever sits at the inn is heard by the others there.
#[test]
fn everybody_has_a_seat_and_a_bed_of_its_own() {
    let mut config = ShardConfig::default();
    play_rafdonia_plaza(&mut config, PLAZA);
    let posts: Vec<&str> = config.npcs.iter().map(|npc| npc.key.as_str()).collect();
    let mut taken: Vec<Point3D> = config.npcs.iter().map(|npc| npc.home).collect();
    taken.extend(config.items.iter().map(|item| item.at));
    taken.extend([PLAZA, off((-3, 0)), off((3, 0)), off((2, 0))]);
    assert_eq!(config.routines.len(), posts.len(), "nobody works all day");
    let mut seats = Vec::new();
    for routine in &config.routines {
        assert!(posts.contains(&routine.who.as_str()), "{}", routine.who);
        let mut places: Vec<Point3D> = routine.shifts.iter().map(|shift| shift.at).collect();
        places.dedup();
        for place in places {
            assert!(!taken.contains(&place), "{}: {place:?}", routine.who);
            assert!(place.chebyshev_distance(PLAZA) <= 24, "{place:?}");
            taken.push(place);
        }
        let company = routine
            .shifts
            .iter()
            .filter(|s| s.activity == Activity::Company);
        seats.extend(company.map(|shift| shift.at));
    }
    for seat in &seats {
        let apart = seats.iter().map(|other| seat.chebyshev_distance(*other));
        assert!(apart.max() <= Some(DEFAULT_SPEECH_RANGE), "{seat:?}");
    }

    config = ShardConfig {
        keep_posts: true,
        ..ShardConfig::default()
    };
    play_rafdonia_plaza(&mut config, PLAZA);
    assert!(config.routines.is_empty());
}

#[tokio::test]
async fn the_townsfolk_work_eat_sit_together_and_sleep() -> Result<(), String> {
    let (mut state, _rx, ann) = quiet()?;
    // Nobody is there to see it, so everybody simply is where the hour has it.
    go(&mut state, ann, Point3D::new(3_000, 3_000, 0))?;
    let away = |state: &ShardState| -> Result<Vec<String>, String> {
        let mut away = Vec::new();
        for (npc, post) in npcs::at_their_posts(&state.world, &state.config.npcs) {
            let rule = &state.config.npcs[post];
            if pos(state, npc)? != rule.home {
                away.push(rule.key.as_str().to_string());
            }
        }
        away.sort_unstable();
        Ok(away)
    };
    for (hour, gone) in [
        (9, &[][..]),
        (10, &["exchange_broker", "tax_collector"]),
        (12, &[]),
        (14, &["apothecary", "banker", "priest"]),
        (17, &["innkeeper"]),
    ] {
        at_hour(&mut state, hour).await?;
        assert_eq!(away(&state)?, gone, "at {hour}:30");
    }
    at_hour(&mut state, 20).await?;
    assert_eq!(away(&state)?.len(), 9, "all but the innkeeper");
    let (innkeeper, _) = keeper(&state, NpcRole::Innkeeper)?;
    let (priest, _) = keeper(&state, NpcRole::Priest)?;
    assert_eq!(state.earshot(innkeeper).len(), 9, "sit where they hear it");
    assert!(state.is_awake_somebody(priest));

    at_hour(&mut state, 23).await?;
    assert!(state.is_asleep(priest) && !state.is_awake_somebody(priest));
    assert!(state.earshot(innkeeper).is_empty(), "the night is quiet");
    assert!(!state.is_asleep(innkeeper), "the inn is open late");
    at_hour(&mut state, 9).await?;
    assert!(!state.is_asleep(priest));
    Ok(())
}

/// Who a player sees goes on foot and says where to, and does its work wherever it is.
#[tokio::test]
async fn who_is_seen_walks_there_and_still_serves() -> Result<(), String> {
    let (mut state, mut rx, ann) = quiet()?;
    go(&mut state, ann, off((-4, 1)))?;
    at_hour(&mut state, 16).await?;
    let (broker, post) = keeper(&state, NpcRole::ExchangeBroker)?;
    assert_eq!(pos(&state, broker)?, post);
    go(&mut state, ann, off((-10, -2)))?;
    let _ = heard(&mut rx);
    let mut said = Vec::new();
    let mut last = post;
    let late = state.tick + 3 * HOUR;
    while last != off((0, -11)) {
        state.run_tick(0.05).await;
        let at = pos(&state, broker)?;
        assert!(at.chebyshev_distance(last) <= 1, "{last:?} to {at:?}");
        last = at;
        said.extend(heard(&mut rx).into_iter().filter(|(who, _)| *who == broker));
        assert!(state.tick < late, "at {at:?}");
    }
    assert!(
        said.iter().any(|(_, line)| line.contains("na estalagem")),
        "{said:?}"
    );
    go(&mut state, ann, off((0, -13)))?;
    let answer = asks(&mut state, &mut rx, "câmbio?").await;
    assert!(!answer.is_empty(), "the broker says its price at the inn");
    Ok(())
}

/// Whoever stands at a post keeps its keeper there, though not for ever, and a guest keeps the
/// innkeeper for as long as it rests.
#[tokio::test]
async fn nobody_leaves_whoever_waits() -> Result<(), String> {
    let (mut state, _rx, ann) = quiet()?;
    at_hour(&mut state, 14).await?;
    let (smith, post) = keeper(&state, NpcRole::Blacksmith)?;
    go(&mut state, ann, Point3D::new(post.x, post.y + 2, 0))?;
    // It eats from 15, for an hour, and has a customer all along.
    at_hour(&mut state, 15).await?;
    assert_eq!(pos(&state, smith)?, post);
    for _ in 0..2 * LOOK {
        state.run_tick(0.05).await;
    }
    assert_eq!(pos(&state, smith)?, post);
    // The evening lasts longer than its patience.
    at_hour(&mut state, 17).await?;
    at_hour(&mut state, 19).await?;
    assert_eq!(pos(&state, smith)?, post);
    at_hour(&mut state, 20).await?;
    for _ in 0..2 * LOOK {
        state.run_tick(0.05).await;
    }
    assert_ne!(pos(&state, smith)?, post);

    let (innkeeper, post) = keeper(&state, NpcRole::Innkeeper)?;
    at_hour(&mut state, 13).await?;
    super::portals::progress(&mut state, ann, |p| p.knockout_charges -= 1)?;
    go(&mut state, ann, Point3D::new(post.x + 4, post.y, 0))?;
    state.take_a_room(ann).await;
    assert!(state.world.inn_rest(ann).is_some());
    at_hour(&mut state, 17).await?;
    assert_eq!(pos(&state, innkeeper)?, post, "a guest rests");
    assert!(state.world.inn_rest(ann).is_some());
    Ok(())
}

#[tokio::test]
async fn whoever_is_asked_says_where_somebody_is() -> Result<(), String> {
    let (mut state, mut rx, ann) = quiet()?;
    go(&mut state, ann, off((2, -2)))?;
    at_hour(&mut state, 9).await?;
    for (line, answer) in [
        (
            "Onde está o ferreiro?",
            "Brom está no posto, bem aqui ao lado.",
        ),
        ("Cadê a Nadia?", "Nadia está no posto, ao sul daqui."),
        ("onde fica a estalagem", "Sou eu, bem aqui."),
        ("where is the bank", "Ruy está no posto, ao sul daqui."),
        ("onde está a rainha?", ""),
    ] {
        let told = asks(&mut state, &mut rx, line).await;
        assert!(told.ends_with(answer), "{line}: {told}");
        assert_eq!(told.is_empty(), answer.is_empty(), "{line}: {told}");
    }
    go(&mut state, ann, Point3D::new(3_000, 3_000, 0))?;
    at_hour(&mut state, 22).await?;
    go(&mut state, ann, off((2, -2)))?;
    let told = asks(&mut state, &mut rx, "onde está o ferreiro?").await;
    assert_eq!(told, "Brom foi dormir, a nordeste daqui.");
    Ok(())
}

/// Whoever comes for the Labyrinth finds everybody at its post while a portal to it is open or
/// about to be, whatever the hour.
#[tokio::test]
async fn everybody_is_at_its_post_for_the_portals() -> Result<(), String> {
    let (mut state, _rx, ann) = shard()?;
    go(&mut state, ann, Point3D::new(3_000, 3_000, 0))?;
    state.run_tick(0.05).await;
    let start = state.world.active_cycle().ok_or("a cycle")?.1.start_tick;
    let at_work = |state: &ShardState| {
        let posts = npcs::at_their_posts(&state.world, &state.config.npcs).into_iter();
        let here = posts.filter(|&(npc, post)| pos(state, npc) == Ok(state.config.npcs[post].home));
        here.count()
    };
    // The Red portal opens in the evening, and closes before the night.
    let red = start + uo_ecsr::RED_OPENS_TICKS;
    let hour = time_at(red, Facet::Felucca, PLAZA.x);
    assert!((18..22).contains(&hour.0), "{hour:?}");
    for (tick, everybody) in [
        (red - 2 * LOOK - 1_200, false),
        (red, true),
        (start + uo_ecsr::RED_CLOSES_TICKS - 1, true),
        (start + uo_ecsr::RED_CLOSES_TICKS + LOOK, false),
    ] {
        state.tick = tick;
        state.run_tick(0.05).await;
        assert_eq!(at_work(&state) == 10, everybody, "{}", tick - start);
    }
    Ok(())
}

/// Nobody left behind: on the island's own land everybody gets to its seat on foot.
#[tokio::test]
async fn on_the_island_everybody_walks_to_the_inn() -> Result<(), String> {
    let (terrain, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let plaza = island.plaza();
    let mut config = ShardConfig {
        spawn: (Facet::Felucca, plaza),
        terrain: Some(terrain),
        ..ShardConfig::default()
    };
    play_rafdonia_plaza(&mut config, plaza);
    config.labyrinth = None;
    let (mut state, _rx) = super::plaza::shard_of(config)?;
    at_hour(&mut state, 17).await?;
    let (smith, _) = keeper(&state, NpcRole::Blacksmith)?;
    let ann = super::law::spawn_player(&mut state, 1, "Ann", ANN)?;
    go(&mut state, ann, plaza)?;
    let until = state.tick + 4 * HOUR;
    let mut last = pos(&state, smith)?;
    let mut left: Vec<Serial> = npcs::at_their_posts(&state.world, &state.config.npcs)
        .into_iter()
        .map(|(npc, _)| npc)
        .collect();
    let (innkeeper, _) = keeper(&state, NpcRole::Innkeeper)?;
    left.retain(|npc| *npc != innkeeper);
    while !left.is_empty() && state.tick < until {
        state.run_tick(0.05).await;
        let at = pos(&state, smith)?;
        assert!(at.chebyshev_distance(last) <= 1, "{last:?} to {at:?}");
        last = at;
        let near: Vec<Serial> = state.earshot(innkeeper);
        left.retain(|npc| !near.contains(npc) || state.wander.is_walking(*npc));
    }
    assert!(left.is_empty(), "never came: {left:?}");
    assert!(plaza.chebyshev_distance(last) < WAKE_RANGE);
    Ok(())
}

/// A day with nobody there takes a handful of commands, and replays with no divergence.
#[tokio::test]
async fn a_day_replays_and_is_short_in_the_op_log() -> Result<(), String> {
    let (mut state, _rx, ann) = quiet()?;
    go(&mut state, ann, Point3D::new(3_000, 3_000, 0))?;
    state.run_tick(0.05).await;
    let before = state.tick;
    for hour in (0..24).map(|n| (9 + n) % 24) {
        at_hour(&mut state, hour).await?;
    }
    let logged = state.db.as_ref().ok_or("a database")?;
    let logged = logged.commands_after(before).map_err(|e| e.to_string())?;
    let moved = logged.iter().filter(|op| {
        let command = &op.record.command;
        matches!(
            command,
            GameCommand::Teleport { .. } | GameCommand::Move { .. }
        )
    });
    let moved = moved.count();
    assert!((40..=60).contains(&moved), "{moved} moves");
    let source = state.db.as_ref().ok_or("a database")?.load_replay();
    let source = source.map_err(|e| e.to_string())?.ok_or("a checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}
