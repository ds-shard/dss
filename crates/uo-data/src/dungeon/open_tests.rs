//! Tests of the open floors, on the second floor's own manifest (RFC-0045 §2).

use std::collections::BTreeSet;
use std::sync::Arc;

use uo_types::{Facet, Point3D};

use super::open::{Ground, OpenFloor, OpenManifest};
use crate::client::ClientData;
use crate::error::DataError;
use crate::rafdonia::palette;
use crate::terrain::{BlockPos, TerrainSource};
use crate::testdata::{StaticDef, TileDataLayout, tiledata_image};
use crate::tiledata::TileFlags;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A player's running pace on foot, in milliseconds a tile.
const RUN_MS_PER_TILE: u32 = 200;
/// How near a player wakes a creature: `uo-world`'s `WAKE_RANGE`.
const WAKE_RANGE: u16 = 24;
/// The species of each region, by the tag their nests have.
const SPECIES: [(&str, [&str; 2]); 4] = [
    ("forest", ["goblin_swordsmen", "hobgoblins"]),
    ("beasts", ["dire_bladewolves", "sabertooths"]),
    ("dead", ["skeleton_warriors", "elder_ghouls"]),
    ("desert", ["kobolds", "stone_golems"]),
];

fn open_lands_manifest() -> Result<OpenManifest, DataError> {
    let places = crate::places::Places::embedded().map_err(|err| DataError::Malformed {
        what: format!("open_lands: {err}"),
    })?;
    let Some(crate::places::Body::Floor(floor)) =
        places.get("open_lands").map(crate::places::Place::body)
    else {
        return Err(DataError::Malformed {
            what: "open_lands missing from data/places".to_owned(),
        });
    };
    let crate::places::FloorPlan::Open(manifest) = &floor.plan else {
        return Err(DataError::Malformed {
            what: "open_lands is not an open floor".to_owned(),
        });
    };
    Ok(manifest.clone())
}

fn floor2(seed: u64) -> Result<(OpenManifest, OpenFloor), DataError> {
    let manifest = open_lands_manifest()?;
    let floor = OpenFloor::new(&manifest, seed)?;
    Ok((manifest, floor))
}

/// The floor mounted on its facet, on tile data where whatever stands on it is in the way.
fn mounted(floor: OpenFloor) -> Result<ClientData, DataError> {
    let mut statics: Vec<u16> = [palette::TREES, palette::BOULDERS, palette::RUINS].concat();
    statics.extend(0x1165..=0x1168);
    statics.extend(0x0D25..=0x0D28);
    let solid = TileFlags::IMPASSABLE.bits();
    let defs = statics.iter().map(|&id| StaticDef::simple(id, solid, 5));
    let defs: Vec<StaticDef> = defs.collect();
    let data = tiledata_image(TileDataLayout::Modern, |_| (0, 0, ""), &defs, 0x1400);
    let mut data = ClientData::from_memory(&data, Vec::new())?;
    let (width, height) = Facet::Ilshenar.dimensions();
    let facet = super::DungeonFacet::new(width, height).place(BlockPos::new(0, 0), floor)?;
    data.mount(Facet::Ilshenar, Arc::new(facet))?;
    Ok(data)
}

#[test]
fn the_second_floor_goes_from_the_forest_to_the_desert() -> TestResult {
    let manifest = open_lands_manifest()?;
    let regions: Vec<(&str, Ground)> = manifest
        .regions
        .iter()
        .map(|region| (region.name.as_str(), region.ground))
        .collect();
    assert_eq!(
        regions,
        [
            ("forest", Ground::Forest),
            ("beasts", Ground::Canyon),
            ("dead", Ground::Graveyard),
            ("desert", Ground::Desert),
        ]
    );
    let [width, height] = manifest.dimensions;
    assert!((300_000..=600_000).contains(&(u32::from(width) * RUN_MS_PER_TILE)));
    let (most_wide, most_high) = Facet::Ilshenar.dimensions();
    assert!(width <= most_wide && height <= most_high);
    Ok(())
}

