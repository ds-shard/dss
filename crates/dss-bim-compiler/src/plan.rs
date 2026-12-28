//! The plan of a building as SVG (RFC-0065 §5): its cells with their names and sizes, its walls as
//! thick as they are, the way each door opens, and what the guards found. One unit is a
//! millimetre and every number is whole, so the same building gives the same drawing.

use std::fmt::Write as _;

use crate::building::{Building, Cell, Portal, PortalKind, PortalState, QUANTUM_MM, Wall};
use crate::finding::Finding;

/// Room round the building, in millimetres.
const MARGIN: i64 = 1_000;
/// The height of a line of text.
const LINE: i64 = 260;

/// Draws `building` with `findings` under it. Multi-storey buildings are laid out side by side
/// per storey with stair markers (`▲` up / `▼` down); single-storey buildings keep the exact
/// canonical layout.
#[must_use]
pub fn draw(building: Option<&Building>, findings: &[Finding]) -> String {
    if let Some(it) = building {
        let levels: std::collections::BTreeSet<i16> = it.cells.iter().map(|c| c.level).collect();
        if levels.len() > 1 {
            return draw_multi_storey(it, &levels, findings);
        }
    }
    let (low, high) = building.map_or(([0; 2], [0; 2]), Building::bounds_q);
    let mm = |q: i32| i64::from(q) * QUANTUM_MM;
    let (x, y) = (mm(low[0]) - MARGIN, mm(low[1]) - MARGIN);
    // Wide enough for the longest thing found, at 150 mm or so a letter.
    let said = findings.iter().map(|it| it.to_string().chars().count());
    let said = i64::try_from(said.max().unwrap_or(0)).unwrap_or(0) * 150 + 500;
    let wide = (mm(high[0]) - mm(low[0]) + 2 * MARGIN).max(said);
    let lines = i64::try_from(findings.len()).unwrap_or(0) + 1;
    let tall = mm(high[1]) - mm(low[1]) + 2 * MARGIN + lines * LINE * 3 / 2;
    let mut out = String::new();
    let mut line = |text: std::fmt::Arguments<'_>| {
        // Writing to a `String` does not fail.
        let _ = writeln!(out, "{text}");
    };
    line(format_args!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x} {y} {wide} {tall}\" \
         font-family=\"sans-serif\" font-size=\"{LINE}\">"
    ));
    line(format_args!(
        "<rect x=\"{x}\" y=\"{y}\" width=\"{wide}\" height=\"{tall}\" fill=\"#fff\"/>"
    ));
    if let Some(it) = building {
        for cell in &it.cells {
            let wrong = concerns(findings, &format!("cell/{}", cell.id));
            line(format_args!("{}", cell_shape(cell, wrong)));
        }
        for wall in &it.walls {
            line(format_args!("{}", wall_shape(wall)));
        }
        for portal in &it.portals {
            if let Some(wall) = it.walls.get(usize::from(portal.wall)) {
                let wrong = concerns(findings, &format!("portal/{}", portal.id));
                line(format_args!("{}", portal_shape(it, wall, portal, wrong)));
            }
        }
    }
    let foot = mm(high[1]) + MARGIN;
    let title = building.map_or("no building", |it| it.id.as_str());
    line(format_args!(
        "<text x=\"{}\" y=\"{foot}\">{title}</text>",
        x + 250
    ));
    for (finding, nth) in findings.iter().zip(1_i64..) {
        line(format_args!(
            "<text x=\"{}\" y=\"{}\" fill=\"#c00\">{}</text>",
            x + 250,
            foot + nth * LINE * 3 / 2,
            escaped(&finding.to_string())
        ));
    }
    line(format_args!("</svg>"));
    out
}

