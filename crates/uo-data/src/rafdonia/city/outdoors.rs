//! What lies between the buildings: squares, gardens, markets, yards, allotments, graveyards and
//! the furniture of the streets.
//!
//! Something put down on its own never cuts a way: it has clear ground all round it
//! ([`stand_apart`]). What encloses (a fence, a hedge) has gates, and the ground at a gate, on a
//! path and before a door is kept clear.

use super::art;
use super::canvas::{Area, Canvas, Dice, Ground, Side, Tile, moved};
use crate::rafdonia::chart::Course;
use crate::rafdonia::palette;

/// Whether something may stand on `tile` with clear ground all round it.
fn is_apart(canvas: &Canvas, tile: Tile) -> bool {
    canvas.is_free(tile)
        && Area::around(tile, 1)
            .tiles()
            .all(|near| canvas.is_own(near) && !canvas.is_solid(near))
}

/// Puts something down on its own, when there is room.
fn stand_apart(canvas: &mut Canvas, tile: Tile, id: u16) -> bool {
    let apart = is_apart(canvas, tile);
    if apart {
        canvas.stand(tile, id);
    }
    apart
}

/// Plants a tree, its leaves over its trunk, on its own.
fn plant(canvas: &mut Canvas, tile: Tile, tree: &[u16]) -> bool {
    let apart = is_apart(canvas, tile);
    if apart {
        for &id in tree {
            canvas.put(tile, 0, id);
        }
        canvas.make_solid(tile);
    }
    apart
}

/// Something low that grows on the ground and stops nobody.
fn sow(canvas: &mut Canvas, tile: Tile, id: u16) {
    if canvas.is_free(tile) {
        canvas.put(tile, 0, id);
    }
}

fn lay(canvas: &mut Canvas, area: Area, ground: Ground) {
    for tile in area.tiles() {
        if canvas.is_outdoors(tile) {
            canvas.lay(tile, ground);
        }
    }
}

/// A path nobody may put anything on.
fn path(canvas: &mut Canvas, area: Area, ground: Ground) {
    for tile in area.tiles() {
        if canvas.is_outdoors(tile) && canvas.ground(tile) != Ground::Water {
            canvas.lay(tile, ground);
            canvas.keep(tile);
        }
    }
}

/// Two paths, two tiles wide, that cross in the middle of `area`.
fn cross(canvas: &mut Canvas, area: Area, ground: Ground) {
    let (x, y) = area.middle();
    path(canvas, Area::new(x, area.north, x + 1, area.south), ground);
    path(canvas, Area::new(area.west, y, area.east, y + 1), ground);
}

/// A fountain whose middle is `tile`, when all of it fits.
fn fountain(canvas: &mut Canvas, (x, y): Tile, first: u16) -> bool {
    let at = |(dx, dy): (i8, i8)| (x + i32::from(dx), y + i32::from(dy));
    let fits = art::FOUNTAIN.iter().all(|&place| {
        let tile = at(place);
        canvas.is_free(tile)
            && Area::around(tile, 1)
                .tiles()
                .all(|near| !canvas.is_solid(near))
    });
    if fits {
        for (piece, &place) in (0..).zip(&art::FOUNTAIN) {
            // The set skips one id before its last piece.
            let id = first + piece + u16::from(piece == 15);
            canvas.stand(at(place), id);
        }
    }
    fits
}

/// What a plot is closed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fence {
    Hedge,
    Wood,
    Iron,
}

impl Fence {
    const fn piece(self, along_x: bool, corner: bool) -> u16 {
        let [ew, ns, post] = match self {
            Self::Hedge => return art::HEDGE,
            Self::Wood => art::WOODEN_FENCE,
            Self::Iron => art::IRON_FENCE,
        };
        match (corner, along_x) {
            (true, _) => post,
            (false, true) => ew,
            (false, false) => ns,
        }
    }

