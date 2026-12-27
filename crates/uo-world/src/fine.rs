//! UOHD v1 sessions (RFC-0031, accepted slice): the framing and policy offers before the
//! character list, sub-tile walking, and the UOHD form of every packet that carries a spot.
//!
//! With `uohd` on in the config every game session speaks UOHD v1, so the shard is for GUO
//! (and other UOHD clients) only while it is on. A player's spot inside its tile is session
//! state, never world state: a step that stays inside the tile logs no command, and a step
//! that crosses a tile edge logs the same [`GameCommand::Move`] a classic step does, or a
//! [`GameCommand::Step`] when the edge is not the way the player faces. Replay therefore
//! rebuilds every tile and facing; spots start again at the centre, as after any login.

use std::collections::BTreeMap;

use tracing::debug;
use uo_ecsr::GameCommand;
use uo_net::SessionId;
use uo_protocol::{FineSpot, ServerPacket, WorldItemLayout};
use uo_types::fine::{FINE_UNITS_PER_TILE, direction_of, fine_facing, fine_step};
use uo_types::packet_table::UOHD_FRAMING_VERSION;
use uo_types::{Direction, Point3D, Serial, SubTile, UohdMode};

use crate::state::ShardState;

/// Where each player stands inside its tile. A spot holds only for the tile it was taken on,
/// so any other move (a teleport, a resurrection) leaves the player at the centre.
#[derive(Debug, Default)]
pub(crate) struct FineSpots(BTreeMap<Serial, (u16, u16, SubTile)>);

impl FineSpots {
    /// `mobile` stands at `sub` inside the tile at `pos`.
    pub(crate) fn place(&mut self, mobile: Serial, pos: Point3D, sub: SubTile) {
        if sub == SubTile::CENTRE {
            self.0.remove(&mobile);
        } else {
            self.0.insert(mobile, (pos.x, pos.y, sub));
        }
    }

    /// `mobile` is back at its tile centre (a teleport, or it left).
    pub(crate) fn forget(&mut self, mobile: Serial) {
        self.0.remove(&mobile);
    }

    /// Where `mobile`, standing on the tile at `pos`, is inside it.
    pub(crate) fn sub_of(&self, mobile: Serial, pos: Point3D) -> SubTile {
        match self.0.get(&mobile) {
            Some(&(x, y, sub)) if x == pos.x && y == pos.y => sub,
            _ => SubTile::CENTRE,
        }
    }
}

/// What a walk request does to the world: the command to log, if any, and the spot the
/// walker ends on inside its tile (`None` for a classic request).
#[derive(Debug, Clone)]
pub(crate) struct WalkPlan {
    pub(crate) command: Option<GameCommand>,
    pub(crate) sub_after: Option<SubTile>,
}

impl WalkPlan {
    /// A classic `0x02`: a turn or a one-tile step, both a [`GameCommand::Move`].
    pub(crate) const fn classic(mobile: Serial, direction: Direction, running: bool) -> Self {
        Self {
            command: Some(GameCommand::Move {
                mobile,
                direction,
                running,
            }),
            sub_after: None,
        }
    }
}

/// Whether a UOHD request is one this shard takes: its fine facing is the even facing of its
/// legacy direction (odd facings are not offered, RFC-0031 open question 3), and its step is
/// 1 to 22 units when the policy allows sub-tile steps, or exactly one tile otherwise.
pub(crate) const fn allows_step(
    mode: UohdMode,
    direction: Direction,
    units: u8,
    facing: u8,
) -> bool {
    let units_ok = if mode.sub_tiles() {
        units >= 1 && units <= FINE_UNITS_PER_TILE
    } else {
        units == FINE_UNITS_PER_TILE
    };
    units_ok && facing == fine_facing(direction)
}

impl ShardState {
    /// The shard's UOHD mode (`uohd` in the config).
    pub(crate) const fn uohd(&self) -> UohdMode {
        self.config.net.uohd
    }

    /// `0xBF` `0x0085` and `0x0086`, sent after `0x91` and before `0xA9`: from the next packet
    /// on, the client frames this connection with the UOHD v1 layouts.
    pub(crate) async fn send_uohd_offers(&self, session: SessionId) {
        let mode = self.uohd();
        if !mode.enabled() {
            return;
        }
        self.send_packet(
            session,
            ServerPacket::UohdFraming {
                version: UOHD_FRAMING_VERSION,
            },
        )
        .await;
        self.send_packet(
            session,
            ServerPacket::UohdPolicy {
                sub_tiles: mode.sub_tiles(),
            },
        )
        .await;
    }