#[test]
fn every_species_has_three_nests_in_its_region_and_arrivals_keep_off_them() -> TestResult {
    let manifest = open_lands_manifest()?;
    let nests = |owner: &str| {
        let spaces = manifest.spaces.values();
        let own = spaces.filter(|s| s.owner_tag.as_deref() == Some(owner));
        own.collect::<Vec<_>>()
    };
    let mut owned = 0;
    for (region, species) in SPECIES {
        let region = manifest.regions.iter().find(|r| r.name == region);
        let region = region.ok_or("a region")?;
        let columns = region.x..region.x + region.width;
        for owner in species {
            let own = nests(owner);
            assert_eq!(own.len(), 3, "{owner}");
            for nest in &own {
                assert!(columns.contains(&nest.x), "{owner}");
                assert!(columns.contains(&(nest.x + nest.width - 1)), "{owner}");
            }
            owned += own.len();
        }
        let slots = manifest.portal_slots.iter();
        let here: Vec<Point3D> = slots
            .flat_map(|slot| slot.candidate_points().unwrap_or_default())
            .filter(|at| columns.contains(&at.x))
            .collect();
        assert_eq!(here.len(), 8, "two landings of four tiles in {columns:?}");
    }
    assert_eq!(nests("dullahan").len(), 1);
    assert_eq!(manifest.spaces.len(), owned + 1 + 8, "and nothing else");

    for slot in &manifest.portal_slots {
        for at in slot.candidate_points().ok_or("points")? {
            for (name, nest) in &manifest.spaces {
                if nest.owner_tag.is_none() {
                    continue;
                }
                let beyond = |at: u16, from: u16, size: u16| {
                    from.saturating_sub(at)
                        .max(at.saturating_sub(from + size - 1))
                };
                let far = beyond(at.x, nest.x, nest.width).max(beyond(at.y, nest.y, nest.height));
                assert!(far > WAKE_RANGE, "{at:?} is {far} tiles from {name}");
            }
        }
    }
    Ok(())
}

#[test]
fn the_trails_lead_everywhere_on_every_seed() -> TestResult {
    for seed in [1, 42, 0xDEAD_BEEF] {
        let (manifest, floor) = floor2(seed)?;
        let data = mounted(floor)?;
        let middle = |name: &str| {
            let space = manifest.spaces.get(name).ok_or(name.to_string())?;
            let (x, y) = (space.x + space.width / 2, space.y + space.height / 2);
            Ok::<_, String>(Point3D::new(x, y, 0))
        };
        for trail in &manifest.trails {
            let (from, to) = (middle(&trail.from)?, middle(&trail.to)?);
            let path = data.find_path(Facet::Ilshenar, from, to, 60_000)?;
            let path = path.ok_or(format!("{} to {} on {seed}", trail.from, trail.to))?;
            let straight = usize::from(from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)));
            assert!(path.len() < straight * 3 / 2, "{} steps", path.len());
        }
    }
    Ok(())
}

#[test]
fn nothing_stands_in_a_place_and_the_rim_is_closed() -> TestResult {
    let (manifest, floor) = floor2(7)?;
    let data = mounted(floor)?;
    for (name, space) in &manifest.spaces {
        for x in space.x..space.x + space.width {
            for y in (space.y..space.y + space.height).step_by(3) {
                let ground = data.walk_height(Facet::Ilshenar, x, y, 0)?;
                assert_eq!(ground, Some(0), "({x}, {y}) in {name}");
            }
        }
    }
    let [width, height] = manifest.dimensions;
    let rim = (0..width).flat_map(|x| [(x, 5), (x, height - 6)]);
    for (x, y) in rim.chain((0..height).flat_map(|y| [(5, y), (width - 6, y)])) {
        assert_eq!(
            data.walk_height(Facet::Ilshenar, x, y, 0)?,
            None,
            "({x}, {y})"
        );
    }
    Ok(())
}

#[test]
fn each_region_looks_like_itself() -> TestResult {
    let (manifest, floor) = floor2(42)?;
    let mut grounds = Vec::new();
    for region in &manifest.regions {
        // Well inside its borders.
        let columns = (region.x + 56) / 8..(region.x + region.width - 56) / 8;
        let (mut land, mut standing) = (BTreeSet::new(), 0_u32);
        for pos in columns
            .flat_map(|x| (10..190).map(move |y| BlockPos::new(x, y)))
            .step_by(7)
        {
            land.extend(floor.land_block(pos)?.cells.iter().map(|cell| cell.id));
            standing += floor.static_block(pos)?.len() as u32;
        }
        assert!(standing > 0, "{} is bare", region.name);
        grounds.push(land);
    }
    let of = |ids: &[u16]| {
        let has = |land: &BTreeSet<u16>| ids.iter().any(|id| land.contains(id));
        grounds.iter().map(has).collect::<Vec<bool>>()
    };
    assert_eq!(of(&palette::FOREST), [true, false, false, false]);
    assert_eq!(of(&palette::COBBLES), [false, false, true, false]);
    assert_eq!(of(&[0x00DC, 0x00DD]), [true, true, false, true], "cliffs");
    Ok(())
}