    /// Stands a piece of it on `tile`, when it is free.
    pub(super) fn stand(self, canvas: &mut Canvas, tile: Tile, along_x: bool) {
        if canvas.is_free(tile) {
            canvas.stand(tile, self.piece(along_x, false));
        }
    }

    /// Closes `area` but for a gate, two tiles wide, in the middle of each side.
    pub(super) fn round(self, canvas: &mut Canvas, area: Area) {
        let (x, y) = area.middle();
        for gate in [
            Area::new(x, area.north, x + 1, area.north + 1),
            Area::new(x, area.south - 1, x + 1, area.south),
            Area::new(area.west, y, area.west + 1, y + 1),
            Area::new(area.east - 1, y, area.east, y + 1),
        ] {
            for tile in gate.tiles() {
                canvas.keep(tile);
            }
        }
        for tile in area.rim() {
            let along_x = tile.1 == area.north || tile.1 == area.south;
            let along_y = tile.0 == area.west || tile.0 == area.east;
            if canvas.is_free(tile) {
                canvas.stand(tile, self.piece(along_x, along_x && along_y));
            }
        }
    }
}

/// Trees and shrubs over `area`, one to a square of `every` tiles at most.
fn wood(canvas: &mut Canvas, area: Area, dice: &mut Dice, every: i32, trees: &[&[u16]]) {
    for y in (area.north..=area.south).step_by(every as usize) {
        for x in (area.west..=area.east).step_by(every as usize) {
            let tile = (x + dice.below(every - 1), y + dice.below(every - 1));
            let tree = dice.pick(trees);
            if area.contains(tile) && dice.chance(750) {
                plant(canvas, tile, tree);
            }
        }
    }
}

/// Flowers and ferns here and there.
fn meadow(canvas: &mut Canvas, area: Area, dice: &mut Dice, permille: u64) {
    for tile in area.tiles() {
        if canvas.ground(tile) == Ground::Grass && dice.chance(permille) {
            let id = if dice.chance(600) {
                dice.pick(&art::FLOWERS)
            } else {
                dice.pick(&art::FERNS)
            };
            sow(canvas, tile, id);
        }
    }
}

/// The four parts that [`cross`] leaves of `area`.
fn quarters(area: Area) -> [Area; 4] {
    let (x, y) = area.middle();
    [
        Area::new(area.west, area.north, x - 1, y - 1),
        Area::new(x + 2, area.north, area.east, y - 1),
        Area::new(area.west, y + 2, x - 1, area.south),
        Area::new(x + 2, y + 2, area.east, area.south),
    ]
}

/// A round pond in the middle of `area`, with lilies on it.
fn pond(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    let area = area.grown(-2);
    if area.short_side() < 4 {
        return;
    }
    let (w, h) = (area.width(), area.height());
    for (x, y) in area.tiles() {
        let (dx, dy) = (2 * (x - area.west) - w + 1, 2 * (y - area.north) - h + 1);
        // An ellipse with a ragged edge.
        let far = dx * dx * 100 / (w * w) + dy * dy * 100 / (h * h);
        if far < 88 + dice.below(14) && canvas.is_free((x, y)) {
            canvas.lay((x, y), Ground::Water);
            if dice.chance(90) {
                canvas.put((x, y), 0, art::LILY);
            }
        }
    }
}

/// A garden open to everyone, one of several kinds.
pub(super) fn garden(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    if area.short_side() < 11 {
        lay(canvas, area, Ground::Grass);
        wood(canvas, area, dice, 5, &art::TREES);
        meadow(canvas, area, dice, 120);
        benches(canvas, area, dice, 2);
        return;
    }
    let maze = area.short_side() >= 19;
    match dice.below(if maze { 6 } else { 5 }) {
        0 => formal(canvas, area, dice),
        1 | 2 => park(canvas, area, dice),
        3 => grove(canvas, area, dice),
        4 => monument(canvas, area, dice),
        _ => hedge_maze(canvas, area, dice),
    }
}

