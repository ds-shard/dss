//! The shard's catalogue of art: what each is there as (`data/matter/`).
//!
//! It holds far more than the generators use today, for them to choose from. The files list art
//! by hexadecimal id, alone or in ranges (`0C83-0C86`), under the form and the height it has.
//! There is one way to write them ([`Catalogue::render`]), which a test holds them to.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use serde::Deserialize;

use super::{Body, Form, Ground, Shape};
use crate::error::DataError;
use crate::map::LandCell;
use crate::tiledata::TileData;

/// The family that is land, and not things on it.
const GROUND: &str = "ground";

/// The files, each by its family's name.
pub(super) const FILES: [(&str, &str); 8] = [
    (GROUND, include_str!("../../../../data/matter/ground.toml")),
    (
        "floors",
        include_str!("../../../../data/matter/floors.toml"),
    ),
    (
        "plants",
        include_str!("../../../../data/matter/plants.toml"),
    ),
    ("roofs", include_str!("../../../../data/matter/roofs.toml")),
    (
        "stairs",
        include_str!("../../../../data/matter/stairs.toml"),
    ),
    (
        "things",
        include_str!("../../../../data/matter/things.toml"),
    ),
    ("walls", include_str!("../../../../data/matter/walls.toml")),
    (
        "waters",
        include_str!("../../../../data/matter/waters.toml"),
    ),
];

const HEADER: &str = "\
# What art is there as: its form and how high it stands (RFC-0068 §2). Walking and sight go by it.
# Written by `cargo xtask matter add`, which takes both from an install of the client. Art of the
# shard's own is added by hand. Ids are hexadecimal, alone or in ranges.
";
const GROUND_FORMS: &str = "\
# open: walked on. solid: rock, in the way. liquid: water, in the way.
";
const PIECE_FORMS: &str = "\
# loose: in nobody's way. curtain: hides, and is walked through. solid: in the way, and hides.
# slab: stood on at its top. step: stood on halfway up. liquid: held water, as solid.
";
/// How wide a line of ids may be.
const LINE: usize = 95;

/// What every art the shard knows is there as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalogue {
    ground: BTreeMap<u16, Ground>,
    /// By id, for walking asks it for every tile.
    pieces: Vec<Option<Shape>>,
    /// The family of each piece, for writing it back.
    families: BTreeMap<u16, &'static str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroundFile {
    ground: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PieceFile {
    pieces: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    form: String,
    height: u8,
    art: String,
}

fn malformed(what: impl std::fmt::Display) -> DataError {
    DataError::Malformed {
        what: format!("data/matter: {what}"),
    }
}

const fn ground_name(ground: Ground) -> &'static str {
    match ground {
        Ground::Open => "open",
        Ground::Solid => "solid",
        Ground::Liquid => "liquid",
        Ground::Void => "void",
    }
}

const fn form_name(form: Form) -> &'static str {
    match form {
        Form::Loose => "loose",
        Form::Curtain => "curtain",
        Form::Solid => "solid",
        Form::Slab => "slab",
        Form::Step => "step",
        Form::Liquid => "liquid",
    }
}

/// Reads ids and ranges of them, `0C83-0C86 0CA0`.
fn read_ids(text: &str) -> Result<Vec<u16>, DataError> {
    let id = |it: &str| {
        let id = u16::from_str_radix(it, 16);
        id.map_err(|_| malformed(format!("`{it}` is no hexadecimal art id")))
    };
    let mut ids = Vec::new();
    for word in text.split_whitespace() {
        let (first, last) = word.split_once('-').unwrap_or((word, word));
        let (first, last) = (id(first)?, id(last)?);
        if first > last {
            return Err(malformed(format!("range `{word}` runs backwards")));
        }
        ids.extend(first..=last);
    }
    Ok(ids)
}