    /// `0x02` in its UOHD form: refused unless [`allows_step`], otherwise walked.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn handle_fine_move_request(
        &mut self,
        session: SessionId,
        direction: Direction,
        running: bool,
        sequence: u8,
        units: u8,
        facing: u8,
    ) {
        if !allows_step(self.uohd(), direction, units, facing) {
            debug!(?session, ?direction, units, facing, "UOHD step refused");
            if let Some(&serial) = self.session_to_serial.get(&session) {
                self.reject_move(session, serial, sequence).await;
            }
            return;
        }
        self.walk(session, direction, running, sequence, Some(units))
            .await;
    }

    /// What a UOHD step of `units` toward `direction` does, as GUO predicts it: a request
    /// toward another way only turns; otherwise the spot moves `units` on each axis the
    /// direction moves along, and the tile changes where it crosses an edge.
    pub(crate) fn plan_fine_step(
        &self,
        mobile: Serial,
        direction: Direction,
        running: bool,
        units: u8,
    ) -> WalkPlan {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return WalkPlan::classic(mobile, direction, running);
        };
        let sub = self.fine_spots.sub_of(mobile, snapshot.pos);
        if snapshot.direction != direction {
            return WalkPlan {
                command: Some(GameCommand::Move {
                    mobile,
                    direction,
                    running,
                }),
                sub_after: Some(sub),
            };
        }
        let (tiles, sub_after) = fine_step(sub, direction, units);
        let command = direction_of(tiles).map(|toward| {
            if toward == direction {
                GameCommand::Move {
                    mobile,
                    direction,
                    running,
                }
            } else {
                GameCommand::Step { mobile, toward }
            }
        });
        WalkPlan {
            command,
            sub_after: Some(sub_after),
        }
    }

    /// The spot of `mobile` at `pos`, facing `direction`.
    fn spot_of(&self, mobile: Serial, pos: Point3D, direction: Direction) -> FineSpot {
        FineSpot {
            sub: self.fine_spots.sub_of(mobile, pos),
            facing: fine_facing(direction),
        }
    }

    /// `packet` as a UOHD session receives it: the six packets with a UOHD form wrapped with
    /// their spot, the rest as they are. A no-op while `uohd` is off.
    pub(crate) fn uohd_form(&self, session: SessionId, packet: ServerPacket) -> ServerPacket {
        if !self.uohd().enabled() {
            return packet;
        }
        let spot = match &packet {
            ServerPacket::DrawGamePlayer {
                serial,
                pos,
                direction,
                ..
            }
            | ServerPacket::MobileMoving {
                serial,
                pos,
                direction,
                ..
            }
            | ServerPacket::MobileIncoming {
                serial,
                pos,
                direction,
                ..
            } => self.spot_of(*serial, *pos, *direction),
            ServerPacket::MoveReject { pos, direction, .. } => {
                match self.session_to_serial.get(&session) {
                    Some(&serial) => self.spot_of(serial, *pos, *direction),
                    None => FineSpot::centre(*direction),
                }
            }
            ServerPacket::MoveAck { .. } => {
                let sub = self
                    .session_to_serial
                    .get(&session)
                    .and_then(|&serial| {
                        let pos = self.world.mobile_snapshot(serial).ok()?.pos;
                        Some(self.fine_spots.sub_of(serial, pos))
                    })
                    .unwrap_or(SubTile::CENTRE);
                FineSpot { sub, facing: 0 }
            }
            ServerPacket::WorldItem {
                layout: WorldItemLayout::HighSeas,
                ..
            } => FineSpot::ITEM,
            _ => return packet,
        };
        ServerPacket::Fine {
            packet: Box::new(packet),
            spot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_tile_mode_takes_only_tiles_and_even_facings() {
        let east = Direction::East;
        assert!(allows_step(UohdMode::WholeTiles, east, 22, 4));
        assert!(!allows_step(UohdMode::WholeTiles, east, 11, 4));
        assert!(allows_step(UohdMode::SubTiles, east, 11, 4));
        assert!(allows_step(UohdMode::SubTiles, east, 1, 4));
        assert!(!allows_step(UohdMode::SubTiles, east, 0, 4));
        assert!(!allows_step(UohdMode::SubTiles, east, 23, 4));
        assert!(!allows_step(UohdMode::SubTiles, east, 11, 5), "odd facing");
        assert!(
            !allows_step(UohdMode::SubTiles, east, 11, 6),
            "facing of another direction"
        );
    }

    #[test]
    fn a_spot_holds_only_on_its_tile() {
        let mut spots = FineSpots::default();
        let mobile = Serial::new(1);
        let here = Point3D::new(10, 10, 0);
        let sub = SubTile { x: 5, y: -3 };
        spots.place(mobile, here, sub);
        assert_eq!(spots.sub_of(mobile, here), sub);
        assert_eq!(
            spots.sub_of(mobile, Point3D::new(10, 10, 7)),
            sub,
            "Z does not matter"
        );
        assert_eq!(
            spots.sub_of(mobile, Point3D::new(11, 10, 0)),
            SubTile::CENTRE
        );
        spots.place(mobile, here, SubTile::CENTRE);
        assert!(spots.0.is_empty(), "the centre is not stored");
    }
}
