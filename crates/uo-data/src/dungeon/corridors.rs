//! The tunnels of a floor: where each opening leaves its rooms, how it bends and climbs, and the
//! branches the grammar adds.

use std::collections::BTreeMap;
use std::ops::Range;

use super::carving::{CarvedRect, RampAxis, RectKind};
use super::manifest::{DungeonManifest, MAX_NARROW_WIDTH, OpeningSpec, SpaceSpec, TunnelState};
use super::synth::{ResolvedOpening, space_center};
use crate::physics::MAX_STEP_HEIGHT;
use crate::procgen::mix64;

/// Internal working record for a resolved opening during synthesis and fallback promotion.
pub(super) struct OpeningPlan<'a> {
    pub(super) spec: &'a OpeningSpec,
    pub(super) state: TunnelState,
    pub(super) forced_by_echo: bool,
    pub(super) bend_ratio_roll: u64,
    pub(super) offset_a: u64,
    pub(super) offset_b: u64,
}

impl OpeningPlan<'_> {
    pub(super) fn fallback_state(&self) -> Option<TunnelState> {
        if self.forced_by_echo || self.state != TunnelState::Collapsed {
            return None;
        }
        if self.spec.state_pool.contains(&TunnelState::Open) {
            Some(TunnelState::Open)
        } else if self.spec.state_pool.contains(&TunnelState::FloodedMiasma) {
            Some(TunnelState::FloodedMiasma)
        } else {
            None
        }
    }
}

/// Clamps `desired` inside `[lo, hi]` with margins for corridor width `w` when the span permits.
fn clamp_with_margin(desired: u16, lo: u16, hi: u16, width: u8) -> u16 {
    let half_before = u16::from(width / 2);
    let half_after = u16::from(width - 1 - width / 2);
    let span = hi.saturating_sub(lo).saturating_add(1);
    if span <= u16::from(width) {
        return lo + span / 2;
    }
    let m_lo = lo.saturating_add(half_before);
    let m_hi = hi.saturating_sub(half_after);
    desired.clamp(m_lo, m_hi)
}

/// Axis orientation of the doorway leaving space `a` toward space `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CorridorAxis {
    Horizontal,
    Vertical,
}

/// Picks facing doorway coordinates `(ax, ay)` on `a` and `(bx, by)` on `b`, slightly jittered
/// by `offset_a`/`offset_b` so re-seeded cycles reshape corridors while preserving anchor rooms.
fn pick_endpoints(
    a: &SpaceSpec,
    b: &SpaceSpec,
    width: u8,
    offset_a: u64,
    offset_b: u64,
) -> ((u16, u16), (u16, u16), CorridorAxis) {
    let a_x1 = a.x + a.width - 1;
    let a_y1 = a.y + a.height - 1;
    let b_x1 = b.x + b.width - 1;
    let b_y1 = b.y + b.height - 1;

    let jitter = |lo: u16, hi: u16, roll: u64| -> u16 {
        let half_before = u16::from(width / 2);
        let half_after = u16::from(width - 1 - width / 2);
        let span = hi.saturating_sub(lo).saturating_add(1);
        if span <= u16::from(width) {
            return lo + span / 2;
        }
        let m_lo = lo + half_before;
        let m_hi = hi - half_after;
        let usable = m_hi - m_lo + 1;
        // Stay within the middle half when wide enough for clean looking doorways.
        let pad = usable / 4;
        let sub_lo = m_lo + pad;
        let sub_hi = m_hi - pad;
        let sub_span = sub_hi - sub_lo + 1;
        sub_lo + (roll % u64::from(sub_span)) as u16
    };

    if a.x > b_x1 {
        // `a` is east of `b`.
        let ay = jitter(a.y, a_y1, offset_a);
        let by = jitter(b.y, b_y1, offset_b);
        ((a.x, ay), (b_x1, by), CorridorAxis::Horizontal)
    } else if b.x > a_x1 {
        // `a` is west of `b`.
        let ay = jitter(a.y, a_y1, offset_a);
        let by = jitter(b.y, b_y1, offset_b);
        ((a_x1, ay), (b.x, by), CorridorAxis::Horizontal)
    } else if a.y > b_y1 {
        // `a` is south of `b`.
        let ax = jitter(a.x, a_x1, offset_a);
        let bx = jitter(b.x, b_x1, offset_b);
        ((ax, a.y), (bx, b_y1), CorridorAxis::Vertical)
    } else if b.y > a_y1 {
        // `a` is north of `b`.
        let ax = jitter(a.x, a_x1, offset_a);
        let bx = jitter(b.x, b_x1, offset_b);
        ((ax, a_y1), (bx, b.y), CorridorAxis::Vertical)
    } else {
        // Overlapping spaces: connect their centers.
        let (acx, acy) = space_center(a);
        let (bcx, bcy) = space_center(b);
        (
            (
                clamp_with_margin(acx, a.x, a_x1, width),
                clamp_with_margin(acy, a.y, a_y1, width),
            ),
            (
                clamp_with_margin(bcx, b.x, b_x1, width),
                clamp_with_margin(bcy, b.y, b_y1, width),
            ),
            CorridorAxis::Horizontal,
        )
    }
}