/// Hedges, crossing paths, a fountain in the middle and beds of flowers in the quarters.
fn formal(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Grass);
    let middle = Area::around(area.middle(), 4);
    lay(canvas, middle, Ground::Flagstone);
    if !fountain(canvas, area.middle(), dice.pick(&art::FOUNTAINS)) {
        stand_apart(canvas, area.middle(), dice.pick(&art::STATUES));
    }
    path(canvas, middle, Ground::Flagstone);
    cross(canvas, area, Ground::Flagstone);
    Fence::Hedge.round(canvas, area);
    for quarter in quarters(area.grown(-2)) {
        let bed = quarter.grown(-1);
        let flower = dice.pick(&art::FLOWERS);
        for tile in bed.rim() {
            sow(canvas, tile, flower);
        }
        let tree = [art::CYPRESS, art::TREES[5]][dice.below(2) as usize];
        wood(canvas, bed.grown(-2), dice, 5, &[tree]);
        stand_apart(canvas, bed.middle(), dice.pick(&art::STATUES));
    }
}

/// Paths of earth between trees, with a pond off to one side.
fn park(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Grass);
    cross(canvas, area, Ground::Dirt);
    let wet = dice.below(4) as usize;
    for (index, quarter) in quarters(area).into_iter().enumerate() {
        if index == wet {
            pond(canvas, quarter, dice);
        }
        wood(canvas, quarter, dice, 5, &art::TREES);
    }
    meadow(canvas, area, dice, 70);
    benches(canvas, area, dice, 5);
    let (x, y) = area.middle();
    lamp(canvas, (x - 1, y - 1), dice);
    lamp(canvas, (x + 2, y + 2), dice);
}

/// Fruit trees in rows, behind a fence.
fn grove(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Grass);
    cross(canvas, area, Ground::Dirt);
    Fence::Wood.round(canvas, area);
    for y in (area.north + 3..area.south - 1).step_by(4) {
        let tree = dice.pick(&art::FRUIT_TREES);
        for x in (area.west + 3..area.east - 1).step_by(4) {
            plant(canvas, (x, y), tree);
        }
    }
    meadow(canvas, area, dice, 40);
}

/// A paved place round a statue, with trees at its corners.
fn monument(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Flagstone);
    let (x, y) = area.middle();
    let bed = Area::around((x, y), 2);
    lay(canvas, bed, Ground::Grass);
    stand_apart(canvas, (x, y), dice.pick(&art::STATUES));
    for tile in bed.rim() {
        sow(canvas, tile, dice.pick(&art::FLOWERS));
    }
    dress(canvas, area, dice);
}

/// A maze of hedges with a statue in the middle, every part of it one walk from any other.
fn hedge_maze(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Grass);
    // Ways and hedges take turns, so the sides are odd: 4n + 3 of them puts a way in the middle.
    let side = |length: i32| ((length - 5) / 4 * 4 + 3).min(27);
    let (w, h) = (side(area.width()), side(area.height()));
    let (x, y) = area.middle();
    let maze = Area::new(x - w / 2, y - h / 2, x - w / 2 + w - 1, y - h / 2 + h - 1);
    let (columns, rows) = (w / 2, h / 2);
    let cell = |column: i32, row: i32| (maze.west + 1 + 2 * column, maze.north + 1 + 2 * row);
    let mut seen = vec![false; (columns * rows) as usize];
    let mut trail = vec![(columns / 2, rows / 2)];
    seen[(rows / 2 * columns + columns / 2) as usize] = true;
    path(
        canvas,
        Area::around(cell(columns / 2, rows / 2), 0),
        Ground::Dirt,
    );
    while let Some(&(column, row)) = trail.last() {
        let next = Side::ALL
            .map(|side| (side, moved((column, row), side, 1)))
            .into_iter()
            .filter(|&(_, (c, r))| {
                (0..columns).contains(&c)
                    && (0..rows).contains(&r)
                    && !seen[(r * columns + c) as usize]
            })
            .collect::<Vec<_>>();
        if next.is_empty() {
            trail.pop();
            continue;
        }
        let (side, (c, r)) = dice.pick(&next);
        seen[(r * columns + c) as usize] = true;
        for by in 1..=2 {
            let way = moved(cell(column, row), side, by);
            path(canvas, Area::around(way, 0), Ground::Dirt);
        }
        trail.push((c, r));
    }
    // One way in at each end.
    for gate in [cell(columns / 2, 0), cell(columns / 2, rows - 1)] {
        let out = if gate.1 == maze.north + 1 {
            Side::North
        } else {
            Side::South
        };
        path(canvas, Area::around(moved(gate, out, 1), 0), Ground::Dirt);
    }
    for tile in maze.tiles() {
        if canvas.is_free(tile) {
            canvas.stand(tile, art::HEDGE);
        }
    }
    for (corner, tree) in corners(area.grown(-1)).into_iter().zip([art::CYPRESS; 4]) {
        plant(canvas, corner, tree);
    }
    benches(canvas, area, dice, 3);
}

