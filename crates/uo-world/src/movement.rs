//! Movement: walk requests, steps checked against terrain and stamina, the sequence
//! numbers, resyncs, and telling others who moved.

use std::collections::BTreeSet;

use tracing::{debug, warn};
use uo_ecsr::{EcsrError, GameCommand};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Direction, Facet, MoveSequence, Point3D, Serial};

use crate::physical_verbs::in_sight;
use crate::state::ShardState;
use crate::{creatures, moongates, teleporters, weight};

/// What a player who carries too much and has no stamina left reads (ModernUO cliloc 500109).
pub(crate) const TOO_HEAVY_TO_MOVE: &str =
    "You are too fatigued to move, because you are carrying too much weight!";
/// What a giant before a narrow passage reads (RFC-0041 §1).
pub(crate) const TOO_BIG_TO_PASS: &str = "You are too big to pass through here.";

impl ShardState {
    pub(crate) async fn handle_move_request(
        &mut self,
        session: SessionId,
        direction: Direction,
        running: bool,
        sequence: u8,
    ) {
        let Some(&serial) = self.session_to_serial.get(&session) else {
            return;
        };

        let expected = self
            .sessions
            .get(&session)
            .map(|s| s.expected_move_seq)
            .unwrap_or(MoveSequence::INITIAL);

        if sequence != expected.raw() {
            // Reset expected wire sequence to 0 on reject (matching ClassicUO Walker.DenyWalk).
            self.sessions.entry(session).or_default().expected_move_seq = MoveSequence::INITIAL;
            match self.world.mobile_snapshot(serial) {
                Ok(snapshot) => {
                    self.send_packet(
                        session,
                        ServerPacket::MoveReject {
                            sequence,
                            pos: snapshot.pos,
                            direction: snapshot.direction,
                        },
                    )
                    .await;
                }
                Err(err) => {
                    warn!(?session, %serial, %err, "mobile_snapshot failed on move reject");
                }
            }
            return;
        }

        let (in_view_before, items_before) = self
            .world
            .mobile_snapshot(serial)
            .map(|before| (self.others_in_view(&before), self.items_in_view(&before)))
            .unwrap_or_default();
        let tire = self.overload_loss(serial, direction, running);
        if let Some(loss) = tire
            && self.world.vitals_of(serial).map_or(0, |v| v.stam) <= loss
        {
            self.reject_move(session, serial, sequence).await;
            self.system_message(session, TOO_HEAVY_TO_MOVE).await;
            return;
        }
        let pos_before = self
            .world
            .mobile_snapshot(serial)
            .ok()
            .map(|before| (before.facet, before.pos));
        let moved = self.apply_command(GameCommand::Move {
            mobile: serial,
            direction,
            running,
        });
        if moved.is_err() {
            self.reject_move(session, serial, sequence).await;
            if let Err(EcsrError::NarrowPassageBlocked(_)) =
                self.world.step_target(serial, direction)
                && let Some(state) = self.sessions.get_mut(&session)
                && !std::mem::replace(&mut state.told_too_big, true)
            {
                self.system_message(session, TOO_BIG_TO_PASS).await;
            }
            return;
        }
        if let Some(stam) = tire
            && self
                .apply_command(GameCommand::Tire {
                    mobile: serial,
                    stam,
                })
                .is_ok()
        {
            self.announce_stamina(serial).await;
        }

        match self.world.mobile_snapshot(serial) {
            Ok(snapshot) => {
                let state = self.sessions.entry(session).or_default();
                state.expected_move_seq = expected.next();
                state.told_too_big = false;

                self.send_packet(
                    session,
                    ServerPacket::MoveAck {
                        sequence,
                        notoriety: self.notoriety_for(Some(serial), serial),
                    },
                )
                .await;

                // A turn is a move too, and whom a floor expels stands where a portal opens.
                if pos_before.map(|(_, pos)| pos) != Some(snapshot.pos)
                    && self
                        .take_portal(session, serial, &snapshot, &in_view_before, &items_before)
                        .await
                {
                    return;
                }
                if self.is_britannia()
                    && let Some(teleporter) = teleporters::at(snapshot.facet, snapshot.pos)
                {
                    self.take_teleporter(
                        session,
                        serial,
                        teleporter,
                        &in_view_before,
                        &items_before,
                    )
                    .await;
                    return;
                }
                self.announce_move(serial, &in_view_before).await;
                if pos_before.map(|(_, pos)| pos) != Some(snapshot.pos) {
                    self.step_is_heard(serial, running);
                }
                self.close_bank_if_far(session, serial).await;
                self.refresh_items_in_view(session, &items_before, &snapshot)
                    .await;
                if pos_before.map(|(_, pos)| pos) != Some(snapshot.pos)
                    && self.world.hidden(serial).is_some()
                {
                    self.step_while_hidden(serial).await;
                }
                if let Some(before) = pos_before {
                    self.warn_murderer_entering(serial, before, &snapshot).await;
                }
                self.send_light(session, &snapshot).await;
                self.send_music(session, &snapshot).await;
                self.resurrect_near_ankh(serial).await;
                if let Some(gate) = moongates::at(snapshot.facet, snapshot.pos) {
                    self.open_moongate(session, gate).await;
                }
            }
            Err(err) => {
                warn!(?session, %serial, %err, "mobile_snapshot failed after move");
            }
        }
    }

