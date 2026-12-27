//! Bridge planning: where each deck crosses the water, decided once when the generator is
//! built.
//!
//! The chart says where each bridge and each gate is ([`super::chart`]). A deck is searched along
//! straight lanes from there. Every lane of a deck must read, in order, the land it leaves, then
//! only water (or wall, for gates), then the land it reaches, so a deck never touches a third
//! district and always lands on both ends. When the lanes through the place on the chart do not
//! fit, the deck is tried a little further along the water.

use crate::error::DataError;

use super::chart::{Along, Side};
use super::core::SIDE;
use super::{Bridge, RafdoniaTerrain, Zone};

/// Lanes of a gate deck.
const GATE_DECK: i32 = 5;
/// How far a deck may move from its place on the chart.
const MAX_SHIFT: i32 = 24;
/// Longest stretch of water (and wall) one deck spans: the rivers are wide.
const MAX_SPAN: i32 = 170;
/// Tiles of wild ground a gate deck reaches out over before the wall.
const GATE_APRON: i32 = 3;

/// One crossing to search for.
struct Crossing {
    /// Island-local tile the search starts from.
    anchor: (i32, i32),
    /// The deck runs along x (`true`) or y.
    along_x: bool,
    /// `+1` or `-1`: the direction along the axis from the land left to the land reached.
    dir: i32,
    /// Lanes of the deck.
    width: i32,
    /// The land the deck leaves.
    from: Zone,
    /// The district it reaches.
    to: u8,
    /// Extra deck over the land left.
    apron: i32,
}

/// A solved crossing: island-local tile rectangle (inclusive).
struct Deck {
    west: i32,
    north: i32,
    east: i32,
    south: i32,
}

/// Water, or the wall a gate goes through.
fn crossable(zone: Zone) -> bool {
    matches!(zone, Zone::Canal | Zone::Wall)
}

impl Crossing {
    fn point(&self, t: i32, lane: i32) -> (i32, i32) {
        if self.along_x {
            (self.anchor.0 + self.dir * t, self.anchor.1 + lane)
        } else {
            (self.anchor.0 + lane, self.anchor.1 + self.dir * t)
        }
    }

    fn solve(&self, terrain: &RafdoniaTerrain) -> Option<Deck> {
        for k in 0..=MAX_SHIFT {
            for shift in [k, -k] {
                if let Some(deck) = self.try_shift(terrain, shift) {
                    return Some(deck);
                }
                if k == 0 {
                    break;
                }
            }
        }
        None
    }

    fn try_shift(&self, terrain: &RafdoniaTerrain, shift: i32) -> Option<Deck> {
        let first = shift - self.width / 2;
        let lanes = first..first + self.width;
        let (mut start, mut end) = (i32::MAX, i32::MIN);
        for lane in lanes.clone() {
            let label = |t: i32| {
                let (x, y) = self.point(t, lane);
                terrain.base_zone(x, y)
            };
            // Walk from the anchor to the water.
            let mut t = 0;
            let here = label(0);
            if here == self.from {
                while label(t) == self.from {
                    t += 1;
                    if t > MAX_SPAN {
                        return None;
                    }
                }
            } else if here == Zone::District(self.to) {
                while label(t) == here {
                    t -= 1;
                    if t < -MAX_SPAN {
                        return None;
                    }
                }
            }
            if !crossable(label(t)) {
                return None;
            }
            let mut left = t;
            while crossable(label(left)) {
                left -= 1;
                if t - left > MAX_SPAN {
                    return None;
                }
            }
            if label(left) != self.from {
                return None;
            }
            let mut right = t;
            while crossable(label(right)) {
                right += 1;
                if right - left > MAX_SPAN {
                    return None;
                }
            }
            if label(right) != Zone::District(self.to) {
                return None;
            }
            start = start.min(left - self.apron);
            end = end.max(right);
        }
        // Every lane, over the whole deck: land left, water, land reached.
        for lane in lanes.clone() {
            let mut phase = 0;
            for t in start..=end {
                let (x, y) = self.point(t, lane);
                let zone = terrain.base_zone(x, y);
                phase = match (phase, zone) {
                    (0, z) if z == self.from => 0,
                    (0 | 1, z) if crossable(z) && t > start => 1,
                    (1 | 2, Zone::District(d)) if d == self.to => 2,
                    _ => return None,
                };
            }
            if phase != 2 {
                return None;
            }
        }
        let (a, b) = (
            self.point(start, lanes.start),
            self.point(end, lanes.end - 1),
        );
        Some(Deck {
            west: a.0.min(b.0),
            north: a.1.min(b.1),
            east: a.0.max(b.0),
            south: a.1.max(b.1),
        })
    }
}