fn corners(area: Area) -> [Tile; 4] {
    [
        (area.west, area.north),
        (area.east, area.north),
        (area.west, area.south),
        (area.east, area.south),
    ]
}

fn lamp(canvas: &mut Canvas, tile: Tile, dice: &mut Dice) -> bool {
    stand_apart(canvas, tile, dice.pick(&art::LAMP_POSTS))
}

/// Benches where there is room.
fn benches(canvas: &mut Canvas, area: Area, dice: &mut Dice, count: i32) {
    for _ in 0..count {
        let tile = (
            dice.range(area.west, area.east),
            dice.range(area.north, area.south),
        );
        stand_apart(canvas, tile, dice.pick(&[0x0B2C, 0x0B2D]));
    }
}

/// Lamps, trees and benches along the edge of a paved place.
fn dress(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    let edge = area.grown(-2);
    for corner in corners(edge) {
        lamp(canvas, corner, dice);
    }
    let tree = dice.pick(&art::TREES);
    for (turn, x) in (edge.west + 4..edge.east - 2).step_by(4).enumerate() {
        for y in [edge.north, edge.south] {
            if turn % 2 == 0 {
                plant(canvas, (x, y), tree);
            } else {
                stand_apart(canvas, (x, y), 0x0B2D);
            }
        }
    }
    for (turn, y) in (edge.north + 4..edge.south - 2).step_by(4).enumerate() {
        for x in [edge.west, edge.east] {
            if turn % 2 == 0 {
                plant(canvas, (x, y), tree);
            } else {
                stand_apart(canvas, (x, y), 0x0B2C);
            }
        }
    }
}

/// A district's square: paved, its middle clear for whoever arrives, with a fountain or a statue
/// to the north, market stalls or beds of flowers to the sides and trees all round.
pub(super) fn square(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Flagstone);
    let (x, y) = area.middle();
    for tile in Area::around((x, y), 3).tiles() {
        canvas.keep(tile);
    }
    let half = area.short_side() / 2;
    let away = (half + 3) / 2 + 1;
    if half >= 11 {
        let ends = [(x, y - away), (x, y + away)];
        for (index, middle) in ends.into_iter().enumerate() {
            if index == 0 || dice.chance(350) {
                fountain(canvas, middle, dice.pick(&art::FOUNTAINS));
            } else {
                stand_apart(canvas, middle, dice.pick(&art::STATUES));
            }
        }
        let trades = dice.chance(500);
        for middle in [(x - away, y), (x + away, y)] {
            if trades {
                stall(canvas, (middle.0 - 1, middle.1 - 3), dice);
                stall(canvas, (middle.0 - 1, middle.1 + 2), dice);
            } else {
                let bed = Area::around(middle, 2);
                lay(canvas, bed, Ground::Grass);
                plant(canvas, middle, dice.pick(&art::TREES));
                for tile in bed.rim() {
                    sow(canvas, tile, dice.pick(&art::FLOWERS));
                }
            }
        }
    } else {
        stand_apart(canvas, (x, y - 5), dice.pick(&art::STATUES));
    }
    dress(canvas, area, dice);
}