/// Whether anything was found at `place`, or at a part of it.
fn concerns(findings: &[Finding], place: &str) -> bool {
    findings.iter().any(|it| {
        it.place
            .strip_prefix(place)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

fn cell_shape(cell: &Cell, wrong: bool) -> String {
    let mm = |q: i32| i64::from(q) * QUANTUM_MM;
    let (x, y) = (mm(cell.min_q[0]), mm(cell.min_q[1]));
    let (wide, deep) = (mm(cell.max_q[0]) - x, mm(cell.max_q[1]) - y);
    let fill = match (wrong, cell.playable) {
        (true, _) => "#fcc",
        (false, true) => "#f4efe4",
        (false, false) => "#ddd",
    };
    let (mid_x, mid_y) = (x + wide / 2, y + deep / 2);
    // Square metres, to the hundredth.
    let area = wide * deep / 10_000;
    format!(
        "<rect x=\"{x}\" y=\"{y}\" width=\"{wide}\" height=\"{deep}\" fill=\"{fill}\"/>\n\
         <text x=\"{mid_x}\" y=\"{mid_y}\" text-anchor=\"middle\">{}</text>\n\
         <text x=\"{mid_x}\" y=\"{}\" text-anchor=\"middle\" fill=\"#666\">{}.{:02} m²</text>",
        cell.id,
        mid_y + LINE * 3 / 2,
        area / 100,
        area % 100
    )
}

/// The stretch of `wall` from `from` to `to` millimetres along it, `thick` deep.
fn stretch(wall: &Wall, (from, to): (i64, i64), thick: i64) -> String {
    let [x, y] = wall.p0_q.map(|q| i64::from(q) * QUANTUM_MM);
    let half = thick / 2;
    let (x, y, wide, deep) = if wall.along_x() {
        (x + from, y - half, to - from, thick)
    } else {
        (x - half, y + from, thick, to - from)
    };
    format!("x=\"{x}\" y=\"{y}\" width=\"{wide}\" height=\"{deep}\"")
}

fn wall_shape(wall: &Wall) -> String {
    let long = i64::from(wall.length_q()) * QUANTUM_MM;
    let thick = i64::from(wall.thickness_mm);
    // An outer wall fills its corners.
    let over = if wall.exterior() { thick / 2 } else { 0 };
    let fill = if wall.load_bearing { "#333" } else { "#8a6d3b" };
    let rect = stretch(wall, (-over, long + over), thick);
    format!("<rect {rect} fill=\"{fill}\"/>")
}

/// The gap in the wall and, in a door, the leaf and the way it swings: into the second of the two
/// cells it joins, or into the first where the second is outside.
fn portal_shape(it: &Building, wall: &Wall, portal: &Portal, wrong: bool) -> String {
    let from = i64::from(portal.offset_q) * QUANTUM_MM;
    let wide = i64::from(portal.width_q) * QUANTUM_MM;
    let gap = stretch(wall, (from, from + wide), i64::from(wall.thickness_mm));
    let ink = if wrong { "#c00" } else { "#06c" };
    let mut shape = format!("<rect {gap} fill=\"#fff\" stroke=\"{ink}\" stroke-width=\"20\"/>");
    let [x0, y0] = wall.p0_q.map(|q| i64::from(q) * QUANTUM_MM);
    let at = |along: i64, across: i64| {
        if wall.along_x() {
            (x0 + along, y0 + across)
        } else {
            (x0 + across, y0 + along)
        }
    };
    match portal.kind {
        PortalKind::Archway => {}
        PortalKind::Window => {
            let ((ax, ay), (bx, by)) = (at(from, 0), at(from + wide, 0));
            let _ = write!(
                shape,
                "\n<path d=\"M{ax} {ay}L{bx} {by}\" stroke=\"{ink}\" stroke-width=\"30\"/>"
            );
        }
        PortalKind::Door => {
            let into = portal.sides[1].or(portal.sides[0]);
            let way = if wall.sides[1] == into { 1 } else { -1 };
            let ((ax, ay), (bx, by)) = (at(from, 0), at(from + wide, 0));
            let (cx, cy) = at(from, way * wide);
            // An arc turns clockwise or not by where the wall runs and which side it opens to.
            let turn = i32::from((way == 1) == wall.along_x());
            let (lx, ly) = if portal.state == PortalState::Open {
                (cx, cy)
            } else {
                (bx, by)
            };
            let _ = write!(
                shape,
                "\n<path d=\"M{bx} {by}A{wide} {wide} 0 0 {turn} {cx} {cy}\" fill=\"none\" \
                 stroke=\"{ink}\" stroke-width=\"15\" stroke-dasharray=\"60 40\"/>\n\
                 <path d=\"M{ax} {ay}L{lx} {ly}\" stroke=\"{ink}\" stroke-width=\"50\"/>"
            );
        }
    }
    let _ = write!(
        shape,
        "\n<!-- portal/{}: {} to {} -->",
        portal.id,
        it.side_name(portal.sides[0]),
        it.side_name(portal.sides[1])
    );
    shape
}

fn draw_multi_storey(
    it: &Building,
    levels: &std::collections::BTreeSet<i16>,
    findings: &[Finding],
) -> String {
    let (low, high) = it.bounds_q();
    let mm = |q: i32| i64::from(q) * QUANTUM_MM;
    let panel_w = mm(high[0]) - mm(low[0]) + 2 * MARGIN;
    let (x, y) = (mm(low[0]) - MARGIN, mm(low[1]) - MARGIN);
    let said = findings.iter().map(|f| f.to_string().chars().count());
    let said = i64::try_from(said.max().unwrap_or(0)).unwrap_or(0) * 150 + 500;
    let wide = (panel_w * i64::try_from(levels.len()).unwrap_or(1)).max(said);
    let lines = i64::try_from(findings.len()).unwrap_or(0) + 1;
    let tall = mm(high[1]) - mm(low[1]) + 2 * MARGIN + lines * LINE * 3 / 2;
    let mut out = String::new();
    let mut line = |text: std::fmt::Arguments<'_>| {
        let _ = writeln!(out, "{text}");
    };
    line(format_args!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x} {y} {wide} {tall}\" \
         font-family=\"sans-serif\" font-size=\"{LINE}\">"
    ));
    line(format_args!(
        "<rect x=\"{x}\" y=\"{y}\" width=\"{wide}\" height=\"{tall}\" fill=\"#fff\"/>"
    ));
    for (idx, &lvl) in levels.iter().enumerate() {
        let dx = panel_w * i64::try_from(idx).unwrap_or(0);
        line(format_args!("<g transform=\"translate({dx}, 0)\">"));
        line(format_args!(
            "<text x=\"{}\" y=\"{}\" fill=\"#333\" font-weight=\"bold\">Level {lvl}</text>",
            x + 250,
            y + LINE * 2
        ));
        for cell in it.cells.iter().filter(|c| c.level == lvl) {
            let wrong = concerns(findings, &format!("cell/{}", cell.id));
            line(format_args!("{}", cell_shape(cell, wrong)));
        }
        for wall in it.walls.iter().filter(|w| w.level == lvl) {
            line(format_args!("{}", wall_shape(wall)));
        }
        for portal in &it.portals {
            if let Some(wall) = it.walls.get(usize::from(portal.wall))
                && wall.level == lvl
            {
                let wrong = concerns(findings, &format!("portal/{}", portal.id));
                line(format_args!("{}", portal_shape(it, wall, portal, wrong)));
            }
        }
        for stair in &it.stairs {
            let wrong = concerns(findings, &format!("stair/{}", stair.id));
            let ink = if wrong { "#c00" } else { "#06c" };
            for (cell_idx, arrow) in [(stair.from_cell, "▲"), (stair.to_cell, "▼")] {
                if let Some(cell) = it.cells.get(usize::from(cell_idx))
                    && cell.level == lvl
                {
                    let cx = (mm(cell.min_q[0]) + mm(cell.max_q[0])) / 2;
                    let cy = mm(cell.min_q[1]) + LINE * 2;
                    line(format_args!(
                        "<text x=\"{cx}\" y=\"{cy}\" text-anchor=\"middle\" fill=\"{ink}\">{arrow} {}</text>",
                        escaped(&stair.id)
                    ));
                }
            }
        }
        line(format_args!("</g>"));
    }
    let foot = mm(high[1]) + MARGIN;
    line(format_args!(
        "<text x=\"{}\" y=\"{foot}\">{}</text>",
        x + 250,
        escaped(&it.id)
    ));
    for (finding, nth) in findings.iter().zip(1_i64..) {
        line(format_args!(
            "<text x=\"{}\" y=\"{}\" fill=\"#c00\">{}</text>",
            x + 250,
            foot + nth * LINE * 3 / 2,
            escaped(&finding.to_string())
        ));
    }
    line(format_args!("</svg>"));
    out
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
