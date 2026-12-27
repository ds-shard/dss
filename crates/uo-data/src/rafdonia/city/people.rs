//! Who lives in the city (RFC-0040 §4): whose each building is, where they sleep and where one has
//! room to stand.

use std::collections::BTreeMap;

use super::art;
use super::building::{HALL, Raised};
use super::canvas::{Area, Canvas, Dice, STOREY, Side, Tile, moved};
use super::layout::Plan;
use super::manifest::CityManifest;
use super::plan::{BuildingPlan, Room, RoomUse};

const SALT_PEOPLE: u64 = 0x5BE0_CD19_137E_2179;
/// Most tiles to stand on that a room or a square lists.
const STANDS: usize = 12;

/// Somebody of the city.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Their name.
    pub name: String,
    /// Whether the manifest lists them among the women.
    pub woman: bool,
}

/// Hands out people, no two of them alike before every name has gone with every family.
pub(super) struct Register<'a> {
    names: Vec<(&'a str, bool)>,
    families: Vec<&'a str>,
    given: usize,
}

impl<'a> Register<'a> {
    pub(super) fn new(manifest: &'a CityManifest, seed: u64) -> Self {
        let mut dice = Dice::new(seed, SALT_PEOPLE, (0, 0));
        let women = manifest.women.iter().map(|name| (name.as_str(), true));
        let men = manifest.men.iter().map(|name| (name.as_str(), false));
        let mut names: Vec<_> = women.chain(men).collect();
        dice.shuffle(&mut names);
        let mut families: Vec<_> = manifest.families.iter().map(String::as_str).collect();
        dice.shuffle(&mut families);
        Self {
            names,
            families,
            given: 0,
        }
    }

    /// The next one, by first name and family.
    pub(super) fn next(&mut self) -> Person {
        let (names, families) = (self.names.len(), self.families.len());
        let (name, woman) = self.names[self.given % names];
        // The families go round one step further each time the names have.
        let family = self.families[(self.given + self.given / names) % families];
        self.given += 1;
        Person {
            name: format!("{name} {family}"),
            woman,
        }
    }
}

type Beds = BTreeMap<(u32, i32), Vec<Tile>>;

/// The tiles of the beds of a district, by the number of the building and the storey.
pub(super) fn beds(plan: &Plan) -> Beds {
    let mut beds = Beds::new();
    for piece in &plan.canvas.pieces {
        if art::is_bed(piece.id) {
            let (y, x) = piece.at;
            let number = plan.canvas.building((x, y));
            let storey = i32::from(piece.z).div_euclid(STOREY);
            beds.entry((number, storey)).or_default().push((x, y));
        }
    }
    beds
}

/// The storey and the tile whoever lives in `raised` sleeps on: beside a bed, on the highest storey
/// that has one.
pub(super) fn bedside(plan: &Plan, beds: &Beds, raised: &Raised) -> Option<(u8, Tile)> {
    let mine = beds.range((raised.number, 0)..=(raised.number, raised.stairs.len() as i32));
    mine.rev().find_map(|(&(_, storey), beds)| {
        let canvas = match storey {
            0 => &plan.canvas,
            _ => plan.above.get(storey as usize - 1)?,
        };
        let tile = beds.iter().find_map(|&bed| {
            let free =
                |tile: &Tile| canvas.is_walkable(*tile) && canvas.room(*tile) == canvas.room(bed);
            Side::ALL
                .map(|side| moved(bed, side, 1))
                .into_iter()
                .find(free)
        });
        Some((storey as u8, tile?))
    })
}

/// Tiles of the room one walks into where one stands in nobody's way.
pub(super) fn indoors(canvas: &Canvas, raised: &Raised, dice: &mut Dice) -> Vec<Tile> {
    let hall = Canvas::room_of(raised.number, HALL);
    let own = raised.design.lot.tiles();
    stands(canvas, own.filter(|&tile| canvas.room(tile) == hall), dice)
}

/// A tile to stand on in each other room of its ground floor that has one, by what the room is for.
pub(super) fn nooks(canvas: &Canvas, raised: &Raised, plan: &BuildingPlan) -> Vec<(RoomUse, Tile)> {
    let rooms = plan.rooms.iter().filter(|room| u32::from(room.id) != HALL);
    let nook = |room: &Room| {
        let number = Canvas::room_of(raised.number, u32::from(room.id));
        let mut own = raised.design.lot.tiles();
        let free = |tile: &Tile| {
            canvas.room(*tile) == number && canvas.is_walkable(*tile) && !canvas.is_kept(*tile)
        };
        Some((room.usage, own.find(free)?))
    };
    rooms.filter_map(nook).collect()
}

/// The same of an open place.
pub(super) fn outdoors(canvas: &Canvas, place: Area, dice: &mut Dice) -> Vec<Tile> {
    let own = place.tiles().filter(|&tile| canvas.is_outdoors(tile));
    stands(canvas, own, dice)
}

fn stands(canvas: &Canvas, among: impl Iterator<Item = Tile>, dice: &mut Dice) -> Vec<Tile> {
    let free = |tile: &Tile| canvas.is_walkable(*tile) && !canvas.is_kept(*tile);
    let mut stands: Vec<Tile> = among.filter(free).collect();
    dice.shuffle(&mut stands);
    stands.truncate(STANDS);
    stands
}
