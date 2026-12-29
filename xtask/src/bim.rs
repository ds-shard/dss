//! Structural guard for `data/places/` documents and `materials.toml` (RFC-0067 §9).

use std::path::Path;

use uo_data::places::{Body, Materials, Places};

/// Ratchet: every embedded place document parses cleanly, cross-references resolve, and every
/// building projects against `data/places/materials.toml`.
pub(crate) fn guard_blueprints(_root: &Path) -> Result<(), String> {
    let places = Places::embedded().map_err(|err| err.to_string())?;
    let materials = Materials::embedded().map_err(|err| err.to_string())?;
    let mut buildings = 0usize;
    let mut total = 0usize;
    for place in places.iter() {
        total += 1;
        if matches!(place.body(), Body::Building(_)) {
            place.project_building(&materials, 0)?;
            buildings += 1;
        }
    }
    println!("[xtask] {total} place document(s) ({buildings} building(s)) validated");
    Ok(())
}
