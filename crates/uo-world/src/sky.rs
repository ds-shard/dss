//! The sky (RFC-0024 §2): the world's clock, day and night light, and the season.
//!
//! The clock is the shard's tick, as everything else that times the world (RFC-0008 §1): a
//! UO minute is [`TICKS_PER_UO_MINUTE`] ticks, five seconds at 20 ticks a second, so a UO day
//! lasts two hours (ModernUO `Clock`). Light is read from the clock and the place a mobile
//! stands in; it is never world state, so nothing here is saved or logged.
//!
//! The Labyrinth's floors have a sky of their own (RFC-0033 §2.1 and §7): a day of eighteen
//! minutes, a night with no light in it, and a light everybody carries that reaches
//! [`FLOOR_LIGHT_REACH`] tiles.

use uo_types::{Facet, Point3D};

use crate::DEFAULT_AOI_RANGE;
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
/// What the client takes a global light from to weigh it against a personal one: it draws
/// `max(personal, 32 - global)` thirty-seconds of full day.
const FULL_BRIGHTNESS: u8 = 32;
/// How far, in tiles, the light one carries on the Labyrinth's floors reaches (RFC-0033 §7,
/// front 10).
pub(crate) const FLOOR_LIGHT_REACH: u16 = 10;
/// The personal light (`0x4E`) that reaches [`FLOOR_LIGHT_REACH`] tiles: in it one makes others
/// out that far ([`crate::senses::sharp_range`]).
pub(crate) const FLOOR_PERSONAL_LIGHT: u8 =
    (FULL_BRIGHTNESS as u16 + FLOOR_LIGHT_REACH - DEFAULT_AOI_RANGE) as u8;
/// Ticks in one UO minute on the Labyrinth's floors: 21,600 a day, which is eighteen minutes at
/// 20 ticks a second (RFC-0033 §2.1).
const FLOOR_TICKS_PER_UO_MINUTE: u64 = 15;
/// Ticks in one UO minute everywhere else: five seconds at 20 ticks a second (ModernUO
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

/// Whether `facet` is a floor of the Labyrinth (RFC-0033 §1).
fn is_floor(facet: Facet) -> bool {
    uo_ecsr::floor_facet(facet.id()) == Some(facet)
}

/// Ticks in one UO minute of `facet`.
pub(crate) fn ticks_per_uo_minute(facet: Facet) -> u64 {
    if is_floor(facet) {
        FLOOR_TICKS_PER_UO_MINUTE
    } else {
        TICKS_PER_UO_MINUTE
    }
}

/// How many whole days of `facet` have gone by at `tick`.
pub(crate) fn days_gone(tick: u64, facet: Facet) -> u64 {
    tick / (MINUTES_PER_DAY * ticks_per_uo_minute(facet))
}

/// The UO time, `(hours, minutes)`, at `tick` on tile column `x` of `facet`: the clock runs
/// [`ticks_per_uo_minute`] ticks a minute, each facet is 320 minutes ahead of the one before
/// it, and every 16 columns east are a minute later (ModernUO `Clock.GetTime`).
pub(crate) fn time_at(tick: u64, facet: Facet, x: u16) -> (u8, u8) {
    let total = START_MINUTE
        + tick / ticks_per_uo_minute(facet)
        + u64::from(facet.id()) * 320
        + u64::from(x / 16);
    let of_day = total % MINUTES_PER_DAY;
    // Both fit: hours below 24, minutes below 60.
    ((of_day / 60) as u8, (of_day % 60) as u8)
}

/// The light level of the hour (ModernUO `LightCycle.ComputeLevelFor`): night until 4 AM,
/// brightening to full day by 6 AM, day until 10 PM, then darkening to `night` by midnight.
pub(crate) fn light_of_hour(hours: u8, minutes: u8, night: u8) -> u8 {
    let (day, night) = (i32::from(DAY_LIGHT), i32::from(night));
    let (hours, minutes) = (i32::from(hours), i32::from(minutes));
    let level = match hours {
        0..4 => night,
        4..6 => night + ((hours - 4) * 60 + minutes) * (day - night) / 120,
        6..22 => day,
        22..24 => day + ((hours - 22) * 60 + minutes) * (night - day) / 120,
        _ => night,
    };
    u8::try_from(level).unwrap_or(DAY_LIGHT)
}

