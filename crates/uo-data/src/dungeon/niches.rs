//! What widens a tunnel here and there (RFC-0040 §6): niches in its walls, some with something in
//! them. A niche is floor beside the tunnel's own, at its height, and never in its way; it keeps
//! clear of every other room and tunnel, so it opens no way round.

use std::collections::BTreeMap;

use uo_types::TileRect;

use super::carving::{CarvedRect, RampAxis, RectKind, sample_floor};
use super::heights::Tile;
use crate::procgen::hash;

const SALT_NICHE: u64 = 0xA409_3822_299F_31D0;
/// Tunnels shorter than this have none.
const LEAST_LENGTH: u16 = 24;
/// Niches keep this far from the ends of their stretch of tunnel.
const FROM_THE_END: u16 = 8;
/// Clear rock between a niche and anything else.
const APART: u16 = 3;

/// What lies in a niche: stalagmites, a fallen explorer's bones, mushrooms, a barrel.
const FINDS: [u16; 10] = [
    0x08E0, 0x08E1, 0x08E4, 0x08E7, 0x0ECA, 0x0ECD, 0x0D0C, 0x0D0F, 0x0D11, 0x0FAE,
];

/// The niches of a floor: the height of each tile, and what lies on some.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Niches {
    pub(super) floor: BTreeMap<Tile, i8>,
    pub(super) finds: BTreeMap<Tile, u16>,
    /// The area each takes up, after which of the floor's rects it widens.
    pub(super) areas: Vec<(usize, TileRect)>,
}

/// Whether `(x, y)` lies outside `rect` and shares a side with it.
const fn beside(rect: &CarvedRect, (x, y): Tile) -> bool {
    let (above, below) = (y + 1 == rect.y0, y == rect.y1 + 1);
    let (before, past) = (x + 1 == rect.x0, x == rect.x1 + 1);
    let (across, along) = (x >= rect.x0 && x <= rect.x1, y >= rect.y0 && y <= rect.y1);
    (above || below) && across || (before || past) && along
}

/// Digs niches along every wide, dry tunnel of `rects`.
pub(super) fn dig(
    rects: &[CarvedRect],
    levelled: &BTreeMap<Tile, i8>,
    (width, height): (u16, u16),
    seed: u64,
) -> Niches {
    let mut niches = Niches::default();
    for (nth, rect) in rects.iter().enumerate() {
        let (w, h) = (rect.x1 - rect.x0 + 1, rect.y1 - rect.y0 + 1);
        if rect.kind != RectKind::CorridorFloor || rect.is_narrow || w.max(h) < LEAST_LENGTH {
            continue;
        }
        let along_x = w > h;
        debug_assert!(
            rect.axis == RampAxis::Flat || (rect.axis == RampAxis::Horizontal) == along_x
        );
        let (start, end) = if along_x {
            (rect.x0, rect.x1)
        } else {
            (rect.y0, rect.y1)
        };
        let mut at = start + FROM_THE_END;
        for turn in 0.. {
            let roll = hash(seed, SALT_NICHE, nth as u64, turn);
            at += (roll % 11) as u16;
            if at + FROM_THE_END > end {
                break;
            }
            // One in five is a cave the tunnel runs through.
            let cave = (roll >> 40).is_multiple_of(5);
            let radius = if cave {
                6 + (roll >> 8) as u16 % 6
            } else {
                2 + (roll >> 8) as u16 % 3
            };
            let low = (roll >> 16) & 1 == 0;
            // On the edge of the tunnel, so that half of it or more bites into the rock.
            let middle = match (along_x, low) {
                (true, true) => (at, rect.y0),
                (true, false) => (at, rect.y1),
                (false, true) => (rect.x0, at),
                (false, false) => (rect.x1, at),
            };
            at += if cave { 16 } else { 9 };
            let clear = radius + APART;
            let inside = middle.0 > clear
                && middle.1 > clear
                && middle.0 + clear + 1 < width
                && middle.1 + clear + 1 < height;
            let near = |(other, it): (usize, &CarvedRect)| {
                other != nth
                    && it.overlaps(
                        middle.0 - clear,
                        middle.1 - clear,
                        middle.0 + clear,
                        middle.1 + clear,
                    )
            };
            if !inside || rects.iter().enumerate().any(near) {
                continue;
            }
            niches.areas.push((
                nth,
                TileRect::new(
                    middle.0 - radius,
                    middle.1 - radius,
                    middle.0 + radius,
                    middle.1 + radius,
                ),
            ));
            let reach = radius * radius + radius;
            let mut dug = BTreeMap::new();
            for y in middle.1 - radius..=middle.1 + radius {
                for x in middle.0 - radius..=middle.0 + radius {
                    let (dx, dy) = (x.abs_diff(middle.0), y.abs_diff(middle.1));
                    // A cave's wall is ragged.
                    let ragged = if cave {
                        let bite = hash(seed, SALT_NICHE ^ 1, u64::from(x / 3), u64::from(y / 3));
                        (bite % u64::from(radius * 3)) as u16
                    } else {
                        0
                    };
                    if dx * dx + dy * dy + ragged > reach || rect.contains(x, y) {
                        continue;
                    }
                    // As high as the tunnel beside it.
                    let near = (x.clamp(rect.x0, rect.x1), y.clamp(rect.y0, rect.y1));
                    if let Some(cell) = sample_floor(rects, levelled, near.0, near.1) {
                        dug.insert((x, y), cell.z);
                    }
                }
            }
            // Leave out what its ragged wall cut off.
            let mut next: Vec<Tile> = dug.keys().copied().filter(|&at| beside(rect, at)).collect();
            while let Some((x, y)) = next.pop() {
                if let Some(z) = dug.remove(&(x, y)) {
                    niches.floor.insert((x, y), z);
                    next.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
                }
            }
            if (roll >> 24) % 100 < 55 || cave {
                let into = |edge: u16| if low { edge - 1 } else { edge + 1 };
                let find = if along_x {
                    (middle.0, into(middle.1))
                } else {
                    (into(middle.0), middle.1)
                };
                let look = (roll >> 32) % FINDS.len() as u64;
                niches.finds.insert(find, FINDS[look as usize]);
            }
        }
    }
    niches
}
