//! What a body looks and sounds like in a fight (RFC-0023 §5): which animation group it uses,
//! which action plays a swing or a blow taken, and its sounds.
//!
//! Bodies are told apart by range until a body table exists (`docs/design/basic-uo-parity.md`
//! front 5): the people's bodies, then low ids for monsters and the rest for animals. Sounds
//! come from ModernUO: a creature's `BaseSoundID` gives its attack (`+2`), hurt (`+3`) and
//! death (`+4`) sounds; a person grunts when hurt and cries out when it dies, in a few voices
//! by sex. A person's bare hands sound their punches in `weapons.rs`.

/// The animation group a body draws with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyKind {
    /// The people's bodies (humans, elves, gargoyles and their ghosts).
    Human,
    /// Animals (ClassicUO's low group).
    Animal,
    /// Monsters (ClassicUO's high group).
    Monster,
}

impl BodyKind {
    /// The kind of `body`.
    pub(crate) const fn of(body: u16) -> Self {
        match body {
            0x190..=0x193 | 0x25D..=0x260 | 0x29A..=0x29B | 0x2EE..=0x2EF => Self::Human,
            0x00..=0xC7 => Self::Monster,
            _ => Self::Animal,
        }
    }
}

/// A one-shot animation: the action and how many of its frames play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Animation {
    /// Action in the body's animation group.
    pub action: u16,
    /// Frames to play.
    pub frames: u16,
}

/// The swing of bare hands: wrestle for people, the first attack for animals and monsters,
/// 7 frames as ModernUO plays every swing.
pub(crate) const fn swing(body: u16) -> Animation {
    let action = match BodyKind::of(body) {
        BodyKind::Human => 31,
        BodyKind::Animal => 5,
        BodyKind::Monster => 4,
    };
    Animation { action, frames: 7 }
}

/// The flinch of a body that takes a blow (ModernUO `PlayHurtAnimation`).
pub(crate) const fn hurt(body: u16) -> Animation {
    match BodyKind::of(body) {
        BodyKind::Human => Animation {
            action: 20,
            frames: 5,
        },
        BodyKind::Animal => Animation {
            action: 7,
            frames: 5,
        },
        BodyKind::Monster => Animation {
            action: 10,
            frames: 4,
        },
    }
}

/// A person falling on its back, played backwards when it gets up (RFC-0043 §3): only people
/// are knocked out. 6 frames, as ModernUO's `ColossalBlow` plays the fall.
pub(crate) const FALL: Animation = Animation {
    action: 21,
    frames: 6,
};

/// The sounds a body makes in a fight; `None` where it makes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Sounds {
    /// When it lands a blow.
    pub attack: Option<u16>,
    /// When it takes one. People pick one of a few grunts, see [`hurt_sound`].
    pub hurt: Option<u16>,
    /// When it dies. People pick one of a few cries, see [`death_sound`].
    pub death: Option<u16>,
}

/// A creature's sounds from its `BaseSoundID`.
const fn from_base(base: u16) -> Sounds {
    Sounds {
        attack: Some(base + 2),
        hurt: Some(base + 3),
        death: Some(base + 4),
    }
}

/// The sounds of `body`. Bodies with no entry here are silent until the creature table gives
/// each its own.
pub(crate) const fn sounds(body: u16) -> Sounds {
    match body {
        // A rabbit overrides its sounds in ModernUO.
        0xCD => Sounds {
            attack: Some(0xC9),
            hurt: Some(0xCA),
            death: Some(0xCB),
        },
        0xC9 => from_base(0x69),
        // A giant spider.
        0x1C => from_base(0x388),
        _ => Sounds {
            attack: None,
            hurt: None,
            death: None,
        },
    }
}

/// Whether `body` is a woman's.
pub(crate) const fn female(body: u16) -> bool {
    matches!(body, 0x191 | 0x193 | 0x25E | 0x260 | 0x29B)
}

/// The sound of `body` taking a blow that does not kill it, picked by `roll` among a person's
/// grunts: 5 for women from `0x14B`, 6 for men from `0x154` (the classic client's `foomph*`
/// and `moomph*`; ModernUO's people take blows in silence).
pub(crate) const fn hurt_sound(body: u16, roll: u64) -> Option<u16> {
    if let BodyKind::Human = BodyKind::of(body) {
        let (first, count) = if female(body) { (0x14B, 5) } else { (0x154, 6) };
        // `roll % count` is below 6, so it fits.
        #[allow(clippy::cast_possible_truncation)]
        return Some(first + (roll % count) as u16);
    }
    sounds(body).hurt
}

/// The sound of `body` dying, picked by `roll` among a person's cries: 4 for women from
/// `0x314`, 5 for men from `0x423` (ModernUO `Mobile.GetDeathSound`).
pub(crate) const fn death_sound(body: u16, roll: u64) -> Option<u16> {
    if let BodyKind::Human = BodyKind::of(body) {
        let (first, count) = if female(body) { (0x314, 4) } else { (0x423, 5) };
        // `roll % count` is below 5, so it fits.
        #[allow(clippy::cast_possible_truncation)]
        return Some(first + (roll % count) as u16);
    }
    sounds(body).death
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_keep_the_actions_combat_already_used() {
        assert_eq!(swing(0x190).action, 31);
        assert_eq!(swing(0xCD).action, 5, "a rabbit is an animal");
        assert_eq!(swing(0x11).action, 4, "an orc is a monster");
        assert_eq!(hurt(0x191).action, 20);
        assert_eq!(
            hurt(0xC9),
            Animation {
                action: 7,
                frames: 5
            }
        );
        assert_eq!(
            hurt(0x32),
            Animation {
                action: 10,
                frames: 4
            }
        );
    }

    #[test]
    fn creatures_sound_from_their_base_and_people_grunt_and_cry() {
        assert_eq!(sounds(0xC9).attack, Some(0x6B), "a cat");
        assert_eq!(sounds(0xCD).hurt, Some(0xCA), "a rabbit");
        assert_eq!(
            sounds(0x190),
            Sounds::default(),
            "a man's sounds are picked by roll"
        );
        assert_eq!(hurt_sound(0x190, 0), Some(0x154), "a man's first grunt");
        assert_eq!(hurt_sound(0x190, 5), Some(0x159), "a man's last grunt");
        assert_eq!(hurt_sound(0x191, 0), Some(0x14B), "a woman's first grunt");
        assert_eq!(hurt_sound(0x191, 4), Some(0x14F), "a woman's last grunt");
        assert_eq!(hurt_sound(0xCD, 7), Some(0xCA), "a rabbit squeals");
        assert_eq!(hurt_sound(0x11, 7), None, "an orc has no sounds yet");
        assert_eq!(death_sound(0x190, 7), Some(0x425));
        assert_eq!(death_sound(0x191, 7), Some(0x317));
        assert_eq!(death_sound(0xCD, 7), Some(0xCB));
        assert_eq!(death_sound(0x11, 7), None, "an orc has no sounds yet");
    }
}
