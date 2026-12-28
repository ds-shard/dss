//! Weather (RFC-0024 §3): rain and snow over the island.
//!
//! It comes with storms that drift across facet 0, as ModernUO's `Weather` has them. Each runs a
//! cycle of [`STAGES`] stages of [`STAGE_TICKS`] ticks: it thickens for fifteen stages, then
//! thins out. Where ModernUO draws dice, a storm here hashes its index, its facet and the cycle,
//! so the weather is a function of the tick: nothing is saved or logged, and a replay sees the
//! same rain (RFC-0008 §1).

use uo_types::{Facet, Point3D};

use uo_ecsr::{EcsrWorld, Enclosure, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::Serial;

use crate::state::ShardState;

/// Ticks a storm stays on one stage: thirty seconds at 20 ticks a second (ModernUO's weather
/// timer).
pub(crate) const STAGE_TICKS: u64 = 600;
/// Stages in a storm's cycle (ModernUO `m_Stage %= 30`).
const STAGES: u64 = 30;
/// The kind `0x65` sends for a storm with no drops yet: the client draws nothing.
pub(crate) const NO_WEATHER: u8 = 0xFE;
/// The kind that tells the client to stop its weather.
pub(crate) const STOP_WEATHER: u8 = 0xFF;

/// What `0x65` sends a player under a storm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Weather {
    /// `0` rain, `2` snow, [`NO_WEATHER`] none yet.
    pub(crate) kind: u8,
    /// Drops or flakes, `0` to `70`.
    pub(crate) density: u8,
    /// The temperature, as a signed byte.
    pub(crate) temperature: u8,
}

/// How many storms drift (ModernUO's fifteen `AddDynamicWeather`).
const STORMS: u64 = 15;
/// A storm's side, in tiles.
const STORM_SIZE: i32 = 400;
/// Tiles a storm drifts each stage.
const STORM_SPEED: i32 = 8;
/// The storms stay within `(0, 0)` to here.
const STORM_BOUNDS: (i32, i32) = (5120, 4096);
const STORM_TEMPERATURE: i8 = 15;
/// How many cycles in a hundred turn the temperature over: rain becomes snow.
const STORM_CHANCE_OF_SNOW: u64 = 5;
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

/// The weather a player standing on `pos` of `facet` is under at `tick`, if any. Only the island
/// has a sky, facet 0: the Labyrinth's floors are dry. Where storms overlap, the first counts.
pub(crate) fn at(tick: u64, facet: Facet, pos: Point3D) -> Option<Weather> {
    if facet != Facet::Felucca {
        return None;
    }
    let (x, y) = (i32::from(pos.x), i32::from(pos.y));
    (0..STORMS)
        .map(|storm| Dice::new(facet, storm, tick / STAGE_TICKS))
        .find(|dice| {
            let (sx, sy) = dice.storm_corner();
            (sx..sx + STORM_SIZE).contains(&x) && (sy..sy + STORM_SIZE).contains(&y)
        })
        .map(|dice| dice.weather())
}

/// Effective weather felt at `pos` on `facet` at `tick`, taking BIM-lite [`Enclosure`] into
/// account: intact `Indoor` rooms keep storms out, `SemiOpen` rooms (porches or breached rooms)
/// let reduced rain/cold in, and `Outdoor` cells or open ground feel the full storm.
pub(crate) fn effective_at(
    world: &EcsrWorld,
    tick: u64,
    facet: Facet,
    pos: Point3D,
) -> Option<Weather> {
    let raw = at(tick, facet, pos)?;
    match world.structure_cell_at(facet, pos) {
        Some((_, cell)) => match cell.cell.enclosure {
            Enclosure::Indoor => None,
            Enclosure::SemiOpen => Some(Weather {
                density: if raw.density == 0 {
                    0
                } else {
                    (raw.density / 2).max(1)
                },
                ..raw
            }),
            Enclosure::Outdoor => Some(raw),
        },
        None => Some(raw),
    }
}

