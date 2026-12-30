//! One real document of each kind read by the one reader, and what the reader refuses. That each
//! is the same place as the older file is tested here for the floor, in `rafdonia/city/tests.rs`
//! for the building and in `rafdonia/wilds.rs` for the island.

use super::*;
use crate::dungeon::{CycleEchoSummary, OpeningKind, ResetMode, TunnelState, synthesize};

type Tested = Result<(), Box<dyn std::error::Error>>;

const HOUSE: &str = DOCUMENTS[0].1;
const CITADEL: &str = DOCUMENTS[1].1;
const ISLAND: &str = DOCUMENTS[2].1;

/// Two halls and the tunnel between them.
const TWO_HALLS: &str = r#"
[document]
format = 1
kind = "floor"
id = "two_halls"
name = "Two halls"

[floor]
size = [64, 64]
ground = "rock"
renews = "slowly"

[spaces.east]
at = [40, 8]
size = [16, 16]
z = 0

[spaces.west]
at = [8, 8]
size = [16, 16]
z = 4
owner = "rat_pack"

[[passages]]
id = "between"
from = "west"
to = "east"
kind = "grate"
material = "iron"
width = 3
states = ["open", "collapsed"]

[[portals]]
space = "west"
points = [[10, 10, 4], [12, 12, 4]]

[tunnels]
branching_permille = 0
width = [3, 5]
narrow_width = 2
narrow_permille = 0
shortcuts = 0
traps_permille = 0
"#;

/// Two clearings, each in a wood of its own, and the trail between them.
const TWO_CLEARINGS: &str = r#"
[document]
format = 1
kind = "floor"
id = "two_clearings"
name = "Two clearings"

[floor]
size = [256, 128]
ground = "open"
renews = "cycle"

[[regions]]
name = "sands"
kind = "desert"
at = [128, 0]
size = [128, 128]

[[regions]]
name = "wood"
kind = "forest"
at = [0, 0]
size = [128, 128]

[spaces.west]
at = [32, 40]
size = [16, 16]
z = 0

[spaces.east]
at = [180, 40]
size = [16, 16]
z = 0

[[passages]]
id = "trail"
from = "west"
to = "east"
kind = "trail"
width = 5
"#;

/// A river with a bridge over it, a region, and a house in each of the two ways to put one.
const RIVERSIDE: &str = r#"
[document]
format = 1
kind = "landscape"
id = "riverside"
name = "Riverside"

[landscape]
size = [200, 100]

[[waters]]
kind = "river"
width = 10
line = [[100, 0], [100, 100]]

[[waters]]
kind = "pond"
outline = [[150, 50], [160, 50], [160, 60]]

[[ways]]
kind = "bridge"
name = "the bridge"
width = 4
line = [[90, 50], [110, 50]]

[[regions]]
name = "east bank"
outline = [[110, 0], [200, 0], [200, 100], [110, 100]]

[[buildings]]
document = "aurora_house"
region = "east bank"

[[buildings]]
document = "aurora_house"
at = [0, 0]
front = "east"
"#;

/// Checks that `good`, with the first `from` of it made `to`, is refused at `at` for `why`.
fn refused(good: &str, (from, to): (&str, &str), at: &str, why: &str) {
    let bad = good.replacen(from, to, 1);
    assert_ne!(bad, good, "{from:?} is not there");
    match Places::read(&[("house.toml", HOUSE), ("it.toml", &bad)]) {
        Ok(_) => panic!("{to:?} is let through"),
        Err(err) => {
            assert_eq!(err.file, "it.toml", "{to:?}: {err}");
            assert!(err.at.contains(at), "{to:?}: {err}");
            assert!(err.why.contains(why), "{to:?}: {err}");
        }
    }
}

