//! Stealth and Detecting Hidden from the skill window (RFC-0015 §6), the two skills around
//! Hiding, as ModernUO's pre-SE `Stealth` and `DetectHidden` handlers do them.
//!
//! **Stealth** lets a hidden player walk: it needs `80.0` in Hiding and an armor rating below
//! [`STEALTH_ARMOR_LIMIT`], and rolls from `-20.0` to `80.0`, each raised by twice the armor
//! rating. A success leaves the player hidden with one step for every `10.0` points of Stealth
//! (at least one); a failure shows it. Every step spends one (`ShardState::step_while_hidden`);
//! running, riding or the last step shows it again.
//!
//! **Detecting Hidden** searches a spot within [`SEARCH_RANGE`] tiles, or around the player who
//! picks itself: every hidden mobile within one tile for every `10.0` points (half that on a
//! failed roll) is found when the searcher's skill, give or take `10.0`, reaches its Hiding,
//! give or take `10.0`. Found mobiles are shown (`Reveal`) and told so. The next use waits
//! 30 seconds, unless the search is cancelled.
//!
//! Every answer is a cliloc (`0xC1`). The rolls hash the players, the tick and the skill.

use uo_ecsr::GameCommand;
use uo_net::SessionId;
use uo_protocol::{LocalizedMessage, ServerPacket, TargetFlags};
use uo_types::{Point3D, Serial};

use crate::armor::WornArmor;
use crate::creatures::mix;
use crate::gains::{self, ODDS};
use crate::hiding::HIDING;
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

/// Zero-based id of Detecting Hidden.
pub(crate) const DETECTING_HIDDEN: u8 = 14;
/// Zero-based id of Stealth.
pub(crate) const STEALTH: u8 = 47;
/// Hiding a stealther needs, in tenths (ModernUO `HidingRequirement` before SE).
pub(crate) const STEALTH_HIDING: u16 = 800;
/// The armor rating from which nobody moves quietly (ModernUO pre-AOS `26`).
pub(crate) const STEALTH_ARMOR_LIMIT: u16 = 26;
/// Ticks before the next skill use after Stealth (ModernUO 10 s).
pub(crate) const STEALTH_DELAY_TICKS: u64 = 200;
/// Ticks before the next skill use after Detecting Hidden (ModernUO 30 s).
pub(crate) const DETECT_DELAY_TICKS: u64 = 600;
/// How far, in tiles, the spot searched may be (ModernUO `Target(12, true, …)`).
pub(crate) const SEARCH_RANGE: u16 = 12;
/// Salt that keeps these rolls apart from the gain roll of the same use.
const STEALTH_SALT: u64 = 0x57EA_6A1E_0000_0004;

/// "You must hide first"
const MUST_HIDE: u32 = 502_725;
/// "You are not hidden well enough.  Become better at hiding."
const NOT_HIDDEN_WELL: u32 = 502_726;
/// "You could not hope to move quietly wearing this much armor."
const TOO_MUCH_ARMOR: u32 = 502_727;
/// "You begin to move quietly."
const MOVE_QUIETLY: u32 = 502_730;
/// "You fail in your attempt to move unnoticed."
const STEALTH_FAILED: u32 = 502_731;
/// "Where will you search?"
const WHERE_SEARCH: u32 = 500_819;
/// "You have been revealed!"
const REVEALED: u32 = 500_814;
/// "You can see nothing hidden there."
const NOTHING_HIDDEN: u32 = 500_817;
/// "That is too far away."
const TOO_FAR: u32 = 500_446;

/// Steps a stealther may take with `stealth` (tenths): one for every `10.0`, at least one.
pub(crate) fn stealth_steps(stealth: u16) -> u16 {
    (stealth / 100).max(1)
}

/// The chance, out of [`ODDS`], that Stealth at `base` (tenths) succeeds under `armor`: from
/// `-20.0` to `80.0` points, each raised by twice the armor rating (ModernUO `CheckSkill`).
pub(crate) fn stealth_chance(base: u16, armor: u16) -> u64 {
    let raise = i64::from(armor) * 20;
    let (min, max) = (-200 + raise, 800 + raise);
    let share = (i64::from(base) - min).clamp(0, max - min);
    u64::try_from(share).unwrap_or(0) * ODDS / u64::try_from(max - min).unwrap_or(1)
}

/// How far a search reaches from its spot, in tiles: a tile for every `10.0` points of
/// `detect` (tenths), half that when the roll failed.
pub(crate) fn search_radius(detect: u16, succeeded: bool) -> u16 {
    let range = detect / 100;
    if succeeded { range } else { range / 2 }
}

/// Whether a searcher with `detect` finds a hider with `hiding` (both tenths), each blurred by
/// up to `10.0` points by `seed` (ModernUO `Utility.Random(21) - 10`).
pub(crate) fn finds(detect: u16, hiding: u16, seed: u64) -> bool {
    let blur = |k: u64| i64::try_from(mix(seed ^ k) % 21).unwrap_or(0) * 10 - 100;
    i64::from(detect) + blur(1) >= i64::from(hiding) + blur(2)
}

fn system(number: u32) -> ServerPacket {
    ServerPacket::LocalizedMessage(LocalizedMessage::system(number))
}

impl ShardState {
    /// The base value of `skill` for `mobile`, in tenths.
    fn base_of(&self, mobile: Serial, skill: u8) -> u16 {
        self.world
            .skills_of(mobile)
            .ok()
            .and_then(|skills| skills.get(skill))
            .map_or(0, |value| value.base)
    }

