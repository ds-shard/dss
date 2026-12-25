//! Windows the shard draws on the client (RFC-0010 §2): a tree of widgets, what changes in it,
//! and what the player does with it. All of it rides in `0xBF`, for sessions that negotiated
//! [`Capabilities::UI_TREE`](uo_types::Capabilities::UI_TREE).
//!
//! Numbers are big-endian; a text is its length in bytes (`u16`) and UTF-8. The byte layout is in
//! RFC-0010 §2, with what a change does to an open window. Encoder and decoder hold each widget
//! tree they see to the same limits ([`UI_MAX_NODES`] and the rest), so what one writes the other
//! takes, and reading stops at the first that is broken, before anything of that size is stored.
//! They see one packet: that a change fits the open window is for whoever opened it to keep.

use std::collections::BTreeSet;

use uo_types::packet_table::{UI_EVENT_SUBCOMMAND, UI_UPDATE_SUBCOMMAND};

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// Most widgets a window may have, and so any part put into one.
pub const UI_MAX_NODES: usize = 512;
/// Most widgets one inside the other, the outermost included.
pub const UI_MAX_DEPTH: usize = 8;
/// Longest text of a widget or a title, in bytes of UTF-8.
pub const UI_MAX_TEXT: usize = 512;
/// Most changes to a window in one packet.
pub const UI_MAX_CHANGES: usize = 256;

/// Server op: a window opens, or another takes the place of the one with its number.
const OPEN: u8 = 1;
/// Server op: parts of an open window change.
const CHANGE: u8 = 2;
/// Server op: a window closes.
const CLOSE: u8 = 3;

/// Change: a widget, with all it holds, takes the place of the one with its number.
const REPLACE: u8 = 1;
/// Change: a widget goes into a row or a column.
const INSERT: u8 = 2;
/// Change: a widget goes, with all it holds.
const REMOVE: u8 = 3;

/// Client op: the player closed the window.
const CLOSED: u8 = 1;
/// Client op: the player pressed a button.
const PRESSED: u8 = 2;

const COLUMN: u8 = 1;
const ROW: u8 = 2;
const TEXT: u8 = 3;
const BAR: u8 = 4;
const COUNTDOWN: u8 = 5;
const BUTTON: u8 = 6;

/// A widget and its number, by which changes and answers name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiNode {
    /// Not 0, and no other's in the window.
    pub id: u16,
    /// What it is.
    pub widget: UiWidget,
}

/// What a widget shows, or holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiWidget {
    /// Widgets one below the other.
    Column(Vec<UiNode>),
    /// Widgets side by side.
    Row(Vec<UiNode>),
    /// A text.
    Text(String),
    /// How full something is: `value` of `max`, which is not 0 and no less than `value`.
    Bar {
        /// How much there is.
        value: u32,
        /// How much there can be.
        max: u32,
    },
    /// A time that runs down to 0. The client counts, so the shard sends it once.
    Countdown {
        /// Seconds left as it is sent.
        seconds: u32,
    },
    /// A button with a text on it.
    Button(String),
}

/// One change to an open window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiChange {
    /// This widget, with all it holds, takes the place of the one with its number.
    Replace(UiNode),
    /// `node` goes into the row or column `parent`.
    Insert {
        /// The row or column.
        parent: u16,
        /// How many of its widgets come before it.
        at: u16,
        /// The new widget.
        node: UiNode,
    },
    /// The widget with this number goes, with all it holds.
    Remove(u16),
}

/// What the shard tells a client about its windows: `0xBF` sub [`UI_UPDATE_SUBCOMMAND`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiUpdate {
    /// Shows a window, in place of the open one with the same number, if any.
    Open {
        /// Its number, by which the shard and the client name it from then on.
        window: u32,
        /// What stands on its frame.
        title: String,
        /// What it holds.
        root: UiNode,
    },
    /// Changes an open window, one change after the other.
    Change {
        /// Which.
        window: u32,
        /// At least one.
        changes: Vec<UiChange>,
    },
    /// Takes a window away.
    Close {
        /// Which.
        window: u32,
    },
}

