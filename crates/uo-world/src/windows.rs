//! The windows the shard draws on a client that can (RFC-0010 §2, [`Capabilities::UI_TREE`]).
//!
//! What a window shows follows from the world alone. While one is open its page is made again
//! once a second, and the client is sent what is no longer as it was last told ([`changes`]):
//! nothing at all while only time went by, for the client counts down by itself. Which windows are
//! open is the session's, like its open containers: never in the world, saved or logged.
//!
//! What a player does with one is checked against what its client was last sent, on the tick, like
//! any other packet. A button does what a word the player could have typed does.

use tracing::debug;
use uo_net::SessionId;
use uo_protocol::{ServerPacket, UI_MAX_CHANGES, UiChange, UiEvent, UiNode, UiUpdate, UiWidget};
use uo_types::{Capabilities, Serial};

use crate::food::TICKS_PER_SECOND;
use crate::guide;
use crate::state::ShardState;

/// The windows there are. A client has at most one of each open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Window {
    /// The hours of the portals and floors (`guide.rs`).
    Labyrinth,
}

impl Window {
    /// Its number on the wire.
    pub(crate) const fn number(self) -> u32 {
        match self {
            Self::Labyrinth => 1,
        }
    }

    fn numbered(number: u32) -> Option<Self> {
        [Self::Labyrinth]
            .into_iter()
            .find(|window| window.number() == number)
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Labyrinth => "The Labyrinth",
        }
    }
}

/// An open window, as its client was last told it is.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    root: UiNode,
    /// The tick its countdowns are of.
    tick: u64,
}

impl Shown {
    /// Whether the client sees a button numbered `id`.
    fn has_button(&self, id: u16) -> bool {
        fn within(node: &UiNode, id: u16) -> bool {
            match &node.widget {
                UiWidget::Column(held) | UiWidget::Row(held) => {
                    held.iter().any(|it| within(it, id))
                }
                UiWidget::Button(_) => node.id == id,
                _ => false,
            }
        }
        within(&self.root, id)
    }

    /// What makes the window it is into `page`, made on `tick`: as few widgets as differ.
    ///
    /// A widget keeps its number and the row or column it is in from one page to the next, or the
    /// client would be told of two with one number.
    fn changes(&self, page: &UiNode, tick: u64) -> Vec<UiChange> {
        let mut changes = Vec::new();
        self.differ(&self.root, page, tick, &mut changes);
        changes
    }

    fn differ(&self, old: &UiNode, new: &UiNode, tick: u64, changes: &mut Vec<UiChange>) {
        use UiWidget::{Column, Countdown, Row};
        match (&old.widget, &new.widget) {
            (Column(before), Column(after)) | (Row(before), Row(after))
                if in_one_order(before, after) =>
            {
                let gone = before.iter().filter(|it| find(after, it.id).is_none());
                changes.extend(gone.map(|it| UiChange::Remove(it.id)));
                for (at, node) in (0..).zip(after) {
                    match find(before, node.id) {
                        Some(old) => self.differ(old, node, tick, changes),
                        None => changes.push(UiChange::Insert {
                            parent: new.id,
                            at,
                            node: node.clone(),
                        }),
                    }
                }
            }
            // The client counted down from what it was sent. Both are rounded up to a second.
            (&Countdown { seconds: sent }, &Countdown { seconds: left }) => {
                let gone_by = tick.saturating_sub(self.tick);
                let shown = (u64::from(sent) * TICKS_PER_SECOND).saturating_sub(gone_by);
                if shown.abs_diff(u64::from(left) * TICKS_PER_SECOND) >= TICKS_PER_SECOND {
                    changes.push(UiChange::Replace(new.clone()));
                }
            }
            (before, after) if before == after => {}
            _ => changes.push(UiChange::Replace(new.clone())),
        }
    }
}

fn find(held: &[UiNode], id: u16) -> Option<&UiNode> {
    held.iter().find(|node| node.id == id)
}

/// Whether the widgets two rows share stand in the same order in both.
fn in_one_order(before: &[UiNode], after: &[UiNode]) -> bool {
    let kept = before.iter().filter(|it| find(after, it.id).is_some());
    let still = after.iter().filter(|it| find(before, it.id).is_some());
    kept.map(|it| it.id).eq(still.map(|it| it.id))
}

