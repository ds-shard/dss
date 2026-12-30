//! The atlas: the shard's land as pictures and one page that shows them, with every shop,
//! public building, square and chamber on it (RFC-0040 §5).
//!
//! It is drawn from the land the shard stands on, so it needs no client art, and into plain
//! files anyone can open or put on a web server. A shard told where ([`ShardConfig::atlas`])
//! draws it as it opens and again as each cycle digs the first floor anew, on a thread of its
//! own: no tick waits for a picture.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use tracing::{info, warn};
use uo_data::atlas::{Cut, Frame, Picture};
use uo_data::rafdonia::{BuildingKind, BuildingPlan, CORE_SIDE, ISLAND_SIDE, PlaceKind, Stairs};
use uo_data::{ClientData, RafdoniaTerrain};
use uo_types::Facet;

use crate::boot::invalid_data;
use crate::cavern::Chamber;
use crate::config::ShardConfig;
use crate::content::Content;
use crate::plans::Plans;

/// The page, with a hole where what it shows goes.
const PAGE: &str = include_str!("atlas.html");
const HOLE: &str = "/*ATLAS*/null";
/// The page's file.
const INDEX: &str = "index.html";
/// The plans of the city's buildings, for whoever reads them by program.
const PLANS: &str = "plantas.json";

/// A pin of the atlas.
#[derive(Debug, Clone, Serialize)]
struct Pin {
    name: String,
    kind: &'static str,
    /// Who serves there.
    who: Option<String>,
    /// The district it is in.
    area: Option<String>,
    x: u16,
    y: u16,
}

/// A picture of the atlas and what is on it.
#[derive(Debug, Clone, Serialize)]
struct Sheet {
    title: &'static str,
    file: &'static str,
    west: u16,
    north: u16,
    width: u16,
    height: u16,
    /// Pixels a tile.
    scale: u8,
    places: Vec<Pin>,
    #[serde(skip)]
    facet: Facet,
    #[serde(skip)]
    cut: Cut,
}

impl Sheet {
    fn new(title: &'static str, file: &'static str, facet: Facet, frame: Frame, scale: u8) -> Self {
        let Frame {
            west,
            north,
            width,
            height,
        } = frame;
        Self {
            title,
            file,
            west,
            north,
            width,
            height,
            scale,
            places: Vec::new(),
            facet,
            cut: Cut::Roofs,
        }
    }

    fn draw(&self, land: &ClientData) -> io::Result<Vec<u8>> {
        let invalid = |err: uo_data::DataError| invalid_data(format!("{}: {err}", self.title));
        let frame = Frame {
            west: self.west,
            north: self.north,
            width: self.width,
            height: self.height,
        };
        let terrain = land.terrain(self.facet).map_err(invalid)?;
        let picture = Picture::draw(&terrain, frame, self.scale, self.cut).map_err(invalid)?;
        Ok(picture.png())
    }
}

#[derive(Serialize)]
struct Page<'a> {
    about: String,
    maps: &'a [Sheet],
}

/// A building in [`PLANS`]: where it stands, and its rooms, walls and openings. Every tile is of
/// the facet, west and north first.
#[derive(Serialize)]
struct Planned<'a> {
    name: Option<&'a str>,
    /// Whose it is.
    owner: &'a str,
    kind: &'static str,
    district: &'a str,
    /// West, north, east and south, walls included.
    bounds: (u16, u16, u16, u16),
    storeys: u8,
    /// The tile just outside its door.
    door: (u16, u16),
    #[serde(flatten)]
    plan: &'a BuildingPlan,
    /// The plan of each storey above the ground that one gets to.
    above: &'a [BuildingPlan],
    /// The stairs up from each storey, the ground floor's first.
    stairs: &'a [Stairs],
}

/// The plan of every building of the city.
fn plans(island: &RafdoniaTerrain) -> Vec<Planned<'_>> {
    let buildings = island.buildings().iter();
    buildings
        .map(|it| Planned {
            name: it.name.as_deref(),
            owner: &it.owner.name,
            kind: building_kind(it.kind),
            district: island.district_name(it.district),
            bounds: it.bounds,
            storeys: it.storeys,
            door: it.door,
            plan: &it.plan,
            above: &it.above,
            stairs: &it.stairs,
        })
        .collect()
}

