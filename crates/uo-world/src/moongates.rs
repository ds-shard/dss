//! Public moongates (RFC-0024 §6): the blue gates beside the towns of Britannia that open a
//! list of the other gates and send a player to the one it picks.
//!
//! The gates are ModernUO's `PublicMoongate` lists for Trammel and Felucca, compiled in as
//! [`LISTS`]: one gate at each destination, nine on each facet. Like the doors, a gate reaches
//! a client as a `0x1A`/`0xF3` World Item with a serial past the world's own, from
//! [`FIRST_SERIAL`] up, and nothing about it is saved. Stepping onto a gate, or double-clicking
//! one within a tile, sends the gump (`0xDD`); the client's answer (`0xB1`) names a destination
//! and the shard moves the player there with the logged [`uo_ecsr::GameCommand::Teleport`].

use std::collections::BTreeSet;

use tracing::debug;
use uo_net::SessionId;
use uo_protocol::{GroundItem, ServerPacket, WorldItemLayout};
use uo_types::{Facet, Point3D, Serial};

use crate::{DEFAULT_AOI_RANGE, law, state::ShardState};

/// The serial of the first gate of the first list; gate `entry` of list `list` is
/// `FIRST_SERIAL + list * 100 + entry`. Below the doors' `0x7FFF_0000`.
pub(crate) const FIRST_SERIAL: u32 = 0x7FFE_FF00;
/// A public moongate's graphic.
pub(crate) const GRAPHIC: u16 = 0x0F6C;
/// The gump type id the gate's list goes out with, and comes back with.
pub(crate) const GUMP_ID: u32 = 0x4D47;
/// The sound when a gate opens its list (ModernUO `PublicMoongate.UseGate`).
const OPEN_SOUND: u16 = 0x020E;
/// The sound at the far gate when a player arrives (ModernUO `MoongateGump.OnResponse`).
const ARRIVAL_SOUND: u16 = 0x01FE;
/// Tiles from which a player can use a gate.
const REACH: u16 = 1;
/// How far above a player's feet a gate can be and still take it, as for a teleporter.
const REACH_ABOVE: i16 = 15;
/// Where the list opens on the screen.
const GUMP_AT: (i32, i32) = (100, 100);

/// A gate and the town it stands by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Destination {
    /// The town's name, a cliloc number.
    name: u32,
    pub(crate) at: Point3D,
}

/// The gates of one facet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GateList {
    pub(crate) facet: Facet,
    /// The facet's name on its tab, a cliloc number.
    tab: u32,
    /// The same name, drawn as the tab that is open.
    selected: u32,
    pub(crate) entries: &'static [Destination],
}

