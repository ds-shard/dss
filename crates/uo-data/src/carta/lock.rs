//! The land the shard grows, held to what it was: every place in [`LANDS`] compiled, against the
//! recipe and the roots written in `data/carta.lock.toml`.
//!
//! A new root under a new recipe is a change somebody made: a document, or a generator with its
//! version raised. A new root under the **same** recipe is a fault: the generator changed and
//! its version did not, or something outside the recipe decides what comes out. [`renew`]
//! refuses to write that down, so it cannot be waved through.
//!
//! What the shard's [`crate::matter::Catalogue`] says of art is not in a recipe, or adding art
//! nobody uses yet would make every land look changed. The lock names what the art *in use* is
//! there as ([`Carta::kinds`]) beside the recipe instead.

use std::fmt::Write as _;
use std::num::NonZeroUsize;

use serde::Deserialize;
use uo_types::Facet;

use super::{Carta, Digest, Recipe, malformed};
use crate::dungeon::{
    CycleEchoSummary, OPEN_FLOOR_VERSION, OpenFloor, SYNTH_SCHEMA_VERSION, synthesize,
};
use crate::error::DataError;
use crate::places::{Body, FloorPlan, Place, Places};
use crate::rafdonia::{self, RAFDONIA_VERSION, RafdoniaTerrain};
use crate::terrain::TerrainSource;

/// A place and a seed it is grown from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Land {
    /// `rafdonia`, or the id of a floor in `data/places/`.
    pub place: &'static str,
    /// The seed.
    pub seed: u64,
}

/// The lands held to the lock. 24301 is the seed a shard runs on unless told otherwise.
pub const LANDS: [Land; 9] = [
    Land::new("rafdonia", 24_301),
    Land::new("rafdonia", 42),
    Land::new("crystal_cavern", 24_301),
    Land::new("crystal_cavern", 1),
    Land::new("crystal_cavern", 2),
    Land::new("bloody_citadel", 24_301),
    Land::new("bloody_citadel", 1),
    Land::new("open_lands", 24_301),
    Land::new("open_lands", 1),
];

impl Land {
    const fn new(place: &'static str, seed: u64) -> Self {
        Self { place, seed }
    }

    /// Grows it, with the recipe it is grown by.
    ///
    /// # Errors
    /// There is no such place, or it does not grow from this seed.
    pub fn grow(self) -> Result<(Recipe, Box<dyn TerrainSource>), DataError> {
        let places = Places::embedded().map_err(|err| malformed(err.to_string()))?;
        if self.place == "rafdonia" {
            return self.grow_rafdonia(&places);
        }
        let Some(Body::Floor(floor)) = places.get(self.place).map(Place::body) else {
            return Err(malformed(format!("no floor `{}`", self.place)));
        };
        Ok(match &floor.plan {
            FloorPlan::Rock(manifest) => {
                // No cycle came before. Whoever compiles one that had must put its echo in the
                // recipe, as one more input.
                let echo = CycleEchoSummary::default();
                let land = synthesize(manifest, self.seed, &echo);
                let land = land.map_err(|err| malformed(format!("{}: {err}", self.place)))?;
                let size = land.dimensions();
                let recipe = Recipe::new("dungeon", SYNTH_SCHEMA_VERSION, self.seed, size);
                (with_place(recipe, self.place)?, Box::new(land))
            }
            FloorPlan::Open(manifest) => {
                let land = OpenFloor::new(manifest, self.seed)?;
                let size = land.dimensions();
                let recipe = Recipe::new("open_floor", OPEN_FLOOR_VERSION, self.seed, size);
                (with_place(recipe, self.place)?, Box::new(land))
            }
        })
    }

    /// The island in the sea of its facet, as the shard has it.
    fn grow_rafdonia(self, places: &Places) -> Result<(Recipe, Box<dyn TerrainSource>), DataError> {
        let (width, height) = Facet::Felucca.dimensions();
        let mut recipe = Recipe::new("rafdonia", RAFDONIA_VERSION, self.seed, (width, height));
        for (name, source) in rafdonia::DOCUMENTS {
            recipe = recipe.with_document(name, source)?;
        }
        // The city puts up buildings by their documents, and names which in its own.
        for place in places.iter() {
            if !matches!(place.body(), Body::Floor(_)) {
                recipe = with_place(recipe, place.id())?;
            }
        }
        let land = RafdoniaTerrain::new(self.seed, width, height)?;
        Ok((recipe, Box::new(land)))
    }

    /// Grows and compiles it.
    ///
    /// # Errors
    /// As [`Land::grow`] and [`Carta::compile`].
    pub fn compile(self, threads: NonZeroUsize) -> Result<Carta, DataError> {
        let (recipe, land) = self.grow()?;
        Carta::compile(&recipe, &*land, threads)
    }
}

/// `recipe` with the document of the place `id`.
fn with_place(recipe: Recipe, id: &str) -> Result<Recipe, DataError> {
    let source = Places::raw_source(id);
    let source = source.ok_or_else(|| malformed(format!("no document of `{id}`")))?;
    recipe.with_document(id, source)
}

/// What the lock says of a [`Land`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// Its place.
    pub place: String,
    /// Its seed.
    pub seed: u64,
    /// The recipe it was grown by.
    pub recipe: Digest,
    /// What the art it uses is there as.
    pub kinds: Digest,
    /// What is there in it, and how high.
    pub matter: Digest,
    /// What it looks like.
    pub look: Digest,
    /// Both together.
    pub root: Digest,
}

