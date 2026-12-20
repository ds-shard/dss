//! Bridge planning: where each deck crosses the water, decided once when the generator is
//! built.
//!
//! A crossing is searched along straight lanes from an anchor (the middle of two district
//! seeds, or the middle of one side of the wall for a gate). Every lane of a deck must read,
//! in order, the land it leaves, then only water (or wall, for gates), then the land it
//! reaches, so a deck never touches a third district and always lands on both ends. When the
//! lanes through the anchor do not fit, the deck is tried further along the water.

use crate::error::DataError;

use super::core::SIDE;
use super::{Bridge, RafdoniaTerrain, Zone};

/// Lanes of a deck between two districts.
const DISTRICT_DECK: i32 = 3;
/// Lanes of a gate deck.
const GATE_DECK: i32 = 5;
/// How far along the water a district bridge may move from the middle of its seeds.
const DISTRICT_SHIFT: i32 = 60;
/// How far along the wall a gate may move from the middle of its side.
const GATE_SHIFT: i32 = 400;
/// Longest stretch of water (and wall) one deck spans.
const MAX_SPAN: i32 = 48;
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
    /// Largest lane shift tried, both ways.
    max_shift: i32,
    /// The land the deck leaves.
    from: Zone,
    /// The district it reaches, or `None` for any district (gates).
    to: Option<u8>,
    /// Extra deck over the land left.
    apron: i32,
}

/// A solved crossing: island-local tile rectangle (inclusive) and the district reached.
struct Deck {
    west: i32,
    north: i32,
    east: i32,
    south: i32,
    to: u8,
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
        for k in 0..=self.max_shift {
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
        let mut to = self.to;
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
            } else if matches!(here, Zone::District(d) if Some(d) == to) {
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
            let Zone::District(reached) = label(right) else {
                return None;
            };
            if to.is_some_and(|d| d != reached) {
                return None;
            }
            to = Some(reached);
            start = start.min(left - self.apron);
            end = end.max(right);
        }
        let to = to?;
        // Every lane, over the whole deck: land left, water, land reached.
        for lane in lanes.clone() {
            let mut phase = 0;
            for t in start..=end {
                let (x, y) = self.point(t, lane);
                let zone = terrain.base_zone(x, y);
                phase = match (phase, zone) {
                    (0, z) if z == self.from => 0,
                    (0 | 1, z) if crossable(z) && t > start => 1,
                    (1 | 2, Zone::District(d)) if d == to => 2,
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
            to,
        })
    }
}

/// Plans every bridge of `terrain`: one per pair of [`super::core::Core::bridge_pairs`]
/// whose crossing fits, then one gate through the middle stretch of each side of the wall.
///
/// # Errors
/// A gate finds no district to land on, or the bridges leave a district unreachable from
/// the plaza.
pub(super) fn plan(terrain: &RafdoniaTerrain) -> Result<Vec<Bridge>, DataError> {
    let core = terrain.core_origin();
    let mut bridges = Vec::new();
    for (a, b) in terrain.core.bridge_pairs() {
        let (sa, sb) = (terrain.core.seed_of(a), terrain.core.seed_of(b));
        let (dx, dy) = (sb.0 - sa.0, sb.1 - sa.1);
        let along_x = dx.abs() >= dy.abs();
        let crossing = Crossing {
            anchor: (core.0 + (sa.0 + sb.0) / 2, core.1 + (sa.1 + sb.1) / 2),
            along_x,
            dir: if along_x { dx.signum() } else { dy.signum() },
            width: DISTRICT_DECK,
            max_shift: DISTRICT_SHIFT,
            from: Zone::District(a),
            to: Some(b),
            apron: 0,
        };
        if let Some(deck) = crossing.solve(terrain) {
            bridges.push(terrain.bridge(Some(a), &deck));
        }
    }
    let middle = SIDE / 2;
    let gates = [
        ((middle, 0), false, 1),
        ((SIDE - 1, middle), true, -1),
        ((middle, SIDE - 1), false, -1),
        ((0, middle), true, 1),
    ];
    for ((x, y), along_x, dir) in gates {
        let crossing = Crossing {
            anchor: (core.0 + x, core.1 + y),
            along_x,
            dir,
            width: GATE_DECK,
            max_shift: GATE_SHIFT,
            from: Zone::Wild,
            to: None,
            apron: GATE_APRON,
        };
        let deck = crossing
            .solve(terrain)
            .ok_or_else(|| DataError::Malformed {
                what: format!(
                    "Rafdonia seed {:#x}: no gate fits on the wall side at core ({x}, {y})",
                    terrain.seed
                ),
            })?;
        bridges.push(terrain.bridge(None, &deck));
    }
    check_connected(terrain.seed, &bridges)?;
    Ok(bridges)
}

/// Every district is reachable from the plaza district over district bridges.
fn check_connected(seed: u64, bridges: &[Bridge]) -> Result<(), DataError> {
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
            what: format!("Rafdonia seed {seed:#x}: district {d} has no bridge to the plaza"),
        }),
    }
}

impl RafdoniaTerrain {
    fn bridge(&self, from: Option<u8>, deck: &Deck) -> Bridge {
        let (ox, oy) = self.origin;
        let at = |v: i32, o: i32| (v + o) as u16;
        Bridge {
            from,
            to: deck.to,
            west: at(deck.west, ox),
            north: at(deck.north, oy),
            east: at(deck.east, ox),
            south: at(deck.south, oy),
        }
    }
}