/// ModernUO's `PMList.Trammel` and `PMList.Felucca`, in the order ModernUO shows them. The
/// Magincia gate stands at 31, where `GetAverageZ` puts it on the classic map.
pub(crate) const LISTS: [GateList; 2] = [
    GateList {
        facet: Facet::Trammel,
        tab: 1_012_000,
        selected: 1_012_012,
        entries: &[
            Destination {
                name: 1_012_003,
                at: Point3D::new(4467, 1283, 5),
            }, // Moonglow
            Destination {
                name: 1_012_004,
                at: Point3D::new(1336, 1997, 5),
            }, // Britain
            Destination {
                name: 1_012_005,
                at: Point3D::new(1499, 3771, 5),
            }, // Jhelom
            Destination {
                name: 1_012_006,
                at: Point3D::new(771, 752, 5),
            }, // Yew
            Destination {
                name: 1_012_007,
                at: Point3D::new(2701, 692, 5),
            }, // Minoc
            Destination {
                name: 1_012_008,
                at: Point3D::new(1828, 2948, -20),
            }, // Trinsic
            Destination {
                name: 1_012_009,
                at: Point3D::new(643, 2067, 5),
            }, // Skara Brae
            Destination {
                name: 1_012_010,
                at: Point3D::new(3563, 2139, 31),
            }, // Magincia
            Destination {
                name: 1_078_098,
                at: Point3D::new(3450, 2677, 25),
            }, // New Haven
        ],
    },
    GateList {
        facet: Facet::Felucca,
        tab: 1_012_001,
        selected: 1_012_013,
        entries: &[
            Destination {
                name: 1_012_003,
                at: Point3D::new(4467, 1283, 5),
            }, // Moonglow
            Destination {
                name: 1_012_004,
                at: Point3D::new(1336, 1997, 5),
            }, // Britain
            Destination {
                name: 1_012_005,
                at: Point3D::new(1499, 3771, 5),
            }, // Jhelom
            Destination {
                name: 1_012_006,
                at: Point3D::new(771, 752, 5),
            }, // Yew
            Destination {
                name: 1_012_007,
                at: Point3D::new(2701, 692, 5),
            }, // Minoc
            Destination {
                name: 1_012_008,
                at: Point3D::new(1828, 2948, -20),
            }, // Trinsic
            Destination {
                name: 1_012_009,
                at: Point3D::new(643, 2067, 5),
            }, // Skara Brae
            Destination {
                name: 1_012_010,
                at: Point3D::new(3563, 2139, 31),
            }, // Magincia
            Destination {
                name: 1_019_001,
                at: Point3D::new(2711, 2234, 0),
            }, // Buccaneer's Den
        ],
    },
];

/// A gate: which list, which entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Gate {
    pub(crate) list: usize,
    pub(crate) entry: usize,
}

impl Gate {
    pub(crate) fn serial(self) -> Serial {
        let n = u32::try_from(self.list * 100 + self.entry).unwrap_or(0);
        Serial::new(FIRST_SERIAL + n)
    }

    fn destination(self) -> Option<(Facet, &'static Destination)> {
        let list = LISTS.get(self.list)?;
        Some((list.facet, list.entries.get(self.entry)?))
    }

    /// The facet and the place the gate stands at.
    pub(crate) fn place(self) -> Option<(Facet, Point3D)> {
        self.destination().map(|(facet, d)| (facet, d.at))
    }

    /// The gate a list switch id (`list * 100 + entry`) names, if one does.
    fn from_switch(id: u32) -> Option<Self> {
        let id = usize::try_from(id).ok()?;
        let gate = Self {
            list: id / 100,
            entry: id % 100,
        };
        gate.destination().map(|_| gate)
    }
}

/// The gate a serial names, if it names one.
pub(crate) fn gate_of(serial: Serial) -> Option<Gate> {
    Gate::from_switch(serial.raw().checked_sub(FIRST_SERIAL)?)
}

/// Every gate.
fn gates() -> impl Iterator<Item = Gate> {
    LISTS
        .iter()
        .enumerate()
        .flat_map(|(list, l)| (0..l.entries.len()).map(move |entry| Gate { list, entry }))
}

/// The gates of `facet` within `range` tiles of `pos`.
pub(crate) fn in_range(facet: Facet, pos: Point3D, range: u16) -> impl Iterator<Item = Gate> {
    gates().filter(move |gate| {
        gate.place().is_some_and(|(f, at)| {
            f == facet && at.x.abs_diff(pos.x) <= range && at.y.abs_diff(pos.y) <= range
        })
    })
}

/// The gate a player standing at `pos` in `facet` steps into: on that tile, from its feet up
/// to [`REACH_ABOVE`] above them.
pub(crate) fn at(facet: Facet, pos: Point3D) -> Option<Gate> {
    in_range(facet, pos, 0).find(|gate| {
        gate.place()
            .is_some_and(|(_, at)| (0..REACH_ABOVE).contains(&(i16::from(at.z) - i16::from(pos.z))))
    })
}

