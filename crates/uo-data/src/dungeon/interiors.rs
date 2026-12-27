//! What a chamber looks like inside (RFC-0040 §6): a stamp names what the place is, and the
//! chamber's name draws one of the forms such a place takes. The manifest alone says how a chamber
//! looks: its walls, its rooms, its water and what lies about are the same every cycle, so people
//! learn the place. Only the ways to the tunnels, which are new each cycle, are cut anew.
//!
//! A form only says which tiles are rock. Whatever it says, the middle and the places a portal may
//! stand on are then cleared, and what they do not lead to is filled in; last, a way is cut
//! from the mouth of every tunnel that needs one: so every tile of floor is one walk from any other. What
//! lies about is put down one by one with clear floor all round, which never cuts a way, whatever a
//! client's files let people walk over.

use std::collections::VecDeque;
use std::sync::OnceLock;

use super::synth::palette;
use crate::procgen::hash;

/// A tile of the chamber, from its north-west corner.
type Tile = (i32, i32);

/// Chambers smaller than this on a side stay bare.
const LEAST_SIDE: i32 = 48;
/// Clear floor round the middle, where nests, ways down and the Monument stand.
const CLEARING: i32 = 12;
/// Clear floor round a place a portal may stand on.
const PORTAL_CLEARING: i32 = 4;
/// Half the width of the way from a tunnel to the middle.
const WAY: i32 = 2;
/// How much longer than the straight walk the one from a tunnel to the middle may be: three times
/// for every two.
const LONGEST: (i32, i32) = (3, 2);

/// A cave this big is worth a way to it.
const CAVE: usize = 120;

const SALT_FORM: u64 = 0x6A09_E667_F3BC_C908;
const SALT_NOISE: u64 = 0xBB67_AE85_84CA_A73B;
const SALT_DICE: u64 = 0x3C6E_F372_FE94_F82B;
const SALT_LITTER: u64 = 0x5F1D_36F1_510E_527F;

/// What a chamber is, by the name of its stamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stamp {
    Landing,
    Warren,
    Gallery,
    Lake,
    Hollow,
    Crypt,
    Den,
    Hall,
}

impl Stamp {
    /// The stamp `name` stands for, whatever its version; `None` for one nobody drew yet.
    fn of(name: &str) -> Option<Self> {
        let name = name.rsplit_once("_v").map_or(name, |(name, _)| name);
        Some(match name {
            "landing" => Self::Landing,
            "goblin_warren" => Self::Warren,
            "crystal_gallery" => Self::Gallery,
            "crystal_lake" => Self::Lake,
            "gnome_hollow" => Self::Hollow,
            "ghoul_crypt" => Self::Crypt,
            "bladewolf_den" => Self::Den,
            "monument" | "castellan_hall" => Self::Hall,
            _ => return None,
        })
    }

    /// The forms it takes; each chamber has one of them.
    const fn forms(self) -> &'static [Form] {
        match self {
            Self::Landing => &[Form::Grotto, Form::Cavern],
            Self::Warren => &[Form::Rooms, Form::Diggings, Form::Cavern],
            Self::Gallery => &[Form::Grotto, Form::Ridges, Form::Cavern],
            Self::Lake => &[Form::Grotto],
            Self::Hollow => &[Form::Diggings, Form::Rooms],
            Self::Crypt => &[Form::Cells, Form::Rooms],
            Self::Den => &[Form::Ridges, Form::Cavern],
            Self::Hall => &[Form::Hall],
        }
    }

    /// Its ground, and what shows through it in patches.
    const fn grounds(self) -> [&'static [u16; 4]; 2] {
        match self {
            Self::Landing | Self::Gallery => [&palette::STONE_FLOOR, &palette::STONE_FLOOR],
            Self::Warren => [&palette::DIRT_FLOOR, &palette::STONE_FLOOR],
            Self::Lake => [&palette::STONE_FLOOR, &palette::SAND_FLOOR],
            Self::Hollow => [&palette::DIRT_FLOOR, &palette::MOSS_FLOOR],
            Self::Crypt => [&palette::ANCHOR_FLOOR, &palette::STONE_FLOOR],
            Self::Den => [&palette::STONE_FLOOR, &palette::DIRT_FLOOR],
            Self::Hall => [&palette::ANCHOR_FLOOR, &palette::ANCHOR_FLOOR],
        }
    }

    /// What lies about: how many in a thousand tiles, and its looks.
    const fn litter(self) -> &'static [(u64, &'static [u16])] {
        match self {
            Self::Landing => &[(7, &STALAGMITES), (9, &MUSHROOMS), (3, &FERNS)],
            Self::Warren => &[(5, &CAMP), (6, &BONES), (4, &STALAGMITES)],
            Self::Gallery => &[(26, &CRYSTALS), (4, &STALAGMITES)],
            Self::Lake => &[(9, &CRYSTALS), (5, &STALAGMITES), (6, &FERNS)],
            Self::Hollow => &[(24, &MUSHROOMS), (5, &WORKSHOP), (4, &STALAGMITES)],
            Self::Crypt => &[(9, &GRAVES), (12, &BONES), (3, &WEBS)],
            Self::Den => &[(10, &STALAGMITES), (8, &BONES)],
            Self::Hall => &[(3, &BRAZIERS), (3, &STATUES)],
        }
    }
}

