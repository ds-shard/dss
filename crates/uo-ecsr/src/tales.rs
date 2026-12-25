//! Tales (RFC-0038 §7): what people say, kept apart from what happened. A tale is an entity that
//! names no deed, so nothing can check it; what a listener makes of one follows from whose word
//! it goes back to.

use std::cmp::Reverse;

use flecs_ecs::prelude::*;
use uo_types::Serial;

/// The most voices a [`Holding`] remembers.
pub const MAX_VOICES: usize = 8;
/// What the word of a stranger weighs.
pub const STRANGER_WEIGHT: i32 = 1;
/// What the word of someone the listener knows, or shares a collective with, weighs.
pub const NEIGHBOUR_WEIGHT: i32 = 2;
/// What the word of an institution of the listener's community weighs: whoever founded a
/// collective they share, or is an officer of it. One's own word weighs as much.
pub const INSTITUTION_WEIGHT: i32 = 3;
/// From here on a listener holds a tale for true ([`crate::EcsrWorld::conviction`]).
pub const CONVICTION: i32 = 3;
/// Whoever backs this many tales a listener turned against has no word left with it.
pub const TALES_TO_DOUBT: usize = 2;

/// What a [`Tale`] says somebody did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaleKind {
    /// Attacked somebody who had done nothing to them.
    Assault,
    /// Murdered somebody.
    Murder,
}

impl TaleKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 2] = [Self::Assault, Self::Murder];

    /// Stable storage name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Assault => "assault",
            Self::Murder => "murder",
        }
    }

    /// Parses a name written by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// What a tale says: `about` did `kind` to `against`. Whoever says the same tells the same tale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Said {
    /// What was done.
    pub kind: TaleKind,
    /// Who is said to have done it.
    pub about: Serial,
    /// To whom.
    pub against: Serial,
}

/// How a teller stands by what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stance {
    /// Passes on what it was told, with the word of whoever it goes back to.
    Repeats,
    /// Gives its own word that it saw it, true or not.
    Swears,
    /// Gives its own word for what it heard, or read.
    Vouches,
    /// Gives its own word against it.
    Denies,
}

impl Stance {
    /// Every stance, in declaration order.
    pub const ALL: [Self; 4] = [Self::Repeats, Self::Swears, Self::Vouches, Self::Denies];

    /// Stable storage name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Repeats => "repeats",
            Self::Swears => "swears",
            Self::Vouches => "vouches",
            Self::Denies => "denies",
        }
    }

    /// Parses a name written by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stance| stance.as_str() == name)
    }
}

/// Something people say (RFC-0038 §7): an entity with `(About, whom)` and `(Against, victim)`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tale {
    /// What it says was done.
    pub kind: TaleKind,
    /// When it was first told.
    pub since_tick: u64,
}

/// `(Tale, About, whom)`: who is said to have done it.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct About;

/// `(Tale, Against, victim)`: to whom.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Against;

/// The word somebody gave on a tale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Word {
    /// Whose word it is.
    pub voice: Serial,
    /// When it was given: the last word of a voice is the one that counts.
    pub tick: u64,
    /// Whether it is against the tale.
    pub denies: bool,
}

/// The words a [`Holding`] goes back to, one of each voice and by its serial: [`MAX_VOICES`] at
/// most.
///
/// Hearing the same words in any order leaves the same ones, so people who go on telling each
/// other a tale come to rest.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Words([Option<Word>; MAX_VOICES]);

impl Words {
    /// Takes in `word`: it counts instead of an older one of the same voice, and of more voices
    /// than there is room for, those with the greatest `weight` stay, of equal ones the lowest
    /// serials. Of two words given on the same tick the denial counts.
    pub fn hear(&mut self, word: Word, mut weight: impl FnMut(Serial) -> i32) {
        let mut known = self.0.iter_mut().flatten();
        if let Some(known) = known.find(|known| known.voice == word.voice) {
            *known = (*known).max(word);
            return;
        }
        if !self.add(word) {
            let mut rank = |voice: Serial| (weight(voice), Reverse(voice));
            let words = self.0.iter_mut().flatten();
            if let Some(least) = words.min_by_key(|known| rank(known.voice))
                && rank(word.voice) > rank(least.voice)
            {
                *least = word;
                self.sort();
            }
        }
    }

