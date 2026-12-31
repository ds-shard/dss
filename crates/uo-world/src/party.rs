//! Parties (RFC-0030 §3): players who invite each other, talk on the party line, see each
//! other's real health, stamina and mana, and may let the others loot their corpse.
//!
//! A party is the shard's, as an open trade is: nothing saves or logs it, and a player who logs
//! out leaves it. The leader is the player who invited the others; only it adds or removes
//! members, and a party whose leader leaves, or that is down to one member, disbands. The rules
//! and the lines players read follow ModernUO's `Party`.

use std::collections::{BTreeMap, BTreeSet};

use tracing::debug;
use uo_ecsr::Vitals;
use uo_net::SessionId;
use uo_protocol::{PartyRequest, ServerPacket, TargetFlags};
use uo_types::Serial;

use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

/// Most members a party has, counting the players invited to it (RFC-0030 §3, the owner's).
pub(crate) const CAPACITY: usize = 6;
/// Ticks an invitation waits for its answer: 30 s at 20 ticks a second (ModernUO
/// `DeclineTimer`).
pub(crate) const INVITE_TICKS: u64 = 600;
/// Most characters of a party message (ModernUO `PartyMessage_PublicMessage`).
const MAX_TEXT: usize = 128;

const ADD_WHO: &str = "Who would you like to add to your party?";
const ONLY_LEADER_ADDS: &str = "You may only add members to the party if you are the leader.";
const PARTY_FULL: &str = "You may only have 6 in your party (this includes candidates).";
const NOT_YOURSELF: &str = "You cannot add yourself to a party.";
const ONLY_PLAYERS: &str = "You may only add players to your party.";
const ALREADY_OURS: &str = "This person is already in your party!";
const ALREADY_IN_ONE: &str = "This person is already in a party!";
const INVITED: &str = "You have invited them to join the party.";
const ADDED: &str = "You have been added to the party.";
const DECLINED: &str = "You notify them that you do not wish to join the party.";
const DISBANDED: &str = "Your party has disbanded.";
const LAST_LEFT: &str = "The last person has left the party...";
const REMOVED_YOU: &str = "You have been removed from the party.";
const REMOVED_ONE: &str = "A player has been removed from your party.";
const NOT_IN_PARTY: &str = "You are not in a party.";
const MAY_LOOT: &str = "You have chosen to allow your party to loot your corpse.";
const MAY_NOT_LOOT: &str = "You have chosen to prevent your party from looting your corpse.";

/// A party: its leader first, then the members in the order they joined.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Party {
    members: Vec<Serial>,
}

/// An invitation waiting for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Invite {
    leader: Serial,
    /// What the leader calls the invited, as it saw it then.
    called: String,
    expires: u64,
}

/// The parties on the shard and the invitations out. Not world state: never saved or logged.
#[derive(Debug, Default)]
pub(crate) struct Parties {
    parties: BTreeMap<u32, Party>,
    next: u32,
    /// Each invited player's invitation; a player has at most one.
    invites: BTreeMap<Serial, Invite>,
    /// The players who let their party loot their corpse. Nobody does until it says so, and the
    /// choice holds from party to party until the player leaves the game: dss-client remembers
    /// it so and tells only of a change (`PartyManager.CanLoot`, `PartyGump.OnButtonClick`).
    lootable: BTreeSet<Serial>,
}

impl Parties {
    /// Whether `mobile` leads its party.
    pub(crate) fn leads(&self, mobile: Serial) -> bool {
        self.of(mobile)
            .is_some_and(|id| self.parties[&id].members.first() == Some(&mobile))
    }

    /// The party `mobile` is in.
    pub(crate) fn of(&self, mobile: Serial) -> Option<u32> {
        self.parties
            .iter()
            .find(|(_, party)| party.members.contains(&mobile))
            .map(|(&id, _)| id)
    }

