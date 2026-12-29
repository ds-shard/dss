//! Landscape documents (RFC-0067 §6): hills, waters, grounds, ways, regions and the buildings put
//! there, each a line some tiles wide or an outline. The coast, the woods and the rocks are the
//! seed's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::building::Building;
use super::{Fault, Head, all_different};
use crate::rafdonia::{Course, fill, stroke};

/// A tile of the landscape, `(x, y)` from its north-west corner.
pub type Point = (i32, i32);

/// The widest a line may be.
const WIDEST: i32 = 80;
/// The highest a hill may be.
const HIGHEST: i32 = 60;

/// What a water is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterKind {
    /// Runs through the land.
    River,
    /// Runs through a city, between walls.
    Canal,
    /// A wide water ships lie in.
    Basin,
    /// Still water.
    Pond,
}

/// What a ground is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundKind {
    /// Mud and trees by the tide.
    Mangrove,
    /// Sand and palms.
    Sand,
    /// Rocks off the coast.
    Reef,
    /// Wet ground nobody builds on.
    Marsh,
    /// A graveyard.
    Graves,
    /// A fort with its ramparts.
    Fort,
}

/// What a way is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WayKind {
    /// Out in the country.
    Road,
    /// In a city.
    Street,
    /// From bank to bank of a water.
    Bridge,
}

/// Whether what is of a kind is a line with a width, or an outline.
trait Lined: Copy {
    fn is_line(self) -> bool;
}

impl Lined for WaterKind {
    fn is_line(self) -> bool {
        matches!(self, Self::River | Self::Canal)
    }
}

impl Lined for GroundKind {
    fn is_line(self) -> bool {
        self == Self::Reef
    }
}

impl Lined for WayKind {
    fn is_line(self) -> bool {
        true
    }
}

/// A hill: a ridge that slopes down to half its width on each side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hill {
    /// What people call it.
    pub name: Option<String>,
    /// Z of the ridge above the land.
    pub height: i32,
    /// Tiles from one foot of it to the other.
    pub width: i32,
    /// The ridge.
    pub line: Vec<Point>,
}

/// A line some tiles wide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Band {
    /// Tiles across it.
    pub width: i32,
    /// Its middle.
    pub line: Vec<Point>,
}

/// Where something lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// Along a line.
    Band(Band),
    /// Inside an outline.
    Patch(Vec<Point>),
}

/// A water, a ground or a way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feature<K> {
    /// What it is.
    pub kind: K,
    /// What people call it.
    pub name: Option<String>,
    /// Where it lies.
    pub shape: Shape,
}

/// How a landscape region is filled with blocks and buildings (`[fills.*]`, RFC-0067 §6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    /// Block footprint `[width, height]` in tiles.
    pub block: [i32; 2],
    /// Allowed wall material names.
    pub walls: Vec<String>,
    /// Allowed roof material names.
    pub roofs: Vec<String>,
    /// Relative weights per building use.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub weights: BTreeMap<String, u32>,
}

/// A piece of land with a name: a district, a wood.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    /// Its name, no other region's.
    pub name: String,
    /// Where it lies.
    pub outline: Vec<Point>,
    /// Optional `[fills.<name>]` rule controlling procedural fill inside this region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
}

/// The way a building looks: where its door is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Front {
    /// To smaller y.
    North,
    /// To larger x.
    East,
    /// To larger y.
    South,
    /// To smaller x.
    West,
}

/// Where a building is put.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stand {
    /// Somewhere in a region, wherever the generator finds a street for it.
    Region(String),
    /// With its north-west corner on a tile.
    At(Point, Front),
}

/// A building of another document, put here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// The id of that document.
    pub document: String,
    /// Where it is put.
    pub stand: Stand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Extent {
    size: [i32; 2],
}

/// A feature as it is written: which of the two shapes it has is its kind's to say.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written<K> {
    kind: K,
    name: Option<String>,
    width: Option<i32>,
    line: Option<Vec<Point>>,
    outline: Option<Vec<Point>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    document: String,
    region: Option<String>,
    at: Option<Point>,
    front: Option<Front>,
}