/// What a player did with a window: `0xBF` sub [`UI_EVENT_SUBCOMMAND`]. The client may send
/// anything here: the shard checks it against the windows it opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEvent {
    /// It closed the window.
    Closed {
        /// Which.
        window: u32,
    },
    /// It pressed a button.
    Pressed {
        /// The window it is in.
        window: u32,
        /// The button.
        node: u16,
    },
}

fn refused(field: &'static str, value: usize) -> ProtocolError {
    ProtocolError::FieldOutOfRange {
        field,
        value: u32::try_from(value).unwrap_or(u32::MAX),
    }
}

/// `count` as the wire carries it, if it is at most `most`.
fn counted(field: &'static str, count: usize, most: usize) -> Result<u16, ProtocolError> {
    let wire = u16::try_from(count).ok().filter(|_| count <= most);
    wire.ok_or_else(|| refused(field, count))
}

/// The numbers met so far in one tree.
#[derive(Default)]
struct Numbers(BTreeSet<u16>);

impl Numbers {
    /// Takes the widget `id`, which lies in `depth` others.
    fn take(&mut self, id: u16, depth: usize) -> Result<(), ProtocolError> {
        if depth >= UI_MAX_DEPTH {
            return Err(refused("ui widget depth", depth));
        }
        if self.0.len() >= UI_MAX_NODES {
            return Err(refused("ui widget count", self.0.len() + 1));
        }
        if id == 0 || !self.0.insert(id) {
            return Err(refused("ui widget number", id.into()));
        }
        Ok(())
    }
}

fn check_bar(value: u32, max: u32) -> Result<(), ProtocolError> {
    if max == 0 || value > max {
        return Err(ProtocolError::FieldOutOfRange {
            field: "ui bar",
            value,
        });
    }
    Ok(())
}

fn read_text(r: &mut PacketReader<'_>) -> Result<String, ProtocolError> {
    let len = usize::from(r.read_u16_be()?);
    counted("ui text length", len, UI_MAX_TEXT)?;
    let text = std::str::from_utf8(r.read_bytes(len)?);
    let text = text.map_err(|err| refused("ui text that is not UTF-8", err.valid_up_to()))?;
    Ok(text.to_string())
}

fn write_text(w: &mut PacketWriter, text: &str) -> Result<(), ProtocolError> {
    w.write_u16_be(counted("ui text length", text.len(), UI_MAX_TEXT)?);
    w.write_bytes(text.as_bytes());
    Ok(())
}

fn read_node(
    r: &mut PacketReader<'_>,
    numbers: &mut Numbers,
    depth: usize,
) -> Result<UiNode, ProtocolError> {
    let id = r.read_u16_be()?;
    numbers.take(id, depth)?;
    let kind = r.read_u8()?;
    let widget = match kind {
        COLUMN | ROW => {
            let count = r.read_u16_be()?;
            let mut held = Vec::new();
            for _ in 0..count {
                held.push(read_node(r, numbers, depth + 1)?);
            }
            if kind == COLUMN {
                UiWidget::Column(held)
            } else {
                UiWidget::Row(held)
            }
        }
        TEXT => UiWidget::Text(read_text(r)?),
        BAR => {
            let (value, max) = (r.read_u32_be()?, r.read_u32_be()?);
            check_bar(value, max)?;
            UiWidget::Bar { value, max }
        }
        COUNTDOWN => UiWidget::Countdown {
            seconds: r.read_u32_be()?,
        },
        BUTTON => UiWidget::Button(read_text(r)?),
        other => return Err(refused("ui widget kind", other.into())),
    };
    Ok(UiNode { id, widget })
}

