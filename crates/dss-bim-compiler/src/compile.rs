//! The compiler (RFC-0065 §5): the parameters, the cell complex, the portals in its walls, and
//! then every guard that looks at one building.

use std::collections::BTreeMap;

use crate::building::{
    Building, Cell, LEVEL_STEP_MM, MAX_REACH_Q, Portal, PortalKind, PortalState, QUANTUM_MM,
    StairLink, Transmission, Wall,
};
use crate::catalog::{Profile, Projection, heat_permille, sound_permille};
use crate::check;
use crate::finding::{Finding, Guard};
use crate::resolve::{Scope, resolve};
use crate::source::{
    Assembly, AssemblyKind, Blueprint, Level, PortalSource, Quantity, StairSource,
};

/// The cells on the two sides of an edge, the lower one first. `None` is outside.
type Sides = [Option<u16>; 2];

/// What came of compiling a blueprint.
#[derive(Debug, Clone)]
pub struct Compiled {
    /// The building, as far as there is one: a plan can be drawn of a wrong building too.
    pub building: Option<Building>,
    /// What is wrong with it, in order.
    pub findings: Vec<Finding>,
}

impl Compiled {
    /// The building, if nothing is wrong with it.
    ///
    /// # Errors
    /// What is wrong with it.
    pub fn sound(self) -> Result<Building, Vec<Finding>> {
        match self.building {
            Some(building) if self.findings.is_empty() => Ok(building),
            _ => Err(self.findings),
        }
    }
}

/// The key of `path` in the building that `blueprint` and `seed` make: the first eight bytes of
/// their BLAKE3. The same thing of the same building has it on every machine.
#[must_use]
pub fn key(blueprint: &str, seed: u64, path: &str) -> u64 {
    let mut hasher = blake3::Hasher::new();
    // Each part with its length first, so that no two divisions of a text are the same.
    for part in [blueprint.as_bytes(), &seed.to_le_bytes(), path.as_bytes()] {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    let mut key = [0; 8];
    key.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
    u64::from_le_bytes(key)
}

/// Compiles `source` for the parameters `chosen`; those it leaves out take their defaults.
#[must_use]
pub fn compile(
    source: &Blueprint,
    (profile, projection): (&Profile, &Projection),
    chosen: &BTreeMap<String, i64>,
    seed: u64,
) -> Compiled {
    let scope = match resolve(source, chosen) {
        Ok(scope) => scope,
        Err(findings) => {
            return Compiled {
                building: None,
                findings,
            };
        }
    };
    let mut work = Work {
        source,
        profile,
        projection,
        scope,
        seed,
        findings: Vec::new(),
        assemblies: BTreeMap::new(),
    };
    let building = work.building();
    if !projection.floors.contains_key(&profile.id) {
        work.found(
            Guard::ProjectionParity,
            format!("profile/{}", profile.id),
            "blueprints/projection.toml has no floor art for it",
        );
    }
    if building.as_ref().is_some_and(|it| !it.stairs.is_empty()) && projection.stairs.is_none() {
        work.found(
            Guard::ProjectionParity,
            "stairs",
            "blueprints/projection.toml has no stair art",
        );
    }
    // A building with a part missing is judged once that part is there: a door that fits nowhere
    // would only make its room unreachable too.
    if let Some(building) = &building
        && work.findings.is_empty()
    {
        let span = |number| {
            let name = work.assemblies.get(&number)?;
            source.assemblies.get(name)?.max_clear_span_q
        };
        check::building(building, projection, &span, &mut work.findings);
    }
    work.findings.sort();
    work.findings.dedup();
    Compiled {
        building,
        findings: work.findings,
    }
}

struct Work<'a> {
    source: &'a Blueprint,
    profile: &'a Profile,
    projection: &'a Projection,
    scope: Scope,
    seed: u64,
    findings: Vec<Finding>,
    /// Those in use, by the client's number.
    assemblies: BTreeMap<u16, String>,
}

/// One storey, worked out from its `[[levels]]` entry.
struct Storey {
    index: i16,
    floor_z_mm: i32,
    clear_height_mm: u32,
    slab_thickness_mm: u16,
}

