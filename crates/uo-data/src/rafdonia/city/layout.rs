//! From a district's land to its streets, its blocks and the buildings on them (RFC-0040 §4).
//!
//! The streets are the chart's ([`crate::rafdonia::chart`]), narrower ones cut what they leave into
//! blocks ([`super::parcels`]), and a band along the water stays open all round. The district's
//! public buildings take the blocks nearest to its
//! square, houses and shops the next ones, and the rest becomes what the district is given to:
//! gardens, markets, yards, allotments.

use std::sync::Arc;

use super::BuildingKind;
use super::art::{self, RoofSet, WallSet};
use super::building::{Design, Raised, wall_in};
use super::canvas::{Area, Canvas, Dice, Ground, Side, Tile, biggest, moved};
use super::drawn::{Drawing, Turned};
use super::manifest::{Character, CityManifest, DistrictSpec, Paving, Program};
use super::outdoors::{self, Fence};
use super::parcels::{PROMENADE, Parcels};
use super::upstairs;
use crate::rafdonia::chart::Ward;
use crate::rafdonia::core::Core;

/// Width of the street round the square.
const RING: i32 = 6;
/// Open ground round a fort.
const ESPLANADE: i32 = 4;
/// Rows of garden before a house set back from the street.
const SETBACK: i32 = 3;

const SALT_BLOCK: u64 = 0x5BE0_CD19_137E_2179;
const SALT_HOUSE: u64 = 0xCBBB_9D5D_C105_9ED8;
const SALT_UPSTAIRS: u64 = 0x629A_292A_367C_D507;
const SALT_OUTDOORS: u64 = 0x629A_292A_367C_D507;
const SALT_SQUARE: u64 = 0x9159_015A_3070_DD17;

/// What the plan of a district starts from.
pub(super) struct Site<'a> {
    pub(super) seed: u64,
    pub(super) canvas: Canvas,
    pub(super) core: &'a Core,
    /// The heart of the district.
    pub(super) center: Tile,
    /// Half the side of a square that is there already.
    pub(super) plaza: Option<i32>,
    pub(super) spec: &'a DistrictSpec,
    pub(super) character: &'a Character,
    pub(super) manifest: &'a CityManifest,
    /// The buildings drawn for it.
    pub(super) drawn: Vec<(&'a Drawing, &'a [Arc<Turned>; 4])>,
}

/// A district laid out.
#[derive(Debug, Clone)]
pub(super) struct Plan {
    pub(super) canvas: Canvas,
    /// The storeys over it, the lowest first. What stands on them is among the pieces of `canvas`.
    pub(super) above: Vec<Canvas>,
    pub(super) buildings: Vec<Raised>,
    /// The gardens and other open places, with what each is.
    pub(super) places: Vec<(Program, Area)>,
    pub(super) square: Area,
}

/// What a block is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Public(BuildingKind),
    /// A building somebody drew, by its place among the district's.
    Drawn(usize),
    Open(Program),
}

struct Planner<'a> {
    site: Site<'a>,
    walls: Vec<&'static WallSet>,
    roofs: Vec<Option<&'static RoofSet>>,
    designs: Vec<Design>,
    /// Paths of beaten earth between two houses.
    alleys: Vec<Area>,
}

/// Lays out the district.
pub(super) fn plan(site: Site<'_>) -> Plan {
    let (walls, roofs) = (site.character.walls(), site.character.roofs());
    Planner {
        site,
        walls,
        roofs,
        designs: Vec::new(),
        alleys: Vec::new(),
    }
    .plan()
}