fn write_node(
    w: &mut PacketWriter,
    node: &UiNode,
    numbers: &mut Numbers,
    depth: usize,
) -> Result<(), ProtocolError> {
    numbers.take(node.id, depth)?;
    w.write_u16_be(node.id);
    match &node.widget {
        UiWidget::Column(held) | UiWidget::Row(held) => {
            let column = matches!(node.widget, UiWidget::Column(_));
            w.write_u8(if column { COLUMN } else { ROW });
            w.write_u16_be(counted("ui widget count", held.len(), UI_MAX_NODES)?);
            for node in held {
                write_node(w, node, numbers, depth + 1)?;
            }
        }
        UiWidget::Text(text) => {
            w.write_u8(TEXT);
            write_text(w, text)?;
        }
        &UiWidget::Bar { value, max } => {
            check_bar(value, max)?;
            w.write_u8(BAR);
            w.write_u32_be(value);
            w.write_u32_be(max);
        }
        &UiWidget::Countdown { seconds } => {
            w.write_u8(COUNTDOWN);
            w.write_u32_be(seconds);
        }
        UiWidget::Button(text) => {
            w.write_u8(BUTTON);
            write_text(w, text)?;
        }
    }
    Ok(())
}

fn read_change(r: &mut PacketReader<'_>) -> Result<UiChange, ProtocolError> {
    let node = |r: &mut PacketReader<'_>| read_node(r, &mut Numbers::default(), 0);
    match r.read_u8()? {
        REPLACE => node(r).map(UiChange::Replace),
        INSERT => Ok(UiChange::Insert {
            parent: r.read_u16_be()?,
            at: r.read_u16_be()?,
            node: node(r)?,
        }),
        REMOVE => r.read_u16_be().map(UiChange::Remove),
        other => Err(refused("ui change", other.into())),
    }
}

fn write_change(w: &mut PacketWriter, change: &UiChange) -> Result<(), ProtocolError> {
    match change {
        UiChange::Replace(node) => {
            w.write_u8(REPLACE);
            write_node(w, node, &mut Numbers::default(), 0)
        }
        UiChange::Insert { parent, at, node } => {
            w.write_u8(INSERT);
            w.write_u16_be(*parent);
            w.write_u16_be(*at);
            write_node(w, node, &mut Numbers::default(), 0)
        }
        UiChange::Remove(id) => {
            w.write_u8(REMOVE);
            w.write_u16_be(*id);
            Ok(())
        }
    }
}

/// Nothing may follow a packet that is read to its end.
fn at_end(r: &PacketReader<'_>) -> Result<(), ProtocolError> {
    match r.remaining() {
        0 => Ok(()),
        more => Err(refused("ui bytes past the end", more)),
    }
}

/// Reads what follows the `0xBF` [`UI_UPDATE_SUBCOMMAND`].
pub(crate) fn decode_update(r: &mut PacketReader<'_>) -> Result<UiUpdate, ProtocolError> {
    let op = r.read_u8()?;
    let window = r.read_u32_be()?;
    let update = match op {
        OPEN => UiUpdate::Open {
            window,
            title: read_text(r)?,
            root: read_node(r, &mut Numbers::default(), 0)?,
        },
        CHANGE => {
            let count = usize::from(r.read_u16_be()?);
            if count == 0 || count > UI_MAX_CHANGES {
                return Err(refused("ui change count", count));
            }
            let mut changes = Vec::new();
            for _ in 0..count {
                changes.push(read_change(r)?);
            }
            UiUpdate::Change { window, changes }
        }
        CLOSE => UiUpdate::Close { window },
        other => return Err(refused("ui update", other.into())),
    };
    at_end(r)?;
    Ok(update)
}

