//! What the streets leave of a district's land: the parcels between them, and the blocks one can
//! build on in each (RFC-0040 §4).
//!
//! The streets of the chart wind as they do in Recife, so what lies between two of them seldom is
//! a rectangle, and what is built is. A parcel is cut across by narrower streets until each part
//! is as long as a block of the district may be. One rectangle to a part would leave wide wedges
//! along a slanting street, so where shorter blocks cover more of it they step back one after the
//! other, as the houses there do.

use super::canvas::{Area, Canvas, Dice, Tile, biggest};

/// Width of the open band along the water.
pub(super) const PROMENADE: i32 = 4;
/// Streets that cut a parcel, by how late they are cut.
const STREETS: [i32; 4] = [4, 4, 3, 3];
/// Least side of a block.
const LEAST_BLOCK: i32 = 9;
/// How many times a part is halved at most, to see whether shorter blocks cover more of it.
const HALVINGS: u32 = 3;
/// Percentage more that two halves have to cover than the whole does.
const WORTH_HALVING: i32 = 112;
/// Tiles between two blocks of the same part.
const PASSAGE: i32 = 3;

const SALT_STREETS: u64 = 0xA54F_F53A_5F1D_36F1;

/// A part of the parcel whose number is `parcel`: its tiles in `area`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Part {
    pub(super) area: Area,
    parcel: u32,
}

/// The parcels of a district, numbered from 1.
#[derive(Debug)]
pub(super) struct Parcels {
    area: Area,
    /// The parcel of each tile, 0 for none.
    numbers: Vec<u32>,
    pub(super) parts: Vec<Part>,
    /// The streets cut across the parcels.
    pub(super) streets: Vec<Part>,
}

impl Parcels {
    /// The parcels made of the tiles that are `free`, cut into parts of `least` to `most` tiles.
    pub(super) fn new(
        canvas: &Canvas,
        seed: u64,
        [least, most]: [i32; 2],
        free: impl Fn(Tile) -> bool,
    ) -> Self {
        let area = canvas.area;
        let size = (area.width() * area.height()) as usize;
        let mut it = Self {
            area,
            numbers: vec![0; size],
            parts: Vec::new(),
            streets: Vec::new(),
        };
        let mut count = 0;
        for tile in area.tiles() {
            if free(tile) && it.number(tile) == 0 {
                count += 1;
                let bounds = it.flood(tile, count, &free);
                let part = Part {
                    area: bounds,
                    parcel: count,
                };
                it.split(part, 0, seed, [least, most]);
            }
        }
        it
    }

    fn index(&self, tile: Tile) -> Option<usize> {
        self.area.contains(tile).then(|| {
            ((tile.1 - self.area.north) * self.area.width() + tile.0 - self.area.west) as usize
        })
    }

    fn number(&self, tile: Tile) -> u32 {
        self.index(tile).map_or(0, |index| self.numbers[index])
    }

    /// Whether `tile` is one of the part's.
    pub(super) fn is_in(&self, part: &Part, tile: Tile) -> bool {
        part.area.contains(tile) && self.number(tile) == part.parcel
    }

    /// Numbers every tile one walks to from `start` over free ones; the bounds of them all.
    fn flood(&mut self, start: Tile, number: u32, free: &impl Fn(Tile) -> bool) -> Area {
        let mut bounds = Area::around(start, 0);
        let mut queue = vec![start];
        while let Some((x, y)) = queue.pop() {
            let Some(index) = self.index((x, y)) else {
                continue;
            };
            if self.numbers[index] == 0 && free((x, y)) {
                self.numbers[index] = number;
                bounds = bounds.with((x, y));
                queue.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
            }
        }
        bounds
    }

    fn split(&mut self, part: Part, cuts: usize, seed: u64, [least, most]: [i32; 2]) {
        let own = part.area.tiles().filter(|&tile| self.is_in(&part, tile));
        let Some(area) = own.fold(None, |bounds: Option<Area>, tile| {
            Some(bounds.map_or(Area::around(tile, 0), |bounds| bounds.with(tile)))
        }) else {
            return;
        };
        let part = Part { area, ..part };
        let street = STREETS[cuts.min(STREETS.len() - 1)];
        let long = area.width().max(area.height());
        if long <= most || long < 2 * least + street {
            self.parts.push(part);
            return;
        }
        let place = (area.west * 3 + area.east, area.north * 3 + area.south);
        let mut dice = Dice::new(seed, SALT_STREETS, place);
        // Off the middle, but never so far that a side comes out too short.
        let slack = (long - street) / 2 - least;
        let at = (long - street) / 2 + dice.range(-slack.min(long / 6), slack.min(long / 6));
        let [first, between, second] = if area.width() >= area.height() {
            let x = area.west + at;
            [
                Area::new(area.west, area.north, x - 1, area.south),
                Area::new(x, area.north, x + street - 1, area.south),
                Area::new(x + street, area.north, area.east, area.south),
            ]
        } else {
            let y = area.north + at;
            [
                Area::new(area.west, area.north, area.east, y - 1),
                Area::new(area.west, y, area.east, y + street - 1),
                Area::new(area.west, y + street, area.east, area.south),
            ]
        }
        .map(|area| Part { area, ..part });
        self.streets.push(between);
        self.split(first, cuts + 1, seed, [least, most]);
        self.split(second, cuts + 1, seed, [least, most]);
    }

    /// The blocks one can build on, nearest to `center` first.
    pub(super) fn blocks(&self, canvas: &Canvas, center: Tile) -> Vec<Area> {
        let mut blocks = Vec::new();
        for part in &self.parts {
            let fits = |tile: Tile| self.is_in(part, tile) && !canvas.is_kept(tile);
            let mut taken = pack(part.area, &fits, HALVINGS);
            // And what still fits beside them.
            let rest = |tile: Tile| {
                let near = |block: &Area| block.grown(PASSAGE).contains(tile);
                fits(tile) && !taken.iter().any(near)
            };
            let beside = pack(part.area, &rest, 0);
            taken.extend(beside);
            blocks.append(&mut taken);
        }
        blocks.sort_by_key(|block| {
            let (x, y) = block.middle();
            let (dx, dy) = (x - center.0, y - center.1);
            (dx * dx + dy * dy, x, y)
        });
        blocks
    }
}

/// The biggest block that fits in `area`, or those of its two halves when they cover more.
fn pack(area: Area, fits: &impl Fn(Tile) -> bool, halvings: u32) -> Vec<Area> {
    let whole = biggest(area, fits).filter(|block| block.short_side() >= LEAST_BLOCK);
    let covered = |blocks: &[Area]| -> i32 {
        let sizes = blocks.iter().map(|it| it.width() * it.height());
        sizes.sum()
    };
    let mut best: Vec<Area> = whole.into_iter().collect();
    if halvings == 0 {
        return best;
    }
    let (x, y) = area.middle();
    for halves in [
        [
            Area::new(area.west, area.north, x - 1, area.south),
            Area::new(x + PASSAGE, area.north, area.east, area.south),
        ],
        [
            Area::new(area.west, area.north, area.east, y - 1),
            Area::new(area.west, y + PASSAGE, area.east, area.south),
        ],
    ] {
        if halves.iter().any(|half| half.short_side() < LEAST_BLOCK) {
            continue;
        }
        let blocks: Vec<Area> = halves
            .into_iter()
            .flat_map(|half| pack(half, fits, halvings - 1))
            .collect();
        if covered(&blocks) * 100 > covered(&best) * WORTH_HALVING {
            best = blocks;
        }
    }
    best
}