    /// Who stands for the group `mobile` is in: its party's leader, or itself when it has none.
    /// Draws that must fall alike for companions go by it. The leader and not the party, which
    /// is made anew when a companion comes back into the game.
    pub(crate) fn group_of(&self, mobile: Serial) -> Serial {
        let party = self.of(mobile).and_then(|id| self.parties.get(&id));
        let leader = party.and_then(|party| party.members.first());
        leader.copied().unwrap_or(mobile)
    }

    /// Whether `a` and `b` are two members of one party.
    pub(crate) fn together(&self, a: Serial, b: Serial) -> bool {
        a != b && self.of(a).is_some_and(|id| self.of(b) == Some(id))
    }

    /// Whether `looter` is in the party of `owner`, who lets it loot its corpse.
    pub(crate) fn may_loot(&self, owner: Serial, looter: Serial) -> bool {
        self.lootable.contains(&owner) && self.together(owner, looter)
    }

    /// Members of the party led by `leader` plus the players it invited.
    fn size_with_invites(&self, leader: Serial) -> usize {
        let members = self
            .of(leader)
            .map_or(1, |id| self.parties[&id].members.len());
        members
            + self
                .invites
                .values()
                .filter(|invite| invite.leader == leader)
                .count()
    }
}

impl ShardState {
    /// Sessions of `members`, in order.
    fn sessions_of(&self, members: &[Serial]) -> Vec<SessionId> {
        members
            .iter()
            .filter_map(|member| self.serial_to_session.get(member).copied())
            .collect()
    }

    /// The name `mobile` goes by, or nothing when it is unknown. For whoever may be too far off in
    /// the dark to make it out, [`Self::name_as_seen`].
    pub(crate) fn name_of(&self, mobile: Serial) -> String {
        self.world
            .mobile_snapshot(mobile)
            .map(|seen| seen.name)
            .unwrap_or_default()
    }

