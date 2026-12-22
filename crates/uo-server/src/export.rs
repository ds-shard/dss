//! `--export-maps <dir>`: writes the map files a client needs to walk the land the shard grows
//! (Rafdonia, RFC-0033 §1), which its own files show as open sea.
//!
//! The land goes out as `map0LegacyMUL.uop` and `map0.mul`: ClassicUO and GUO read the first
//! on a UOP install (one with a `MainMisc.uop`) and the second on an older one. The variants of
//! facet 0 a stock install also holds (`map0xLegacyMUL.uop`, `staidx0x.mul`, `statics0x.mul`)
//! need no line of their own: both clients show them only to a shard that sets bit `0x8000` of
//! the character list flags (`0xA9`), and this one does not.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use uo_types::{Facet, Point3D};
use uo_world::open_rafdonia;

/// The list of replaced files, `name=path` a line, that both clients take as `files_override`.
pub(crate) const OVERRIDE_FILE: &str = "files_override.txt";

/// What [`export_maps`] wrote.
#[derive(Debug)]
struct Exported {
    /// Every map file, by its full path.
    files: Vec<PathBuf>,
    /// The [`OVERRIDE_FILE`] that names them.
    overrides: PathBuf,
    /// Where new characters are born on this land.
    plaza: Point3D,
}

/// Runs the mode and prints what it wrote, or why it wrote nothing.
pub(crate) fn run(dir: &Path, data_dir: Option<&Path>, rafdonia_seed: Option<u64>) -> ExitCode {
    let exported = match export_maps(dir, data_dir, rafdonia_seed) {
        Ok(exported) => exported,
        Err(err) => {
            eprintln!("error: --export-maps: {err}");
            return ExitCode::FAILURE;
        }
    };
    for file in &exported.files {
        let bytes = fs::metadata(file).map_or(0, |meta| meta.len());
        println!("wrote {} ({bytes} bytes)", file.display());
    }
    println!("wrote {}", exported.overrides.display());
    let plaza = exported.plaza;
    println!(
        "Give the last one to the client as its files_override; characters are born at ({}, {}).",
        plaza.x, plaza.y
    );
    ExitCode::SUCCESS
}

/// Writes the files of every facet the shard grows (facet 0, when it is Rafdonia) into `dir`,
/// made when missing, and the [`OVERRIDE_FILE`] that names them. The client install the shard
/// reads is never written into.
fn export_maps(
    dir: &Path,
    data_dir: Option<&Path>,
    rafdonia_seed: Option<u64>,
) -> Result<Exported, String> {
    let seed = rafdonia_seed.ok_or(
        "nothing to write: the shard grows no land without rafdonia_seed (or --rafdonia \
         <seed>), and clients have every other map",
    )?;
    let data_dir = data_dir.ok_or("Rafdonia needs data_dir (or --data-dir <path>)")?;
    let dir = target(dir, data_dir)?;

    let (land, island) = open_rafdonia(data_dir, seed).map_err(|err| err.to_string())?;
    let failed = |what: &Path, err: io::Error| format!("cannot write {}: {err}", what.display());
    fs::create_dir_all(&dir).map_err(|err| failed(&dir, err))?;
    // The list goes last, and an old one first, so no client is pointed at half-written maps.
    let overrides = dir.join(OVERRIDE_FILE);
    match fs::remove_file(&overrides) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(failed(&overrides, err)),
        _ => {}
    }
    let facet = land
        .export_client_files(Facet::Felucca, &dir)
        .map_err(|err| err.to_string())?;
    let mut files = facet.maps;
    files.extend([facet.staidx, facet.statics]);

    let mut list = format!("# Rafdonia grown from seed {seed}, by uo-server --export-maps\n");
    for file in &files {
        let name = file.file_name().unwrap_or_default();
        list += &format!("{}={}\n", name.display(), file.display());
    }
    fs::write(&overrides, list).map_err(|err| failed(&overrides, err))?;
    Ok(Exported {
        files,
        overrides,
        plaza: island.plaza(),
    })
}

/// The real path of the folder to write, checked: not in a client install, and one the lines of
/// [`OVERRIDE_FILE`] can hold.
fn target(dir: &Path, data_dir: &Path) -> Result<PathBuf, String> {
    let real = |path: &Path| real_path(path).map_err(|err| format!("{}: {err}", path.display()));
    let (target, install) = (real(dir)?, real(data_dir)?);
    if target.starts_with(&install) {
        return Err(format!(
            "{} is in the client install {}, which is never written into; choose a folder \
             outside it",
            target.display(),
            install.display()
        ));
    }
    // Another install than the one the shard reads: these files would replace its own.
    if holds_client_data(&target)
        .map_err(|err| format!("cannot list {} to check it: {err}", target.display()))?
    {
        return Err(format!(
            "{} holds a client install (it has a tiledata.mul), which is never written into; \
             choose a folder of its own",
            target.display()
        ));
    }
    match target.to_str() {
        Some(path) if !path.contains(['=', '\n', '\r']) => Ok(target),
        _ => Err(format!(
            "clients cannot read a {OVERRIDE_FILE} with {} in it: they split its lines at '='; \
             choose a folder without '=' or odd characters in its path",
            target.display()
        )),
    }
}

