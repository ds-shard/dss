//! Writes the game's own pages ([`uo_world::reference`]) into the directory given, and takes away
//! those nothing makes any more. `cargo xtask docs` runs it.

use std::error::Error;
use std::path::PathBuf;
use std::{env, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let dir = env::args_os()
        .nth(1)
        .ok_or("usage: reference <directory>")?;
    let dir = PathBuf::from(dir);
    let pages = uo_world::reference::pages()?;
    for folder in uo_world::reference::FOLDERS {
        fs::create_dir_all(dir.join(folder))?;
        for entry in fs::read_dir(dir.join(folder))? {
            let name = entry?.file_name();
            let page = format!("{folder}/{}", name.to_string_lossy());
            if page.ends_with(".md") && !pages.contains_key(&page) {
                fs::remove_file(dir.join(page))?;
            }
        }
    }
    for (page, text) in &pages {
        fs::write(dir.join(page), text)?;
    }
    println!("{} pages in {}", pages.len(), dir.display());
    Ok(())
}
