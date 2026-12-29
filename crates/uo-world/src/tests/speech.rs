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

fn line(text: &str) -> ClientPacket {
    ClientPacket::UnicodeSpeechRequest {
        speech_type: 0,
        hue: 0,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: text.to_string(),
    }
}

/// How many lines with `what` in them `packets` have for `to`, said by `by`.
fn said(packets: &[(SessionId, ServerPacket)], by: Serial, to: SessionId, what: &str) -> usize {
    let lines = packets.iter().filter(|(session, packet)| {
        *session == to
            && matches!(packet, ServerPacket::UnicodeMessage { serial, text, .. }
                if *serial == by && text.contains(what))
    });
    lines.count()
}

/// Whoever never stops is heard as far as its breath goes, is told once, and is heard again when it
/// has some. It takes nobody else's.
#[tokio::test]
async fn whoever_never_stops_runs_out_of_breath() -> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    state.tick = 1_000;
    for (wait, lines, heard, told) in [
        (0, BREATH + 5, usize::from(BREATH), 1),
        (BREATH_TICKS, 3, 1, 1),
        (2 * BREATH_TICKS, 1, 1, 0),
    ] {
        state.tick += wait;
        sent(&mut rx);
        for _ in 0..lines {
            rescue::sends(&mut state, ANN, line("hail")).await;
        }
        rescue::sends(&mut state, BOB, line("well met")).await;
        let packets = sent(&mut rx);
        assert_eq!(said(&packets, ann, BOB, "hail"), heard);
        assert_eq!(said(&packets, bob, ANN, "well met"), 1, "Bob has his own");
        let shard = Serial::MINUS_ONE;
        assert_eq!(said(&packets, shard, ANN, "out of breath"), told);
        assert_eq!(said(&packets, shard, BOB, "out of breath"), 0);
    }
    Ok(())
}

/// Whoever talked until it had no breath left can still call the guards.
#[tokio::test]
async fn a_cry_for_the_guards_needs_no_breath() -> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    spawn_player(&mut state, 2, "Bob", BOB)?;
    for _ in 0..BREATH {
        rescue::sends(&mut state, ANN, line("hail")).await;
    }
    let beside = Point3D::new(law::PLAZA.x + 1, law::PLAZA.y, law::PLAZA.z);
    let wolf = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a wolf".to_string(),
        key: Some(RuleKey::of("wolf")),
        body: 0x00E1,
        hue: 0,
        facet: Facet::Felucca,
        at: beside,
        home: beside,
        range: 0,
        temper: Temper::Aggressive,
        stats: None,
    });
    super::portals::run(&mut state, wolf)?;
    sent(&mut rx);
    rescue::sends(&mut state, ANN, line("guards!")).await;
    assert_eq!(said(&sent(&mut rx), ann, BOB, "guards"), 0, "no breath");
    assert_eq!(law::guard_count(&state), 1);
    Ok(())
}
