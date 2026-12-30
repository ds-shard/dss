//! Map edits made by hand in GUO's world editor (the World tab of `dss-client`).
//!
//! The editor keeps them in a *world project*, a folder it lays over a client's maps
//! (`docs/data_formats.md` section 9 of `dss-client`): `project.json`, and
//! `blocks/<facet>/<bx>_<by>.json` for each 8x8 block it replaces, land and statics together.
//! [`MapEdits::read`] reads one, never writing to it, and [`crate::ClientData::mount_edits`]
//! lays it over the facets the shard opened.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use uo_types::Facet;

use crate::error::DataError;
use crate::map::{LAND_CELLS, LandBlock, LandCell};
use crate::overlay::TerrainOverlay;
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource};

/// The only version of the project and block files there is.
const FORMAT: u32 = 1;

/// The journal the editor keeps while it replaces several blocks; one left behind means that
/// some are replaced and some are not.
const JOURNAL: &str = ".block-transaction.json";

/// The most statics of a block the client reads (`MapLoader.cs`); the ones after them would stop
/// people on the shard and show nowhere.
const MAX_STATICS: usize = 1024;

#[derive(Deserialize)]
struct ProjectFile {
    format: u32,
}

#[derive(Deserialize)]
struct BlockFile {
    format: u32,
    facet: u8,
    block: [u16; 2],
    /// A row of the block each: eight `ID:Z`, the id in hex.
    land: [String; 8],
    statics: Vec<StaticFile>,
}

#[derive(Deserialize)]
struct StaticFile {
    id: String,
    x: u8,
    y: u8,
    z: i8,
    hue: String,
}

/// One replaced block.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BlockEdit {
    cells: [LandCell; LAND_CELLS],
    statics: Vec<StaticTile>,
}

/// The blocks a world project replaces, by facet id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapEdits {
    facets: BTreeMap<u8, BTreeMap<BlockPos, BlockEdit>>,
}

impl MapEdits {
    /// Reads the world project in `dir`.
    ///
    /// # Errors
    /// `dir` is not a world project, the editor left an edit half done in it, or one of its
    /// block files cannot be read; the error names the file.
    pub fn read(dir: &Path) -> Result<Self, DataError> {
        let project = dir.join("project.json");
        let ProjectFile { format } = parse(&project)?;
        check_format(&project, format)?;
        let journal = dir.join(JOURNAL);
        if journal.exists() {
            return Err(bad(
                &journal,
                "the editor stopped halfway through an edit; open the project in it again to finish",
            ));
        }

        let mut edits = Self::default();
        let blocks = dir.join("blocks");
        // A new project has no such folder until its first edit.
        if !blocks.exists() {
            return Ok(edits);
        }
        for folder in entries(&blocks)? {
            if !folder.is_dir() {
                continue;
            }
            let facet = name(&folder)
                .parse()
                .ok()
                .and_then(Facet::from_id)
                .ok_or_else(|| bad(&folder, "is not named after a facet, 0 to 5"))?;
            let mut replaced = BTreeMap::new();
            for file in entries(&folder)? {
                if file.extension().is_some_and(|ext| ext == "json") {
                    let (pos, edit) = read_block(&file, facet)?;
                    replaced.insert(pos, edit);
                }
            }
            if !replaced.is_empty() {
                edits.facets.insert(facet.id(), replaced);
            }
        }
        Ok(edits)
    }

    /// The facets with edits and how many blocks of each are replaced, by facet id.
    pub fn facets(&self) -> impl Iterator<Item = (Facet, usize)> + '_ {
        self.facets
            .iter()
            .filter_map(|(id, blocks)| Some((Facet::from_id(*id)?, blocks.len())))
    }

    /// `base`, which is `facet`, with its edited blocks replaced. Block headers stay the base's,
    /// since the editor does not keep them.
    pub(crate) fn over(
        &self,
        facet: Facet,
        base: Arc<dyn TerrainSource>,
    ) -> Result<EditedTerrain, DataError> {
        let mut edits = TerrainOverlay::new();
        for (&pos, edit) in self.facets.get(&facet.id()).into_iter().flatten() {
            let LandBlock { header, .. } = base.land_block(pos)?;
            let cells = edit.cells;
            edits.set_land_block(pos, LandBlock { header, cells });
            edits.set_static_block(pos, edit.statics.clone())?;
        }
        Ok(EditedTerrain { base, edits })
    }
}

/// A facet with a world project's blocks over it.
#[derive(Debug)]
pub(crate) struct EditedTerrain {
    base: Arc<dyn TerrainSource>,
    edits: TerrainOverlay,
}

impl TerrainSource for EditedTerrain {
    fn dimensions(&self) -> (u16, u16) {
        self.base.dimensions()
    }

