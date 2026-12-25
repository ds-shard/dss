//! Food and potions (basic parity front 8): what each one does, decided without the world.
//!
//! As with weapons, the kind of item goes by its graphic (RFC-0021): [`food_fill`] says how
//! filling a food is, and [`potion_of`] which potion a bottle is. The shard checks the rules
//! and applies the outcome as commands (`Eat`, `ConsumeItem`, `Restore`, `GrowHungry`), so a
//! replay never rolls (RFC-0008 invariant 2). Nothing here is saved: the time a heal potion
//! frees up again and the next food decay are planners, lost on a restart like the others.
//!
//! The rules are ModernUO's before Age of Shadows. Food (`Food.cs`, `FoodDecay.cs`): hunger runs
//! from 0 to 20; eating adds the food's fill, up to 20, and gives back 6 to 8 stamina plus a
//! fifth of the fill; a player who is full cannot eat; every 5 minutes each player online
//! grows one step hungrier. Potions (`BaseHealPotion.cs`, `BaseRefreshPotion.cs`): a heal
//! potion heals 6 to 20 hits and no other heal potion can be drunk for 10 seconds; a refresh
//! potion gives back a quarter of the stamina pool. Both need a free hand and are refused when
//! the pool is already full.
//!
//! Cure and poison potions (RFC-0029, `BaseCurePotion.cs`, `BasePoisonPotion.cs`) share one
//! graphic per kind across strengths, so the strength goes by the first word of the item's
//! name, as the client shows it: "lesser", "greater", "deadly", or none for the regular one. A
//! poison potion poisons whoever drinks it; a cure potion cures the poison by a chance that
//! falls with the poison's level and rises with the potion's strength.

use uo_types::Serial;

use crate::creatures::mix;

/// Simulation ticks a second.
pub(crate) const TICKS_PER_SECOND: u64 = 20;
/// Ticks between two steps of hunger for the players online (ModernUO: 5 minutes).
pub(crate) const HUNGER_DECAY_TICKS: u64 = 5 * 60 * TICKS_PER_SECOND;
/// Ticks before a heal potion can be drunk again after one (ModernUO: 10 seconds).
pub(crate) const HEAL_POTION_DELAY_TICKS: u64 = 10 * TICKS_PER_SECOND;
/// Hits a heal potion heals (ModernUO `HealPotion` before Age of Shadows).
pub(crate) const HEAL_POTION_HITS: (u16, u16) = (6, 20);
/// Share of the stamina pool a refresh potion gives back, in percent.
pub(crate) const REFRESH_PERCENT: u16 = 25;
/// Sound of drinking (ModernUO `PlayDrinkEffect`).
pub(crate) const DRINK_SOUND: u16 = 0x2D6;
/// First of the three eating sounds (ModernUO plays `0x3A`, `0x3B` or `0x3C`).
pub(crate) const EAT_SOUND: u16 = 0x3A;
/// The eat-and-drink action of a human body, 5 frames (ModernUO `Animate(34, 5, ...)`).
pub(crate) const EAT_ACTION: u16 = 34;
/// Salt that keeps food and potion rolls apart from the other rolls of the same tick.
const FOOD_SALT: u64 = 0xF00D_0000_0000_0001;

/// A potion that can be drunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Potion {
    /// Yellow: heals hits.
    Heal,
    /// Red: gives back stamina.
    Refresh,
    /// Orange: cures poison, by its strength (0 lesser, 1 regular, 2 greater).
    Cure(u8),
    /// Green: poisons whoever drinks it, at its level (0 lesser to 3 deadly).
    Poison(u8),
}

/// Which potion a bottle of `graphic` named `name` is, if it is one that can be drunk here.
pub(crate) fn potion_of(graphic: u16, name: &str) -> Option<Potion> {
    match graphic {
        0x0F0C => Some(Potion::Heal),
        0x0F0B => Some(Potion::Refresh),
        0x0F07 => Some(Potion::Cure(grade(name).min(2))),
        0x0F0A => Some(Potion::Poison(grade(name))),
        _ => None,
    }
}