/// Which pictures of the atlas to draw. The page always goes with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Whole,
    /// Only what a cycle digs anew.
    FirstFloor,
}

/// Every sheet of the atlas, the city's first; the floors' chambers are those of `floors`.
fn sheets(island: &RafdoniaTerrain, floors: &Plans) -> Vec<Sheet> {
    let (west, north) = island.origin();
    let into = (ISLAND_SIDE - CORE_SIDE) / 2;
    let city = Frame {
        west: west + into,
        north: north + into,
        width: CORE_SIDE,
        height: CORE_SIDE,
    };
    let all = Frame {
        west,
        north,
        width: ISLAND_SIDE,
        height: ISLAND_SIDE,
    };
    let mut roofs = Sheet::new("Cidade", "cidade.png", Facet::Felucca, city, 4);
    roofs.places = city_pins(island);
    let rooms = Sheet {
        title: "Interiores",
        file: "interiores.png",
        cut: Cut::Rooms,
        ..roofs.clone()
    };
    let upstairs = Sheet {
        title: "Andar de cima",
        file: "andar-de-cima.png",
        cut: Cut::Upstairs,
        ..roofs.clone()
    };
    let mut coast = Sheet::new("Ilha", "ilha.png", Facet::Felucca, all, 1);
    coast.places = district_pins(island);
    let floor = |(width, height): (u16, u16)| Frame {
        west: 0,
        north: 0,
        width,
        height,
    };
    let mut first = Sheet::new(
        "1º andar",
        "andar-1.png",
        Facet::Trammel,
        floor((2048, 2048)),
        2,
    );
    let mut second = Sheet::new(
        "2º andar",
        "andar-2.png",
        Facet::Ilshenar,
        floor((2176, 1600)),
        2,
    );
    let spaces = floors.cavern.plan().spaces.iter();
    first.places = spaces
        .map(|(name, it)| {
            let middle = Chamber::of(it).middle;
            chamber_pin(name, it.owner_tag.as_deref(), (middle.x, middle.y))
        })
        .collect();
    let places = floors.wilds.places();
    second.places = places
        .map(|(name, owner, middle)| chamber_pin(name, owner, middle))
        .collect();
    vec![roofs, rooms, upstairs, coast, first, second]
}

fn chamber_pin(name: &str, owner: Option<&str>, (x, y): (u16, u16)) -> Pin {
    Pin {
        name: name.replace('_', " "),
        kind: if owner.is_some() { "ninho" } else { "câmara" },
        who: owner.map(|owner| owner.replace('_', " ")),
        area: None,
        x,
        y,
    }
}

fn district_pins(island: &RafdoniaTerrain) -> Vec<Pin> {
    let pin = |district: &uo_data::rafdonia::District| Pin {
        name: island.district_name(district.id).to_string(),
        kind: "distrito",
        who: None,
        area: None,
        x: district.center.0,
        y: district.center.1,
    };
    island.districts().iter().map(pin).collect()
}

fn city_pins(island: &RafdoniaTerrain) -> Vec<Pin> {
    let area = |id: u8| Some(island.district_name(id).to_string());
    let squares = island.places().iter().filter_map(|it| {
        let (west, north, east, south) = it.bounds;
        Some(Pin {
            name: it.name.clone()?,
            kind: place_kind(it.kind),
            who: None,
            area: area(it.district),
            x: west.midpoint(east),
            y: north.midpoint(south),
        })
    });
    let buildings = island.buildings().iter().filter_map(|it| {
        Some(Pin {
            name: it.name.clone()?,
            kind: building_kind(it.kind),
            who: Some(it.owner.name.clone()),
            area: area(it.district),
            x: it.door.0,
            y: it.door.1,
        })
    });
    let mut pins: Vec<Pin> = squares.chain(buildings).collect();
    pins.sort_by(|a, b| (&a.area, &a.name).cmp(&(&b.area, &b.name)));
    pins
}