/// The same reader reads the three documents compiled in, one of each kind.
#[test]
fn one_reader_reads_a_real_document_of_each_kind() -> Tested {
    let places = Places::embedded()?;
    let all: Vec<(&str, &str)> = places.iter().map(|it| (it.id(), it.name())).collect();
    let known = [
        ("aurora_house", "Sobrado da Aurora"),
        ("blacksmith", "Blacksmith"),
        ("bloody_citadel", "Cidadela Sangrenta"),
        ("crystal_cavern", "Caverna de Cristal"),
        ("inn_tavern", "Inn and Tavern"),
        ("open_lands", "Terras Abertas"),
        ("rafdonia_city", "Cidade de Rafdonia"),
        ("rafdonia_island", "Ilha de Rafdonia"),
        ("stone_cottage", "Stone Cottage"),
        ("temple", "Temple"),
        ("watchtower_gatehouse", "Watchtower Gatehouse"),
    ];
    assert_eq!(all, known);
    let body = |id: &str| places.get(id).map(Place::body);
    let Some(Body::Building(house)) = body("aurora_house") else {
        return Err("the house is no building".into());
    };
    assert_eq!((house.size(), house.storeys.len()), ([15, 13], 2));
    assert!(matches!(body("bloody_citadel"), Some(Body::Floor(_))));
    let Some(Body::Landscape(island)) = body("rafdonia_island") else {
        return Err("the island is no landscape".into());
    };
    assert_eq!((island.hills.len(), island.waters.len()), (12, 9));
    Ok(())
}

/// The embedded floor documents all parse cleanly into their generator manifests, and the
/// `never` and `instance` renewal modes map to [`ResetMode::Persistent`] and
/// [`ResetMode::Instanced`].
#[test]
fn the_document_of_a_floor_is_the_same_floor() -> Tested {
    let places = Places::embedded()?;
    for id in ["bloody_citadel", "crystal_cavern"] {
        let Some(Body::Floor(floor)) = places.get(id).map(Place::body) else {
            return Err(format!("{id} is no floor").into());
        };
        assert!(matches!(floor.plan, FloorPlan::Rock(_)), "{id}");
    }
    let Some(Body::Floor(open)) = places.get("open_lands").map(Place::body) else {
        return Err("open_lands is no floor".into());
    };
    assert!(matches!(open.plan, FloorPlan::Open(_)));

    for (mode, expected) in [
        ("never", ResetMode::Persistent),
        ("instance", ResetMode::Instanced),
    ] {
        let src = CITADEL.replace("renews = \"cycle\"", &format!("renews = \"{mode}\""));
        let Body::Floor(floor) = Place::read(mode, &src)?.body else {
            return Err("expected floor".into());
        };
        assert_eq!(floor.renews, expected);
    }
    Ok(())
}

/// A floor with a passage and portals is one its generator digs.
#[test]
fn passages_and_portals_reach_the_generator() -> Tested {
    let Body::Floor(floor) = Place::read("halls", TWO_HALLS)?.body else {
        return Err("no floor".into());
    };
    let FloorPlan::Rock(manifest) = &floor.plan else {
        return Err("not dug in rock".into());
    };
    assert_eq!(floor.renews, manifest.reset_mode);
    let opening = &manifest.openings[0];
    assert_eq!((opening.kind, opening.width), (OpeningKind::Grate, 3));
    let states = [TunnelState::Open, TunnelState::Collapsed];
    assert_eq!(opening.state_pool, states);
    assert_eq!(
        manifest.spaces["west"].owner_tag.as_deref(),
        Some("rat_pack")
    );
    assert_eq!(manifest.portal_slots[0].candidates.len(), 2);
    synthesize(manifest, 7, &CycleEchoSummary::default())?;
    Ok(())
}

/// Open ground is read by the same words, its regions in whatever order.
#[test]
fn open_ground_is_a_floor_too() -> Tested {
    let Body::Floor(floor) = Place::read("clearings", TWO_CLEARINGS)?.body else {
        return Err("no floor".into());
    };
    let FloorPlan::Open(manifest) = &floor.plan else {
        return Err("not open ground".into());
    };
    let regions: Vec<&str> = manifest.regions.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(regions, ["wood", "sands"]);
    assert_eq!(manifest.trails[0].width, 5);
    Ok(())
}

#[test]
fn a_landscape_puts_buildings_where_they_fit() -> Tested {
    let places = Places::read(&[("house.toml", HOUSE), ("river.toml", RIVERSIDE)])?;
    let Some(Body::Landscape(land)) = places.get("riverside").map(Place::body) else {
        return Err("no landscape".into());
    };
    let stands: Vec<&Stand> = land.buildings.iter().map(|it| &it.stand).collect();
    let region = Stand::Region("east bank".to_string());
    assert_eq!(stands, [&region, &Stand::At((0, 0), Front::East)]);
    Ok(())
}

