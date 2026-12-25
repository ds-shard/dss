//! How much one player says (issue #427).

use super::law::{law_shard, spawn_player};
use super::portals::sent;
use super::*;
use crate::speech::{BREATH, BREATH_TICKS, Breath};

const ANN: SessionId = SessionId(1);
const BOB: SessionId = SessionId(2);

/// The player of `session` was quiet for a while: it has all its breath.
pub(super) fn rests_its_voice(state: &mut ShardState, session: SessionId) {
    state.sessions.entry(session).or_default().breath = Breath::default();
}

/// Whoever never stops is heard as far as its breath goes, is told once, and is heard again when it
/// has some. It takes nobody else's.
#[tokio::test]
async fn whoever_never_stops_runs_out_of_breath() -> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    state.sessions.entry(ANN).or_default();
    state.sessions.entry(BOB).or_default();
    state.tick = 1_000;
    let say = |text: &str| ClientPacket::UnicodeSpeechRequest {
        speech_type: 0,
        hue: 0,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: text.to_string(),
    };
    for (wait, lines, heard, told) in [
        (0, BREATH + 5, usize::from(BREATH), 1),
        (BREATH_TICKS, 3, 1, 1),
        (2 * BREATH_TICKS, 1, 1, 0),
    ] {
        state.tick += wait;
        sent(&mut rx);
        for _ in 0..lines {
            rescue::sends(&mut state, ANN, say("hail")).await;
        }
        let packets = sent(&mut rx);
        let said = |by: Serial, to: SessionId, what: &str| {
            let lines = packets.iter().filter(|(session, packet)| {
                *session == to
                    && matches!(packet, ServerPacket::UnicodeMessage { serial, text, .. }
                        if *serial == by && text.contains(what))
            });
            lines.count()
        };
        assert_eq!(said(ann, BOB, "hail"), heard);
        assert_eq!(said(Serial::MINUS_ONE, ANN, "out of breath"), told);
        assert_eq!(said(Serial::MINUS_ONE, BOB, "out of breath"), 0);
    }
    sent(&mut rx);
    rescue::sends(&mut state, BOB, say("well met")).await;
    let answered = sent(&mut rx).into_iter().any(|(to, packet)| {
        to == ANN && matches!(packet, ServerPacket::UnicodeMessage { serial, .. } if serial == bob)
    });
    assert!(answered);
    Ok(())
}
