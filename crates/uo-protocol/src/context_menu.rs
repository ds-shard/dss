//! Context menus (RFC-0010 §3): the client asks what may be done with what its player points at,
//! the server lists it, and the client says what was picked. All of it rides in `0xBF`.
//!
//! The list has two forms. In the classic one (`0x14`) an entry is the number of a text the client
//! has, so a menu can only say what some classic menu said. In the shard's own ([`TextMenu`]) an
//! entry is its words; it goes to a client that announced `Capabilities::MENU_TEXT`. Both number
//! their entries alike, and both are answered with the same `0x15`.

use uo_types::Serial;
use uo_types::packet_table::TEXT_MENU_SUBCOMMAND;

use crate::codec::{PacketReader, PacketWriter, ProtocolError};
use crate::{ClientPacket, ServerPacket};

/// `0xBF` sub `0x13`, from the client: the menu of a serial, please.
const ASK_SUBCOMMAND: u16 = 0x0013;
/// `0xBF` sub `0x14`, from the server: a menu, each entry the number of a text.
const MENU_SUBCOMMAND: u16 = 0x0014;
/// `0xBF` sub `0x15`, from the client: the entry picked.
const PICK_SUBCOMMAND: u16 = 0x0015;
/// The form of `0x14` whose text numbers are whole; the older one counts them from 3,000,000.
const WHOLE_NUMBERS: u16 = 2;
/// The flag of an entry that shows and cannot be picked, in both forms.
const GREY: u16 = 0x01;
/// The flags of a [`Hint`], in the form in words only.
const FIRST: u16 = 0x02;
const HOSTILE: u16 = 0x04;
const LOOK: u16 = 0x08;

/// What a client may make of an entry besides its words, sent only in the form in words. The
/// default says nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hint {
    /// It is what one key does with the thing: one entry of a menu at most, and none that spends
    /// or harms.
    pub first: bool,
    /// Whoever it is done to may take it as an attack.
    pub hostile: bool,
    /// It looks closely at the thing.
    pub look: bool,
    /// How near the player must stand, in tiles (254 at most), when that is what matters: the
    /// client may walk it there first, if the entry is grey too.
    pub reach: Option<u8>,
}

impl Hint {
    /// Its flags, with how near in the high byte, one more than it is, so that 0 says nothing.
    fn flags(self) -> u16 {
        let near = self.reach.map_or(0, |reach| reach.saturating_add(1));
        let kinds = [
            (self.first, FIRST),
            (self.hostile, HOSTILE),
            (self.look, LOOK),
        ];
        let set = kinds.into_iter().filter(|(is, _)| *is);
        set.fold(u16::from(near) << 8, |flags, (_, flag)| flags | flag)
    }

    fn from_flags(flags: u16) -> Self {
        let [near, _] = flags.to_be_bytes();
        Self {
            first: flags & FIRST != 0,
            hostile: flags & HOSTILE != 0,
            look: flags & LOOK != 0,
            reach: near.checked_sub(1),
        }
    }
}

/// One line of a menu. `T` is what it says: a text number in the classic form, else its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry<T> {
    /// What the client sends back when it is picked.
    pub index: u16,
    /// What it says.
    pub label: T,
    /// Whether it can be picked now. If not, the client draws it grey.
    pub ready: bool,
    /// What else there is to know of it. The classic form has no place for it.
    pub hint: Hint,
}

/// What may be done with `serial`, the first entry on top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu<T> {
    /// What the menu is of.
    pub serial: Serial,
    /// Its lines, at most 255.
    pub entries: Vec<MenuEntry<T>>,
}

/// A menu every client can draw.
pub type ClassicMenu = Menu<u32>;
/// A menu in the shard's own words.
pub type TextMenu = Menu<String>;

fn count_of<T>(menu: &Menu<T>) -> Result<u8, ProtocolError> {
    u8::try_from(menu.entries.len()).map_err(|_| ProtocolError::FieldOutOfRange {
        field: "0xBF menu entries",
        value: u32::try_from(menu.entries.len()).unwrap_or(u32::MAX),
    })
}

/// Refuses bytes after the end of a packet.
fn ended<T>(r: &PacketReader<'_>, read: T) -> Result<T, ProtocolError> {
    match r.remaining() {
        0 => Ok(read),
        left => Err(ProtocolError::FieldOutOfRange {
            field: "0xBF menu bytes left over",
            value: u32::try_from(left).unwrap_or(u32::MAX),
        }),
    }
}