/// The whole document.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    document: Head,
    landscape: Extent,
    #[serde(default)]
    hills: Vec<Hill>,
    #[serde(default = "Vec::new")]
    waters: Vec<Written<WaterKind>>,
    #[serde(default = "Vec::new")]
    grounds: Vec<Written<GroundKind>>,
    #[serde(default = "Vec::new")]
    ways: Vec<Written<WayKind>>,
    #[serde(default)]
    regions: Vec<Region>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fills: BTreeMap<String, Fill>,
    #[serde(default)]
    buildings: Vec<Put>,
}

/// Land, before the seed has its say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landscape {
    /// Tiles from west to east and from north to south.
    pub size: [i32; 2],
    /// Its hills.
    pub hills: Vec<Hill>,
    /// Its waters.
    pub waters: Vec<Feature<WaterKind>>,
    /// Its grounds.
    pub grounds: Vec<Feature<GroundKind>>,
    /// Its ways.
    pub ways: Vec<Feature<WayKind>>,
    /// Its regions.
    pub regions: Vec<Region>,
    /// Named fill rules referenced by regions.
    pub fills: BTreeMap<String, Fill>,
    /// The buildings put there.
    pub buildings: Vec<Site>,
}

impl File {
    pub(super) fn checked(self) -> Result<Landscape, Fault> {
        let size = self.landscape.size;
        // As long as a facet may be.
        if !size
            .iter()
            .all(|side| (1..=i32::from(u16::MAX)).contains(side))
        {
            return Err(Fault::new("landscape", format!("no land is {size:?}")));
        }
        for (nth, it) in self.hills.iter().enumerate() {
            let at = called("hills", nth, it.name.as_deref());
            shape(&at, size, &it.line, 2)?;
            // No steeper than one walks up: half the width is slope on each side.
            if !(1..=HIGHEST).contains(&it.height) || it.width < 3 * it.height {
                let why = format!(
                    "{} high and {} wide is no hill to walk up",
                    it.height, it.width
                );
                return Err(Fault::new(at, why));
            }
        }
        for (name, fill) in &self.fills {
            if fill.block[0] <= 0 || fill.block[1] <= 0 {
                return Err(Fault::new(
                    format!("fills.{name}"),
                    "block dimensions must be positive",
                ));
            }
            if fill.walls.is_empty() || fill.roofs.is_empty() {
                return Err(Fault::new(
                    format!("fills.{name}"),
                    "walls and roofs must not be empty",
                ));
            }
        }
        for it in &self.regions {
            shape(&format!("region `{}`", it.name), size, &it.outline, 3)?;
            if let Some(fill_name) = &it.fill
                && !self.fills.contains_key(fill_name)
            {
                return Err(Fault::new(
                    format!("region `{}`", it.name),
                    format!("there is no fill `{fill_name}`"),
                ));
            }
        }
        all_different(
            "hills",
            self.hills.iter().filter_map(|it| it.name.as_deref()),
        )?;
        all_different("regions", self.regions.iter().map(|it| it.name.as_str()))?;
        let sites: Result<Vec<Site>, Fault> = self.buildings.into_iter().map(Put::site).collect();
        let land = Landscape {
            size,
            hills: self.hills,
            waters: features("waters", size, self.waters)?,
            grounds: features("grounds", size, self.grounds)?,
            ways: features("ways", size, self.ways)?,
            regions: self.regions,
            fills: self.fills,
            buildings: sites?,
        };
        land.bridges()?;
        land.sites()?;
        Ok(land)
    }
}

/// What an error calls the `nth` of a list, counted from 1.
fn called(list: &str, nth: usize, name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{list}, `{name}`"),
        None => format!("{list}, number {}", nth + 1),
    }
}

fn shape(at: &str, [wide, deep]: [i32; 2], points: &[Point], least: usize) -> Result<(), Fault> {
    if points.len() < least {
        let why = format!("{} points, and it takes {least}", points.len());
        return Err(Fault::new(at, why));
    }
    let on = |&&(x, y): &&Point| (0..=wide).contains(&x) && (0..=deep).contains(&y);
    match points.iter().find(|it| !on(it)) {
        Some(point) => Err(Fault::new(at, format!("{point:?} is off the land"))),
        None => Ok(()),
    }
}

