//! What a floor is carved from: rects at a height or along a ramp, and which of them wins a tile.

use std::collections::{BTreeMap, BTreeSet};

use super::heights::Tile;

/// Semantic kind of a carved axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RectKind {
    /// Fixed anchor `SpaceSpec` interior (highest priority; always walkable).
    AnchorFloor,
    /// Open carved corridor floor (walkable).
    CorridorFloor,
    /// Flooded miasma corridor floor (walkable, marked with miasma floor tile).
    MiasmaFloor,
    /// Where a collapsed opening fell in, on its corridor's floor (not walkable until somebody
    /// clears it, outside anchor spaces and open paths).
    CollapsedRubble,
}

impl RectKind {
    pub(super) const fn priority(self) -> u8 {
        match self {
            Self::CollapsedRubble => 1,
            Self::MiasmaFloor => 2,
            Self::CorridorFloor => 3,
            Self::AnchorFloor => 4,
        }
    }

    pub(super) const fn is_walkable(self) -> bool {
        !matches!(self, Self::CollapsedRubble)
    }
}

/// Direction along which a corridor segment ramps from `z0` to `z1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RampAxis {
    Flat,
    Horizontal,
    Vertical,
}

/// Compact axis-aligned carved primitive covering inclusive tile bounds `[x0..=x1, y0..=y1]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CarvedRect {
    pub(super) x0: u16,
    pub(super) y0: u16,
    pub(super) x1: u16,
    pub(super) y1: u16,
    pub(super) kind: RectKind,
    pub(super) axis: RampAxis,
    /// Start coordinate along `axis` for Z interpolation.
    pub(super) ramp_start: u16,
    /// End coordinate along `axis` for Z interpolation.
    pub(super) ramp_end: u16,
    pub(super) z0: i8,
    pub(super) z1: i8,
    /// True if this segment belongs to a narrow passage (`width <= MAX_NARROW_WIDTH`).
    pub(super) is_narrow: bool,
}

impl CarvedRect {
    pub(super) const fn bounds(&self) -> (u16, u16, u16, u16) {
        (self.x0, self.y0, self.x1, self.y1)
    }

    pub(super) const fn overlaps(&self, min_x: u16, min_y: u16, max_x: u16, max_y: u16) -> bool {
        self.x0 <= max_x && self.x1 >= min_x && self.y0 <= max_y && self.y1 >= min_y
    }

    pub(super) const fn contains(&self, x: u16, y: u16) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }

    /// Whether a step north, south, west or east goes from this rect to `other`, or they overlap.
    pub(super) fn touches(&self, other: &Self) -> bool {
        let (left, right) = (self.x0.saturating_sub(1), self.x1.saturating_add(1));
        let (top, bottom) = (self.y0.saturating_sub(1), self.y1.saturating_add(1));
        other.overlaps(left, self.y0, right, self.y1)
            || other.overlaps(self.x0, top, self.x1, bottom)
    }

    pub(super) fn z_at(&self, x: u16, y: u16) -> i8 {
        match self.axis {
            RampAxis::Flat => self.z0,
            RampAxis::Horizontal => ramp_z(x, self.ramp_start, self.ramp_end, self.z0, self.z1),
            RampAxis::Vertical => ramp_z(y, self.ramp_start, self.ramp_end, self.z0, self.z1),
        }
    }
}

/// Integer linear ramp from `(start, z0)` to `(end, z1)`, clamping outside `[start, end]`.
fn ramp_z(pos: u16, start: u16, end: u16, z0: i8, z1: i8) -> i8 {
    if start == end || z0 == z1 {
        return z0;
    }
    let lo = start.min(end);
    let hi = start.max(end);
    let clamped = pos.clamp(lo, hi);
    let len = i32::from(end) - i32::from(start);
    let off = i32::from(clamped) - i32::from(start);
    let dz = i32::from(z1) - i32::from(z0);
    // Integer division truncates deterministically toward zero across all platforms.
    (i32::from(z0) + (dz * off) / len) as i8
}

