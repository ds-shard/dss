//! Bank boxes (RFC-0025 §3): a container a player wears on the bank layer, which it can reach
//! only while a banker it spoke to is near.
//!
//! The box is world state, given through the op-log the first time the player asks a banker
//! for it. Whether it is open is the session's: saying "bank" near a banker opens it, and
//! walking more than [`npcs::BANKER_RANGE`] tiles from that banker closes it. Nobody else ever
//! sees it: `0x78` leaves it out, and only its owner gets the `0x2E` that ClassicUO needs before
//! it opens a container.

use tracing::warn;
use uo_ecsr::{GameCommand, ItemRoot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Layer, Serial};

use crate::npcs::{self, BANK_BOX, BANKER_RANGE, NpcRole};
use crate::words::{self, Word};
use crate::{state::ShardState, weight};

impl ShardState {
    /// The bank box `mobile` wears, if it has one.
    pub(crate) fn bank_box_of(&self, mobile: Serial) -> Option<Serial> {
        self.world
            .equipped_items(mobile)
            .ok()?
            .into_iter()
            .find(|&(_, layer)| layer == Layer::Bank)
            .map(|(item, _)| item)
    }

    /// Whether `item` is a bank box or lies in one, and if so whose: `Some((owner, box))`.
    pub(crate) fn in_bank(&self, item: Serial) -> Option<(Serial, Serial)> {
        let ItemRoot::Worn { item: top, mobile } = self.world.item_root(item).ok()? else {
            return None;
        };
        (self.bank_box_of(mobile) == Some(top)).then_some((mobile, top))
    }

    /// Whether `mobile`'s bank box is open: it spoke to a banker who is still near.
    pub(crate) fn bank_is_open(&self, mobile: Serial) -> bool {
        self.serial_to_session
            .get(&mobile)
            .and_then(|session| self.sessions.get(session))
            .is_some_and(|state| state.bank_with.is_some())
    }

    /// What `mobile` says near people the shard plays: a banker within
    /// [`BANKER_RANGE`] opens its bank box on "banco" and tells its gold on "saldo".
    pub(crate) async fn hear(&mut self, session: SessionId, mobile: Serial, text: &str) {
        let (says_bank, says_balance) = (
            words::says(text, Word::Bank),
            words::says(text, Word::Balance),
        );
        if !says_bank && !says_balance {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let Some(&banker) = npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Banker,
            me.facet,
            me.pos,
            BANKER_RANGE,
        )
        .first() else {
            return;
        };
        if self.world.dead(mobile).is_some() {
            return;
        }
        if says_bank {
            self.open_bank(session, mobile, banker).await;
        }
        if says_balance {
            let gold = self
                .bank_box_of(mobile)
                .map_or(0, |bank| weight::gold_inside(&self.world, bank));
            self.npc_say(banker, &format!("Thy current bank balance is {gold} gold."))
                .await;
        }
    }

    /// Gives `mobile` a bank box if it has none, shows it to its owner alone (`0x2E`), and
    /// opens it (`0x24` and `0x3C`).
    async fn open_bank(&mut self, session: SessionId, mobile: Serial, banker: Serial) {
        if self.bank_box_of(mobile).is_none()
            && let Err(err) = self.apply_command(GameCommand::GiveWornItem {
                mobile,
                layer: Layer::Bank,
                graphic: BANK_BOX,
                hue: 0,
            })
        {
            warn!(%mobile, ?err, "could not give a character its bank box");
            return;
        }
        let Some(bank) = self.bank_box_of(mobile) else {
            return;
        };
        if let Some(state) = self.sessions.get_mut(&session) {
            state.bank_with = Some(banker);
        }
        self.send_packet(
            session,
            ServerPacket::WornItem {
                serial: bank,
                graphic: BANK_BOX,
                layer: Layer::Bank,
                mobile,
                hue: 0,
            },
        )
        .await;
        self.open_container(session, bank).await;
    }

    /// After `mobile` moved: closes its bank box when the banker it spoke to is gone or more
    /// than [`BANKER_RANGE`] tiles away. ClassicUO closes the gump when the box is removed
    /// (`0x1D`); the next "bank" sends it again.
    pub(crate) async fn close_bank_if_far(&mut self, session: SessionId, mobile: Serial) {
        let Some(banker) = self.sessions.get(&session).and_then(|s| s.bank_with) else {
            return;
        };
        let near = match (
            self.world.mobile_snapshot(mobile),
            self.world.mobile_snapshot(banker),
        ) {
            (Ok(me), Ok(them)) => {
                me.facet == them.facet && me.pos.chebyshev_distance(them.pos) <= BANKER_RANGE
            }
            _ => false,
        };
        if near {
            return;
        }
        let bank = self.bank_box_of(mobile);
        let in_bank: Vec<Serial> = self
            .sessions
            .get(&session)
            .map(|s| {
                s.open_containers
                    .iter()
                    .copied()
                    .filter(|&container| self.in_bank_of(container, mobile))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(state) = self.sessions.get_mut(&session) {
            state.bank_with = None;
            for container in in_bank {
                state.open_containers.remove(&container);
            }
        }
        if let Some(bank) = bank {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: bank })
                .await;
        }
    }

    fn in_bank_of(&self, item: Serial, mobile: Serial) -> bool {
        self.in_bank(item).is_some_and(|(owner, _)| owner == mobile)
    }

    /// `0xAE` from `npc`, heard by the players within speech range.
    pub(crate) async fn npc_say(&self, npc: Serial, text: &str) {
        let Ok(snapshot) = self.world.mobile_snapshot(npc) else {
            return;
        };
        let message = ServerPacket::UnicodeMessage {
            serial: npc,
            graphic: snapshot.body,
            msg_type: 0x00,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            name: snapshot.name.clone(),
            text: text.to_string(),
        };
        for listener in
            self.world
                .mobiles_in_range(snapshot.facet, snapshot.pos, crate::DEFAULT_SPEECH_RANGE)
        {
            if let Some(&session) = self.serial_to_session.get(&listener) {
                let mut heard = message.clone();
                self.name_speaker(&mut heard, listener, &snapshot);
                self.send_packet(session, heard).await;
            }
        }
    }
}