const STALAGMITES: [u16; 7] = [0x08E0, 0x08E1, 0x08E4, 0x08E5, 0x08E7, 0x08E9, 0x08EA];
const CRYSTALS: [u16; 12] = [
    0x2206, 0x2207, 0x2208, 0x220A, 0x220B, 0x220C, 0x2210, 0x2212, 0x2214, 0x221A, 0x2220, 0x2224,
];
const MUSHROOMS: [u16; 8] = [
    0x0D0C, 0x0D0D, 0x0D0E, 0x0D0F, 0x0D10, 0x0D11, 0x0D12, 0x0D13,
];
const FERNS: [u16; 4] = [0x0C9F, 0x0CA0, 0x0CA2, 0x0CA4];
const BONES: [u16; 6] = [0x0ECA, 0x0ECB, 0x0ECC, 0x0ECD, 0x0ECE, 0x0ED2];
const WEBS: [u16; 4] = [0x0EE3, 0x0EE4, 0x0EE5, 0x0EE6];
const GRAVES: [u16; 6] = [0x0ED4, 0x0ED5, 0x1165, 0x1167, 0x1169, 0x116B];
/// Crates, barrels, hay and sacks: what goblins carry home.
const CAMP: [u16; 8] = [
    0x0E3C, 0x0E3D, 0x0E7E, 0x0FAE, 0x0E77, 0x0F34, 0x0F36, 0x1039,
];
/// Crates and barrels, and a lamp to dig by.
const WORKSHOP: [u16; 6] = [0x0E3E, 0x0E3F, 0x0FAE, 0x0E77, 0x0B22, 0x0B24];
const BRAZIERS: [u16; 1] = [0x0E31];
const STATUES: [u16; 4] = [0x139A, 0x139B, 0x1224, 0x1225];

/// A way a chamber's rock lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    /// One wide cave with ragged walls and pillars of rock.
    Grotto,
    /// Caves that run into each other.
    Cavern,
    /// Round rooms joined by short tunnels.
    Rooms,
    /// Galleries that somebody dug after a seam.
    Diggings,
    /// Rows of cells along passages.
    Cells,
    /// Long ridges of rock with lanes between.
    Ridges,
    /// A built hall, its corners cut and its roof on pillars.
    Hall,
}

/// What a tile of the chamber is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Rock,
    Floor,
    /// The second of the chamber's grounds.
    Patch,
    Water,
}

/// A chamber's inside, drawn the first time something asks for it.
#[derive(Debug, Clone)]
pub(super) struct Interior {
    west: u16,
    north: u16,
    size: (i32, i32),
    stamp: Stamp,
    seed: u64,
    /// Where each of the cycle's tunnels comes in.
    mouths: Vec<Tile>,
    /// Places a portal may stand on.
    portals: Vec<Tile>,
    drawn: OnceLock<Drawn>,
}

/// The same chamber drawn: its cells row by row, and what stands on them in the same order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Drawn {
    cells: Vec<Cell>,
    things: Vec<(u32, u16)>,
}

/// What one sees of a tile of a chamber.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Rock,
    Ground(&'static [u16; 4]),
}

impl Interior {
    /// The inside of the chamber `size` tiles big whose north-west tile is `(west, north)`, or
    /// `None` where the stamp has none drawn or the chamber is too small for one. `name` is the
    /// chamber's own: with the stamp and the size it settles all but the ways to the `mouths` of
    /// the tunnels. `mouths` and `portals` are tiles of the floor inside it.
    pub(super) fn new(
        (name, stamp): (&str, &str),
        (west, north): (u16, u16),
        size: (u16, u16),
        mouths: Vec<(u16, u16)>,
        portals: Vec<(u16, u16)>,
    ) -> Option<Self> {
        let size = (i32::from(size.0), i32::from(size.1));
        let seed = name.bytes().fold(SALT_FORM, |seed, letter| {
            hash(seed, SALT_FORM, u64::from(letter), 0)
        });
        let stamp = Stamp::of(stamp).filter(|_| size.0.min(size.1) >= LEAST_SIDE)?;
        let within = |(x, y): (u16, u16)| {
            (
                (i32::from(x) - i32::from(west)).clamp(0, size.0 - 1),
                (i32::from(y) - i32::from(north)).clamp(0, size.1 - 1),
            )
        };
        Some(Self {
            west,
            north,
            size,
            stamp,
            seed,
            mouths: mouths.into_iter().map(within).collect(),
            portals: portals.into_iter().map(within).collect(),
            drawn: OnceLock::new(),
        })
    }

    fn drawn(&self) -> &Drawn {
        self.drawn.get_or_init(|| Sketch::new(self).finish())
    }

