//! The window of the Labyrinth's hours, on a client that draws the shard's windows
//! (`windows.rs`, RFC-0010 §2).

use super::floor1::replays;
use super::portals::{ANN, plaza, sent};
use super::rescue::sends;
use super::*;
use crate::food::TICKS_PER_SECOND;
use crate::guide::HOW_I_STAND;
use crate::windows::Window;
use crate::windows::tests::apply;
use uo_ecsr::{BLUE_CLOSES_TICKS, RED_CLOSES_TICKS, RED_OPENS_TICKS};
use uo_protocol::{UiEvent, UiNode, UiUpdate, UiWidget};

const LABYRINTH: u32 = Window::Labyrinth.number();

/// What a client shows, and how often it was told to change it.
#[derive(Default)]
struct Screen {
    window: Option<UiNode>,
    updates: usize,
    /// The system messages, in order.
    lines: Vec<String>,
}

impl Screen {
    /// Takes in what `ANN` was sent since the last look.
    fn look(&mut self, rx: &mut mpsc::Receiver<NetCommand>) -> Result<(), String> {
        for (_, packet) in sent(rx).into_iter().filter(|(who, _)| *who == ANN) {
            match packet {
                ServerPacket::UnicodeMessage { text, .. } => self.lines.push(text),
                ServerPacket::Ui(update) => {
                    self.updates += 1;
                    match update {
                        UiUpdate::Open { window, root, .. } => {
                            assert_eq!(window, LABYRINTH);
                            self.window = Some(root);
                        }
                        UiUpdate::Change { window, changes } => {
                            assert_eq!(window, LABYRINTH);
                            let root = self.window.as_mut().ok_or("no window to change")?;
                            for change in &changes {
                                apply(root, change)?;
                            }
                        }
                        UiUpdate::Close { .. } => self.window = None,
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Each line of the window with the minutes its countdown was sent with, if it has one.
    fn rows(&self) -> Vec<(String, Option<u32>)> {
        let Some(UiWidget::Column(rows)) = self.window.as_ref().map(|root| &root.widget) else {
            return Vec::new();
        };
        let row = |node: &UiNode| {
            let UiWidget::Row(held) = &node.widget else {
                return None;
            };
            let what = held.iter().find_map(|it| match &it.widget {
                UiWidget::Text(text) => Some(text.clone()),
                _ => None,
            })?;
            let left = held.iter().find_map(|it| match it.widget {
                UiWidget::Countdown { seconds } => Some(seconds.div_ceil(60)),
                _ => None,
            });
            Some((what, left))
        };
        rows.iter().filter_map(row).collect()
    }
}

async fn types(state: &mut ShardState, text: &str) {
    state
        .handle_unicode_speech(ANN, 0, 0, 3, "ENU".to_string(), text.to_string())
        .await;
}

/// Goes to `tick` of the timetable, a tick before it, and plays on for over a second.
async fn at_mark(state: &mut ShardState, tick: u64) {
    state.tick = tick - 1;
    for _ in 0..=TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
}

/// `ANN` on the plaza, with a client that draws windows.
async fn with_windows() -> Result<(ShardState, mpsc::Receiver<NetCommand>), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let ann = state.sessions.get_mut(&ANN).ok_or("a session")?;
    ann.capabilities = Capabilities::UI_TREE;
    let _ = sent(&mut rx);
    Ok((state, rx))
}

#[tokio::test]
async fn the_labyrinths_window_follows_the_timetable() -> Result<(), String> {
    let (mut state, mut rx) = with_windows().await?;
    let start = state.world.active_cycle().ok_or("a cycle")?.1.start_tick;
    let mut screen = Screen::default();
    types(&mut state, "[labyrinth").await;
    screen.look(&mut rx)?;
    let row = |what: &str, minutes: Option<u32>| (what.to_string(), minutes);
    let floor = row("Floor 1 casts everyone out in", Some(120));
    let red = row("The Red portal opens in", Some(50));
    assert_eq!(
        screen.rows(),
        [
            row("The Blue portal closes in", Some(10)),
            red.clone(),
            floor.clone()
        ]
    );
    assert_eq!(screen.lines, Vec::<String>::new(), "the window says it all");

    // The client counts by itself: a minute costs nothing.
    for _ in 0..60 * TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    assert_eq!(screen.updates, 1);

    at_mark(&mut state, start + BLUE_CLOSES_TICKS).await;
    screen.look(&mut rx)?;
    let blue = row("The Blue portal opens in", Some(110));
    assert_eq!(screen.rows(), [blue.clone(), red, floor.clone()]);
    assert_eq!(screen.updates, 2, "one packet, with that line alone");
    at_mark(&mut state, start + RED_OPENS_TICKS).await;
    screen.look(&mut rx)?;
    let red = row("The Red portal closes in", Some(10));
    assert_eq!(screen.rows(), [blue.clone(), red, floor.clone()]);
    at_mark(&mut state, start + RED_CLOSES_TICKS).await;
    screen.look(&mut rx)?;
    let red = row("The Red portal is shut until the next cycle", None);
    assert_eq!(screen.rows(), [blue, red, floor]);
    assert_eq!(screen.updates, 4);

    // Whoever leaves the world leaves no window behind.
    state.session_to_serial.remove(&ANN);
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    assert!(screen.window.is_none());
    Ok(())
}

/// The button answers as the word does, as long as the window is open; whatever else a client
/// makes up does nothing.
#[tokio::test]
async fn a_button_counts_only_in_an_open_window() -> Result<(), String> {
    let (mut state, mut rx) = with_windows().await?;
    let mut screen = Screen::default();
    types(&mut state, "[progress").await;
    screen.look(&mut rx)?;
    let progress = std::mem::take(&mut screen.lines);
    assert!(!progress.is_empty());

    let press = |window, node| ClientPacket::Ui(UiEvent::Pressed { window, node });
    let right = press(LABYRINTH, HOW_I_STAND);
    sends(&mut state, ANN, right.clone()).await;
    types(&mut state, "[labyrinth").await;
    for wrong in [
        press(LABYRINTH, 1),
        press(LABYRINTH, 11),
        press(LABYRINTH, 0),
        press(LABYRINTH, u16::MAX),
        press(LABYRINTH + 1, HOW_I_STAND),
        ClientPacket::Ui(UiEvent::Closed { window: u32::MAX }),
    ] {
        sends(&mut state, ANN, wrong).await;
    }
    screen.look(&mut rx)?;
    assert_eq!(screen.lines, Vec::<String>::new());
    assert!(screen.window.is_some());
    sends(&mut state, ANN, right.clone()).await;
    screen.look(&mut rx)?;
    assert_eq!(std::mem::take(&mut screen.lines), progress);
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0, "and the log knows nothing of windows");

    let closed = UiEvent::Closed { window: LABYRINTH };
    sends(&mut state, ANN, ClientPacket::Ui(closed)).await;
    sends(&mut state, ANN, right).await;
    let start = state.world.active_cycle().ok_or("a cycle")?.1.start_tick;
    at_mark(&mut state, start + BLUE_CLOSES_TICKS).await;
    let updates = screen.updates;
    screen.look(&mut rx)?;
    assert_eq!(screen.lines, Vec::<String>::new());
    assert_eq!(screen.updates, updates, "it hears no more of the window");
    Ok(())
}
