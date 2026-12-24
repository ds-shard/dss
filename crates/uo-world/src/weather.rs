//! Weather (RFC-0024 §3): rain and snow over parts of Felucca and Trammel.
//!
//! The fronts are ModernUO's `Weather`: three fixed ones (the ice island, always snow; the
//! lands around the entrances of Covetous and Despise) and fifteen storms that drift across
//! the map. Each front runs a cycle of [`STAGES`] stages of [`STAGE_TICKS`] ticks: when the
//! cycle starts it may or may not bring rain, and a raining front thickens for fifteen stages,
//! then thins out. Where ModernUO draws dice, a front here hashes its index, its facet and the
//! cycle, so the weather is a function of the tick: nothing is saved or logged, and a replay
//! sees the same rain (RFC-0008 §1).

use uo_types::{Facet, Point3D};

use crate::regions::{self, Area, RegionKind};
use uo_ecsr::MobileSnapshot;
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::Serial;

use crate::state::ShardState;

/// Ticks a front stays on one stage: thirty seconds at 20 ticks a second (ModernUO's weather
/// timer).
pub(crate) const STAGE_TICKS: u64 = 600;
/// Stages in a front's cycle (ModernUO `m_Stage %= 30`).
const STAGES: u64 = 30;
/// The kind `0x65` sends for a front with no drops yet: the client draws nothing.
pub(crate) const NO_WEATHER: u8 = 0xFE;
/// The kind that tells the client to stop its weather.
pub(crate) const STOP_WEATHER: u8 = 0xFF;

/// What `0x65` sends a player under a front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Weather {
    /// `0` rain, `2` snow, [`NO_WEATHER`] none yet.
    pub(crate) kind: u8,
    /// Drops or flakes, `0` to `70`.
    pub(crate) density: u8,
    /// The temperature, as a signed byte.
    pub(crate) temperature: u8,
}

/// A front that stays where it is.
struct Fixed {
    temperature: i8,
    chance_of_precipitation: u64,
    chance_of_extreme_temperature: u64,
    area: &'static [Area],
}

/// ModernUO `Weather.Initialize`'s static weather, in its order. Its `Rectangle2D`s are
/// `(x, y, width, height)`; these are their corners.
const FIXED: [Fixed; 3] = [
    // The ice island.
    Fixed {
        temperature: -15,
        chance_of_precipitation: 100,
        chance_of_extreme_temperature: 5,
        area: &[
            Area::new(3850, 160, 4240, 480),
            Area::new(3900, 480, 4280, 660),
            Area::new(4160, 660, 4310, 770),
        ],
    },
    // Around the entrance of Covetous, between Vesper and Minoc.
    Fixed {
        temperature: 15,
        chance_of_precipitation: 50,
        chance_of_extreme_temperature: 5,
        area: &[Area::new(2425, 725, 2675, 975)],
    },
    // Around the entrance of Despise, north of Britain.
    Fixed {
        temperature: 15,
        chance_of_precipitation: 50,
        chance_of_extreme_temperature: 5,
        area: &[Area::new(1245, 1045, 1495, 1295)],
    },
];

/// Drifting storms on each facet (ModernUO's fifteen `AddDynamicWeather`).
const STORMS: u64 = 15;
/// A storm's side, in tiles.
const STORM_SIZE: i32 = 400;
/// Tiles a storm drifts each stage.
const STORM_SPEED: i32 = 8;
/// The storms stay within `(0, 0)` to here.
const STORM_BOUNDS: (i32, i32) = (5120, 4096);
const STORM_TEMPERATURE: i8 = 15;
const STORM_CHANCE_OF_PRECIPITATION: u64 = 100;
const STORM_CHANCE_OF_EXTREME_TEMPERATURE: u64 = 5;
/// The directions a storm drifts in, a hundredth of a tile per unit of speed, sixteen points
/// of the compass (ModernUO picks any angle; integers keep every platform alike).
const HEADINGS: [(i32, i32); 16] = [
    (100, 0),
    (92, 38),
    (70, 70),
    (38, 92),
    (0, 100),
    (-38, 92),
    (-70, 70),
    (-92, 38),
    (-100, 0),
    (-92, -38),
    (-70, -70),
    (-38, -92),
    (0, -100),
    (38, -92),
    (70, -70),
    (92, -38),
];