/// The `0xDD` layout of the list a gate on `facet` opens (ModernUO `MoongateGump`): a tab per
/// facet down the left, in [`LISTS`] order, each opening its page of radio buttons, with the
/// player's own facet's page first; OKAY (button `1`) and CANCEL (`0`). A radio's switch id is
/// `list * 100 + entry`, so the answer names a gate whatever page it was on. A murderer sees
/// only Felucca's list (ModernUO `PMList.RedLists`).
pub(crate) fn layout(facet: Facet, murderer: bool) -> String {
    let shown: Vec<usize> = (0..LISTS.len())
        .filter(|&list| allowed(list, murderer))
        .collect();
    let mut order = shown.clone();
    if let Some(own) = order.iter().position(|&l| LISTS[l].facet == facet) {
        order.swap(0, own);
    }
    let page_of = |list: usize| order.iter().position(|&l| l == list).unwrap_or(0) + 1;
    let slot_of = |list: usize| shown.iter().position(|&l| l == list).unwrap_or(0);
    let mut out = String::from("{ page 0 }{ resizepic 0 0 5054 380 280 }");
    out.push_str("{ button 10 210 4005 4007 1 0 1 }{ xmfhtmlgump 45 210 140 25 1011036 0 0 }");
    out.push_str("{ button 10 235 4005 4007 1 0 0 }{ xmfhtmlgump 45 235 140 25 1011012 0 0 }");
    out.push_str("{ xmfhtmlgump 5 5 200 20 1012011 0 0 }");
    for &list in &shown {
        let y = 35 + slot_of(list) * 25;
        out.push_str(&format!(
            "{{ button 10 {y} 2117 2118 0 {} 0 }}{{ xmfhtmlgump 30 {y} 150 20 {} 0 0 }}",
            page_of(list),
            LISTS[list].tab
        ));
    }
    for &list in &order {
        let l = &LISTS[list];
        let y = 35 + slot_of(list) * 25;
        out.push_str(&format!(
            "{{ page {} }}{{ button 10 {y} 2117 2118 0 {} 0 }}{{ xmfhtmlgump 30 {y} 150 20 {} 0 0 }}",
            page_of(list),
            page_of(list),
            l.selected
        ));
        for (entry, d) in l.entries.iter().enumerate() {
            let y = 35 + entry * 25;
            out.push_str(&format!(
                "{{ radio 200 {y} 210 211 0 {} }}{{ xmfhtmlgump 225 {y} 150 20 {} 0 0 }}",
                list * 100 + entry,
                d.name
            ));
        }
    }
    out
}

/// Whether a player may travel to list `list`'s gates: a murderer only to Felucca's.
fn allowed(list: usize, murderer: bool) -> bool {
    !murderer || LISTS.get(list).is_some_and(|l| l.facet == Facet::Felucca)
}

impl ShardState {
    /// Opens gate `gate`'s list for the player on `session`, with the gate's sound to those
    /// near it, and remembers which gate it was opened at.
    /// A criminal or a player in the heat of a fight is told why and gets no list (ModernUO
    /// `PublicMoongate.UseGate`).
    pub(crate) async fn open_moongate(&mut self, session: SessionId, gate: Gate) {
        let Some((facet, at)) = gate.place() else {
            return;
        };
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if let Some(why) = self.cannot_flee(own) {
            self.tell(session, why).await;
            return;
        }
        let murderer = law::is_murderer(&self.world, own);
        self.sessions.entry(session).or_default().moongate = Some(gate);
        self.send_packet(
            session,
            ServerPacket::CompressedGump {
                serial: gate.serial(),
                gump_id: GUMP_ID,
                x: GUMP_AT.0,
                y: GUMP_AT.1,
                layout: layout(facet, murderer),
                texts: Vec::new(),
            },
        )
        .await;
        self.sound_near(facet, at, OPEN_SOUND).await;
    }

    /// `0x06` on a gate: from within [`REACH`] it opens the list.
    pub(crate) async fn use_moongate(&mut self, session: SessionId, gate: Gate) {
        if self.near_gate(session, gate) {
            self.open_moongate(session, gate).await;
        } else {
            self.tell(session, "That is too far away.").await;
        }
    }

