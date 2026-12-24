//! Skills used from the skill window (`0x12` type `0x24`) and the Hiding skill (basic parity
//! front 8).
//!
//! A player uses a skill at most once per [`SKILL_DELAY_TICKS`] (ModernUO keeps one
//! `NextSkillTime` per mobile). Hiding, Animal Taming (`crate::taming`), Anatomy and
//! Evaluating Intelligence (`crate::lore`), Arms Lore (`crate::arms_lore`), Stealth and
//! Detecting Hidden (`crate::stealth`) are usable for now; any other skill answers as
//! ModernUO does for a skill with no use.
//!
//! Hiding follows ModernUO's pre-AOS `Hiding.OnUse`: it fails outright while the player's
//! combatant, or anyone fighting the player, is within [`hide_range`] tiles, and otherwise
//! rolls the skill from `0.0` to `100.0`. A hidden mobile (`Hidden`, see
//! `uo_ecsr::EcsrWorld::hidden`) is drawn gray to its own player and removed (`0x1D`) for
//! everyone else, and creatures do not see it. Its first step, entering war mode, attacking or
//! using an item shows it again (`Reveal`). Rules live here; the shard runs them in
//! `ShardState`.

use std::collections::BTreeSet;

use uo_ecsr::{GameCommand, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::Serial;

use crate::{gains, state::ShardState};

/// Zero-based id of Hiding.
pub(crate) const HIDING: u8 = 21;
/// Ticks before the next skill use after a full try (ModernUO 10 s).
pub(crate) const SKILL_DELAY_TICKS: u64 = 200;
/// Ticks before the next skill use after a try cut short by a fight (ModernUO 1 s).
const SHORT_DELAY_TICKS: u64 = 20;
/// Hue of "You have hidden yourself well." over the player's head (ModernUO `0x1F4`).
const HIDDEN_HUE: u16 = 0x01F4;
/// Hue of a failed try over the player's head (ModernUO `0x22`).
const FAILED_HUE: u16 = 0x0022;

/// How near, in tiles, a fight stops Hiding: `8` plus half of what Hiding lacks to `100.0`,
/// at most `18` (ModernUO pre-AOS `Hiding.OnUse`). `base` is in tenths.
pub(crate) fn hide_range(base: u16) -> u16 {
    let lacking = 1000_u16.saturating_sub(base) / 10;
    (lacking / 2 + 8).min(18)
}

impl ShardState {
    /// `0x12` type `0x24`: the player uses `skill` from the skill window or a macro.
    pub(crate) async fn handle_use_skill(&mut self, session: SessionId, skill: u16) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if self.world.dead(own).is_some() {
            self.tell(session, "You cannot use skills while dead.")
                .await;
            return;
        }
        if self.skill_ready.get(&own).is_some_and(|&at| self.tick < at) {
            self.tell(session, "You must wait to perform another action.")
                .await;
            return;
        }
        let delay = if skill == u16::from(HIDING) {
            self.hide(session, own).await
        } else if skill == u16::from(crate::taming::ANIMAL_TAMING) {
            self.use_animal_taming(session).await;
            SKILL_DELAY_TICKS
        } else if skill == u16::from(crate::stealth::STEALTH) {
            self.use_stealth(session, own).await
        } else if skill == u16::from(crate::stealth::DETECTING_HIDDEN) {
            self.use_detecting_hidden(session).await;
            crate::stealth::DETECT_DELAY_TICKS
        } else if skill == u16::from(crate::arms_lore::ARMS_LORE) {
            self.use_arms_lore(session).await;
            crate::arms_lore::ARMS_LORE_DELAY_TICKS
        } else if let Some(lore) = crate::lore::Lore::of(skill) {
            self.use_lore(session, lore).await;
            crate::lore::LORE_DELAY_TICKS
        } else {
            self.tell(session, "That skill cannot be used directly.")
                .await;
            return;
        };
        self.skill_ready
            .insert(own, self.tick.saturating_add(delay));
    }

    /// One try at Hiding. Returns the ticks before the next skill use.
    async fn hide(&mut self, session: SessionId, own: Serial) -> u64 {
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return SHORT_DELAY_TICKS;
        };
        let base = self
            .world
            .skills_of(own)
            .ok()
            .and_then(|skills| skills.get(HIDING))
            .map_or(0, |value| value.base);
        let range = hide_range(base);
        let near = |other: Serial| {
            self.world.mobile_snapshot(other).is_ok_and(|them| {
                them.facet == me.facet && them.pos.chebyshev_distance(me.pos) <= range
            })
        };
        let fighting = self.world.combatant(own).is_some_and(near)
            || self
                .world
                .mobiles_in_range(me.facet, me.pos, range)
                .into_iter()
                .any(|other| other != own && self.world.combatant(other) == Some(own));
        if fighting {
            self.reveal(own).await;
            self.say_over(
                session,
                &me,
                FAILED_HUE,
                "You can't seem to hide right now.",
            )
            .await;
            return SHORT_DELAY_TICKS;
        }
        let hidden = self
            .use_skill(own, HIDING, gains::Difficulty::Range { min: 0, max: 1000 })
            .await;
        if !hidden {
            self.reveal(own).await;
            self.say_over(session, &me, FAILED_HUE, "You can't seem to hide here.")
                .await;
            return SKILL_DELAY_TICKS;
        }
        let saw: BTreeSet<SessionId> = self.sessions_seeing(&me).into_iter().collect();
        if self
            .apply_command(GameCommand::Hide {
                mobile: own,
                stealth_steps: 0,
            })
            .is_ok()
        {
            if me.war_mode {
                self.send_packet(session, ServerPacket::WarModeAck { war_mode: false })
                    .await;
            }
            self.show_change(own, &saw).await;
        }
        self.say_over(session, &me, HIDDEN_HUE, "You have hidden yourself well.")
            .await;
        SKILL_DELAY_TICKS
    }

    /// A message over `me`'s head that only its own player sees (ModernUO
    /// `LocalOverheadMessage`).
    async fn say_over(&self, session: SessionId, me: &MobileSnapshot, hue: u16, text: &str) {
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: me.serial,
                graphic: me.body,
                msg_type: 0x00,
                hue,
                font: 3,
                lang: "ENU".to_string(),
                name: me.name.clone(),
                text: text.to_string(),
            },
        )
        .await;
    }

    /// `mobile` took a step while hidden: one of its stealth steps is used, or, with none
    /// left, while `running` or while riding, it shows itself (ModernUO `Mobile.Move`).
    pub(crate) async fn step_while_hidden(&mut self, mobile: Serial, running: bool) {
        let riding = self.world.mount_of(mobile).is_some();
        match self.world.hidden(mobile) {
            Some(hidden) if hidden.stealth_steps > 0 && !running && !riding => {
                let _ = self.apply_command(GameCommand::Hide {
                    mobile,
                    stealth_steps: hidden.stealth_steps - 1,
                });
            }
            Some(_) => self.reveal(mobile).await,
            None => {}
        }
    }

    /// Brings `mobile` back into sight if it is hidden (`Reveal`), and shows it to everyone
    /// who now sees it.
    pub(crate) async fn reveal(&mut self, mobile: Serial) {
        if self.world.hidden(mobile).is_none() {
            return;
        }
        let Ok(before) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let saw: BTreeSet<SessionId> = self.sessions_seeing(&before).into_iter().collect();
        if self.apply_command(GameCommand::Reveal { mobile }).is_ok() {
            self.show_change(mobile, &saw).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::hide_range;

    #[test]
    fn a_better_hider_can_hide_nearer_a_fight() {
        assert_eq!(hide_range(0), 18);
        assert_eq!(hide_range(200), 18);
        assert_eq!(hide_range(500), 18);
        assert_eq!(hide_range(800), 18);
        assert_eq!(hide_range(900), 13);
        assert_eq!(hide_range(1000), 8);
        assert_eq!(hide_range(1200), 8);
    }
}
