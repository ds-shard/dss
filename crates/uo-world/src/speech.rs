//! Speech: what players say, who hears it, and lines the shard tells a mobile.

use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::Serial;

use crate::DEFAULT_SPEECH_RANGE;
use crate::state::ShardState;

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
        let Ok(snapshot) = self.world.mobile_snapshot(serial) else {
            return;
        };

        let nearby =
            self.world
                .mobiles_in_range(snapshot.facet, snapshot.pos, DEFAULT_SPEECH_RANGE);

        let message = ServerPacket::UnicodeMessage {
            serial: snapshot.serial,
            graphic: snapshot.body,
            msg_type: speech_type,
            hue,
            font,
            lang,
            name: snapshot.name,
            text,
        };

        for target_serial in nearby {
            if let Some(&target_session) = self.serial_to_session.get(&target_serial) {
                self.send_packet(target_session, message.clone()).await;
            }
        }
        if let ServerPacket::UnicodeMessage { text, .. } = message {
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
            self.hear_innkeeper(serial, &text).await;
            self.hear_collector(serial, &text).await;
            self.hear_monument(serial, &text).await;
        }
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