/// Resolved cell content stored in the 10×10 block scratchpad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CellSample {
    pub(super) kind: RectKind,
    pub(super) z: i8,
}

/// Evaluates the winning [`CellSample`] at `(x, y)` across `rects`.
pub(super) fn sample_from_rects(rects: &[CarvedRect], x: u16, y: u16) -> Option<CellSample> {
    let mut best: Option<CellSample> = None;
    for rect in rects {
        if !rect.contains(x, y) {
            continue;
        }
        let better = match best {
            None => true,
            Some(prev) => rect.kind.priority() > prev.kind.priority(),
        };
        if better {
            best = Some(CellSample {
                kind: rect.kind,
                z: rect.z_at(x, y),
            });
        }
    }
    best
}

/// `cell` at the height its tile was levelled to, if it was.
pub(super) fn at_levelled_height(
    cell: CellSample,
    levelled: &BTreeMap<Tile, i8>,
    tile: Tile,
) -> CellSample {
    let z = levelled.get(&tile).copied().unwrap_or(cell.z);
    CellSample { z, ..cell }
}

/// The floor at `(x, y)`: the winning rect there, at its levelled height.
pub(super) fn sample_floor(
    rects: &[CarvedRect],
    levelled: &BTreeMap<Tile, i8>,
    x: u16,
    y: u16,
) -> Option<CellSample> {
    sample_from_rects(rects, x, y).map(|cell| at_levelled_height(cell, levelled, (x, y)))
}

/// Evaluates the winning [`CellSample`] at `(x, y)` across a filtered slice of rect refs.
pub(super) fn sample_from_refs(rects: &[&CarvedRect], x: u16, y: u16) -> Option<CellSample> {
    let mut best: Option<CellSample> = None;
    for rect in rects {
        if !rect.contains(x, y) {
            continue;
        }
        let better = match best {
            None => true,
            Some(prev) => rect.kind.priority() > prev.kind.priority(),
        };
        if better {
            best = Some(CellSample {
                kind: rect.kind,
                z: rect.z_at(x, y),
            });
        }
    }
    best
}

/// Inclusive tile bounds `(min_x, min_y, max_x, max_y)`.
pub(super) type Bounds = (u16, u16, u16, u16);

/// The floor only narrow passages lead over, as rects in order: not where one crosses a room or a
/// wider tunnel. Where one fell in is floor too, once it is cleared.
pub(super) fn narrow_floor(rects: &[CarvedRect]) -> Vec<Bounds> {
    let (narrow, wide): (Vec<&CarvedRect>, Vec<&CarvedRect>) =
        rects.iter().partition(|rect| rect.is_narrow);
    let wide = wide.into_iter().filter(|rect| rect.kind.is_walkable());
    let wide: Vec<&CarvedRect> = wide.collect();
    let mut floor = BTreeSet::new();
    for passage in narrow {
        let mut pieces = vec![passage.bounds()];
        for rect in &wide {
            pieces = pieces
                .into_iter()
                .flat_map(|piece| without(piece, rect.bounds()))
                .collect();
        }
        floor.extend(pieces);
    }
    floor.into_iter().collect()
}

/// `piece` without the tiles of `hole`: what is north of it, south, west and east.
fn without(piece: Bounds, hole: Bounds) -> Vec<Bounds> {
    let ((west, north, east, south), (x0, y0, x1, y1)) = (piece, hole);
    if x0 > east || x1 < west || y0 > south || y1 < north {
        return vec![piece];
    }
    let (top, bottom) = (north.max(y0), south.min(y1));
    let mut left = Vec::new();
    if north < y0 {
        left.push((west, north, east, y0 - 1));
    }
    if south > y1 {
        left.push((west, y1 + 1, east, south));
    }
    if west < x0 {
        left.push((west, top, x0 - 1, bottom));
    }
    if east > x1 {
        left.push((x1 + 1, top, east, bottom));
    }
    left
}