/// Writes ascending `ids` the way [`read_ids`] reads them, in ranges and short lines.
fn write_ids(ids: &[u16]) -> String {
    let mut lines = vec![String::new()];
    let mut rest = ids;
    while let Some(&first) = rest.first() {
        let run = rest.iter().zip(first..=u16::MAX);
        let run = run.take_while(|&(&id, next)| id == next).count();
        let (words, after) = rest.split_at(run);
        rest = after;
        let word = match words.last() {
            Some(&last) if last != first => format!("{first:04X}-{last:04X}"),
            _ => format!("{first:04X}"),
        };
        match lines.last_mut() {
            Some(line) if line.is_empty() => line.push_str(&word),
            Some(line) if line.len() + 1 + word.len() <= LINE => {
                line.push(' ');
                line.push_str(&word);
            }
            _ => lines.push(word),
        }
    }
    lines.join("\n")
}

impl Catalogue {
    /// The shard's own.
    ///
    /// # Errors
    /// `data/matter/` makes no sense.
    pub fn embedded() -> Result<&'static Self, DataError> {
        static READ: OnceLock<Catalogue> = OnceLock::new();
        if let Some(read) = READ.get() {
            return Ok(read);
        }
        let read = Self::read(&FILES)?;
        Ok(READ.get_or_init(|| read))
    }

    /// Reads files, each with its family's name.
    pub(super) fn read(files: &[(&'static str, &str)]) -> Result<Self, DataError> {
        let mut read = Self {
            ground: BTreeMap::new(),
            pieces: vec![None; usize::from(u16::MAX) + 1],
            families: BTreeMap::new(),
        };
        for &(family, source) in files {
            let wrong = |err: toml::de::Error| malformed(format!("{family}: {err}"));
            if family == GROUND {
                let file: GroundFile = toml::from_str(source).map_err(wrong)?;
                for (name, art) in file.ground {
                    let kinds = [Ground::Open, Ground::Solid, Ground::Liquid];
                    let kind = kinds.into_iter().find(|&it| ground_name(it) == name);
                    let kind = kind.ok_or_else(|| malformed(format!("no ground `{name}`")))?;
                    for id in read_ids(&art)? {
                        read.add_ground(id, kind)?;
                    }
                }
                continue;
            }
            let file: PieceFile = toml::from_str(source).map_err(wrong)?;
            for row in file.pieces {
                let form = Form::ALL.into_iter().find(|&it| form_name(it) == row.form);
                let form = form.ok_or_else(|| malformed(format!("no form `{}`", row.form)))?;
                let height = row.height;
                for id in read_ids(&row.art)? {
                    read.add_piece(family, id, Shape { form, height })?;
                }
            }
        }
        Ok(read)
    }

    fn add_ground(&mut self, id: u16, ground: Ground) -> Result<(), DataError> {
        if (LandCell { id, z: 0 }).is_void() {
            return Err(malformed(format!("land {id:04X} is void, and no ground")));
        }
        match self.ground.insert(id, ground) {
            None => Ok(()),
            Some(_) => Err(malformed(format!("land {id:04X} is there twice"))),
        }
    }

    fn add_piece(&mut self, family: &'static str, id: u16, it: Shape) -> Result<(), DataError> {
        if let Some(other) = self.families.insert(id, family) {
            return Err(malformed(format!(
                "art {id:04X} is there twice, in {other} and in {family}"
            )));
        }
        self.pieces[usize::from(id)] = Some(it);
        Ok(())
    }

    /// What land tile `id` is there as.
    #[must_use]
    pub fn ground(&self, id: u16) -> Option<Ground> {
        if (LandCell { id, z: 0 }).is_void() {
            return Some(Ground::Void);
        }
        self.ground.get(&id).copied()
    }

    /// What static tile `id` is there as.
    #[must_use]
    pub fn piece(&self, id: u16) -> Option<Shape> {
        *self.pieces.get(usize::from(id))?
    }

    /// How many land tiles and how many things it knows.
    #[must_use]
    pub fn count(&self) -> (usize, usize) {
        (self.ground.len(), self.families.len())
    }

    /// The names of its families, each a file of `data/matter/`.
    pub fn families() -> impl Iterator<Item = &'static str> {
        FILES.iter().map(|&(family, _)| family)
    }

    /// The file of `family`.
    #[must_use]
    pub fn render(&self, family: &str) -> String {
        let mut out = String::from(HEADER);
        // Writing to a `String` does not fail.
        if family == GROUND {
            let _ = writeln!(out, "{GROUND_FORMS}\n[ground]");
            for kind in [Ground::Open, Ground::Solid, Ground::Liquid] {
                let ids = self.ground.iter().filter(|&(_, &it)| it == kind);
                let ids: Vec<u16> = ids.map(|(&id, _)| id).collect();
                let name = ground_name(kind);
                let _ = writeln!(out, "{name} = \"\"\"\n{}\n\"\"\"", write_ids(&ids));
            }
            return out;
        }
        out.push_str(PIECE_FORMS);
        let mut rows: BTreeMap<Shape, Vec<u16>> = BTreeMap::new();
        for (&id, _) in self.families.iter().filter(|&(_, &it)| it == family) {
            if let Some(shape) = self.piece(id) {
                rows.entry(shape).or_default().push(id);
            }
        }
        for (Shape { form, height }, ids) in rows {
            let (form, ids) = (form_name(form), write_ids(&ids));
            let _ = write!(
                out,
                "\n[[pieces]]\nform = \"{form}\"\nheight = {height}\nart = \"\"\"\n{ids}\n\"\"\"\n"
            );
        }
        out
    }

    /// This catalogue with `art`, ids and ranges, in `family`, as `tiledata` says it is there.
    /// Art it had already is left as it was. Also gives how many it had not.
    ///
    /// # Errors
    /// There is no such family, or art that `tiledata` does not define or that has no [`Form`].
    pub fn with(
        &self,
        family: &str,
        art: &str,
        tiledata: &TileData,
    ) -> Result<(Self, usize), DataError> {
        let family = Self::families().find(|&it| it == family);
        let family = family.ok_or_else(|| {
            let known: Vec<_> = Self::families().collect();
            malformed(format!("the families are {}", known.join(", ")))
        })?;
        let (mut new, mut added) = (self.clone(), 0);
        for id in read_ids(art)? {
            if family == GROUND {
                if self.ground(id).is_none() {
                    let info = tiledata.land(id);
                    let info = info.ok_or_else(|| malformed(format!("no land {id:04X}")))?;
                    new.add_ground(id, Ground::of_flags(info.flags))?;
                    added += 1;
                }
            } else if self.piece(id).is_none() {
                let shape = told(tiledata, id);
                let shape = shape.ok_or_else(|| {
                    malformed(format!(
                        "the install does not define art {id:04X}, or as something no form is"
                    ))
                })?;
                new.add_piece(family, id, shape)?;
                added += 1;
            }
        }
        Ok((new, added))
    }

    /// The art that is there as something else by `tiledata`, whose client would walk another
    /// way than the shard. Art it does not define is the shard's own, and none of its business.
    #[must_use]
    pub fn differs_from(&self, tiledata: &TileData) -> Vec<String> {
        let grounds = self.ground.iter().filter_map(|(&id, &ground)| {
            let told = Ground::of_flags(tiledata.land(id)?.flags);
            (told != ground).then(|| format!("land {id:04X}: {ground:?} here, {told:?} there"))
        });
        let pieces = self.families.keys().filter_map(|&id| {
            let info = tiledata.static_tile(id)?;
            let (here, there) = (self.piece(id)?, Body::of_flags(info.flags, info.height));
            let own = info.flags.is_empty() && info.height == 0 && info.name.is_empty();
            (!own && Body::from(here) != there)
                .then(|| format!("art {id:04X}: {here:?} here, {there:?} there"))
        });
        grounds.chain(pieces).collect()
    }
}

/// What `tiledata` says static tile `id` is there as, if it defines it and a form is just that.
fn told(tiledata: &TileData, id: u16) -> Option<Shape> {
    let info = tiledata.static_tile(id)?;
    if info.flags.is_empty() && info.height == 0 && info.name.is_empty() {
        return None;
    }
    let (body, height) = (Body::of_flags(info.flags, info.height), info.height);
    // A basin is solid with water in it.
    let forms = info.flags.wet().then_some(Form::Liquid).into_iter();
    let mut shapes = forms.chain(Form::ALL).map(|form| Shape { form, height });
    shapes.find(|&shape| Body::from(shape) == body)
}
