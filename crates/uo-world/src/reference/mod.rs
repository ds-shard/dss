//! The game described by itself: the pages of `docs/reference/` that `cargo xtask docs` writes
//! (RFC-0056), in Portuguese, the language of the shard.
//!
//! `guide/` is for who plays: what anybody learns in town, from a shop or from a craft's menu.
//! `secrets/` is what the game leaves to find out, for who makes it: what an essence does, how its
//! chance grows, what creatures strike with, where metal lies.
//!
//! Every number here is asked of what the shard plays by: its constants and tables, the plaza it
//! lays, or a small world in which an essence is absorbed and cast (`secrets`). The sentences
//! around them are this module's, and say nothing that a number could. What the shard has one of
//! for each kind (a word, a role, a pet's order) is told by an exhaustive `match`, so a new kind
//! does not build until it is described. The creatures' own numbers and what they drop are laid
//! out from their catalog, in `docs/design/catalogs/`, and not again here.
//!
//! Nothing of this runs in a shard. `tests/reference.rs` holds the pages to it.

use std::collections::BTreeMap;

use uo_ecsr::EssenceColor;

use crate::food::TICKS_PER_SECOND;
use crate::items::ItemType;
use crate::{harvest, metal_tiers};

mod guide;
mod secrets;

/// The folders whose Markdown files are all pages of [`pages`].
pub const FOLDERS: [&str; 2] = ["guide", "secrets"];

/// Every page: its path in `docs/reference/`, and its text.
///
/// # Errors
/// The small world of the essences refused something the shard does, which it says.
pub fn pages() -> Result<BTreeMap<String, String>, String> {
    let mut pages = BTreeMap::new();
    for (folder, title, lead, held) in [
        ("guide", "Guia do jogador", guide::LEAD, guide::pages()),
        ("secrets", "Segredos", secrets::LEAD, secrets::pages()?),
    ] {
        let mut index = heading(title, lead);
        index.push('\n');
        for page in held {
            index.push_str(&format!(
                "- [{}]({}): {}\n",
                page.title, page.file, page.about
            ));
            let about = format!("{}.", capital(page.about));
            let text = heading(page.title, &about) + &page.body;
            pages.insert(format!("{folder}/{}", page.file), text);
        }
        pages.insert(format!("{folder}/README.md"), index);
    }
    Ok(pages)
}

/// A page before its heading.
struct Page {
    file: &'static str,
    title: &'static str,
    /// What it holds, for the index: a phrase in lower case without its full stop.
    about: &'static str,
    body: String,
}

fn heading(title: &str, lead: &str) -> String {
    format!(
        "<!-- Gerado por `cargo xtask docs` a partir do jogo (crates/uo-world/src/reference/). \
         Não edite à mão. -->\n\n# {title}\n\n{lead}\n"
    )
}

/// `text` with its first letter in upper case.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// A Markdown table.
struct Grid(String);

impl Grid {
    fn new(head: &[&str]) -> Self {
        let mut grid = Self(String::new());
        grid.line(head);
        grid.line(&vec!["---"; head.len()]);
        grid
    }

    fn row<const N: usize>(&mut self, cells: [String; N]) {
        self.line(&cells.each_ref().map(String::as_str));
    }

    fn line(&mut self, cells: &[&str]) {
        self.0.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
}

/// `ticks` as a clock tells it: "2 h", "1 h 30 min", "45 s", "1,25 s".
fn time(ticks: u64) -> String {
    let seconds = ticks / TICKS_PER_SECOND;
    let left = ticks % TICKS_PER_SECOND;
    let (hours, minutes) = (seconds / 3_600, seconds / 60 % 60);
    let mut said = Vec::new();
    if hours > 0 {
        said.push(format!("{hours} h"));
    }
    if minutes > 0 {
        said.push(format!("{minutes} min"));
    }
    if !seconds.is_multiple_of(60) || left > 0 || said.is_empty() {
        // A tick is five hundredths of a second.
        let hundredths = (seconds % 60) * 100 + left * 100 / TICKS_PER_SECOND;
        said.push(format!("{} s", hundreds(hundredths)));
    }
    said.join(" ")
}

/// `hundredths` of something, with a decimal comma and no idle zeros: 1, 0,5, 1,25.
fn hundreds(hundredths: u64) -> String {
    let fixed = format!("{},{:02}", hundredths / 100, hundredths % 100);
    let short = fixed.trim_end_matches('0').trim_end_matches(',');
    short.to_string()
}

/// A skill value kept in tenths, as a player reads it: 25, 62,5. None is below zero.
fn skill_points(tenths: i16) -> String {
    hundreds(u64::from(tenths.max(0).unsigned_abs()) * 10)
}

/// The name of the skill of the catalog with this id.
fn skill_name(id: u16) -> String {
    let content = crate::Content::default_embedded();
    let skill = content.skills.get(id);
    skill.map_or_else(|| format!("skill {id}"), |skill| skill.name.clone())
}

/// The item type of this name, whichever system of the shard makes it.
fn item(item_type: &str) -> Option<ItemType> {
    let content = crate::Content::default_embedded();
    metal_tiers::material_builtin_type(&content.recipes, &content.metals, item_type)
        .map(|(item, _)| item)
        .or_else(|| {
            harvest::any_builtin_type(
                &content.catalog,
                &content.recipes,
                &content.metals,
                item_type,
            )
        })
}

/// What a player reads on an item of this type.
fn item_name(item_type: &str) -> String {
    let content = crate::Content::default_embedded();
    let magic_stone = &content.catalog.magic_stone.0;
    if item_type == magic_stone.item_type {
        return magic_stone.name.clone();
    }
    item(item_type).map_or_else(|| format!("`{item_type}`"), |item| item.name)
}

const fn color_name(color: EssenceColor) -> &'static str {
    match color {
        EssenceColor::White => "branca",
        EssenceColor::Yellow => "amarela",
        EssenceColor::Red => "vermelha",
        EssenceColor::Green => "verde",
        EssenceColor::Black => "preta",
        EssenceColor::Blue => "azul",
        EssenceColor::Rainbow => "arco-íris",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_a_clock_tells_it() {
        for (ticks, told) in [
            (0, "0 s"),
            (25, "1,25 s"),
            (30, "1,5 s"),
            (900, "45 s"),
            (12_000, "10 min"),
            (13_220, "11 min 1 s"),
            (144_000, "2 h"),
            (108_000, "1 h 30 min"),
        ] {
            assert_eq!(time(ticks), told);
        }
    }

    #[test]
    fn a_skill_reads_as_its_window_shows_it() {
        assert_eq!(skill_points(250), "25");
        assert_eq!(skill_points(625), "62,5");
        assert_eq!(skill_points(-250), "0");
    }
}
