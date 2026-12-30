//! Weapons (RFC-0023 §7): what the item a mobile wields does in a fight.
//!
//! A weapon is known by its graphic, like a container by its gump (`containers.rs`): the table
//! holds ModernUO's pre-AOS values (`Old*` in each weapon class) for the classic melee
//! weapons, both facings of each. An item on the one- or two-handed layer whose graphic is in
//! the table is the weapon its wearer fights with; anything else (a shield, a torch, nothing)
//! leaves the bare hands, [`FISTS`], which sound only in a person's hands
//! ([`Weapon::sounds_for`]).
//!
//! The table only describes; the combat planner reads it when a mobile swings, so nothing here
//! is world state and a replay never reads it (the damage travels in `Strike`).

use uo_ecsr::{EcsrWorld, MaterialProps, MaterialState};
use uo_types::{Layer, Serial};

use crate::bodies::BodyKind;

use animation::{BASH_1H, BASH_2H, PIERCE_1H, PIERCE_2H, SLASH_1H, SLASH_2H};
use skill::{
    ADAGAS, ALABARDAS, CAJADOS, ESPADAS_1M, LANCAS, MACAS, MACHADOS_1M, MACHADOS_PESADOS, MARTELOS,
};

/// Catalog skills a weapon fights with (RFC-0046): each kind of classic weapon has the trunk
/// of its own kind in place of Swordsmanship, Mace Fighting and Fencing.
pub(crate) mod skill {
    pub(crate) use uo_types::skill_ids::{
        ADAGAS, ALABARDAS, CAJADOS, ESPADAS_1M, LANCAS, MACAS, MACHADOS_1M, MACHADOS_PESADOS,
        MARTELOS,
    };
    /// Wrestling: bare hands.
    pub(crate) const WRESTLING: u16 = crate::gains::WRESTLING;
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

/// `0x54` sounds of each kind of weapon (ModernUO `DefHitSound`, `DefMissSound`).
pub(crate) mod sound {
    /// The sound of a blow that lands and of one that misses.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct Sounds {
        /// A blow that lands.
        pub(crate) hit: u16,
        /// A blow that misses.
        pub(crate) miss: u16,
    }

    const fn sounds(hit: u16, miss: u16) -> Sounds {
        Sounds { hit, miss }
    }

    /// Axes.
    pub(crate) const AXE: Sounds = sounds(0x232, 0x23A);
    /// Maces, hammers and the war axe.
    pub(crate) const BASH: Sounds = sounds(0x233, 0x239);
    /// Staves.
    pub(crate) const STAFF: Sounds = sounds(0x233, 0x239);
    /// Knives and the dagger.
    pub(crate) const KNIFE: Sounds = sounds(0x23B, 0x238);
    /// Polearms.
    pub(crate) const POLEARM: Sounds = sounds(0x237, 0x238);
    /// Broadsword, longsword, viking sword.
    pub(crate) const LONG_BLADE: Sounds = sounds(0x237, 0x23A);
    /// Katana, scimitar, cutlass.
    pub(crate) const CURVED_BLADE: Sounds = sounds(0x23B, 0x23A);
    /// The kryss.
    pub(crate) const KRYSS: Sounds = sounds(0x23C, 0x238);
    /// Spears.
    pub(crate) const SPEAR: Sounds = sounds(0x23C, 0x238);
    /// The war fork.
    pub(crate) const WAR_FORK: Sounds = sounds(0x236, 0x238);
    /// A person's bare hands: a punch landing (`hit01`) and a fist cutting air (`swish01`),
    /// by the classic client's sound names; ModernUO's fists are silent.
    pub(crate) const FISTS: Sounds = sounds(0x135, 0x238);
}

/// What a weapon does in a fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Weapon {
    /// The skill that decides whether it hits.
    pub(crate) skill: u16,
    /// Swing speed: higher swings faster (ModernUO `OldSpeed`).
    pub(crate) speed: u16,
    /// Least damage before Tactics and Strength.
    pub(crate) min_damage: u16,
    /// Most damage before Tactics and Strength.
    pub(crate) max_damage: u16,
    /// The `0x6E` action of a swing by a human body.
    pub(crate) animation: u16,
    /// The `0x54` sounds of a blow that lands and of one that misses, when the attacker's body
    /// has no attack sound of its own; `None` for bare hands, see [`Weapon::sounds_for`].
    pub(crate) sounds: Option<sound::Sounds>,
}

impl Weapon {
    /// Adds the damage of what it is made of, as worn as it is.
    pub(crate) const fn harden(&mut self, props: &MaterialProps, state: Option<&MaterialState>) {
        let bonus = crate::metal_tiers::material_damage_bonus(props, state);
        self.min_damage = self.min_damage.saturating_add(bonus);
        self.max_damage = self.max_damage.saturating_add(bonus);
    }

