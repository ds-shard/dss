//! The target cursor (basic parity front 8): whatever asks "on what?" sends `0x6C` and waits
//! for the player's pick.
//!
//! A session has at most one cursor out. Asking again replaces it (ModernUO cancels the old
//! target as overridden); the answer must carry the cursor's id, and a cursor nobody answers
//! is taken back after [`TARGET_TIMEOUT_TICKS`] with a cancelling `0x6C`. Escape in the client
//! cancels. What a cursor is for is a [`Purpose`], which the shard dispatches when the answer
//! comes; magic (front 9) adds its own purposes. Cursors are session plumbing, never world
//! state: nothing here is saved or logged, and only the purpose's effect is a command.

use tracing::debug;
use uo_net::SessionId;
use uo_protocol::{ClientPacket, ServerPacket, TARGET_GROUND, TargetFlags};
use uo_types::{Direction, Point3D, Serial};

use crate::state::ShardState;

/// Ticks a target cursor waits for its answer: 30 s at 20 ticks a second (ModernUO's spell
/// targets).
pub(crate) const TARGET_TIMEOUT_TICKS: u64 = 600;

/// What a target cursor is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Applying the bandage `bandage` to the mobile picked.
    Bandage {
        /// The bandage double-clicked.
        bandage: Serial,
    },
    /// Filling the empty bucket `bucket` with the water picked, or throwing what is in a full one.
    Bucket {
        /// The bucket double-clicked.
        bucket: Serial,
    },
    /// Taming the creature picked (RFC-0032 §2).
    Tame,
    /// Gathering `resource` with the tool `tool` where the player picks (RFC-0028 §1).
    Harvest {
        /// The tool double-clicked.
        tool: Serial,
        /// What it gathers.
        resource: crate::harvest::Resource,
    },
    /// Inviting the player picked to the party of the one who asked (RFC-0030 §3).
    PartyInvite,
    /// Sending pets after the mobile picked (RFC-0032 §3).
    PetOrder {
        /// Attack it, or else follow it.
        attack: bool,
        /// The pet spoken to by name, or `None` for all of them.
        pet: Option<Serial>,
    },
    /// Presenting a physical crime-evidence document to a Rafdonia authority (RFC-0027, RFC-0033).
    PresentEvidence,
    /// Leaping to the tile picked (RFC-0041 §3).
    Leap,
    /// Having a blacksmith mend the gear picked (RFC-0043 §4).
    Repair {
        /// The price it was told, which picking the same piece again accepts.
        quoted: Option<crate::repairs::Quote>,
    },
    /// Leaving the pet picked with the stablemaster asked (RFC-0032 §5).
    Stable {
        /// Who was asked to keep it.
        keeper: Serial,
    },
    /// Inspecting the entity picked with `Scrutinize` (RFC-0041 §3).
    Scrutinize,
    /// Shoving the mobile picked in `direction`, or away from the actor when `None` (RFC-0041 §3).
    Shove {
        /// Optional direction named in speech.
        direction: Option<Direction>,
    },
    /// Smelting the ore `ore` at the forge picked (RFC-0028 §4).
    Smelt {
        /// The ore double-clicked.
        ore: Serial,
    },
    /// Making steel of the iron ingots `iron` at the forge picked (RFC-0044 §7).
    Alloy {
        /// The ingots double-clicked.
        iron: Serial,
    },
    /// Taunting the creature picked (RFC-0041 §3).
    Taunt,
    /// Taking hold of the mobile picked (RFC-0041 §3).
    Grapple,
    /// Picking the destination tile for throwing `target` (RFC-0041 §3).
    ThrowDest {
        /// The item or mobile to throw.
        target: Serial,
    },
    /// Picking the item or mobile to throw (RFC-0041 §3).
    ThrowSelect,
}

/// A target cursor a session has out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pending {
    /// Id the answer must carry back.
    pub cursor: u32,
    /// What it is for.
    pub purpose: Purpose,
    /// Whether a spot on the ground may be picked.
    pub ground: bool,
    /// The tick it is taken back unanswered.
    pub expires: u64,
}

/// What the player picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picked {
    /// A mobile or an item.
    Object(Serial),
    /// A spot on the ground: land when `graphic` is zero, else a static of that graphic.
    Ground {
        /// The tile.
        pos: Point3D,
        /// The static's graphic, or zero for land.
        graphic: u16,
    },
}

/// Reads a `0x6C` answer: `None` for a cancel or a pick the cursor did not allow (the ground on
/// an object cursor, or no object).
pub(crate) fn picked(packet: &ClientPacket, ground_allowed: bool) -> Option<Picked> {
    if packet.is_target_cancel() {
        return None;
    }
    let ClientPacket::TargetResponse {
        cursor_type,
        serial,
        x,
        y,
        z,
        graphic,
        ..
    } = *packet
    else {
        return None;
    };
    if cursor_type == TARGET_GROUND {
        return ground_allowed.then_some(Picked::Ground {
            pos: Point3D::new(x, y, z),
            graphic,
        });
    }
    (serial.0 != 0).then_some(Picked::Object(serial))
}