/// The weather a player standing on `pos` of `facet` is under at `tick`, if any. Dungeons are
/// dry; where fronts overlap, the fixed fronts come first, then the storms in order.
///
/// Off `britannia` only the island has a sky, facet 0: storms cross it, but the fixed fronts and
/// the dungeons are places of Britannia's, and the first floor is a cavern.
pub(crate) fn at(tick: u64, facet: Facet, pos: Point3D, britannia: bool) -> Option<Weather> {
    let dungeon =
        || regions::at(facet, pos).is_some_and(|region| region.kind == RegionKind::Dungeon);
    let open = match facet {
        Facet::Felucca => !britannia || !dungeon(),
        Facet::Trammel => britannia && !dungeon(),
        _ => false,
    };
    if !open {
        return None;
    }
    let step = tick / STAGE_TICKS;
    let (x, y) = (pos.x, pos.y);
    for (index, front) in (0u64..).zip(&FIXED) {
        if britannia && front.area.iter().any(|area| area.contains(x, y)) {
            let dice = Dice::new(facet, index, step);
            if let Some(weather) = dice.weather(
                front.temperature,
                front.chance_of_precipitation,
                front.chance_of_extreme_temperature,
            ) {
                return Some(weather);
            }
        }
    }
    for storm in 0..STORMS {
        let dice = Dice::new(facet, FIXED.len() as u64 + storm, step);
        let (sx, sy) = dice.storm_corner();
        let (x, y) = (i32::from(x), i32::from(y));
        if x < sx || y < sy || x >= sx + STORM_SIZE || y >= sy + STORM_SIZE {
            continue;
        }
        if let Some(weather) = dice.weather(
            STORM_TEMPERATURE,
            STORM_CHANCE_OF_PRECIPITATION,
            STORM_CHANCE_OF_EXTREME_TEMPERATURE,
        ) {
            return Some(weather);
        }
    }
    None
}

/// One front's draws for the cycle that holds a step (a [`STAGE_TICKS`] count).
struct Dice {
    /// The front's own seed, the same for every cycle.
    front: u64,
    cycle: u64,
    stage: u64,
}

impl Dice {
    fn new(facet: Facet, index: u64, step: u64) -> Self {
        let front = splitmix64((u64::from(facet.id()) << 32) | index);
        // Fronts do not turn their stages together, as ModernUO's timers start at random.
        let step = step + front % STAGES;
        Self {
            front,
            cycle: step / STAGES,
            stage: step % STAGES,
        }
    }

    /// The `n`th draw of this cycle.
    fn draw(&self, n: u64) -> u64 {
        splitmix64(self.front ^ splitmix64(self.cycle.wrapping_mul(64).wrapping_add(n)))
    }

    /// The front's weather at this stage, if it brings any this cycle (ModernUO
    /// `Weather.OnTick`).
    fn weather(&self, temperature: i8, precipitation: u64, extreme: u64) -> Option<Weather> {
        if self.draw(0) % 100 >= precipitation {
            return None;
        }
        let temperature = if self.draw(1) % 100 < extreme {
            temperature.saturating_neg()
        } else {
            temperature
        };
        let stage = self.stage as i64;
        let density = if stage < 15 {
            stage * 5
        } else {
            (150 - stage * 5).clamp(10, 70)
        };
        let kind = if density == 0 {
            NO_WEATHER
        } else if temperature > 0 {
            0
        } else {
            2
        };
        Some(Weather {
            kind,
            density: u8::try_from(density).unwrap_or(0),
            temperature: temperature.cast_unsigned(),
        })
    }