    /// Why `mobile` cannot leave through a gate now, if it cannot: it is a criminal, or it
    /// struck or was struck by a person in the last [`law::COMBAT_HEAT_TICKS`].
    fn cannot_flee(&self, mobile: Serial) -> Option<&'static str> {
        if self.law.is_criminal(mobile, self.tick) {
            Some("Thou'rt a criminal and cannot escape so easily.")
        } else if self.law.in_combat_heat(&self.world, mobile, self.tick) {
            Some("Wouldst thou flee during the heat of battle??")
        } else {
            None
        }
    }

    /// Whether the player on `session` stands within [`REACH`] of `gate`, on its facet.
    fn near_gate(&self, session: SessionId, gate: Gate) -> bool {
        let Some((facet, at)) = gate.place() else {
            return false;
        };
        self.session_to_serial
            .get(&session)
            .and_then(|&own| self.world.mobile_snapshot(own).ok())
            .is_some_and(|me| {
                me.facet == facet && me.pos.x.abs_diff(at.x).max(me.pos.y.abs_diff(at.y)) <= REACH
            })
    }

    /// `0xB1` to a gate's list: OKAY with a destination picked sends the player there, if it
    /// still stands by the gate the list was opened at and is not there already. Anything else
    /// (CANCEL, no pick, a list this session was never sent) closes the list and does nothing.
    pub(crate) async fn answer_moongate(
        &mut self,
        session: SessionId,
        serial: Serial,
        button: u32,
        switches: &[u32],
    ) {
        let opened = self
            .sessions
            .get_mut(&session)
            .and_then(|s| s.moongate.take());
        let Some(gate) = opened.filter(|&g| Some(g) == gate_of(serial)) else {
            debug!(?session, %serial, "0xB1 to a moongate list this session was not sent");
            return;
        };
        if button != 1 {
            return;
        }
        let Some(picked) = switches.first().and_then(|&id| Gate::from_switch(id)) else {
            return;
        };
        let Some((to_facet, to)) = picked.place() else {
            return;
        };
        if !self.near_gate(session, gate) {
            self.tell(session, "You are too far away to use the gate.")
                .await;
            return;
        }
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if !allowed(picked.list, law::is_murderer(&self.world, own)) {
            self.tell(session, "You are not allowed to travel there.")
                .await;
            return;
        }
        if let Some(why) = self.cannot_flee(own) {
            self.tell(session, why).await;
            return;
        }
        let Ok(before) = self.world.mobile_snapshot(own) else {
            return;
        };
        if before.facet == to_facet
            && before.pos.x.abs_diff(to.x).max(before.pos.y.abs_diff(to.y)) <= REACH
        {
            self.tell(session, "You are already there.").await;
            return;
        }
        let in_view_before = self.others_in_view(&before);
        let items_before: BTreeSet<Serial> = self.items_in_view(&before);
        if self
            .move_player(session, own, to_facet, to, &in_view_before, &items_before)
            .await
        {
            self.sound_near(to_facet, to, ARRIVAL_SOUND).await;
        }
    }

    /// Plays `sound` at `at` to the players near it.
    async fn sound_near(&self, facet: Facet, at: Point3D, sound: u16) {
        let near: Vec<SessionId> = self
            .world
            .mobiles_in_range(facet, at, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter_map(|mobile| self.serial_to_session.get(&mobile).copied())
            .collect();
        for session in near {
            self.send_packet(session, ServerPacket::PlaySound { sound, pos: at })
                .await;
        }
    }

    /// Sends gate `gate` as a `0x1A`/`0xF3` World Item no one can lift.
    pub(crate) async fn send_moongate(&self, session: SessionId, gate: Gate) {
        let Some((_, at)) = gate.place() else {
            return;
        };
        let layout = self
            .sessions
            .get(&session)
            .map_or(WorldItemLayout::Legacy, |s| {
                WorldItemLayout::for_version(s.client_version)
            });
        self.send_packet(
            session,
            ServerPacket::WorldItem {
                item: GroundItem {
                    serial: gate.serial(),
                    graphic: GRAPHIC,
                    amount: 1,
                    pos: at,
                    direction: 0,
                    hue: 0,
                    flags: 0,
                },
                layout,
            },
        )
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_serials_name_their_gates_and_nothing_else() {
        let all: Vec<Gate> = gates().collect();
        assert_eq!(all.len(), 18);
        for gate in &all {
            assert_eq!(gate_of(gate.serial()), Some(*gate));
            assert!(gate.serial().raw() < crate::doors::FIRST_SERIAL);
            assert!(gate.serial().is_item());
        }
        assert_eq!(
            gate_of(Serial::new(FIRST_SERIAL + 9)),
            None,
            "Trammel has nine"
        );
        assert_eq!(gate_of(Serial::new(FIRST_SERIAL + 200)), None, "two lists");
        assert_eq!(gate_of(Serial::new(FIRST_SERIAL - 1)), None);
    }

    #[test]
    fn a_player_steps_into_a_gate_at_its_height() {
        let britain = Point3D::new(1336, 1997, 5);
        let gate = Gate { list: 1, entry: 1 };
        assert_eq!(at(Facet::Felucca, britain), Some(gate));
        assert_eq!(at(Facet::Felucca, Point3D::new(1336, 1997, 0)), Some(gate));
        assert_eq!(at(Facet::Felucca, Point3D::new(1336, 1997, 6)), None);
        assert_eq!(at(Facet::Felucca, Point3D::new(1337, 1997, 5)), None);
        assert_eq!(
            at(Facet::Trammel, britain),
            Some(Gate { list: 0, entry: 1 })
        );
        assert_eq!(at(Facet::Ilshenar, britain), None);
    }

    #[test]
    fn the_list_opens_on_the_players_own_facet() {
        let felucca = layout(Facet::Felucca, false);
        // Felucca is page 1, Trammel page 2; the tabs stay in ModernUO's order.
        assert!(
            felucca.contains(
                "{ button 10 35 2117 2118 0 2 0 }{ xmfhtmlgump 30 35 150 20 1012000 0 0 }"
            )
        );
        assert!(felucca.contains("{ page 1 }{ button 10 60 2117 2118 0 1 0 }"));
        assert!(
            felucca.contains(
                "{ radio 200 35 210 211 0 100 }{ xmfhtmlgump 225 35 150 20 1012003 0 0 }"
            )
        );
        assert!(
            felucca.contains(
                "{ radio 200 235 210 211 0 108 }{ xmfhtmlgump 225 235 150 20 1019001 0 0 }"
            )
        );
        let trammel = layout(Facet::Trammel, false);
        assert!(trammel.contains("{ page 1 }{ button 10 35 2117 2118 0 1 0 }"));
        assert!(
            trammel.contains(
                "{ radio 200 235 210 211 0 8 }{ xmfhtmlgump 225 235 150 20 1078098 0 0 }"
            )
        );
        assert_eq!(
            Gate::from_switch(108).and_then(Gate::place).map(|(f, _)| f),
            Some(Facet::Felucca)
        );
        assert_eq!(Gate::from_switch(9), None);
    }

    #[test]
    fn a_murderer_sees_only_felucca() {
        let red = layout(Facet::Trammel, true);
        assert!(
            red.contains(
                "{ button 10 35 2117 2118 0 1 0 }{ xmfhtmlgump 30 35 150 20 1012001 0 0 }"
            )
        );
        assert!(red.contains("{ page 1 }{ button 10 35 2117 2118 0 1 0 }"));
        assert!(!red.contains("1012000"), "no Trammel tab");
        assert!(!red.contains("{ page 2 }"));
        assert!(!red.contains("{ radio 200 35 210 211 0 0 }"));
        assert!(allowed(1, true));
        assert!(!allowed(0, true));
        assert!(allowed(0, false));
    }
}