/// The Dimensional Plaza's edges: fountains at the corners and trees and lamps along its sides.
/// All of it stays more than twelve tiles from the middle, where explorers arrive, the portals
/// stand and the townsfolk serve.
pub(super) fn plaza(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Flagstone);
    let (x, y) = area.middle();
    for tile in Area::around((x, y), 12).tiles() {
        canvas.keep(tile);
    }
    // The ways in stay clear from every side.
    for tile in [
        Area::new(x - 3, area.north, x + 3, area.south),
        Area::new(area.west, y - 3, area.east, y + 3),
        // Where the townsfolk sleep (`uo-world`'s `plaza.rs`).
        Area::new(x - 15, y - 21, x + 15, y - 19),
        Area::new(x - 15, y + 19, x + 15, y + 21),
    ]
    .into_iter()
    .flat_map(Area::tiles)
    {
        canvas.keep(tile);
    }
    for (index, corner) in corners(Area::around((x, y), 16)).into_iter().enumerate() {
        let bed = Area::around(corner, 4);
        lay(canvas, bed, Ground::Grass);
        lay(canvas, bed.grown(-1), Ground::Flagstone);
        if index % 2 == 0 {
            fountain(canvas, corner, art::FOUNTAINS[0]);
        } else {
            stand_apart(canvas, corner, dice.pick(&art::STATUES));
        }
        for tile in bed.rim() {
            sow(canvas, tile, dice.pick(&art::FLOWERS));
        }
    }
    dress(canvas, area, dice);
}

/// A market stall three tiles long, its west end at `tile`, with its stock behind it.
fn stall(canvas: &mut Canvas, (x, y): Tile, dice: &mut Dice) {
    let area = Area::new(x, y, x + 2, y + 1);
    let clear = area.grown(1).tiles().all(|tile| !canvas.is_solid(tile));
    if !clear || !area.tiles().all(|tile| canvas.is_free(tile)) {
        return;
    }
    let goods: [&[u16]; 4] = [&art::GROCERIES, &art::BREADS, &art::CLOTHS, &art::BOTTLES];
    let goods = dice.pick(&goods);
    for along in 0..3 {
        canvas.stand((x + along, y + 1), art::COUNTER_EW);
        canvas.put(
            (x + along, y + 1),
            i32::from(art::COUNTER_Z),
            dice.pick(goods),
        );
    }
    canvas.stand((x, y), dice.pick(&[0x0E3C, 0x0E3D, 0x0FAE]));
}

/// Stalls in rows on a paved place.
pub(super) fn market(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Flagstone);
    cross(canvas, area, Ground::Flagstone);
    for y in (area.north + 5..area.south - 5).step_by(5) {
        for x in (area.west + 4..area.east - 5).step_by(6) {
            if dice.chance(850) {
                stall(canvas, (x + dice.below(2), y), dice);
            }
        }
    }
    dress(canvas, area, dice);
}