impl ShardState {
    /// Opens `window` for the player of `mobile`, or shows it afresh. `false` when its client
    /// draws no windows or there is nothing to show, so it has to be told some other way.
    pub(crate) async fn open_window(&mut self, mobile: Serial, window: Window) -> bool {
        let Some(&session) = self.serial_to_session.get(&mobile) else {
            return false;
        };
        let Some(state) = self.sessions.get_mut(&session) else {
            return false;
        };
        if !state.capabilities.contains(Capabilities::UI_TREE) {
            return false;
        }
        self.show_window(session, window, true).await;
        let state = self.sessions.get(&session);
        state.is_some_and(|state| state.windows.contains_key(&window))
    }

    /// Once a second, tells every client what changed in the windows it has open.
    pub(crate) async fn run_windows(&mut self) {
        if !self.tick.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        let open = self.sessions.iter().flat_map(|(&session, state)| {
            let windows = state.windows.keys();
            windows.map(move |&window| (session, window))
        });
        for (session, window) in open.collect::<Vec<_>>() {
            self.show_window(session, window, false).await;
        }
    }

    /// Brings `window` on the client of `session` up to date: opens it if it is not open or is to be
    /// shown `afresh`, changes what differs, or closes it once there is nothing to show.
    async fn show_window(&mut self, session: SessionId, window: Window, afresh: bool) {
        let page = self.page(session, window);
        let tick = self.tick;
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        let number = window.number();
        let shown = state.windows.remove(&window);
        let update = match (page, shown) {
            (None, None) => return,
            (None, Some(_)) => UiUpdate::Close { window: number },
            (Some(root), shown) => {
                let shown = shown.filter(|_| !afresh);
                let changes = shown.as_ref().map(|shown| shown.changes(&root, tick));
                if let (Some([]), Some(shown)) = (changes.as_deref(), shown) {
                    state.windows.insert(window, shown);
                    return;
                }
                let page = Shown {
                    root: root.clone(),
                    tick,
                };
                state.windows.insert(window, page);
                match changes.filter(|changes| changes.len() <= UI_MAX_CHANGES) {
                    Some(changes) => UiUpdate::Change {
                        window: number,
                        changes,
                    },
                    None => UiUpdate::Open {
                        window: number,
                        title: window.title().to_string(),
                        root,
                    },
                }
            }
        };
        self.send_packet(session, ServerPacket::Ui(update)).await;
    }

    /// What `window` shows the player of `session` now, if anything.
    fn page(&self, session: SessionId, window: Window) -> Option<UiNode> {
        let mobile = *self.session_to_serial.get(&session)?;
        let place = self.world.mobile_snapshot(mobile).ok()?;
        match window {
            Window::Labyrinth => self.labyrinth_page(place.facet),
        }
    }