#[test]
fn golden_checksum_pins_cross_platform_output() -> TestResult {
    // Integer-only generation: change it only on a deliberate change of the generator or of the
    // manifest (the floor changes with it).
    let (_, floor) = floor2(0x5EED)?;
    let mut acc = 0xCBF2_9CE4_8422_2325_u64;
    let mut eat = |value: u64| acc = (acc ^ value).wrapping_mul(0x0000_0100_0000_01B3);
    let (columns, rows) = floor.block_dimensions();
    let blocks = (0..columns).flat_map(|x| (0..rows).map(move |y| BlockPos::new(x, y)));
    for pos in blocks.step_by(41) {
        for cell in floor.land_block(pos)?.cells {
            eat(u64::from(cell.id) << 8 | u64::from(cell.z as u8));
        }
        for tile in floor.static_block(pos)? {
            eat(u64::from(tile.id) << 16 | u64::from(tile.x) << 8 | u64::from(tile.y));
        }
    }
    assert_eq!(acc, GOLDEN, "{acc:#X}");
    assert!(floor.land_block(BlockPos::new(columns, 0)).is_err());
    Ok(())
}

const GOLDEN: u64 = 0x0C74_76E6_3C5C_AC88;

#[test]
fn a_broken_manifest_says_what_is_wrong() {
    let plan = |regions: &str, rest: &str| {
        format!("floor_id = \"t\"\ndimensions = [256, 128]\n{regions}\n{rest}")
    };
    let region = |name: &str, x: u16, width: u16| {
        format!("[[regions]]\nname = \"{name}\"\nground = \"desert\"\nx = {x}\nwidth = {width}\n")
    };
    let space = |name: &str, x: u16, z: i8| {
        format!("[spaces.{name}]\nx = {x}\ny = 40\nz = {z}\nwidth = 24\nheight = 24\n")
    };
    let trail = |from: &str, to: &str, width: u8| {
        format!("[[trails]]\nfrom = \"{from}\"\nto = \"{to}\"\nwidth = {width}\n")
    };
    let whole = region("a", 0, 256);
    let two = space("w", 32, 0) + &space("e", 180, 0);
    let slot = |x: u16| format!("[[portal_slots]]\nzone = \"w\"\ncandidates = [[{x}, 50, 0]]\n");
    let good = plan(&whole, &(two.clone() + &trail("w", "e", 5) + &slot(40)));
    assert!(OpenManifest::from_toml(&good).is_ok());
    let wrong = [
        (plan(&region("a", 0, 128), &two), "cover 128 of 256"),
        (
            plan(&(region("a", 0, 128) + &region("b", 136, 120)), &two),
            "does not begin",
        ),
        (
            plan(&(region("a", 0, 128) + &region("a", 128, 128)), &two),
            "two regions",
        ),
        (plan(&whole, &space("w", 8, 0)), "from the edge"),
        (plan(&whole, &space("w", 40, 3)), "Z 0"),
        (plan(&whole, "[spaces]"), "there is no space"),
        (
            plan(&whole, &(two.clone() + &trail("w", "x", 5))),
            "no space",
        ),
        (
            plan(&whole, &(two.clone() + &trail("w", "e", 4))),
            "not odd",
        ),
        (
            plan(
                &whole,
                &(two.clone() + &space("m", 100, 0) + &trail("w", "e", 5)),
            ),
            "no trail leads to \"m\"",
        ),
        (
            plan(&whole, &(two + &trail("w", "e", 5) + &slot(90))),
            "outside \"w\"",
        ),
    ];
    for (source, says) in wrong {
        let why = OpenManifest::from_toml(&source).map_err(|err| err.to_string());
        let why = why.err().unwrap_or_default();
        assert!(why.contains(says), "{source} gave {why:?}");
    }
}