/// The global light a player standing on `pos` of `facet` sees at `tick`: the fixed level when
/// the shard keeps one, the hour's light otherwise. The night of a floor of the Labyrinth has no
/// light of its own ([`MAX_LIGHT`]): what one sees by there is what one carries
/// ([`personal_light`]).
pub(crate) fn global_light(sky: SkyConfig, tick: u64, facet: Facet, pos: Point3D) -> u8 {
    if let Some(level) = sky.fixed_light {
        return level.min(MAX_LIGHT);
    }
    let (hours, minutes) = time_at(tick, facet, pos.x);
    let night = if is_floor(facet) {
        MAX_LIGHT
    } else {
        NIGHT_LIGHT
    };
    light_of_hour(hours, minutes, night)
}

/// The personal light (`0x4E`) of whoever stands on `facet`: what it carries on the Labyrinth's
/// floors, and none elsewhere.
pub(crate) fn personal_light(facet: Facet) -> u8 {
    if is_floor(facet) {
        FLOOR_PERSONAL_LIGHT
    } else {
        0
    }
}

/// How dark it is, as a global light, for one whose client was sent the light levels `global` and
/// `personal`: the brighter of the two is what the client draws, and what one sees by.
pub(crate) const fn darkness(global: u8, personal: u8) -> u8 {
    let carried = FULL_BRIGHTNESS.saturating_sub(personal);
    if global < carried { global } else { carried }
}

impl ShardState {
    /// Every [`LIGHT_CHECK_TICKS`], sends each player whose light changed (the hour
    /// turned, or it walked into or out of the miasma's grey) its new global
    /// light (RFC-0024 §2), and has it look again whom it makes out ([`Self::refocus`]): a few
    /// players a tick until the next check, for a crowd that looked all at once held up the tick
    /// it did so in (issue #621).
    pub(crate) async fn run_sky(&mut self) {
        if self.tick >= self.next_light_check {
            self.next_light_check = self.tick.saturating_add(LIGHT_CHECK_TICKS);
            let players: Vec<(SessionId, Serial)> = self
                .session_to_serial
                .iter()
                .map(|(&session, &serial)| (session, serial))
                .collect();
            self.to_look.clear();
            for (session, serial) in players {
                if let Ok(snapshot) = self.world.mobile_snapshot(serial) {
                    let changed = self.tell_light(session, &snapshot).await;
                    if changed || !self.sees_all_clear(session, serial) {
                        self.to_look.push_back(session);
                    }
                }
            }
        }
        let ticks_left = self.next_light_check.saturating_sub(self.tick).max(1);
        let ticks_left = usize::try_from(ticks_left).unwrap_or(1);
        for _ in 0..self.to_look.len().div_ceil(ticks_left) {
            let Some(session) = self.to_look.pop_front() else {
                break;
            };
            if let Some(&viewer) = self.session_to_serial.get(&session)
                && let Ok(snapshot) = self.world.mobile_snapshot(viewer)
            {
                let in_view = self.others_in_view(&snapshot);
                self.refocus(session, &in_view).await;
            }
        }
    }