/// One storm's draws for the cycle that holds a step (a [`STAGE_TICKS`] count).
struct Dice {
    /// The storm's own seed, the same for every cycle.
    storm: u64,
    cycle: u64,
    stage: u64,
}

impl Dice {
    fn new(facet: Facet, index: u64, step: u64) -> Self {
        let storm = splitmix64((u64::from(facet.id()) << 32) | index);
        // Storms do not turn their stages together, as ModernUO's timers start at random.
        let step = step + storm % STAGES;
        Self {
            storm,
            cycle: step / STAGES,
            stage: step % STAGES,
        }
    }

    /// The `n`th draw of this cycle.
    fn draw(&self, n: u64) -> u64 {
        splitmix64(self.storm ^ splitmix64(self.cycle.wrapping_mul(64).wrapping_add(n)))
    }

    /// The storm's weather at this stage (ModernUO `Weather.OnTick`).
    fn weather(&self) -> Weather {
        let temperature = if self.draw(1) % 100 < STORM_CHANCE_OF_SNOW {
            STORM_TEMPERATURE.saturating_neg()
        } else {
            STORM_TEMPERATURE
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
        Weather {
            kind,
            density: u8::try_from(density).unwrap_or(0),
            temperature: temperature.cast_unsigned(),
        }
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
    /// ModernUO's do each stage, and tells one that walked out from under its storm to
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
            effective_at(&self.world, self.tick, snapshot.facet, snapshot.pos)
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAZA: Point3D = Point3D::new(3579, 2060, 0);

    /// Every stage of two hundred cycles of weather on `pos`.
    fn seen(facet: Facet, pos: Point3D) -> Vec<Option<Weather>> {
        (0..STAGES * 200)
            .map(|step| at(step * STAGE_TICKS, facet, pos))
            .collect()
    }

    /// Rafdonia lies on facet 0 and the Labyrinth's floors on the next ones (RFC-0045 §5).
    #[test]
    fn storms_cross_the_island_only() {
        let over_the_plaza = seen(Facet::Felucca, PLAZA);
        let mut falls = over_the_plaza.iter().flatten().filter(|w| w.density > 0);
        assert!(falls.any(|w| w.kind == 0), "it rains there");
        assert!(over_the_plaza.contains(&None), "but not always");
        for floor in [Facet::Trammel, Facet::Ilshenar] {
            assert!(seen(floor, PLAZA).iter().all(Option::is_none), "{floor:?}");
        }
    }

    #[test]
    fn a_storm_thickens_then_thins() {
        let storm = |stage| {
            let dice = Dice {
                storm: 7,
                cycle: 3,
                stage,
            };
            dice.weather()
        };
        assert_eq!(storm(0).kind, NO_WEATHER, "no drops yet");
        let densities: Vec<u8> = (0..STAGES).map(|stage| storm(stage).density).collect();
        assert_eq!(densities[..3], [0, 5, 10]);
        assert_eq!(densities[14..17], [70, 70, 70]);
        assert_eq!(densities[27..], [15, 10, 10]);
        let mut falling = (1..STAGES).map(storm);
        assert!(falling.all(|w| (w.kind == 0) == (w.temperature == 15)));
    }

    #[test]
    fn weather_holds_still_within_a_stage() {
        for step in 0..STAGES * 50 {
            let starts = step * STAGE_TICKS;
            let ends = starts + STAGE_TICKS - 1;
            assert_eq!(
                at(starts, Facet::Felucca, PLAZA),
                at(ends, Facet::Felucca, PLAZA)
            );
        }
    }

    #[test]
    fn a_storm_drifts_within_its_bounds() {
        for storm in 0..STORMS {
            for step in 0..STAGES * 4 {
                let dice = Dice::new(Facet::Felucca, storm, step);
                let (x, y) = dice.storm_corner();
                assert!(x >= 0 && y >= 0);
                assert!(x + STORM_SIZE <= STORM_BOUNDS.0 && y + STORM_SIZE <= STORM_BOUNDS.1);
            }
        }
    }
}
