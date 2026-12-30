//! How big a body is, who is told, and how far it reaches (RFC-0041 §1).
//!
//! `ServerPacket::BodyScale` (`0xBF 0x4E55`) is strictly capability-gated behind
//! [`Capabilities::BODY_SCALE`] (bit 8). Vanilla clients never receive it.

use tracing::warn;
use uo_ecsr::{BodyScale, EcsrWorld, GameCommand, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{BODY_SCALE_DEFAULT, BODY_SCALE_MAX, Capabilities, Serial};

use crate::appearance::racial_size;
use crate::catalog::Catalog;
use crate::state::ShardState;

/// Authoritative melee reach (Chebyshev tiles) for `attacker`, by its size category.
pub(crate) fn melee_reach_of(world: &EcsrWorld, attacker: Serial) -> u16 {
    world.body_scale(attacker).melee_reach()
}

/// The size `mobile` is for good, as a percentage: its race's, and what the essences it holds
/// add or take, within what a body can be.
fn lasting_size(catalog: &Catalog, world: &EcsrWorld, mobile: Serial) -> u16 {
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
        .filter_map(|kind| catalog.essence(&kind))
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

    /// Gives `mobile`, that comes into the world, the size its race and essences make it
    /// ([`lasting_size`], a logged `SetBodyScale`), if it has another. The packets that show it
    /// as it enters say its size.
    pub(crate) fn settle_size(&mut self, mobile: Serial) {
        let scale_pct = lasting_size(&self.config.content.catalog, &self.world, mobile);
        if scale_pct != self.world.body_scale(mobile).pct() {
            let resize = GameCommand::SetBodyScale { mobile, scale_pct };
            if let Err(rejection) = self.apply_command(resize) {
                warn!(%mobile, scale_pct, ?rejection, "body size not set");
            }
        }
    }

    /// `mobile` took an essence in, or lost one, and may change size ([`Self::settle_size`]):
    /// those around see it, and its player reads so when it is of another category then.
    pub(crate) async fn change_size(&mut self, mobile: Serial) {
        let before = self.world.body_scale(mobile);
        self.settle_size(mobile);
        let after = self.world.body_scale(mobile);
        if after == before {
            return;
        }
        self.announce_body_scale(mobile).await;
        let category = after.category();
        if category != before.category() {
            let change = if after > before {
                "cresceu"
            } else {
                "encolheu"
            };
            let text = format!("Você {change}: seu tamanho agora é {}.", category.name());
            self.tell_mobile(mobile, &text).await;
        }
    }
}