    /// Where the storm's top-left corner is at this stage: placed anywhere in bounds when its
    /// cycle starts, then drifting [`STORM_SPEED`] tiles a stage, turning when it would leave
    /// the bounds (ModernUO `Reposition` and `MoveForward`, without its check that storms do not
    /// overlap).
    fn storm_corner(&self) -> (i32, i32) {
        let room = |side: i32| u64::try_from(side - STORM_SIZE).unwrap_or(1);
        let mut x = i32::try_from(self.draw(2) % room(STORM_BOUNDS.0)).unwrap_or(0);
        let mut y = i32::try_from(self.draw(3) % room(STORM_BOUNDS.1)).unwrap_or(0);
        let mut heading = self.draw(4);
        for stage in 1..=self.stage {
            for turn in 0..5 {
                let (dx, dy) = HEADINGS[(heading % 16) as usize];
                let (nx, ny) = (x + STORM_SPEED * dx / 100, y + STORM_SPEED * dy / 100);
                if nx >= 0
                    && ny >= 0
                    && nx + STORM_SIZE <= STORM_BOUNDS.0
                    && ny + STORM_SIZE <= STORM_BOUNDS.1
                {
                    (x, y) = (nx, ny);
                    break;
                }
                heading = self.draw(5 + stage * 5 + turn);
            }
        }
        (x, y)
    }
}

