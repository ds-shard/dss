//! The guards that look at one building (RFC-0065 §6): on the whole-tile grid, airtight, walkable,
//! reachable, carried and drawable. The first two of the nine are the compiler's own work, and the
//! last is [`crate::suite`]'s, since it takes two compilations.

use std::collections::BTreeMap;

use crate::building::{Building, Cell, Enclosure, Portal, PortalKind, QUANTUM_MM, TILE_Q, Wall};
use crate::catalog::{Junction, Projection};
use crate::finding::{Finding, Guard};

/// How wide who walks through is, and how much room is left on each side.
const AGENT_DIAMETER_MM: i64 = 600;
const MARGIN_MM: i64 = 100;
/// The least one walks through, in millimetres.
pub(crate) const CLEAR_WIDTH_MM: i64 = AGENT_DIAMETER_MM + 2 * MARGIN_MM;
/// The least one walks under, in millimetres.
pub(crate) const CLEAR_HEIGHT_MM: i64 = 2_000;

/// Runs them. `span_of` is how far each roof reaches with nothing under it, in quanta.
pub(crate) fn building(
    it: &Building,
    projection: &Projection,
    span_of: &dyn Fn(u16) -> Option<i64>,
    findings: &mut Vec<Finding>,
) {
    tile_grid(it, findings);
    airtight(it, findings);
    clearance(it, findings);
    reachability(it, findings);
    portals_apart(it, findings);
    support(it, span_of, findings);
    junctions(it, projection, findings);
}

/// Everything the static map paints must sit on whole tiles: cells and walls on tile
/// boundaries, and every portal a whole number of tiles wide starting on one (issue #523).
fn tile_grid(it: &Building, findings: &mut Vec<Finding>) {
    let aligned = |q: i32| q.rem_euclid(TILE_Q) == 0;
    let tile_mm = i64::from(TILE_Q) * QUANTUM_MM;
    for cell in &it.cells {
        for (axis, value) in [
            ("x", cell.min_q[0]),
            ("x", cell.max_q[0]),
            ("y", cell.min_q[1]),
            ("y", cell.max_q[1]),
        ] {
            if !aligned(value) {
                let why = format!(
                    "the {axis} boundary at {value} Q is off the tile grid: static tiles are \
                     {TILE_Q} Q ({tile_mm} mm) wide"
                );
                findings.push(Finding::new(
                    Guard::TileGrid,
                    format!("cell/{}", cell.id),
                    why,
                ));
            }
        }
    }
    for wall in &it.walls {
        for value in [wall.p0_q[0], wall.p0_q[1], wall.p1_q[0], wall.p1_q[1]] {
            if !aligned(value) {
                let why = format!(
                    "ends at {value} Q, off the tile grid: static walls are {TILE_Q} Q \
                     ({tile_mm} mm) wide"
                );
                findings.push(Finding::new(Guard::TileGrid, wall.path(), why));
                break;
            }
        }
    }
    for portal in &it.portals {
        let place = format!("portal/{}", portal.id);
        let width = i32::from(portal.width_q);
        if !aligned(width) {
            let why = format!(
                "{} Q wide ({} mm): a door, archway or window takes whole tiles, a multiple of \
                 {TILE_Q} Q ({tile_mm} mm)",
                portal.width_q,
                i64::from(portal.width_q) * QUANTUM_MM
            );
            findings.push(Finding::new(Guard::TileGrid, place.clone(), why));
        }
        if let Some(wall) = it.walls.get(usize::from(portal.wall)) {
            let wall_start = if wall.along_x() {
                wall.p0_q[0]
            } else {
                wall.p0_q[1]
            };
            let start = wall_start + i32::from(portal.offset_q);
            if !aligned(start) {
                let why = format!(
                    "starts at {start} Q ({} mm) from the building origin: it must begin on a \
                     tile edge, a multiple of {TILE_Q} Q ({tile_mm} mm)",
                    i64::from(start) * QUANTUM_MM
                );
                findings.push(Finding::new(Guard::TileGrid, place, why));
            }
        }
    }
}

/// The walls round the cell at `nth`.
fn walls_of(it: &Building, nth: usize) -> impl Iterator<Item = &Wall> {
    let nth = u16::try_from(nth).ok();
    it.walls
        .iter()
        .filter(move |wall| wall.sides.contains(&nth))
}

fn place(cell: &Cell) -> String {
    format!("cell/{}", cell.id)
}