/// Windows, arches, inner walls and porches are of the language and not yet of the city.
#[test]
fn a_building_may_have_windows_and_arches() -> Tested {
    let house = HOUSE
        .replacen("#c....#....q..#", "=c....#....q..=", 1)
        .replacen("###+######+####", "###/######+####", 1)
        .replacen(
            "walls = \"plaster\"",
            "walls = \"plaster\"\ninner_walls = \"plaster\"",
            1,
        )
        .replacen("[[storeys]]", "[[storeys]]\nopen_air = [2]", 1);
    let Body::Building(house) = Place::read("house", &house)?.body else {
        return Err("no building".into());
    };
    assert_eq!(house.inner_walls.as_deref(), Some("plaster"));
    assert_eq!(house.storeys[0].open_air, [2]);
    assert_eq!(house.storeys[0].plan.matches(['=', '/']).count(), 3);
    Ok(())
}

#[test]
fn any_document_that_makes_no_sense_is_refused() {
    for (change, at, why) in [
        (("format = 1", "format = 2"), "document", "format 2"),
        (
            ("kind = \"building\"", "kind = \"boat\""),
            "line ",
            "unknown variant",
        ),
        (
            ("kind = \"building\"", "kind = \"floor\""),
            "line ",
            "unknown field",
        ),
        (
            ("id = \"aurora_house\"", "id = \"Aurora\""),
            "document",
            "no id",
        ),
        (
            ("name = \"Sobrado da Aurora\"", "name = \" \""),
            "document",
            "no name",
        ),
        (("roof = ", "rooof = "), "line ", "unknown field"),
        (("[building]", "[building"), "line ", ""),
    ] {
        refused(HOUSE, change, at, why);
    }
    // The line is that of the file, not of the part of it that was being read.
    let bad = HOUSE.replacen("roof = ", "rooof = ", 1);
    let line = bad.lines().position(|it| it.starts_with("rooof"));
    let err = Place::read("house", &bad).err();
    let at = err.map(|err| err.at);
    assert_eq!(at, line.map(|nth| format!("line {}", nth + 1)));
    // The same document twice.
    let twice = Places::read(&[("one.toml", HOUSE), ("two.toml", HOUSE)]);
    let told = twice.err().map(|err| err.to_string());
    let why = "two.toml: document: another document is `aurora_house` already";
    assert_eq!(told.as_deref(), Some(why));
}

#[test]
fn a_building_that_makes_no_sense_is_refused() {
    let drawing = "the drawing";
    for (change, at, why) in [
        (
            ("\"plaster\"", "\"cheese\""),
            drawing,
            "nothing is built of cheese",
        ),
        (
            ("use = \"house\"", "use = \"bank\""),
            drawing,
            "building use Bank cannot be drawn",
        ),
        (
            (
                "walls = \"plaster\"",
                "walls = \"plaster\"\ninner_walls = \"mud\"",
            ),
            drawing,
            "nothing is built of mud",
        ),
        // No way in, no way up, no way from room to room, and a wall between nothing.
        (
            ("##+############", "###############"),
            drawing,
            "no door to the street",
        ),
        ((">>>>", "...."), drawing, "stairs go up from every storey"),
        (
            ("###+######+####", "##########+####"),
            drawing,
            "nobody gets to",
        ),
        (
            ("#..1...t......#", "#..1...#......#"),
            drawing,
            "a wall parts nothing",
        ),
        (
            ("[[storeys]]", "[[storeys]]\nopen_air = [9]"),
            "storey 0",
            "space 9 is open",
        ),
        // A hole in it, so that nothing would hold up the storey above.
        (
            ("#.....#.......#", "#. ...#.......#"),
            "storey 0",
            "nothing is drawn at (2, 2)",
        ),
        // A corner, and a place where the walls inside meet the one outside.
        (
            ("###############\n#k", "=##############\n#k"),
            "storey 0",
            "has a wall before it",
        ),
        (
            ("###+######+####", "=##+######+####"),
            "storey 0",
            "has a wall before it",
        ),
    ] {
        // Another name, for the house itself is beside it.
        let named = HOUSE.replacen("id = \"aurora_house\"", "id = \"other\"", 1);
        refused(&named, change, at, why);
    }
}

