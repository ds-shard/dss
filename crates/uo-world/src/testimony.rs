//! What players say of each other (RFC-0038 §7): "Ana matou Beto" ("Ann murdered Bob") said aloud
//! is that player's word, true or not, and whoever hears it holds the tale.
//!
//! The sentences are the ones the townsfolk use (`gossip.rs`), so a player learns them by ear.

use uo_ecsr::{CONVICTION, Said, Stance, TaleKind};
use uo_net::SessionId;
use uo_types::Serial;

use crate::state::ShardState;
use crate::words;

/// For how long somebody who says the same again only passes it on, and gives no new word: 5
/// min.
const SAME_WORD_TICKS: u64 = 5 * 60 * 20;
/// How long somebody's word stands before it may give the opposite one: 10 s.
const CHANGE_OF_MIND_TICKS: u64 = 10 * 20;

/// Somebody named in a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Named {
    /// "eu", "me", "I".
    Speaker,
    /// By name, as [`words::plain`] writes it.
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

/// How a verb says that somebody did something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    /// "matou", "murdered".
    Past,
    /// "matei": the speaker did it, and need not say "eu".
    PastOfMine,
    /// "matar", "murder", after "vi", "I saw" or "did not".
    Bare,
}

/// The deed `word` names, and in which form.
fn deed(word: &str) -> Option<(TaleKind, Form)> {
    use Form::{Bare, Past, PastOfMine};
    use TaleKind::{Assault, Murder};
    Some(match word {
        "matou" | "assassinou" | "murdered" => (Murder, Past),
        "matei" | "assassinei" => (Murder, PastOfMine),
        "matar" | "assassinar" | "murder" => (Murder, Bare),
        "atacou" | "agrediu" | "attacked" => (Assault, Past),
        "ataquei" | "agredi" => (Assault, PastOfMine),
        "atacar" | "agredir" | "attack" => (Assault, Bare),
        _ => return None,
    })
}