    /// `0x12`: the player tries to move quietly. Returns the ticks before the next skill use.
    pub(crate) async fn use_stealth(&mut self, session: SessionId, own: Serial) -> u64 {
        if self.world.hidden(own).is_none() {
            self.send_packet(session, system(MUST_HIDE)).await;
            return STEALTH_DELAY_TICKS;
        }
        if self.base_of(own, HIDING) < STEALTH_HIDING {
            self.send_packet(session, system(NOT_HIDDEN_WELL)).await;
            self.reveal(own).await;
            return STEALTH_DELAY_TICKS;
        }
        let armor = WornArmor::of(&self.world, own).total();
        if armor >= STEALTH_ARMOR_LIMIT {
            self.send_packet(session, system(TOO_MUCH_ARMOR)).await;
            self.reveal(own).await;
            return STEALTH_DELAY_TICKS;
        }
        let chance = stealth_chance(self.base_of(own, STEALTH), armor);
        let seed = mix(u64::from(own.raw()) ^ mix(self.tick ^ STEALTH_SALT));
        let rolled = mix(seed ^ u64::from(STEALTH)) % ODDS < chance;
        let success = self
            .use_skill(
                own,
                STEALTH,
                gains::Difficulty::Direct {
                    chance,
                    success: rolled,
                },
            )
            .await;
        if success {
            let steps = stealth_steps(self.base_of(own, STEALTH));
            let _ = self.apply_command(GameCommand::Hide {
                mobile: own,
                stealth_steps: steps,
            });
            self.send_packet(session, system(MOVE_QUIETLY)).await;
        } else {
            self.send_packet(session, system(STEALTH_FAILED)).await;
            self.reveal(own).await;
        }
        STEALTH_DELAY_TICKS
    }

    /// `0x12`: the player asks where to search for the hidden.
    pub(crate) async fn use_detecting_hidden(&mut self, session: SessionId) {
        self.send_packet(session, system(WHERE_SEARCH)).await;
        self.ask_target(session, Purpose::DetectHidden, TargetFlags::Neutral, true)
            .await;
    }

    /// The player picked where to search: a spot on the ground or itself scans around it;
    /// anyone or anything else finds nothing.
    pub(crate) async fn detect_hidden_target(&mut self, session: SessionId, picked: Picked) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let spot: Option<Point3D> = match picked {
            Picked::Ground { pos, .. } => Some(pos),
            Picked::Object(serial) if serial == own => Some(me.pos),
            Picked::Object(_) => None,
        };
        if let Some(spot) = spot
            && spot.chebyshev_distance(me.pos) > SEARCH_RANGE
        {
            self.send_packet(session, system(TOO_FAR)).await;
            return;
        }
        let mut found = false;
        if let Some(spot) = spot {
            let detect = self.base_of(own, DETECTING_HIDDEN);
            let succeeded = self
                .use_skill(
                    own,
                    DETECTING_HIDDEN,
                    gains::Difficulty::Range { min: 0, max: 1000 },
                )
                .await;
            let radius = search_radius(detect, succeeded);
            if radius > 0 {
                for other in self.world.mobiles_in_range(me.facet, spot, radius) {
                    if other == own || self.world.hidden(other).is_none() {
                        continue;
                    }
                    let seed = mix(u64::from(own.raw())
                        ^ mix(u64::from(other.raw()) ^ self.tick ^ STEALTH_SALT));
                    if !finds(detect, self.base_of(other, HIDING), seed) {
                        continue;
                    }
                    self.reveal(other).await;
                    if let Some(&theirs) = self.serial_to_session.get(&other) {
                        self.send_packet(theirs, system(REVEALED)).await;
                    }
                    found = true;
                }
            }
        }
        if !found {
            self.send_packet(session, system(NOTHING_HIDDEN)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stealther_walks_a_step_for_every_ten_points() {
        assert_eq!(stealth_steps(0), 1);
        assert_eq!(stealth_steps(199), 1);
        assert_eq!(stealth_steps(500), 5);
        assert_eq!(stealth_steps(1000), 10);
    }

    #[test]
    fn armor_makes_stealth_harder() {
        // No armor: from -20.0 to 80.0, so 30.0 is a coin toss and 80.0 is sure.
        assert_eq!(stealth_chance(300, 0), ODDS / 2);
        assert_eq!(stealth_chance(800, 0), ODDS);
        assert_eq!(stealth_chance(0, 0), ODDS / 5);
        // A rating of 10 moves both ends up 20.0 points.
        assert_eq!(stealth_chance(500, 10), ODDS / 2);
        assert_eq!(stealth_chance(0, 25), 0);
    }

    #[test]
    fn a_failed_search_reaches_half_as_far() {
        assert_eq!(search_radius(1000, true), 10);
        assert_eq!(search_radius(1000, false), 5);
        assert_eq!(search_radius(150, false), 0);
    }

    #[test]
    fn a_searcher_finds_whoever_hides_far_worse_and_never_far_better() {
        for seed in 0..200 {
            assert!(finds(1000, 700, seed));
            assert!(!finds(500, 800, seed));
        }
        let even = (0..1000).filter(|&seed| finds(600, 600, seed)).count();
        assert!((450..=650).contains(&even), "{even} of 1000");
    }
}
