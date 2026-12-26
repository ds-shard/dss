//! What tells an explorer where the Labyrinth stands and what the plaza is for (`guide.rs`).

use super::portals::{ANN, both_below, plaza, run, sent};
use super::*;
use uo_ecsr::{
    BLUE_CLOSES_TICKS, FLOOR1_EXPULSION_TICKS, FLOOR2_EXPULSION_TICKS, RED_CLOSES_TICKS,
    RED_OPENS_TICKS,
};

const MINUTE: u64 = 1_200;

/// The lines `ANN` was sent since the last look, with who said them.
fn heard(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<(String, String)> {
    let lines = sent(rx).into_iter().filter(|(who, _)| *who == ANN);
    lines
        .filter_map(|(_, packet)| match packet {
            ServerPacket::UnicodeMessage { name, text, .. } => Some((name, text)),
            _ => None,
        })
        .collect()
}

/// What `ANN` hears after typing or saying `text`.
async fn says(state: &mut ShardState, rx: &mut mpsc::Receiver<NetCommand>, text: &str) -> String {
    let _ = heard(rx);
    state
        .handle_unicode_speech(ANN, 0, 0, 3, "ENU".to_string(), text.to_string())
        .await;
    let answers = heard(rx).into_iter().filter(|(_, line)| line != text);
    answers.map(|(_, line)| line).collect::<Vec<_>>().join(" ")
}

/// Goes to `tick` of the timetable, a tick before it, and plays that tick and the next.
async fn at_mark(state: &mut ShardState, tick: u64) {
    state.tick = tick - 1;
    state.run_tick(0.05).await;
    state.run_tick(0.05).await;
}

#[tokio::test]
async fn the_hour_of_the_portals_follows_the_timetable() -> Result<(), String> {
    let (mut state, mut rx, _ann, _) = plaza().await?;
    let start = state.world.active_cycle().ok_or("a cycle")?.1.start_tick;
    let hour = says(&mut state, &mut rx, "[labyrinth").await;
    assert_eq!(
        hour,
        "The Blue portal to the Labyrinth stands open on the plaza for 10 minutes more. The \
         first floor casts everyone back here in 120 minutes."
    );
    at_mark(&mut state, start + BLUE_CLOSES_TICKS).await;
    let hour = says(&mut state, &mut rx, "[Labyrinth ").await;
    assert_eq!(
        hour,
        "The Labyrinth is shut. The Red portal opens on the plaza in 40 minutes."
    );
    let _ = heard(&mut rx);
    at_mark(&mut state, start + RED_OPENS_TICKS).await;
    let opens = "The Red portal to the Labyrinth opens on the plaza.".to_string();
    let told: Vec<String> = heard(&mut rx).into_iter().map(|(_, line)| line).collect();
    assert_eq!(told.iter().filter(|line| **line == opens).count(), 1);
    let hour = says(&mut state, &mut rx, "[labyrinth").await;
    assert!(hour.starts_with("The Red portal"), "{hour}");
    at_mark(&mut state, start + RED_CLOSES_TICKS).await;
    let hour = says(&mut state, &mut rx, "[labyrinth").await;
    assert_eq!(
        hour,
        "The Labyrinth is shut. The Blue portal opens on the plaza in 60 minutes."
    );
    Ok(())
}

#[tokio::test]
async fn whoever_is_on_a_floor_hears_how_long_it_lasts() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let start = state.world.active_cycle().ok_or("a cycle")?.1.start_tick;
    both_below(&mut state, ann, bob)?;
    let hour = says(&mut state, &mut rx, "[labyrinth").await;
    assert_eq!(
        hour,
        "Floor 1 of the Labyrinth casts everyone back to the plaza in 120 minutes."
    );
    let end = start + FLOOR1_EXPULSION_TICKS;
    for (left, said) in [
        (10, "Floor 1 of the Labyrinth closes in 10 minutes."),
        (5, "Floor 1 of the Labyrinth closes in 5 minutes."),
        (1, "Floor 1 of the Labyrinth closes in 1 minute."),
    ] {
        let _ = heard(&mut rx);
        at_mark(&mut state, end - left * MINUTE).await;
        let told = heard(&mut rx);
        assert_eq!(told.iter().filter(|(_, line)| line == said).count(), 1);
    }
    // The second floor lasts an hour more.
    assert_eq!(FLOOR2_EXPULSION_TICKS - FLOOR1_EXPULSION_TICKS, 60 * MINUTE);
    Ok(())
}

/// Someone who comes in is told the hour, and the nearest of the townsfolk answers "help".
#[tokio::test]
async fn a_newcomer_is_told_where_to_go_and_whom_to_ask() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    let (facet, at) = state.config.spawn;
    for (name, role, dx) in [
        ("Livia", NpcRole::ExchangeBroker, 2),
        ("Ruy", NpcRole::Banker, 4),
    ] {
        state.config.npcs.push(NpcSpawn {
            name: name.to_string(),
            key: key_of(name),
            role: Some(role),
            body: 0x0190,
            hue: 0,
            facet,
            home: Point3D::new(at.x + dx, at.y, at.z),
            range: 0,
            outfit: Vec::new(),
            sells: Vec::new(),
            buys: Vec::new(),
        });
    }
    let posts = crate::npcs::spawn_commands(&state.world, None, &state.config.npcs);
    for post in posts {
        run(&mut state, post)?;
    }
    let _ = heard(&mut rx);
    state.enter_world(ANN, Ok(Some(ann)), 0).await;
    let told: Vec<String> = heard(&mut rx).into_iter().map(|(_, line)| line).collect();
    assert!(told.iter().any(|line| line.starts_with("The Blue portal")));
    assert!(told.iter().any(|line| line.contains("Say \"help\"")));

    let help = says(&mut state, &mut rx, "Help!").await;
    assert!(help.starts_with("Say \"exchange\""), "{help}");
    let away = GameCommand::Teleport {
        mobile: ann,
        facet,
        to: Point3D::new(at.x + 50, at.y, at.z),
    };
    run(&mut state, away)?;
    assert_eq!(says(&mut state, &mut rx, "help").await, "", "nobody near");
    Ok(())
}

/// Everyone who keeps a post says something of its own, and names the word it listens to.
#[test]
fn every_role_has_an_answer() {
    let answers: BTreeSet<&str> = NpcRole::ALL
        .iter()
        .map(|&role| crate::guide::offers(role))
        .collect();
    assert_eq!(answers.len(), NpcRole::ALL.len());
}