    /// The sounds of this weapon swung by `body`: its own, or for bare hands a person's
    /// punches ([`sound::FISTS`]); any other body's bare hands are silent.
    pub(crate) const fn sounds_for(&self, body: u16) -> Option<sound::Sounds> {
        match self.sounds {
            Some(sounds) => Some(sounds),
            None if matches!(BodyKind::of(body), BodyKind::Human) => Some(sound::FISTS),
            None => None,
        }
    }
}

/// Bare hands. Speed 50 is RFC-0023's phase-1 choice (ModernUO's AOS fists).
pub(crate) const FISTS: Weapon = Weapon {
    skill: skill::WRESTLING,
    speed: 50,
    min_damage: 1,
    max_damage: 8,
    animation: animation::WRESTLE,
    sounds: None,
};

const fn weapon(
    skill: u16,
    speed: u16,
    min_damage: u16,
    max_damage: u16,
    animation: u16,
    sounds: sound::Sounds,
) -> Weapon {
    Weapon {
        skill,
        speed,
        min_damage,
        max_damage,
        animation,
        sounds: Some(sounds),
    }
}

/// Classic melee weapons by graphic, sorted by graphic for a binary search; each weapon is
/// listed under both of its facings. Values are ModernUO's pre-AOS ones.
const WEAPONS: &[(u16, Weapon)] = &[
    (0x0DF0, weapon(CAJADOS, 35, 8, 33, BASH_2H, sound::STAFF)), // black staff
    (0x0DF1, weapon(CAJADOS, 35, 8, 33, BASH_2H, sound::STAFF)), // black staff
    (0x0E89, weapon(CAJADOS, 48, 8, 28, BASH_2H, sound::STAFF)), // quarter staff
    (0x0E8A, weapon(CAJADOS, 48, 8, 28, BASH_2H, sound::STAFF)), // quarter staff
    (0x0EC2, weapon(ADAGAS, 40, 2, 13, SLASH_1H, sound::KNIFE)), // cleaver
    (0x0EC3, weapon(ADAGAS, 40, 2, 13, SLASH_1H, sound::KNIFE)), // cleaver
    (0x0EC4, weapon(ADAGAS, 40, 1, 10, SLASH_1H, sound::KNIFE)), // skinning knife
    (0x0EC5, weapon(ADAGAS, 40, 1, 10, SLASH_1H, sound::KNIFE)), // skinning knife
    (
        0x0F45,
        weapon(MACHADOS_PESADOS, 37, 6, 33, SLASH_2H, sound::AXE),
    ), // executioner's axe
    (
        0x0F46,
        weapon(MACHADOS_PESADOS, 37, 6, 33, SLASH_2H, sound::AXE),
    ), // executioner's axe
    (
        0x0F47,
        weapon(MACHADOS_PESADOS, 30, 6, 38, SLASH_2H, sound::AXE),
    ), // battle axe
    (
        0x0F48,
        weapon(MACHADOS_PESADOS, 30, 6, 38, SLASH_2H, sound::AXE),
    ), // battle axe
    (
        0x0F49,
        weapon(MACHADOS_PESADOS, 37, 6, 33, SLASH_2H, sound::AXE),
    ), // axe
    (
        0x0F4A,
        weapon(MACHADOS_PESADOS, 37, 6, 33, SLASH_2H, sound::AXE),
    ), // axe
    (
        0x0F4B,
        weapon(MACHADOS_PESADOS, 37, 5, 35, SLASH_2H, sound::AXE),
    ), // double axe
    (
        0x0F4C,
        weapon(MACHADOS_PESADOS, 37, 5, 35, SLASH_2H, sound::AXE),
    ), // double axe
    (
        0x0F4D,
        weapon(ALABARDAS, 26, 5, 43, SLASH_2H, sound::POLEARM),
    ), // bardiche
    (
        0x0F4E,
        weapon(ALABARDAS, 26, 5, 43, SLASH_2H, sound::POLEARM),
    ), // bardiche
    (0x0F51, weapon(ADAGAS, 55, 3, 15, PIERCE_1H, sound::KNIFE)), // dagger
    (0x0F52, weapon(ADAGAS, 55, 3, 15, PIERCE_1H, sound::KNIFE)), // dagger
    (0x0F5C, weapon(MACAS, 30, 8, 32, BASH_1H, sound::BASH)),    // mace
    (0x0F5D, weapon(MACAS, 30, 8, 32, BASH_1H, sound::BASH)),    // mace
    (
        0x0F5E,
        weapon(ESPADAS_1M, 45, 5, 29, SLASH_1H, sound::LONG_BLADE),
    ), // broadsword
    (
        0x0F5F,
        weapon(ESPADAS_1M, 45, 5, 29, SLASH_1H, sound::LONG_BLADE),
    ), // broadsword
    (
        0x0F60,
        weapon(ESPADAS_1M, 35, 5, 33, SLASH_1H, sound::LONG_BLADE),
    ), // longsword
    (
        0x0F61,
        weapon(ESPADAS_1M, 35, 5, 33, SLASH_1H, sound::LONG_BLADE),
    ), // longsword
    (0x0F62, weapon(LANCAS, 46, 2, 36, PIERCE_2H, sound::SPEAR)), // spear
    (0x0F63, weapon(LANCAS, 46, 2, 36, PIERCE_2H, sound::SPEAR)), // spear
    (0x13AF, weapon(MACHADOS_1M, 40, 9, 27, BASH_1H, sound::BASH)), // war axe
    (0x13B0, weapon(MACHADOS_1M, 40, 9, 27, BASH_1H, sound::BASH)), // war axe
    (0x13B3, weapon(MACAS, 40, 8, 24, BASH_1H, sound::BASH)),    // club
    (0x13B4, weapon(MACAS, 40, 8, 24, BASH_1H, sound::BASH)),    // club
    (
        0x13B5,
        weapon(ESPADAS_1M, 43, 4, 30, SLASH_1H, sound::CURVED_BLADE),
    ), // scimitar
    (
        0x13B6,
        weapon(ESPADAS_1M, 43, 4, 30, SLASH_1H, sound::CURVED_BLADE),
    ), // scimitar
    (
        0x13B9,
        weapon(ESPADAS_1M, 30, 6, 34, SLASH_1H, sound::LONG_BLADE),
    ), // viking sword
    (
        0x13BA,
        weapon(ESPADAS_1M, 30, 6, 34, SLASH_1H, sound::LONG_BLADE),
    ), // viking sword
    (0x13F6, weapon(ADAGAS, 40, 2, 14, SLASH_1H, sound::KNIFE)), // butcher knife
    (0x13F7, weapon(ADAGAS, 40, 2, 14, SLASH_1H, sound::KNIFE)), // butcher knife
    (0x13F8, weapon(CAJADOS, 33, 10, 30, BASH_2H, sound::STAFF)), // gnarled staff
    (0x13F9, weapon(CAJADOS, 33, 10, 30, BASH_2H, sound::STAFF)), // gnarled staff
    (
        0x13FA,
        weapon(MACHADOS_PESADOS, 30, 6, 38, SLASH_2H, sound::AXE),
    ), // large battle axe
    (
        0x13FB,
        weapon(MACHADOS_PESADOS, 30, 6, 38, SLASH_2H, sound::AXE),
    ), // large battle axe
    (
        0x13FE,
        weapon(ESPADAS_1M, 58, 5, 26, SLASH_1H, sound::CURVED_BLADE),
    ), // katana
    (
        0x13FF,
        weapon(ESPADAS_1M, 58, 5, 26, SLASH_1H, sound::CURVED_BLADE),
    ), // katana
    (0x1400, weapon(ADAGAS, 53, 3, 28, PIERCE_1H, sound::KRYSS)), // kryss
    (0x1401, weapon(ADAGAS, 53, 3, 28, PIERCE_1H, sound::KRYSS)), // kryss
    (0x1402, weapon(LANCAS, 50, 4, 32, PIERCE_1H, sound::SPEAR)), // short spear
    (0x1403, weapon(LANCAS, 50, 4, 32, PIERCE_1H, sound::SPEAR)), // short spear
    (
        0x1404,
        weapon(LANCAS, 45, 4, 32, PIERCE_1H, sound::WAR_FORK),
    ), // war fork
    (
        0x1405,
        weapon(LANCAS, 45, 4, 32, PIERCE_1H, sound::WAR_FORK),
    ), // war fork
    (0x1438, weapon(MARTELOS, 31, 8, 36, BASH_2H, sound::BASH)), // war hammer
    (0x1439, weapon(MARTELOS, 31, 8, 36, BASH_2H, sound::BASH)), // war hammer
    (0x143A, weapon(MARTELOS, 30, 10, 30, BASH_1H, sound::BASH)), // maul
    (0x143B, weapon(MARTELOS, 30, 10, 30, BASH_1H, sound::BASH)), // maul
    (0x143C, weapon(MARTELOS, 30, 6, 33, BASH_1H, sound::BASH)), // hammer pick
    (0x143D, weapon(MARTELOS, 30, 6, 33, BASH_1H, sound::BASH)), // hammer pick
    (
        0x143E,
        weapon(ALABARDAS, 25, 5, 49, SLASH_2H, sound::POLEARM),
    ), // halberd
    (
        0x143F,
        weapon(ALABARDAS, 25, 5, 49, SLASH_2H, sound::POLEARM),
    ), // halberd
    (
        0x1440,
        weapon(ESPADAS_1M, 45, 6, 28, SLASH_1H, sound::CURVED_BLADE),
    ), // cutlass
    (
        0x1441,
        weapon(ESPADAS_1M, 45, 6, 28, SLASH_1H, sound::CURVED_BLADE),
    ), // cutlass
    (
        0x1442,
        weapon(MACHADOS_PESADOS, 30, 5, 39, SLASH_2H, sound::AXE),
    ), // two-handed axe
    (
        0x1443,
        weapon(MACHADOS_PESADOS, 30, 5, 39, SLASH_2H, sound::AXE),
    ), // two-handed axe
];

