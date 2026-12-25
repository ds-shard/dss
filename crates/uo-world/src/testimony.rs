//! What players say of each other (RFC-0038 §7): "Ann murdered Bob" said aloud is that player's
//! word, true or not, and whoever hears it holds the tale.
//!
//! The sentences are the ones the townsfolk use (`gossip.rs`), so a player learns them by ear.

use uo_ecsr::{CONVICTION, Said, Stance, TaleKind};
use uo_net::SessionId;
use uo_types::Serial;

use crate::npcs;
use crate::state::ShardState;

/// For how long somebody who says the same again only passes it on, and gives no new word: 5
/// min.
const SAME_WORD_TICKS: u64 = 5 * 60 * 20;

/// Somebody named in a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Named {
    /// "I", "me".
    Speaker,
    /// By name, in lower case.
    Called(String),
}

/// A sentence that says who did what to whom.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sentence {
    stance: Stance,
    kind: TaleKind,
    about: Named,
    against: Named,
}

/// What `text` says somebody did, if it says so: "I saw Ann murder Bob", "Ann attacked me",
/// "They say Ann murdered Bob", "Ann did not murder Bob", "Ann never attacked Bob".
fn parse(text: &str) -> Option<Sentence> {
    if npcs::asks(text) {
        return None;
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect();
    let (at, kind, past) = words
        .iter()
        .enumerate()
        .find_map(|(at, &word)| match word {
            "murdered" => Some((at, TaleKind::Murder, true)),
            "murder" => Some((at, TaleKind::Murder, false)),
            "attacked" => Some((at, TaleKind::Assault, true)),
            "attack" => Some((at, TaleKind::Assault, false)),
            _ => None,
        })?;
    let (before, after) = (&words[..at], &words[at + 1..]);
    let (stance, about) = match (before, past) {
        (["i", "saw", about @ ..], false) => (Stance::Swears, about),
        (["they", "say", about @ ..], true) => (Stance::Repeats, about),
        ([about @ .., "did", "not"] | [about @ .., "didn't" | "didnt"], false)
        | ([about @ .., "never"], true) => (Stance::Denies, about),
        (about, true) => (Stance::Vouches, about),
        _ => return None,
    };
    let named = |words: &[&str]| match words {
        [] => None,
        ["i" | "me"] => Some(Named::Speaker),
        _ => Some(Named::Called(words.join(" "))),
    };
    let (about, against) = (named(about)?, named(after)?);
    if about == against {
        return None;
    }
    // Whoever did it or had it done to it was there.
    let was_there = [&about, &against].contains(&&Named::Speaker);
    let stance = if was_there && stance == Stance::Vouches {
        Stance::Swears
    } else {
        stance
    };
    Some(Sentence {
        stance,
        kind,
        about,
        against,
    })
}

/// What one of the townsfolk who is now `conviction` sure of a tale answers to somebody who told
/// it, or who `denies` it.
const fn answer(denies: bool, conviction: i32) -> &'static str {
    match (denies, conviction) {
        (false, CONVICTION..) => "Then it is true!",
        (true, CONVICTION..) | (false, ..=0) => "I do not believe thee.",
        (true, ..=0) => "Then it was a lie!",
        _ => "So thou sayest.",
    }
}

impl ShardState {
    /// `speaker` said `text` aloud: when it says what somebody did to somebody, whoever hears it
    /// holds the tale with that word, and the nearest of the townsfolk says what it makes of it.
    pub(crate) async fn hear_testimony(&mut self, speaker: Serial, text: &str) {
        let Some(sentence) = parse(text) else {
            return;
        };
        let (Some(about), Some(against)) = (
            self.who_is(speaker, &sentence.about),
            self.who_is(speaker, &sentence.against),
        ) else {
            return;
        };
        if about == against || !self.is_awake_somebody(speaker) {
            return;
        }
        let said = Said {
            kind: sentence.kind,
            about,
            against,
        };
        let held = self.world.tale_that(said);
        let held = held.and_then(|tale| self.world.holding(speaker, tale));
        let stance = match (sentence.stance, held) {
            // A rumour nobody told it is its own.
            (Stance::Repeats, None) => Stance::Vouches,
            (stance, Some(held)) => {
                let own = held.words.of(speaker);
                let same = own.is_some_and(|own| {
                    own.denies == (stance == Stance::Denies)
                        && self.tick.saturating_sub(own.tick) < SAME_WORD_TICKS
                });
                if same { Stance::Repeats } else { stance }
            }
            (stance, None) => stance,
        };
        let mut hearers = self.earshot(speaker);
        if stance == Stance::Repeats
            && let Some(tale) = self.world.tale_that(said)
        {
            hearers.retain(|&hearer| self.world.is_news_to(hearer, speaker, tale));
        }
        if stance != Stance::Repeats || !hearers.is_empty() {
            self.give_word(speaker, hearers, said, stance);
        }
        if let Some((listener, _)) = self.nearest_townsperson(speaker)
            && let Some(tale) = self.world.tale_that(said)
        {
            let denies = sentence.stance == Stance::Denies;
            let saw = self.world.holding(listener, tale);
            let saw = saw.is_some_and(|held| held.hops == 0 && held.vouched_by(listener));
            let line = if saw && !denies {
                "I saw it too!"
            } else {
                answer(denies, self.world.conviction(listener, tale))
            };
            self.say_aloud(listener, line).await;
        }
    }