/// An indoor cell has a wall on every edge, a cover, and no opening to the weather that has no
/// leaf.
fn airtight(it: &Building, findings: &mut Vec<Finding>) {
    let mut found = |place, why: String| {
        findings.push(Finding::new(Guard::CellAirtightness, place, why));
    };
    for (nth, cell) in it.cells.iter().enumerate() {
        if cell.enclosure != Enclosure::Indoor {
            continue;
        }
        let round = 2 * (cell.max_q[0] - cell.min_q[0] + cell.max_q[1] - cell.min_q[1]);
        let walled: i32 = walls_of(it, nth).map(Wall::length_q).sum();
        if walled != round {
            found(
                place(cell),
                format!("{walled} Q of its {round} Q have a wall"),
            );
        }
        if cell.cover.is_none() {
            found(place(cell), "nothing covers it".into());
        }
    }
    let indoor = |side: Option<u16>| {
        side.and_then(|nth| it.cells.get(usize::from(nth)))
            .is_some_and(|cell| cell.enclosure == Enclosure::Indoor)
    };
    for portal in &it.portals {
        if portal.kind == PortalKind::Archway && indoor(portal.sides[0]) != indoor(portal.sides[1])
        {
            let why = "an archway lets the weather into an indoor cell".into();
            found(format!("portal/{}", portal.id), why);
        }
    }
}

/// How much of a portal is left clear, in millimetres: at a corner, the wall that meets its own
/// takes half its thickness.
fn clear_width_mm(it: &Building, portal: &Portal, wall: &Wall) -> i64 {
    let met_at = |end: [i32; 2]| {
        let crossing = it.walls.iter().filter(|other| {
            other.level == wall.level
                && other.along_x() != wall.along_x()
                && (other.p0_q == end || other.p1_q == end)
        });
        crossing.map(|other| i64::from(other.thickness_mm)).max()
    };
    let mut clear = i64::from(portal.width_q) * QUANTUM_MM;
    if portal.offset_q == 0 {
        clear -= met_at(wall.p0_q).unwrap_or(0) / 2;
    }
    if i32::from(portal.offset_q) + i32::from(portal.width_q) == wall.length_q() {
        clear -= met_at(wall.p1_q).unwrap_or(0) / 2;
    }
    clear
}

/// One fits through every door and archway, and between the walls of every playable cell.
fn clearance(it: &Building, findings: &mut Vec<Finding>) {
    let mut narrow = |place: String, wide: i64, high: i64| {
        if wide < CLEAR_WIDTH_MM || high < CLEAR_HEIGHT_MM {
            let why = format!(
                "{wide} mm wide and {high} mm high: one needs {CLEAR_WIDTH_MM} by {CLEAR_HEIGHT_MM}"
            );
            findings.push(Finding::new(Guard::NavigationClearance, place, why));
        }
    };
    for portal in &it.portals {
        if let Some(wall) = it.walls.get(usize::from(portal.wall))
            && portal.kind != PortalKind::Window
        {
            let high = i64::from(portal.head_mm) - i64::from(portal.sill_mm);
            narrow(
                format!("portal/{}", portal.id),
                clear_width_mm(it, portal, wall),
                high,
            );
        }
    }
    for stair in &it.stairs {
        narrow(
            format!("stair/{}", stair.id),
            i64::from(stair.width_q) * QUANTUM_MM,
            i64::from(stair.clear_height_mm),
        );
    }
    for (nth, cell) in it.cells.iter().enumerate().filter(|(_, it)| it.playable) {
        // Across an axis, the thickest wall on each of the two sides.
        let across = |axis: usize| {
            let side = |at: i32| {
                let there = walls_of(it, nth)
                    .filter(|wall| wall.along_x() == (axis == 1) && wall.p0_q[axis] == at);
                i64::from(there.map(|wall| wall.thickness_mm).max().unwrap_or(0))
            };
            let (from, to) = (cell.min_q[axis], cell.max_q[axis]);
            i64::from(to - from) * QUANTUM_MM - (side(from) + side(to)) / 2
        };
        narrow(
            place(cell),
            across(0).min(across(1)),
            i64::from(cell.clear_height_mm),
        );
    }
}

/// One walks from outside to every playable cell, by doors and archways, shut or not.
fn reachability(it: &Building, findings: &mut Vec<Finding>) {
    let mut reached = vec![false; it.cells.len()];
    let mut open = vec![None];
    while let Some(here) = open.pop() {
        for portal in &it.portals {
            if portal.kind == PortalKind::Window {
                continue;
            }
            let [a, b] = portal.sides;
            for (from, to) in [(a, b), (b, a)] {
                if from == here
                    && let Some(cell) = to
                    && let Some(seen) = reached.get_mut(usize::from(cell))
                    && !*seen
                {
                    *seen = true;
                    open.push(to);
                }
            }
        }
        if let Some(cell_idx) = here {
            for stair in &it.stairs {
                let next = if stair.from_cell == cell_idx {
                    Some(stair.to_cell)
                } else if stair.to_cell == cell_idx {
                    Some(stair.from_cell)
                } else {
                    None
                };
                if let Some(next_cell) = next
                    && let Some(seen) = reached.get_mut(usize::from(next_cell))
                    && !*seen
                {
                    *seen = true;
                    open.push(Some(next_cell));
                }
            }
        }
    }
    for (cell, reached) in it.cells.iter().zip(reached) {
        if cell.playable && !reached {
            let why = "no door leads there from outside";
            findings.push(Finding::new(Guard::Reachability, place(cell), why));
        }
    }
}

