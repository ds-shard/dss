//! `--export-maps <dir>`: writes the map files a client needs to walk the land the shard grows
//! (Rafdonia, RFC-0033 §1, and the Labyrinth's first floor, RFC-0045), in place of what its own
//! files show there, and the land that map edits change (`--map-edits`).
//!
//! The land of facet `N` goes out as `mapN.mul`: `dss-client` reads an overridden one before the
//! `mapNLegacyMUL.uop` of its install (`MapLoader.cs`). The variants of facet 0 a stock install
//! also holds (`map0xLegacyMUL.uop`, `staidx0x.mul`, `statics0x.mul`) need no line of their own:
//! the client shows them only to a shard that sets bit `0x8000` of the character list flags
//! (`0xA9`), and this one does not.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use uo_types::{Facet, Point3D};
use uo_world::{lay_map_edits, open_client_data, open_rafdonia};

/// The list of replaced files, `name=path` a line, that both clients take as `files_override`.
pub(crate) const OVERRIDE_FILE: &str = "files_override.txt";

/// The land the shard is set to run on.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Land<'a> {
    /// The client install the shard reads.
    pub(crate) data_dir: Option<&'a Path>,
    /// The seed of Rafdonia, when it is facet 0.
    pub(crate) rafdonia_seed: Option<u64>,
    /// The world project laid over the land.
    pub(crate) map_edits: Option<&'a Path>,
}

/// What [`export_maps`] wrote.
#[derive(Debug)]
struct Exported {
    /// Every map file, by its full path.
    files: Vec<PathBuf>,
    /// The [`OVERRIDE_FILE`] that names them.
    overrides: PathBuf,
    /// Where new characters are born, when that is on Rafdonia.
    plaza: Option<Point3D>,
}