    /// Takes in every one of `words`, as [`Self::hear`] does, and says whether that changed
    /// anything.
    pub fn learn(&mut self, words: Words, mut weight: impl FnMut(Serial) -> i32) -> bool {
        let before = *self;
        for word in words.iter() {
            self.hear(word, &mut weight);
        }
        *self != before
    }

    /// Adds `word`, unless its voice is there or there is no room, and says whether it did.
    pub fn add(&mut self, word: Word) -> bool {
        if self.of(word.voice).is_some() {
            return false;
        }
        let Some(room) = self.0.iter_mut().find(|word| word.is_none()) else {
            return false;
        };
        *room = Some(word);
        self.sort();
        true
    }

    fn sort(&mut self) {
        // The empty places stay last.
        self.0.sort_unstable_by_key(|word| (word.is_none(), *word));
    }

    /// The word `voice` gave, if it is one of them.
    #[must_use]
    pub fn of(&self, voice: Serial) -> Option<Word> {
        self.iter().find(|word| word.voice == voice)
    }

    /// Each of them, by the serial of its voice.
    pub fn iter(&self) -> impl Iterator<Item = Word> + '_ {
        self.0.iter().flatten().copied()
    }
}

/// `(Listener, Holds, Tale)`: what somebody was told, and whose word it goes back to.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Holding {
    /// The words it goes back to: ten who all had it from one bring one.
    pub words: Words,
    /// How many mouths it went through to get here; 0 for who says it saw it.
    pub hops: u8,
    /// When its holder last learned something of it, or gave its own word.
    pub since_tick: u64,
}

impl Holding {
    /// Whether `voice` gave its word for the tale.
    #[must_use]
    pub fn vouched_by(&self, voice: Serial) -> bool {
        self.words.of(voice).is_some_and(|word| !word.denies)
    }

    /// Whether `voice` gave its word against it.
    #[must_use]
    pub fn denied_by(&self, voice: Serial) -> bool {
        self.words.of(voice).is_some_and(|word| word.denies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(voice: u32, tick: u64, denies: bool) -> Word {
        Word {
            voice: Serial::new(voice),
            tick,
            denies,
        }
    }

    #[test]
    fn the_last_word_of_a_voice_counts_in_whatever_order_it_comes() {
        let given = [word(1, 10, false), word(1, 20, true), word(1, 20, false)];
        for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2], [2, 0, 1]] {
            let mut words = Words::default();
            for index in order {
                words.hear(given[index], |_| 1);
            }
            assert_eq!(words.iter().collect::<Vec<_>>(), [given[1]], "{order:?}");
        }
    }

    #[test]
    fn the_voices_that_weigh_most_stay_in_whatever_order_they_come() {
        let weight = |voice: Serial| if voice.raw() == 12 { 3 } else { 1 };
        let up: Vec<u32> = (1..=12).collect();
        let down: Vec<u32> = (1..=12).rev().collect();
        let mixed = vec![7, 12, 1, 9, 3, 11, 2, 10, 4, 8, 5, 6];
        for order in [up, down, mixed] {
            let mut words = Words::default();
            for &voice in &order {
                words.hear(word(voice, 10, voice % 2 == 0), weight);
            }
            let kept: Vec<u32> = words.iter().map(|word| word.voice.raw()).collect();
            assert_eq!(kept, [1, 2, 3, 4, 5, 6, 7, 12], "{order:?}");
            assert!(!words.add(word(20, 10, false)), "no room");
            assert!(!words.add(word(12, 20, false)), "there already");
        }
    }

    #[test]
    fn names_parse_back() {
        for kind in TaleKind::ALL {
            assert_eq!(TaleKind::parse(kind.as_str()), Some(kind));
        }
        for stance in Stance::ALL {
            assert_eq!(Stance::parse(stance.as_str()), Some(stance));
        }
    }
}
