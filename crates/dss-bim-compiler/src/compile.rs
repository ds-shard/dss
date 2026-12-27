//! The compiler (RFC-0065 §5): the parameters, the cell complex, the portals in its walls, and
//! then every guard that looks at one building.

use std::collections::BTreeMap;

use crate::building::{
    Building, Cell, LEVEL_STEP_MM, MAX_REACH_Q, Portal, PortalKind, PortalState, QUANTUM_MM,
    Transmission, Wall,
};
use crate::catalog::{Profile, Projection, heat_permille, sound_permille};
use crate::check;
use crate::finding::{Finding, Guard};
use crate::resolve::{Scope, resolve};
use crate::source::{Assembly, AssemblyKind, Blueprint, PortalSource, Quantity};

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

/// The floor of the one storey, worked out.
struct Storey {
    index: i16,
    floor_z_mm: i32,
    clear_height_mm: u32,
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
        let storey = self.storey();
        let xs = self.axis("x", &source.grids.x);
        let ys = self.axis("y", &source.grids.y);
        let (storey, xs, ys) = (storey?, xs?, ys?);
        let cells = self.cells(&storey, &xs, &ys)?;
        let walls = self.walls(&storey, &cells)?;
        let mut portals: Vec<Portal> = source
            .portals
            .iter()
            .filter_map(|it| self.portal(it, &storey, (&xs, &ys), &cells, &walls))
            .collect();
        portals.sort_by(|a, b| a.id.cmp(&b.id));
        let assemblies = self.assemblies.iter();
        Some(Building {
            id: source.meta.id.clone(),
            seed: self.seed,
            params: self.scope.params.clone(),
            assemblies: assemblies.map(|(&n, name)| (n, name.clone())).collect(),
            cells,
            walls,
            portals,
        })
    }

    fn storey(&mut self) -> Option<Storey> {
        let level = &self.source.levels[0];
        let place = |field: &str| format!("level/{}/{field}", level.index);
        let floor: Option<i32> = self.whole(&place("floor_z_mm"), &level.floor_z_mm);
        let clear: Option<u32> = self.whole(&place("clear_height_mm"), &level.clear_height_mm);
        let (floor_z_mm, clear_height_mm) = (floor?, clear?);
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
            return None;
        }
        if level.slab_thickness_mm == 0 {
            let why = "a floor as thin as nothing";
            self.found(Guard::QuantizationContract, place("slab_thickness_mm"), why);
        }
        Some(Storey {
            index: level.index,
            floor_z_mm,
            clear_height_mm,
        })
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

    /// The cells, by id. `None` where they are not laid out side by side.
    fn cells(
        &mut self,
        storey: &Storey,
        xs: &BTreeMap<String, i32>,
        ys: &BTreeMap<String, i32>,
    ) -> Option<Vec<Cell>> {
        let source = self.source;
        let cover = &source.levels[0].default_cover;
        let cover = cover
            .as_ref()
            .and_then(|name| self.assembly(name, AssemblyKind::Roof))
            .map(|(number, _)| number);
        let mut cells = Vec::with_capacity(source.cells.len());
        for cell in &source.cells {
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
        self.assemblies.insert(number, name.to_string());
        Some((number, it))
    }

    /// Every edge of every cell, each once, and the runs of them between the same two cells made
    /// one wall. `None` when what they are to be made of is not known.
    fn walls(&mut self, storey: &Storey, cells: &[Cell]) -> Option<Vec<Wall>> {
        // Keyed by the edge's first end and whether it runs along x: what lies on its lower side
        // (smaller y, or smaller x) and on its upper one.
        let mut edges: BTreeMap<(bool, i32, i32), Sides> = BTreeMap::new();
        for (nth, cell) in cells.iter().enumerate() {
            let nth = u16::try_from(nth).ok();
            let ([x0, y0], [x1, y1]) = (cell.min_q, cell.max_q);
            for x in x0..x1 {
                edges.entry((true, y0, x)).or_default()[1] = nth;
                edges.entry((true, y1, x)).or_default()[0] = nth;
            }
            for y in y0..y1 {
                edges.entry((false, x0, y)).or_default()[1] = nth;
                edges.entry((false, x1, y)).or_default()[0] = nth;
            }
        }
        let mut runs: Vec<((bool, i32, i32), i32, Sides)> = Vec::new();
        for ((along_x, line, at), sides) in edges {
            match runs.last_mut() {
                Some(((a, l, _), end, s)) if (*a, *l, *end, *s) == (along_x, line, at, sides) => {
                    *end += 1;
                }
                _ => runs.push(((along_x, line, at), at + 1, sides)),
            }
        }

        let source = self.source;
        let level = &source.levels[0];
        let mut walls = Vec::with_capacity(runs.len());
        let mut known = true;
        for ((along_x, line, from), to, sides) in runs {
            let indoor = |side: Option<u16>| {
                side.and_then(|nth| cells.get(usize::from(nth)))
                    .is_some_and(|cell| cell.enclosure == crate::building::Enclosure::Indoor)
            };
            // What faces the weather, on either side, is an exterior wall.
            let name = if indoor(sides[0]) && indoor(sides[1]) {
                &level.default_interior_wall
            } else {
                &level.default_exterior_wall
            };
            let Some(name) = name else {
                continue;
            };
            let Some((assembly, it)) = self.assembly(name, AssemblyKind::Wall) else {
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
        storey: &Storey,
        (xs, ys): (&BTreeMap<String, i32>, &BTreeMap<String, i32>),
        cells: &[Cell],
        walls: &[Wall],
    ) -> Option<Portal> {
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
            wall.along_x() == along_x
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
                if cells[next].cutaway_group == 0 && touch(&cells[here], &cells[next]) {
                    open.push(next);
                }
            }
        }
    }
}