/// Runs the mode and prints what it wrote, or why it wrote nothing.
pub(crate) fn run(dir: &Path, land: &Land<'_>) -> ExitCode {
    let exported = match export_maps(dir, land) {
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
    println!("Give the last one to the client as its files_override.");
    if let Some(plaza) = exported.plaza {
        println!("Characters are born at ({}, {}).", plaza.x, plaza.y);
    }
    ExitCode::SUCCESS
}

/// Writes the files of every facet whose land is not the client's own into `dir`, made when
/// missing, and the [`OVERRIDE_FILE`] that names them: facets 0 and 1 when they are Rafdonia and
/// the Labyrinth's first floor, and the ones the map edits change. The client install the shard reads is never written into.
fn export_maps(dir: &Path, land: &Land<'_>) -> Result<Exported, String> {
    if land.rafdonia_seed.is_none() && land.map_edits.is_none() {
        return Err(
            "nothing to write: the shard grows no land without rafdonia_seed (or --rafdonia \
             <seed>) and changes none without map_edits (or --map-edits <dir>), and clients \
             have every other map"
                .to_string(),
        );
    }
    let data_dir = land
        .data_dir
        .ok_or("the land needs data_dir (or --data-dir <path>)")?;
    let dir = target(dir, data_dir)?;

    let text = |err: io::Error| err.to_string();
    let mut origin = Vec::new();
    let (mut terrain, plaza) = match land.rafdonia_seed {
        Some(seed) => {
            origin.push(format!("Rafdonia grown from seed {seed}"));
            let (terrain, island) = open_rafdonia(data_dir, seed).map_err(text)?;
            (terrain, Some(island.plaza()))
        }
        None => (open_client_data(data_dir).map_err(text)?, None),
    };
    let mut facets = BTreeSet::new();
    if plaza.is_some() {
        // The island and the Labyrinth's first floor.
        facets.extend([Facet::Felucca.id(), Facet::Trammel.id()]);
    }
    if let Some(project) = land.map_edits {
        let edited = lay_map_edits(&mut terrain, project).map_err(text)?;
        let blocks: usize = edited.iter().map(|(_, blocks)| blocks).sum();
        origin.push(format!("{blocks} blocks edited by hand"));
        facets.extend(edited.iter().map(|(facet, _)| facet.id()));
        if facets.is_empty() {
            return Err(format!(
                "nothing to write: {} edits no block",
                project.display()
            ));
        }
    }

    let failed = |what: &Path, err: io::Error| format!("cannot write {}: {err}", what.display());
    fs::create_dir_all(&dir).map_err(|err| failed(&dir, err))?;
    // The list goes last, and an old one first, so no client is pointed at half-written maps.
    let overrides = dir.join(OVERRIDE_FILE);
    match fs::remove_file(&overrides) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(failed(&overrides, err)),
        _ => {}
    }
    let mut files = Vec::new();
    for facet in facets.into_iter().filter_map(Facet::from_id) {
        let written = terrain
            .export_client_files(facet, &dir)
            .map_err(|err| err.to_string())?;
        files.extend([written.map, written.staidx, written.statics]);
    }

    let mut list = format!("# {}, by uo-server --export-maps\n", origin.join(", "));
    for file in &files {
        let name = file.file_name().unwrap_or_default();
        list += &format!("{}={}\n", name.display(), file.display());
    }
    fs::write(&overrides, list).map_err(|err| failed(&overrides, err))?;
    Ok(Exported {
        files,
        overrides,
        plaza,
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
    use std::sync::Arc;

    use uo_types::Direction;
    use uo_world::ClientData;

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
            // Trammel, which a shard on Rafdonia replaces, and Ilshenar, which its second floor
            // borrows: 896 x 512 and 288 x 200 empty blocks, as sparse files.
            for (id, blocks) in [(1, 896 * 512), (2, 288 * 200)] {
                for (file, bytes) in [("map", 196), ("staidx", 12), ("statics", 0)] {
                    let file = install.join(format!("{file}{id}.mul"));
                    let file = fs::File::create(file).map_err(text)?;
                    file.set_len(blocks * bytes).map_err(text)?;
                }
            }
            Ok(scratch)
        }

        fn install(&self) -> PathBuf {
            self.0.join("install")
        }

        /// A world project with one block edited: level grass with the static `id` on every
        /// tile, or on none.
        fn project(
            &self,
            facet: Facet,
            block: (u16, u16),
            z: i8,
            id: Option<u16>,
        ) -> Result<PathBuf, String> {
            let project = self.0.join("project");
            let (facet, (bx, by)) = (facet.id(), block);
            let land = vec![vec![format!("0003:{z}"); 8].join(" "); 8];
            let statics: Vec<_> = (0..64)
                .filter_map(|cell| {
                    let (id, x, y) = (format!("{:#06X}", id?), cell % 8, cell / 8);
                    Some(serde_json::json!({"id": id, "x": x, "y": y, "z": z, "hue": "0x0000"}))
                })
                .collect();
            let block = serde_json::json!({
                "format": 1, "facet": facet, "block": [bx, by], "land": land,
                "statics": statics,
            });
            let blocks = project.join(format!("blocks/{facet}"));
            fs::create_dir_all(&blocks).map_err(text)?;
            fs::write(project.join("project.json"), r#"{"format": 1}"#).map_err(text)?;
            fs::write(blocks.join(format!("{bx}_{by}.json")), block.to_string()).map_err(text)?;
            Ok(project)
        }

        /// What a client sees that was given `list`: its own files, and the listed ones over
        /// them.
        fn client(&self, list: &Path) -> Result<Arc<ClientData>, String> {
            let client = self.0.join("client");
            fs::create_dir(&client).map_err(text)?;
            let tiledata = self.install().join("tiledata.mul");
            fs::hard_link(tiledata, client.join("tiledata.mul")).map_err(text)?;
            for (name, path) in read_overrides(list)? {
                fs::hard_link(path, client.join(name)).map_err(text)?;
            }
            let facets: Vec<Facet> = (0..6)
                .filter(|facet| client.join(format!("map{facet}.mul")).exists())
                .filter_map(Facet::from_id)
                .collect();
            let land = ClientData::open(&client, &facets).map_err(text)?;
            Ok(Arc::new(land))
        }
    }

    fn rafdonia(install: &Path) -> Land<'_> {
        Land {
            data_dir: Some(install),
            rafdonia_seed: Some(SEED),
            map_edits: None,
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

    /// Reads the list as the client does (`UOFilesOverrideMap.cs`): `#` and `;` start a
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
    fn a_client_walks_the_land_the_shard_grows() -> Result<(), String> {
        let scratch = Scratch::new("export-maps")?;
        let install = scratch.install();
        let exported = export_maps(&scratch.0.join("new/maps"), &rafdonia(&install))?;

        let overrides = scratch.0.join("new/maps/files_override.txt");
        assert_eq!(exported.overrides, overrides);
        let listed = read_overrides(&overrides)?;
        let names: Vec<&str> = listed.iter().map(|(name, _)| name.as_str()).collect();
        let island = ["map0.mul", "staidx0.mul", "statics0.mul"];
        let floor1 = ["map1.mul", "staidx1.mul", "statics1.mul"];
        assert_eq!(names, [island, floor1].concat());
        assert!(listed.iter().map(|(_, path)| path).eq(&exported.files));

        let (shard, island) = open_rafdonia(&install, SEED).map_err(text)?;
        assert_eq!(exported.plaza, Some(island.plaza()));
        let client = scratch.client(&overrides)?;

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
                "({x}, {y})"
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
                at = step
                    .map_err(text)?
                    .position()
                    .ok_or_else(|| format!("no step {direction:?} from {at:?}"))?;
            }
        }

        // Every tile around the Monument Hall and the citadel, and a sample of the cavern.
        let around = |x: u16, y: u16| {
            (y - 72..=y + 72).flat_map(move |ty| (x - 72..=x + 72).map(move |tx| (tx, ty)))
        };
        let cavern = (0..2048)
            .step_by(23)
            .flat_map(|y| (0..2048).step_by(19).map(move |x| (x, y)));
        let (mut floor, mut walls) = (0, 0);
        for (x, y) in around(1024, 1024).chain(around(2336, 1024)).chain(cavern) {
            let land = client.land(Facet::Trammel, x, y).map_err(text)?;
            let statics = client.statics(Facet::Trammel, x, y).map_err(text)?;
            let shards = shard.land(Facet::Trammel, x, y).map_err(text)?;
            assert_eq!(land, shards, "({x}, {y})");
            let shards = shard.statics(Facet::Trammel, x, y).map_err(text)?;
            assert_eq!(statics, shards, "({x}, {y})");
            floor += usize::from(land.id != 2);
            walls += usize::from(!statics.is_empty());
        }
        assert!(
            floor > 1000 && walls > 100,
            "{floor} of floor, {walls} of wall"
        );
        Ok(())
    }

    /// On a facet the shard has no map of, every step is refused: whoever went down to it would
    /// stand still until the floor's expulsion.
    #[test]
    fn a_shard_on_rafdonia_has_the_land_of_the_floors_below() -> Result<(), String> {
        let scratch = Scratch::new("floors")?;
        let (shard, _) = open_rafdonia(&scratch.install(), SEED).map_err(text)?;
        for (floor, x, y) in [(Facet::Trammel, 1024, 1024), (Facet::Ilshenar, 1215, 467)] {
            let step = shard.resolve_step(floor, Point3D::new(x, y, 0), Direction::East);
            let to = step.map_err(text)?.position();
            assert_eq!(to, Some(Point3D::new(x + 1, y, 0)), "{floor:?}");
        }
        fs::remove_file(scratch.install().join("map2.mul")).map_err(text)?;
        let missing = open_rafdonia(&scratch.install(), SEED).map(|_| ());
        assert!(
            missing.is_err(),
            "an install without the second floor's map"
        );
        Ok(())
    }

    #[test]
    fn edited_land_stops_the_shard_and_the_client_alike() -> Result<(), String> {
        const WALL: u16 = 0x0080;
        let scratch = Scratch::new("export-edits")?;
        let install = scratch.install();
        let (mut shard, island) = open_rafdonia(&install, SEED).map_err(text)?;
        // The block east of the one where characters are born.
        let plaza = island.plaza();
        let (bx, by) = (plaza.x / 8 + 1, plaza.y / 8);
        let edge = Point3D::new(bx * 8 - 1, plaza.y, plaza.z);
        let east = |land: &ClientData| {
            let step = land.resolve_step(Facet::Felucca, edge, Direction::East);
            Ok::<_, String>(step.map_err(text)?.position())
        };
        assert_eq!(east(&shard)?.map(|at| at.x), Some(bx * 8));

        let project = scratch.project(Facet::Felucca, (bx, by), plaza.z, Some(WALL))?;
        let edited = lay_map_edits(&mut shard, &project).map_err(text)?;
        assert_eq!(edited, [(Facet::Felucca, 1)]);
        assert_eq!(east(&shard)?, None);

        let land = Land {
            map_edits: Some(&project),
            ..rafdonia(&install)
        };
        let exported = export_maps(&scratch.0.join("maps"), &land)?;
        assert_eq!(exported.files.len(), 6);
        let client = scratch.client(&exported.overrides)?;
        assert_eq!(east(&client)?, None);
        for (x, y) in (0..24).flat_map(|x| (0..24).map(move |y| (x, y))) {
            let (x, y) = (bx * 8 - 8 + x, by * 8 - 8 + y);
            assert_eq!(
                client.land(Facet::Felucca, x, y).map_err(text)?,
                shard.land(Facet::Felucca, x, y).map_err(text)?
            );
            assert_eq!(
                client.statics(Facet::Felucca, x, y).map_err(text)?,
                shard.statics(Facet::Felucca, x, y).map_err(text)?
            );
        }
        // Land in use is never changed under whoever walks on it.
        let _walker = Arc::clone(&shard);
        assert!(lay_map_edits(&mut shard, &project).is_err());
        Ok(())
    }

    #[test]
    fn edits_of_another_facet_go_out_with_the_island() -> Result<(), String> {
        let scratch = Scratch::new("export-edits-ilshenar")?;
        let install = scratch.install();
        let project = scratch.project(Facet::Ilshenar, (151, 58), 0, None)?;
        let land = Land {
            map_edits: Some(&project),
            ..rafdonia(&install)
        };
        let exported = export_maps(&scratch.0.join("maps"), &land)?;
        let listed = read_overrides(&exported.overrides)?;
        let names: Vec<&str> = listed.iter().map(|(name, _)| name.as_str()).collect();
        let island = ["map0.mul", "staidx0.mul", "statics0.mul"];
        let floor1 = ["map1.mul", "staidx1.mul", "statics1.mul"];
        let edited = ["map2.mul", "staidx2.mul", "statics2.mul"];
        assert_eq!(names, [island, floor1, edited].concat());
        Ok(())
    }

    #[test]
    fn nothing_is_written_without_land_to_grow_or_into_a_client_install() -> Result<(), String> {
        let scratch = Scratch::new("export-refused")?;
        let install = scratch.install();
        let maps = scratch.0.join("maps");
        let refused = |dir: &Path, data_dir: Option<&Path>, seed: Option<u64>, why: &str| {
            let land = Land {
                data_dir,
                rafdonia_seed: seed,
                map_edits: None,
            };
            match export_maps(dir, &land) {
                Ok(exported) => Err(format!("{} was written: {exported:?}", dir.display())),
                Err(err) if err.contains(why) => Ok(()),
                Err(err) => Err(format!("expected '{why}' for {}: {err}", dir.display())),
            }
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
        // The tile data and the three files of each of the two maps.
        assert_eq!(fs::read_dir(&install).map_err(text)?.count(), 7);
        for (dir, _) in others {
            assert_eq!(fs::read_dir(scratch.0.join(dir)).map_err(text)?.count(), 1);
        }
        Ok(())
    }
}
