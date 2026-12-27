//! The sky (RFC-0024 §2): the world's clock, day and night light, and the season.
//!
//! The clock is the shard's tick, as everything else that times the world (RFC-0008 §1): a
//! UO minute is [`TICKS_PER_UO_MINUTE`] ticks, five seconds at 20 ticks a second, so a UO day
//! lasts two hours (ModernUO `Clock`). Light is read from the clock and the place a mobile
//! stands in; it is never world state, so nothing here is saved or logged.

use uo_types::{Facet, Point3D};

use crate::miasma;
use uo_ecsr::MobileSnapshot;
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::Serial;

use crate::state::ShardState;

/// Light level of full day (ModernUO `LightCycle.DayLevel`).
pub(crate) const DAY_LIGHT: u8 = 0;
/// Light level of deep night (ModernUO `LightCycle.NightLevel`).
pub(crate) const NIGHT_LIGHT: u8 = 12;
/// Darkest level the client draws.
pub(crate) const MAX_LIGHT: u8 = 0x1F;
/// Ticks in one UO minute: five seconds at 20 ticks a second (ModernUO
/// `Clock.SecondsPerUOMinute`).
pub(crate) const TICKS_PER_UO_MINUTE: u64 = 100;
/// Ticks between two looks at the light of every player: five seconds, as ModernUO's
/// `LightCycleTimer`.
pub(crate) const LIGHT_CHECK_TICKS: u64 = 100;
/// The UO minute of tick 0 at `x = 0`: 8 AM, so a new world starts in daylight.
const START_MINUTE: u64 = 8 * 60;
/// UO minutes in a day.
const MINUTES_PER_DAY: u64 = 24 * 60;

/// Which art the client draws for trees and plants (`0xBC`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Season {
    /// Spring: blossoms.
    Spring,
    /// Summer: the client's usual art.
    #[default]
    Summer,
    /// Fall: brown and red leaves.
    Fall,
    /// Winter: snow on the ground and bare trees.
    Winter,
    /// Desolation: dead trees, as Felucca once looked.
    Desolation,
}

impl Season {
    /// Its `0xBC` id.
    #[must_use]
    pub const fn id(self) -> u8 {
        match self {
            Self::Spring => 0,
            Self::Summer => 1,
            Self::Fall => 2,
            Self::Winter => 3,
            Self::Desolation => 4,
        }
    }

    /// The season named `name` (`"spring"`, `"summer"`, `"fall"`, `"winter"` or
    /// `"desolation"`).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "spring" => Some(Self::Spring),
            "summer" => Some(Self::Summer),
            "fall" => Some(Self::Fall),
            "winter" => Some(Self::Winter),
            "desolation" => Some(Self::Desolation),
            _ => None,
        }
    }
}

/// How the shard draws its sky.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkyConfig {
    /// The season every facet shows.
    pub season: Season,
    /// A light level kept everywhere at every hour instead of day and night, from `0` (day)
    /// to `31` (darkest; higher is drawn as `31`), as ModernUO's `[GlobalLight` command does for
    /// a test shard that has to see the night now. `None` follows the clock.
    pub fixed_light: Option<u8>,
    /// Whether rain and snow fall (RFC-0024 §3).
    pub weather: bool,
}

impl Default for SkyConfig {
    /// Summer, the clock's light, and weather.
    fn default() -> Self {
        Self {
            season: Season::default(),
            fixed_light: None,
            weather: true,
        }
    }
}

/// The UO time, `(hours, minutes)`, at `tick` on tile column `x` of `facet`: the clock runs
/// [`TICKS_PER_UO_MINUTE`] ticks a minute, each facet is 320 minutes ahead of the one before
/// it, and every 16 columns east are a minute later (ModernUO `Clock.GetTime`).
pub(crate) fn time_at(tick: u64, facet: Facet, x: u16) -> (u8, u8) {
    let total =
        START_MINUTE + tick / TICKS_PER_UO_MINUTE + u64::from(facet.id()) * 320 + u64::from(x / 16);
    let of_day = total % MINUTES_PER_DAY;
    // Both fit: hours below 24, minutes below 60.
    ((of_day / 60) as u8, (of_day % 60) as u8)
}

/// The light level of the hour (ModernUO `LightCycle.ComputeLevelFor`): night until 4 AM,
/// brightening to full day by 6 AM, day until 10 PM, then darkening to night by midnight.
pub(crate) fn light_of_hour(hours: u8, minutes: u8) -> u8 {
    let (day, night) = (i32::from(DAY_LIGHT), i32::from(NIGHT_LIGHT));
    let (hours, minutes) = (i32::from(hours), i32::from(minutes));
    let level = match hours {
        0..4 => night,
        4..6 => night + ((hours - 4) * 60 + minutes) * (day - night) / 120,
        6..22 => day,
        22..24 => day + ((hours - 22) * 60 + minutes) * (night - day) / 120,
        _ => night,
    };
    u8::try_from(level).unwrap_or(NIGHT_LIGHT)
}

