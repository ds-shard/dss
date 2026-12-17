//! Weapons (RFC-0023 §7): what the item a mobile wields does in a fight.
//!
//! A weapon is known by its graphic, like a container by its gump (`containers.rs`): the table
//! holds ModernUO's pre-AOS values (`Old*` in each weapon class) for the classic melee
//! weapons, both facings of each. An item on the one- or two-handed layer whose graphic is in
//! the table is the weapon its wearer fights with; anything else (a shield, a torch, nothing)
//! leaves the bare hands, [`FISTS`].
//!
//! The table only describes; the combat planner reads it when a mobile swings, so nothing here
//! is world state and a replay never reads it (the damage travels in `Strike`).

use uo_ecsr::EcsrWorld;
use uo_types::{Layer, Serial};

use animation::{BASH_1H, BASH_2H, PIERCE_1H, PIERCE_2H, SLASH_1H, SLASH_2H};
use skill::{FENCING, MACING, SWORDS};

/// Zero-based skill ids a weapon fights with (ModernUO `SkillName`).
pub(crate) mod skill {
    /// Swordsmanship: swords, axes and polearms.
    pub(crate) const SWORDS: u8 = 40;
    /// Mace Fighting: maces, hammers and staves.
    pub(crate) const MACING: u8 = 41;
    /// Fencing: daggers, krysses, spears and forks.
    pub(crate) const FENCING: u8 = 42;
    /// Wrestling: bare hands.
    pub(crate) const WRESTLING: u8 = crate::gains::WRESTLING;
}

/// `0x6E` actions of a swing by a human body (ModernUO `WeaponAnimation`).
pub(crate) mod animation {
    /// A one-handed slash.
    pub(crate) const SLASH_1H: u16 = 9;
    /// A one-handed thrust.
    pub(crate) const PIERCE_1H: u16 = 10;
    /// A one-handed bash.
    pub(crate) const BASH_1H: u16 = 11;
    /// A two-handed bash.
    pub(crate) const BASH_2H: u16 = 12;
    /// A two-handed slash.
    pub(crate) const SLASH_2H: u16 = 13;
    /// A two-handed thrust.
    pub(crate) const PIERCE_2H: u16 = 14;
    /// Bare hands.
    pub(crate) const WRESTLE: u16 = 31;
}

/// What a weapon does in a fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Weapon {
    /// The skill that decides whether it hits.
    pub(crate) skill: u8,
    /// Swing speed: higher swings faster (ModernUO `OldSpeed`).
    pub(crate) speed: u16,
    /// Least damage before Tactics and Strength.
    pub(crate) min_damage: u16,
    /// Most damage before Tactics and Strength.
    pub(crate) max_damage: u16,
    /// The `0x6E` action of a swing by a human body.
    pub(crate) animation: u16,
}

/// Bare hands. Speed 50 is RFC-0023's phase-1 choice (ModernUO's AOS fists).
pub(crate) const FISTS: Weapon = Weapon {
    skill: skill::WRESTLING,
    speed: 50,
    min_damage: 1,
    max_damage: 8,
    animation: animation::WRESTLE,
};

const fn weapon(skill: u8, speed: u16, min_damage: u16, max_damage: u16, animation: u16) -> Weapon {
    Weapon {
        skill,
        speed,
        min_damage,
        max_damage,
        animation,
    }
}