impl Planner<'_> {
    fn dice(&self, salt: u64, at: Tile) -> Dice {
        Dice::new(self.site.seed, salt, at)
    }

    fn plan(mut self) -> Plan {
        self.pave();
        let square = self.square_area();
        let forts = self.forts();
        let parcels = self.parcel_out(square, &forts);
        let mut blocks = parcels.blocks(&self.site.canvas, self.site.center);
        // A fort's yard comes first, so that the garrison is quartered there.
        blocks.splice(0..0, forts.iter().map(|&(_, yard)| yard));
        let uses = self.share_out(&blocks, forts.len());
        let graveyards = self.bury();
        let mut places = graveyards.clone();
        for (&block, &purpose) in blocks.iter().zip(&uses) {
            match purpose {
                Use::Public(kind) => self.public(kind, block),
                Use::Drawn(nth) => self.drawn(nth, block),
                Use::Open(Program::Terrace) => self.terrace(block),
                Use::Open(Program::Estate) => self.estate(block),
                Use::Open(program) => places.push((program, block)),
            }
        }
        self.open_shops();
        let (mut buildings, above) = self.raise();
        self.dress(square, &forts, &blocks, &uses, &buildings);
        self.dress_between(&parcels, &blocks, &graveyards);
        let canvas = &mut self.site.canvas;
        // From the ground up, so that each storey is furnished round what comes through its floor.
        let mut above = above.into_iter().map(Box::new);
        canvas.over = above.next();
        for building in &mut buildings {
            let at = building.step;
            building.furnish(canvas, &mut Dice::new(self.site.seed, SALT_HOUSE, at));
        }
        let mut furnished = Vec::new();
        let mut next = canvas.over.take();
        while let Some(mut storey) = next {
            let nth = storey.storey;
            storey.over = above.next();
            for building in buildings.iter().filter(|it| it.design.storeys > nth) {
                let at = building.design.at(2, nth);
                let mut dice = Dice::new(self.site.seed, SALT_UPSTAIRS, at);
                building.furnish_above(&mut storey, &mut dice);
            }
            canvas.pieces.append(&mut storey.pieces);
            next = storey.over.take();
            furnished.push(*storey);
        }
        Plan {
            canvas: self.site.canvas,
            above: furnished,
            buildings,
            places,
            square,
        }
    }

    fn street_ground(&self) -> Ground {
        match self.site.character.street {
            Paving::Cobbles => Ground::Cobbles,
            Paving::Flagstone => Ground::Flagstone,
            Paving::Dirt => Ground::Dirt,
        }
    }

    fn pave(&mut self) {
        let street = self.street_ground();
        let canvas = &mut self.site.canvas;
        for tile in canvas.area.tiles() {
            canvas.lay(tile, street);
            // A bridge's landing stays clear, and so does the way along the water to it.
            if canvas.shore(tile) == 1 {
                canvas.keep(tile);
            }
        }
    }

    /// The square round the heart of the district, or the plaza that is there.
    fn square_area(&self) -> Area {
        let center = self.site.center;
        if let Some(half) = self.site.plaza {
            return Area::around(center, half);
        }
        let mut dice = self.dice(SALT_SQUARE, center);
        let mut half = dice.range(13, 18);
        while half > 5
            && !Area::around(center, half + RING)
                .tiles()
                .all(|tile| self.site.canvas.shore(tile) > PROMENADE)
        {
            half -= 1;
        }
        Area::around(center, half)
    }

    fn ward(&self, (x, y): Tile) -> Ward {
        self.site.core.ward(x, y)
    }

    /// The land that is left once the streets, the square and the way along the water are out.
    fn parcel_out(&self, square: Area, forts: &[(Area, Area)]) -> Parcels {
        let canvas = &self.site.canvas;
        let ring = square.grown(RING);
        let free = |tile: Tile| {
            canvas.shore(tile) > PROMENADE
                && self.ward(tile) == Ward::Built
                && !ring.contains(tile)
                && !forts
                    .iter()
                    .any(|(fort, _)| fort.grown(ESPLANADE).contains(tile))
        };
        Parcels::new(canvas, self.site.seed, self.site.character.blocks, free)
    }

    /// The forts of the district: the bounds of each, and the yard inside its ramparts.
    fn forts(&self) -> Vec<(Area, Area)> {
        let all = self.site.canvas.area;
        let holds = |tile: Tile| self.ward(tile) == Ward::Fort && self.site.canvas.is_own(tile);
        let mut forts: Vec<(Area, Area)> = Vec::new();
        for start in all.tiles().filter(|&tile| holds(tile)) {
            if forts.iter().any(|(fort, _)| fort.contains(start)) {
                continue;
            }
            let mut fort = Area::around(start, 0);
            loop {
                let around = fort.grown(1).tiles().filter(|&tile| holds(tile));
                let wider = around.fold(fort, |fort, tile| fort.with(tile));
                if wider == fort {
                    break;
                }
                fort = wider;
            }
            if let Some(yard) = biggest(fort, holds) {
                // The curtain, and a way along it.
                forts.push((fort, yard.grown(-3)));
            }
        }
        forts
    }

    /// The parts of the city's graveyard, when this is its district.
    fn bury(&self) -> Vec<(Program, Area)> {
        let canvas = &self.site.canvas;
        let holds = |tile: Tile| canvas.is_own(tile) && self.ward(tile) == Ward::Graves;
        let Some(all) = biggest(canvas.area, holds).filter(|all| all.short_side() >= 40) else {
            return Vec::new();
        };
        // Two avenues cross in the middle.
        let (x, y) = all.middle();
        [
            Area::new(all.west, all.north, x - 3, y - 3),
            Area::new(x + 3, all.north, all.east, y - 3),
            Area::new(all.west, y + 3, x - 3, all.south),
            Area::new(x + 3, y + 3, all.east, all.south),
        ]
        .map(|part| (Program::Graveyard, part))
        .to_vec()
    }

    /// What each block is for.
    /// The first `forts` blocks are the yards of forts, each with a barracks of the district's.
    fn share_out(&self, blocks: &[Area], forts: usize) -> Vec<Use> {
        let mut uses: Vec<Option<Use>> = vec![None; blocks.len()];
        uses[..forts].fill(Some(Use::Public(BuildingKind::Barracks)));
        let mut quartered = forts;
        for &kind in &self.site.spec.public {
            if kind == BuildingKind::Barracks && quartered > 0 {
                quartered -= 1;
                continue;
            }
            let Some([front, deep]) = self.site.manifest.building(kind).and_then(|it| it.size)
            else {
                continue;
            };
            let holds = |block: &Area, front: i32, deep: i32| {
                let holds = |w: i32, h: i32| block.width() >= w && block.height() >= h;
                holds(front, deep) || holds(deep, front)
            };
            let empty = |index: &usize| uses[*index].is_none();
            let place = (0..blocks.len())
                .filter(empty)
                .find(|&index| holds(&blocks[index], front + 5, deep + 7))
                // Too big for every block left: it takes the biggest and shrinks to it.
                .or_else(|| {
                    (0..blocks.len())
                        .filter(empty)
                        .max_by_key(|&index| blocks[index].short_side())
                });
            if let Some(index) = place {
                uses[index] = Some(Use::Public(kind));
            }
        }
        for (nth, (drawing, _)) in self.site.drawn.iter().enumerate() {
            let (front, deep) = drawing.size();
            let holds = |block: &Area| {
                let holds = |w: i32, h: i32| block.width() >= w && block.height() >= h;
                holds(front + 3, deep + 5) && holds(deep + 5, front + 3)
            };
            // The smallest block that holds it whichever way it looks, or else the biggest.
            let empty = (0..blocks.len()).filter(|&index| uses[index].is_none());
            let place = empty.min_by_key(|&index| {
                let block = &blocks[index];
                let side = block.short_side();
                (
                    !holds(block),
                    if holds(block) { side } else { -side },
                    index,
                )
            });
            if let Some(index) = place {
                uses[index] = Some(Use::Drawn(nth));
            }
        }
        // The shops need houses to be in.
        let mut rows = 2 + self.site.spec.trades.len() / 3;
        for (index, block) in blocks.iter().enumerate() {
            if uses[index].is_none() && rows > 0 && block.short_side() >= 14 {
                uses[index] = Some(Use::Open(Program::Terrace));
                rows -= 1;
            }
        }
        let mix = &self.site.character.mix;
        let total: u64 = mix.values().sum();
        let mut dice = self.dice(SALT_BLOCK, self.site.center);
        blocks
            .iter()
            .zip(uses)
            .map(|(block, purpose)| {
                let mut roll = u64::from(dice.below(total as i32) as u32);
                purpose.unwrap_or_else(|| {
                    let drawn = mix.iter().find_map(|(&program, &weight)| {
                        if roll < weight {
                            return Some(program);
                        }
                        roll -= weight;
                        None
                    });
                    let program = match drawn.unwrap_or(Program::Garden) {
                        Program::Estate if block.short_side() < 27 => Program::Terrace,
                        Program::Market | Program::Yard | Program::Graveyard
                            if block.short_side() < 14 =>
                        {
                            Program::Garden
                        }
                        program => program,
                    };
                    Use::Open(program)
                })
            })
            .collect()
    }

    /// The look of a house: mostly its block's, sometimes its own.
    fn look(&self, block: Area, dice: &mut Dice) -> (&'static WallSet, Option<&'static RoofSet>) {
        let mut shared = self.dice(SALT_HOUSE, (block.west, block.north));
        let common = (shared.pick(&self.walls), shared.pick(&self.roofs));
        let own = (dice.pick(&self.walls), dice.pick(&self.roofs));
        (
            if dice.chance(550) { common.0 } else { own.0 },
            if dice.chance(700) { common.1 } else { own.1 },
        )
    }

    fn floor(kind: BuildingKind, dice: &mut Dice) -> [u16; 4] {
        use BuildingKind as Kind;
        match kind {
            Kind::Temple | Kind::Baths | Kind::Bank | Kind::Exchange => {
                dice.pick(&[art::FLOOR_SANDSTONE, art::FLOOR_BLUE, art::FLOOR_PAVERS])
            }
            Kind::Stable | Kind::Smithy | Kind::Warehouse | Kind::Barracks => art::FLOOR_PAVERS,
            Kind::Bakery | Kind::Apothecary => dice.pick(&[art::FLOOR_RED, art::FLOOR_BRICK]),
            Kind::House => dice.pick(&[
                art::FLOOR_LIGHT_WOOD,
                art::FLOOR_DARK_WOOD,
                art::FLOOR_BRICK,
                art::FLOOR_PAVERS,
            ]),
            _ => dice.pick(&[art::FLOOR_LIGHT_WOOD, art::FLOOR_DARK_WOOD]),
        }
    }

    fn design(
        &self,
        kind: BuildingKind,
        lot: Area,
        front: Side,
        block: Area,
        dice: &mut Dice,
    ) -> Design {
        let (wall, roof) = self.look(block, dice);
        let upper = dice.chance(self.site.character.upper);
        Design {
            kind,
            lot,
            wing: None,
            front,
            storeys: kind.storeys().unwrap_or(1 + i32::from(upper)),
            wall,
            roof: if kind.is_tower() { None } else { roof },
            floor: Self::floor(kind, dice),
            back_door: false,
            drawn: None,
        }
    }

    /// A row of houses along one side of `block`, from `from` to `to` along it, their backs at
    /// most `room` tiles in.
    fn row(&mut self, block: Area, front: Side, (from, to): (i32, i32), room: i32, court: i32) {
        let character = self.site.character;
        let ([narrow, wide], [shallow, deepest]) = (character.lots, character.depths);
        let deepest = deepest.min(room);
        if deepest < shallow {
            return;
        }
        let mut dice = self.dice(
            SALT_BLOCK,
            (block.west * 5 + from, block.north * 5 + front as i32),
        );
        let (across, mut at) = (front.is_across(), from);
        while to - at + 1 >= narrow {
            let left = to - at + 1;
            let mut long = dice.range(narrow, wide);
            if left - long < narrow {
                // The last one takes what is left, unless that is too much for one house.
                long = if left <= wide + 3 {
                    left
                } else {
                    left - narrow
                };
            }
            let set_back = room - deepest >= SETBACK && dice.chance(character.setback);
            let back = if set_back { SETBACK } else { 0 };
            let deep = dice.range(shallow, deepest);
            let (a, b) = (at, at + long - 1);
            let lot = match front {
                Side::North => {
                    let y = block.north + 1 + back;
                    Area::new(a, y, b, y + deep - 1)
                }
                Side::South => {
                    let y = block.south - back;
                    Area::new(a, y - deep + 1, b, y)
                }
                Side::West => {
                    let x = block.west + 1 + back;
                    Area::new(x, a, x + deep - 1, b)
                }
                Side::East => {
                    let x = block.east - back;
                    Area::new(x - deep + 1, a, x, b)
                }
            };
            let mut design = self.design(BuildingKind::House, lot, front, block, &mut dice);
            design.back_door = court >= 4 && dice.chance(600);
            if court >= 14 && long >= 9 && dice.chance(330) {
                let (length, width) = (dice.range(4, 5), dice.range(5, long - 4));
                let first = if dice.chance(500) { a } else { b - width + 1 };
                let last = first + width - 1;
                design.wing = Some(match front {
                    Side::North => Area::new(first, lot.south + 1, last, lot.south + length),
                    Side::South => Area::new(first, lot.north - length, last, lot.north - 1),
                    Side::West => Area::new(lot.east + 1, first, lot.east + length, last),
                    Side::East => Area::new(lot.west - length, first, lot.west - 1, last),
                });
            }
            self.designs.push(design);
            at += long;
            if dice.chance(character.alley) && to - at + 1 >= narrow + 3 {
                self.alleys.push(if across {
                    Area::new(at, block.north, at + 1, block.south)
                } else {
                    Area::new(block.west, at, block.east, at + 1)
                });
                at += 3;
            }
        }
    }

    /// Houses side by side round a courtyard, or one row of them on a narrow block.
    fn terrace(&mut self, block: Area) {
        let first = self.designs.len();
        self.rows(block);
        // A wing never closes the courtyard: it stays clear of whatever faces it.
        let built = &mut self.designs[first..];
        for index in 0..built.len() {
            let Some(wing) = built[index].wing else {
                continue;
            };
            let front = built[index].front;
            let crowded = built.iter().enumerate().any(|(other, it)| {
                let near = |area: Area| !wing.grown(4).meet(&area).is_empty();
                other != index && it.front != front && (near(it.lot) || it.wing.is_some_and(near))
            });
            if crowded {
                built[index].wing = None;
            }
        }
    }

    fn rows(&mut self, block: Area) {
        let [shallow, deepest] = self.site.character.depths;
        // Rooms start one tile in: the walls of the north and west sides stand before them.
        let (w, h) = (block.width() - 1, block.height() - 1);
        let across = w >= h;
        let (long, short) = (w.max(h), w.min(h));
        let ends = if across {
            (block.west + 1, block.east)
        } else {
            (block.north + 1, block.south)
        };
        let sides = if across {
            [Side::North, Side::South]
        } else {
            [Side::West, Side::East]
        };
        if short < 2 * shallow + 5 {
            // Whichever way the street with more light on it is.
            self.row(block, sides[1], ends, short, short - deepest);
            return;
        }
        let depth = (short - 5) / 2;
        let court = short - 2 * depth.min(deepest);
        for side in sides {
            self.row(block, side, ends, depth.min(deepest + SETBACK), court);
        }
        // Houses across the ends too, when the courtyard is long and wide enough, with a way
        // in at each corner.
        let gap = depth.min(deepest + SETBACK) + 4;
        let free = short - 2 * gap;
        if free >= self.site.character.lots[0] && long >= 2 * deepest + short / 2 {
            let (from, to) = if across {
                (block.north + 1 + gap, block.south - gap)
            } else {
                (block.west + 1 + gap, block.east - gap)
            };
            let ends = if across {
                [Side::West, Side::East]
            } else {
                [Side::North, Side::South]
            };
            for side in ends {
                self.row(block, side, (from, to), deepest, 0);
            }
        }
    }

    /// The side of the block that looks at the square, or the next best that is long enough.
    fn facing(&self, block: Area, front: i32, deep: i32) -> Option<Side> {
        let ((x, y), center) = (block.middle(), self.site.center);
        let (dx, dy) = (center.0 - x, center.1 - y);
        let vertical = if dy < 0 { Side::North } else { Side::South };
        let horizontal = if dx < 0 { Side::West } else { Side::East };
        let order = if dx.abs() > dy.abs() {
            [horizontal, vertical, Side::South, Side::East]
        } else {
            [vertical, horizontal, Side::South, Side::East]
        };
        order.into_iter().find(|side| {
            let (w, h) = if side.is_across() {
                (front, deep)
            } else {
                (deep, front)
            };
            block.width() > w && block.height() > h
        })
    }

    /// A lot `front` wide and `deep` in the middle of one side of `block`, `back` tiles in.
    fn lot(block: Area, side: Side, front: i32, deep: i32, back: i32) -> Area {
        let (x, y) = block.middle();
        let (a, b) = if side.is_across() {
            (x - front / 2, x - front / 2 + front - 1)
        } else {
            (y - front / 2, y - front / 2 + front - 1)
        };
        match side {
            Side::North => {
                let y = block.north + 1 + back;
                Area::new(a, y, b, y + deep - 1)
            }
            Side::South => {
                let y = block.south - back;
                Area::new(a, y - deep + 1, b, y)
            }
            Side::West => {
                let x = block.west + 1 + back;
                Area::new(x, a, x + deep - 1, b)
            }
            Side::East => {
                let x = block.east - back;
                Area::new(x - deep + 1, a, x, b)
            }
        }
    }

    /// A public building behind a forecourt, and houses at its back when the block is deep.
    fn public(&mut self, kind: BuildingKind, block: Area) {
        let Some([front, deep]) = self.site.manifest.building(kind).and_then(|it| it.size) else {
            return;
        };
        let mut dice = self.dice(SALT_BLOCK, (block.west, block.north));
        let side = self.facing(block, front + 3, deep + 5);
        let (side, front, deep) = side.map_or_else(
            || {
                let least = block.short_side();
                let side = self
                    .facing(block, least - 1, least - 1)
                    .unwrap_or(Side::South);
                (side, front.min(least - 3), deep.min(least - 5))
            },
            |side| (side, front, deep),
        );
        let design = |planner: &Self, lot: Area, dice: &mut Dice| {
            let mut design = planner.design(kind, lot, side, block, dice);
            design.back_door = !kind.is_tower();
            design
        };
        self.with_forecourt(block, (side, front, deep), &mut dice, design);
    }

    /// The building `nth` of those drawn for the district, as a public one stands.
    fn drawn(&mut self, nth: usize, block: Area) {
        let (drawing, turned) = self.site.drawn[nth];
        let (front, deep) = drawing.size();
        let Some(side) = self.facing(block, front + 1, deep + 3) else {
            return;
        };
        let mut dice = self.dice(SALT_BLOCK, (block.west, block.north));
        let read = &turned[side as usize];
        let design = |planner: &Self, lot: Area, dice: &mut Dice| {
            let mut design = planner.design(drawing.kind, lot, side, block, dice);
            design.wall = drawing.wall().unwrap_or(design.wall);
            design.roof = drawing.roof().unwrap_or(design.roof);
            design.storeys = read.storeys.len() as i32;
            design.drawn = Some(Arc::clone(read));
            design
        };
        self.with_forecourt(block, (side, front, deep), &mut dice, design);
    }

    /// A building of its own size behind a forecourt, and houses at its back when the block is
    /// deep.
    fn with_forecourt(
        &mut self,
        block: Area,
        (side, front, deep): (Side, i32, i32),
        dice: &mut Dice,
        design: impl FnOnce(&Self, Area, &mut Dice) -> Design,
    ) {
        let depth = if side.is_across() {
            block.height()
        } else {
            block.width()
        };
        let forecourt = ((depth - deep) / 2).clamp(2, 6);
        let lot = Self::lot(block, side, front, deep, forecourt);
        let design = design(self, lot, dice);
        self.designs.push(design);
        let left = depth - forecourt - deep - 2;
        let [shallow, _] = self.site.character.depths;
        if left >= shallow + 6 {
            let far = match side {
                Side::North => Side::South,
                Side::South => Side::North,
                Side::West => Side::East,
                Side::East => Side::West,
            };
            let ends = if side.is_across() {
                (block.west + 1, block.east)
            } else {
                (block.north + 1, block.south)
            };
            self.row(block, far, ends, left - 5, 5);
        }
    }

    /// One great house with a wing, in its garden.
    fn estate(&mut self, block: Area) {
        let mut dice = self.dice(SALT_BLOCK, (block.west, block.north));
        let side = self.facing(block, 20, 20).unwrap_or(Side::South);
        let (wide, deep) = if side.is_across() {
            (block.width(), block.height())
        } else {
            (block.height(), block.width())
        };
        let front = (wide - 8).min(dice.range(18, 24));
        let depth = dice.range(10, 12).min(deep - 16);
        let back = ((deep - depth) / 3).clamp(5, 9);
        let lot = Self::lot(block, side, front, depth, back);
        let mut design = self.design(BuildingKind::Manor, lot, side, block, &mut dice);
        design.back_door = true;
        let length = (deep - back - depth - 6).clamp(0, 9);
        if length >= 5 {
            let width = dice.range(6, 9);
            let west = dice.chance(500);
            let along = |from: i32, to: i32| {
                if west {
                    (from, from + width - 1)
                } else {
                    (to - width + 1, to)
                }
            };
            design.wing = Some(match side {
                Side::North | Side::South => {
                    let (a, b) = along(lot.west, lot.east);
                    if side == Side::North {
                        Area::new(a, lot.south + 1, b, lot.south + length)
                    } else {
                        Area::new(a, lot.north - length, b, lot.north - 1)
                    }
                }
                Side::West | Side::East => {
                    let (a, b) = along(lot.north, lot.south);
                    if side == Side::West {
                        Area::new(lot.east + 1, a, lot.east + length, b)
                    } else {
                        Area::new(lot.west - length, a, lot.west - 1, b)
                    }
                }
            });
        }
        self.designs.push(design);
    }

    /// Turns the houses nearest to the square into the district's shops, no two side by side.
    fn open_shops(&mut self) {
        let center = self.site.center;
        let mut houses: Vec<usize> = (0..self.designs.len())
            .filter(|&index| {
                let it = &self.designs[index];
                let long = if it.front.is_across() {
                    it.lot.width()
                } else {
                    it.lot.height()
                };
                it.kind == BuildingKind::House && it.drawn.is_none() && long >= 8
            })
            .collect();
        houses.sort_by_key(|&index| {
            let (x, y) = self.designs[index].lot.middle();
            let (dx, dy) = (x - center.0, y - center.1);
            (dx * dx + dy * dy, index)
        });
        let mut taken: Vec<Area> = Vec::new();
        for &kind in &self.site.spec.trades {
            let apart = |index: &usize| {
                let lot = self.designs[*index].lot;
                let near = |other: &Area| !lot.meet(&other.grown(3)).is_empty();
                !taken.contains(&lot) && !taken.iter().any(near)
            };
            let free = |index: &usize| !taken.contains(&self.designs[*index].lot);
            let place = houses
                .iter()
                .copied()
                .find(apart)
                .or_else(|| houses.iter().copied().find(free));
            let Some(index) = place else { return };
            let design = &mut self.designs[index];
            taken.push(design.lot);
            design.kind = kind;
            design.wing = None;
            let mut dice = Dice::new(self.site.seed, SALT_HOUSE, design.lot.middle());
            design.floor = Self::floor(kind, &mut dice);
        }
    }

    /// Lays every building out, walls them in and roofs them.
    fn raise(&mut self) -> (Vec<Raised>, Vec<Canvas>) {
        let canvas = &mut self.site.canvas;
        let mut buildings = Vec::with_capacity(self.designs.len());
        for (number, design) in (1..).zip(self.designs.drain(..)) {
            let mut dice = Dice::new(
                self.site.seed,
                SALT_HOUSE,
                (design.lot.west, design.lot.north),
            );
            buildings.push(Raised::lay_out(canvas, design, number, &mut dice));
        }
        wall_in(canvas, &buildings);
        let seed = self.site.seed;
        let above = upstairs::raise(canvas, &mut buildings, |at| {
            Dice::new(seed, SALT_UPSTAIRS, at)
        });
        for building in &buildings {
            building.dig_pool(canvas);
            let lot = building.design.lot;
            let mut dice = Dice::new(self.site.seed, SALT_HOUSE, (lot.east, lot.south));
            building.cover(canvas, &mut dice);
            if let Some((tile, _)) = building.sign {
                canvas.make_solid(tile);
            }
        }
        (buildings, above)
    }

    /// The square, the forts and the blocks out of doors.
    fn dress(
        &mut self,
        square: Area,
        forts: &[(Area, Area)],
        blocks: &[Area],
        uses: &[Use],
        buildings: &[Raised],
    ) {
        let (seed, spec) = (self.site.seed, self.site.character);
        let hedged = spec.street == Paving::Flagstone;
        let harbour = self.site.spec.public.contains(&BuildingKind::Warehouse);
        let plaza = self.site.plaza.is_some();
        let canvas = &mut self.site.canvas;
        let dice = |at: Tile| Dice::new(seed, SALT_OUTDOORS, at);
        if plaza {
            outdoors::plaza(canvas, square, &mut dice(square.middle()));
        } else {
            outdoors::square(canvas, square, &mut dice(square.middle()));
        }
        let core = self.site.core;
        for &(fort, yard) in forts {
            let on = |(x, y): Tile| core.ward(x, y) == Ward::Fort;
            outdoors::fort(canvas, fort, yard, on);
        }
        for (block, purpose) in blocks.iter().zip(uses) {
            let block = *block;
            let dice = &mut dice((block.west, block.north));
            match purpose {
                Use::Public(_) | Use::Drawn(_) => {
                    grass(canvas, block);
                    // The forecourt.
                    let public = |it: &&Raised| {
                        let kind = it.design.kind;
                        (it.design.drawn.is_some() || !(kind.is_home() || kind.is_trade()))
                            && block.contains(it.design.lot.middle())
                    };
                    if let Some(it) = buildings.iter().find(public) {
                        forecourt(canvas, block, it, dice);
                    }
                    outdoors::grounds(canvas, block, dice);
                }
                Use::Open(Program::Terrace) => {
                    grass(canvas, block);
                    for alley in &self.alleys {
                        let alley = alley.meet(&block);
                        for tile in alley.tiles() {
                            if canvas.is_outdoors(tile) {
                                canvas.lay(tile, Ground::Dirt);
                                canvas.keep(tile);
                            }
                        }
                    }
                    for it in buildings {
                        if block.contains(it.design.lot.middle()) {
                            front_garden(canvas, block, it, hedged, dice);
                        }
                    }
                    let fence = if hedged { Fence::Hedge } else { Fence::Wood };
                    close(canvas, block, fence);
                    outdoors::courtyard(canvas, block.grown(-spec.depths[0]), dice);
                }
                Use::Open(Program::Estate) => {
                    grass(canvas, block);
                    let manor = |it: &&Raised| {
                        it.design.kind == BuildingKind::Manor
                            && block.contains(it.design.lot.middle())
                    };
                    if let Some(it) = buildings.iter().find(manor) {
                        forecourt(canvas, block, it, dice);
                    }
                    Fence::Hedge.round(canvas, block);
                    outdoors::grounds(canvas, block, dice);
                }
                Use::Open(Program::Garden) => outdoors::garden(canvas, block, dice),
                Use::Open(Program::Market) => outdoors::market(canvas, block, dice),
                Use::Open(Program::Yard) => outdoors::yard(canvas, block, dice, harbour),
                Use::Open(Program::Allotment) => outdoors::allotment(canvas, block, dice),
                Use::Open(Program::Graveyard) => outdoors::graveyard(canvas, block, dice),
            }
        }
    }

    /// The streets, the graveyards, the marshes and what else nobody built on.
    fn dress_between(
        &mut self,
        parcels: &Parcels,
        blocks: &[Area],
        graveyards: &[(Program, Area)],
    ) {
        let (seed, core) = (self.site.seed, self.site.core);
        let dice = |at: Tile| Dice::new(seed, SALT_OUTDOORS, at);
        let set_aside = |ward: Ward| move |(x, y): Tile| core.ward(x, y) == ward;
        let canvas = &mut self.site.canvas;
        let streets = core.chart().streets.iter();
        for (index, street) in (0..).zip(streets) {
            let on = |(x, y): Tile| core.ward(x, y) == Ward::Street;
            outdoors::avenue(canvas, street, on, &mut dice((index, index)));
        }
        for street in &parcels.streets {
            let area = street.area;
            let on = |tile: Tile| parcels.is_in(street, tile);
            outdoors::street(canvas, area, on, &mut dice((area.west, area.north)));
        }
        for part in &parcels.parts {
            let area = part.area;
            let near: Vec<Area> = blocks
                .iter()
                .filter(|block| !block.meet(&area).is_empty())
                .map(|block| block.grown(1))
                .collect();
            let open = |tile: Tile| {
                parcels.is_in(part, tile) && !near.iter().any(|block| block.contains(tile))
            };
            outdoors::green(canvas, area, open, &mut dice((area.east, area.south)));
        }
        let graves = set_aside(Ward::Graves);
        for &(_, part) in graveyards {
            outdoors::graveyard(canvas, part, &mut dice((part.west, part.north)));
        }
        let open = |tile: Tile| {
            graves(tile)
                && !graveyards
                    .iter()
                    .any(|(_, part)| part.grown(3).contains(tile))
        };
        let all = canvas.area;
        outdoors::green(canvas, all, open, &mut dice((all.east, all.north)));
        outdoors::marsh(
            canvas,
            set_aside(Ward::Marsh),
            &mut dice((all.west, all.south)),
        );
        outdoors::promenade(canvas, &mut dice(self.site.center));
    }
}