/// Plans every bridge of `terrain`: those of the chart between two districts, then its four
/// gates (north, east, south, west).
///
/// # Errors
/// A bridge or a gate does not fit where the chart puts it, or the bridges leave a district
/// unreachable from the plaza.
pub(super) fn plan(terrain: &RafdoniaTerrain) -> Result<Vec<Bridge>, DataError> {
    let core = terrain.core_origin();
    let place = |(x, y): (i32, i32)| (core.0 + x, core.1 + y);
    let chart = terrain.core.chart();
    let districts = chart.bridges.iter().map(|it| {
        let crossing = Crossing {
            anchor: place(it.at),
            along_x: it.along == Along::X,
            dir: 1,
            width: it.lanes,
            from: Zone::District(it.from),
            to: it.to,
            apron: 0,
        };
        (Some(it.from), crossing)
    });
    let gates = chart.gates.iter().map(|it| {
        let (at, along_x, dir) = match it.side {
            Side::North => ((it.at, 0), false, 1),
            Side::East => ((SIDE - 1, it.at), true, -1),
            Side::South => ((it.at, SIDE - 1), false, -1),
            Side::West => ((0, it.at), true, 1),
        };
        let crossing = Crossing {
            anchor: place(at),
            along_x,
            dir,
            width: GATE_DECK,
            from: Zone::Wild,
            to: it.to,
            apron: GATE_APRON,
        };
        (None, crossing)
    });
    let mut bridges = Vec::new();
    for (from, crossing) in districts.chain(gates) {
        let deck = crossing.solve(terrain).ok_or_else(|| {
            let (x, y) = crossing.anchor;
            DataError::Malformed {
                what: format!(
                    "no deck fits from {:?} to district {} at core ({}, {})",
                    crossing.from,
                    crossing.to,
                    x - core.0,
                    y - core.1
                ),
            }
        })?;
        bridges.push(terrain.bridge(from, crossing.to, &deck));
    }
    check_connected(&bridges)?;
    Ok(bridges)
}

/// Every district is reachable from the plaza district over district bridges.
fn check_connected(bridges: &[Bridge]) -> Result<(), DataError> {
    let mut reached = [false; super::DISTRICT_COUNT + 1];
    reached[usize::from(super::PLAZA_DISTRICT)] = true;
    let mut grew = true;
    while grew {
        grew = false;
        for bridge in bridges {
            let Some(from) = bridge.from else { continue };
            let (a, b) = (usize::from(from), usize::from(bridge.to));
            if reached[a] != reached[b] {
                reached[a] = true;
                reached[b] = true;
                grew = true;
            }
        }
    }
    match (1..=super::DISTRICT_COUNT).find(|&d| !reached[d]) {
        None => Ok(()),
        Some(d) => Err(DataError::Malformed {
            what: format!("Rafdonia: district {d} has no bridge to the plaza"),
        }),
    }
}

impl RafdoniaTerrain {
    fn bridge(&self, from: Option<u8>, to: u8, deck: &Deck) -> Bridge {
        let (ox, oy) = self.origin;
        let at = |v: i32, o: i32| (v + o) as u16;
        Bridge {
            from,
            to,
            west: at(deck.west, ox),
            north: at(deck.north, oy),
            east: at(deck.east, ox),
            south: at(deck.south, oy),
        }
    }
}