/// The weapon an item with `graphic` is, if it is one.
pub(crate) fn weapon_of(graphic: u16) -> Option<Weapon> {
    WEAPONS
        .binary_search_by_key(&graphic, |&(g, _)| g)
        .ok()
        .map(|index| WEAPONS[index].1)
}

/// Whether an item with `graphic` worn on `layer` leaves no hand free: a weapon on the two-handed
/// layer. What else goes there, a shield or a torch, takes one hand.
pub(crate) fn takes_both_hands(layer: Layer, graphic: u16) -> bool {
    layer == Layer::TwoHanded && weapon_of(graphic).is_some()
}

/// What `mobile` wears that comes off for `item` to go on its `layer`, by layer: what is there
/// already and, as a weapon that takes both hands shares them with nothing, the one-handed item
/// for such a weapon and such a weapon for a one-handed item.
pub(crate) fn in_the_way(
    world: &EcsrWorld,
    mobile: Serial,
    item: Serial,
    layer: Layer,
) -> Vec<Serial> {
    let graphic = world.item_graphic(item).unwrap_or(0);
    let both_hands = takes_both_hands(layer, graphic);
    world
        .worn_items(mobile)
        .unwrap_or_default()
        .into_iter()
        .filter(|worn| {
            worn.layer == layer
                || (both_hands && worn.layer == Layer::OneHanded)
                || (layer == Layer::OneHanded && takes_both_hands(worn.layer, worn.graphic))
        })
        .map(|worn| worn.serial)
        .collect()
}