    /// The player of `session` closed a window, or pressed a button in one.
    pub(crate) async fn handle_ui_event(&mut self, session: SessionId, event: UiEvent) {
        let (UiEvent::Closed { window: number } | UiEvent::Pressed { window: number, .. }) = event;
        let window = Window::numbered(number);
        let windows = self.sessions.get_mut(&session).map(|it| &mut it.windows);
        let (Some(window), Some(windows)) = (window, windows) else {
            debug!(?session, ?event, "no such window");
            return;
        };
        let UiEvent::Pressed { node, .. } = event else {
            windows.remove(&window);
            return;
        };
        let there = windows.get(&window).is_some_and(|it| it.has_button(node));
        let mobile = self.session_to_serial.get(&session).copied();
        match (window, node, mobile.filter(|_| there)) {
            (Window::Labyrinth, guide::HOW_I_STAND, Some(mobile)) => {
                self.answer_explorer(mobile, "[progress").await;
            }
            _ => debug!(?session, ?event, "no such button"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
pub(crate) mod tests {
    use super::*;
    use crate::creatures::mix;

    /// What a client makes of `change`: the reading of RFC-0010 §2 the tests hold the shard to.
    pub(crate) fn apply(root: &mut UiNode, change: &UiChange) -> Result<(), String> {
        fn held(node: &mut UiNode) -> Option<&mut Vec<UiNode>> {
            match &mut node.widget {
                UiWidget::Column(held) | UiWidget::Row(held) => Some(held),
                _ => None,
            }
        }
        fn at(node: &mut UiNode, id: u16) -> Option<&mut UiNode> {
            if node.id == id {
                return Some(node);
            }
            held(node)?.iter_mut().find_map(|it| at(it, id))
        }
        fn remove(node: &mut UiNode, id: u16) -> bool {
            let Some(held) = held(node) else {
                return false;
            };
            let before = held.len();
            held.retain(|it| it.id != id);
            held.len() < before || held.iter_mut().any(|it| remove(it, id))
        }
        let done = match change {
            UiChange::Replace(new) => at(root, new.id).map(|old| *old = new.clone()).is_some(),
            UiChange::Insert {
                parent,
                at: nth,
                node,
            } => {
                let row = at(root, *parent).and_then(held);
                let row = row.filter(|row| usize::from(*nth) <= row.len());
                row.map(|row| row.insert((*nth).into(), node.clone()))
                    .is_some()
            }
            UiChange::Remove(id) => remove(root, *id),
        };
        done.then_some(())
            .ok_or_else(|| format!("{change:?} in {root:?}"))
    }

    /// A page of up to eight widgets in up to three rows, each in its place whenever it is there.
    fn page(seed: u64) -> UiNode {
        let bit = |nth: u64| !mix(seed ^ mix(nth)).is_multiple_of(3);
        let widget = |id: u16| {
            let roll = mix(seed.wrapping_mul(31) ^ u64::from(id));
            match roll % 4 {
                0 => UiWidget::Text(format!("{}", roll / 4 % 2)),
                1 => UiWidget::Countdown { seconds: 60 },
                2 => UiWidget::Button("press".to_string()),
                _ => UiWidget::Bar { value: 1, max: 2 },
            }
        };
        let row = |nth: u16| {
            let held = (1..4).map(|it| nth * 10 + it).filter(|&id| bit(id.into()));
            let mut held: Vec<UiNode> = held
                .map(|id| UiNode {
                    id,
                    widget: widget(id),
                })
                .collect();
            if mix(seed ^ u64::from(nth)).is_multiple_of(5) {
                held.reverse();
            }
            UiNode {
                id: nth * 10,
                widget: UiWidget::Row(held),
            }
        };
        let rows = (1..4).filter(|&nth| bit(u64::from(nth) * 100)).map(row);
        UiNode {
            id: 1,
            widget: UiWidget::Column(rows.collect()),
        }
    }

    /// Whatever two pages are, the changes from one to the other make the client's window the new
    /// one, and there are none only between two that are alike.
    #[test]
    fn a_client_that_applies_the_changes_sees_the_new_page() {
        for seed in 0..2_000 {
            let (old, new) = (page(seed), page(seed + 1));
            let shown = Shown {
                root: old.clone(),
                tick: 0,
            };
            assert_eq!(shown.changes(&old, 0), []);
            let changes = shown.changes(&new, 0);
            assert_eq!(changes.is_empty(), old == new);
            let mut client = old;
            for change in &changes {
                apply(&mut client, change).expect("a change that fits");
            }
            assert_eq!(client, new, "seed {seed}");
        }
    }

    /// Time that goes by is no change; a time put off or brought forward is.
    #[test]
    fn a_countdown_is_sent_again_only_when_it_is_wrong() {
        let countdown = |ends: u64, tick: u64| UiNode {
            id: 1,
            widget: UiWidget::Countdown {
                seconds: u32::try_from((ends - tick).div_ceil(TICKS_PER_SECOND)).expect("short"),
            },
        };
        for ends in 1_000..1_040 {
            for sent in [0, 7, 19] {
                let shown = Shown {
                    root: countdown(ends, sent),
                    tick: sent,
                };
                for now in sent..ends {
                    assert_eq!(shown.changes(&countdown(ends, now), now), []);
                }
                let late = countdown(ends + 2 * TICKS_PER_SECOND, 500);
                assert_eq!(shown.changes(&late, 500), [UiChange::Replace(late.clone())]);
                // Set back to what it was sent with, long after.
                let again = shown.root.clone();
                assert_eq!(
                    shown.changes(&again, 500),
                    [UiChange::Replace(again.clone())]
                );
                // It ended, and the client shows that it did.
                assert_eq!(shown.changes(&countdown(ends, ends), ends + 500), []);
            }
        }
    }
}
