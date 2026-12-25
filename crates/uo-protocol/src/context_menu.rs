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

/// One line of a menu. `T` is what it says: a text number in the classic form, else its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry<T> {
    /// What the client sends back when it is picked.
    pub index: u16,
    /// What it says.
    pub label: T,
    /// Whether it can be picked now. If not, the client draws it grey.
    pub ready: bool,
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

/// Encodes a menu in the shard's words.
pub(crate) fn encode_text(menu: &TextMenu) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 10 + menu.entries.len() * 24);
    w.write_u16_be(TEXT_MENU_SUBCOMMAND);
    w.write_serial(menu.serial);
    w.write_u8(count_of(menu)?);
    for entry in &menu.entries {
        let length =
            u16::try_from(entry.label.len()).map_err(|_| ProtocolError::FieldOutOfRange {
                field: "0xBF menu label length",
                value: u32::try_from(entry.label.len()).unwrap_or(u32::MAX),
            })?;
        w.write_u16_be(entry.index);
        w.write_u16_be(if entry.ready { 0 } else { GREY });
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
                    let ready = r.read_u16_be()? & GREY == 0;
                    let length = usize::from(r.read_u16_be()?);
                    let label = String::from_utf8_lossy(r.read_bytes(length)?).into_owned();
                    Ok(MenuEntry {
                        index,
                        label,
                        ready,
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
            entry(0x0102, String::new(), false),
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
                    0xBF, 0, 24, 0x4E, 0x5A, 1, 2, 3, 4, 2, // the head and how many
                    0, 1, 0, 0, 0, 2, 0xC3, 0xA9, // "é"
                    1, 2, 0, 1, 0, 0, // nothing, grey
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
        let many = menu(vec![entry(0, 0, true); 256]);
        assert!(encode_server_packet(&ServerPacket::Menu(many)).is_err());
    }
}