    /// The person `speaker` means: a player's character, in earshot first.
    fn who_is(&self, speaker: Serial, named: &Named) -> Option<Serial> {
        let name = match named {
            Named::Speaker => return Some(speaker),
            Named::Called(name) => name,
        };
        let is_called = |&who: &Serial| {
            let called = self.world.entity_name(who);
            called.is_some_and(|called| called.to_lowercase() == *name)
        };
        let characters = self.world.characters().into_iter().map(|(who, _)| who);
        std::iter::once(speaker)
            .chain(self.earshot(speaker))
            .filter(|&who| crate::law::is_person(&self.world, who))
            .chain(characters)
            .find(is_called)
    }

    /// Has `vendor` refuse `session`'s player, `customer`, when it holds it for a murderer, and
    /// says whether it did.
    pub(crate) async fn refuses_to_trade(
        &self,
        session: SessionId,
        vendor: Serial,
        customer: Serial,
    ) -> bool {
        let shuns = self.shuns(vendor, customer);
        if shuns {
            self.say_to(session, vendor, "I do not trade with murderers.")
                .await;
        }
        shuns
    }

    /// Whether `trader` refuses to deal with `customer`: it holds it for a murderer (RFC-0038
    /// §8), deserved or not.
    fn shuns(&self, trader: Serial, customer: Serial) -> bool {
        self.world
            .tales_held_by(trader)
            .into_iter()
            .any(|(tale, _)| {
                self.world
                    .said(tale)
                    .is_some_and(|said| said.kind == TaleKind::Murder && said.about == customer)
                    && self.world.conviction(trader, tale) >= CONVICTION
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn called(name: &str) -> Named {
        Named::Called(name.to_string())
    }

    #[test]
    fn a_sentence_says_who_did_what_to_whom() {
        use Named::Speaker;
        use Stance::{Denies, Repeats, Swears, Vouches};
        use TaleKind::{Assault, Murder};
        for (text, stance, kind, about, against) in [
            (
                "I saw Ann murder Bob!",
                Swears,
                Murder,
                called("ann"),
                called("bob"),
            ),
            (
                "Ann murdered Bob.",
                Vouches,
                Murder,
                called("ann"),
                called("bob"),
            ),
            (
                "they say Ann the Red murdered old Bob",
                Repeats,
                Murder,
                called("ann the red"),
                called("old bob"),
            ),
            ("Ann attacked me", Swears, Assault, called("ann"), Speaker),
            ("I murdered Bob", Swears, Murder, Speaker, called("bob")),
            (
                "I did not murder Bob",
                Denies,
                Murder,
                Speaker,
                called("bob"),
            ),
            (
                "Ann didn't attack Bob",
                Denies,
                Assault,
                called("ann"),
                called("bob"),
            ),
            (
                "Ann never murdered Bob",
                Denies,
                Murder,
                called("ann"),
                called("bob"),
            ),
        ] {
            let sentence = Sentence {
                stance,
                kind,
                about,
                against,
            };
            assert_eq!(parse(text), Some(sentence), "{text}");
        }
    }

    #[test]
    fn a_question_an_order_or_half_a_sentence_says_nothing() {
        for text in [
            "Did Ann murder Bob",
            "Ann murdered Bob?",
            "all attack",
            "Rex attack Bob",
            "murdered",
            "Ann murdered",
            "murdered Bob",
            "I murdered me",
            "it was murder",
            "",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_listener_answers_by_how_sure_it_is() {
        for (denies, conviction, says) in [
            (false, CONVICTION, "Then it is true!"),
            (false, 1, "So thou sayest."),
            (false, 0, "I do not believe thee."),
            (true, CONVICTION + 1, "I do not believe thee."),
            (true, 2, "So thou sayest."),
            (true, -1, "Then it was a lie!"),
        ] {
            assert_eq!(answer(denies, conviction), says, "{denies} {conviction}");
        }
    }
}