const fn place_kind(kind: PlaceKind) -> &'static str {
    match kind {
        PlaceKind::Square => "praça",
        PlaceKind::Garden => "jardim",
        PlaceKind::Market => "feira",
        PlaceKind::Yard => "pátio",
        PlaceKind::Allotment => "horta",
        PlaceKind::Graveyard => "cemitério",
    }
}

const fn building_kind(kind: BuildingKind) -> &'static str {
    match kind {
        BuildingKind::House => "casa",
        BuildingKind::Manor => "casarão",
        BuildingKind::Temple => "templo",
        BuildingKind::Bank => "banco",
        BuildingKind::Exchange => "casa de câmbio",
        BuildingKind::Guildhall => "guilda",
        BuildingKind::TownHall => "paço",
        BuildingKind::Library => "biblioteca",
        BuildingKind::Inn => "estalagem",
        BuildingKind::Stable => "cocheira",
        BuildingKind::Smithy => "forja",
        BuildingKind::Barracks => "quartel",
        BuildingKind::MageTower => "torre de magos",
        BuildingKind::Lighthouse => "farol",
        BuildingKind::Theatre => "teatro",
        BuildingKind::Baths => "termas",
        BuildingKind::Warehouse => "armazém",
        BuildingKind::Armorer => "loja de armaduras",
        BuildingKind::Weaponsmith => "loja de armas",
        BuildingKind::Apothecary => "botica",
        BuildingKind::Provisioner => "mantimentos",
        BuildingKind::Bakery => "padaria",
        BuildingKind::Tavern => "taverna",
        BuildingKind::Tailor => "alfaiataria",
        BuildingKind::Carpenter => "marcenaria",
    }
}

/// Puts `bytes` in `file` of `dir` at once: whoever has it open sees the old one or the new.
fn put(dir: &Path, file: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let (path, half) = (dir.join(file), dir.join(format!("{file}.part")));
    fs::write(&half, bytes)?;
    fs::rename(&half, &path)?;
    Ok(path)
}

/// Draws `part` of the atlas of `land` and `island` into `dir`, made when missing. Returns the
/// files written, the page last.
fn draw(
    dir: &Path,
    land: &ClientData,
    island: &RafdoniaTerrain,
    floors: &Plans,
    part: Part,
) -> io::Result<Vec<PathBuf>> {
    fs::create_dir_all(dir)?;
    let sheets = sheets(island, floors);
    let mut files = Vec::new();
    for sheet in &sheets {
        if part == Part::Whole || sheet.facet == Facet::Trammel {
            files.push(put(dir, sheet.file, &sheet.draw(land)?)?);
        }
    }
    if part == Part::Whole {
        files.push(put(dir, PLANS, &serde_json::to_vec(&plans(island))?)?);
    }
    let page = Page {
        about: format!(
            "Semente {} · {} prédios, {} lugares abertos",
            island.seed(),
            island.buildings().len(),
            island.places().len()
        ),
        maps: &sheets,
    };
    // A page's script ends at the first `</`, wherever it stands.
    let page = serde_json::to_string(&page)?.replace("</", "<\\/");
    files.push(put(dir, INDEX, PAGE.replace(HOLE, &page).as_bytes())?);
    Ok(files)
}

/// Draws the whole atlas of `land`, on which `island` is mounted, into `dir`, made when missing.
/// Returns the files written: the pictures, then the page that shows them.
///
/// # Errors
/// A file cannot be written, or the land cannot be read.
pub fn write_atlas(
    dir: &Path,
    land: &ClientData,
    island: &RafdoniaTerrain,
) -> io::Result<Vec<PathBuf>> {
    let content = Content::default_embedded();
    draw(dir, land, island, &content.plans, Part::Whole)
}

/// Held while an atlas is drawn: a floor that changes while the last is still being drawn waits
/// its turn.
static DRAWING: Mutex<()> = Mutex::new(());