fn grass(canvas: &mut Canvas, block: Area) {
    for tile in block.tiles() {
        if canvas.is_outdoors(tile) {
            canvas.lay(tile, Ground::Grass);
        }
    }
}

/// The way from a door to the edge of the block, paved.
fn way_in(canvas: &mut Canvas, block: Area, it: &Raised, ground: Ground) -> Vec<Tile> {
    let front = it.design.front;
    let mut way = Vec::new();
    let mut tile = it.step;
    while block.contains(tile) {
        way.push(tile);
        tile = moved(tile, front, 1);
    }
    for &tile in &way {
        canvas.lay(tile, ground);
        canvas.keep(tile);
    }
    way
}

/// A strip of garden before a house set back from the street.
fn front_garden(canvas: &mut Canvas, block: Area, it: &Raised, hedged: bool, dice: &mut Dice) {
    let way = way_in(canvas, block, it, Ground::Flagstone);
    if way.len() < SETBACK as usize {
        return;
    }
    let (front, lot) = (it.design.front, it.design.lot);
    let fenced = dice.chance(600);
    let flower = dice.pick(&art::FLOWERS);
    let along = if front.is_across() {
        lot.west..=lot.east
    } else {
        lot.north..=lot.south
    };
    for at in along {
        let on = |tile: Tile| {
            if front.is_across() {
                (at, tile.1)
            } else {
                (tile.0, at)
            }
        };
        let (by_the_wall, by_the_street) = (on(way[0]), on(way[SETBACK as usize - 1]));
        if canvas.is_free(by_the_wall) && at % 2 == 0 {
            canvas.put(by_the_wall, 0, flower);
        }
        if fenced {
            let fence = if hedged { Fence::Hedge } else { Fence::Wood };
            fence.stand(canvas, by_the_street, front.is_across());
        }
    }
}

