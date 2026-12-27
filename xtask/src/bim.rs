//! The guards of building blueprints (RFC-0065 §6): the eight of `dss-bim-compiler`, over every
//! blueprint of `blueprints/`.

use std::path::Path;

use dss_bim_compiler::{Guard, suite};

/// Ratchet: every blueprint is sound, for its defaults and for the edges of what it takes, and the
/// plan beside it is its own.
pub(crate) fn guard_blueprints(root: &Path) -> Result<(), String> {
    let (blueprints, instances) = suite::check_all(&root.join("blueprints"))?;
    let guards: Vec<_> = Guard::ALL.iter().map(|guard| guard.id()).collect();
    println!(
        "[xtask] {blueprints} building blueprint(s), {instances} instance(s): {}",
        guards.join(", ")
    );
    Ok(())
}