/// Classic melee weapons by graphic, sorted by graphic for a binary search; each weapon is
/// listed under both of its facings. Values are ModernUO's pre-AOS ones.
const WEAPONS: &[(u16, Weapon)] = &[
    (0x0DF0, weapon(MACING, 35, 8, 33, BASH_2H)), // black staff
    (0x0DF1, weapon(MACING, 35, 8, 33, BASH_2H)), // black staff
    (0x0E89, weapon(MACING, 48, 8, 28, BASH_2H)), // quarter staff
    (0x0E8A, weapon(MACING, 48, 8, 28, BASH_2H)), // quarter staff
    (0x0EC2, weapon(SWORDS, 40, 2, 13, SLASH_1H)), // cleaver
    (0x0EC3, weapon(SWORDS, 40, 2, 13, SLASH_1H)), // cleaver
    (0x0EC4, weapon(SWORDS, 40, 1, 10, SLASH_1H)), // skinning knife
    (0x0EC5, weapon(SWORDS, 40, 1, 10, SLASH_1H)), // skinning knife
    (0x0F45, weapon(SWORDS, 37, 6, 33, SLASH_2H)), // executioner's axe
    (0x0F46, weapon(SWORDS, 37, 6, 33, SLASH_2H)), // executioner's axe
    (0x0F47, weapon(SWORDS, 30, 6, 38, SLASH_2H)), // battle axe
    (0x0F48, weapon(SWORDS, 30, 6, 38, SLASH_2H)), // battle axe
    (0x0F49, weapon(SWORDS, 37, 6, 33, SLASH_2H)), // axe
    (0x0F4A, weapon(SWORDS, 37, 6, 33, SLASH_2H)), // axe
    (0x0F4B, weapon(SWORDS, 37, 5, 35, SLASH_2H)), // double axe
    (0x0F4C, weapon(SWORDS, 37, 5, 35, SLASH_2H)), // double axe
    (0x0F4D, weapon(SWORDS, 26, 5, 43, SLASH_2H)), // bardiche
    (0x0F4E, weapon(SWORDS, 26, 5, 43, SLASH_2H)), // bardiche
    (0x0F51, weapon(FENCING, 55, 3, 15, PIERCE_1H)), // dagger
    (0x0F52, weapon(FENCING, 55, 3, 15, PIERCE_1H)), // dagger
    (0x0F5C, weapon(MACING, 30, 8, 32, BASH_1H)), // mace
    (0x0F5D, weapon(MACING, 30, 8, 32, BASH_1H)), // mace
    (0x0F5E, weapon(SWORDS, 45, 5, 29, SLASH_1H)), // broadsword
    (0x0F5F, weapon(SWORDS, 45, 5, 29, SLASH_1H)), // broadsword
    (0x0F60, weapon(SWORDS, 35, 5, 33, SLASH_1H)), // longsword
    (0x0F61, weapon(SWORDS, 35, 5, 33, SLASH_1H)), // longsword
    (0x0F62, weapon(FENCING, 46, 2, 36, PIERCE_2H)), // spear
    (0x0F63, weapon(FENCING, 46, 2, 36, PIERCE_2H)), // spear
    (0x13AF, weapon(MACING, 40, 9, 27, BASH_1H)), // war axe
    (0x13B0, weapon(MACING, 40, 9, 27, BASH_1H)), // war axe
    (0x13B3, weapon(MACING, 40, 8, 24, BASH_1H)), // club
    (0x13B4, weapon(MACING, 40, 8, 24, BASH_1H)), // club
    (0x13B5, weapon(SWORDS, 43, 4, 30, SLASH_1H)), // scimitar
    (0x13B6, weapon(SWORDS, 43, 4, 30, SLASH_1H)), // scimitar
    (0x13B9, weapon(SWORDS, 30, 6, 34, SLASH_1H)), // viking sword
    (0x13BA, weapon(SWORDS, 30, 6, 34, SLASH_1H)), // viking sword
    (0x13F6, weapon(SWORDS, 40, 2, 14, SLASH_1H)), // butcher knife
    (0x13F7, weapon(SWORDS, 40, 2, 14, SLASH_1H)), // butcher knife
    (0x13F8, weapon(MACING, 33, 10, 30, BASH_2H)), // gnarled staff
    (0x13F9, weapon(MACING, 33, 10, 30, BASH_2H)), // gnarled staff
    (0x13FA, weapon(SWORDS, 30, 6, 38, SLASH_2H)), // large battle axe
    (0x13FB, weapon(SWORDS, 30, 6, 38, SLASH_2H)), // large battle axe
    (0x13FE, weapon(SWORDS, 58, 5, 26, SLASH_1H)), // katana
    (0x13FF, weapon(SWORDS, 58, 5, 26, SLASH_1H)), // katana
    (0x1400, weapon(FENCING, 53, 3, 28, PIERCE_1H)), // kryss
    (0x1401, weapon(FENCING, 53, 3, 28, PIERCE_1H)), // kryss
    (0x1402, weapon(FENCING, 50, 4, 32, PIERCE_1H)), // short spear
    (0x1403, weapon(FENCING, 50, 4, 32, PIERCE_1H)), // short spear
    (0x1404, weapon(FENCING, 45, 4, 32, PIERCE_1H)), // war fork
    (0x1405, weapon(FENCING, 45, 4, 32, PIERCE_1H)), // war fork
    (0x1438, weapon(MACING, 31, 8, 36, BASH_2H)), // war hammer
    (0x1439, weapon(MACING, 31, 8, 36, BASH_2H)), // war hammer
    (0x143A, weapon(MACING, 30, 10, 30, BASH_1H)), // maul
    (0x143B, weapon(MACING, 30, 10, 30, BASH_1H)), // maul
    (0x143C, weapon(MACING, 30, 6, 33, BASH_1H)), // hammer pick
    (0x143D, weapon(MACING, 30, 6, 33, BASH_1H)), // hammer pick
    (0x143E, weapon(SWORDS, 25, 5, 49, SLASH_2H)), // halberd
    (0x143F, weapon(SWORDS, 25, 5, 49, SLASH_2H)), // halberd
    (0x1440, weapon(SWORDS, 45, 6, 28, SLASH_1H)), // cutlass
    (0x1441, weapon(SWORDS, 45, 6, 28, SLASH_1H)), // cutlass
    (0x1442, weapon(SWORDS, 30, 5, 39, SLASH_2H)), // two-handed axe
    (0x1443, weapon(SWORDS, 30, 5, 39, SLASH_2H)), // two-handed axe
];