impl Locked {
    /// What is written of `carta`, grown as `land`.
    ///
    /// # Errors
    /// As [`Carta::kinds`].
    pub fn of(land: Land, carta: &Carta) -> Result<Self, DataError> {
        Ok(Self {
            place: land.place.to_owned(),
            seed: land.seed,
            recipe: carta.recipe(),
            kinds: carta.kinds()?,
            matter: carta.matter_root(),
            look: carta.look_root(),
            root: carta.root(),
        })
    }

    fn is_of(&self, other: &Self) -> bool {
        (&self.place, self.seed) == (&other.place, other.seed)
    }

    /// Whether `now` is other land by the same recipe, with nothing to say why.
    fn is_silent(&self, now: &Self) -> bool {
        let same_art = self.look == now.look;
        let told = same_art && self.kinds != now.kinds;
        self.recipe == now.recipe && self.root != now.root && !told
    }

    /// Why `now` is not what the lock says, `self`. `None` when it is.
    #[must_use]
    pub fn differs(&self, now: &Self) -> Option<String> {
        let name = format!("{} from seed {}", self.place, self.seed);
        if self.root == now.root {
            return (self.recipe != now.recipe).then(|| {
                format!(
                    "{name}: its documents or its generator's version changed, and the land did \
                     not. Run `cargo xtask carta lock` and commit data/carta.lock.toml"
                )
            });
        }
        let what = match (self.matter != now.matter, self.look != now.look) {
            (true, true) => "its shape and its look",
            (true, false) => "its shape",
            _ => "its look, and not its shape",
        };
        Some(if self.is_silent(now) {
            format!(
                "{name}: {what} changed under the same recipe. If its generator was meant to \
                 change, raise the generator's version (RAFDONIA_VERSION, SYNTH_SCHEMA_VERSION, \
                 OPEN_FLOOR_VERSION) and run `cargo xtask carta lock`. If not, something outside \
                 the recipe decides what grows: find it"
            )
        } else {
            let why = if self.recipe == now.recipe {
                "what data/matter/ says of its art"
            } else {
                "its recipe"
            };
            format!(
                "{name}: {what} changed, with {why}. If that was meant, run `cargo xtask \
                 carta lock` and commit data/carta.lock.toml"
            )
        })
    }
}

/// The file, as it is read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    carta: Vec<Line>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    place: String,
    seed: u64,
    recipe: String,
    kinds: String,
    matter: String,
    look: String,
    root: String,
}

/// Reads a lock.
///
/// # Errors
/// It is not one [`write()`] wrote.
pub fn read(source: &str) -> Result<Vec<Locked>, DataError> {
    let file: File = toml::from_str(source).map_err(|err| malformed(format!("lock: {err}")))?;
    let line = |it: Line| {
        Ok(Locked {
            recipe: it.recipe.parse()?,
            kinds: it.kinds.parse()?,
            matter: it.matter.parse()?,
            look: it.look.parse()?,
            root: it.root.parse()?,
            place: it.place,
            seed: it.seed,
        })
    };
    file.carta.into_iter().map(line).collect()
}

/// A lock that says `lines`.
#[must_use]
pub fn write(lines: &[Locked]) -> String {
    let mut out = String::from(
        "# What the shard's land is, by name (RFC-0068). Written by `cargo xtask carta lock`;\n\
         # never edited or merged by hand: take either side and run it again.\n",
    );
    for it in lines {
        let Locked {
            place,
            seed,
            recipe,
            kinds,
            matter,
            look,
            root,
        } = it;
        // Writing to a `String` does not fail.
        let _ = write!(
            out,
            "\n[[carta]]\nplace = \"{place}\"\nseed = {seed}\nrecipe = \"{recipe}\"\n\
             kinds = \"{kinds}\"\nmatter = \"{matter}\"\nlook = \"{look}\"\nroot = \"{root}\"\n"
        );
    }
    out
}

/// Every way in which the land `now` is not what `lock` says.
#[must_use]
pub fn check(lock: &[Locked], now: &[Locked]) -> Vec<String> {
    let mut wrong = Vec::new();
    for it in now {
        match lock.iter().find(|line| line.is_of(it)) {
            Some(line) => wrong.extend(line.differs(it)),
            None => wrong.push(format!(
                "{} from seed {} is not in data/carta.lock.toml: run `cargo xtask carta lock`",
                it.place, it.seed
            )),
        }
    }
    let gone = lock
        .iter()
        .filter(|line| !now.iter().any(|it| it.is_of(line)));
    wrong.extend(gone.map(|line| {
        format!(
            "data/carta.lock.toml has {} from seed {}, which is no land of the shard: run `cargo \
             xtask carta lock`",
            line.place, line.seed
        )
    }));
    wrong
}

/// The lock that says what the land is `now`, in place of `lock`.
///
/// # Errors
/// Some land changed under the same recipe. That is never written down.
pub fn renew(lock: &[Locked], now: &[Locked]) -> Result<String, DataError> {
    let silent: Vec<String> = now
        .iter()
        .filter_map(|it| {
            let line = lock.iter().find(|line| line.is_of(it))?;
            line.is_silent(it).then(|| line.differs(it)).flatten()
        })
        .collect();
    if silent.is_empty() {
        Ok(write(now))
    } else {
        Err(malformed(silent.join("\n")))
    }
}