    fn index(&self, x: u16, y: u16) -> Option<usize> {
        let (x, y) = (
            i32::from(x) - i32::from(self.west),
            i32::from(y) - i32::from(self.north),
        );
        let inside = (0..self.size.0).contains(&x) && (0..self.size.1).contains(&y);
        inside.then(|| (y * self.size.0 + x) as usize)
    }

    /// What tile `(x, y)` of the floor shows, `None` outside the chamber.
    pub(super) fn look(&self, x: u16, y: u16) -> Option<Look> {
        let cell = self.drawn().cells[self.index(x, y)?];
        let [ground, patch] = self.stamp.grounds();
        Some(match cell {
            Cell::Rock => Look::Rock,
            Cell::Floor => Look::Ground(ground),
            Cell::Patch => Look::Ground(patch),
            Cell::Water => Look::Ground(&palette::WATER),
        })
    }

    /// What stands on tile `(x, y)` of the floor.
    pub(super) fn thing(&self, x: u16, y: u16) -> Option<u16> {
        let index = self.index(x, y)? as u32;
        let things = &self.drawn().things;
        let at = things
            .binary_search_by_key(&index, |&(tile, _)| tile)
            .ok()?;
        Some(things[at].1)
    }
}

/// A chamber being drawn.
struct Sketch<'a> {
    of: &'a Interior,
    w: i32,
    h: i32,
    cells: Vec<Cell>,
    rolled: u64,
    /// The chamber is drawn: from here on only rock and water give way, to the tunnels.
    settled: bool,
}

impl<'a> Sketch<'a> {
    fn new(of: &'a Interior) -> Self {
        let (w, h) = of.size;
        Self {
            of,
            w,
            h,
            cells: vec![Cell::Rock; (w * h) as usize],
            rolled: 0,
            settled: false,
        }
    }

    fn at(&self, (x, y): Tile) -> usize {
        (y * self.w + x) as usize
    }

    fn has(&self, (x, y): Tile) -> bool {
        (0..self.w).contains(&x) && (0..self.h).contains(&y)
    }

    fn is_rock(&self, tile: Tile) -> bool {
        !self.has(tile) || self.cells[self.at(tile)] == Cell::Rock
    }

    fn set(&mut self, tile: Tile, cell: Cell) {
        if !self.has(tile) {
            return;
        }
        let at = self.at(tile);
        if !self.settled {
            self.cells[at] = cell;
        } else if self.cells[at] == Cell::Water {
            // A way across the water is of what its shores are.
            self.cells[at] = Cell::Patch;
        } else if self.cells[at] == Cell::Rock {
            self.cells[at] = cell;
        }
    }

    const fn middle(&self) -> Tile {
        (self.w / 2, self.h / 2)
    }

    /// `0..sides`, another each time.
    fn roll(&mut self, sides: i32) -> i32 {
        self.rolled += 1;
        let roll = hash(self.of.seed, SALT_DICE, self.rolled, 0);
        (roll % sides.max(1) as u64) as i32
    }

    fn range(&mut self, least: i32, most: i32) -> i32 {
        least + self.roll(most - least + 1)
    }

    /// Smooth noise in `0..1024` whose hills are `wide` and `tall` tiles apart.
    fn noise(&self, (x, y): Tile, (wide, tall): (i32, i32), layer: u64) -> i32 {
        let (cx, cy) = (x.div_euclid(wide), y.div_euclid(tall));
        let (fx, fy) = (
            x.rem_euclid(wide) * 256 / wide,
            y.rem_euclid(tall) * 256 / tall,
        );
        let corner = |dx: i32, dy: i32| {
            let (x, y) = ((cx + dx) as i64 as u64, (cy + dy) as i64 as u64);
            (hash(self.of.seed ^ layer, SALT_NOISE, x, y) % 1024) as i32
        };
        let lerp = |a: i32, b: i32, t: i32| a + (b - a) * t / 256;
        let top = lerp(corner(0, 0), corner(1, 0), fx);
        let bottom = lerp(corner(0, 1), corner(1, 1), fx);
        lerp(top, bottom, fy)
    }