/// The weapon an item with `graphic` is, if it is one.
pub(crate) fn weapon_of(graphic: u16) -> Option<Weapon> {
    WEAPONS
        .binary_search_by_key(&graphic, |&(g, _)| g)
        .ok()
        .map(|index| WEAPONS[index].1)
}

/// The weapon `mobile` fights with: the first item on its one- or two-handed layer that is a
/// weapon, or its bare hands ([`bare_hands`]).
pub(crate) fn wielded(world: &EcsrWorld, mobile: Serial) -> Weapon {
    world
        .worn_items(mobile)
        .unwrap_or_default()
        .into_iter()
        .filter(|worn| matches!(worn.layer, Layer::OneHanded | Layer::TwoHanded))
        .find_map(|worn| weapon_of(worn.graphic))
        .unwrap_or_else(|| bare_hands(world, mobile))
}

/// [`FISTS`], with the damage range of a creature whose spawn rule gives one (RFC-0023 §11).
pub(crate) fn bare_hands(world: &EcsrWorld, mobile: Serial) -> Weapon {
    match world.creature(mobile).and_then(|creature| creature.damage) {
        Some(range) => Weapon {
            min_damage: range.min,
            max_damage: range.max.max(range.min),
            ..FISTS
        },
        None => FISTS,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_every_weapon_has_both_facings() {
        assert!(
            WEAPONS.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "sorted and unique by graphic"
        );
        for (graphic, weapon) in WEAPONS {
            assert!(weapon.min_damage <= weapon.max_damage, "{graphic:#06X}");
            assert!(weapon.speed > 0, "{graphic:#06X}");
            let facings = WEAPONS.iter().filter(|(_, other)| other == weapon).count();
            assert!(facings >= 2, "{graphic:#06X} lists both facings");
        }
    }

    #[test]
    fn a_katana_is_a_fast_sword() {
        let katana = weapon_of(0x13FF).expect("katana");
        assert_eq!(katana.skill, skill::SWORDS);
        assert_eq!((katana.min_damage, katana.max_damage), (5, 26));
        assert_eq!(katana.speed, 58);
        assert_eq!(weapon_of(0x13FE), Some(katana), "both facings");
        assert_eq!(weapon_of(0x1B7A), None, "a wooden shield is no weapon");
    }
}
