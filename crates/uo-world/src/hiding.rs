//! Skills used by asking for them (`0x12` type `0x24`, or `UseSkill` of `0xBF 0x4E57`) and the
//! Hiding skill (basic parity front 8).
//!
//! A player uses a skill at most once per [`SKILL_DELAY_TICKS`] (ModernUO keeps one
//! `NextSkillTime` per mobile). [`USABLE`] are the ones there are for now; any other answers as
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

use crate::taming::ANIMAL_TAMING;
use crate::{gains, state::ShardState};

/// Catalog id of `furtividade_sombras`, Hiding's stand-in (RFC-0046).
pub(crate) const HIDING: u16 = uo_types::skill_ids::FURTIVIDADE_SOMBRAS;
/// Ticks before the next skill use after a full try (ModernUO 10 s).
pub(crate) const SKILL_DELAY_TICKS: u64 = 200;
/// Ticks before the next skill use after a try cut short by a fight (ModernUO 1 s).
const SHORT_DELAY_TICKS: u64 = 20;
/// Hue of a try that hid the player, over the player's head (ModernUO `0x1F4`).
const HIDDEN_HUE: u16 = 0x01F4;
/// Hue of a failed try over the player's head (ModernUO `0x22`).
const FAILED_HUE: u16 = 0x0022;

/// How near, in tiles, a fight stops Hiding: `8` plus half of what Hiding lacks to `100.0`,
/// at most `18` (ModernUO pre-AOS `Hiding.OnUse`). `base` is in tenths.
pub(crate) fn hide_range(base: u16) -> u16 {
    let lacking = 1000_u16.saturating_sub(base) / 10;
    (lacking / 2 + 8).min(18)
}

/// The catalog skills that [`ShardState::use_skill_of`] does something for, ascending. The rest
/// work by themselves, or through what the player does.
pub(crate) const USABLE: [u16; 2] = [HIDING, ANIMAL_TAMING];

impl ShardState {
    /// `0x12` type `0x24`: the player uses a classic skill, from the client's own skill window or
    /// a macro. Each stands for a catalog skill.
    pub(crate) async fn handle_use_skill(&mut self, session: SessionId, skill: u16) {
        let classic = u8::try_from(skill).ok();
        let skill = classic.and_then(uo_types::skill_ids::from_legacy);
        self.use_skill_of(session, skill).await;
    }

    /// The player uses a skill of the catalog; `None` is one the catalog has no place for.
    pub(crate) async fn use_skill_of(&mut self, session: SessionId, skill: Option<u16>) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if self.world.dead(own).is_some() {
            self.tell(session, "Os mortos não usam skills.").await;
            return;
        }
        if self.skill_ready.get(&own).is_some_and(|&at| self.tick < at) {
            self.tell(session, "Espere um pouco antes da próxima ação.")
                .await;
            return;
        }
        let delay = match skill {
            Some(HIDING) => self.hide(session, own).await,
            Some(ANIMAL_TAMING) => {
                self.use_animal_taming(session).await;
                SKILL_DELAY_TICKS
            }
            _ => {
                self.tell(session, "Essa skill não se usa por si só.").await;
                return;
            }
        };
        self.skill_ready
            .insert(own, self.tick.saturating_add(delay));
    }

    /// One try at Hiding. Returns the ticks before the next skill use.
    async fn hide(&mut self, session: SessionId, own: Serial) -> u64 {
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return SHORT_DELAY_TICKS;
        };
        let base = gains::effective(&self.config.content.skills, &self.world, own, HIDING);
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
            self.say_over(session, &me, FAILED_HUE, "Agora não dá para se esconder.")
                .await;
            return SHORT_DELAY_TICKS;
        }
        let hidden = self
            .use_skill(own, HIDING, gains::Difficulty::Range { min: 0, max: 1000 })
            .await;
        if !hidden {
            self.reveal(own).await;
            self.say_over(session, &me, FAILED_HUE, "Você não conseguiu se esconder.")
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
            self.say_over(session, &me, HIDDEN_HUE, "Você se escondeu bem.")
                .await;
        }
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
    /// left, it shows itself (ModernUO `Mobile.Move`).
    pub(crate) async fn step_while_hidden(&mut self, mobile: Serial) {
        match self.world.hidden(mobile) {
            Some(hidden) if hidden.stealth_steps > 0 => {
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
