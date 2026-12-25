//! Speech: what players say, who hears it, and lines the shard tells a mobile.

use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::Serial;

use crate::state::ShardState;
use crate::{DEFAULT_SPEECH_RANGE, essences, npcs, pets, physical_verbs, rift};

/// The words the people and the places of the shard answer to, for someone knocked out to be
/// told why they do not. One left out is refused all the same, in silence.
const REQUESTS: [&str; 17] = [
    "balance",
    "bank",
    "buy",
    "claim",
    "evidence",
    "exchange",
    "news",
    "novidades",
    "offer",
    "recover",
    "remove",
    "repair",
    "report",
    "rest",
    "sell",
    "stable",
    "tax",
];

impl ShardState {
    pub(crate) async fn handle_unicode_speech(
        &mut self,
        session: SessionId,
        speech_type: u8,
        hue: u16,
        font: u16,
        lang: String,
        text: String,
    ) {
        let Some(&serial) = self.session_to_serial.get(&session) else {
            return;
        };
        if self.answer_explorer(serial, &text).await {
            return;
        }
        let Ok(speaker) = self.world.mobile_snapshot(serial) else {
            return;
        };

        let nearby = self
            .world
            .mobiles_in_range(speaker.facet, speaker.pos, DEFAULT_SPEECH_RANGE);

        let message = ServerPacket::UnicodeMessage {
            serial: speaker.serial,
            graphic: speaker.body,
            msg_type: speech_type,
            hue,
            font,
            lang,
            name: speaker.name.clone(),
            text,
        };

        for target_serial in nearby {
            if let Some(&target_session) = self.serial_to_session.get(&target_serial) {
                let mut heard = message.clone();
                self.name_speaker(&mut heard, target_serial, &speaker);
                self.send_packet(target_session, heard).await;
            }
        }
        if let ServerPacket::UnicodeMessage { text, .. } = message {
            // Someone knocked out talks, and nobody does its bidding (RFC-0043 §3).
            if self.world.downed(serial).is_some() {
                if self.asks_for_something(serial, &text) {
                    self.refuse_the_fallen(session).await;
                }
                return;
            }
            self.hear(session, serial, &text).await;
            self.hear_buyer(session, serial, &text).await;
            self.hear_essence(session, serial, &text).await;
            self.hear_evidence(session, serial, &text).await;
            self.hear_exchange(serial, &text).await;
            self.hear_seller(session, serial, &text).await;
            self.hear_pets(session, serial, &text).await;
            self.hear_physical_verbs(session, serial, &text).await;
            self.hear_priest(serial, &text).await;
            self.hear_blacksmith(session, serial, &text).await;
            self.hear_stablemaster(session, serial, &text).await;
            self.hear_innkeeper(serial, &text).await;
            self.hear_collector(serial, &text).await;
            self.hear_monument(serial, &text).await;
            self.hear_testimony(serial, &text).await;
            self.hear_news(serial, &text).await;
            self.hear_help(serial, &text).await;
        }
    }

    /// Whether `text`, said by `mobile`, is an order to its body, its essences or a pet in
    /// earshot, or a request to someone the shard plays or to the monument, when near one.
    fn asks_for_something(&self, mobile: Serial, text: &str) -> bool {
        if physical_verbs::parse_speech(text).is_some()
            || essences::parse_essence_speech(text).is_some()
        {
            return true;
        }
        if let Some((name, _)) = pets::parse_order(text)
            && !self.pets_hearing(mobile, name.as_deref()).is_empty()
        {
            return true;
        }
        REQUESTS.iter().any(|word| npcs::says(text, word))
            && self.world.mobile_snapshot(mobile).is_ok_and(|me| {
                let npcs = &self.config.npcs;
                let near = |pos| me.pos.chebyshev_distance(pos) <= npcs::BANKER_RANGE;
                (Some(me.facet) == uo_ecsr::floor_facet(1) && near(rift::MONUMENT_AT))
                    || self
                        .world
                        .mobiles_in_range(me.facet, me.pos, npcs::BANKER_RANGE)
                        .into_iter()
                        .any(|other| npcs::rule_of(&self.world, npcs, other).is_some())
            })
    }

    /// A system message to `mobile`'s player, if it has one.
    pub(crate) async fn tell_mobile(&self, mobile: Serial, text: &str) {
        let Some(&session) = self.serial_to_session.get(&mobile) else {
            return;
        };
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: Serial::MINUS_ONE,
                graphic: 0xFFFF,
                msg_type: 0x00,
                hue: 0x0035,
                font: 3,
                lang: "ENU".to_string(),
                name: "System".to_string(),
                text: text.to_string(),
            },
        )
        .await;
    }
}