impl ShardState {
    /// Sends `session` a target cursor for `purpose`, replacing any cursor it had out.
    pub(crate) async fn ask_target(
        &mut self,
        session: SessionId,
        purpose: Purpose,
        flags: TargetFlags,
        ground: bool,
    ) {
        self.next_cursor = self.next_cursor.wrapping_add(1).max(1);
        // ModernUO ignores answers carrying this id.
        if self.next_cursor == 0xDEAD_BEEF {
            self.next_cursor += 1;
        }
        let cursor = self.next_cursor;
        self.targets.insert(
            session,
            Pending {
                cursor,
                purpose,
                ground,
                expires: self.tick.saturating_add(TARGET_TIMEOUT_TICKS),
            },
        );
        self.send_packet(
            session,
            ServerPacket::TargetCursor {
                ground,
                cursor,
                flags,
            },
        )
        .await;
    }

    /// `0x6C`: the player answered a target cursor. An answer to a cursor that is not out (an
    /// old id, or none) is ignored; a cancel or a pick the cursor does not take drops it.
    pub(crate) async fn handle_target_response(
        &mut self,
        session: SessionId,
        packet: ClientPacket,
    ) {
        let ClientPacket::TargetResponse { cursor, .. } = packet else {
            return;
        };
        let Some(pending) = self.targets.get(&session).copied() else {
            debug!(?session, cursor, "0x6C with no cursor out ignored");
            return;
        };
        if !packet.is_target_cancel() && pending.cursor != cursor {
            debug!(
                ?session,
                cursor,
                expected = pending.cursor,
                "0x6C for an old cursor ignored"
            );
            return;
        }
        self.targets.remove(&session);
        let Some(picked) = picked(&packet, pending.ground) else {
            debug!(?session, cursor, "target cancelled");
            return;
        };
        // Someone knocked out still talks, to its party too (RFC-0043 §3).
        if pending.purpose != Purpose::PartyInvite && self.refuse_the_fallen(session).await {
            return;
        }
        match pending.purpose {
            Purpose::Bandage { bandage } => self.bandage_target(session, bandage, picked).await,
            Purpose::Bucket { bucket } => self.bucket_target(session, bucket, picked).await,
            Purpose::Tame => self.tame_target(session, picked).await,
            Purpose::Harvest { tool, resource } => {
                self.harvest_target(session, tool, resource, picked).await;
            }
            Purpose::PartyInvite => self.party_invite_target(session, picked).await,
            Purpose::PetOrder { attack, pet } => {
                self.pet_order_target(session, attack, pet, picked).await;
            }
            Purpose::PresentEvidence => self.present_evidence_target(session, picked).await,
            Purpose::Leap => self.leap_target_pick(session, picked).await,
            Purpose::Repair { quoted } => self.repair_target(session, quoted, picked).await,
            Purpose::Stable { keeper } => self.stable_target(session, keeper, picked).await,
            Purpose::Scrutinize => self.scrutinize_target_pick(session, picked).await,
            Purpose::Shove { direction } => {
                self.shove_target_pick(session, direction, picked).await;
            }
            Purpose::Smelt { ore } => self.smelt_target(session, ore, picked).await,
            Purpose::Alloy { iron } => self.alloy_target(session, iron, picked).await,
            Purpose::Taunt => self.taunt_target_pick(session, picked).await,
            Purpose::Grapple => self.grapple_target_pick(session, picked).await,
            Purpose::ThrowDest { target } => self.throw_dest_pick(session, target, picked).await,
            Purpose::ThrowSelect => self.throw_select_pick(session, picked).await,
        }
    }

    /// Takes back the cursors nobody answered in time, with a cancelling `0x6C`.
    pub(crate) async fn run_targets(&mut self) {
        let tick = self.tick;
        let expired: Vec<SessionId> = self
            .targets
            .iter()
            .filter(|(_, pending)| pending.expires <= tick)
            .map(|(&session, _)| session)
            .collect();
        for session in expired {
            if let Some(pending) = self.targets.remove(&session) {
                self.send_packet(
                    session,
                    ServerPacket::TargetCursor {
                        ground: pending.ground,
                        cursor: pending.cursor,
                        flags: TargetFlags::Cancel,
                    },
                )
                .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uo_protocol::{TARGET_CANCEL_FLAGS, TARGET_OBJECT};

    fn answer(cursor_type: u8, flags: u8, serial: u32, graphic: u16) -> ClientPacket {
        ClientPacket::TargetResponse {
            cursor_type,
            cursor: 1,
            flags,
            serial: Serial(serial),
            x: 10,
            y: 20,
            z: 5,
            graphic,
        }
    }

    #[test]
    fn a_pick_is_an_object_or_a_spot_the_cursor_takes() {
        assert_eq!(
            picked(&answer(TARGET_OBJECT, 2, 7, 0), false),
            Some(Picked::Object(Serial(7)))
        );
        assert_eq!(picked(&answer(TARGET_OBJECT, 2, 0, 0), false), None);
        assert_eq!(
            picked(&answer(TARGET_GROUND, 0, 0, 0x0E21), true),
            Some(Picked::Ground {
                pos: Point3D::new(10, 20, 5),
                graphic: 0x0E21
            })
        );
        assert_eq!(picked(&answer(TARGET_GROUND, 0, 0, 0), false), None);
        assert_eq!(
            picked(&answer(TARGET_OBJECT, TARGET_CANCEL_FLAGS, 7, 0), false),
            None
        );
    }
}