/// Whether `dir` holds a `tiledata.mul`, in any ASCII case as `ClientData::open` finds it. A
/// folder that does not exist yet holds nothing.
fn holds_client_data(dir: &Path) -> io::Result<bool> {
    let entries = match fs::read_dir(dir) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        entries => entries?,
    };
    for entry in entries {
        if entry?.file_name().eq_ignore_ascii_case("tiledata.mul") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `path` made absolute with every link and `..` followed, though its last folders may not
/// exist yet.
fn real_path(path: &Path) -> io::Result<PathBuf> {
    let mut real = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        if part == Component::ParentDir {
            real.pop();
            continue;
        }
        real.push(part);
        match fs::canonicalize(&real) {
            Ok(found) => real = found,
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use uo_types::Direction;
    use uo_world::open_client_data;

    use super::*;

    const SEED: u64 = 24301;

    /// A folder under the temp dir with a synthetic client install in `install`, removed on
    /// drop.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Scratch {
        fn new(name: &str) -> Result<Self, String> {
            let dir = std::env::temp_dir().join(format!("uo-server-{name}-{}", std::process::id()));
            fs::create_dir_all(dir.join("install")).map_err(text)?;
            // Real, so that the paths tests expect are the ones the mode prints.
            let scratch = Self(fs::canonicalize(dir).map_err(text)?);
            let install = scratch.install();
            fs::write(install.join("tiledata.mul"), tiledata()).map_err(text)?;
            // Trammel, which floor 1 plays on: 896 x 512 empty blocks, as sparse files.
            for (file, bytes) in [("map1.mul", 196), ("staidx1.mul", 12), ("statics1.mul", 0)] {
                let file = fs::File::create(install.join(file)).map_err(text)?;
                file.set_len(896 * 512 * bytes).map_err(text)?;
            }
            Ok(scratch)
        }

        fn install(&self) -> PathBuf {
            self.0.join("install")
        }
    }

    fn text(err: impl ToString) -> String {
        err.to_string()
    }

    /// `tiledata.mul` (7.0.9.0+ layout) with the flags of what Rafdonia is made of: water
    /// nobody walks on, decks that carry a walker, and walls, trees and boulders in the way.
    fn tiledata() -> Vec<u8> {
        const IMPASSABLE: u64 = 0x40;
        const WET: u64 = 0x80;
        const SURFACE: u64 = 0x200;
        let mut out = Vec::new();
        for id in 0..0x4000 {
            if id % 32 == 0 {
                out.extend([0; 4]);
            }
            let water = (0xA8..=0xAB).contains(&id);
            let flags = if water { IMPASSABLE | WET } else { 0 };
            out.extend(flags.to_le_bytes());
            out.extend([0; 22]);
        }
        for id in 0..0x1900 {
            if id % 32 == 0 {
                out.extend([0; 4]);
            }
            let (flags, height) = match id {
                0x04A9..=0x04AC => (SURFACE, 0),
                0x18DF..=0x18E9 => (0, 1),
                _ => (IMPASSABLE, 20),
            };
            out.extend(flags.to_le_bytes());
            out.extend([0; 12]);
            out.push(height);
            out.extend([0; 20]);
        }
        out
    }

    /// Reads the list as both clients do (`UOFilesOverrideMap.cs`): `#` and `;` start a
    /// comment, and a line counts when '=' splits it in exactly two.
    fn read_overrides(path: &Path) -> Result<Vec<(String, PathBuf)>, String> {
        let list = fs::read_to_string(path).map_err(text)?;
        Ok(list
            .lines()
            .filter(|line| !line.trim_start_matches(' ').starts_with(['#', ';']))
            .filter_map(|line| match line.split('=').collect::<Vec<_>>()[..] {
                [name, path] => Some((name.to_lowercase(), PathBuf::from(path))),
                _ => None,
            })
            .collect())
    }

    #[test]
    fn a_client_walks_the_land_the_shard_grows_in_both_formats() -> Result<(), String> {
        let scratch = Scratch::new("export-maps")?;
        let install = scratch.install();
        let exported = export_maps(&scratch.0.join("new/maps"), Some(&install), Some(SEED))?;

        let overrides = scratch.0.join("new/maps/files_override.txt");
        assert_eq!(exported.overrides, overrides);
        let listed = read_overrides(&overrides)?;
        let names: Vec<&str> = listed.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "map0.mul",
                "map0legacymul.uop",
                "staidx0.mul",
                "statics0.mul"
            ]
        );
        assert!(listed.iter().map(|(_, path)| path).eq(&exported.files));

        let (shard, island) = open_rafdonia(&install, SEED).map_err(text)?;
        assert_eq!(exported.plaza, island.plaza());
        for other_format in ["map0legacymul.uop", "map0.mul"] {
            // What a client of one format sees: its own files, and the listed ones but the
            // land of the other format.
            let client = scratch.0.join(format!("without-{other_format}"));
            fs::create_dir(&client).map_err(text)?;
            let tiledata = install.join("tiledata.mul");
            fs::hard_link(tiledata, client.join("tiledata.mul")).map_err(text)?;
            for (name, path) in listed.iter().filter(|(name, _)| name != other_format) {
                fs::hard_link(path, client.join(name)).map_err(text)?;
            }
            let client = open_client_data(&client).map_err(text)?;

            let (west, north, east, south) = island.plaza_bounds();
            let plaza = (north..=south).flat_map(|y| (west..=east).map(move |x| (x, y)));
            let sample = (0..4096)
                .step_by(37)
                .flat_map(|y| (0..7168).step_by(41).map(move |x| (x, y)));
            let (mut sea, mut dry, mut with_statics) = (0, 0, 0);
            for (x, y) in plaza.chain(sample) {
                let land = client.land(Facet::Felucca, x, y).map_err(text)?;
                let statics = client.statics(Facet::Felucca, x, y).map_err(text)?;
                assert_eq!(
                    (land, &statics),
                    (
                        shard.land(Facet::Felucca, x, y).map_err(text)?,
                        &shard.statics(Facet::Felucca, x, y).map_err(text)?
                    ),
                    "({x}, {y}) without {other_format}"
                );
                if (0xA8..=0xAB).contains(&land.id) {
                    sea += 1;
                } else {
                    dry += 1;
                }
                with_statics += usize::from(!statics.is_empty());
            }
            assert!(
                sea > 1000 && dry > 1000 && with_statics > 10,
                "sampled {sea} sea tiles, {dry} dry ones, {with_statics} with statics"
            );

            // Eight steps in each direction from where characters are born.
            for direction in (0..8).map(|wire| Direction::from_wire(wire).0) {
                let mut at = island.plaza();
                for _ in 0..8 {
                    let step = client.resolve_step(Facet::Felucca, at, direction);
                    at = step.map_err(text)?.position().ok_or_else(|| {
                        format!("no step {direction:?} from {at:?} without {other_format}")
                    })?;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn nothing_is_written_without_land_to_grow_or_into_a_client_install() -> Result<(), String> {
        let scratch = Scratch::new("export-refused")?;
        let install = scratch.install();
        let maps = scratch.0.join("maps");
        let refused =
            |dir: &Path, data_dir: Option<&Path>, seed: Option<u64>, why: &str| match export_maps(
                dir, data_dir, seed,
            ) {
                Ok(exported) => Err(format!("{} was written: {exported:?}", dir.display())),
                Err(err) if err.contains(why) => Ok(()),
                Err(err) => Err(format!("expected '{why}' for {}: {err}", dir.display())),
            };
        refused(&maps, Some(&install), None, "nothing to write")?;
        refused(&maps, None, Some(SEED), "needs data_dir")?;
        // No client data there: refused before the folder is made.
        refused(
            &maps,
            Some(&scratch.0.join("gone")),
            Some(SEED),
            "tiledata.mul",
        )?;

        // The install itself, a folder in it, and the ways round: links, and '..'.
        let link = scratch.0.join("link");
        symlink(&install, &link).map_err(text)?;
        let inside = "in the client install";
        for dir in [
            install.clone(),
            install.join("maps/rafdonia"),
            link.clone(),
            link.join("maps"),
            scratch.0.join("new/../install/maps"),
            scratch.0.join("new/../link/maps"),
        ] {
            refused(&dir, Some(&install), Some(SEED), inside)?;
            refused(&dir, Some(&link), Some(SEED), inside)?;
        }
        // Installs that are not the shard's, in either spelling the loader takes.
        let others = [("lower", "tiledata.mul"), ("mixed", "TileData.mul")];
        for (dir, tiledata) in others {
            let other = scratch.0.join(dir);
            fs::create_dir(&other).map_err(text)?;
            fs::write(other.join(tiledata), []).map_err(text)?;
            refused(&other, Some(&install), Some(SEED), "holds a client install")?;
        }
        // What cannot be listed may be an install.
        let unlisted = scratch.0.join("file");
        fs::write(&unlisted, []).map_err(text)?;
        refused(&unlisted, Some(&install), Some(SEED), "cannot list")?;

        for odd in ["seed=24301", "two\nlines"] {
            let dir = scratch.0.join(odd).join("maps");
            refused(&dir, Some(&install), Some(SEED), "clients cannot read")?;
        }

        let mut left: Vec<_> = fs::read_dir(&scratch.0)
            .map_err(text)?
            .map(|entry| entry.map(|entry| entry.file_name()).map_err(text))
            .collect::<Result<_, _>>()?;
        left.sort();
        assert_eq!(left, ["file", "install", "link", "lower", "mixed"]);
        assert_eq!(fs::read_dir(&install).map_err(text)?.count(), 4);
        for (dir, _) in others {
            assert_eq!(fs::read_dir(scratch.0.join(dir)).map_err(text)?.count(), 1);
        }
        Ok(())
    }
}