/// No two portals of a wall take the same stretch of it.
fn portals_apart(it: &Building, findings: &mut Vec<Finding>) {
    for (nth, a) in it.portals.iter().enumerate() {
        for b in &it.portals[nth + 1..] {
            let end = |portal: &Portal| u32::from(portal.offset_q) + u32::from(portal.width_q);
            if a.wall == b.wall && u32::from(a.offset_q) < end(b) && u32::from(b.offset_q) < end(a)
            {
                let place = format!("portal/{}", a.id);
                let why = format!("stands partly in portal/{}", b.id);
                findings.push(Finding::new(Guard::ClashAndSupport, place, why));
            }
        }
    }
}

/// A cover reaches from one wall that bears it to another across the cell, the short way or the
/// long one, and no farther than it can.
fn support(it: &Building, span_of: &dyn Fn(u16) -> Option<i64>, findings: &mut Vec<Finding>) {
    for (nth, cell) in it.cells.iter().enumerate() {
        let Some(cover) = cell.cover else {
            continue;
        };
        let span = |axis: usize| {
            let borne = |at: i32| {
                let there = walls_of(it, nth)
                    .filter(|wall| wall.along_x() == (axis == 1) && wall.p0_q[axis] == at);
                let bearing = there.filter(|wall| wall.load_bearing).map(Wall::length_q);
                bearing.sum::<i32>() == cell.max_q[1 - axis] - cell.min_q[1 - axis]
            };
            let (from, to) = (cell.min_q[axis], cell.max_q[axis]);
            (borne(from) && borne(to)).then(|| i64::from(to - from))
        };
        let why = match [span(0), span(1)].into_iter().flatten().min() {
            None => "no two walls across from each other bear its cover".to_string(),
            Some(span) => match span_of(cover) {
                Some(most) if span > most => {
                    format!("its cover spans {span} Q with nothing under it: {most} at most")
                }
                _ => continue,
            },
        };
        findings.push(Finding::new(Guard::ClashAndSupport, place(cell), why));
    }
    // Vertical load-bearing continuity (`Supports`): every load-bearing wall on storey L > min_level
    // must rest continuously on load-bearing wall(s) directly below on storey L - 1.
    let levels: std::collections::BTreeSet<i16> = it.cells.iter().map(|c| c.level).collect();
    for wall in &it.walls {
        if !wall.load_bearing {
            continue;
        }
        let below = wall.level - 1;
        if !levels.contains(&below) {
            continue;
        }
        let axis = usize::from(!wall.along_x());
        let fixed = usize::from(wall.along_x());
        let line = wall.p0_q[fixed];
        let mut covered: i32 = 0;
        for under in it.walls.iter().filter(|w| {
            w.level == below
                && w.load_bearing
                && w.along_x() == wall.along_x()
                && w.p0_q[fixed] == line
        }) {
            let lo = wall.p0_q[axis].max(under.p0_q[axis]);
            let hi = wall.p1_q[axis].min(under.p1_q[axis]);
            if hi > lo {
                covered += hi - lo;
            }
        }
        if covered < wall.length_q() {
            findings.push(Finding::new(
                Guard::ClashAndSupport,
                wall.path(),
                format!(
                    "load-bearing wall has only {covered} Q of {} Q supported on storey {below}",
                    wall.length_q()
                ),
            ));
        }
    }
}

/// The client has a rule for every corner where walls meet.
fn junctions(it: &Building, projection: &Projection, findings: &mut Vec<Finding>) {
    // Which ways walls leave each corner: along x down and up, along y down and up.
    let mut corners: BTreeMap<(i16, [i32; 2]), [bool; 4]> = BTreeMap::new();
    for wall in &it.walls {
        let axis = if wall.along_x() { 0 } else { 2 };
        corners.entry((wall.level, wall.p0_q)).or_default()[axis + 1] = true;
        corners.entry((wall.level, wall.p1_q)).or_default()[axis] = true;
    }
    for ((level, [x, y]), ways) in corners {
        let shape = match ways.iter().filter(|&&way| way).count() {
            1 => Junction::End,
            2 if ways[0] == ways[1] => Junction::I,
            2 => Junction::L,
            3 => Junction::T,
            _ => Junction::X,
        };
        if !projection.junctions.contains(&shape) {
            let place = format!("corner/{level}/{x},{y}");
            let why = format!("the client has no rule for walls that meet in {shape:?}");
            findings.push(Finding::new(Guard::ProjectionParity, place, why));
        }
    }
}
