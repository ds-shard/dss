//! Status, names and skills (RFC-0015, RFC-0016): status bars and gumps, single-click
//! names, paperdolls, skill and stat locks.

use tracing::{debug, warn};
use uo_ecsr::{GameCommand, SkillValue, Stats};
use uo_net::SessionId;
use uo_protocol::{ServerPacket, SkillEntry, StatusDetails, StatusRequest};
use uo_types::{SKILL_CAP, SKILL_COUNT, STAT_CAP, Serial, SkillLock, Stat, skill_ids};

use crate::senses::SHAPE_NAME;
use crate::state::ShardState;
use crate::view::notoriety_hue;
use crate::{armor, combat, gains, weight};

/// `0xAE` message type of a name shown over an object.
pub(crate) const LABEL_MESSAGE: u8 = 0x06;

/// What another player's status bar counts hits out of (ModernUO `AttributeNormalizer`).
pub(crate) const HIDDEN_HITS_MAX: u16 = 25;

/// Pet control slots a player has (ModernUO's default `FollowersMax`).
pub(crate) const FOLLOWERS_MAX: u8 = 5;

impl ShardState {
    /// One use of `skill` by `mobile` (RFC-0015 phase 2): a gain the roll grants goes through
    /// [`Self::apply_command`] as `GainSkill`, and the mobile's player gets a `0x3A` single
    /// update for each skill that moved (the one that rose, and one set to fall that gave way).
    /// A use that succeeds also rolls [`gains::StatGains`]: each `GainStat` goes the same way,
    /// and the player gets a fresh `0x11` status. Returns whether the use succeeded.
    pub(crate) async fn use_skill(
        &mut self,
        mobile: Serial,
        skill: u16,
        difficulty: gains::Difficulty,
    ) -> bool {
        let used = gains::check(
            &self.config.content.skills,
            &self.world,
            mobile,
            skill,
            difficulty,
            self.tick,
        );
        if let Some(gain) = used.gain {
            let before = self.world.skills_of(mobile).unwrap_or_default();
            if self.apply_command(gain).is_ok()
                && let Some(&session) = self.serial_to_session.get(&mobile)
            {
                let after = self.world.skills_of(mobile).unwrap_or_default();
                if self.session_has_skills_ext(session) {
                    self.send_skills_ext_delta(session, &before, &after).await;
                } else {
                    let moved = after
                        .iter()
                        .chain(before.iter())
                        .map(|(id, _)| id)
                        .collect::<std::collections::BTreeSet<_>>();
                    for id in moved {
                        let now = after.get(id);
                        if before.get(id) != now
                            && let Some(entry) = skill_entry(
                                id,
                                now,
                                gains::effective_in(&self.config.content.skills, &after, id),
                            )
                        {
                            self.send_packet(session, ServerPacket::SkillUpdate { skill: entry })
                                .await;
                        }
                    }
                }
            }
        }
        if used.success {
            let gains = self.stat_gains.check(
                &self.config.content.skills,
                &self.world,
                mobile,
                skill,
                self.tick,
            );
            let mut changed = false;
            for gain in gains {
                changed |= self.apply_command(gain).is_ok();
            }
            if changed && let Some(&session) = self.serial_to_session.get(&mobile) {
                self.send_status(session, mobile, mobile).await;
            }
        }
        used.success
    }

    /// Periodic mastery decay check for online players (RFC-0046). Emits logged
    /// [`GameCommand::DecaySkill`] commands and sends `0x3A` deltas for the skills that stand
    /// for a classic one (RFC-0046).
    pub(crate) async fn run_skill_decay(&mut self) {
        if self.tick == 0 || !self.tick.is_multiple_of(gains::SKILL_DECAY_CHECK_INTERVAL) {
            return;
        }
        let floor = self.config.content.skills.decay_floor_tenths();
        let mut players: Vec<Serial> = self.session_to_serial.values().copied().collect();
        players.sort_unstable();
        for mobile in players {
            let commands = gains::plan_skill_decay(
                &self.world,
                mobile,
                self.tick,
                gains::SKILL_DECAY_IDLE_TICKS,
                floor,
            );
            for command in commands {
                let skill = match command {
                    GameCommand::DecaySkill { skill, .. } => skill,
                    _ => continue,
                };
                let before = self.world.skills_of(mobile).unwrap_or_default();
                if self.apply_command(command).is_ok()
                    && let Some(&session) = self.serial_to_session.get(&mobile)
                    && let Ok(after) = self.world.skills_of(mobile)
                {
                    if self.session_has_skills_ext(session) {
                        self.send_skills_ext_delta(session, &before, &after).await;
                    } else if let Some(entry) = skill_entry(
                        skill,
                        after.get(skill),
                        gains::effective_in(&self.config.content.skills, &after, skill),
                    ) {
                        self.send_packet(session, ServerPacket::SkillUpdate { skill: entry })
                            .await;
                    }
                }
            }
        }
    }

