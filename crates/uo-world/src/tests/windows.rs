//! The windows of the Labyrinth's hours, of how an explorer stands, of its bestiary and of its
//! account's dead, on a client that draws them (`windows.rs`, `sheets.rs`, RFC-0010 §2).

use std::collections::{BTreeMap, BTreeSet};

use super::feats::fells;
use super::floor1::replays;
use super::law::spawn_player;
use super::portals::{ANN, plaza, run, sent};
use super::rescue::sends;
use super::*;
use crate::food::TICKS_PER_SECOND;
use crate::guide::HOW_I_STAND;
use crate::sheets::{BACK, BESTIARY, EPITAPHS, ON, TALES};
use crate::windows::Window;
use crate::windows::tests::apply;
use uo_ecsr::{BLUE_CLOSES_TICKS, RED_CLOSES_TICKS, RED_OPENS_TICKS, Said, Stance, TaleKind};
use uo_protocol::{UiEvent, UiNode, UiUpdate, UiWidget};

const LABYRINTH: u32 = Window::Labyrinth.number();
const PROGRESS: u32 = Window::Progress.number();
const BESTIARIES: u32 = Window::Bestiary.number();
const DEAD: u32 = Window::Epitaphs.number();
const TOLD: u32 = Window::Tales.number();

/// What a client shows, and how often it was told to change it.
#[derive(Default)]
pub(super) struct Screen {
    pub(super) windows: BTreeMap<u32, UiNode>,
    pub(super) updates: usize,
    /// How many widgets were changed in open windows.
    changes: usize,
    /// The system messages, in order.
    pub(super) lines: Vec<String>,
}