    fn catalogue(&self) -> Result<Option<&'static crate::matter::Catalogue>, DataError> {
        self.base.catalogue()
    }

    fn matter_block(&self, pos: BlockPos) -> Result<Option<crate::matter::MatterBlock>, DataError> {
        self.edits.over(self.base.as_ref()).matter_block(pos)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        self.edits.over(self.base.as_ref()).land_block(pos)
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        self.edits.over(self.base.as_ref()).static_block(pos)
    }
}

fn read_block(path: &Path, facet: Facet) -> Result<(BlockPos, BlockEdit), DataError> {
    let file: BlockFile = parse(path)?;
    check_format(path, file.format)?;
    let [x, y] = file.block;
    // The editor finds a block by the name of its file and draws the one written inside.
    if file.facet != facet.id() || name(path) != format!("{x}_{y}.json") {
        return Err(bad(
            path,
            &format!("holds block {x}_{y} of facet {}", file.facet),
        ));
    }

    let mut cells = [LandCell::ZERO; LAND_CELLS];
    for (row, line) in file.land.iter().enumerate() {
        let read: Option<Vec<LandCell>> = line.split_whitespace().map(land_cell).collect();
        match read {
            Some(read) if read.len() == 8 => cells[row * 8..][..8].copy_from_slice(&read),
            _ => {
                let what = format!("land row {row} is not eight `ID:Z` cells: {line:?}");
                return Err(bad(path, &what));
            }
        }
    }
    if file.statics.len() > MAX_STATICS {
        let count = file.statics.len();
        let what = format!("has {count} statics; the client reads {MAX_STATICS} of a block");
        return Err(bad(path, &what));
    }
    let statics = file
        .statics
        .iter()
        .map(|tile| {
            let what = || {
                bad(
                    path,
                    &format!("a static has no hex id or hue: {:?}", tile.id),
                )
            };
            if tile.x > 7 || tile.y > 7 {
                let what = format!("a static stands at ({}, {}), off its block", tile.x, tile.y);
                return Err(bad(path, &what));
            }
            Ok(StaticTile {
                id: hex(&tile.id).ok_or_else(what)?,
                x: tile.x,
                y: tile.y,
                z: tile.z,
                hue: hex(&tile.hue).ok_or_else(what)?,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok((BlockPos::new(x, y), BlockEdit { cells, statics }))
}

/// `00A8:-5`: tile id in hex, altitude in decimal.
fn land_cell(text: &str) -> Option<LandCell> {
    let (id, z) = text.split_once(':')?;
    Some(LandCell {
        id: hex(id)?,
        z: z.parse().ok()?,
    })
}

fn hex(text: &str) -> Option<u16> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    // `from_str_radix` also takes a sign.
    if digits.starts_with('+') {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

fn parse<T: DeserializeOwned>(path: &Path) -> Result<T, DataError> {
    let text = fs::read(path).map_err(|source| DataError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_slice(&text).map_err(|err| bad(path, &err.to_string()))
}

fn check_format(path: &Path, format: u32) -> Result<(), DataError> {
    if format == FORMAT {
        return Ok(());
    }
    Err(bad(
        path,
        &format!("is of format {format}; only {FORMAT} is known"),
    ))
}

/// What `dir` holds, sorted, so the first error is always the same one.
fn entries(dir: &Path) -> Result<Vec<PathBuf>, DataError> {
    let list = || {
        fs::read_dir(dir)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
    };
    let mut paths = list().map_err(|source| DataError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    paths.sort();
    Ok(paths)
}

fn name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn bad(path: &Path, what: &str) -> DataError {
    DataError::MapEdits {
        path: path.to_path_buf(),
        what: what.to_owned(),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::client::ClientData;
    use crate::procgen::FractalTerrain;
    use crate::testdata::{TileDataLayout, tiledata_image};

    /// A block as the editor writes it: grass, one cell of it raised, and two statics.
    const BLOCK: &str = r#"{
  "format": 1,
  "facet": 3,
  "block": [2, 3],
  "land": [
    "0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0",
    "0003:0 0003:0 0003:0 0003:0 0003:0 01A8:-7 0003:0 0003:0",
    "0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0",
    "0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0",
    "0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0",
    "0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0",
    "0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0",
    "0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0 0003:0"
  ],
  "statics": [
    {"id": "0x0CCA", "x": 4, "y": 0, "z": -1, "hue": "0x0000"},
    {"id": "0x0080", "x": 5, "y": 1, "z": 20, "hue": "0x0AbC"}
  ]
}
"#;

    /// A world project under `std::env::temp_dir()`, removed on drop.
    struct Project(PathBuf);

    impl Project {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("uo-data-{test}-{}", std::process::id()));
            let project = Self(dir);
            project.write(
                "project.json",
                r#"{"format": 1, "name": "test", "base": {}}"#,
            );
            project
        }

        fn write(&self, file: &str, text: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().expect("in the project")).expect("make the folder");
            fs::write(path, text).expect("write the file");
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn malas() -> ClientData {
        let tiledata = tiledata_image(TileDataLayout::Modern, |_| (0, 0, "land"), &[], 32);
        let mut data = ClientData::from_memory(&tiledata, Vec::new()).expect("tiledata");
        let land = FractalTerrain::new(5, 64, 48).expect("a generator");
        data.mount(Facet::Malas, Arc::new(land)).expect("mounts");
        data
    }

    #[test]
    fn new_land_goes_under_the_edits_and_leaves_the_old_as_it_was() -> Result<(), DataError> {
        let project = Project::new("new-land");
        project.write("blocks/3/2_3.json", BLOCK);
        let mut old = malas();
        old.mount_edits(&MapEdits::read(&project.0)?)?;
        let sea = Arc::new(FractalTerrain::new(6, 64, 48)?);
        old.mount(Facet::Ilshenar, sea)?;

        let land = Arc::new(FractalTerrain::new(7, 64, 48)?);
        let new = old.with_land(Facet::Malas, land.clone())?;
        let (was, is) = (old.terrain(Facet::Malas)?, new.terrain(Facet::Malas)?);
        let edited = BlockPos::new(2, 3);
        let mut changed = 0;
        for pos in (0..8).flat_map(|x| (0..6).map(move |y| BlockPos::new(x, y))) {
            if pos == edited {
                assert_eq!(is.static_block(pos)?, was.static_block(pos)?);
                assert_eq!(is.land_block(pos)?.cells, was.land_block(pos)?.cells);
            } else {
                assert_eq!(is.land_block(pos)?, land.land_block(pos)?, "{pos:?}");
                changed += usize::from(is.land_block(pos)? != was.land_block(pos)?);
            }
        }
        assert!(changed > 0, "another land");
        assert_eq!(
            new.land(Facet::Ilshenar, 9, 9)?,
            old.land(Facet::Ilshenar, 9, 9)?
        );
        assert!(
            old.with_land(Facet::TerMur, land).is_ok(),
            "a facet it had not"
        );
        assert!(old.dimensions(Facet::TerMur).is_none());
        Ok(())
    }

    #[test]
    fn a_project_replaces_its_blocks_and_no_other() -> Result<(), DataError> {
        let project = Project::new("edits");
        project.write("blocks/3/2_3.json", BLOCK);
        project.write("blocks/3/2_3.json.tmp", "half a file");
        project.write("pins.json", "[]");
        let edits = MapEdits::read(&project.0)?;
        assert_eq!(edits.facets().collect::<Vec<_>>(), [(Facet::Malas, 1)]);

        let (stock, mut data) = (malas(), malas());
        data.mount_edits(&edits)?;
        let (before, after) = (stock.terrain(Facet::Malas)?, data.terrain(Facet::Malas)?);
        for pos in (0..8).flat_map(|x| (0..6).map(move |y| BlockPos::new(x, y))) {
            let same = before.land_block(pos)? == after.land_block(pos)?
                && before.static_block(pos)? == after.static_block(pos)?;
            assert_eq!(same, pos != BlockPos::new(2, 3), "{pos:?}");
        }
        // The block starts at (16, 24), and its sixth cell of the second row is (21, 25).
        assert_eq!(
            data.land(Facet::Malas, 21, 25)?,
            LandCell { id: 0x1A8, z: -7 }
        );
        assert_eq!(data.land(Facet::Malas, 17, 29)?, LandCell { id: 3, z: 0 });
        let block = BlockPos::new(2, 3);
        assert_eq!(
            after.land_block(block)?.header,
            before.land_block(block)?.header
        );
        let tile = |id, x, y, z, hue| StaticTile { id, x, y, z, hue };
        assert_eq!(
            after.static_block(block)?,
            [tile(0xCCA, 4, 0, -1, 0), tile(0x80, 5, 1, 20, 0xABC)]
        );

        // The project is the base of runtime edits, not one of them.
        assert_eq!(data.dirty_blocks(Facet::Malas)?, []);
        data.set_land(Facet::Malas, 21, 25, LandCell { id: 9, z: 9 })?;
        assert!(data.revert_block(Facet::Malas, block)?);
        assert_eq!(
            data.land(Facet::Malas, 21, 25)?,
            LandCell { id: 0x1A8, z: -7 }
        );
        Ok(())
    }

    #[test]
    fn a_project_without_edits_changes_nothing() -> Result<(), DataError> {
        let project = Project::new("edits-none");
        assert_eq!(MapEdits::read(&project.0)?, MapEdits::default());
        // What the editor leaves when the last edit of a facet is undone.
        fs::create_dir_all(project.0.join("blocks/0")).expect("make the folder");
        assert_eq!(MapEdits::read(&project.0)?.facets().count(), 0);
        Ok(())
    }

    /// The block with `count` statics in it.
    fn crowded(count: usize) -> String {
        let tile = r#"{"id": "0x0080", "x": 5, "y": 1, "z": 20, "hue": "0x0AbC"}"#;
        let (land, _) = BLOCK.split_once("\"statics\"").expect("statics come last");
        format!("{land}\"statics\": [{}]}}", vec![tile; count].join(","))
    }

    #[test]
    fn a_block_as_full_as_the_client_reads_is_taken() -> Result<(), DataError> {
        let project = Project::new("edits-full");
        project.write("blocks/3/2_3.json", &crowded(MAX_STATICS));
        let mut data = malas();
        data.mount_edits(&MapEdits::read(&project.0)?)?;
        assert_eq!(data.statics(Facet::Malas, 21, 25)?.len(), MAX_STATICS);
        Ok(())
    }

    #[test]
    fn a_project_that_cannot_be_read_whole_is_refused_by_file() {
        let good = "blocks/3/2_3.json";
        for (test, file, text, why) in [
            ("no-json", good, "{".to_owned(), "EOF"),
            (
                "format",
                good,
                BLOCK.replace("\"format\": 1", "\"format\": 2"),
                "format 2",
            ),
            (
                "facet",
                good,
                BLOCK.replace("\"facet\": 3", "\"facet\": 4"),
                "of facet 4",
            ),
            (
                "moved",
                "blocks/3/2_4.json",
                BLOCK.to_owned(),
                "holds block 2_3",
            ),
            (
                "no-facet",
                "blocks/6/2_3.json",
                BLOCK.to_owned(),
                "after a facet",
            ),
            (
                "short-row",
                good,
                BLOCK.replace("01A8:-7 ", ""),
                "land row 1",
            ),
            ("deep", good, BLOCK.replace(":-7", ":-129"), "land row 1"),
            ("no-z", good, BLOCK.replace(":-7", ""), "land row 1"),
            ("signed", good, BLOCK.replace("01A8", "+1A8"), "land row 1"),
            (
                "rows",
                good,
                BLOCK.replacen("0003:0\",", "0003:0\", \"\",", 1),
                "trailing characters",
            ),
            (
                "off-block",
                good,
                BLOCK.replace("\"x\": 5", "\"x\": 8"),
                "(8, 1)",
            ),
            ("id", good, BLOCK.replace("0x0CCA", "tree"), "\"tree\""),
            ("hue", good, BLOCK.replace("0x0AbC", "0x10000"), "hue"),
            (
                "version",
                "project.json",
                r#"{"format": 7}"#.to_owned(),
                "format 7",
            ),
            ("half", JOURNAL, "[]".to_owned(), "halfway"),
            (
                "crowded",
                good,
                crowded(MAX_STATICS + 1),
                "has 1025 statics",
            ),
        ] {
            let project = Project::new(&format!("edits-{test}"));
            project.write(good, BLOCK);
            project.write(file, &text);
            let err = MapEdits::read(&project.0).expect_err(test).to_string();
            // Apart, since the path also holds the name of the test and a process id.
            let (path, what) = err.split_once("`: ").expect("a path and what is wrong");
            let named = if test == "no-facet" { "blocks/6" } else { file };
            assert!(path.ends_with(named) && what.contains(why), "{test}: {err}");
        }

        let none = std::env::temp_dir().join("uo-data-no-such-project");
        let err = MapEdits::read(&none).expect_err("no project").to_string();
        assert!(err.contains("project.json"), "{err}");
    }

    #[test]
    fn edits_of_land_that_is_not_there_change_nothing() -> Result<(), DataError> {
        for (test, block, facet) in [("edits-off", [8, 0], 3), ("edits-unopened", [2, 3], 4)] {
            let project = Project::new(test);
            project.write("blocks/3/2_3.json", BLOCK);
            let [x, y] = block;
            project.write(
                &format!("blocks/{facet}/{x}_{y}.json"),
                &BLOCK
                    .replace("[2, 3]", &format!("[{x}, {y}]"))
                    .replace("\"facet\": 3", &format!("\"facet\": {facet}")),
            );
            let mut data = malas();
            let before = data.land(Facet::Malas, 21, 25)?;
            assert!(data.mount_edits(&MapEdits::read(&project.0)?).is_err());
            assert_eq!(data.land(Facet::Malas, 21, 25)?, before, "{test}");
        }
        Ok(())
    }
}