impl Work<'_> {
    fn found(&mut self, guard: Guard, place: impl Into<String>, why: impl Into<String>) {
        self.findings.push(Finding::new(guard, place, why));
    }

    /// The whole number `quantity` comes to, as whatever kind of number the place takes.
    fn whole<T: TryFrom<i64>>(&mut self, place: &str, quantity: &Quantity) -> Option<T> {
        match self.scope.whole(place, quantity) {
            Ok(n) => {
                let fits = T::try_from(n).ok();
                if fits.is_none() {
                    let why = format!("{n} is out of bounds");
                    self.found(Guard::QuantizationContract, place, why);
                }
                fits
            }
            Err(finding) => {
                self.findings.push(finding);
                None
            }
        }
    }

    fn building(&mut self) -> Option<Building> {
        let source = self.source;
        let storeys = self.storeys();
        let xs = self.axis("x", &source.grids.x);
        let ys = self.axis("y", &source.grids.y);
        let (storeys, xs, ys) = (storeys?, xs?, ys?);
        let cells = self.cells(&storeys, &xs, &ys)?;
        let walls = self.walls(&storeys, &cells)?;
        let mut portals: Vec<Portal> = source
            .portals
            .iter()
            .filter_map(|it| self.portal(it, &storeys, (&xs, &ys), &cells, &walls))
            .collect();
        portals.sort_by(|a, b| a.id.cmp(&b.id));
        let mut stairs: Vec<StairLink> = source
            .stairs
            .iter()
            .filter_map(|it| self.stair(it, &storeys, &cells))
            .collect();
        stairs.sort_by(|a, b| a.id.cmp(&b.id));
        let assemblies = self.assemblies.iter();
        Some(Building {
            id: source.meta.id.clone(),
            profile: source.meta.base_material_profile.clone(),
            seed: self.seed,
            params: self.scope.params.clone(),
            assemblies: assemblies.map(|(&n, name)| (n, name.clone())).collect(),
            cells,
            walls,
            portals,
            stairs,
        })
    }

    fn storeys(&mut self) -> Option<BTreeMap<i16, Storey>> {
        let mut out = BTreeMap::new();
        for level in &self.source.levels {
            let place = |field: &str| format!("level/{}/{field}", level.index);
            let floor: Option<i32> = self.whole(&place("floor_z_mm"), &level.floor_z_mm);
            let clear: Option<u32> = self.whole(&place("clear_height_mm"), &level.clear_height_mm);
            let (Some(floor_z_mm), Some(clear_height_mm)) = (floor, clear) else {
                continue;
            };
            for (field, value) in [
                ("floor_z_mm", i64::from(floor_z_mm)),
                ("clear_height_mm", i64::from(clear_height_mm)),
            ] {
                if value % LEVEL_STEP_MM != 0 {
                    let why = format!("{value} mm is no multiple of {LEVEL_STEP_MM}");
                    self.found(Guard::QuantizationContract, place(field), why);
                }
            }
            if !(1..=20_000).contains(&clear_height_mm) {
                let why = format!("{clear_height_mm} mm from floor to ceiling");
                self.found(Guard::QuantizationContract, place("clear_height_mm"), why);
                continue;
            }
            if level.slab_thickness_mm == 0 {
                let why = "a floor as thin as nothing";
                self.found(Guard::QuantizationContract, place("slab_thickness_mm"), why);
            }
            out.insert(
                level.index,
                Storey {
                    index: level.index,
                    floor_z_mm,
                    clear_height_mm,
                    slab_thickness_mm: level.slab_thickness_mm,
                },
            );
        }
        if out.len() != self.source.levels.len() {
            return None;
        }
        // Adjacent storeys must not interpenetrate: upper floor sits at or above lower ceiling + slab.
        let ordered: Vec<&Storey> = out.values().collect();
        for pair in ordered.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            let min_z = i64::from(low.floor_z_mm)
                + i64::from(low.clear_height_mm)
                + i64::from(high.slab_thickness_mm);
            if i64::from(high.floor_z_mm) < min_z {
                let why = format!(
                    "floor_z_mm {} mm overlaps storey {} (needs at least {min_z} mm)",
                    high.floor_z_mm, low.index
                );
                self.found(
                    Guard::ClashAndSupport,
                    format!("level/{}/floor_z_mm", high.index),
                    why,
                );
            }
        }
        Some(out)
    }

    fn level_source(&self, index: i16) -> Option<&Level> {
        self.source.levels.iter().find(|it| it.index == index)
    }

    fn axis(
        &mut self,
        axis: &str,
        lines: &BTreeMap<String, Quantity>,
    ) -> Option<BTreeMap<String, i32>> {
        let mut at = BTreeMap::new();
        for (name, quantity) in lines {
            let place = format!("grids/{axis}:{name}");
            let line: Option<i32> = self.whole(&place, quantity);
            if let Some(line) = line {
                if line.abs() > MAX_REACH_Q {
                    let why = format!("{line} Q: a building reaches {MAX_REACH_Q} Q at most");
                    self.found(Guard::QuantizationContract, place, why);
                } else {
                    at.insert(name.clone(), line);
                }
            }
        }
        (at.len() == lines.len()).then_some(at)
    }

    /// The cells, by id. `None` where they are not laid out side by side on their storey.
    fn cells(
        &mut self,
        storeys: &BTreeMap<i16, Storey>,
        xs: &BTreeMap<String, i32>,
        ys: &BTreeMap<String, i32>,
    ) -> Option<Vec<Cell>> {
        let source = self.source;
        let mut covers: BTreeMap<i16, Option<u16>> = BTreeMap::new();
        for level in &source.levels {
            let cover = level
                .default_cover
                .as_ref()
                .and_then(|name| self.assembly(name, AssemblyKind::Roof))
                .map(|(number, _)| number);
            covers.insert(level.index, cover);
        }
        let mut cells = Vec::with_capacity(source.cells.len());
        for cell in &source.cells {
            let Some(storey) = storeys.get(&cell.level) else {
                continue;
            };
            let cover = covers.get(&cell.level).copied().flatten();
            let place = format!("cell/{}", cell.id);
            let mut line = |lines: &BTreeMap<String, i32>, axis: &str, name: &String| {
                let at = lines.get(name).copied();
                if at.is_none() {
                    let why = format!("there is no axis {axis}:{name}");
                    self.found(Guard::DagIntegrity, place.clone(), why);
                }
                at
            };
            let [x0, x1] = [0, 1].map(|nth| line(xs, "x", &cell.x[nth]));
            let [y0, y1] = [0, 1].map(|nth| line(ys, "y", &cell.y[nth]));
            let (Some(x0), Some(x1), Some(y0), Some(y1)) = (x0, x1, y0, y1) else {
                continue;
            };
            if x0 >= x1 || y0 >= y1 {
                let why = format!("from {x0},{y0} to {x1},{y1} there is no floor");
                self.found(Guard::QuantizationContract, place, why);
                continue;
            }
            let area = i64::from(x1 - x0) * i64::from(y1 - y0) * QUANTUM_MM * QUANTUM_MM;
            let volume = area * i64::from(storey.clear_height_mm) / 1_000_000;
            cells.push(Cell {
                id: cell.id.clone(),
                key: key(&source.meta.id, self.seed, &place),
                level: storey.index,
                min_q: [x0, y0],
                max_q: [x1, y1],
                floor_z_mm: storey.floor_z_mm,
                clear_height_mm: storey.clear_height_mm,
                volume_dm3: u32::try_from(volume).unwrap_or(u32::MAX),
                enclosure: cell.enclosure,
                playable: cell.playable,
                cover: cover.filter(|_| cell.enclosure != crate::building::Enclosure::Outdoor),
                cutaway_group: 0,
                tags: cell.tags.clone(),
            });
        }
        cells.sort_by(|a, b| a.id.cmp(&b.id));
        let mut apart = cells.len() == source.cells.len();
        for (nth, a) in cells.iter().enumerate() {
            for b in &cells[nth + 1..] {
                if a.level != b.level {
                    continue;
                }
                let lap =
                    |axis: usize| a.min_q[axis] < b.max_q[axis] && b.min_q[axis] < a.max_q[axis];
                if lap(0) && lap(1) {
                    apart = false;
                    let why = format!("lies partly in cell/{}", b.id);
                    self.found(Guard::ClashAndSupport, format!("cell/{}", a.id), why);
                }
            }
        }
        if !apart || cells.is_empty() {
            return None;
        }
        cutaway_groups(&mut cells);
        Some(cells)
    }

    /// The assembly `name`, and its number, if it is of `kind` and as thick as the contract lets
    /// it be.
    fn assembly(&mut self, name: &str, kind: AssemblyKind) -> Option<(u16, &Assembly)> {
        let place = format!("assembly/{name}");
        let source = self.source;
        let Some(it) = source.assemblies.get(name) else {
            self.found(Guard::ProjectionParity, place, "there is no such assembly");
            return None;
        };
        if it.kind != kind {
            let why = format!("a {:?} where a {kind:?} belongs", it.kind);
            self.found(Guard::ClashAndSupport, place, why);
            return None;
        }
        if !(1..=QUANTUM_MM).contains(&it.thickness_mm) {
            let why = format!(
                "{} mm thick: between 1 and {QUANTUM_MM} mm",
                it.thickness_mm
            );
            self.found(Guard::QuantizationContract, place.clone(), why);
        }
        if it.max_hp == 0 {
            let why = "it is broken before it stands";
            self.found(Guard::ClashAndSupport, place.clone(), why);
        }
        let number = self.projection.assemblies.get(name).copied();
        let Some(number) = number else {
            let why = "blueprints/projection.toml has no number for it";
            self.found(Guard::ProjectionParity, place, why);
            return None;
        };
        let art_ok = self
            .projection
            .materials
            .get(name)
            .is_some_and(|art| match kind {
                AssemblyKind::Wall => art.wall().is_some(),
                AssemblyKind::Roof => art.roof().is_some(),
            });
        if !art_ok {
            let why = format!("blueprints/projection.toml has no {kind:?} art for it");
            self.found(Guard::ProjectionParity, place, why);
            return None;
        }
        self.assemblies.insert(number, name.to_string());
        Some((number, it))
    }

    /// Every edge of every cell on every storey, each once, and the runs of them between the same
    /// two cells made one wall. `None` when what they are to be made of is not known.
    fn walls(&mut self, storeys: &BTreeMap<i16, Storey>, cells: &[Cell]) -> Option<Vec<Wall>> {
        // Keyed by (storey, along_x, line, at): what lies on its lower side and upper side.
        let mut edges: BTreeMap<(i16, bool, i32, i32), Sides> = BTreeMap::new();
        for (nth, cell) in cells.iter().enumerate() {
            let nth = u16::try_from(nth).ok();
            let ([x0, y0], [x1, y1]) = (cell.min_q, cell.max_q);
            for x in x0..x1 {
                edges.entry((cell.level, true, y0, x)).or_default()[1] = nth;
                edges.entry((cell.level, true, y1, x)).or_default()[0] = nth;
            }
            for y in y0..y1 {
                edges.entry((cell.level, false, x0, y)).or_default()[1] = nth;
                edges.entry((cell.level, false, x1, y)).or_default()[0] = nth;
            }
        }
        /// One straight wall run: `((level, along_x, line, at), end, sides)`.
        type WallRun = ((i16, bool, i32, i32), i32, Sides);
        let mut runs: Vec<WallRun> = Vec::new();
        for ((lvl, along_x, line, at), sides) in edges {
            match runs.last_mut() {
                Some(((lv, a, l, _), end, s))
                    if (*lv, *a, *l, *end, *s) == (lvl, along_x, line, at, sides) =>
                {
                    *end += 1;
                }
                _ => runs.push(((lvl, along_x, line, at), at + 1, sides)),
            }
        }

        let source = self.source;
        let mut walls = Vec::with_capacity(runs.len());
        let mut known = true;
        for ((lvl, along_x, line, from), to, sides) in runs {
            let Some(storey) = storeys.get(&lvl) else {
                continue;
            };
            let Some(level) = self.level_source(lvl) else {
                continue;
            };
            let indoor = |side: Option<u16>| {
                side.and_then(|nth| cells.get(usize::from(nth)))
                    .is_some_and(|cell| cell.enclosure == crate::building::Enclosure::Indoor)
            };
            // What faces the weather, on either side, is an exterior wall.
            let name = if indoor(sides[0]) && indoor(sides[1]) {
                level.default_interior_wall.clone()
            } else {
                level.default_exterior_wall.clone()
            };
            let Some(name) = name else {
                continue;
            };
            let Some((assembly, it)) = self.assembly(&name, AssemblyKind::Wall) else {
                known = false;
                continue;
            };
            let end = |at| if along_x { [at, line] } else { [line, at] };
            let mut wall = Wall {
                key: 0,
                level: storey.index,
                p0_q: end(from),
                p1_q: end(to),
                thickness_mm: u16::try_from(it.thickness_mm).unwrap_or(u16::MAX),
                height_mm: storey.clear_height_mm,
                assembly,
                max_hp: it.max_hp,
                load_bearing: it.load_bearing,
                flammability: it.flammability_permille,
                through: Transmission {
                    sight: 1_000 - it.opacity_permille,
                    sound: sound_permille(it.sound_attenuation_db),
                    gas: 0,
                    heat: heat_permille(it.thermal_r_milli),
                },
                sides,
            };
            wall.key = key(&source.meta.id, self.seed, &wall.path());
            walls.push(wall);
        }
        walls.sort_by_key(|it| (it.level, it.p0_q, it.p1_q));
        known.then_some(walls)
    }

    /// Finds the wall a portal is in, and its place there.
    fn portal(
        &mut self,
        portal: &PortalSource,
        storeys: &BTreeMap<i16, Storey>,
        (xs, ys): (&BTreeMap<String, i32>, &BTreeMap<String, i32>),
        cells: &[Cell],
        walls: &[Wall],
    ) -> Option<Portal> {
        let storey = storeys.get(&portal.level)?;
        let place = format!("portal/{}", portal.id);
        let sizes = [
            ("offset_q", &portal.offset_q),
            ("width_q", &portal.width_q),
            ("sill_mm", &portal.sill_mm),
            ("head_mm", &portal.head_mm),
        ];
        let sizes = sizes.map(|(field, it)| self.whole::<u16>(&format!("{place}/{field}"), it));
        let leaf = self.leaf(portal, &place);

        let mut sides = [None; 2];
        for (nth, id) in portal.between.iter().enumerate() {
            if id == "exterior" {
                continue;
            }
            let Some(cell) = cells.iter().position(|cell| cell.id == *id) else {
                let why = format!("there is no cell `{id}`");
                self.found(Guard::ClashAndSupport, place, why);
                return None;
            };
            sides[nth] = u16::try_from(cell).ok();
        }
        let line = match portal.on_axis.split_once(':') {
            Some(("x", name)) => xs.get(name).map(|&at| (false, at)),
            Some(("y", name)) => ys.get(name).map(|&at| (true, at)),
            _ => None,
        };
        let Some((along_x, line)) = line else {
            let why = format!("there is no axis `{}`", portal.on_axis);
            self.found(Guard::ClashAndSupport, place, why);
            return None;
        };
        let mut hosts = walls.iter().enumerate().filter(|(_, wall)| {
            wall.level == portal.level
                && wall.along_x() == along_x
                && wall.p0_q[usize::from(along_x)] == line
                && (wall.sides == sides || wall.sides == [sides[1], sides[0]])
        });
        let (Some((nth, wall)), None) = (hosts.next(), hosts.next()) else {
            let [a, b] = &portal.between;
            let why = format!(
                "no one wall on {} stands between {a} and {b}",
                portal.on_axis
            );
            self.found(Guard::ClashAndSupport, place, why);
            return None;
        };

        let [Some(offset_q), Some(width_q), Some(sill_mm), Some(head_mm)] = sizes else {
            return None;
        };
        let end = i32::from(offset_q) + i32::from(width_q);
        if width_q == 0 || end > wall.length_q() {
            let why = format!(
                "from {offset_q} to {end} Q does not fit in a wall of {} Q",
                wall.length_q()
            );
            self.found(Guard::ClashAndSupport, place, why);
            return None;
        }
        if sill_mm >= head_mm || u32::from(head_mm) > storey.clear_height_mm {
            let why = format!(
                "from {sill_mm} to {head_mm} mm does not fit under {} mm",
                storey.clear_height_mm
            );
            self.found(Guard::ClashAndSupport, place, why);
            return None;
        }
        Some(Portal {
            id: portal.id.clone(),
            key: key(&self.source.meta.id, self.seed, &place),
            wall: u16::try_from(nth).ok()?,
            sides,
            offset_q,
            width_q,
            sill_mm,
            head_mm,
            kind: portal.kind,
            state: portal.default_state.into(),
            leaf: leaf?,
            material: portal.material.clone().unwrap_or_default(),
        })
    }

    /// Compiles one vertical stair link between two cells on adjacent storeys.
    fn stair(
        &mut self,
        stair: &StairSource,
        storeys: &BTreeMap<i16, Storey>,
        cells: &[Cell],
    ) -> Option<StairLink> {
        let place = format!("stair/{}", stair.id);
        let width_q: u16 = self.whole(&format!("{place}/width_q"), &stair.width_q)?;
        let Some(from_idx) = cells.iter().position(|c| c.id == stair.from_cell) else {
            self.found(
                Guard::ClashAndSupport,
                place,
                format!("there is no cell `{}`", stair.from_cell),
            );
            return None;
        };
        let Some(to_idx) = cells.iter().position(|c| c.id == stair.to_cell) else {
            self.found(
                Guard::ClashAndSupport,
                place,
                format!("there is no cell `{}`", stair.to_cell),
            );
            return None;
        };
        let (a, b) = (&cells[from_idx], &cells[to_idx]);
        if (a.level - b.level).abs() != 1 {
            self.found(
                Guard::ClashAndSupport,
                place,
                format!(
                    "joins storey {} and storey {}: stairs connect adjacent storeys",
                    a.level, b.level
                ),
            );
            return None;
        }
        // Normalize so `from_cell` is always the lower storey and `to_cell` is the upper storey.
        let (low_idx, high_idx) = if a.level < b.level {
            (from_idx, to_idx)
        } else {
            (to_idx, from_idx)
        };
        let (low, high) = (&cells[low_idx], &cells[high_idx]);
        let lap_x = low.max_q[0].min(high.max_q[0]) - low.min_q[0].max(high.min_q[0]);
        let lap_y = low.max_q[1].min(high.max_q[1]) - low.min_q[1].max(high.min_q[1]);
        if lap_x < i32::from(width_q) && lap_y < i32::from(width_q) || lap_x <= 0 || lap_y <= 0 {
            self.found(
                Guard::ClashAndSupport,
                place,
                format!(
                    "cells `{}` and `{}` do not overlap enough in plan for a {width_q} Q stair",
                    low.id, high.id
                ),
            );
            return None;
        }
        let clear_height_mm = match &stair.clear_height_mm {
            Some(q) => self.whole(&format!("{place}/clear_height_mm"), q)?,
            None => storeys.get(&low.level)?.clear_height_mm,
        };
        Some(StairLink {
            id: stair.id.clone(),
            key: key(&self.source.meta.id, self.seed, &place),
            from_cell: u16::try_from(low_idx).ok()?,
            to_cell: u16::try_from(high_idx).ok()?,
            width_q,
            clear_height_mm,
            through: Transmission {
                sight: 600,
                sound: 850,
                gas: 800,
                heat: 800,
            },
        })
    }

    /// What the leaf of a portal lets through while shut: all, where it has none.
    fn leaf(&mut self, portal: &PortalSource, place: &str) -> Option<Transmission> {
        if portal.kind == PortalKind::Archway {
            let bare = portal.material.is_none();
            if !bare || PortalState::from(portal.default_state) != PortalState::Open {
                let why = "an archway has no leaf: no material, and it stands open";
                self.found(Guard::ClashAndSupport, place, why);
                return None;
            }
            return Some(Transmission {
                sight: 1_000,
                sound: 1_000,
                gas: 1_000,
                heat: 1_000,
            });
        }
        let material = portal.material.as_deref().unwrap_or_default();
        let leaf = self.profile.leaves.get(material).copied();
        if leaf.is_none() {
            let why = format!("no leaf of {} is of `{material}`", self.profile.id);
            self.found(Guard::ProjectionParity, place, why);
        }
        leaf
    }
}

/// Numbers the groups of cells the client uncovers together: those that touch.
fn cutaway_groups(cells: &mut [Cell]) {
    let touch = |a: &Cell, b: &Cell| {
        let lap = |axis: usize| a.max_q[axis].min(b.max_q[axis]) - a.min_q[axis].max(b.min_q[axis]);
        // Along an edge, and not only at a corner.
        lap(0) >= 0 && lap(1) >= 0 && lap(0) + lap(1) > 0
    };
    let mut group = 0;
    for first in 0..cells.len() {
        if cells[first].cutaway_group != 0 {
            continue;
        }
        group += 1;
        let mut open = vec![first];
        while let Some(here) = open.pop() {
            cells[here].cutaway_group = group;
            for next in 0..cells.len() {
                if cells[next].cutaway_group == 0
                    && cells[here].level == cells[next].level
                    && touch(&cells[here], &cells[next])
                {
                    open.push(next);
                }
            }
        }
    }
}