#[test]
fn a_floor_that_makes_no_sense_is_refused() {
    let between = "passage `between`";
    for (change, at, why) in [
        (
            ("from = \"west\"", "from = \"north\""),
            between,
            "no space `north`",
        ),
        (
            ("space = \"west\"", "space = \"north\""),
            "portals",
            "no space `north`",
        ),
        (
            ("[10, 10, 4]", "[40, 10, 4]"),
            "portals",
            "not on the floor of `west`",
        ),
        (
            ("[10, 10, 4]", "[10, 10, 0]"),
            "portals",
            "not on the floor of `west`",
        ),
        (
            ("at = [40, 8]", "at = [56, 8]"),
            "space `east`",
            "not on the floor",
        ),
        (
            ("size = [16, 16]", "size = [0, 16]"),
            "space `east`",
            "not on the floor",
        ),
        (
            ("to = \"east\"", "to = \"west\""),
            "space `west`",
            "cut off",
        ),
        (("z = 4", "z = 90"), "portals", "not on the floor"),
        (
            ("size = [64, 64]", "size = [64, 60]"),
            "floor",
            "multiples of 8",
        ),
        (
            ("kind = \"grate\"", "kind = \"trail\""),
            between,
            "open ground",
        ),
        (("material = \"iron\"\n", ""), between, "what it is of"),
        (
            ("states = [\"open\", \"collapsed\"]", ""),
            between,
            "which states",
        ),
        (("[tunnels]", "[diggings]"), "line ", "unknown field"),
        (
            ("narrow_width = 2", "narrow_width = 9"),
            "floor",
            "narrow_width",
        ),
        (
            (
                "[[portals]]",
                "[[regions]]\nname = \"a\"\nkind = \"desert\"\nat = [0, 0]\nsize = [64, 64]\n\n[[portals]]",
            ),
            "regions",
            "only open ground",
        ),
    ] {
        refused(TWO_HALLS, change, at, why);
    }
    // Too steep to walk, though a passage leads there.
    let steep = TWO_HALLS
        .replace("z = 4", "z = 90")
        .replace(", 4]", ", 90]");
    refused(
        &steep,
        ("Two halls", "Steep"),
        "floor",
        "a step climbs at most",
    );
    let twice = TWO_HALLS.split_once("[[passages]]").map_or("", |it| it.1);
    let twice = twice.split_once("[[portals]]").map_or("", |it| it.0);
    let twice = format!("[[passages]]{twice}[tunnels]");
    refused(
        TWO_HALLS,
        ("[tunnels]", &twice),
        "passages",
        "two are called `between`",
    );
    for (change, at, why) in [
        (
            ("kind = \"trail\"", "kind = \"door\""),
            "passage `trail`",
            "only trails",
        ),
        (("width = 5", "width = 4"), "floor", "not odd"),
        (
            ("at = [128, 0]", "at = [128, 8]"),
            "region `sands`",
            "north edge",
        ),
        (
            ("name = \"wood\"", "name = \"sands\""),
            "regions",
            "two are called",
        ),
    ] {
        refused(TWO_CLEARINGS, change, at, why);
    }
}

