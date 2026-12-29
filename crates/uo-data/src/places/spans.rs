//! Static multi-span vertical columns for open dungeons and landscapes (`CompactHeightfield`
//! style, RFC-0067 Emenda 1 §1).
//!
//! Stores multiple integer `(floor_z, ceiling_z: Option<i8>, surface)` spans per `(x, y)` tile
//! with zero Flecs entities while intact, unlocking natural bridges over canyons and multi-level
//! caves on the static map.

use std::collections::BTreeMap;

/// A single walkable integer height span at a tile column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerticalSpan {
    /// Floor elevation in UO Z units.
    pub floor_z: i8,
    /// Optional overhead ceiling elevation in UO Z units (`None` = open sky).
    pub ceiling_z: Option<i8>,
    /// Tile surface / art identifier.
    pub surface: u16,
}

/// All vertical spans at one `(x, y)` tile column, kept sorted by ascending `floor_z`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnSpans {
    spans: Vec<VerticalSpan>,
}

impl ColumnSpans {
    /// Inserts `span` keeping ascending `floor_z` order and replacing any existing span with the
    /// same `floor_z`.
    pub fn insert(&mut self, span: VerticalSpan) {
        match self
            .spans
            .binary_search_by_key(&span.floor_z, |s| s.floor_z)
        {
            Ok(idx) => self.spans[idx] = span,
            Err(idx) => self.spans.insert(idx, span),
        }
    }

    /// Returns the spans ordered by ascending `floor_z`.
    #[must_use]
    pub fn spans(&self) -> &[VerticalSpan] {
        &self.spans
    }
}

/// Sparse rectangular grid of static vertical span columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanGrid {
    width: u16,
    height: u16,
    columns: BTreeMap<(u16, u16), ColumnSpans>,
}

impl SpanGrid {
    /// Creates an empty span grid with dimensions `width` by `height`.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            columns: BTreeMap::new(),
        }
    }

    /// Inserts a vertical span at `(x, y)` if within bounds.
    pub fn insert_span(&mut self, x: u16, y: u16, span: VerticalSpan) {
        if x >= self.width || y >= self.height {
            return;
        }
        self.columns.entry((x, y)).or_default().insert(span);
    }

    /// Returns all vertical spans recorded at `(x, y)`.
    #[must_use]
    pub fn spans_at(&self, x: u16, y: u16) -> &[VerticalSpan] {
        self.columns
            .get(&(x, y))
            .map_or(&[], |col| col.spans.as_slice())
    }

    /// Returns the highest walkable span at `(x, y)` reachable from `from_z` within `max_step_up`
    /// that provides at least `headroom` vertical clearance.
    #[must_use]
    pub fn walkable_span_at(
        &self,
        x: u16,
        y: u16,
        from_z: i8,
        max_step_up: i8,
        headroom: i8,
    ) -> Option<VerticalSpan> {
        let max_floor = from_z.saturating_add(max_step_up);
        let min_headroom = i16::from(headroom);
        self.spans_at(x, y).iter().copied().rev().find(|span| {
            span.floor_z <= max_floor
                && span
                    .ceiling_z
                    .is_none_or(|c| i16::from(c) - i16::from(span.floor_z) >= min_headroom)
        })
    }

    /// Returns whether elevation `z` at `(x, y)` is open to the sky (no span above `z`, and any
    /// matching span has `ceiling_z == None`).
    #[must_use]
    pub fn is_open_sky(&self, x: u16, y: u16, z: i8) -> bool {
        let spans = self.spans_at(x, y);
        if spans.is_empty() {
            return true;
        }
        let has_above = spans.iter().any(|s| s.floor_z > z);
        if has_above {
            return false;
        }
        spans
            .iter()
            .rev()
            .find(|s| s.floor_z <= z)
            .is_none_or(|s| s.ceiling_z.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_bridge_over_canyon_keeps_both_spans_and_checks_headroom() {
        let mut grid = SpanGrid::new(16, 16);
        let canyon_floor = VerticalSpan {
            floor_z: -20,
            ceiling_z: Some(5),
            surface: 0x0003,
        };
        let bridge_deck = VerticalSpan {
            floor_z: 10,
            ceiling_z: None,
            surface: 0x0515,
        };
        // Insert out of order to verify sorting by floor_z.
        grid.insert_span(4, 4, bridge_deck);
        grid.insert_span(4, 4, canyon_floor);
        assert_eq!(grid.spans_at(4, 4), &[canyon_floor, bridge_deck]);

        // Walking on the canyon floor lands below the bridge; walking on top lands on the deck.
        assert_eq!(grid.walkable_span_at(4, 4, -18, 5, 16), Some(canyon_floor));
        assert_eq!(grid.walkable_span_at(4, 4, 8, 5, 16), Some(bridge_deck));

        // Too-low clearance blocks the canyon floor span.
        assert_eq!(grid.walkable_span_at(4, 4, -18, 5, 30), None);

        // Canyon floor is covered by the bridge; the bridge deck is open sky.
        assert!(!grid.is_open_sky(4, 4, -20));
        assert!(grid.is_open_sky(4, 4, 10));
    }
}