/// Reads what a client says of menus, after the `0xBF` subcommand; `None` for another subcommand.
pub(crate) fn decode_client(
    subcommand: u16,
    r: &mut PacketReader<'_>,
) -> Result<Option<ClientPacket>, ProtocolError> {
    let packet = match subcommand {
        ASK_SUBCOMMAND => ClientPacket::MenuRequest {
            serial: r.read_serial()?,
        },
        PICK_SUBCOMMAND => ClientPacket::MenuPick {
            serial: r.read_serial()?,
            index: r.read_u16_be()?,
        },
        _ => return Ok(None),
    };
    ended(r, Some(packet))
}

/// Encodes a request for the menu of `serial`.
pub(crate) fn encode_request(serial: Serial) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 9);
    w.write_u16_be(ASK_SUBCOMMAND);
    w.write_serial(serial);
    w.finish()
}

/// Encodes the pick of the entry `index` of the menu of `serial`.
pub(crate) fn encode_pick(serial: Serial, index: u16) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 11);
    w.write_u16_be(PICK_SUBCOMMAND);
    w.write_serial(serial);
    w.write_u16_be(index);
    w.finish()
}

/// Encodes a menu in the classic form.
pub(crate) fn encode_classic(menu: &ClassicMenu) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 12 + menu.entries.len() * 8);
    w.write_u16_be(MENU_SUBCOMMAND);
    w.write_u16_be(WHOLE_NUMBERS);
    w.write_serial(menu.serial);
    w.write_u8(count_of(menu)?);
    for entry in &menu.entries {
        w.write_u32_be(entry.label);
        w.write_u16_be(entry.index);
        w.write_u16_be(if entry.ready { 0 } else { GREY });
    }
    w.finish()
}

/// The length of a label, which is never empty: a line with no words is no choice.
fn label_length(bytes: usize) -> Result<u16, ProtocolError> {
    let out_of_range = ProtocolError::FieldOutOfRange {
        field: "0xBF menu label length",
        value: u32::try_from(bytes).unwrap_or(u32::MAX),
    };
    match u16::try_from(bytes) {
        Ok(length @ 1..) => Ok(length),
        _ => Err(out_of_range),
    }
}

/// Encodes a menu in the shard's words.
pub(crate) fn encode_text(menu: &TextMenu) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 10 + menu.entries.len() * 24);
    w.write_u16_be(TEXT_MENU_SUBCOMMAND);
    w.write_serial(menu.serial);
    w.write_u8(count_of(menu)?);
    for entry in &menu.entries {
        let length = label_length(entry.label.len())?;
        let grey = if entry.ready { 0 } else { GREY };
        w.write_u16_be(entry.index);
        w.write_u16_be(grey | entry.hint.flags());
        w.write_u16_be(length);
        w.write_bytes(entry.label.as_bytes());
    }
    w.finish()
}