#[test]
fn a_landscape_that_makes_no_sense_is_refused() {
    let olinda = "hills, `Olinda`";
    for (change, at, why) in [
        (("height = 34", "height = 340"), olinda, "no hill"),
        (("width = 170", "width = 60"), olinda, "no hill"),
        (("[1540, 250]", "[1540, -250]"), olinda, "off the land"),
        (
            ("name = \"Paulista\"", "name = \"Olinda\""),
            "hills",
            "two are called `Olinda`",
        ),
        (
            ("width = 22", "width = 0"),
            "waters, `Capibaribe`",
            "0 tiles wide",
        ),
        (("[[grounds]]", "[[ground]]"), "line ", "unknown field"),
        (
            ("kind = \"reef\"\n", "kind = \"sand\"\n"),
            "grounds, number 5",
            "an `outline`",
        ),
    ] {
        refused(ISLAND, change, at, why);
    }
    let house = "building `aurora_house`";
    for (change, at, why) in [
        (
            ("kind = \"river\"", "kind = \"pond\""),
            "waters, number 1",
            "an `outline`",
        ),
        (
            (", [160, 50]", ""),
            "waters, number 2",
            "2 points, and it takes 3",
        ),
        (
            ("[90, 50]", "[97, 50]"),
            "ways, `the bridge`",
            "not on a bank",
        ),
        (
            ("[90, 50], [110, 50]", "[20, 50], [40, 50]"),
            "ways, `the bridge`",
            "no water",
        ),
        (
            ("region = \"east bank\"", "region = \"west\""),
            house,
            "no region `west`",
        ),
        (("region = \"east bank\"", ""), house, "it takes a `region`"),
        (("at = [0, 0]", "at = [190, 0]"), house, "does not fit"),
        (("at = [0, 0]", "at = [0, 86]"), house, "does not fit"),
        (
            ("document = \"aurora_house\"", "document = \"riverside\""),
            "`riverside`",
            "no document",
        ),
    ] {
        refused(RIVERSIDE, change, at, why);
    }
}

/// The hash is of what a document says: RFC-0067 §8.
#[test]
fn only_what_a_document_says_changes_its_hash() -> Tested {
    let hash = |source: &str| Place::read("it", source).map(|it| it.meaning());
    // Comments, indentation, the order of what has none, and a measure it already had.
    let bare: Vec<&str> = (HOUSE.lines().filter(|it| !it.starts_with("# "))).collect();
    let indented = bare.join("\n").replace("\n#", "\n  #");
    assert_ne!(indented, HOUSE);
    assert_eq!(hash(&indented)?, hash(HOUSE)?);
    let turned = TWO_HALLS
        .replace("[\"open\", \"collapsed\"]", "[\"collapsed\", \"open\"]")
        .replace("[[10, 10, 4], [12, 12, 4]]", "[[12, 12, 4], [10, 10, 4]]")
        .replace(
            "z = 0",
            "z = 0\nlight = 0\nsound_permille = 500\nmiasma = 0",
        );
    assert_ne!(turned, TWO_HALLS);
    assert_eq!(hash(&turned)?, hash(TWO_HALLS)?);
    let (head, hills) = ISLAND.split_once("[[hills]]").ok_or("no hills")?;
    let (hills, rest) = hills.split_once("[[waters]]").ok_or("no waters")?;
    let mut hills: Vec<&str> = hills.split("[[hills]]").collect();
    hills.reverse();
    let hills = hills.join("\n[[hills]]");
    let other_way = format!("{head}[[hills]]{hills}\n[[waters]]{rest}");
    assert_ne!(other_way, ISLAND);
    assert_eq!(hash(&other_way)?, hash(ISLAND)?);
    // A stool, a roof, a name, and the corners of a river.
    for (from, to) in [
        ("#......q......#", "#.......q.....#"),
        ("roof = \"tile\"", "roof = \"thatch\""),
        ("Sobrado", "Casa"),
    ] {
        assert_ne!(hash(&HOUSE.replacen(from, to, 1))?, hash(HOUSE)?, "{to}");
    }
    let moved = ISLAND.replacen("[170, 1370], [230, 1420]", "[230, 1420], [170, 1370]", 1);
    assert_ne!(hash(&moved)?, hash(ISLAND)?);
    // What an op-log would hold is the same on every machine and with every build.
    let pinned = [hash(HOUSE)?, hash(CITADEL)?, hash(ISLAND)?];
    let known = [
        0xc32e_a4f9_dfbf_0ccd,
        0x1cdd_e9a4_b132_2a13,
        0x6afe_263a_5d47_6ad6,
    ];
    assert_eq!(pinned, known, "{pinned:#x?}");
    Ok(())
}