/// Draws `part` of the atlas on a thread of its own, when the shard was told where to keep it.
/// The floors' chambers are those of `floors`.
pub(crate) fn redraw(config: &ShardConfig, floors: &Arc<Content>, part: Part) {
    let (Some(dir), Some(land), Some(island)) = (&config.atlas, &config.terrain, &config.rafdonia)
    else {
        return;
    };
    let (dir, land, island) = (dir.clone(), Arc::clone(land), Arc::clone(island));
    let content = Arc::clone(floors);
    let work = move || {
        let _turn = DRAWING.lock().unwrap_or_else(PoisonError::into_inner);
        match draw(&dir, &land, &island, &content.plans, part) {
            Ok(files) => info!(dir = %dir.display(), files = files.len(), "atlas drawn"),
            Err(err) => warn!(dir = %dir.display(), %err, "the atlas could not be drawn"),
        }
    };
    let thread = std::thread::Builder::new().name("uo-atlas".to_string());
    if let Err(err) = thread.spawn(work) {
        warn!(%err, "no thread to draw the atlas on");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page holds what it shows, and names every picture that was written.
    #[test]
    fn the_atlas_is_a_page_and_the_pictures_it_shows() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("dss-atlas-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (land, island) = crate::stand_in_rafdonia(42)?;
        let files = write_atlas(&dir, &land, &island)?;
        let page = fs::read_to_string(files.last().ok_or("a page")?)?;
        assert!(!page.contains(HOLE));
        let start = page.find("const atlas = ").ok_or("the data")? + "const atlas = ".len();
        let end = start + page[start..].find(";\n").ok_or("its end")?;
        let shown: serde_json::Value = serde_json::from_str(&page[start..end])?;
        let maps = shown["maps"].as_array().ok_or("maps")?;
        assert_eq!(maps.len() + 2, files.len());
        let plans: serde_json::Value = serde_json::from_slice(&fs::read(dir.join(PLANS))?)?;
        let plans = plans.as_array().ok_or("the plans")?;
        assert_eq!(plans.len(), island.buildings().len());
        let inn = plans.iter().find(|it| it["kind"] == "estalagem");
        let inn = inn.ok_or("an inn")?;
        for rooms in [&inn["rooms"], &inn["above"][0]["rooms"]] {
            let rooms = rooms.as_array().ok_or("its rooms")?;
            assert!(
                rooms.iter().any(|room| room["use"] == "bedroom"),
                "{rooms:?}"
            );
        }
        assert!(inn["stairs"][0]["foot"].is_array(), "{inn}");
        for (map, file) in maps.iter().zip(&files) {
            assert_eq!(
                map["file"].as_str(),
                file.file_name().and_then(|it| it.to_str())
            );
            assert!(
                fs::read(file)?.starts_with(b"\x89PNG"),
                "{}",
                file.display()
            );
            let inside = |pin: &serde_json::Value, at: &str, from: &str, long: &str| {
                let (at, from) = (pin[at].as_u64()?, map[from].as_u64()?);
                (from..from + map[long].as_u64()?)
                    .contains(&at)
                    .then_some(())
            };
            for pin in map["places"].as_array().ok_or("places")? {
                inside(pin, "x", "west", "width").ok_or_else(|| pin.to_string())?;
                inside(pin, "y", "north", "height").ok_or_else(|| pin.to_string())?;
            }
        }
        let city = maps[0]["places"].as_array().ok_or("the city's places")?;
        let has = |name: &str| city.iter().any(|pin| pin["name"] == name);
        assert!(has("Praça Dimensional") && has("Guilda dos Exploradores"));
        assert!(!dir.join("cidade.png.part").exists());

        // A cycle draws its floor again and leaves the rest alone.
        fs::remove_file(dir.join("cidade.png"))?;
        let again = draw(
            &dir,
            &land,
            &island,
            &Content::test_embedded().plans,
            Part::FirstFloor,
        )?;
        assert_eq!(again, [dir.join("andar-1.png"), dir.join(INDEX)]);
        assert!(!dir.join("cidade.png").exists());
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
