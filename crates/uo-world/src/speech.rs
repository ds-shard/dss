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

/// How many lines somebody says in one breath. Provisional (issue #427).
pub(crate) const BREATH: u8 = 10;
/// Ticks until somebody has breath for one more line: two a second.
pub(crate) const BREATH_TICKS: u64 = 10;
const OUT_OF_BREATH: &str = "You are out of breath. Speak slower.";

/// The breath a player has left to speak with. Every line said is heard by everyone near, and
/// weighed by the townsfolk against each tale they hold, so one player who never stops would
/// slow the shard for all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Breath {
    left: u8,
    /// The tick `left` was last counted up to.
    since: u64,
    /// Whether the player was told, since it last had some, that it has none.
    told: bool,
}

impl Default for Breath {
    fn default() -> Self {
        Self {
            left: BREATH,
            since: 0,
            told: false,
        }
    }
}

/// What comes of a line somebody wants to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spoken {
    Said,
    /// It has no breath left, and is to be told so.
    OutOfBreath,
    /// It has none, and knows.
    Lost,
}

impl Breath {
    /// Takes the breath for one line at `tick`.
    fn speak(&mut self, tick: u64) -> Spoken {
        let caught = tick.saturating_sub(self.since) / BREATH_TICKS;
        self.since = self.since.saturating_add(caught * BREATH_TICKS);
        let caught = u8::try_from(caught).unwrap_or(BREATH);
        self.left = self.left.saturating_add(caught).min(BREATH);
        if self.left > 0 {
            self.left -= 1;
            self.told = false;
            Spoken::Said
        } else if std::mem::replace(&mut self.told, true) {
            Spoken::Lost
        } else {
            Spoken::OutOfBreath
        }
    }
}

impl ShardState {
    /// Whether the player of `session` has breath for one more line. If not, it is told once.
    async fn has_breath(&mut self, session: SessionId) -> bool {
        let tick = self.tick;
        let Some(state) = self.sessions.get_mut(&session) else {
            return true;
        };
        match state.breath.speak(tick) {
            Spoken::Said => true,
            Spoken::OutOfBreath => {
                self.system_message(session, OUT_OF_BREATH).await;
                false
            }
            Spoken::Lost => false,
        }
    }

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
        if !self.has_breath(session).await || self.answer_explorer(serial, &text).await {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breath_runs_out_and_comes_back() {
        let mut breath = Breath::default();
        // However long somebody kept quiet, it has one breath and no more.
        let start = 1_000_000;
        for _ in 0..BREATH {
            assert_eq!(breath.speak(start), Spoken::Said);
        }
        assert_eq!(breath.speak(start), Spoken::OutOfBreath);
        assert_eq!(breath.speak(start + BREATH_TICKS - 1), Spoken::Lost);
        for line in 1..=5 {
            let tick = start + line * BREATH_TICKS;
            assert_eq!(breath.speak(tick), Spoken::Said, "line {line}");
            assert_eq!(breath.speak(tick), Spoken::OutOfBreath, "line {line}");
        }
    }
}