#[test]
fn building_supports_locked_barricade_and_sign_letters() -> Tested {
    let src = r#"
[document]
format = 1
kind = "building"
id = "guarded_shop"
name = "Guarded Shop"

[building]
use = "house"
walls = "fieldstone"
roof = "shingle"

[[storeys]]
spaces = { 1 = "hall", 2 = "bedroom" }
plan = """
##S######
#..1.#.2#
#....#..#
#....X..#
#..t.L..#
#....#..#
###+#####
"""
"#;
    let place = Place::read("guarded_shop.toml", src)?;
    let materials = Materials::embedded()?;
    let projected = place.project_building(&materials, 0)?;
    assert!(
        projected
            .walls
            .iter()
            .any(|w| w.opening == Some(WallOpeningKind::LockedDoor)),
        "expected LockedDoor from `L`"
    );
    assert!(
        projected
            .walls
            .iter()
            .any(|w| w.opening == Some(WallOpeningKind::Barricade)),
        "expected Barricade from `X`"
    );
    assert!(
        projected
            .walls
            .iter()
            .any(|w| w.opening == Some(WallOpeningKind::Sign)),
        "expected Sign from `S`"
    );
    assert!(
        projected.statics.iter().any(|s| s.id == 0x0B95),
        "expected hung sign static 0x0B95"
    );
    Ok(())
}

#[test]
fn landscape_validates_region_fills() -> Tested {
    let valid = r#"
[document]
format = 1
kind = "landscape"
id = "mini_city"
name = "Mini City"

[landscape]
size = [64, 64]

[fills.market]
block = [12, 16]
walls = ["fieldstone", "plaster"]
roofs = ["tile", "shingle"]
weights = { house = 5, bakery = 2 }

[[regions]]
name = "square"
fill = "market"
outline = [[4, 4], [40, 4], [40, 40], [4, 40]]
"#;
    let Body::Landscape(land) = Place::read("mini_city.toml", valid)?.body else {
        return Err("expected landscape".into());
    };
    assert!(land.fills.contains_key("market"));
    assert_eq!(land.regions[0].fill.as_deref(), Some("market"));

    let bad = valid.replace("fill = \"market\"", "fill = \"missing\"");
    let Err(err) = Place::read("mini_city.toml", &bad) else {
        return Err("expected missing fill error".into());
    };
    assert!(err.to_string().contains("no fill `missing`"), "{err}");
    Ok(())
}

#[test]
fn rafdonia_city_landscape_matches_chart_and_city_characters() -> Tested {
    let places = Places::embedded()?;
    let Some(Body::Landscape(city)) = places.get("rafdonia_city").map(Place::body) else {
        return Err("rafdonia_city is no landscape".into());
    };
    assert_eq!(city.size, [1200, 1200]);
    assert_eq!(city.regions.len(), 13);
    assert_eq!(city.fills.len(), 7);
    assert!(city.regions.iter().all(|r| {
        r.fill
            .as_deref()
            .is_some_and(|f| city.fills.contains_key(f))
    }));
    let canals = city
        .waters
        .iter()
        .filter(|w| w.kind == WaterKind::Canal)
        .count();
    let ponds = city
        .waters
        .iter()
        .filter(|w| w.kind == WaterKind::Pond)
        .count();
    assert_eq!(canals, 12);
    assert_eq!(city.grounds.len() + ponds, 17);
    assert_eq!(city.ways.len(), 127);
    Ok(())
}

#[test]
fn materials_refuse_openings_past_the_whole_or_left_out() -> Tested {
    let source = include_str!("../../../../data/places/materials.toml");
    Materials::from_toml("materials.toml", source)?;

    let (before, window) = source
        .split_once("[openings.window]")
        .ok_or("a window in the table")?;
    let (_, after) = window.split_once("[openings.").ok_or("a table after it")?;
    let left_out = format!("{before}[openings.{after}");
    assert!(Materials::from_toml("materials.toml", &left_out).is_err());

    let past = format!(
        "{before}[openings.window]{}",
        window.replacen("heat = ", "heat = 1", 1)
    );
    let refused = Materials::from_toml("materials.toml", &past).err();
    let refused = refused
        .ok_or("more than all the heat went through")?
        .to_string();
    assert!(refused.contains("openings.window"), "{refused}");
    Ok(())
}
