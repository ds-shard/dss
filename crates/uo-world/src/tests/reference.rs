//! The pages of `docs/reference/` say what the game does (RFC-0055).

use std::collections::BTreeSet;
use std::path::Path;

use crate::reference::{FOLDERS, pages};

/// A rule or a number that changes without its page fails here: `cargo xtask docs` writes them.
#[test]
fn the_games_pages_say_what_the_game_does() -> Result<(), String> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference");
    let pages = pages()?;
    let mut stale = BTreeSet::new();
    for (page, text) in &pages {
        let held = std::fs::read_to_string(docs.join(page)).unwrap_or_default();
        if held != *text {
            stale.insert(page.clone());
        }
    }
    for folder in FOLDERS {
        let dir = docs.join(folder);
        let held = std::fs::read_dir(&dir).map_err(|why| format!("{}: {why}", dir.display()))?;
        for entry in held {
            let entry = entry.map_err(|why| why.to_string())?;
            let page = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if !pages.contains_key(&page) {
                stale.insert(page);
            }
        }
    }
    if stale.is_empty() {
        return Ok(());
    }
    let stale = stale.into_iter().collect::<Vec<_>>().join(", ");
    Err(format!(
        "the game changed and these pages of docs/reference/ did not: {stale}. Run `cargo xtask \
         docs` and commit what it writes"
    ))
}