/// Clamps `[start, end]` into `[min_bound, max_bound]` **before** expanding by
/// `half_before`/`half_after`, guaranteeing `lo <= hi` and staying within bounds even when a
/// space touches the map border.
fn clamp_span(
    start: u16,
    end: u16,
    min_bound: u16,
    max_bound: u16,
    half_before: u16,
    half_after: u16,
) -> (u16, u16) {
    let s = start.min(end).clamp(min_bound, max_bound);
    let e = start.max(end).clamp(min_bound, max_bound);
    (
        s.saturating_sub(half_before).max(min_bound),
        e.saturating_add(half_after).min(max_bound),
    )
}

/// Builds 1 to 3 axis-aligned [`CarvedRect`] segments forming a Z-shaped corridor from
/// `(ax, ay, z_a)` to `(bx, by, z_b)` with clear width `width`.
///
/// Leaving both doorways orthogonally and bending at a midpoint strictly inside the gap ensures
/// the perpendicular segment never scrapes along a room wall with a steep elevation cliff.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_z_corridor(
    ax: u16,
    ay: u16,
    z_a: i8,
    bx: u16,
    by: u16,
    z_b: i8,
    width: u8,
    kind: RectKind,
    axis: CorridorAxis,
    bend_ratio_roll: u64,
    floor_w: u16,
    floor_h: u16,
) -> Vec<CarvedRect> {
    let half_before = u16::from(width / 2);
    let half_after = u16::from(width - 1 - width / 2);
    let is_narrow = width <= MAX_NARROW_WIDTH;
    let max_x_bound = floor_w.saturating_sub(2);
    let max_y_bound = floor_h.saturating_sub(2);
    let min_bound = u16::from(floor_w > 2 && floor_h > 2);

    let make_h = |x_start: u16, x_end: u16, y_mid: u16, zs: i8, ze: i8| {
        let (x0, x1) = clamp_span(
            x_start,
            x_end,
            min_bound,
            max_x_bound,
            half_before,
            half_after,
        );
        let (y0, y1) = clamp_span(
            y_mid,
            y_mid,
            min_bound,
            max_y_bound,
            half_before,
            half_after,
        );
        CarvedRect {
            x0,
            x1,
            y0,
            y1,
            kind,
            axis: if x_start == x_end || zs == ze {
                RampAxis::Flat
            } else {
                RampAxis::Horizontal
            },
            ramp_start: x_start,
            ramp_end: x_end,
            z0: zs,
            z1: ze,
            is_narrow,
        }
    };

    let make_v = |y_start: u16, y_end: u16, x_mid: u16, zs: i8, ze: i8| {
        let (x0, x1) = clamp_span(
            x_mid,
            x_mid,
            min_bound,
            max_x_bound,
            half_before,
            half_after,
        );
        let (y0, y1) = clamp_span(
            y_start,
            y_end,
            min_bound,
            max_y_bound,
            half_before,
            half_after,
        );
        CarvedRect {
            x0,
            x1,
            y0,
            y1,
            kind,
            axis: if y_start == y_end || zs == ze {
                RampAxis::Flat
            } else {
                RampAxis::Vertical
            },
            ramp_start: y_start,
            ramp_end: y_end,
            z0: zs,
            z1: ze,
            is_narrow,
        }
    };

    let dx = i32::from(ax.abs_diff(bx));
    let dy = i32::from(ay.abs_diff(by));
    let total = dx + dy;

    if dx == 0 {
        return vec![make_v(ay, by, ax, z_a, z_b)];
    }
    if dy == 0 {
        return vec![make_h(ax, bx, ay, z_a, z_b)];
    }

    let long = if axis == CorridorAxis::Horizontal {
        dx
    } else {
        dy
    };
    if long >= LONG_TUNNEL {
        // The same walk along x or along y: `at` turns (along, across) into the segment.
        let (from, to, side_a, side_b) = match axis {
            CorridorAxis::Horizontal => (ax, bx, ay, by),
            CorridorAxis::Vertical => (ay, by, ax, bx),
        };
        let bends = bends((from, to), (side_a, side_b), bend_ratio_roll);
        let mut length = i32::from(from.abs_diff(to));
        length += side_steps(&bends, side_a);
        let z_after = |walked: i32| {
            (i32::from(z_a) + (i32::from(z_b) - i32::from(z_a)) * walked / length.max(1)) as i8
        };
        let (mut along, mut side, mut walked) = (from, side_a, 0);
        let mut segments = Vec::new();
        for (bend, next) in bends.into_iter().map(Some).chain([None]).map(|bend| {
            let (at, next) = bend.unwrap_or((to, side_b));
            (at, next)
        }) {
            let ahead = walked + i32::from(along.abs_diff(bend));
            let over = ahead + i32::from(side.abs_diff(next));
            let (z0, z1, z2) = (z_after(walked), z_after(ahead), z_after(over));
            match axis {
                CorridorAxis::Horizontal => {
                    segments.push(make_h(along, bend, side, z0, z1));
                    if side != next {
                        segments.push(make_v(side, next, bend, z1, z2));
                    }
                }
                CorridorAxis::Vertical => {
                    segments.push(make_v(along, bend, side, z0, z1));
                    if side != next {
                        segments.push(make_h(side, next, bend, z1, z2));
                    }
                }
            }
            (along, side, walked) = (bend, next, over);
        }
        return segments;
    }

    let lerp_z = |dist: i32| -> i8 {
        (i32::from(z_a) + ((i32::from(z_b) - i32::from(z_a)) * dist) / total) as i8
    };
    // Pick midpoint in the middle third of the gap so the turn stays well clear of both walls.
    let pick_mid = |s: u16, e: u16| -> u16 {
        let lo = s.min(e);
        let hi = s.max(e);
        let span = hi - lo;
        if span <= 2 {
            return lo + span / 2;
        }
        let pad = (span / 3).max(1);
        let sub_lo = lo + pad;
        let sub_hi = hi - pad;
        if sub_lo >= sub_hi {
            lo + span / 2
        } else {
            sub_lo + (bend_ratio_roll % u64::from(sub_hi - sub_lo + 1)) as u16
        }
    };

    match axis {
        CorridorAxis::Horizontal => {
            let mid_x = pick_mid(ax, bx);
            let d1 = i32::from(ax.abs_diff(mid_x));
            let d2 = dy;
            let z1 = lerp_z(d1);
            let z2 = lerp_z(d1 + d2);
            vec![
                make_h(ax, mid_x, ay, z_a, z1),
                make_v(ay, by, mid_x, z1, z2),
                make_h(mid_x, bx, by, z2, z_b),
            ]
        }
        CorridorAxis::Vertical => {
            let mid_y = pick_mid(ay, by);
            let d1 = i32::from(ay.abs_diff(mid_y));
            let d2 = dx;
            let z1 = lerp_z(d1);
            let z2 = lerp_z(d1 + d2);
            vec![
                make_v(ay, mid_y, ax, z_a, z1),
                make_h(ax, bx, mid_y, z1, z2),
                make_v(mid_y, by, bx, z2, z_b),
            ]
        }
    }
}