    /// Sends `session` the global light `0x4F` of where `snapshot` stands, dimmed in the
    /// miasma's grey (RFC-0033 §1), and the personal light `0x4E` it carries there, each unless it
    /// was the last level that client got.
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
        let personal = personal_light(facet);
        let Some(state) = self.sessions.get_mut(&session) else {
            return false;
        };
        let carries_other = std::mem::replace(&mut state.personal_light, personal) != personal;
        // One with no light yet is entering the world.
        let before = state.light.replace(level);
        if carries_other {
            self.send_personal_light(session, snapshot.serial, personal)
                .await;
        }
        if before != Some(level) {
            self.send_packet(session, ServerPacket::GlobalLight { level })
                .await;
        }
        before.is_some_and(|before| before != level || carries_other)
    }

    /// Tells the client of `session` that `serial`, its player, carries a light of `level`
    /// (`0x4E`).
    pub(crate) async fn send_personal_light(&self, session: SessionId, serial: Serial, level: u8) {
        self.send_packet(session, ServerPacket::PersonalLight { serial, level })
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::senses::sharp_range;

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
        let light = |hours, minutes| light_of_hour(hours, minutes, NIGHT_LIGHT);
        assert_eq!(light(2, 0), NIGHT_LIGHT);
        assert_eq!(light(4, 0), NIGHT_LIGHT);
        assert_eq!(light(5, 0), 6, "halfway to day");
        assert_eq!(light(6, 0), DAY_LIGHT);
        assert_eq!(light(21, 59), DAY_LIGHT);
        assert_eq!(light(23, 0), 6, "halfway to night");
        assert_eq!(light(23, 59), 11);
    }

    /// RFC-0033 §2.1: on a floor 21,600 ticks are a day, which is eighteen minutes; the island
    /// keeps its two hours.
    #[test]
    fn a_day_on_a_floor_lasts_eighteen_minutes() {
        const FLOOR_DAY: u64 = 21_600;
        assert_eq!(FLOOR_DAY, 18 * 60 * crate::food::TICKS_PER_SECOND);
        for floor in [Facet::Trammel, Facet::Ilshenar] {
            let dawn = time_at(0, floor, 0);
            assert_eq!(time_at(FLOOR_DAY, floor, 0), dawn);
            assert_ne!(time_at(FLOOR_DAY / 2, floor, 0), dawn);
            let ends = [FLOOR_DAY - 1, FLOOR_DAY].map(|tick| days_gone(tick, floor));
            assert_eq!(ends, [0, 1]);
        }
        assert_eq!(time_at(FLOOR_DAY, Facet::Felucca, 0), (11, 36));
        assert_eq!(days_gone(FLOOR_DAY, Facet::Felucca), 0);
    }

    /// RFC-0033 §7, front 10: at night on a floor one sees by the light one carries, ten tiles
    /// and no less at any hour, and by day as far as anywhere.
    #[test]
    fn the_light_carried_on_a_floor_reaches_ten_tiles() {
        let sky = SkyConfig::default();
        let reach = |facet, tick| {
            let global = global_light(sky, tick, facet, BIRTH);
            sharp_range(darkness(global, personal_light(facet)))
        };
        let day = || (0..21_600).step_by(15);
        let floor = |tick| reach(Facet::Trammel, tick);
        assert_eq!(day().map(floor).min(), Some(FLOOR_LIGHT_REACH));
        assert_eq!(day().map(floor).max(), Some(DEFAULT_AOI_RANGE));
        let night = |&tick: &u64| time_at(tick, Facet::Trammel, BIRTH.x).0 < 4;
        assert!(
            day()
                .filter(night)
                .all(|tick| floor(tick) == FLOOR_LIGHT_REACH)
        );
        let island = (0..144_000).step_by(100);
        let island = island.map(|tick| reach(Facet::Felucca, tick)).min();
        assert_eq!(island, Some(sharp_range(NIGHT_LIGHT)));
    }

    #[test]
    fn one_sees_by_the_brighter_light() {
        assert_eq!(darkness(NIGHT_LIGHT, 0), NIGHT_LIGHT);
        assert_eq!(darkness(MAX_LIGHT, 0), MAX_LIGHT);
        assert_eq!(darkness(DAY_LIGHT, FLOOR_PERSONAL_LIGHT), DAY_LIGHT);
        assert_eq!(darkness(MAX_LIGHT, FLOOR_PERSONAL_LIGHT), 26);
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