/// The strength a potion's name gives it: 0 lesser, 1 regular, 2 greater, 3 deadly.
fn grade(name: &str) -> u8 {
    let first = name.split_whitespace().next().unwrap_or_default();
    if first.eq_ignore_ascii_case("lesser") {
        0
    } else if first.eq_ignore_ascii_case("greater") {
        2
    } else if first.eq_ignore_ascii_case("deadly") {
        3
    } else {
        1
    }
}

/// The chance, in percent, that a cure potion of `strength` cures poison `level` (ModernUO's
/// `LevelInfo` before Age of Shadows): a lesser cure never cures a deadly poison, a greater one
/// a lethal poison a quarter of the time.
pub(crate) const fn cure_chance(strength: u8, level: u8) -> u64 {
    match (strength, level) {
        (0, 0) | (1, 1) | (2, 3) => 75,
        (0, 1) | (1, 2) => 50,
        (0, 2) | (1, 3) => 15,
        (1 | 2, 0) | (2, 1 | 2) => 100,
        (2, 4) => 25,
        _ => 0,
    }
}

/// Whether a cure potion of `strength` drunk by `mobile` at `tick` cures poison `level`.
pub(crate) fn cures(mobile: Serial, tick: u64, strength: u8, level: u8) -> bool {
    roll(mobile, tick, 4) % 100 < cure_chance(strength, level)
}

/// Sound of a cure (ModernUO `PlaySound(0x1E0)`).
pub(crate) const CURE_SOUND: u16 = 0x1E0;

/// How filling a food of `graphic` is (ModernUO `FillFactor`), if it is food.
pub(crate) const fn food_fill(graphic: u16) -> Option<u8> {
    let fill = match graphic {
        // Bacon, cheese slices, fruit and vegetables.
        0x0979 | 0x097C | 0x0994 | 0x09D0 | 0x09D1 | 0x09D2 | 0x0C64 | 0x0C66 | 0x0C74 | 0x0C81
        | 0x0D3A | 0x171F => 1,
        // Bread loaves, French bread, slabs of bacon, fish steaks, cheese.
        0x103B | 0x098C | 0x0976 | 0x097B | 0x097D | 0x097E => 3,
        // Fried eggs, sausage, cookies, muffins, chicken legs.
        0x09B6 | 0x09C0 | 0x160B | 0x09EB | 0x1608 => 4,
        // Cooked birds, hams, ribs, pies, legs of lamb, fruit baskets, watermelons.
        0x09B7 | 0x09C9 | 0x09F2 | 0x1041 | 0x160A | 0x0993 | 0x0C5C => 5,
        // Pizza.
        0x1040 => 6,
        // Cake.
        0x09E9 => 10,
        // A roast pig.
        0x09BB => 20,
        _ => return None,
    };
    Some(fill)
}

/// The roll of `mobile` at `tick` for `what`, hashed like every other roll.
fn roll(mobile: Serial, tick: u64, what: u64) -> u64 {
    mix(u64::from(mobile.raw()) ^ mix(tick ^ FOOD_SALT ^ what))
}

/// Stamina a food of `fill` gives back: 6 to 8, plus a fifth of the fill.
pub(crate) fn eat_stamina(mobile: Serial, tick: u64, fill: u8) -> u16 {
    let base = 6 + u16::try_from(roll(mobile, tick, 1) % 3).unwrap_or(0);
    base + u16::from(fill) / 5
}

/// One of the three eating sounds.
pub(crate) fn eat_sound(mobile: Serial, tick: u64) -> u16 {
    EAT_SOUND + u16::try_from(roll(mobile, tick, 2) % 3).unwrap_or(0)
}

/// Hits a heal potion drunk by `mobile` at `tick` heals.
pub(crate) fn heal_potion_hits(mobile: Serial, tick: u64) -> u16 {
    let (min, max) = HEAL_POTION_HITS;
    let span = u64::from(max - min + 1);
    min + u16::try_from(roll(mobile, tick, 3) % span).unwrap_or(0)
}