    /// `0x34`: the client asks for a mobile's status or skills. Only the player's own skills
    /// are answered, with the full `0x3A` list (RFC-0015) of the classic skills, each showing
    /// the catalog skill it stands for (RFC-0046).
    pub(crate) async fn handle_status_request(
        &mut self,
        session: SessionId,
        request: StatusRequest,
        serial: Serial,
    ) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        if request == StatusRequest::Status {
            self.send_status(session, own, serial).await;
            if serial == own {
                self.send_stat_locks(session, own).await;
            }
            return;
        }
        if request != StatusRequest::Skills || serial != own {
            debug!(?session, ?request, %serial, "0x34 status request ignored");
            return;
        }
        if self.session_has_skills_ext(session) {
            self.send_skills_ext_snapshot(session, own).await;
            return;
        }
        let Ok(skills) = self.world.skills_of(own) else {
            return;
        };
        // Every classic skill, each with the catalog skill it stands for, or at `0.0` when the
        // catalog has none for it.
        let skills = (0..SKILL_COUNT)
            .filter_map(|classic| u8::try_from(classic).ok())
            .map(|classic| {
                let id = skill_ids::from_legacy(classic);
                let value = id.map(|id| skills.get(id)).unwrap_or_default();
                SkillEntry {
                    id: u16::from(classic),
                    value: id.map_or(0, |id| {
                        gains::effective_in(&self.config.content.skills, &skills, id)
                    }),
                    base: value.base,
                    lock: value.lock,
                    cap: SKILL_CAP,
                }
            })
            .collect();
        self.send_packet(session, ServerPacket::SkillList { skills })
            .await;
    }

    /// `0x34` type `4`: the status bar. The player's own has every detail; another mobile's
    /// has its name and hits out of 25, as ModernUO hides real hits (RFC-0016), but a party
    /// member's real ones, followed by its stamina and mana (RFC-0030 §3).
    pub(crate) async fn send_status(&mut self, session: SessionId, own: Serial, target: Serial) {
        let Some((_, seen)) = self.visible_to(session, target) else {
            debug!(?session, %target, "0x34 status request for a mobile out of view ignored");
            return;
        };
        let Ok(vitals) = self.world.vitals_of(target) else {
            return;
        };
        let together = self.parties.together(own, target);
        let packet = if target == own {
            let stats = self
                .world
                .stats_of(target)
                .ok()
                .flatten()
                .unwrap_or_default();
            let essence_bonus = self.world.essence_passive_bonus(target);
            ServerPacket::MobileStatus {
                serial: target,
                name: seen.name,
                hits: vitals.hits,
                hits_max: vitals.hits_max,
                can_rename: false,
                details: Some(status_details(
                    seen.body,
                    stats,
                    &vitals,
                    combat::status_damage(&self.config.content.skills, &self.world, target),
                    armor::WornArmor::of(&self.world, target)
                        .total()
                        .saturating_add(essence_bonus.armor),
                    weight::carried(&self.world, target),
                )),
            }
        } else {
            let (hits, hits_max) = if together {
                (vitals.hits, vitals.hits_max)
            } else {
                hidden_hits(vitals.hits, vitals.hits_max)
            };
            ServerPacket::MobileStatus {
                serial: target,
                name: self.name_to(own, &seen),
                hits,
                hits_max,
                can_rename: self.world.controlled_by(target) == Some(own),
                details: None,
            }
        };
        self.send_packet(session, packet).await;
        if together {
            self.send_party_pools(session, target).await;
        }
    }

    /// `0x09`: the name of a mobile in view, over its head, in its notoriety color, or of an
    /// item the player sees ([`Self::sees_item`]), in the color of the innocent.
    pub(crate) async fn handle_single_click(&mut self, session: SessionId, serial: Serial) {
        let seen = if serial.is_item() {
            let name = if self.is_a_dark_corpse(session, serial) {
                Some(SHAPE_NAME.to_string())
            } else {
                self.world.entity_name(serial)
            };
            name.filter(|_| self.sees_item(session, serial))
                .map(|name| (self.world.item_graphic(serial).unwrap_or(0), name))
        } else {
            self.visible_to(session, serial)
                .map(|(own, seen)| (seen.body, self.name_to(own, &seen)))
        };
        let Some((graphic, name)) = seen else {
            debug!(?session, %serial, "0x09 click on nothing in view ignored");
            return;
        };
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial,
                graphic,
                msg_type: LABEL_MESSAGE,
                hue: notoriety_hue(self.notoriety_made_out(session, serial)),
                font: 3,
                lang: "ENU".to_string(),
                name: name.clone(),
                text: name,
            },
        )
        .await;
    }

    /// `0x3A`: the player changed the arrow beside one of their skills.
    /// `0xBF` `0x1A`: the player changed a stat's lock arrow in the status gump (RFC-0015 §5).
    /// The change is logged as `SetStatLock` and answered with the locks as they now stand.
    pub(crate) async fn handle_stat_lock(
        &mut self,
        session: SessionId,
        stat: Stat,
        lock: SkillLock,
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        if self
            .apply_command(GameCommand::SetStatLock { mobile, stat, lock })
            .is_ok()
        {
            self.send_stat_locks(session, mobile).await;
        }
    }

    /// `0xBF` `0x19` type 2: `mobile`'s stat locks, for its own status gump.
    pub(crate) async fn send_stat_locks(&mut self, session: SessionId, mobile: Serial) {
        if let Ok(locks) = self.world.stat_locks_of(mobile) {
            self.send_packet(
                session,
                ServerPacket::StatLocks {
                    serial: mobile,
                    locks,
                },
            )
            .await;
        }
    }

    pub(crate) async fn handle_skill_lock(
        &mut self,
        session: SessionId,
        skill: u16,
        lock: SkillLock,
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let has_ext = self.session_has_skills_ext(session);
        let skill = if has_ext {
            if self.config.content.skills.get(skill).is_none() {
                warn!(
                    ?session,
                    skill, "0x3A lock change for an unknown skill ignored"
                );
                return;
            }
            skill
        } else {
            // The window names the classic skills; each stands for a catalog skill (RFC-0046).
            let Some(skill) = u8::try_from(skill).ok().and_then(skill_ids::from_legacy) else {
                warn!(
                    ?session,
                    skill, "0x3A lock change for an unknown skill ignored"
                );
                return;
            };
            skill
        };
        if self
            .apply_command(GameCommand::SetSkillLock {
                mobile,
                skill,
                lock,
            })
            .is_err()
        {
            return;
        }
        if has_ext {
            self.send_skills_ext_entry(session, mobile, skill).await;
            return;
        }
        let Ok(skills) = self.world.skills_of(mobile) else {
            return;
        };
        let effective = gains::effective_in(&self.config.content.skills, &skills, skill);
        if let Some(entry) = skill_entry(skill, skills.get(skill), effective) {
            self.send_packet(session, ServerPacket::SkillUpdate { skill: entry })
                .await;
        }
    }
}