/// The weapon item `mobile` wields (if any) and its stats, including any bonus derived from its
/// orthogonal [`uo_ecsr::MaterialProps`] and [`uo_ecsr::MaterialState`] (RFC-0006 Pillar B1).
pub(crate) fn wielded_item(world: &EcsrWorld, mobile: Serial) -> (Option<Serial>, Weapon) {
    let found = world
        .worn_items(mobile)
        .unwrap_or_default()
        .into_iter()
        .filter(|worn| matches!(worn.layer, Layer::OneHanded | Layer::TwoHanded))
        .find_map(|worn| weapon_of(worn.graphic).map(|weapon| (worn.serial, weapon)));
    let Some((serial, mut weapon)) = found else {
        return (None, bare_hands(world, mobile));
    };
    if let Ok(Some(props)) = world.material_props(serial) {
        let state = world.material_state(serial).ok().flatten();
        weapon.harden(&props, state.as_ref());
    }
    (Some(serial), weapon)
}

/// The weapon `mobile` fights with: the first item on its one- or two-handed layer that is a
/// weapon, or its bare hands ([`bare_hands`]).
pub(crate) fn wielded(world: &EcsrWorld, mobile: Serial) -> Weapon {
    wielded_item(world, mobile).1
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
    fn only_a_persons_bare_hands_sound() {
        assert_eq!(FISTS.sounds_for(0x190), Some(sound::FISTS), "a man punches");
        assert_eq!(
            FISTS.sounds_for(0x191),
            Some(sound::FISTS),
            "a woman punches"
        );
        assert_eq!(FISTS.sounds_for(0xD9), None, "a dog's paws are silent");
        let katana = weapon_of(0x13FF).expect("katana");
        assert_eq!(katana.sounds_for(0x190), Some(sound::CURVED_BLADE));
        assert_eq!(
            katana.sounds_for(0x11),
            Some(sound::CURVED_BLADE),
            "an orc's katana"
        );
    }

    #[test]
    fn a_katana_is_a_fast_sword() {
        let katana = weapon_of(0x13FF).expect("katana");
        assert_eq!(katana.skill, skill::ESPADAS_1M);
        assert_eq!((katana.min_damage, katana.max_damage), (5, 26));
        assert_eq!(katana.speed, 58);
        assert_eq!(weapon_of(0x13FE), Some(katana), "both facings");
        assert_eq!(weapon_of(0x1B7A), None, "a wooden shield is no weapon");
    }
}
