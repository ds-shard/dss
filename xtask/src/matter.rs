//! `cargo xtask matter`: the shard's catalogue of art, `data/matter/` (RFC-0068 §2).
//!
//! `add` takes from an install of the client (`UO_DATA_DIR`) what form art has and how high it
//! stands, and `check` tells where the catalogue and an install disagree. The rules are
//! `uo_data::matter`'s.

use std::fs;
use std::path::{Path, PathBuf};

use uo_data::TileData;
use uo_data::matter::Catalogue;

const USAGE: &str = "usage: UO_DATA_DIR=<install> cargo xtask matter check | add <family> <id | id-id>...  \
     (ids in hexadecimal; families: the files of data/matter/)";

/// Runs `cargo xtask matter <args>`.
pub(crate) fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let known = Catalogue::embedded().map_err(|err| err.to_string())?;
    match args {
        [only] if only == "check" => {
            let differs = known.differs_from(&install()?);
            if differs.is_empty() {
                let (land, things) = known.count();
                println!("[xtask] {land} land tiles and {things} things are as the install says");
                Ok(())
            } else {
                Err(format!("data/matter/: {}", differs.join("\n  ")))
            }
        }
        [add, family, art @ ..] if add == "add" && !art.is_empty() => {
            let added = known.with(family, &art.join(" "), &install()?);
            let (new, added) = added.map_err(|err| err.to_string())?;
            let path = root.join("data/matter").join(format!("{family}.toml"));
            fs::write(&path, new.render(family))
                .map_err(|err| format!("{}: {err}", path.display()))?;
            println!("[xtask] {added} new in {}", path.display());
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    }
}

/// The `tiledata.mul` of the install at `UO_DATA_DIR`, which is only read.
fn install() -> Result<TileData, String> {
    let dir = std::env::var_os("UO_DATA_DIR").ok_or(USAGE)?;
    let path = PathBuf::from(dir).join("tiledata.mul");
    let wrong = |err: &dyn std::fmt::Display| format!("{}: {err}", path.display());
    let bytes = fs::read(&path).map_err(|err| wrong(&err))?;
    TileData::parse(&bytes).map_err(|err| wrong(&err))
}