impl Screen {
    /// Takes in what `ANN` was sent since the last look.
    pub(super) fn look(&mut self, rx: &mut mpsc::Receiver<NetCommand>) -> Result<(), String> {
        for (_, packet) in sent(rx).into_iter().filter(|(who, _)| *who == ANN) {
            match packet {
                ServerPacket::UnicodeMessage { text, .. } => self.lines.push(text),
                ServerPacket::Ui(update) => {
                    let wire = uo_protocol::encode_server_packet(&ServerPacket::Ui(update.clone()));
                    wire.map_err(|refused| format!("{update:?}: {refused}"))?;
                    self.updates += 1;
                    match update {
                        UiUpdate::Open { window, root, .. } => {
                            self.windows.insert(window, root);
                        }
                        UiUpdate::Change { window, changes } => {
                            let root = self.windows.get_mut(&window);
                            let root = root.ok_or("no window to change")?;
                            self.changes += changes.len();
                            for change in &changes {
                                apply(root, change)?;
                            }
                        }
                        // The shard's answer to a player that closed one comes too.
                        UiUpdate::Close { window } => {
                            self.windows.remove(&window);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// What `window` reads as, a line for each widget of its outermost column. The columns of a
    /// table are read across, cell by cell, and a bar as `value/max`.
    pub(super) fn reads(&self, window: u32) -> Vec<String> {
        fn cell(node: &UiNode) -> String {
            match &node.widget {
                UiWidget::Text(text) => text.clone(),
                UiWidget::Button(caption) => format!("<{caption}>"),
                UiWidget::Bar { value, max } => format!("{value}/{max}"),
                UiWidget::Countdown { seconds } => format!("{seconds}s"),
                UiWidget::Row(held) | UiWidget::Column(held) => {
                    held.iter().map(cell).collect::<Vec<_>>().join(" | ")
                }
            }
        }
        let held = |node: &UiNode| match &node.widget {
            UiWidget::Row(held) | UiWidget::Column(held) => held.clone(),
            _ => Vec::new(),
        };
        let lines = self.windows.get(&window).map(held).unwrap_or_default();
        let lines = lines.iter().flat_map(|line| {
            let columns: Vec<_> = held(line).iter().map(held).collect();
            match columns.first().map_or(0, Vec::len) {
                0 => vec![cell(line)],
                deep => (0..deep)
                    .map(|nth| {
                        let across = columns.iter().filter_map(|column| column.get(nth));
                        across.map(cell).collect::<Vec<_>>().join(" | ")
                    })
                    .collect(),
            }
        });
        lines.collect()
    }

    /// Each line of the Labyrinth's window with the minutes its countdown was sent with, if it
    /// has one.
    fn rows(&self) -> Vec<(String, Option<u32>)> {
        let root = self.windows.get(&LABYRINTH);
        let Some(UiWidget::Column(rows)) = root.map(|root| &root.widget) else {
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

/// Lets the time go by to a tick before `tick` of the timetable, and plays on for over a second.
async fn at_mark(state: &mut ShardState, tick: u64) {
    state.elapsed += tick - 1 - state.tick;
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
    assert_eq!((screen.updates, screen.changes), (4, 6));

    // The shard stalls and skips a minute, which the client counted all the same.
    state.elapsed += 60 * TICKS_PER_SECOND;
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    assert_eq!((screen.updates, screen.changes), (5, 8), "both countdowns");

    // Whoever leaves the world leaves no window behind.
    state.session_to_serial.remove(&ANN);
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    assert_eq!(screen.windows, BTreeMap::new());
    Ok(())
}

/// The button answers as the word does, as long as the window is open; whatever else a client
/// makes up does nothing.
#[tokio::test]
async fn a_button_counts_only_in_an_open_window() -> Result<(), String> {
    let (mut state, mut rx) = with_windows().await?;
    let mut screen = Screen::default();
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
    assert!(screen.windows.keys().eq(&[LABYRINTH]));
    sends(&mut state, ANN, right.clone()).await;
    screen.look(&mut rx)?;
    assert!(screen.windows.keys().eq(&[LABYRINTH, PROGRESS]));
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0, "and the log knows nothing of windows");

    let closed = UiEvent::Closed { window: LABYRINTH };
    sends(&mut state, ANN, ClientPacket::Ui(closed)).await;
    let closed = UiEvent::Closed { window: PROGRESS };
    sends(&mut state, ANN, ClientPacket::Ui(closed)).await;
    sends(&mut state, ANN, right).await;
    let start = state.world.active_cycle().ok_or("a cycle")?.1.start_tick;
    at_mark(&mut state, start + BLUE_CLOSES_TICKS).await;
    let updates = screen.updates;
    screen.look(&mut rx)?;
    assert_eq!(screen.lines, Vec::<String>::new());
    let heard = screen.updates - updates;
    assert_eq!(heard, 2, "that each is closed, and no more of them");

    // One that opens as the player closes the one before it is closed as well.
    types(&mut state, "[labyrinth").await;
    types(&mut state, "[labyrinth").await;
    let closed = UiEvent::Closed { window: LABYRINTH };
    sends(&mut state, ANN, ClientPacket::Ui(closed)).await;
    screen.look(&mut rx)?;
    assert_eq!(screen.windows, BTreeMap::new());
    Ok(())
}

/// The sheet shows how the explorer stands, and goes on showing it: an essence it takes in comes
/// with a table, and leads to the other two windows.
#[tokio::test]
async fn the_explorers_sheet_keeps_up_with_it() -> Result<(), String> {
    let (mut state, mut rx) = with_windows().await?;
    let ann = *state.session_to_serial.get(&ANN).ok_or("Ann")?;
    let press = |node| {
        ClientPacket::Ui(UiEvent::Pressed {
            window: PROGRESS,
            node,
        })
    };
    let mut screen = Screen::default();
    types(&mut state, "[progress").await;
    screen.look(&mut rx)?;
    let mut sheet = vec![
        "Nível 1 | 0/5 | 0 de 5 de experiência",
        "Poder da alma | 15/15 | 15 de 15",
        "Quedas que você ainda aguenta: 3 de 3",
        "Ciclos no Labirinto: 0; seguidos sem cair: 0",
        "Essências: 0 de 1",
        "<Bestiário> | <Epitáfios> | <Boatos>",
    ];
    assert_eq!(screen.reads(PROGRESS), sheet);

    // With nothing to show there is no window, and the answer is said.
    sends(&mut state, ANN, press(BESTIARY)).await;
    sends(&mut state, ANN, press(EPITAPHS)).await;
    screen.look(&mut rx)?;
    assert!(screen.windows.keys().eq(&[PROGRESS]));
    assert_eq!(
        std::mem::take(&mut screen.lines),
        [
            "Your bestiary is empty: kill a creature of the Labyrinth.",
            "No explorer of your account has died for good."
        ]
    );

    let goblin = crate::Content::test_embedded()
        .catalog
        .essence("Essence_Goblin_Green");
    run(&mut state, goblin.ok_or("a goblin's essence")?.define())?;
    let (facet, pos) = state.world.entity_placement(ann).ok_or("a place")?;
    let drop = GameCommand::SpawnEssenceDrop {
        prefab: "Essence_Goblin_Green".to_string(),
        facet,
        pos,
        expires_tick: 1_000_000,
    };
    let essence = run(&mut state, drop)?.ok_or("an essence")?;
    let explorer = ann;
    run(&mut state, GameCommand::AbsorbEssence { explorer, essence })?;
    let tame = GameCommand::AdvanceEssenceTaming {
        explorer,
        essence,
        delta: 250,
    };
    run(&mut state, tame)?;
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    sheet[4] = "Essências: 1 de 1";
    sheet.insert(5, "Criatura | Grau | Cor | Domada | Poder");
    sheet.insert(6, "desconhecida | 9 | green | 250/1000 | \"essência 0\"");
    let reads = screen.reads(PROGRESS);
    sheet[1] = reads.get(1).ok_or("soul power")?;
    assert_eq!(reads, sheet);

    // Whose it is shows once the account has killed one.
    let species_prefab = "Essence_Goblin_Green".to_string();
    let kill = GameCommand::CountSpeciesKill {
        explorer,
        species_prefab,
    };
    run(&mut state, kill)?;
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    let reads = screen.reads(PROGRESS);
    assert_eq!(reads[6], "a goblin | 9 | green | 250/1000 | \"essência 0\"");
    assert_eq!(screen.lines, Vec::<String>::new());
    Ok(())
}

/// A table is turned a page at a time and around, and what changes on the page that is open is
/// sent alone. The account's dead come the same way.
#[tokio::test]
async fn the_bestiary_is_turned_a_page_at_a_time() -> Result<(), String> {
    let (mut state, mut rx) = with_windows().await?;
    let ann = *state.session_to_serial.get(&ANN).ok_or("Ann")?;
    let kills = |state: &mut ShardState, essence: &str| {
        let kill = GameCommand::CountSpeciesKill {
            explorer: ann,
            species_prefab: essence.to_string(),
        };
        run(state, kill)
    };
    let kinds = &crate::Content::test_embedded().catalog.essences;
    let kinds: Vec<_> = kinds.iter().take(10).collect();
    for kind in &kinds {
        run(&mut state, kind.define())?;
        kills(&mut state, &kind.id)?;
    }

    let mut screen = Screen::default();
    types(&mut state, "[bestiary").await;
    screen.look(&mut rx)?;
    let first = screen.reads(BESTIARIES);
    let head = "Espécie | Grau | Vida | Dano | Essência | Pedras | Mortes";
    assert_eq!(first.first().map(String::as_str), Some(head));
    assert_eq!(first.len(), 1 + 8 + 1, "{first:?}");
    assert_eq!(first[9], "<Voltar> | 1 de 2 | <Avançar>");
    let press = |node| {
        ClientPacket::Ui(UiEvent::Pressed {
            window: BESTIARIES,
            node,
        })
    };
    sends(&mut state, ANN, press(ON)).await;
    screen.look(&mut rx)?;
    let second = screen.reads(BESTIARIES);
    assert_eq!(second.len(), 1 + 2 + 1, "{second:?}");
    assert_eq!(second[3], "<Voltar> | 2 de 2 | <Avançar>");
    let lines = first[1..9].iter().chain(&second[1..3]);
    let listed: BTreeSet<&String> = lines.collect();
    assert_eq!(listed.len(), 10, "each species once");
    for (node, there) in [(ON, &first), (BACK, &second), (BACK, &first)] {
        sends(&mut state, ANN, press(node)).await;
        screen.look(&mut rx)?;
        assert_eq!(&screen.reads(BESTIARIES), there);
    }

    // One more of a species on this page: its count, and no other widget.
    let mut kinds: Vec<&str> = kinds.iter().map(|kind| kind.id.as_str()).collect();
    kinds.sort_unstable();
    kills(&mut state, kinds[0])?;
    let changes = screen.changes;
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    let line = &screen.reads(BESTIARIES)[1];
    assert!(
        line.ends_with(" | 2") && first[1].ends_with(" | 1"),
        "{line}"
    );
    assert_eq!(screen.changes, changes + 1);

    // An explorer of the account that is dead for good.
    fells(&mut state, ann, "a ghoul")?;
    types(&mut state, "[epitaphs").await;
    screen.look(&mut rx)?;
    let dead = screen.reads(DEAD);
    let head = "Nome | Nível | Ciclos | Onde caiu | Quem matou";
    assert_eq!(dead.first().map(String::as_str), Some(head));
    assert!(dead[1].starts_with("Ann | ") && dead[1].ends_with(" | a ghoul"));
    assert_eq!(dead.len(), 2, "a table of one page has no buttons");
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// The tales the player was told, each with who says so and who denies it. A new word shows
/// within a second, and nothing says whether any of it happened.
#[tokio::test]
async fn the_tales_one_was_told_are_listed_with_who_says_so() -> Result<(), String> {
    let (mut state, mut rx) = with_windows().await?;
    let ann = *state.session_to_serial.get(&ANN).ok_or("Ann")?;
    let mut screen = Screen::default();
    types(&mut state, "[tales").await;
    screen.look(&mut rx)?;
    assert_eq!(screen.lines, ["Ninguém contou nada a você."]);

    let mut people = Vec::new();
    for (n, name) in (51..).zip(["Bob", "Cid", "Dee", "Eve", "Fay"]) {
        people.push(spawn_player(&mut state, n, name, SessionId(n))?);
    }
    let tell = |state: &mut ShardState, teller, hearers, said, stance| {
        state.tick += 1;
        let tick = state.tick;
        run(
            state,
            GameCommand::Tell {
                teller,
                hearers,
                said,
                stance,
                tick,
            },
        )
    };
    let said = |kind, about, against| Said {
        kind,
        about,
        against,
    };
    let &[bob, cid, dee, eve, fay] = people.as_slice() else {
        return Err("five people".to_string());
    };
    let murder = said(TaleKind::Murder, bob, cid);
    tell(&mut state, cid, vec![ann], murder, Stance::Vouches)?;
    let attack = said(TaleKind::Assault, eve, ann);
    tell(&mut state, ann, vec![], attack, Stance::Swears)?;

    let sheet = ClientPacket::Ui(UiEvent::Pressed {
        window: PROGRESS,
        node: TALES,
    });
    types(&mut state, "[progress").await;
    sends(&mut state, ANN, sheet).await;
    screen.look(&mut rx)?;
    let head = "O que dizem | Quem diz | Quem nega";
    let eves = "Eve attacked Ann. | você | ninguém";
    let told = [head, eves, "Bob murdered Cid. | Cid | ninguém"];
    assert_eq!(screen.reads(TOLD), told);

    for (teller, stance) in [
        (bob, Stance::Denies),
        (dee, Stance::Vouches),
        (eve, Stance::Vouches),
        (fay, Stance::Vouches),
    ] {
        tell(&mut state, teller, vec![ann], murder, stance)?;
    }
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
    screen.look(&mut rx)?;
    let bobs = "Bob murdered Cid. | Cid, Dee, Eve e mais 1 | Bob";
    assert_eq!(screen.reads(TOLD), [head, bobs, eves], "the news first");

    let session = state.sessions.get_mut(&ANN).ok_or("a session")?;
    session.capabilities = Capabilities::default();
    screen.lines.clear();
    types(&mut state, "[tales").await;
    screen.look(&mut rx)?;
    let bobs = "Bob murdered Cid. Quem diz: Cid, Dee, Eve e mais 1. Quem nega: Bob.";
    let eves = "Eve attacked Ann. Quem diz: você.";
    assert_eq!(screen.lines, [bobs, eves]);
    Ok(())
}