/// Encodes what the shard tells a client about its windows.
pub(crate) fn encode_update(update: &UiUpdate) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 256);
    w.write_u16_be(UI_UPDATE_SUBCOMMAND);
    match update {
        UiUpdate::Open {
            window,
            title,
            root,
        } => {
            w.write_u8(OPEN);
            w.write_u32_be(*window);
            write_text(&mut w, title)?;
            write_node(&mut w, root, &mut Numbers::default(), 0)?;
        }
        UiUpdate::Change { window, changes } => {
            let count = counted("ui change count", changes.len(), UI_MAX_CHANGES)?;
            if count == 0 {
                return Err(refused("ui change count", 0));
            }
            w.write_u8(CHANGE);
            w.write_u32_be(*window);
            w.write_u16_be(count);
            for change in changes {
                write_change(&mut w, change)?;
            }
        }
        UiUpdate::Close { window } => {
            w.write_u8(CLOSE);
            w.write_u32_be(*window);
        }
    }
    w.finish()
}

/// Reads what follows the `0xBF` [`UI_EVENT_SUBCOMMAND`].
pub(crate) fn decode_event(r: &mut PacketReader<'_>) -> Result<UiEvent, ProtocolError> {
    let op = r.read_u8()?;
    let window = r.read_u32_be()?;
    let event = match op {
        CLOSED => UiEvent::Closed { window },
        PRESSED => UiEvent::Pressed {
            window,
            node: r.read_u16_be()?,
        },
        other => return Err(refused("ui event", other.into())),
    };
    at_end(r)?;
    Ok(event)
}