/// Paves the ground before a public building and flanks the way to its door.
fn forecourt(canvas: &mut Canvas, block: Area, it: &Raised, dice: &mut Dice) {
    let (front, lot) = (it.design.front, it.design.lot);
    let way = way_in(canvas, block, it, Ground::Flagstone);
    let wide = if front.is_across() {
        (lot.west - 1, lot.east)
    } else {
        (lot.north - 1, lot.south)
    };
    for &tile in &way {
        for at in wide.0..=wide.1 {
            let tile = if front.is_across() {
                (at, tile.1)
            } else {
                (tile.0, at)
            };
            if canvas.is_outdoors(tile) {
                canvas.lay(tile, Ground::Flagstone);
            }
        }
    }
    for tile in &way {
        let beside = if front.is_across() {
            (tile.0 + 1, tile.1)
        } else {
            (tile.0, tile.1 + 1)
        };
        canvas.keep(beside);
    }
    if let Some(&tile) = way.get(2) {
        for apart in [2, 6] {
            outdoors::flank(canvas, tile, front, apart, dice);
        }
    }
}

/// Fences the gaps between the houses at the edge of a block, with a gate in the middle of each
/// side.
fn close(canvas: &mut Canvas, block: Area, fence: Fence) {
    let (x, y) = block.middle();
    for gate in [
        Area::new(x - 1, block.north, x + 1, block.north + 1),
        Area::new(x - 1, block.south - 1, x + 1, block.south),
        Area::new(block.west, y - 1, block.west + 1, y + 1),
        Area::new(block.east - 1, y - 1, block.east, y + 1),
    ] {
        for tile in gate.tiles() {
            canvas.keep(tile);
        }
    }
    for tile in block.rim() {
        let along_x = tile.1 == block.north || tile.1 == block.south;
        fence.stand(canvas, tile, along_x);
    }
}