    /// `0xBF` sub `0x06` from a client.
    pub(crate) async fn handle_party_request(&mut self, session: SessionId, request: PartyRequest) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        match request {
            PartyRequest::Add => self.ask_party_member(session, mobile).await,
            PartyRequest::Remove(member) if member == Serial::ZERO || member == mobile => {
                self.leave_party(mobile).await;
            }
            PartyRequest::Remove(member) => {
                let led = self
                    .parties
                    .of(mobile)
                    .filter(|id| self.parties.parties[id].members.first() == Some(&mobile));
                if led.is_some_and(|id| self.parties.parties[&id].members.contains(&member)) {
                    self.leave_party(member).await;
                } else {
                    debug!(?session, %member, "party removal by a non-leader ignored");
                }
            }
            PartyRequest::Tell { to, text } => {
                if !self.parties.together(mobile, to) {
                    self.system_message(session, NOT_IN_PARTY).await;
                    return;
                }
                let Some(text) = party_text(&text) else {
                    return;
                };
                let packet = ServerPacket::PartyText {
                    from: mobile,
                    text,
                    private: true,
                };
                for to in self.sessions_of(&[mobile, to]) {
                    self.send_packet(to, packet.clone()).await;
                }
            }
            PartyRequest::Say(text) => {
                let Some(id) = self.parties.of(mobile) else {
                    self.system_message(session, NOT_IN_PARTY).await;
                    return;
                };
                let Some(text) = party_text(&text) else {
                    return;
                };
                let packet = ServerPacket::PartyText {
                    from: mobile,
                    text,
                    private: false,
                };
                let members = self.parties.parties[&id].members.clone();
                for to in self.sessions_of(&members) {
                    self.send_packet(to, packet.clone()).await;
                }
            }
            PartyRequest::CanLoot(can) => {
                if self.parties.of(mobile).is_none() {
                    self.system_message(session, NOT_IN_PARTY).await;
                    return;
                }
                let line = if can {
                    self.parties.lootable.insert(mobile);
                    MAY_LOOT
                } else {
                    self.parties.lootable.remove(&mobile);
                    MAY_NOT_LOOT
                };
                self.system_message(session, line).await;
            }
            PartyRequest::Accept(leader) => self.accept_invite(mobile, leader).await,
            PartyRequest::Decline(leader) => self.decline_invite(mobile, leader).await,
        }
    }

    /// The party gump's add button: a target cursor for whom to invite, if `mobile` may invite.
    async fn ask_party_member(&mut self, session: SessionId, mobile: Serial) {
        if let Some(id) = self.parties.of(mobile)
            && self.parties.parties[&id].members.first() != Some(&mobile)
        {
            self.system_message(session, ONLY_LEADER_ADDS).await;
            return;
        }
        if self.parties.size_with_invites(mobile) >= CAPACITY {
            self.system_message(session, PARTY_FULL).await;
            return;
        }
        self.system_message(session, ADD_WHO).await;
        self.ask_target(session, Purpose::PartyInvite, TargetFlags::Neutral, false)
            .await;
    }

    /// The leader picked whom to invite.
    pub(crate) async fn party_invite_target(&mut self, session: SessionId, picked: Picked) {
        let Some(&leader) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        // A client may answer with any serial. Of whoever is out of sight it hears what it would of
        // nobody at all.
        let out_of_sight =
            !self.parties.together(leader, target) && self.visible_to(session, target).is_none();
        let refusal = if target == leader {
            Some(NOT_YOURSELF)
        } else if out_of_sight
            || !self.serial_to_session.contains_key(&target)
            || self.world.dead(target).is_some()
        {
            Some(ONLY_PLAYERS)
        } else if self.parties.together(leader, target) {
            Some(ALREADY_OURS)
        } else if self.parties.of(target).is_some() || self.parties.invites.contains_key(&target) {
            Some(ALREADY_IN_ONE)
        } else if self
            .parties
            .of(leader)
            .is_some_and(|id| self.parties.parties[&id].members.first() != Some(&leader))
        {
            Some(ONLY_LEADER_ADDS)
        } else if self.parties.size_with_invites(leader) >= CAPACITY {
            Some(PARTY_FULL)
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.system_message(session, refusal).await;
            return;
        }
        let called = self.name_as_seen(leader, target);
        self.parties.invites.insert(
            target,
            Invite {
                leader,
                called,
                expires: self.tick.saturating_add(INVITE_TICKS),
            },
        );
        if let Some(&to) = self.serial_to_session.get(&target) {
            let leader_name = self.name_as_seen(target, leader);
            self.send_packet(to, ServerPacket::PartyInvite { leader })
                .await;
            let text = format!(
                "{leader_name} : You are invited to join the party. Type /accept to join or /decline to decline the offer."
            );
            self.system_message(to, &text).await;
        }
        self.system_message(session, INVITED).await;
    }

    /// `mobile` accepts `leader`'s invitation: it joins, everyone learns the new list, and the
    /// new member and the others see each other's real health.
    async fn accept_invite(&mut self, mobile: Serial, leader: Serial) {
        if self
            .parties
            .invites
            .get(&mobile)
            .map(|invite| invite.leader)
            != Some(leader)
        {
            debug!(%mobile, %leader, "party accept with no invitation ignored");
            return;
        }
        self.parties.invites.remove(&mobile);
        if !self.serial_to_session.contains_key(&leader) || self.parties.of(mobile).is_some() {
            return;
        }
        let id = match self.parties.of(leader) {
            Some(id) => id,
            None => {
                let id = self.parties.next;
                self.parties.next = self.parties.next.wrapping_add(1);
                self.parties.parties.insert(
                    id,
                    Party {
                        members: vec![leader],
                    },
                );
                id
            }
        };
        let before = self.parties.parties[&id].members.clone();
        let joined = format!("{} has joined the party.", self.name_of(mobile));
        for to in self.sessions_of(&before) {
            self.system_message(to, &joined).await;
        }
        if let Some(party) = self.parties.parties.get_mut(&id) {
            party.members.push(mobile);
        }
        if let Some(&to) = self.serial_to_session.get(&mobile) {
            self.system_message(to, ADDED).await;
        }
        let members = self.parties.parties[&id].members.clone();
        for to in self.sessions_of(&members) {
            self.send_packet(
                to,
                ServerPacket::PartyMembers {
                    members: members.clone(),
                },
            )
            .await;
        }
        for &other in &before {
            for (viewer, seen) in [(mobile, other), (other, mobile)] {
                if let Some(&to) = self.serial_to_session.get(&viewer) {
                    self.send_party_status(to, seen).await;
                }
            }
        }
        debug!(%mobile, %leader, "joined a party");
    }

    /// Who is shown the stamina and mana of `mobile`: its own player and its party, wherever
    /// they are.
    fn sessions_sharing(&self, mobile: Serial) -> Vec<SessionId> {
        match self.parties.of(mobile) {
            Some(id) => self.sessions_of(&self.parties.parties[&id].members),
            None => self.sessions_of(&[mobile]),
        }
    }

    /// `0xA3`: the stamina of `mobile` after it changed, to its own player and its party.
    pub(crate) async fn announce_stamina(&self, mobile: Serial) {
        let vitals = self.world.vitals_of(mobile).unwrap_or_default();
        for session in self.sessions_sharing(mobile) {
            self.send_packet(session, stamina(mobile, &vitals)).await;
        }
    }

    /// `0xA2`: the mana of `mobile` after it changed, to its own player and its party.
    pub(crate) async fn announce_mana(&self, mobile: Serial) {
        let vitals = self.world.vitals_of(mobile).unwrap_or_default();
        for session in self.sessions_sharing(mobile) {
            self.send_packet(session, mana(mobile, &vitals)).await;
        }
    }

    /// `0xA3` and `0xA2` of a party member, which a `0x11` of someone else does not carry.
    pub(crate) async fn send_party_pools(&self, session: SessionId, member: Serial) {
        let vitals = self.world.vitals_of(member).unwrap_or_default();
        self.send_packet(session, stamina(member, &vitals)).await;
        self.send_packet(session, mana(member, &vitals)).await;
    }

    /// `0x11` of a party member with its real hits, then its stamina and mana, wherever it is
    /// (shared health bars).
    async fn send_party_status(&mut self, session: SessionId, member: Serial) {
        let (Ok(seen), Ok(vitals)) = (
            self.world.mobile_snapshot(member),
            self.world.vitals_of(member),
        ) else {
            return;
        };
        self.send_packet(
            session,
            ServerPacket::MobileStatus {
                serial: member,
                name: seen.name,
                hits: vitals.hits,
                hits_max: vitals.hits_max,
                can_rename: false,
                details: None,
            },
        )
        .await;
        self.send_party_pools(session, member).await;
    }

    /// `mobile` declines `leader`'s invitation, or lets it run out.
    async fn decline_invite(&mut self, mobile: Serial, leader: Serial) {
        let invites = &mut self.parties.invites;
        if invites.get(&mobile).map(|invite| invite.leader) != Some(leader) {
            return;
        }
        let Some(invite) = invites.remove(&mobile) else {
            return;
        };
        if let Some(&to) = self.serial_to_session.get(&leader) {
            let text = format!("{} : Does not wish to join the party.", invite.called);
            self.system_message(to, &text).await;
        }
        if let Some(&to) = self.serial_to_session.get(&mobile) {
            self.system_message(to, DECLINED).await;
        }
    }

    /// `mobile` leaves the game, its party and what it let the party do.
    pub(crate) async fn leave_party_for_good(&mut self, mobile: Serial) {
        self.parties.lootable.remove(&mobile);
        self.leave_party(mobile).await;
    }

    /// `mobile` leaves its party, or is removed by the leader. The leader leaving, or a party
    /// left with one member, disbands it.
    pub(crate) async fn leave_party(&mut self, mobile: Serial) {
        self.parties
            .invites
            .retain(|&invited, invite| invited != mobile && invite.leader != mobile);
        let Some(id) = self.parties.of(mobile) else {
            return;
        };
        let members = self.parties.parties[&id].members.clone();
        let rest: Vec<Serial> = members.iter().copied().filter(|&m| m != mobile).collect();
        if members.first() == Some(&mobile) || rest.len() < 2 {
            self.parties.parties.remove(&id);
            self.parties
                .invites
                .retain(|_, invite| !members.contains(&invite.leader));
            let line = if members.first() == Some(&mobile) {
                DISBANDED
            } else {
                LAST_LEFT
            };
            for &member in &members {
                let Some(&to) = self.serial_to_session.get(&member) else {
                    continue;
                };
                self.system_message(to, line).await;
                self.send_packet(
                    to,
                    ServerPacket::PartyRemoved {
                        removed: member,
                        members: Vec::new(),
                    },
                )
                .await;
            }
            debug!(%mobile, "party disbanded");
            return;
        }
        if let Some(party) = self.parties.parties.get_mut(&id) {
            party.members.retain(|&m| m != mobile);
        }
        if let Some(&to) = self.serial_to_session.get(&mobile) {
            self.system_message(to, REMOVED_YOU).await;
            self.send_packet(
                to,
                ServerPacket::PartyRemoved {
                    removed: mobile,
                    members: Vec::new(),
                },
            )
            .await;
        }
        for to in self.sessions_of(&rest) {
            self.system_message(to, REMOVED_ONE).await;
            self.send_packet(
                to,
                ServerPacket::PartyRemoved {
                    removed: mobile,
                    members: rest.clone(),
                },
            )
            .await;
        }
    }

    /// Invitations nobody answered in time count as declined.
    pub(crate) async fn run_parties(&mut self) {
        let tick = self.tick;
        let expired: Vec<(Serial, Serial)> = self
            .parties
            .invites
            .iter()
            .filter(|(_, invite)| invite.expires <= tick)
            .map(|(&invited, invite)| (invited, invite.leader))
            .collect();
        for (invited, leader) in expired {
            self.decline_invite(invited, leader).await;
        }
    }
}