/// Reads a menu, after the `0xBF` subcommand; `None` for another subcommand.
pub(crate) fn decode_server(
    subcommand: u16,
    r: &mut PacketReader<'_>,
) -> Result<Option<ServerPacket>, ProtocolError> {
    let packet = match subcommand {
        MENU_SUBCOMMAND => {
            let form = r.read_u16_be()?;
            if form != WHOLE_NUMBERS {
                return Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF 0x14 form",
                    value: u32::from(form),
                });
            }
            let serial = r.read_serial()?;
            let entries = (0..r.read_u8()?)
                .map(|_| {
                    let label = r.read_u32_be()?;
                    let index = r.read_u16_be()?;
                    let ready = r.read_u16_be()? & GREY == 0;
                    Ok(MenuEntry {
                        index,
                        label,
                        ready,
                        hint: Hint::default(),
                    })
                })
                .collect::<Result<_, ProtocolError>>()?;
            ServerPacket::Menu(Menu { serial, entries })
        }
        TEXT_MENU_SUBCOMMAND => {
            let serial = r.read_serial()?;
            let entries = (0..r.read_u8()?)
                .map(|_| {
                    let index = r.read_u16_be()?;
                    let flags = r.read_u16_be()?;
                    let length = usize::from(label_length(usize::from(r.read_u16_be()?))?);
                    let label = String::from_utf8_lossy(r.read_bytes(length)?).into_owned();
                    Ok(MenuEntry {
                        index,
                        label,
                        ready: flags & GREY == 0,
                        hint: Hint::from_flags(flags),
                    })
                })
                .collect::<Result<_, ProtocolError>>()?;
            ServerPacket::TextMenu(Menu { serial, entries })
        }
        _ => return Ok(None),
    };
    ended(r, Some(packet))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::ClientVersion;

    use super::*;
    use crate::{
        decode_client_packet, decode_server_packet, encode_client_packet, encode_server_packet,
    };

    const VERSION: ClientVersion = ClientVersion::DEFAULT_CLASSIC_UO;
    const DOG: Serial = Serial::new(0x0102_0304);

    fn entry<T>(index: u16, label: T, ready: bool) -> MenuEntry<T> {
        MenuEntry {
            index,
            label,
            ready,
            hint: Hint::default(),
        }
    }

    fn menu<T>(entries: Vec<MenuEntry<T>>) -> Menu<T> {
        Menu {
            serial: DOG,
            entries,
        }
    }

    #[test]
    fn a_client_asks_and_picks() {
        for (packet, wire) in [
            (
                ClientPacket::MenuRequest { serial: DOG },
                &[0xBF, 0, 9, 0, 0x13, 1, 2, 3, 4][..],
            ),
            (
                ClientPacket::MenuPick {
                    serial: DOG,
                    index: 0x0506,
                },
                &[0xBF, 0, 11, 0, 0x15, 1, 2, 3, 4, 5, 6],
            ),
        ] {
            assert_eq!(encode_client_packet(&packet).as_deref(), Ok(wire));
            assert_eq!(decode_client_packet(wire), Ok(packet));
            for cut in 1..wire.len() {
                let mut short = wire[..cut].to_vec();
                if let Some(length) = short.get_mut(2) {
                    *length = u8::try_from(cut).expect("short");
                }
                assert!(decode_client_packet(&short).is_err(), "{cut}");
            }
            let mut long = wire.to_vec();
            long.push(0);
            long[2] += 1;
            assert!(decode_client_packet(&long).is_err());
        }
    }

    #[test]
    fn a_menu_goes_there_in_either_form() {
        let classic = menu(vec![
            entry(1, 3_006_103, true),
            entry(0x0102, 3_006_104, false),
        ]);
        let text = menu(vec![
            entry(1, "é".to_string(), true),
            entry(0x0102, "a".to_string(), false),
        ]);
        for (packet, wire) in [
            (
                ServerPacket::Menu(classic),
                &[
                    0xBF, 0, 28, 0, 0x14, 0, 2, 1, 2, 3, 4, 2, // the head and how many
                    0x00, 0x2D, 0xDE, 0x97, 0, 1, 0, 0, // "Buy"
                    0x00, 0x2D, 0xDE, 0x98, 1, 2, 0, 1, // "Sell", grey
                ][..],
            ),
            (
                ServerPacket::TextMenu(text),
                &[
                    0xBF, 0, 25, 0x4E, 0x5A, 1, 2, 3, 4, 2, // the head and how many
                    0, 1, 0, 0, 0, 2, 0xC3, 0xA9, // "é"
                    1, 2, 0, 1, 0, 1, 0x61, // "a", grey
                ],
            ),
        ] {
            assert_eq!(encode_server_packet(&packet).as_deref(), Ok(wire));
            assert_eq!(decode_server_packet(wire, VERSION), Ok(packet));
            for cut in 1..wire.len() {
                assert!(
                    decode_server_packet(&wire[..cut], VERSION).is_err(),
                    "{cut}"
                );
            }
        }
        // What a client may make of an entry besides, over the same bytes.
        let hinted = |hint, ready| {
            let entry = entry(7, "x".to_string(), ready);
            ServerPacket::TextMenu(menu(vec![MenuEntry { hint, ..entry }]))
        };
        let nothing = Hint::default();
        for (hint, ready, flags) in [
            (
                Hint {
                    first: true,
                    reach: Some(0),
                    ..nothing
                },
                true,
                [1, 2],
            ),
            (
                Hint {
                    hostile: true,
                    ..nothing
                },
                true,
                [0, 4],
            ),
            (
                Hint {
                    look: true,
                    reach: Some(12),
                    ..nothing
                },
                false,
                [13, 9],
            ),
            (
                Hint {
                    reach: Some(254),
                    ..nothing
                },
                true,
                [255, 0],
            ),
        ] {
            let packet = hinted(hint, ready);
            let wire = encode_server_packet(&packet).expect("it fits");
            assert_eq!(wire[12..14], flags);
            assert_eq!(decode_server_packet(&wire, VERSION), Ok(packet));
        }
        let wordless = ServerPacket::TextMenu(menu(vec![entry(1, String::new(), true)]));
        assert!(encode_server_packet(&wordless).is_err());
        let wordless = [
            0xBF, 0, 16, 0x4E, 0x5A, 1, 2, 3, 4, 1, // the head and how many
            0, 1, 0, 0, 0, 0, // no words
        ];
        assert!(decode_server_packet(&wordless, VERSION).is_err());
        let many = menu(vec![entry(0, 0, true); 256]);
        assert!(encode_server_packet(&ServerPacket::Menu(many)).is_err());
    }
}
