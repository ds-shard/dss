//! Tales (RFC-0038 §7): what people say, kept apart from what happened. A tale is an entity that
//! names no deed, so nothing can check it; what a listener makes of one follows from whose word
//! it goes back to.

use std::cmp::Reverse;

use flecs_ecs::prelude::*;
use uo_types::Serial;

/// The most first tellers a [`Holding`] remembers on either side.
pub const MAX_VOICES: usize = 4;
/// What the word of a stranger weighs.
pub const STRANGER_WEIGHT: i32 = 1;
/// What the word of someone the listener knows, or shares a collective with, weighs.
pub const NEIGHBOUR_WEIGHT: i32 = 2;
/// What the word of an institution of the listener's community weighs: whoever founded a
/// collective they share, or is an officer of it. One's own word weighs as much.
pub const INSTITUTION_WEIGHT: i32 = 3;
/// From here on a listener holds a tale for true ([`crate::EcsrWorld::conviction`]).
pub const CONVICTION: i32 = 3;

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

/// First tellers, each once and by serial: [`MAX_VOICES`] at most.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Voices([Option<Serial>; MAX_VOICES]);

impl Voices {
    /// Adds `voice`, unless it is there or there is no room, and says whether it did.
    pub fn add(&mut self, voice: Serial) -> bool {
        if self.contains(voice) {
            return false;
        }
        let Some(room) = self.0.iter_mut().find(|voice| voice.is_none()) else {
            return false;
        };
        *room = Some(voice);
        // The empty places stay last.
        self.0
            .sort_unstable_by_key(|voice| (voice.is_none(), *voice));
        true
    }

    /// Adds `voice`, and when there is no room keeps those with the greatest `weight`, of equal
    /// ones the lowest serials: whoever comes first or last, the same ones stay.
    pub fn weigh_in(&mut self, voice: Serial, weight: impl Fn(Serial) -> i32) {
        if self.contains(voice) || self.add(voice) {
            return;
        }
        let rank = |voice: Serial| (weight(voice), Reverse(voice));
        if let Some(least) = self.iter().min_by_key(|&voice| rank(voice))
            && rank(voice) > rank(least)
        {
            self.remove(least);
            self.add(voice);
        }
    }

    /// Takes `voice` out.
    pub fn remove(&mut self, voice: Serial) {
        for place in &mut self.0 {
            if *place == Some(voice) {
                *place = None;
            }
        }
        self.0
            .sort_unstable_by_key(|voice| (voice.is_none(), *voice));
    }

    /// Whether `voice` is one of them.
    #[must_use]
    pub fn contains(&self, voice: Serial) -> bool {
        self.0.contains(&Some(voice))
    }

    /// Each of them, by serial.
    pub fn iter(&self) -> impl Iterator<Item = Serial> + '_ {
        self.0.iter().flatten().copied()
    }
}

/// `(Listener, Holds, Tale)`: what somebody was told, and whose word it goes back to.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Holding {
    /// The first tellers it goes back to: ten who all had it from one bring one.
    pub roots: Voices,
    /// Those who gave their word against it.
    pub denied_by: Voices,
    /// How many mouths it went through to get here; 0 for who says it saw it.
    pub hops: u8,
    /// When it was first heard here, or when its holder last gave its own word on it.
    pub since_tick: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_are_kept_once_by_serial_and_up_to_their_most() {
        let mut voices = Voices::default();
        for raw in [5, 3, 5, 9, 1] {
            voices.add(Serial::new(raw));
        }
        let kept: Vec<u32> = voices.iter().map(Serial::raw).collect();
        assert_eq!(kept, [1, 3, 5, 9]);
        assert!(!voices.add(Serial::new(2)), "no room");
        voices.remove(Serial::new(3));
        assert!(voices.add(Serial::new(2)));
        let kept: Vec<u32> = voices.iter().map(Serial::raw).collect();
        assert_eq!(kept, [1, 2, 5, 9]);
    }

    #[test]
    fn the_voices_that_weigh_most_stay_in_whatever_order_they_come() {
        let weight = |voice: Serial| if voice.raw() == 9 { 3 } else { 1 };
        for order in [[1, 2, 3, 4, 5, 9], [9, 5, 4, 3, 2, 1], [5, 9, 1, 4, 2, 3]] {
            let mut voices = Voices::default();
            for raw in order {
                voices.weigh_in(Serial::new(raw), weight);
            }
            let kept: Vec<u32> = voices.iter().map(Serial::raw).collect();
            assert_eq!(kept, [1, 2, 3, 9], "{order:?}");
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
