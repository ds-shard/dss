//! Arms Lore from the skill window (RFC-0015 §6), as ModernUO's `ArmsLore` handler does it.
//!
//! The player picks a weapon or a piece of armor within [`ARMS_LORE_RANGE`] tiles (on the
//! ground, worn or in a pack). The use rolls Arms Lore from `0` to `100.0`; a success tells,
//! in the client's own phrases (`0xC1`), the item's condition and how hard a weapon hits, or
//! how well armor protects. Damage and protection count what the item's material adds
//! (`metal_tiers`), as the fight does.
//!
//! A weapon's kind picks the phrase: fencing weapons pierce, maces bash, blades slash, and
//! axes, polearms and staves take ModernUO's general phrases. Whether it is two-handed comes
//! from its swing. Only the gain goes through the op-log.

use uo_net::SessionId;
use uo_protocol::{LocalizedMessage, ServerPacket, TargetFlags};

use crate::gains;
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};
use crate::weapons::{Weapon, animation, skill, sound, weapon_of};

/// Zero-based id of Arms Lore.
pub(crate) const ARMS_LORE: u8 = 4;
/// How far, in tiles, the item may be (ModernUO `Target(2, …)`).
pub(crate) const ARMS_LORE_RANGE: u16 = 2;
/// Ticks before the next skill use (ModernUO 1 s).
pub(crate) const ARMS_LORE_DELAY_TICKS: u64 = 20;

/// "What item do you wish to get information about?"
const PROMPT: u32 = 500_349;
/// "This is neither weapon nor armor."
const NEITHER: u32 = 500_352;
/// "You are not certain..."
const NOT_CERTAIN: u32 = 500_353;
/// "That is too far away."
const TOO_FAR: u32 = 500_446;
/// The first of the ten phrases on an item's condition, from worst to best.
const CONDITION: u32 = 1_038_285;
/// The first of the phrases on how well armor protects.
const PROTECTION: u32 = 1_038_295;

/// How a weapon is worded: ModernUO's `WeaponType`, as far as Arms Lore tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Daggers, krysses, spears and forks.
    Piercing,
    /// Blades.
    Slashing,
    /// Maces, hammers and the war axe.
    Bashing,
    /// Axes, polearms and staves.
    General,
}

impl Kind {
    /// The kind of `weapon`.
    pub(crate) fn of(weapon: &Weapon) -> Self {
        if weapon.skill == skill::FENCING {
            return Self::Piercing;
        }
        match weapon.sounds {
            Some(s) if s == sound::BASH => Self::Bashing,
            Some(s) if s == sound::KNIFE || s == sound::LONG_BLADE || s == sound::CURVED_BLADE => {
                Self::Slashing
            }
            _ => Self::General,
        }
    }

    /// The first phrase of this kind (ModernUO `1038216` and the ones after it).
    const fn first(self) -> u32 {
        match self {
            Self::General => 1_038_216,
            Self::Piercing => 1_038_218,
            Self::Slashing => 1_038_220,
            Self::Bashing => 1_038_222,
        }
    }
}

/// The phrase on an item's condition: `integrity` out of `max` in tenths, `0` to `9`.
pub(crate) fn condition(integrity: u16, max: u16) -> u32 {
    let tenth = u32::from(integrity) * 10 / u32::from(max.max(1));
    CONDITION + tenth.min(9)
}

/// The phrase on how hard `weapon` hits: its mean damage, in steps of 5 up to 30, by kind and
/// by hands.
pub(crate) fn damage(weapon: &Weapon) -> u32 {
    let mean = (weapon.min_damage + weapon.max_damage) / 2;
    let step = if mean < 3 {
        0
    } else {
        u32::from(mean.min(30)).div_ceil(5)
    };
    let two_handed = matches!(
        weapon.animation,
        animation::BASH_2H | animation::SLASH_2H | animation::PIERCE_2H
    );
    Kind::of(weapon).first() + u32::from(two_handed) + step * 9
}

/// The phrase on how well armor of `rating` protects, in steps of 5 up to 35.
pub(crate) fn protection(rating: u16) -> u32 {
    PROTECTION + u32::from(rating.min(35)).div_ceil(5)
}