/// Encodes what a player did with a window.
pub(crate) fn encode_event(event: UiEvent) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 12);
    w.write_u16_be(UI_EVENT_SUBCOMMAND);
    match event {
        UiEvent::Closed { window } => {
            w.write_u8(CLOSED);
            w.write_u32_be(window);
        }
        UiEvent::Pressed { window, node } => {
            w.write_u8(PRESSED);
            w.write_u32_be(window);
            w.write_u16_be(node);
        }
    }
    w.finish()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::ClientVersion;

    use super::*;
    use crate::{
        ClientPacket, ServerPacket, decode_client_packet, decode_server_packet,
        encode_client_packet, encode_server_packet,
    };

    fn node(id: u16, widget: UiWidget) -> UiNode {
        UiNode { id, widget }
    }

    fn text(id: u16, text: &str) -> UiNode {
        node(id, UiWidget::Text(text.to_string()))
    }

    /// One widget of each kind.
    fn root() -> UiNode {
        let hour = UiWidget::Row(vec![
            text(3, "Portal azul — fecha em"),
            node(4, UiWidget::Countdown { seconds: 599 }),
        ]);
        let held = vec![
            node(2, hour),
            node(5, UiWidget::Bar { value: 3, max: 6 }),
            node(6, UiWidget::Button("Descer".to_string())),
            node(7, UiWidget::Column(Vec::new())),
        ];
        node(1, UiWidget::Column(held))
    }

    fn open(root: UiNode) -> UiUpdate {
        UiUpdate::Open {
            window: 0x0102_0304,
            title: "Labirinto".to_string(),
            root,
        }
    }

    fn encode(update: &UiUpdate) -> Result<Vec<u8>, ProtocolError> {
        encode_server_packet(&ServerPacket::Ui(update.clone()))
    }

    fn decode(wire: &[u8]) -> Result<ServerPacket, ProtocolError> {
        decode_server_packet(wire, ClientVersion::DEFAULT_CLASSIC_UO)
    }

    /// `body` after the `0xBF` header and `subcommand`.
    fn frame(subcommand: u16, body: &[u8]) -> Vec<u8> {
        let mut w = PacketWriter::dynamic(0xBF, 16);
        w.write_u16_be(subcommand);
        w.write_bytes(body);
        w.finish().expect("a frame")
    }

    /// Whole it comes back as it was, and cut short anywhere it is refused.
    fn there_and_back(update: UiUpdate) {
        let wire = encode(&update).expect("encode");
        for cut in 5..wire.len() {
            assert!(decode(&wire[..cut]).is_err(), "cut at {cut}: {update:?}");
        }
        let mut longer = wire.clone();
        longer.push(0);
        assert!(decode(&longer).is_err(), "a byte too many: {update:?}");
        assert_eq!(decode(&wire), Ok(ServerPacket::Ui(update)));
    }

    #[test]
    fn a_window_goes_there_and_back() {
        there_and_back(open(root()));
        there_and_back(UiUpdate::Close { window: 9 });
        there_and_back(UiUpdate::Change {
            window: 9,
            changes: vec![
                UiChange::Replace(text(3, "")),
                UiChange::Insert {
                    parent: 7,
                    at: 0,
                    node: root(),
                },
                UiChange::Remove(6),
            ],
        });
    }

    /// The bytes RFC-0010 §2 promises the client.
    #[test]
    fn the_layout_is_the_documented_one() {
        let window = UiUpdate::Open {
            window: 7,
            title: "Hi".to_string(),
            root: node(
                1,
                UiWidget::Row(vec![node(2, UiWidget::Countdown { seconds: 60 })]),
            ),
        };
        let wire = encode(&window).expect("encode");
        #[rustfmt::skip]
        let expected = [
            0xBF, 0, 26, 0x4E, 0x58, 1, 0, 0, 0, 7, 0, 2, b'H', b'i',
            0, 1, 2, 0, 1,
            0, 2, 5, 0, 0, 0, 60,
        ];
        assert_eq!(wire, expected);
        let change = UiUpdate::Change {
            window: 7,
            changes: vec![UiChange::Remove(2)],
        };
        let wire = encode(&change).expect("encode");
        assert_eq!(
            wire,
            [0xBF, 0, 15, 0x4E, 0x58, 2, 0, 0, 0, 7, 0, 1, 3, 0, 2]
        );

        let kinds = vec![
            node(2, UiWidget::Column(Vec::new())),
            node(3, UiWidget::Text("é".to_string())),
            node(4, UiWidget::Bar { value: 1, max: 258 }),
            node(5, UiWidget::Button("x".to_string())),
        ];
        let change = UiUpdate::Change {
            window: 7,
            changes: vec![
                UiChange::Replace(node(1, UiWidget::Row(kinds))),
                UiChange::Insert {
                    parent: 2,
                    at: 3,
                    node: node(6, UiWidget::Countdown { seconds: 1 }),
                },
            ],
        };
        let wire = encode(&change).expect("encode");
        #[rustfmt::skip]
        let expected = [
            0xBF, 0, 59, 0x4E, 0x58, 2, 0, 0, 0, 7, 0, 2,
            1, 0, 1, 2, 0, 4,
            0, 2, 1, 0, 0,
            0, 3, 3, 0, 2, 0xC3, 0xA9,
            0, 4, 4, 0, 0, 0, 1, 0, 0, 1, 2,
            0, 5, 6, 0, 1, b'x',
            2, 0, 2, 0, 3, 0, 6, 5, 0, 0, 0, 1,
        ];
        assert_eq!(wire, expected);
        let close = encode(&UiUpdate::Close { window: 7 }).expect("encode");
        assert_eq!(close, [0xBF, 0, 10, 0x4E, 0x58, 3, 0, 0, 0, 7]);
    }

    #[test]
    fn what_a_player_does_goes_there_and_back() {
        let press = UiEvent::Pressed { window: 7, node: 6 };
        let wire = encode_client_packet(&ClientPacket::Ui(press)).expect("encode");
        assert_eq!(wire, [0xBF, 0, 12, 0x4E, 0x59, 2, 0, 0, 0, 7, 0, 6]);
        let closed = UiEvent::Closed { window: 7 };
        let wire = encode_client_packet(&ClientPacket::Ui(closed)).expect("encode");
        assert_eq!(wire, [0xBF, 0, 10, 0x4E, 0x59, 1, 0, 0, 0, 7]);
        for event in [press, UiEvent::Closed { window: u32::MAX }] {
            let wire = encode_client_packet(&ClientPacket::Ui(event)).expect("encode");
            assert_eq!(decode_client_packet(&wire), Ok(ClientPacket::Ui(event)));
            for cut in 5..wire.len() {
                assert!(decode_client_packet(&wire[..cut]).is_err(), "cut at {cut}");
            }
            let mut longer = wire;
            longer.push(0);
            assert!(decode_client_packet(&longer).is_err());
        }
        let unknown = frame(UI_EVENT_SUBCOMMAND, &[3, 0, 0, 0, 7]);
        assert!(decode_client_packet(&unknown).is_err());
    }

    /// A window one of the limits forbids is refused by who writes it and by who reads it.
    #[test]
    fn both_ends_hold_a_window_to_its_limits() {
        let many = |count: u16| {
            let held = (2..=count).map(|id| text(id, "")).collect();
            open(node(1, UiWidget::Column(held)))
        };
        let deep = |depth: u16| {
            let innermost = text(depth, "");
            open(
                (1..depth)
                    .rev()
                    .fold(innermost, |held, id| node(id, UiWidget::Row(vec![held]))),
            )
        };
        let long = |len: usize| open(text(1, &"x".repeat(len)));
        there_and_back(deep(8));
        for largest in [many(512), long(512)] {
            let wire = encode(&largest).expect("encode");
            assert_eq!(decode(&wire), Ok(ServerPacket::Ui(largest)));
        }
        let twice = node(1, UiWidget::Row(vec![text(2, ""), text(2, "")]));
        let change = |changes| UiUpdate::Change { window: 7, changes };
        for wrong in [
            many(513),
            deep(9),
            long(513),
            open(twice),
            open(text(0, "")),
            open(node(1, UiWidget::Bar { value: 0, max: 0 })),
            open(node(1, UiWidget::Bar { value: 7, max: 6 })),
            change(Vec::new()),
            change(vec![UiChange::Remove(1); 257]),
        ] {
            assert!(encode(&wrong).is_err(), "{wrong:?}");
        }

        let why = |body: &[u8]| match decode(&frame(UI_UPDATE_SUBCOMMAND, body)) {
            Err(ProtocolError::FieldOutOfRange { field, .. }) => field,
            Err(ProtocolError::UnexpectedEof { .. }) => "cut short",
            other => panic!("{body:?}: {other:?}"),
        };
        let nine_deep: Vec<u8> = (1..=9).flat_map(|id| [0, id, ROW, 0, 1]).collect();
        let crowd = |first: u16, count: u16| {
            let texts = (first..first + count).flat_map(|id| {
                let [high, low] = id.to_be_bytes();
                [high, low, TEXT, 0, 0]
            });
            let [high, low] = count.to_be_bytes();
            [0, 1, COLUMN, high, low].into_iter().chain(texts).collect()
        };
        for (root, field) in [
            (nine_deep, "ui widget depth"),
            (crowd(2, 512), "ui widget count"),
            (crowd(1, 1), "ui widget number"),
            (vec![0, 0, TEXT, 0, 0], "ui widget number"),
            (vec![0, 1, 7, 0, 0], "ui widget kind"),
            (vec![0, 1, TEXT, 2, 1], "ui text length"),
            (vec![0, 1, TEXT, 0, 1, 0xFF], "ui text that is not UTF-8"),
            (vec![0, 1, BAR, 0, 0, 0, 0, 0, 0, 0, 0], "ui bar"),
            (vec![0, 1, ROW, 0xFF, 0xFF], "cut short"),
        ] {
            let body = [&[OPEN, 0, 0, 0, 7, 0, 0], root.as_slice()].concat();
            assert_eq!(why(&body), field);
        }
        assert_eq!(why(&[4, 0, 0, 0, 7]), "ui update");
        assert_eq!(why(&[CHANGE, 0, 0, 0, 7, 0, 0]), "ui change count");
        assert_eq!(why(&[CHANGE, 0, 0, 0, 7, 1, 1]), "ui change count");
        assert_eq!(why(&[CHANGE, 0, 0, 0, 7, 0, 1, 4]), "ui change");
    }
}