/// Tunnels at least this long, from door to door, bend more than once.
const LONG_TUNNEL: i32 = 90;
/// How far a long tunnel strays from the line between its doors, at most.
const STRAY: i32 = 22;

/// Where a long tunnel turns: how far along it goes, and which side it goes on from there. The
/// last bend leaves it in line with the door at its end.
fn bends((from, to): (u16, u16), (side_a, side_b): (u16, u16), roll: u64) -> Vec<(u16, u16)> {
    let (from, to) = (i32::from(from), i32::from(to));
    let (side_a, side_b) = (i32::from(side_a), i32::from(side_b));
    let mut roll = roll;
    let mut next = |sides: i32| {
        roll = mix64(roll.wrapping_add(0x9E37_79B9_7F4A_7C15));
        (roll % sides as u64) as i32
    };
    let count = 2 + next(4);
    let part = (to - from) / (count + 1);
    let jitter = part.abs() / 3;
    (1..=count)
        .map(|nth| {
            let along = from + part * nth + next(2 * jitter + 1) - jitter;
            let side = if nth == count {
                side_b
            } else {
                let straight = side_a + (side_b - side_a) * nth / count;
                (straight + next(2 * STRAY + 1) - STRAY).max(STRAY.min(side_a).min(side_b))
            };
            (along as u16, side as u16)
        })
        .collect()
}

