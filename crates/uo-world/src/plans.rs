//! The plans of the Labyrinth's floors as the shard's content carries them (RFC-0055 step 1b):
//! the Crystal Cavern, the Bloody Citadel and the open lands, read from their documents
//! (RFC-0067 §5) and checked together. A plan that makes no sense is refused with its file and
//! the place in it, so no shard opens on it.

use blake2::{Blake2s256, Digest};
use uo_data::dungeon::{DungeonManifest, OpenManifest};
use uo_data::places::{Body, FloorPlan, Place};

use crate::cavern::Cavern;
use crate::wilds::Wilds;

/// The document of the first floor's cavern.
pub(crate) const CAVERN: &str = "crystal_cavern";
/// The document of the citadel beside it.
pub(crate) const CITADEL: &str = "bloody_citadel";
/// The document of the second floor.
pub(crate) const WILDS: &str = "open_lands";

/// The documents the first floor is dug from, each with the number a cycle keeps it under in the
/// database (`cycle_places.floor_number`). The citadel shares the cavern's floor, so it has a
/// number that no floor has.
pub(crate) const FLOOR1: [(u8, &str); 2] = [(1, CAVERN), (101, CITADEL)];

/// A way down from the first floor to the second, as the catalog tells it (`leads_to`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct WayDown<'a> {
    /// The key of the creature that says so, for errors: a slip in either file makes the two
    /// disagree, so whoever reads one must find both.
    pub(crate) key: &'a str,
    /// The tag of the nests it may stand in.
    pub(crate) people: &'a str,
    /// The region of the second floor it leads to.
    pub(crate) region: &'a str,
}

/// The floors' plans, read and checked.
#[derive(Debug)]
pub(crate) struct Plans {
    pub(crate) cavern: Cavern,
    pub(crate) citadel: DungeonManifest,
    pub(crate) wilds: Wilds,
}

impl Plans {
    /// Reads the plans, each from the text `text` has for its document's path under `data/`, with
    /// `ways` between the floors.
    ///
    /// # Errors
    /// A document is missing, does not read, is of another kind of floor, or lacks a place the
    /// rules need: the file, where in it and why.
    pub(crate) fn read<'a>(
        text: impl Fn(&str) -> Result<&'a str, String>,
        ways: &[WayDown<'_>],
    ) -> Result<Self, String> {
        let text = |id| text(&path_of(id));
        let cavern = Cavern::read(text(CAVERN)?)?;
        let citadel = rock_plan(CITADEL, text(CITADEL)?)?;
        let wilds = Wilds::of(open(WILDS, &document(WILDS, text(WILDS)?)?)?, &cavern, ways)
            .map_err(|(id, why)| format!("{}: {why}", file_of(id)))?;
        Ok(Self {
            cavern,
            citadel,
            wilds,
        })
    }
}

/// The path of the document `id` under `data/`.
pub(crate) fn path_of(id: &str) -> String {
    format!("places/{id}.toml")
}

/// The id of the document at `path` under `data/`, if one lies there: the other way round.
pub(crate) fn id_at(path: &str) -> Option<&str> {
    path.strip_prefix("places/")?.strip_suffix(".toml")
}

/// The file of the document `id`, as errors name it.
fn file_of(id: &str) -> String {
    format!("data/{}", path_of(id))
}

/// The document `id`, read from `source`.
///
/// # Errors
/// It does not read, or it calls itself something else.
pub(crate) fn document(id: &str, source: &str) -> Result<Place, String> {
    let file = file_of(id);
    let place = Place::read(&file, source).map_err(|err| err.to_string())?;
    if place.id() != id {
        return Err(format!(
            "{file}: document: it is `{}`, not `{id}`",
            place.id()
        ));
    }
    Ok(place)
}

/// The plan of a floor dug in rock.
///
/// # Errors
/// `place`, the document `id`, is anything else.
pub(crate) fn rock(id: &str, place: &Place) -> Result<DungeonManifest, String> {
    match place.body() {
        Body::Floor(floor) if let FloorPlan::Rock(plan) = &floor.plan => Ok(plan.clone()),
        _ => Err(format!("{}: floor: not one dug in rock", file_of(id))),
    }
}

/// The plan of the floor dug in rock that `source`, the document `id`, holds.
///
/// # Errors
/// It does not read or is not a rock floor: the file, where in it and why.
pub(crate) fn rock_plan(id: &str, source: &str) -> Result<DungeonManifest, String> {
    rock(id, &document(id, source)?)
}

/// The key a document is saved under: a hash of its text, not of what it means
/// ([`Place::meaning`]). A document may be written another way and mean the same, and a cycle
/// must find the one that the build which opened it can read.
pub(crate) fn key_of(source: &str) -> u64 {
    let text = Blake2s256::digest(source);
    let key = text.iter().take(8);
    key.fold(0, |key, &byte| key << 8 | u64::from(byte))
}

/// The plan of a floor of open ground.
fn open(id: &str, place: &Place) -> Result<OpenManifest, String> {
    match place.body() {
        Body::Floor(floor) if let FloorPlan::Open(plan) = &floor.plan => Ok(plan.clone()),
        _ => Err(format!("{}: floor: not one of open ground", file_of(id))),
    }
}