/// A yard of beaten earth: crates and barrels, hay, and by the water anchors and nets.
pub(super) fn yard(canvas: &mut Canvas, area: Area, dice: &mut Dice, by_the_water: bool) {
    lay(canvas, area, Ground::Dirt);
    cross(canvas, area, Ground::Dirt);
    Fence::Wood.round(canvas, area);
    for y in (area.north + 3..area.south - 3).step_by(5) {
        for x in (area.west + 3..area.east - 3).step_by(5) {
            let heap: &[u16] = match dice.below(if by_the_water { 5 } else { 4 }) {
                0 => &[0x0E3C, 0x0E3D, 0x0E3E, 0x0E3F],
                1 => &[0x0FAE, 0x0E77],
                2 => &[0x0F34, 0x0F36, 0x1036],
                3 => &[],
                _ => &art::NETS,
            };
            let place = Area::new(x, y, x + 1, y + 1);
            let clear = place.grown(1).tiles().all(|tile| !canvas.is_solid(tile));
            if heap.is_empty() || !clear {
                continue;
            }
            for tile in place.tiles() {
                if dice.chance(800) && canvas.is_free(tile) {
                    let id = dice.pick(heap);
                    canvas.stand(tile, id);
                    if (0x0E3C..=0x0E3F).contains(&id) && dice.chance(350) {
                        canvas.put(tile, 5, id);
                    }
                }
            }
        }
    }
    if by_the_water {
        for _ in 0..3 {
            let tile = (
                dice.range(area.west, area.east),
                dice.range(area.north, area.south),
            );
            stand_apart(canvas, tile, art::ANCHOR);
        }
    }
}

/// Beds of vegetables between paths, with fruit trees among them, behind a fence.
pub(super) fn allotment(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Grass);
    cross(canvas, area, Ground::Dirt);
    Fence::Wood.round(canvas, area);
    let mut y = area.north + 2;
    while y + 3 < area.south {
        let deep = dice.range(3, 5);
        let mut x = area.west + 2;
        while x + 3 < area.east {
            let long = dice.range(4, 8);
            let bed = Area::new(x, y, x + long - 1, y + deep - 1).meet(&area.grown(-2));
            if dice.chance(140) {
                plant(canvas, bed.middle(), dice.pick(&art::FRUIT_TREES));
            } else {
                let crop = dice.pick(&art::CROPS);
                for tile in bed.tiles().filter(|tile| (tile.1 - y) % 2 == 0) {
                    if canvas.is_free(tile) {
                        canvas.lay(tile, Ground::Dirt);
                        sow(canvas, tile, dice.pick(crop));
                    }
                }
            }
            x += long + 2;
        }
        y += deep + 2;
    }
}

/// Graves in rows round a statue, behind an iron fence.
pub(super) fn graveyard(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    lay(canvas, area, Ground::Grass);
    let middle = area.middle();
    stand_apart(canvas, middle, dice.pick(&art::STATUES));
    path(canvas, Area::around(middle, 2), Ground::Flagstone);
    cross(canvas, area, Ground::Dirt);
    Fence::Iron.round(canvas, area);
    for y in (area.north + 3..area.south - 1).step_by(4) {
        for x in (area.west + 3..area.east - 1).step_by(3) {
            if dice.chance(780) {
                stand_apart(canvas, (x, y), dice.pick(&art::GRAVESTONES));
            } else if dice.chance(300) {
                plant(canvas, (x, y), art::CYPRESS);
            }
        }
    }
    meadow(canvas, area, dice, 25);
}

/// What grows behind the houses: a tree, a bed or two, somewhere to sit.
pub(super) fn courtyard(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    if area.is_empty() {
        return;
    }
    let crop = dice.pick(&art::CROPS);
    for _ in 0..1 + area.width() * area.height() / 160 {
        let tile = (
            dice.range(area.west, area.east),
            dice.range(area.north, area.south),
        );
        match dice.below(5) {
            0 | 1 => {
                plant(canvas, tile, dice.pick(&art::TREES));
            }
            2 => {
                for tile in Area::around(tile, 1).tiles() {
                    if canvas.is_free(tile) {
                        canvas.lay(tile, Ground::Dirt);
                        sow(canvas, tile, dice.pick(crop));
                    }
                }
            }
            3 => {
                stand_apart(canvas, tile, 0x0B2D);
            }
            _ => {
                stand_apart(canvas, tile, dice.pick(&[0x0FAE, 0x0E77, 0x0E3C]));
            }
        }
    }
    meadow(canvas, area, dice, 45);
}