/// `0xA3` of `mobile`.
fn stamina(mobile: Serial, vitals: &Vitals) -> ServerPacket {
    ServerPacket::UpdateStamina {
        serial: mobile,
        stam_max: vitals.stam_max,
        stam: vitals.stam,
    }
}

/// `0xA2` of `mobile`.
fn mana(mobile: Serial, vitals: &Vitals) -> ServerPacket {
    ServerPacket::UpdateMana {
        serial: mobile,
        mana_max: vitals.mana_max,
        mana: vitals.mana,
    }
}

/// A party message as it goes out: trimmed, at most [`MAX_TEXT`] characters, `None` if empty.
fn party_text(text: &str) -> Option<String> {
    let text: String = text.trim().chars().take(MAX_TEXT).collect();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_party_counts_its_invitations_and_knows_who_is_together() {
        let (ann, bob, cid) = (Serial::new(1), Serial::new(2), Serial::new(3));
        let mut parties = Parties::default();
        parties.parties.insert(
            0,
            Party {
                members: vec![ann, bob],
            },
        );
        parties.lootable.extend([ann]);
        parties.invites.insert(
            cid,
            Invite {
                leader: ann,
                called: "Cid".to_string(),
                expires: 10,
            },
        );
        assert!(parties.together(ann, bob));
        assert!(
            !parties.together(ann, cid),
            "an invitation is not a membership"
        );
        assert!(!parties.together(ann, ann));
        assert!(parties.may_loot(ann, bob), "Ann lets her party");
        assert!(!parties.may_loot(bob, ann), "Bob does not");
        assert!(!parties.may_loot(ann, cid), "Cid is not in it yet");
        assert_eq!(parties.size_with_invites(ann), 3);
        assert_eq!(parties.size_with_invites(cid), 1);
    }

    #[test]
    fn party_text_is_trimmed_and_cut() {
        assert_eq!(party_text("  hi  "), Some("hi".to_string()));
        assert_eq!(party_text("   "), None);
        assert_eq!(
            party_text(&"a".repeat(200)).map(|t| t.len()),
            Some(MAX_TEXT)
        );
    }
}