fn features<K: Lined>(
    list: &str,
    size: [i32; 2],
    written: Vec<Written<K>>,
) -> Result<Vec<Feature<K>>, Fault> {
    all_different(list, written.iter().filter_map(|it| it.name.as_deref()))?;
    let each = written.into_iter().enumerate().map(|(nth, it)| {
        let at = called(list, nth, it.name.as_deref());
        let shape = match (it.kind.is_line(), it.width, it.line, it.outline) {
            (true, Some(width), Some(line), None) => {
                shape(&at, size, &line, 2)?;
                if !(1..=WIDEST).contains(&width) {
                    return Err(Fault::new(at, format!("{width} tiles wide")));
                }
                Shape::Band(Band { width, line })
            }
            (false, None, None, Some(outline)) => {
                shape(&at, size, &outline, 3)?;
                Shape::Patch(outline)
            }
            (true, ..) => return Err(Fault::new(at, "it takes a `line` and a `width`")),
            (false, ..) => return Err(Fault::new(at, "it takes an `outline`")),
        };
        Ok(Feature {
            kind: it.kind,
            name: it.name,
            shape,
        })
    });
    each.collect()
}

impl Put {
    fn site(self) -> Result<Site, Fault> {
        let stand = match (self.region, self.at, self.front) {
            (Some(region), None, None) => Stand::Region(region),
            (None, Some(at), Some(front)) => Stand::At(at, front),
            _ => {
                let why = "it takes a `region`, or `at` and `front`";
                return Err(Fault::new(format!("building `{}`", self.document), why));
            }
        };
        Ok(Site {
            document: self.document,
            stand,
        })
    }
}

impl Shape {
    /// Shows `see` every tile of it.
    fn tiles(&self, see: impl FnMut(Point)) {
        match self {
            Self::Band(it) => stroke(&it.course(), see),
            Self::Patch(outline) => fill(outline, see),
        }
    }
}

impl Band {
    pub(crate) fn course(&self) -> Course {
        Course {
            width: self.width,
            line: self.line.clone(),
        }
    }
}

impl Landscape {
    /// A bridge has a bank at each end and water between them.
    fn bridges(&self) -> Result<(), Fault> {
        for (nth, way) in self.ways.iter().enumerate() {
            let (WayKind::Bridge, Shape::Band(deck)) = (way.kind, &way.shape) else {
                continue;
            };
            let mut under = std::collections::BTreeSet::new();
            way.shape.tiles(|tile| {
                under.insert(tile);
            });
            let (mut over_water, mut off_a_bank) = (false, false);
            let ends = [deck.line.first(), deck.line.last()];
            for water in &self.waters {
                water.shape.tiles(|tile| {
                    over_water |= under.contains(&tile);
                    off_a_bank |= ends.contains(&Some(&tile));
                });
            }
            let why = match (over_water, off_a_bank) {
                (false, _) => "there is no water under it",
                (_, true) => "it ends over the water, not on a bank",
                _ => continue,
            };
            return Err(Fault::new(called("ways", nth, way.name.as_deref()), why));
        }
        Ok(())
    }

    /// The regions buildings are put in are there.
    fn sites(&self) -> Result<(), Fault> {
        for site in &self.buildings {
            if let Stand::Region(name) = &site.stand
                && !self.regions.iter().any(|it| it.name == *name)
            {
                let why = format!("there is no region `{name}`");
                return Err(Fault::new(format!("building `{}`", site.document), why));
            }
        }
        Ok(())
    }

    /// The buildings put here are among the documents, and stand on the land with all of
    /// themselves.
    pub(super) fn fits<'a>(
        &self,
        building: impl Fn(&str) -> Option<&'a Building>,
    ) -> Result<(), Fault> {
        for site in &self.buildings {
            let wrong = |why: &str| Fault::new(format!("building `{}`", site.document), why);
            let Some(building) = building(&site.document) else {
                return Err(wrong("no document of a building is called so"));
            };
            if let Stand::At((x, y), front) = site.stand {
                let [along, back] = building.size();
                let (wide, deep) = match front {
                    Front::North | Front::South => (along, back),
                    Front::East | Front::West => (back, along),
                };
                let [width, depth] = self.size;
                if x < 0 || y < 0 || x > width - wide || y > depth - deep {
                    return Err(wrong("it does not fit on the land"));
                }
            }
        }
        Ok(())
    }
}