/// The grounds round a public building or a great house: trees, flowers and statues.
pub(super) fn grounds(canvas: &mut Canvas, area: Area, dice: &mut Dice) {
    wood(canvas, area, dice, 6, &art::TREES);
    meadow(canvas, area, dice, 90);
    benches(canvas, area, dice, 6);
}

/// A pair of the same thing each side of the way to a door.
pub(super) fn flank(canvas: &mut Canvas, (x, y): Tile, front: Side, apart: i32, dice: &mut Dice) {
    let pair = if front.is_across() {
        [(x - apart, y), (x + apart + 1, y)]
    } else {
        [(x, y - apart), (x, y + apart + 1)]
    };
    let id = if dice.chance(500) {
        dice.pick(&art::STATUES)
    } else {
        dice.pick(&art::LAMP_POSTS)
    };
    for tile in pair {
        stand_apart(canvas, tile, id);
    }
}

/// Lamps, trees and benches along a street, where it is wide enough to go round them.
pub(super) fn street(canvas: &mut Canvas, area: Area, on: impl Fn(Tile) -> bool, dice: &mut Dice) {
    let across = area.width() > area.height();
    let wide = area.short_side();
    if wide < 4 {
        return;
    }
    let length = area.width().max(area.height());
    let tree = dice.pick(&art::TREES);
    for (turn, along) in (3 + dice.below(4)..length - 2).step_by(7).enumerate() {
        // Down the middle of a wide one, to one side of the others.
        let over = if wide >= 6 { wide / 2 } else { 1 };
        let tile = if across {
            (area.west + along, area.north + over)
        } else {
            (area.west + over, area.north + along)
        };
        if !on(tile) {
            continue;
        }
        if turn % 2 == 0 {
            lamp(canvas, tile, dice);
        } else if wide >= 6 {
            plant(canvas, tile, tree);
        }
    }
}