const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl ShardState {
    /// Every [`STAGE_TICKS`], sends each player the weather it stands under, as
    /// ModernUO's fronts do each stage, and tells one that walked out from under its front to
    /// stop (RFC-0024 §3).
    pub(crate) async fn run_weather(&mut self) {
        if self.tick < self.next_weather_check {
            return;
        }
        self.next_weather_check = self.tick.saturating_add(STAGE_TICKS);
        if !self.config.sky.weather {
            return;
        }
        let players: Vec<(SessionId, Serial)> = self
            .session_to_serial
            .iter()
            .map(|(&session, &serial)| (session, serial))
            .collect();
        for (session, serial) in players {
            if let Ok(snapshot) = self.world.mobile_snapshot(serial) {
                self.send_weather(session, &snapshot).await;
            }
        }
    }

    /// Sends `session` the `0x65` weather `snapshot` stands under, or a stop when it stands
    /// under none and its client last got some.
    pub(crate) async fn send_weather(&mut self, session: SessionId, snapshot: &MobileSnapshot) {
        let now = if self.config.sky.weather {
            at(self.tick, snapshot.facet, snapshot.pos, self.is_britannia())
        } else {
            None
        };
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        let before = std::mem::replace(&mut state.weather, now);
        let packet = match (now, before) {
            (Some(w), _) => ServerPacket::SetWeather {
                kind: w.kind,
                density: w.density,
                temperature: w.temperature,
            },
            (None, Some(w)) if w.kind != NO_WEATHER => ServerPacket::SetWeather {
                kind: STOP_WEATHER,
                density: 0,
                temperature: 0,
            },
            (None, _) => return,
        };
        self.send_packet(session, packet).await;
    }

    /// Sends `session` the `0x6D` music of the region `snapshot` stands in, when it differs
    /// from the last music its client got (ModernUO `Region.OnRegionChange`). Walking out of a
    /// region with music into one without lets the tune play out.
    pub(crate) async fn send_music(&mut self, session: SessionId, snapshot: &MobileSnapshot) {
        let music = self
            .region(snapshot.facet, snapshot.pos)
            .and_then(|region| region.music);
        let Some(state) = self.sessions.get_mut(&session) else {
            return;
        };
        if state.music == music {
            return;
        }
        state.music = music;
        if let Some(music) = music {
            self.send_packet(session, ServerPacket::PlayMusic { music })
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICE_ISLAND: Point3D = Point3D::new(4000, 300, 0);

    /// Every step of a few days of weather on `pos`.
    fn days(facet: Facet, pos: Point3D) -> Vec<Option<Weather>> {
        (0..STAGES * 50)
            .map(|step| at(step * STAGE_TICKS, facet, pos, true))
            .collect()
    }

    /// Rafdonia lies on facet 0 and the first floor on facet 1 (RFC-0045 §5).
    #[test]
    fn off_britannia_storms_cross_the_island_only() {
        let rains = |facet, pos| {
            (0..STAGES * 200).any(|step| at(step * STAGE_TICKS, facet, pos, false).is_some())
        };
        let plaza = Point3D::new(3584, 2048, 0);
        assert!(rains(Facet::Felucca, plaza));
        assert!(!rains(Facet::Trammel, Point3D::new(1300, 1100, 0)));
        // Ice Island always has a front of its own, so a dry step there is a step without it.
        let dry = |step| at(step * STAGE_TICKS, Facet::Felucca, ICE_ISLAND, false).is_none();
        assert!((0..STAGES * 50).any(dry));
    }

    #[test]
    fn the_ice_island_snows_and_thickens_then_thins() {
        let seen = days(Facet::Felucca, ICE_ISLAND);
        assert!(seen.iter().all(Option::is_some), "it always brings weather");
        assert!(
            seen.iter()
                .flatten()
                .any(|w| w.kind == 2 && w.temperature == (-15i8).cast_unsigned()),
            "snow at -15"
        );
        let densities: Vec<u8> = seen.iter().flatten().map(|w| w.density).collect();
        assert!(densities.contains(&70) && densities.contains(&0));
        assert!(densities.iter().all(|&d| d <= 70));
        // A cycle: 0, 5 .. 70, 70 .. 10.
        let zero = densities.iter().position(|&d| d == 0).unwrap_or(0);
        assert_eq!(&densities[zero..zero + 3], &[0, 5, 10]);
        assert_eq!(seen[zero].map(|w| w.kind), Some(NO_WEATHER), "no drops yet");
    }

    #[test]
    fn weather_holds_still_within_a_stage_and_is_the_same_every_run() {
        let a = at(STAGE_TICKS * 7, Facet::Felucca, ICE_ISLAND, true);
        let b = at(
            STAGE_TICKS * 7 + STAGE_TICKS - 1,
            Facet::Felucca,
            ICE_ISLAND,
            true,
        );
        assert_eq!(a, b);
        assert_eq!(
            days(Facet::Trammel, Point3D::new(1000, 2000, 0)),
            days(Facet::Trammel, Point3D::new(1000, 2000, 0))
        );
    }

    #[test]
    fn storms_rain_somewhere_and_not_in_dungeons_or_other_facets() {
        // Some tile of the open land sees a storm within a few days.
        let rained = (0..20u16).any(|i| {
            days(
                Facet::Felucca,
                Point3D::new(300 + i * 200, 400 + i * 150, 0),
            )
            .iter()
            .flatten()
            .any(|w| w.kind == 0 && w.density > 0)
        });
        assert!(rained);
        // Despise is a dungeon.
        assert!(
            days(Facet::Felucca, Point3D::new(5500, 600, 0))
                .iter()
                .all(Option::is_none)
        );
        assert!(
            days(Facet::Ilshenar, Point3D::new(1000, 1000, 0))
                .iter()
                .all(Option::is_none)
        );
    }

    #[test]
    fn a_storm_drifts_within_its_bounds() {
        for storm in 0..STORMS {
            for step in 0..STAGES * 4 {
                let dice = Dice::new(Facet::Felucca, 3 + storm, step);
                let (x, y) = dice.storm_corner();
                assert!(x >= 0 && y >= 0);
                assert!(x + STORM_SIZE <= STORM_BOUNDS.0 && y + STORM_SIZE <= STORM_BOUNDS.1);
            }
        }
    }
}