/// Tiles a tunnel walks across its line over all its `bends`, from the side it starts on.
fn side_steps(bends: &[(u16, u16)], start: u16) -> i32 {
    let mut side = start;
    bends
        .iter()
        .map(|&(_, next)| i32::from(std::mem::replace(&mut side, next).abs_diff(next)))
        .sum()
}

/// Returns true if any segment overlaps a space other than `from_key` or `to_key`.
fn overlaps_other_space(
    segments: &[CarvedRect],
    spaces: &BTreeMap<String, SpaceSpec>,
    from_key: &str,
    to_key: &str,
) -> bool {
    for (name, space) in spaces {
        if name == from_key || name == to_key {
            continue;
        }
        let sx1 = space.x + space.width - 1;
        let sy1 = space.y + space.height - 1;
        if segments
            .iter()
            .any(|seg| seg.overlaps(space.x, space.y, sx1, sy1))
        {
            return true;
        }
    }
    false
}

/// Returns true if any segment overlaps **or is 4-adjacent to** an existing walkable carved rect
/// with a Z jump above `MAX_STEP_HEIGHT` across any shared or exiting tile boundary.
///
/// Checking every boundary tile pair (both non-overlapping 4-adjacent seams and the tiles stepping
/// out of an overlap rectangle from one rect into the other) matches `bfs_walkable` exactly,
/// including integer-division truncation on linear ramps.
pub(super) fn clashes_existing_elevation(segments: &[CarvedRect], existing: &[CarvedRect]) -> bool {
    let step_too_steep = |a: i8, b: i8| (i32::from(a) - i32::from(b)).abs() > MAX_STEP_HEIGHT;

    for seg in segments {
        for other in existing {
            if !other.kind.is_walkable() {
                continue;
            }

            // 1. Overlapping tiles: check interior differences AND steps exiting the overlap
            //    from `other` into `seg` (or `seg` into `other`).
            if seg.overlaps(other.x0, other.y0, other.x1, other.y1) {
                let ix0 = seg.x0.max(other.x0);
                let iy0 = seg.y0.max(other.y0);
                let ix1 = seg.x1.min(other.x1);
                let iy1 = seg.y1.min(other.y1);

                for cy in iy0..=iy1 {
                    for cx in ix0..=ix1 {
                        if step_too_steep(seg.z_at(cx, cy), other.z_at(cx, cy)) {
                            return true;
                        }
                    }
                    // West exit seam (ix0 - 1 <-> ix0)
                    if let Some(wx) = ix0.checked_sub(1) {
                        if seg.contains(wx, cy)
                            && step_too_steep(seg.z_at(wx, cy), other.z_at(ix0, cy))
                        {
                            return true;
                        }
                        if other.contains(wx, cy)
                            && step_too_steep(other.z_at(wx, cy), seg.z_at(ix0, cy))
                        {
                            return true;
                        }
                    }
                    // East exit seam (ix1 <-> ix1 + 1)
                    if let Some(ex) = ix1.checked_add(1) {
                        if seg.contains(ex, cy)
                            && step_too_steep(seg.z_at(ex, cy), other.z_at(ix1, cy))
                        {
                            return true;
                        }
                        if other.contains(ex, cy)
                            && step_too_steep(other.z_at(ex, cy), seg.z_at(ix1, cy))
                        {
                            return true;
                        }
                    }
                }
                for cx in ix0..=ix1 {
                    // North exit seam (iy0 - 1 <-> iy0)
                    if let Some(ny) = iy0.checked_sub(1) {
                        if seg.contains(cx, ny)
                            && step_too_steep(seg.z_at(cx, ny), other.z_at(cx, iy0))
                        {
                            return true;
                        }
                        if other.contains(cx, ny)
                            && step_too_steep(other.z_at(cx, ny), seg.z_at(cx, iy0))
                        {
                            return true;
                        }
                    }
                    // South exit seam (iy1 <-> iy1 + 1)
                    if let Some(sy) = iy1.checked_add(1) {
                        if seg.contains(cx, sy)
                            && step_too_steep(seg.z_at(cx, sy), other.z_at(cx, iy1))
                        {
                            return true;
                        }
                        if other.contains(cx, sy)
                            && step_too_steep(other.z_at(cx, sy), seg.z_at(cx, iy1))
                        {
                            return true;
                        }
                    }
                }
                continue;
            }

            // 2. Non-overlapping 4-adjacent horizontal seam (seg north or south of other).
            if seg.x0 <= other.x1 && seg.x1 >= other.x0 {
                let ix0 = seg.x0.max(other.x0);
                let ix1 = seg.x1.min(other.x1);
                let seam_y = if seg.y1.saturating_add(1) == other.y0 {
                    Some((seg.y1, other.y0))
                } else if other.y1.saturating_add(1) == seg.y0 {
                    Some((seg.y0, other.y1))
                } else {
                    None
                };
                if let Some((sy, oy)) = seam_y {
                    for cx in ix0..=ix1 {
                        if step_too_steep(seg.z_at(cx, sy), other.z_at(cx, oy)) {
                            return true;
                        }
                    }
                    continue;
                }
            }

            // 3. Non-overlapping 4-adjacent vertical seam (seg west or east of other).
            if seg.y0 <= other.y1 && seg.y1 >= other.y0 {
                let iy0 = seg.y0.max(other.y0);
                let iy1 = seg.y1.min(other.y1);
                let seam_x = if seg.x1.saturating_add(1) == other.x0 {
                    Some((seg.x1, other.x0))
                } else if other.x1.saturating_add(1) == seg.x0 {
                    Some((seg.x0, other.x1))
                } else {
                    None
                };
                if let Some((sx, ox)) = seam_x {
                    for cy in iy0..=iy1 {
                        if step_too_steep(seg.z_at(sx, cy), other.z_at(ox, cy)) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

/// Picks the longest straight segment bounds from a corridor's carved segments.
fn primary_segment_rect(segments: &[CarvedRect]) -> Option<(u16, u16, u16, u16)> {
    segments
        .iter()
        .max_by_key(|seg| {
            let w = u32::from(seg.x1 - seg.x0 + 1);
            let h = u32::from(seg.y1 - seg.y0 + 1);
            w.max(h)
        })
        .map(|seg| (seg.x0, seg.y0, seg.x1, seg.y1))
}

/// How many tiles of a collapsed tunnel's length fell in.
const FALL_DEPTH: u16 = 3;

/// Marks where each collapsed opening fell in: all across the longest stretch of its corridor, as
/// near to the middle as no other room or tunnel touches it, so that nobody walks around it.
/// Where one always does, in the middle.
fn fall_in(
    rects: &mut Vec<CarvedRect>,
    openings: &mut [ResolvedOpening],
    extras: &mut [Range<usize>],
) {
    let length = |rect: &CarvedRect| (rect.x1 - rect.x0).max(rect.y1 - rect.y0) + 1;
    for nth in 0..openings.len() {
        let own = openings[nth].rects.clone();
        if openings[nth].state != TunnelState::Collapsed {
            continue;
        }
        let Some(at) = own.max_by_key(|&at| length(&rects[at])) else {
            continue;
        };
        let whole = rects[at];
        let last = length(&whole).saturating_sub(FALL_DEPTH);
        let free = |from: u16| {
            let (_, fall, _) = split(whole, from);
            let mut others = rects.iter().enumerate().filter(|&(other, _)| other != at);
            !others.any(|(_, other)| fall.touches(other))
        };
        let middle = last / 2;
        let mut out =
            (0..=last - middle).flat_map(|off| [middle + off, middle.saturating_sub(off)]);
        let (before, fall, after) = split(whole, out.find(|&from| free(from)).unwrap_or(middle));
        let parts: Vec<CarvedRect> = [before, Some(fall), after].into_iter().flatten().collect();
        let more = parts.len() - 1;
        rects.splice(at..=at, parts);
        openings[nth].rects.end += more;
        let later = openings[nth + 1..].iter_mut().map(|it| &mut it.rects);
        for later in later.chain(&mut *extras) {
            later.start += more;
            later.end += more;
        }
    }
}

/// `rect` with [`FALL_DEPTH`] tiles of its length fallen in, `from` tiles after its start: what is
/// left before them, they, and what is left after them.
fn split(rect: CarvedRect, from: u16) -> (Option<CarvedRect>, CarvedRect, Option<CarvedRect>) {
    let along_x = rect.x1 - rect.x0 >= rect.y1 - rect.y0;
    let (start, end) = if along_x {
        (rect.x0, rect.x1)
    } else {
        (rect.y0, rect.y1)
    };
    let part = |first: u16, last: u16, kind| {
        let mut part = CarvedRect { kind, ..rect };
        if along_x {
            (part.x0, part.x1) = (first, last);
        } else {
            (part.y0, part.y1) = (first, last);
        }
        part
    };
    let first = start + from;
    let last = (first + FALL_DEPTH - 1).min(end);
    (
        (first > start).then(|| part(start, first - 1, rect.kind)),
        part(first, last, RectKind::CollapsedRubble),
        (last < end).then(|| part(last + 1, end, rect.kind)),
    )
}

/// Generates a deterministic short anthill side-corridor branching outward from `space`.
pub(super) fn build_anthill_branch(
    space: &SpaceSpec,
    width: u8,
    side: usize,
    offset_roll: u64,
    len_roll: u64,
    floor_w: u16,
    floor_h: u16,
) -> Option<CarvedRect> {
    let min_b = u16::from(floor_w > 2 && floor_h > 2);
    let max_x = floor_w.saturating_sub(2);
    let max_y = floor_h.saturating_sub(2);
    let half_before = u16::from(width / 2);
    let half_after = u16::from(width - 1 - width / 2);
    let len = 6 + (len_roll % 13) as u16;
    let is_narrow = width <= MAX_NARROW_WIDTH;

    let s_x1 = space.x + space.width - 1;
    let s_y1 = space.y + space.height - 1;

    let rect = match side % 4 {
        0 => {
            // North branch
            if space.y <= min_b + 1 || space.y > max_y {
                return None;
            }
            let cx = space.x + (offset_roll % u64::from(space.width)) as u16;
            let cx = clamp_with_margin(cx, space.x, s_x1, width);
            let y1 = space.y;
            let y0 = y1.saturating_sub(len).max(min_b);
            if y0 >= y1 {
                return None;
            }
            let (x0, x1) = clamp_span(cx, cx, min_b, max_x, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: y0,
                ramp_end: y1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
        1 => {
            // East branch
            if s_x1 >= max_x.saturating_sub(1) {
                return None;
            }
            let cy = space.y + (offset_roll % u64::from(space.height)) as u16;
            let cy = clamp_with_margin(cy, space.y, s_y1, width);
            let x0 = s_x1.max(min_b);
            let x1 = x0.saturating_add(len).min(max_x);
            if x1 <= x0 {
                return None;
            }
            let (y0, y1) = clamp_span(cy, cy, min_b, max_y, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: x0,
                ramp_end: x1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
        2 => {
            // South branch
            if s_y1 >= max_y.saturating_sub(1) {
                return None;
            }
            let cx = space.x + (offset_roll % u64::from(space.width)) as u16;
            let cx = clamp_with_margin(cx, space.x, s_x1, width);
            let y0 = s_y1.max(min_b);
            let y1 = y0.saturating_add(len).min(max_y);
            if y1 <= y0 {
                return None;
            }
            let (x0, x1) = clamp_span(cx, cx, min_b, max_x, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: y0,
                ramp_end: y1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
        _ => {
            // West branch
            if space.x <= min_b + 1 || space.x > max_x {
                return None;
            }
            let cy = space.y + (offset_roll % u64::from(space.height)) as u16;
            let cy = clamp_with_margin(cy, space.y, s_y1, width);
            let x1 = space.x;
            let x0 = x1.saturating_sub(len).max(min_b);
            if x0 >= x1 {
                return None;
            }
            let (y0, y1) = clamp_span(cy, cy, min_b, max_y, half_before, half_after);
            CarvedRect {
                x0,
                x1,
                y0,
                y1,
                kind: RectKind::CorridorFloor,
                axis: RampAxis::Flat,
                ramp_start: x0,
                ramp_end: x1,
                z0: space.z,
                z1: space.z,
                is_narrow,
            }
        }
    };
    Some(rect)
}

/// Intermediate output of [`build_geometry`].
pub(super) struct BuiltGeometry {
    pub(super) rects: Vec<CarvedRect>,
    pub(super) resolved_openings: Vec<ResolvedOpening>,
    /// Which of `rects` are each tunnel the manifest does not declare: the grammar's.
    pub(super) extras: Vec<Range<usize>>,
}

/// Assembles all carved rects (anchor rooms, resolved openings, grammar shortcuts and branches).
pub(super) fn build_geometry(
    manifest: &DungeonManifest,
    plans: &[OpeningPlan<'_>],
    shortcuts: &[(usize, usize, u8, u64, u64, u64)],
    branches: &[CarvedRect],
) -> BuiltGeometry {
    let [floor_w, floor_h] = manifest.dimensions;
    let space_list: Vec<(&str, &SpaceSpec)> = manifest
        .spaces
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();

    let mut rects = Vec::new();

    // 1. Anchor spaces (always flat, highest priority).
    for space in manifest.spaces.values() {
        rects.push(CarvedRect {
            x0: space.x,
            y0: space.y,
            x1: space.x + space.width - 1,
            y1: space.y + space.height - 1,
            kind: RectKind::AnchorFloor,
            axis: RampAxis::Flat,
            ramp_start: space.x,
            ramp_end: space.x,
            z0: space.z,
            z1: space.z,
            is_narrow: false,
        });
    }

    // 2. Declared openings.
    let mut resolved = Vec::with_capacity(plans.len());
    for plan in plans {
        let spec = plan.spec;
        let from_space = &manifest.spaces[&spec.from];
        let to_space = &manifest.spaces[&spec.to];
        let kind = match plan.state {
            // Where it fell in is marked last (`fall_in`).
            TunnelState::Open | TunnelState::Collapsed => RectKind::CorridorFloor,
            TunnelState::FloodedMiasma => RectKind::MiasmaFloor,
        };
        let ((ax, ay), (bx, by), axis) = pick_endpoints(
            from_space,
            to_space,
            spec.width,
            plan.offset_a,
            plan.offset_b,
        );
        let segments = build_z_corridor(
            ax,
            ay,
            from_space.z,
            bx,
            by,
            to_space.z,
            spec.width,
            kind,
            axis,
            plan.bend_ratio_roll,
            floor_w,
            floor_h,
        );
        let corridor_rect = primary_segment_rect(&segments);
        let is_narrow = spec.is_narrow_passage();
        let first_rect = rects.len();
        rects.extend(segments);

        resolved.push(ResolvedOpening {
            id: spec.id.clone(),
            from: spec.from.clone(),
            to: spec.to.clone(),
            kind: spec.kind,
            material: spec.material.clone(),
            width: spec.width,
            is_narrow_passage: is_narrow,
            sound_transmission_permille: spec.sound_transmission_permille,
            state: plan.state,
            corridor_rect,
            rects: first_rect..rects.len(),
        });
    }

    let mut extras = Vec::new();

    // 3. Grammar shortcuts (skip any shortcut that would bisect a third room or create a Z cliff).
    for &(ia, ib, width, bend_roll, off_a, off_b) in shortcuts {
        let (key_a, space_a) = space_list[ia];
        let (key_b, space_b) = space_list[ib];
        let ((ax, ay), (bx, by), axis) = pick_endpoints(space_a, space_b, width, off_a, off_b);
        let segments = build_z_corridor(
            ax,
            ay,
            space_a.z,
            bx,
            by,
            space_b.z,
            width,
            RectKind::CorridorFloor,
            axis,
            bend_roll,
            floor_w,
            floor_h,
        );
        if overlaps_other_space(&segments, &manifest.spaces, key_a, key_b)
            || clashes_existing_elevation(&segments, &rects)
        {
            continue;
        }
        let first_rect = rects.len();
        rects.extend(segments);
        extras.push(first_rect..rects.len());
    }

    // 4. Grammar anthill side branches (skip any branch creating a steep Z clash).
    for &branch in branches {
        if clashes_existing_elevation(std::slice::from_ref(&branch), &rects) {
            continue;
        }
        extras.push(rects.len()..rects.len() + 1);
        rects.push(branch);
    }

    fall_in(&mut rects, &mut resolved, &mut extras);
    BuiltGeometry {
        rects,
        resolved_openings: resolved,
        extras,
    }
}