impl ShardState {
    /// `0x12`: the player uses Arms Lore and gets a cursor to pick the item.
    pub(crate) async fn use_arms_lore(&mut self, session: SessionId) {
        self.send_packet(
            session,
            ServerPacket::LocalizedMessage(LocalizedMessage::system(PROMPT)),
        )
        .await;
        self.ask_target(session, Purpose::ArmsLore, TargetFlags::Neutral, false)
            .await;
    }

    /// The player picked what to study with Arms Lore.
    pub(crate) async fn arms_lore_target(&mut self, session: SessionId, picked: Picked) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let say = |number| ServerPacket::LocalizedMessage(LocalizedMessage::system(number));
        let Picked::Object(item) = picked else {
            return;
        };
        let graphic = item
            .is_item()
            .then(|| self.world.item_graphic(item).ok())
            .flatten();
        let weapon = graphic.and_then(weapon_of);
        let armor = graphic.and_then(crate::armor::rating_of);
        if weapon.is_none() && armor.is_none() {
            self.send_packet(session, say(NEITHER)).await;
            return;
        }
        let near = self.world.entity_tile(item).is_ok_and(|(facet, pos)| {
            facet == me.facet && pos.chebyshev_distance(me.pos) <= ARMS_LORE_RANGE
        });
        if !near {
            self.send_packet(session, say(TOO_FAR)).await;
            return;
        }
        let succeeded = self
            .use_skill(
                own,
                ARMS_LORE,
                gains::Difficulty::Range { min: 0, max: 1000 },
            )
            .await;
        if !succeeded {
            self.send_packet(session, say(NOT_CERTAIN)).await;
            return;
        }
        let props = self.world.material_props(item).ok().flatten();
        let state = self.world.material_state(item).ok().flatten();
        if let Some(props) = props {
            let integrity = state.map_or(props.max_integrity, |state| state.integrity);
            self.send_packet(session, say(condition(integrity, props.max_integrity)))
                .await;
        }
        if let Some(mut weapon) = weapon {
            let bonus = props.map_or(0, |props| {
                crate::metal_tiers::material_damage_bonus(&props, state.as_ref())
            });
            weapon.min_damage = weapon.min_damage.saturating_add(bonus);
            weapon.max_damage = weapon.max_damage.saturating_add(bonus);
            self.send_packet(session, say(damage(&weapon))).await;
        } else if let Some(rating) = armor {
            let bonus = props.map_or(0, |props| {
                crate::metal_tiers::material_armor_bonus(&props, state.as_ref())
            });
            self.send_packet(session, say(protection(rating.saturating_add(bonus))))
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_runs_from_ruined_to_like_new() {
        assert_eq!(condition(0, 100), CONDITION);
        assert_eq!(condition(55, 100), CONDITION + 5);
        assert_eq!(condition(100, 100), CONDITION + 9);
        assert_eq!(condition(5, 0), CONDITION + 9);
    }

    #[test]
    fn a_weapon_is_worded_by_kind_hands_and_damage() -> Result<(), &'static str> {
        let broadsword = weapon_of(0x0F5E).ok_or("broadsword")?;
        // Mean 17, so the fourth step of the one-handed blades.
        assert_eq!(damage(&broadsword), 1_038_220 + 4 * 9);
        let spear = weapon_of(0x0F62).ok_or("spear")?;
        assert_eq!(Kind::of(&spear), Kind::Piercing);
        assert_eq!(damage(&spear), 1_038_218 + 1 + 4 * 9);
        let club = weapon_of(0x13B3).ok_or("club")?;
        assert_eq!(Kind::of(&club), Kind::Bashing);
        let axe = weapon_of(0x13FA).ok_or("large battle axe")?;
        assert_eq!(Kind::of(&axe), Kind::General);
        assert_eq!(damage(&axe), 1_038_216 + 1 + 5 * 9);
        Ok(())
    }

    #[test]
    fn protection_counts_in_steps_of_five_up_to_thirty_five() {
        assert_eq!(protection(0), PROTECTION);
        assert_eq!(protection(13), PROTECTION + 3);
        assert_eq!(protection(30), PROTECTION + 6);
        assert_eq!(protection(99), PROTECTION + 7);
    }
}