/// Lamps along a street of the chart, and trees down the middle of a wide one.
pub(super) fn avenue(
    canvas: &mut Canvas,
    course: &Course,
    on: impl Fn(Tile) -> bool,
    dice: &mut Dice,
) {
    let wide = course.width >= 6;
    let tree = dice.pick(&art::TREES);
    let mut turn = 0;
    // Tiles walked since the last thing that was put down.
    let mut walked = dice.below(7);
    for leg in course.line.windows(2) {
        let ((ax, ay), (bx, by)) = (leg[0], leg[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let steps = dx.abs().max(dy.abs()).max(1);
        // Down the middle of a wide one, to one side of the others.
        let aside = if wide { 0 } else { course.width / 2 };
        for step in 0..steps {
            walked += 1;
            if walked < 8 {
                continue;
            }
            walked = 0;
            turn += 1;
            let tile = (
                ax + dx * step / steps - dy * aside / steps,
                ay + dy * step / steps + dx * aside / steps,
            );
            if !on(tile) {
                continue;
            }
            if wide && turn % 2 == 0 {
                plant(canvas, tile, tree);
            } else {
                lamp(canvas, tile, dice);
            }
        }
    }
}

/// The ramparts of a fort along the edge of the tiles that are `on`, with a gate to the north and
/// one to the south, and a paved way round its yard.
pub(super) fn fort(canvas: &mut Canvas, bounds: Area, yard: Area, on: impl Fn(Tile) -> bool) {
    let (x, _) = bounds.middle();
    for tile in bounds.tiles().filter(|&tile| on(tile)) {
        canvas.lay(tile, Ground::Flagstone);
    }
    path(
        canvas,
        Area::new(x - 1, bounds.north, x + 1, yard.north - 1),
        Ground::Flagstone,
    );
    path(
        canvas,
        Area::new(x - 1, yard.south + 1, x + 1, bounds.south),
        Ground::Flagstone,
    );
    for tile in yard.grown(2).tiles().filter(|&tile| !yard.contains(tile)) {
        canvas.keep(tile);
    }
    let edge = |tile: Tile| !Area::around(tile, 1).tiles().all(&on);
    for tile in bounds.tiles().filter(|&tile| on(tile) && edge(tile)) {
        if canvas.is_free(tile) {
            canvas.stand(
                tile,
                palette::WALL[(tile.0 + tile.1) as usize % palette::WALL.len()],
            );
        }
    }
}

/// Wet ground: grass and rushes round pools, with a tree here and there.
pub(super) fn marsh(canvas: &mut Canvas, on: impl Fn(Tile) -> bool, dice: &mut Dice) {
    let all = canvas.area;
    for tile in all.tiles().filter(|&tile| on(tile)) {
        canvas.lay(tile, Ground::Grass);
    }
    // One pool to a square at most, so that there always is a way between two.
    const SQUARE: i32 = 12;
    for y in (all.north..=all.south).step_by(SQUARE as usize) {
        for x in (all.west..=all.east).step_by(SQUARE as usize) {
            let (wide, deep) = (dice.range(2, 4), dice.range(2, 4));
            let middle = (
                x + wide + 1 + dice.below(SQUARE - 2 * wide - 2),
                y + deep + 1 + dice.below(SQUARE - 2 * deep - 2),
            );
            let pool = Area::new(
                middle.0 - wide,
                middle.1 - deep,
                middle.0 + wide,
                middle.1 + deep,
            );
            let clear = |tile: Tile| on(tile) && canvas.is_free(tile);
            if !on(middle) || !dice.chance(700) || !pool.tiles().all(clear) {
                continue;
            }
            for tile in pool.tiles() {
                let (dx, dy) = (tile.0 - middle.0, tile.1 - middle.1);
                let far = dx * dx * 100 / (wide * wide) + dy * dy * 100 / (deep * deep);
                if far < 90 + dice.below(25) {
                    canvas.lay(tile, Ground::Water);
                    if dice.chance(60) {
                        canvas.put(tile, 0, art::LILY);
                    }
                }
            }
        }
    }
    for tile in all.tiles().filter(|&tile| on(tile)) {
        let by_the_water = Side::ALL
            .into_iter()
            .any(|side| canvas.ground(moved(tile, side, 1)) == Ground::Water);
        if canvas.ground(tile) == Ground::Grass {
            if dice.chance(if by_the_water { 550 } else { 60 }) {
                sow(canvas, tile, dice.pick(&art::RUSHES));
            } else if dice.chance(25) {
                plant(canvas, tile, dice.pick(&art::TREES));
            }
        }
    }
}

/// Lamps, trees and benches along the water.
pub(super) fn promenade(canvas: &mut Canvas, dice: &mut Dice) {
    for (x, y) in canvas.area.tiles() {
        if canvas.shore((x, y)) != 2 || !canvas.is_outdoors((x, y)) {
            continue;
        }
        match (x * 5 + y * 3).rem_euclid(29) {
            0 => {
                lamp(canvas, (x, y), dice);
            }
            7 | 15 => {
                plant(canvas, (x, y), art::TREES[1]);
            }
            22 => {
                stand_apart(canvas, (x, y), 0x0B2C);
            }
            _ => {}
        }
    }
}

/// What nobody built on, between the last blocks and the water: grass and trees.
pub(super) fn green(canvas: &mut Canvas, area: Area, open: impl Fn(Tile) -> bool, dice: &mut Dice) {
    for tile in area.tiles() {
        if open(tile) && canvas.is_outdoors(tile) && !canvas.is_kept(tile) {
            canvas.lay(tile, Ground::Grass);
            if dice.chance(50) {
                let id = dice.pick(&art::FLOWERS);
                sow(canvas, tile, id);
            }
        }
    }
    for y in (area.north..=area.south).step_by(5) {
        for x in (area.west..=area.east).step_by(5) {
            let tile = (x + dice.below(4), y + dice.below(4));
            if open(tile) && dice.chance(600) {
                plant(canvas, tile, dice.pick(&art::TREES));
            }
        }
    }
}
