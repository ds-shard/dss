//! How big a body is, who is told, and how far it reaches (RFC-0041 §1).
//!
//! `ServerPacket::BodyScale` (`0xBF 0x4E55`) is strictly capability-gated behind
//! [`Capabilities::BODY_SCALE`] (bit 8). Vanilla clients never receive it.

use uo_ecsr::{BodyScale, CommandRejection, EcsrWorld, GameCommand, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{BODY_SCALE_DEFAULT, BODY_SCALE_MAX, Capabilities, Serial, SizeCategory};

use crate::appearance::racial_size;
use crate::catalog::catalog;
use crate::state::ShardState;

/// Authoritative melee reach (Chebyshev tiles) for `attacker`, by its size category.
pub(crate) fn melee_reach_of(world: &EcsrWorld, attacker: Serial) -> u16 {
    world.body_scale(attacker).melee_reach()
}

/// The size `mobile` is for good, as a percentage: its race's, and what the essences it holds
/// add or take, within what a body can be.
fn lasting_size(world: &EcsrWorld, mobile: Serial) -> u16 {
    let body = match world.dead(mobile) {
        Some(dead) => dead.body,
        None => match world.mobile_snapshot(mobile) {
            Ok(snapshot) => snapshot.body,
            Err(_) => return BODY_SCALE_DEFAULT,
        },
    };
    let essences: i32 = world
        .held_essences(mobile)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(essence, _)| world.essence_kind(essence))
        .filter_map(|kind| catalog().essence(&kind))
        .map(|kind| i32::from(kind.size))
        .sum();
    let size = i32::from(racial_size(body)) + essences;
    BodyScale::new(u16::try_from(size.max(0)).unwrap_or(BODY_SCALE_MAX)).pct()
}

impl ShardState {
    /// Whether `session` negotiated [`Capabilities::BODY_SCALE`].
    pub(crate) fn session_has_body_scale(&self, session: SessionId) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|state| state.capabilities.contains(Capabilities::BODY_SCALE))
    }

    /// Sends `0xBF 0x4E55` for `mobile` when it enters view or logs in, only if `session`
    /// negotiated [`Capabilities::BODY_SCALE`] and `mobile`'s scale differs from default (`100`).
    pub(crate) async fn send_body_scale(&self, session: SessionId, mobile: &MobileSnapshot) {
        if mobile.body_scale == BODY_SCALE_DEFAULT || !self.session_has_body_scale(session) {
            return;
        }
        self.send_packet(
            session,
            ServerPacket::BodyScale {
                serial: mobile.serial,
                scale_pct: mobile.body_scale,
            },
        )
        .await;
    }

    /// Broadcasts `mobile`'s current scale (`0xBF 0x4E55`) to every seeing session that
    /// negotiated [`Capabilities::BODY_SCALE`], including resets back to `100`.
    pub(crate) async fn announce_body_scale(&self, mobile: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let packet = ServerPacket::BodyScale {
            serial: snapshot.serial,
            scale_pct: snapshot.body_scale,
        };
        for session in self.sessions_seeing(&snapshot) {
            if self.session_has_body_scale(session) {
                self.send_packet(session, packet.clone()).await;
            }
        }
    }

    /// Gives `mobile` the size its race and essences make it ([`lasting_size`], a logged
    /// `SetBodyScale`), if it has another. Those around see it, and its player reads so when
    /// that is another category.
    pub(crate) async fn settle_size(&mut self, mobile: Serial) {
        let before = self.world.body_scale(mobile);
        let scale_pct = lasting_size(&self.world, mobile);
        if scale_pct == before.pct() || self.set_body_scale(mobile, scale_pct).await.is_err() {
            return;
        }
        let category = SizeCategory::of(scale_pct);
        if category != before.category() {
            let change = if category > before.category() {
                "grow"
            } else {
                "shrink"
            };
            let text = format!("You {change}: you are {} now.", category.name());
            self.tell_mobile(mobile, &text).await;
        }
    }

    /// Applies [`GameCommand::SetBodyScale`] through the op-log and notifies capable viewers.
    pub(crate) async fn set_body_scale(
        &mut self,
        mobile: Serial,
        scale_pct: u16,
    ) -> Result<(), CommandRejection> {
        self.apply_command(GameCommand::SetBodyScale { mobile, scale_pct })?;
        self.announce_body_scale(mobile).await;
        Ok(())
    }
}