/// Hits as another player's status bar shows them: out of 25, rounded up so a living mobile
/// never shows as dead.
pub(crate) fn hidden_hits(hits: u16, hits_max: u16) -> (u16, u16) {
    if hits_max == 0 {
        return (0, HIDDEN_HITS_MAX);
    }
    let scaled =
        (u32::from(hits.min(hits_max)) * u32::from(HIDDEN_HITS_MAX)).div_ceil(u32::from(hits_max));
    (
        u16::try_from(scaled).unwrap_or(HIDDEN_HITS_MAX),
        HIDDEN_HITS_MAX,
    )
}

/// The details of the player's own status bar, with the damage range of what it wields and the
/// armor rating of what it wears. Gold, resistances and carried items are not modeled yet, so
/// they read `0` and the weight is the body's.
pub(crate) fn status_details(
    body: u16,
    stats: Stats,
    vitals: &uo_ecsr::Vitals,
    (damage_min, damage_max): (u16, u16),
    armor: u16,
    carried: weight::Carried,
) -> StatusDetails {
    let weight_max = weight::weight_max(stats.str_val);
    StatusDetails {
        female: matches!(body, 0x0191 | 0x025E | 0x029B),
        strength: stats.str_val,
        dexterity: stats.dex_val,
        intelligence: stats.int_val,
        stamina: vitals.stam,
        stamina_max: vitals.stam_max,
        mana: vitals.mana,
        mana_max: vitals.mana_max,
        weight: u16::try_from(carried.weight).unwrap_or(u16::MAX),
        weight_max: u16::try_from(weight_max).unwrap_or(u16::MAX),
        race: match body {
            0x025D | 0x025E => 2,
            0x029A | 0x029B => 3,
            _ => 1,
        },
        stat_cap: STAT_CAP,
        followers_max: FOLLOWERS_MAX,
        damage_min,
        damage_max,
        armor,
        gold: carried.gold,
        ..StatusDetails::default()
    }
}

/// Whether a body is one of the people the creation screen makes, the bodies with a paperdoll.
pub(crate) const fn has_paperdoll(body: u16) -> bool {
    matches!(body, 0x0190 | 0x0191 | 0x025D | 0x025E | 0x029A | 0x029B)
}

/// Catalog skill `id` as the client's skill window shows it, under the classic skill it stands
/// for, if any (RFC-0046): its base, and as its value the `effective` one, which the catalog's
/// defaults may raise above the base.
pub(crate) fn skill_entry(id: u16, value: SkillValue, effective: u16) -> Option<SkillEntry> {
    skill_ids::to_legacy(id).map(|classic| SkillEntry {
        id: u16::from(classic),
        value: effective,
        base: value.base,
        lock: value.lock,
        cap: SKILL_CAP,
    })
}