/// What `text` says somebody did, if it says so: "Vi Ana matar Beto", "Ana me atacou", "Dizem que
/// Ana matou Beto", "Ana não matou Beto", "Ana nunca atacou Beto", or the same in English.
fn parse(text: &str) -> Option<Sentence> {
    use Form::{Bare, Past, PastOfMine};
    let plain = words::plain(text.trim());
    if plain.contains('?') {
        return None;
    }
    // Only what ends the sentence is dropped: "Ana atacou, Beto!" warns Beto.
    let plain = plain.trim_end_matches(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = plain
        .split_whitespace()
        .flat_map(|word| match word.strip_suffix("-me") {
            // "Ana atacou-me".
            Some(deed) => vec![deed, "me"],
            None => vec![word],
        })
        .collect();
    let (at, (kind, form)) = words
        .iter()
        .enumerate()
        .find_map(|(at, word)| Some((at, deed(word)?)))?;
    let (before, after) = (&words[..at], &words[at + 1..]);
    // "Ana me atacou": the one it was done to stands before the deed, and in "Me atacou o Beto"
    // or "Não me atacou o Beto" who did it stands after.
    let turned: Vec<&str>;
    let (before, after): (&[&str], &[&str]) = match (before, after) {
        ([before @ .., "me"], []) => (before, &["me"]),
        ([], _) | (_, []) => (before, after),
        ([not @ .., "me"], who) if matches!(not, [] | ["nao" | "nunca"]) => {
            turned = [who, not].concat();
            (&turned, &["me"])
        }
        ([.., "me"], _) => return None,
        _ => (before, after),
    };
    let (stance, about) = match (before, form) {
        (["eu", "vi", about @ ..] | ["vi", about @ ..] | ["i", "saw", about @ ..], Bare) => {
            (Stance::Swears, about)
        }
        (["dizem", "que", about @ ..] | ["they", "say", about @ ..], Past) => {
            (Stance::Repeats, about)
        }
        ([about @ .., "did", "not"] | [about @ .., "didn't" | "didnt"], Bare)
        | ([about @ .., "nao" | "nunca" | "never"], Past | PastOfMine) => (Stance::Denies, about),
        (about, Past | PastOfMine) => (Stance::Vouches, about),
        _ => return None,
    };
    let about: &[&str] = if form == PastOfMine && about.is_empty() {
        &["eu"]
    } else {
        about
    };
    let named = |words: &[&str]| match words {
        [] => None,
        ["eu" | "me" | "i"] => Some(Named::Speaker),
        // "a Ana matou o Beto".
        ["o" | "a", name @ ..] if !name.is_empty() => Some(Named::Called(name.join(" "))),
        _ => Some(Named::Called(words.join(" "))),
    };
    let (about, against) = (named(about)?, named(after)?);
    if about == against || (form == PastOfMine && about != Named::Speaker) {
        return None;
    }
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
        (false, CONVICTION..) => "Então é verdade!",
        (true, CONVICTION..) | (false, ..=0) => "Não acredito em você.",
        (true, ..=0) => "Então era mentira!",
        _ => "É o que você diz.",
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
        let listener = self.nearest_townsperson(speaker);
        let held = self.world.tale_that(said);
        let held = held.and_then(|tale| self.world.holding(speaker, tale));
        let mut stance = sentence.stance;
        if stance == Stance::Repeats && held.is_none() {
            // A rumour nobody told it is its own.
            stance = Stance::Vouches;
        }
        if sentence.stance == Stance::Vouches && [about, against].contains(&speaker) {
            // Whoever did it or had it done to it was there.
            stance = Stance::Swears;
        }
        if stance != Stance::Repeats
            && let Some(held) = held
            && let Some(own) = held.words.of(speaker)
        {
            let since = self.tick.saturating_sub(own.tick);
            if own.denies != (stance == Stance::Denies) {
                if since < CHANGE_OF_MIND_TICKS {
                    if let Some((listener, _)) = listener {
                        self.say_aloud(listener, "Decida-se de uma vez.").await;
                    }
                    return;
                }
            } else if since < SAME_WORD_TICKS && (stance != Stance::Swears || held.hops == 0) {
                stance = Stance::Repeats;
            }
        }
        let mut hearers = self.earshot(speaker);
        if stance == Stance::Repeats
            && let Some(tale) = self.world.tale_that(said)
        {
            hearers.retain(|&hearer| self.world.is_news_to(hearer, speaker, tale));
        }
        if stance != Stance::Repeats || !hearers.is_empty() {
            self.give_word(speaker, hearers, said, stance);
        }
        if let Some((listener, _)) = listener
            && let Some(tale) = self.world.tale_that(said)
        {
            let denies = sentence.stance == Stance::Denies;
            let saw = self.world.holding(listener, tale);
            let saw = saw.is_some_and(|held| held.hops == 0 && held.vouched_by(listener));
            let line = if saw && !denies {
                "Eu também vi!"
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
            called.is_some_and(|called| words::plain(&called) == *name)
        };
        // Asked for only when nobody in earshot is called that.
        let characters = std::iter::once_with(|| self.world.characters()).flatten();
        std::iter::once(speaker)
            .chain(self.earshot(speaker))
            .filter(|&who| crate::law::is_person(&self.world, who))
            .chain(characters.map(|(who, _)| who))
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
            self.say_to(session, vendor, "Não faço negócio com assassinos.")
                .await;
        }
        shuns
    }

    /// Whether `trader` refuses to deal with `customer`: it holds it for a murderer (RFC-0038
    /// §8), deserved or not.
    pub(crate) fn shuns(&self, trader: Serial, customer: Serial) -> bool {
        let verdicts = self.world.verdicts_of(trader).into_iter();
        verdicts
            .filter(|&(_, _, conviction)| conviction >= CONVICTION)
            .filter_map(|(tale, _, _)| self.world.said(tale))
            .any(|said| said.kind == TaleKind::Murder && said.about == customer)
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
                "Eu vi a Ana matar o Beto!",
                Swears,
                Murder,
                called("ana"),
                called("beto"),
            ),
            ("vi Ana me atacar", Swears, Assault, called("ana"), Speaker),
            (
                "Ana matou Beto.",
                Vouches,
                Murder,
                called("ana"),
                called("beto"),
            ),
            (
                "dizem que João Sem Terra atacou o velho Beto",
                Repeats,
                Assault,
                called("joao sem terra"),
                called("velho beto"),
            ),
            ("A Ana me atacou", Vouches, Assault, called("ana"), Speaker),
            ("Ana atacou-me", Vouches, Assault, called("ana"), Speaker),
            // Who did it may stand after the deed, and is not the one who speaks.
            (
                "Me atacou o Beto",
                Vouches,
                Assault,
                called("beto"),
                Speaker,
            ),
            ("Me matou a Ana!", Vouches, Murder, called("ana"), Speaker),
            (
                "Não me atacou o Beto",
                Denies,
                Assault,
                called("beto"),
                Speaker,
            ),
            ("matei Beto", Vouches, Murder, Speaker, called("beto")),
            (
                "Eu não ataquei o Beto",
                Denies,
                Assault,
                Speaker,
                called("beto"),
            ),
            ("não matei Beto", Denies, Murder, Speaker, called("beto")),
            (
                "Ana nunca me atacou",
                Denies,
                Assault,
                called("ana"),
                Speaker,
            ),
            (
                "Ana não assassinou Beto",
                Denies,
                Murder,
                called("ana"),
                called("beto"),
            ),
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
            ("Ann attacked me", Vouches, Assault, called("ann"), Speaker),
            ("I murdered Bob", Vouches, Murder, Speaker, called("bob")),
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
            "Ana matou Beto?",
            "Ana atacou, Beto!",
            "todos ataquem",
            "Rex, mate Beto",
            "vou matar Beto",
            "Ana matou",
            "matou Beto",
            "Ana matei Beto",
            "eu me ataquei",
            "Did Ann murder Bob",
            "Ann murdered Bob?",
            "Ann murdered Bob?!",
            "Ann attacked, Bob!",
            "Me atacou, Beto!",
            "me atacou",
            "Ana me atacou ontem",
            "Ana foi morta por Beto",
            "vi Beto ser morto por Ana",
            "não vi Ana matar Beto",
            "nunca vi Ana matar Beto",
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
            (false, CONVICTION, "Então é verdade!"),
            (false, 1, "É o que você diz."),
            (false, 0, "Não acredito em você."),
            (true, CONVICTION + 1, "Não acredito em você."),
            (true, 2, "É o que você diz."),
            (true, -1, "Então era mentira!"),
        ] {
            assert_eq!(answer(denies, conviction), says, "{denies} {conviction}");
        }
    }
}