    /// Moves a player at once to `to` on `facet`, as a teleporter or a moongate does (RFC-0024
    /// §5, §6): the move is logged as a [`GameCommand::Teleport`], the client is told where it
    /// now stands (`0x20`, after `0xBF` 8 when the facet changed), and the world around it, its
    /// light, music and weather are brought up to date as for any move: an open bank box far behind
    /// closes, and a murderer arriving in a guarded town is warned. `in_view_before` and
    /// `items_before` are what it saw before. Whether it moved.
    pub(crate) async fn move_player(
        &mut self,
        session: SessionId,
        serial: Serial,
        facet: Facet,
        to: Point3D,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) -> bool {
        let from = self
            .world
            .mobile_snapshot(serial)
            .map(|s| (s.facet, s.pos))
            .ok();
        if let Err(err) = self.apply_command(GameCommand::Teleport {
            mobile: serial,
            facet,
            to,
        }) {
            warn!(?session, %serial, ?err, "teleport refused");
            return false;
        }
        self.show_arrival(session, serial, from, in_view_before, items_before)
            .await
    }

    /// Shows `serial`'s player and everyone around where a command just moved it from `from`:
    /// the map change, the player redrawn, the mobiles and items in view, light, music and
    /// weather. `in_view_before` and `items_before` are from before the move. A client forgets
    /// every mobile and every item on the ground when its map changes: whoever came along from
    /// the same view is new to it, and it needs no word of the items left behind.
    pub(crate) async fn show_arrival(
        &mut self,
        session: SessionId,
        serial: Serial,
        from: Option<(Facet, Point3D)>,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) -> bool {
        let snapshot = match self.world.mobile_snapshot(serial) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                warn!(?session, %serial, %err, "mobile_snapshot failed after teleport");
                return false;
            }
        };
        let new_map = from.map(|(facet, _)| facet) != Some(snapshot.facet);
        if new_map {
            self.send_packet(
                session,
                ServerPacket::MapChange {
                    facet: snapshot.facet,
                },
            )
            .await;
        }
        self.send_draw_game_player(session, &snapshot).await;
        if !new_map {
            self.announce_move(serial, in_view_before).await;
        } else {
            let here = self.others_in_view(&snapshot);
            let left_behind = in_view_before.difference(&here).copied().collect();
            self.announce_move(serial, &left_behind).await;
        }
        self.close_bank_if_far(session, serial).await;
        if new_map {
            self.filling.blank(session);
            self.refresh_items_in_view(session, &BTreeSet::new(), &snapshot)
                .await;
        } else {
            self.refresh_items_in_view(session, items_before, &snapshot)
                .await;
        }
        if let Some(before) = from {
            self.warn_murderer_entering(serial, before, &snapshot).await;
        }
        self.send_light(session, &snapshot).await;
        self.send_music(session, &snapshot).await;
        self.send_weather(session, &snapshot).await;
        self.resurrect_near_ankh(serial).await;
        true
    }

    /// Shows a turn or a step of `mobile` to everyone it concerns (RFC-0014). `in_view_before`
    /// is [`Self::others_in_view`] from before the move. Who stayed in view sees the step
    /// (`0x77`); who came into view, mover and other each see the other arrive (`0x78`); who
    /// left view, each sees the other removed (`0x1D`). A mobile with no session (a creature,
    /// RFC-0019) is only shown, never sent anything.
    pub(crate) async fn announce_move(
        &mut self,
        mobile: Serial,
        in_view_before: &BTreeSet<Serial>,
    ) {
        let snapshot = match self.world.mobile_snapshot(mobile) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                warn!(%mobile, %err, "mobile_snapshot failed after move");
                return;
            }
        };
        let own_session = self.serial_to_session.get(&mobile).copied();
        let in_view = self.others_in_view(&snapshot);
        for &other in &in_view {
            let other_session = self.serial_to_session.get(&other).copied();
            if in_view_before.contains(&other) {
                if let Some(other_session) = other_session
                    && self.sees(other, &snapshot)
                {
                    let moving = self.moving_packet(&snapshot, other);
                    self.send_packet(other_session, moving).await;
                }
            } else {
                if let Some(own_session) = own_session {
                    self.send_mobile_incoming(own_session, other).await;
                }
                if let Some(other_session) = other_session {
                    self.send_mobile_incoming(other_session, mobile).await;
                }
            }
        }
        for &other in in_view_before.difference(&in_view) {
            if let Some(own_session) = own_session {
                self.send_packet(own_session, ServerPacket::RemoveEntity { serial: other })
                    .await;
            }
            if let Some(&other_session) = self.serial_to_session.get(&other) {
                self.send_packet(other_session, ServerPacket::RemoveEntity { serial: mobile })
                    .await;
            }
        }
        self.startle_near(mobile);
    }

    /// Queues the reflexes `mover`'s move or entry sets off (RFC-0020): timid creatures it
    /// came near, or the player near the timid creature it is, for the wander planner; and
    /// aggressive creatures it came near, or the player the aggressive creature it is goes
    /// for, for the combat planner (§5). Only marks the planners; the creatures act on the
    /// next tick, through logged commands.
    pub(crate) fn startle_near(&mut self, mover: Serial) {
        let sessions = &self.serial_to_session;
        let is_player = |serial: Serial| sessions.contains_key(&serial);
        for (creature, threat) in creatures::startled_by(&self.world, mover, is_player) {
            self.wander.startle(creature, threat);
        }
        let terrain = self.config.terrain.as_deref();
        let sees = |a: Serial, b: Serial| in_sight(&self.world, terrain, a, b).is_ok();
        for (creature, prey) in creatures::provoked_by(&self.world, mover, is_player, sees) {
            self.combat.provoke(creature, prey);
        }
    }

    /// `0x22`: the client could not match a step ack and stopped walking until it hears where it
    /// is. `0x20` tells it and restarts both sides' sequence at `0`, as a move reject does.
    pub(crate) async fn handle_resync_request(&mut self, session: SessionId) {
        let Some(&serial) = self.session_to_serial.get(&session) else {
            return;
        };
        match self.world.mobile_snapshot(serial) {
            Ok(snapshot) => {
                debug!(?session, %serial, "0x22 resync answered with 0x20");
                self.send_draw_game_player(session, &snapshot).await;
            }
            Err(err) => warn!(?session, %serial, %err, "mobile_snapshot failed on resync"),
        }
    }

    /// The stamina a step of `mobile` toward `direction` costs for what it carries (RFC-0025
    /// §2), or `None` when it is not overloaded or only turns.
    pub(crate) fn overload_loss(
        &self,
        mobile: Serial,
        direction: Direction,
        running: bool,
    ) -> Option<u16> {
        let facing = self.world.mobile_snapshot(mobile).ok()?.direction;
        if facing != direction {
            return None;
        }
        let strength = self.world.stats_of(mobile).ok().flatten()?.str_val;
        let carried = weight::carried(&self.world, mobile);
        weight::overload_loss(carried.weight, weight::weight_max(strength), running)
    }

    pub(crate) async fn reject_move(&mut self, session: SessionId, serial: Serial, sequence: u8) {
        self.sessions.entry(session).or_default().expected_move_seq = MoveSequence::INITIAL;
        if let Ok(snapshot) = self.world.mobile_snapshot(serial) {
            self.send_packet(
                session,
                ServerPacket::MoveReject {
                    sequence,
                    pos: snapshot.pos,
                    direction: snapshot.direction,
                },
            )
            .await;
        }
    }
}
