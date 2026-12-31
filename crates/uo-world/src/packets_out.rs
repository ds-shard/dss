//! Packets out: queueing packets for sessions, and finding the sessions that see a
//! mobile or a spot.

use tracing::warn;
use uo_ecsr::{EcsrWorld, MobileSnapshot};
use uo_net::{NetCommand, NetEvent, SessionId};
use uo_protocol::ServerPacket;
use uo_types::{MoveSequence, Serial};

use crate::accounts::PasswordCheck;
use crate::state::{ShardEvent, ShardState};
use crate::view::mobile_flags;
use crate::{DEFAULT_AOI_RANGE, bodies};

impl ShardState {
    /// Sends `0x20` DrawGamePlayer and atomically resets the session's expected move sequence to `0`
    /// (ClassicUO unconditionally calls `Walker.DenyWalk(0xFF)` upon receiving `0x20`).
    pub(crate) async fn send_draw_game_player(
        &mut self,
        session: SessionId,
        snapshot: &MobileSnapshot,
    ) {
        let state = self.sessions.entry(session).or_default();
        state.pace.start_again(state.expected_move_seq);
        state.expected_move_seq = MoveSequence::INITIAL;
        self.send_packet(
            session,
            ServerPacket::DrawGamePlayer {
                serial: snapshot.serial,
                body: snapshot.body,
                hue: snapshot.hue,
                flags: mobile_flags(snapshot),
                pos: snapshot.pos,
                direction: snapshot.direction,
            },
        )
        .await;
        self.send_poison_bar(session, snapshot).await;
        self.send_body_scale(session, snapshot).await;
    }

    pub(crate) async fn send_packet(&self, session: SessionId, packet: ServerPacket) {
        if let Err(err) = self
            .commands_tx
            .send(NetCommand::Send { session, packet })
            .await
        {
            warn!(?session, %err, "failed to enqueue outbound server packet");
        }
    }

    pub(crate) async fn disconnect(&self, session: SessionId, reason: impl Into<String>) {
        let _ = self
            .commands_tx
            .send(NetCommand::Disconnect {
                session,
                reason: reason.into(),
            })
            .await;
    }

    /// Queues an event for the next tick, stamping its arrival order. Never touches the world.
    pub(crate) fn enqueue(&mut self, event: NetEvent) {
        self.push_event(ShardEvent::Net(event));
    }

    /// Queues a finished password check, like a network event.
    pub(crate) fn enqueue_check(&mut self, check: PasswordCheck) {
        self.push_event(ShardEvent::Password(check));
    }

    pub(crate) fn push_event(&mut self, event: ShardEvent) {
        self.inbox.push_back((self.next_seq, event));
        self.next_seq += 1;
    }

    /// `0xAE` from `System`: a line in the player's journal.
    pub(crate) async fn system_message(&mut self, session: SessionId, text: &str) {
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: Serial::MINUS_ONE,
                graphic: 0xFFFF,
                msg_type: 0x00,
                hue: 0x03B2,
                font: 3,
                lang: "ENU".to_string(),
                name: "System".to_string(),
                text: text.to_string(),
            },
        )
        .await;
    }

    /// `0x6E`: `mobile` plays `animation` once, for everyone who sees it.
    pub(crate) async fn animate(&self, mobile: &MobileSnapshot, animation: bodies::Animation) {
        self.play_animation(mobile, animation, true).await;
    }

    /// `0x6E`: `mobile` plays `animation` once, `forward` or from its last frame to its first,
    /// for everyone who sees it.
    pub(crate) async fn play_animation(
        &self,
        mobile: &MobileSnapshot,
        animation: bodies::Animation,
        forward: bool,
    ) {
        let packet = ServerPacket::MobileAnimation {
            serial: mobile.serial,
            action: animation.action,
            frame_count: animation.frames,
            repeat_count: 1,
            forward,
            repeat: false,
            delay: 0,
        };
        for session in self.sessions_seeing(mobile) {
            self.send_packet(session, packet.clone()).await;
        }
    }

    /// `0x54`: `sound` plays where `mobile` stands, for everyone who could see it, whether or not
    /// they look its way (`field_of_view.rs`).
    pub(crate) async fn play_sound(&self, mobile: &MobileSnapshot, sound: u16) {
        let packet = ServerPacket::PlaySound {
            sound,
            pos: mobile.pos,
        };
        for session in self.sessions_that_could_see(mobile) {
            self.send_packet(session, packet.clone()).await;
        }
    }

    /// Sessions whose player sees `mobile` ([`Self::sees`]), `mobile`'s own included.
    pub(crate) fn sessions_seeing(&self, mobile: &MobileSnapshot) -> Vec<SessionId> {
        self.world
            .mobiles_in_range(mobile.facet, mobile.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter(|&seer| self.sees(seer, mobile))
            .filter_map(|seer| self.serial_to_session.get(&seer).copied())
            .collect()
    }

    /// Sessions whose player [`Self::could_see`] `mobile`, `mobile`'s own included.
    pub(crate) fn sessions_that_could_see(&self, mobile: &MobileSnapshot) -> Vec<SessionId> {
        self.world
            .mobiles_in_range(mobile.facet, mobile.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter(|&seer| self.could_see(seer, mobile))
            .filter_map(|seer| self.serial_to_session.get(&seer).copied())
            .collect()
    }

    /// Sessions whose player has `mobile`'s tile in view, whether or not it sees `mobile`.
    pub(crate) fn sessions_near(&self, mobile: &MobileSnapshot) -> Vec<SessionId> {
        self.world
            .mobiles_in_range(mobile.facet, mobile.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter_map(|seer| self.serial_to_session.get(&seer).copied())
            .collect()
    }

    /// Whether `viewer` sees `target`, in its view range: it [`Self::could_see`] it, and its client
    /// has it on the screen (`field_of_view.rs`).
    pub(crate) fn sees(&self, viewer: Serial, target: &MobileSnapshot) -> bool {
        self.could_see(viewer, target) && self.is_shown(viewer, target.serial)
    }

    /// Whether `viewer` would see `target`, in its view range, if it looked its way and nothing
    /// stood between (RFC-0023 §6): the living see a ghost
    /// only while it is in war mode (it manifests), and ghosts see everyone, as ModernUO's
    /// `Mobile.CanSee`.
    /// A hidden mobile is seen by no one else, ghosts included.
    pub(crate) fn could_see(&self, viewer: Serial, target: &MobileSnapshot) -> bool {
        can_see(&self.world, viewer, target)
    }
}

/// Pure visibility check backing [`ShardState::could_see`], usable inside `command::execute`.
pub(crate) fn can_see(world: &EcsrWorld, viewer: Serial, target: &MobileSnapshot) -> bool {
    viewer == target.serial
        || (!target.hidden
            && (target.war_mode
                || world.dead(target.serial).is_none()
                || world.dead(viewer).is_some()))
}
