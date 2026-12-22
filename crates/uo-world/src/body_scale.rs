//! Body scale wire sync and melee reach rules (RFC-0041 §1).
//!
//! `ServerPacket::BodyScale` (`0xBF 0x4E55`) is strictly capability-gated behind
//! [`Capabilities::BODY_SCALE`] (bit 8). Vanilla clients never receive it.

use uo_ecsr::{CommandRejection, EcsrWorld, GameCommand, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{BODY_SCALE_DEFAULT, Capabilities, Serial};

use crate::state::ShardState;

/// Authoritative melee reach (Chebyshev tiles) for `attacker` based on its [`uo_ecsr::BodyScale`]:
/// `2` when `scale > 135%`, `1` otherwise.
pub(crate) fn melee_reach_of(world: &EcsrWorld, attacker: Serial) -> u16 {
    u16::try_from(world.body_scale(attacker).melee_reach()).unwrap_or(1)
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

    /// Applies [`GameCommand::SetBodyScale`] through the op-log and notifies capable viewers.
    #[allow(dead_code)]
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