/// The global light a player standing on `pos` of `facet` sees at `tick`: the fixed level when
/// the shard keeps one, the hour's light otherwise.
pub(crate) fn global_light(sky: SkyConfig, tick: u64, facet: Facet, pos: Point3D) -> u8 {
    if let Some(level) = sky.fixed_light {
        return level.min(MAX_LIGHT);
    }
    let (hours, minutes) = time_at(tick, facet, pos.x);
    light_of_hour(hours, minutes)
}

impl ShardState {
    /// Every [`LIGHT_CHECK_TICKS`], sends each player whose light changed (the hour
    /// turned, or it walked into or out of the miasma's grey) its new global
    /// light (RFC-0024 §2), and draws again whom it makes out otherwise ([`Self::refocus`]).
    pub(crate) async fn run_sky(&mut self) {
        if self.tick < self.next_light_check {
            return;
        }
        self.next_light_check = self.tick.saturating_add(LIGHT_CHECK_TICKS);
        let players: Vec<(SessionId, Serial)> = self
            .session_to_serial
            .iter()
            .map(|(&session, &serial)| (session, serial))
            .collect();
        for (session, serial) in players {
            if let Ok(snapshot) = self.world.mobile_snapshot(serial) {
                self.send_light(session, &snapshot).await;
                if !self.sees_all_clear(session, serial) {
                    let in_view = self.others_in_view(&snapshot);
                    self.refocus(session, &in_view).await;
                }
            }
        }
    }

    /// Sends `session` the global light `0x4F` of where `snapshot` stands, dimmed in the
    /// miasma's grey (RFC-0033 §1), unless it was the last level that client got.
    /// Then draws again whom its player makes out otherwise in it.
    pub(crate) async fn send_light(&mut self, session: SessionId, snapshot: &MobileSnapshot) {
        if self.tell_light(session, snapshot).await {
            let in_view = self.others_in_view(snapshot);
            self.refocus(session, &in_view).await;
        }
    }

    /// [`Self::send_light`] for one who is about to be shown who is there. Returns whether the
    /// light of one in the world changed.
    pub(crate) async fn tell_light(
        &mut self,
        session: SessionId,
        snapshot: &MobileSnapshot,
    ) -> bool {
        let grey = self.note_miasma(session, snapshot).await;
        let (facet, pos) = (snapshot.facet, snapshot.pos);
        let light = global_light(self.config.sky, self.tick, facet, pos);
        let level = miasma::dim(light, grey);
        let Some(state) = self.sessions.get_mut(&session) else {
            return false;
        };
        if state.light == Some(level) {
            return false;
        }
        // One with no light yet is entering the world.
        let in_the_world = state.light.replace(level).is_some();
        self.send_packet(session, ServerPacket::GlobalLight { level })
            .await;
        in_the_world
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIRTH: Point3D = Point3D::new(1500, 1622, 0);

    #[test]
    fn a_uo_day_lasts_two_hours_and_starts_at_eight() {
        assert_eq!(time_at(0, Facet::Felucca, 0), (8, 0));
        assert_eq!(
            time_at(TICKS_PER_UO_MINUTE * 90, Facet::Felucca, 0),
            (9, 30)
        );
        let day = TICKS_PER_UO_MINUTE * MINUTES_PER_DAY;
        assert_eq!(day, 2 * 60 * 60 * 20, "two real hours at 20 ticks a second");
        assert_eq!(time_at(day, Facet::Felucca, 0), (8, 0));
        assert_eq!(
            time_at(0, Facet::Felucca, 16 * 30),
            (8, 30),
            "east is later"
        );
        assert_eq!(
            time_at(0, Facet::Trammel, 0),
            (13, 20),
            "320 minutes a facet"
        );
    }

    #[test]
    fn light_follows_the_hour() {
        assert_eq!(light_of_hour(2, 0), NIGHT_LIGHT);
        assert_eq!(light_of_hour(4, 0), NIGHT_LIGHT);
        assert_eq!(light_of_hour(5, 0), 6, "halfway to day");
        assert_eq!(light_of_hour(6, 0), DAY_LIGHT);
        assert_eq!(light_of_hour(21, 59), DAY_LIGHT);
        assert_eq!(light_of_hour(23, 0), 6, "halfway to night");
        assert_eq!(light_of_hour(23, 59), 11);
    }

    #[test]
    fn a_fixed_light_wins_over_the_hour() {
        let sky = SkyConfig::default();
        let light = |sky, tick, pos| global_light(sky, tick, Facet::Felucca, pos);
        assert_eq!(light(sky, 0, BIRTH), DAY_LIGHT);
        let midnight = TICKS_PER_UO_MINUTE * (24 * 60 - 8 * 60 - u64::from(BIRTH.x / 16));
        assert_eq!(time_at(midnight, Facet::Felucca, BIRTH.x), (0, 0));
        assert_eq!(light(sky, midnight, BIRTH), NIGHT_LIGHT);
        let fixed = SkyConfig {
            fixed_light: Some(40),
            ..sky
        };
        assert_eq!(light(fixed, 0, BIRTH), MAX_LIGHT);
    }

    #[test]
    fn seasons_parse_by_name() {
        assert_eq!(Season::parse("winter").map(Season::id), Some(3));
        assert_eq!(Season::default().id(), 1);
        assert_eq!(Season::parse("Winter"), None);
    }
}