    fn tiles(&self) -> impl Iterator<Item = Tile> + use<> {
        let (w, h) = (self.w, self.h);
        (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
    }

    /// Tiles between `tile` and the nearest wall of the manifest's chamber.
    fn depth(&self, (x, y): Tile) -> i32 {
        x.min(y).min(self.w - 1 - x).min(self.h - 1 - y)
    }

    fn disc(&mut self, (cx, cy): Tile, radius: i32, cell: Cell) {
        // Half a tile more makes a rounder disc.
        let reach = radius * radius + radius;
        for y in -radius..=radius {
            for x in -radius..=radius {
                if x * x + y * y <= reach {
                    self.set((cx + x, cy + y), cell);
                }
            }
        }
    }

    /// A way `half` tiles to each side from `from` to `to` that wanders as it goes.
    fn way(&mut self, from: Tile, to: Tile, half: i32) {
        let mut at = from;
        for _ in 0..4 * (self.w + self.h) {
            for y in -half..=half {
                for x in -half..=half {
                    self.set((at.0 + x, at.1 + y), Cell::Floor);
                }
            }
            let (dx, dy) = (to.0 - at.0, to.1 - at.1);
            if (dx, dy) == (0, 0) {
                return;
            }
            // Towards the end by the longer side three times in four, else along the other.
            let along_x = (dx.abs() >= dy.abs()) != (self.roll(4) == 0);
            let step = |d: i32, roll: i32| if d == 0 { roll * 2 - 1 } else { d.signum() };
            let stray = self.roll(2);
            let next = if along_x {
                (at.0 + step(dx, stray), at.1)
            } else {
                (at.0, at.1 + step(dy, stray))
            };
            at = (next.0.clamp(0, self.w - 1), next.1.clamp(0, self.h - 1));
        }
        // Never seen: a way strays one step in four at most.
        self.way_straight(at, to, half);
    }

    fn way_straight(&mut self, from: Tile, to: Tile, half: i32) {
        for x in from.0.min(to.0) - half..=from.0.max(to.0) + half {
            for y in -half..=half {
                self.set((x, from.1 + y), Cell::Floor);
            }
        }
        for y in from.1.min(to.1) - half..=from.1.max(to.1) + half {
            for x in -half..=half {
                self.set((to.0 + x, y), Cell::Floor);
            }
        }
    }

    fn finish(mut self) -> Drawn {
        let forms = self.of.stamp.forms();
        let form = forms[self.roll(forms.len() as i32) as usize];
        match form {
            Form::Grotto => self.grotto(),
            Form::Cavern => self.cavern(),
            Form::Rooms => self.rooms(),
            Form::Diggings => self.diggings(),
            Form::Cells => self.crypts(),
            Form::Ridges => self.ridges(),
            Form::Hall => self.hall(),
        }
        if self.of.stamp == Stamp::Lake {
            self.flood_a_lake();
        }
        self.clear_places();
        self.gather();
        self.fill_pockets();
        self.patch();
        let mut things = self.litter();
        self.cut_ways();
        // Not so much as a bone in the mouth of a tunnel.
        let (w, mouths) = (self.w, &self.of.mouths);
        things.retain(|&(at, _)| {
            let (x, y) = (at as i32 % w, at as i32 / w);
            let far = |&(mx, my): &Tile| (x - mx).abs().max((y - my).abs()) > WAY + 1;
            mouths.iter().all(far)
        });
        Drawn {
            cells: self.cells,
            things,
        }
    }

    /// The middle and the places a portal may stand on, whatever the form left there.
    fn clear_places(&mut self) {
        let middle = self.middle();
        self.disc(middle, CLEARING, Cell::Floor);
        for portal in self.of.portals.clone() {
            self.disc(portal, PORTAL_CLEARING, Cell::Floor);
            self.join(portal);
        }
    }

    /// The ways the cycle's tunnels need, through a chamber that stays as it is. Where the form
    /// leads to the middle by itself nothing is cut: a way straight through would make every
    /// chamber the same walk.
    fn cut_ways(&mut self) {
        self.settled = true;
        for mouth in self.of.mouths.clone() {
            // The same mouth draws the same way, whatever others there are.
            self.rolled = (1 + self.at(mouth) as u64) << 32;
            self.disc(mouth, WAY + 1, Cell::Floor);
            self.join(mouth);
        }
    }

    /// Sees to it that `tile` leads to the middle, and by no more than [`LONGEST`] times the
    /// straight walk: a cycle must not make the floor much longer to cross (RFC-0045 §1).
    fn join(&mut self, tile: Tile) {
        let middle = self.middle();
        let steps = self.steps();
        let straight = (tile.0 - middle.0).abs() + (tile.1 - middle.1).abs();
        match steps[self.at(tile)] {
            Some(walked) if walked * LONGEST.1 <= straight * LONGEST.0 => {}
            Some(_) => self.way(tile, middle, WAY),
            None => {
                let near = self.nearest(tile, &steps);
                self.way(tile, near, WAY);
                self.shorten(tile, middle, straight);
            }
        }
    }

    /// The tile nearest to `tile` that leads to the middle.
    fn nearest(&self, tile: Tile, steps: &[Option<i32>]) -> Tile {
        let away = |(x, y): Tile| (x - tile.0).abs().max((y - tile.1).abs());
        self.tiles()
            .filter(|&it| steps[self.at(it)].is_some() && self.depth(it) > WAY)
            .min_by_key(|&(x, y)| (away((x, y)), y, x))
            .unwrap_or_else(|| self.middle())
    }

    /// Joins to the rest every cave of [`CAVE`] tiles or more that leads to no other.
    fn gather(&mut self) {
        let mut seen: Vec<bool> = self.steps().iter().map(Option::is_some).collect();
        for tile in self.tiles() {
            if seen[self.at(tile)] || self.cells[self.at(tile)] != Cell::Floor {
                continue;
            }
            let mut cave = vec![tile];
            let mut next = 0;
            seen[self.at(tile)] = true;
            while let Some(&(x, y)) = cave.get(next) {
                next += 1;
                for tile in [(x, y - 1), (x + 1, y), (x, y + 1), (x - 1, y)] {
                    let floor = self.has(tile) && self.cells[self.at(tile)] == Cell::Floor;
                    if floor && !std::mem::replace(&mut seen[self.at(tile)], true) {
                        cave.push(tile);
                    }
                }
            }
            if cave.len() >= CAVE {
                let near = self.nearest(cave[cave.len() / 2], &self.steps());
                self.way(cave[cave.len() / 2], near, WAY);
            }
        }
    }

    /// Cuts straight through where the way from `tile` is still too long.
    fn shorten(&mut self, tile: Tile, middle: Tile, straight: i32) {
        let walked = self.steps()[self.at(tile)];
        if walked.is_none_or(|walked| walked * LONGEST.1 > straight * LONGEST.0) {
            self.way(tile, middle, WAY);
        }
    }

    /// How far tile `tile` lies inside the cave's own outline: less than nothing in the rock. The
    /// outline swings in and out by up to `swing` tiles, and its corners are rounded.
    fn within(&self, (x, y): Tile, swing: i32) -> i32 {
        let (dx, dy) = (x.min(self.w - 1 - x), y.min(self.h - 1 - y));
        let round = self.w.min(self.h) / 5;
        let corner = if dx < round && dy < round {
            // About the length of the way in from the corner's circle.
            let (cx, cy) = (round - dx, round - dy);
            round - (cx.max(cy) + cx.min(cy) * 2 / 5)
        } else {
            dx.min(dy)
        };
        let broad = self.noise((x, y), (31, 31), 6) * swing / 1024;
        corner - 2 - broad - self.noise((x, y), (7, 7), 1) * 5 / 1024
    }

    fn grotto(&mut self) {
        let swing = self.range(12, 34);
        for tile in self.tiles() {
            if self.within(tile, swing) >= 0 {
                self.set(tile, Cell::Floor);
            }
        }
        // Pillars, one to a square of the floor at most.
        let every = self.range(17, 26);
        for y in (every / 2..self.h).step_by(every as usize) {
            for x in (every / 2..self.w).step_by(every as usize) {
                let (dx, dy) = (self.roll(every - 6), self.roll(every - 6));
                let radius = self.range(1, 4);
                if self.roll(100) < 60 {
                    self.disc((x + dx - every / 2, y + dy - every / 2), radius, Cell::Rock);
                }
            }
        }
    }

    /// Rock and floor thrown at random, then smoothed until they gather into caves.
    fn cavern(&mut self) {
        let share = self.range(400, 440);
        let (grain, swing) = (self.range(4, 6), self.range(4, 20));
        for tile in self.tiles() {
            // Thrown in lumps of `grain` tiles, so that the caves are as wide as a fight is.
            let (x, y) = ((tile.0 / grain) as u64, (tile.1 / grain) as u64);
            let thrown = (hash(self.of.seed, SALT_NOISE, x, y) % 1000) as i32;
            if self.within(tile, swing) >= 0 && thrown >= share {
                self.set(tile, Cell::Floor);
            }
        }
        // The outline keeps the two outermost rows and columns rock, so they are left as they are.
        let width = self.w as usize;
        let mut rock: Vec<u8> = self
            .cells
            .iter()
            .map(|&it| u8::from(it == Cell::Rock))
            .collect();
        // First the neighbours two tiles away, which takes the lumps' corners off.
        for reach in [2, 2, 2, 1, 1] {
            let before = rock.clone();
            for y in 2..self.h as usize - 2 {
                for x in 2..width - 2 {
                    let at = y * width + x;
                    let row = |at: usize| before[at - reach] + before[at] + before[at + reach];
                    let around = row(at - reach * width) + row(at) + row(at + reach * width);
                    rock[at] = u8::from(around >= 5);
                }
            }
        }
        for (cell, rock) in self.cells.iter_mut().zip(rock) {
            *cell = if rock == 1 { Cell::Rock } else { Cell::Floor };
        }
    }

    /// Round rooms on a loose lattice, each joined to the next ones.
    fn rooms(&mut self) {
        let every = self.range(24, 32);
        let (columns, rows) = ((self.w / every).max(2), (self.h / every).max(2));
        let mut middles = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                let (x, y) = (
                    (2 * column + 1) * self.w / (2 * columns),
                    (2 * row + 1) * self.h / (2 * rows),
                );
                let stray = every / 5;
                let middle = (x + self.range(-stray, stray), y + self.range(-stray, stray));
                middles.push(middle);
                let radius = self.range(every / 5, every / 3 + 1);
                self.disc(middle, radius, Cell::Floor);
                // A second disc beside it, so that rooms are not all round.
                let beside = (
                    middle.0 + self.range(-radius, radius),
                    middle.1 + self.range(-radius, radius),
                );
                self.disc(beside, radius * 2 / 3, Cell::Floor);
            }
        }
        for row in 0..rows {
            for column in 0..columns {
                let room = |c: i32, r: i32| middles[(r * columns + c) as usize];
                let here = room(column, row);
                let open = self.roll(100);
                // Each room opens east or south, and one in seven both ways: one goes round.
                if column + 1 < columns && (open < 57 || row + 1 == rows) {
                    let half = self.range(1, 2);
                    self.way(here, room(column + 1, row), half);
                }
                if row + 1 < rows && (open >= 43 || column + 1 == columns) {
                    let half = self.range(1, 2);
                    self.way(here, room(column, row + 1), half);
                }
            }
        }
    }

    /// Galleries from the middle out, with a face dug wide at the end of each.
    fn diggings(&mut self) {
        let middle = self.middle();
        let mut heads = vec![middle];
        let galleries = 10 + self.w * self.h / 2200;
        for _ in 0..galleries {
            let from = heads[self.roll(heads.len() as i32) as usize];
            let to = (self.range(8, self.w - 9), self.range(8, self.h - 9));
            let half = self.range(1, 3);
            self.way(from, to, half);
            let radius = self.range(4, 9);
            self.disc(to, radius, Cell::Floor);
            heads.push(to);
        }
    }

    /// A burial ground: the chamber split again and again into rooms of every size, by passages
    /// first and by walls with a doorway then.
    fn crypts(&mut self) {
        let margin = 3;
        let mut plots = vec![(margin, margin, self.w - 1 - margin, self.h - 1 - margin, 0)];
        let wide = self.range(4, 6);
        let least = self.range(8, 11);
        let mut doors = Vec::new();
        while let Some((x0, y0, x1, y1, depth)) = plots.pop() {
            let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
            // The first cuts are passages, the later ones walls two tiles thick.
            let gap = if depth < 4 { wide } else { 2 };
            let along_x = if w * 4 > h * 5 {
                true
            } else if h * 4 > w * 5 {
                false
            } else {
                self.roll(2) == 0
            };
            let long = if along_x { w } else { h };
            let whole = depth >= 5 && long < 26 && self.roll(100) < 45;
            if long < 2 * least + gap || whole {
                // Some rooms fell in long ago.
                if self.roll(12) > 0 {
                    for y in y0..=y1 {
                        for x in x0..=x1 {
                            self.set((x, y), Cell::Floor);
                        }
                    }
                }
                continue;
            }
            let cut = self.range(least, long - least - gap);
            let (a, b) = if along_x {
                (
                    (x0, y0, x0 + cut - 1, y1, depth + 1),
                    (x0 + cut + gap, y0, x1, y1, depth + 1),
                )
            } else {
                (
                    (x0, y0, x1, y0 + cut - 1, depth + 1),
                    (x0, y0 + cut + gap, x1, y1, depth + 1),
                )
            };
            if depth < 4 {
                // Rooms keep a wall towards the passage, with a doorway through it.
                let (px, py) = if along_x {
                    (x0 + cut, y0)
                } else {
                    (x0, y0 + cut)
                };
                let (qx, qy) = if along_x {
                    (px + gap - 1, y1)
                } else {
                    (x1, py + gap - 1)
                };
                for y in py..=qy {
                    for x in px..=qx {
                        self.set((x, y), Cell::Floor);
                    }
                }
                let walled =
                    |(x0, y0, x1, y1, depth): (i32, i32, i32, i32, i32), first: bool| match (
                        along_x, first,
                    ) {
                        (true, true) => (x0, y0, x1 - 2, y1, depth),
                        (true, false) => (x0 + 2, y0, x1, y1, depth),
                        (false, true) => (x0, y0, x1, y1 - 2, depth),
                        (false, false) => (x0, y0 + 2, x1, y1, depth),
                    };
                plots.push(walled(a, true));
                plots.push(walled(b, false));
            } else {
                plots.push(a);
                plots.push(b);
            }
            // Doorways through this cut, one to every stretch of it or so.
            let side = if along_x { h } else { w };
            let mut at = self.range(3, 9);
            while at + 3 < side {
                doors.push(if along_x {
                    ((x0 + cut - 4, y0 + at), (x0 + cut + gap + 3, y0 + at))
                } else {
                    ((x0 + at, y0 + cut - 4), (x0 + at, y0 + cut + gap + 3))
                });
                // Walls inside a block have one doorway, seldom two.
                at += if depth < 4 {
                    self.range(16, 34)
                } else {
                    self.range(24, 60)
                };
            }
        }
        for (from, to) in doors {
            self.way_straight(from, to, 1);
        }
    }

    fn ridges(&mut self) {
        let stretch = if self.roll(2) == 0 { (34, 9) } else { (9, 34) };
        let height = self.range(560, 640);
        let swing = self.range(6, 24);
        for tile in self.tiles() {
            let ridge = (self.noise(tile, stretch, 2) * 3 + self.noise(tile, (7, 7), 3)) / 4;
            if self.within(tile, swing) >= 0 && ridge < height {
                self.set(tile, Cell::Floor);
            }
        }
    }

    /// A hall with cut corners, and two rings of pillars whose number changes.
    fn hall(&mut self) {
        let (mx, my) = self.middle();
        let cut = self.w.min(self.h) / self.range(4, 6);
        for (x, y) in self.tiles() {
            let corner = x.min(self.w - 1 - x) + y.min(self.h - 1 - y);
            if self.depth((x, y)) >= 1 && corner > cut {
                self.set((x, y), Cell::Floor);
            }
        }
        let apart = self.range(9, 13);
        let half = self.w.min(self.h) / 2;
        let rings = [half * 5 / 8, half * 7 / 8].map(|ring| ring / apart * apart);
        for ring in rings.into_iter().filter(|&ring| ring > CLEARING + 2) {
            for along in (-ring..=ring).step_by(apart as usize) {
                for (x, y) in [(along, -ring), (along, ring), (-ring, along), (ring, along)] {
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        self.set((mx + x + dx, my + y + dy), Cell::Rock);
                    }
                }
            }
        }
    }

    /// Water over the low ground, with the ways cut across it left dry later.
    fn flood_a_lake(&mut self) {
        let shore = self.range(5, 12);
        let level = self.range(360, 490);
        for tile in self.tiles() {
            let deep = (self.noise(tile, (30, 30), 4) * 3 + self.noise(tile, (9, 9), 7)) / 4;
            if !self.is_rock(tile) && self.within(tile, 14) >= shore && deep < level {
                self.set(tile, Cell::Water);
            }
        }
    }

    /// How many steps north, east, south and west each tile of floor is from the middle; `None`
    /// where it leads to none.
    fn steps(&self) -> Vec<Option<i32>> {
        let middle = self.middle();
        let mut steps = vec![None; self.cells.len()];
        let mut queue = VecDeque::from([(middle, 0)]);
        steps[self.at(middle)] = Some(0);
        while let Some(((x, y), walked)) = queue.pop_front() {
            for tile in [(x, y - 1), (x + 1, y), (x, y + 1), (x - 1, y)] {
                if self.has(tile) && steps[self.at(tile)].is_none() {
                    let at = self.at(tile);
                    if !matches!(self.cells[at], Cell::Rock | Cell::Water) {
                        steps[at] = Some(walked + 1);
                        queue.push_back((tile, walked + 1));
                    }
                }
            }
        }
        steps
    }

    /// Turns to rock whatever floor the middle does not lead to.
    fn fill_pockets(&mut self) {
        let steps = self.steps();
        for (cell, steps) in self.cells.iter_mut().zip(steps) {
            if steps.is_none() && *cell == Cell::Floor {
                *cell = Cell::Rock;
            }
        }
    }

    /// Patches of the second ground, and a shore round the water.
    fn patch(&mut self) {
        let before = self.cells.clone();
        let water = |(x, y): Tile| {
            let inside = (0..self.w).contains(&x) && (0..self.h).contains(&y);
            inside && before[(y * self.w + x) as usize] == Cell::Water
        };
        let lake = self.of.stamp == Stamp::Lake;
        let patched: Vec<Tile> = self
            .tiles()
            .filter(|&tile| before[self.at(tile)] == Cell::Floor)
            .filter(|&(x, y)| {
                if lake {
                    let near = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (x + dx, y + dy)));
                    near.into_iter().any(water)
                } else {
                    self.noise((x, y), (13, 13), 5) > 640
                }
            })
            .collect();
        for tile in patched {
            self.set(tile, Cell::Patch);
        }
    }

    /// What lies about, in the order of the tiles.
    fn litter(&self) -> Vec<(u32, u16)> {
        let middle = self.middle();
        let mut taken = vec![false; self.cells.len()];
        let mut things = Vec::new();
        for tile in self.tiles() {
            let (x, y) = tile;
            let at = self.at(tile);
            if !matches!(self.cells[at], Cell::Floor | Cell::Patch) {
                continue;
            }
            let roll = hash(self.of.seed, SALT_LITTER, x as u64, y as u64);
            let mut drawn = roll % 1000;
            let found = self.of.stamp.litter().iter().find(|&&(permille, _)| {
                let hit = drawn < permille;
                drawn = drawn.saturating_sub(permille);
                hit
            });
            let Some(&(_, looks)) = found else {
                continue;
            };
            let clear = |(px, py): Tile, by: i32| (x - px).abs() <= by && (y - py).abs() <= by;
            // Not so much as a bone where people arrive or a portal opens.
            let by_a_portal = self.of.portals.iter().any(|&it| clear(it, PORTAL_CLEARING));
            if by_a_portal || clear(middle, PORTAL_CLEARING) {
                continue;
            }
            let near = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)));
            let apart = near.into_iter().all(|tile| {
                self.has(tile) && {
                    let at = self.at(tile);
                    !taken[at] && matches!(self.cells[at], Cell::Floor | Cell::Patch)
                }
            });
            if !apart {
                continue;
            }
            taken[at] = true;
            let look = (roll >> 32) % looks.len() as u64;
            things.push((at as u32, looks[look as usize]));
        }
        things
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMPS: [&str; 9] = [
        "landing_v1",
        "goblin_warren_v1",
        "crystal_gallery_v1",
        "crystal_lake_v1",
        "gnome_hollow_v1",
        "ghoul_crypt_v1",
        "bladewolf_den_v1",
        "monument_v1",
        "castellan_hall_v1",
    ];
    const SIZE: (u16, u16) = (150, 132);
    const MOUTHS: [(u16, u16); 4] = [(300, 240), (375, 200), (449, 290), (330, 331)];
    const PORTAL: (u16, u16) = (420, 310);

    /// The `nth` chamber of its stamp.
    fn interior(stamp: &str, nth: u64) -> Option<Interior> {
        reached_by(stamp, nth, MOUTHS.to_vec())
    }

    fn reached_by(stamp: &str, nth: u64, mouths: Vec<(u16, u16)>) -> Option<Interior> {
        let name = format!("chamber_{nth}");
        Interior::new((&name, stamp), (300, 200), SIZE, mouths, vec![PORTAL])
    }

    /// Whether something can stand on each tile, if all that lies about stopped it.
    fn floor(it: &Interior) -> Vec<bool> {
        let drawn = it.drawn();
        let mut floor: Vec<bool> = drawn
            .cells
            .iter()
            .map(|cell| matches!(cell, Cell::Floor | Cell::Patch))
            .collect();
        for &(tile, _) in &drawn.things {
            floor[tile as usize] = false;
        }
        floor
    }

    #[test]
    fn every_tile_of_floor_is_one_walk_from_the_middle() {
        for stamp in STAMPS {
            for seed in 0..60 {
                let Some(it) = interior(stamp, seed) else {
                    panic!("{stamp} is not drawn");
                };
                let floor = floor(&it);
                let (w, h) = it.size;
                let mut reached = vec![false; floor.len()];
                let mut next = vec![(w / 2, h / 2)];
                while let Some((x, y)) = next.pop() {
                    if x < 0 || y < 0 || x >= w || y >= h {
                        continue;
                    }
                    let at = (y * w + x) as usize;
                    if floor[at] && !reached[at] {
                        reached[at] = true;
                        next.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
                    }
                }
                assert_eq!(reached, floor, "{stamp} {seed}: a pocket");
                for (x, y) in MOUTHS.into_iter().chain([PORTAL]) {
                    let at = it.index(x, y);
                    assert!(at.is_some_and(|at| reached[at]), "{stamp} {seed}: {x}, {y}");
                }
                // Room to live in, and not just the box it stands in.
                let open = floor.iter().filter(|&&open| open).count() * 100 / floor.len();
                assert!((20..=93).contains(&open), "{stamp} {seed}: {open}% open");
            }
        }
    }

    #[test]
    fn a_chamber_has_a_look_of_its_own() {
        for stamp in STAMPS {
            let (Some(a), Some(b)) = (interior(stamp, 7), interior(stamp, 7)) else {
                panic!("{stamp} is not drawn");
            };
            assert_eq!(a.drawn(), b.drawn());
            let looks: std::collections::BTreeSet<Vec<bool>> = (0..12)
                .filter_map(|seed| interior(stamp, seed))
                .map(|it| floor(&it))
                .collect();
            assert_eq!(looks.len(), 12, "{stamp} repeats itself");
        }
    }

    /// Tunnels that come in elsewhere open rock and water, and leave the rest alone.
    #[test]
    fn the_tunnels_of_a_cycle_only_cut_their_ways() {
        for stamp in STAMPS {
            for nth in 0..20 {
                let shut = reached_by(stamp, nth, Vec::new());
                let (Some(shut), Some(open)) = (shut, interior(stamp, nth)) else {
                    panic!("{stamp} is not drawn");
                };
                let (shut, open) = (shut.drawn(), open.drawn());
                for (before, after) in shut.cells.iter().zip(&open.cells) {
                    let cut = matches!(before, Cell::Rock | Cell::Water);
                    assert!(
                        cut || before == after,
                        "{stamp} {nth}: {before:?} {after:?}"
                    );
                }
                let lay = |it: &(u32, u16)| shut.things.contains(it);
                assert!(open.things.iter().all(lay), "{stamp} {nth}");
            }
        }
    }

    #[test]
    fn what_nobody_drew_stays_bare() {
        assert!(interior("volcano_v1", 1).is_none());
        let small = ("small", "landing_v1");
        let small = Interior::new(small, (0, 0), (40, 90), Vec::new(), Vec::new());
        assert!(small.is_none());
    }
}