/// Stamina a refresh potion gives back from a pool of `stam_max`: a quarter, at least 1.
pub(crate) fn refresh_stamina(stam_max: u16) -> u16 {
    (stam_max / (100 / REFRESH_PERCENT)).max(1)
}

/// What the eater is told after eating, by how fed it is now (ModernUO's cliloc 500868 to
/// 500872).
pub(crate) const fn after_eating(hunger: u8) -> &'static str {
    match hunger {
        0..=4 => "You eat the food, but are still extremely hungry.",
        5..=9 => "You eat the food, and begin to feel more satiated.",
        10..=14 => "After eating the food, you feel much less hungry.",
        15..=19 => "You feel quite full after consuming the food.",
        _ => "You manage to eat the food, but you are stuffed!",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn food_and_potions_go_by_graphic() {
        assert_eq!(food_fill(0x103B), Some(3), "a loaf of bread");
        assert_eq!(food_fill(0x09D0), Some(1), "an apple");
        assert_eq!(food_fill(0x09BB), Some(20), "a roast pig");
        assert_eq!(food_fill(0x0E21), None, "bandages are no food");
        assert_eq!(potion_of(0x0F0C, "heal potion"), Some(Potion::Heal));
        assert_eq!(potion_of(0x0F0B, "refresh potion"), Some(Potion::Refresh));
        assert_eq!(
            potion_of(0x0F07, "Lesser Cure Potion"),
            Some(Potion::Cure(0))
        );
        assert_eq!(potion_of(0x0F07, "cure potion"), Some(Potion::Cure(1)));
        assert_eq!(
            potion_of(0x0F07, "greater cure potion"),
            Some(Potion::Cure(2))
        );
        assert_eq!(
            potion_of(0x0F0A, "deadly poison potion"),
            Some(Potion::Poison(3))
        );
        assert_eq!(potion_of(0x0F0A, ""), Some(Potion::Poison(1)));
        assert_eq!(potion_of(0x0F08, "agility potion"), None);
    }

    #[test]
    fn cures_follow_modernuo_chances() {
        assert_eq!(cure_chance(0, 0), 75);
        assert_eq!(
            cure_chance(0, 3),
            0,
            "a lesser cure never beats deadly poison"
        );
        assert_eq!(cure_chance(1, 0), 100);
        assert_eq!(cure_chance(1, 4), 0);
        assert_eq!(cure_chance(2, 2), 100);
        assert_eq!(cure_chance(2, 4), 25);
        let who = Serial::new(9);
        assert!((0..200).all(|tick| cures(who, tick, 2, 0)));
        assert!(!(0..200).any(|tick| cures(who, tick, 0, 4)));
        let some = (0..200).filter(|&tick| cures(who, tick, 1, 2)).count();
        assert!((60..140).contains(&some), "about half: {some}");
    }

    #[test]
    fn rolls_stay_in_modernuo_ranges() {
        for tick in 0..500 {
            let who = Serial::new(7);
            assert!((6..=8).contains(&eat_stamina(who, tick, 3)));
            assert!((10..=12).contains(&eat_stamina(who, tick, 20)));
            assert!((0x3A..=0x3C).contains(&eat_sound(who, tick)));
            assert!((6..=20).contains(&heal_potion_hits(who, tick)));
        }
        assert_eq!(refresh_stamina(100), 25);
        assert_eq!(refresh_stamina(3), 1);
    }

    #[test]
    fn the_eater_hears_how_full_it_is() {
        assert_eq!(
            after_eating(3),
            "You eat the food, but are still extremely hungry."
        );
        assert_eq!(
            after_eating(19),
            "You feel quite full after consuming the food."
        );
        assert_eq!(
            after_eating(20),
            "You manage to eat the food, but you are stuffed!"
        );
    }
}
