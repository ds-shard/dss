//! Tests of matter and of the shard's catalogue of art.

use super::{Body, Catalogue, Form, Ground, MatterBlock, Shape};
use crate::map::{LAND_CELLS, LandBlock, LandCell};
use crate::statics::StaticTile;
use crate::testdata::{StaticDef, TileDataLayout, tiledata_image};
use crate::tiledata::{TileData, TileFlags};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ONE: &str = "[[pieces]]\nform = \"slab\"\nheight = 5\nart = \"0010-0012 0020\"\n";

fn told(defs: &[(u16, TileFlags, u8)]) -> Result<TileData, crate::DataError> {
    let defs: Vec<_> = defs
        .iter()
        .map(|&(id, flags, height)| StaticDef::simple(id, flags.bits(), height))
        .collect();
    let water = (TileFlags::WET | TileFlags::IMPASSABLE).bits();
    let land = move |id| (if id == 0xA8 { water } else { 0 }, 0, "");
    TileData::parse(&tiledata_image(TileDataLayout::Modern, land, &defs, 64))
}

#[test]
fn the_catalogue_is_written_the_one_way_it_can_be() -> TestResult {
    let shard = Catalogue::embedded()?;
    let (land, things) = shard.count();
    assert!(
        land > 4_000 && things > 12_000,
        "{land} land, {things} things"
    );
    for (family, source) in super::catalogue::FILES {
        assert!(shard.render(family) == source, "data/matter/{family}.toml");
    }
    Ok(())
}

#[test]
fn a_catalogue_that_contradicts_itself_is_refused() {
    let row = |art: &str| ONE.replace("0010-0012 0020", art);
    assert!(Catalogue::read(&[("floors", ONE)]).is_ok());
    for (why, files) in [
        ("twice in a file", vec![("floors", row("0010-0012 0011"))]),
        (
            "in two files",
            vec![("floors", row("0010")), ("roofs", row("0010"))],
        ),
        (
            "a range that runs backwards",
            vec![("floors", row("0012-0010"))],
        ),
        ("no id", vec![("floors", row("stone"))]),
        ("no form", vec![("floors", ONE.replace("slab", "stone"))]),
        (
            "void as ground",
            vec![("ground", "[ground]\nopen = \"0002\"".to_owned())],
        ),
    ] {
        let files: Vec<_> = files
            .iter()
            .map(|(family, it)| (*family, it.as_str()))
            .collect();
        assert!(Catalogue::read(&files).is_err(), "{why}");
    }
}

#[test]
fn a_shape_is_walked_and_seen_like_the_flags_it_stands_for() {
    let (solid, surface) = (TileFlags::IMPASSABLE, TileFlags::SURFACE);
    for (form, flags) in [
        (Form::Loose, TileFlags::NONE),
        (Form::Loose, TileFlags::WALL),
        (Form::Curtain, TileFlags::NO_SHOOT),
        (Form::Curtain, TileFlags::WALL | TileFlags::DOOR),
        (Form::Solid, solid),
        (Form::Solid, solid | surface),
        (Form::Solid, solid | TileFlags::BRIDGE),
        (Form::Slab, surface),
        (Form::Step, surface | TileFlags::BRIDGE),
        (Form::Liquid, solid | TileFlags::WET),
    ] {
        for height in [0, 5, 20] {
            let shape = Shape { form, height };
            assert_eq!(
                Body::from(shape),
                Body::of_flags(flags, height),
                "{shape:?} {flags:?}"
            );
        }
    }
}

#[test]
fn art_is_added_as_the_install_says_and_the_rest_is_the_shards() -> TestResult {
    let install = told(&[
        (0x10, TileFlags::SURFACE, 5),
        (0x30, TileFlags::IMPASSABLE | TileFlags::WET, 3),
        (0x31, TileFlags::IMPASSABLE, 20),
        (0x32, TileFlags::BRIDGE, 5),
    ])?;
    let before = Catalogue::read(&[("floors", ONE)])?;
    let (after, added) = before.with("things", "0010 0030-0031", &install)?;
    assert_eq!(added, 2, "0010 was there");
    let liquid = Shape {
        form: Form::Liquid,
        height: 3,
    };
    assert_eq!(after.piece(0x30), Some(liquid));
    assert_eq!(after.render("floors"), before.render("floors"));
    let (wet, _) = after.with("ground", "00A8 0003", &install)?;
    assert_eq!(wet.ground(0xA8), Some(Ground::Liquid));
    assert_eq!(wet.ground(0x03), Some(Ground::Open));
    assert_eq!(wet.ground(0x02), Some(Ground::Void));
    for (why, family, art) in [
        ("no such family", "doors", "0030"),
        ("art nobody defines", "things", "0033"),
        ("no form is that", "things", "0032"),
    ] {
        assert!(before.with(family, art, &install).is_err(), "{why}");
    }

    // 0011, 0012 and 0020 are the shard's own.
    assert_eq!(after.differs_from(&install), Vec::<String>::new());
    let other = told(&[(0x10, TileFlags::IMPASSABLE, 5)])?;
    assert_eq!(after.differs_from(&other).len(), 1);
    Ok(())
}

#[test]
fn the_catalogue_speaks_before_the_client_and_the_client_for_the_rest() -> TestResult {
    let ours = Catalogue::read(&[("floors", ONE)])?;
    let install = told(&[
        (0x10, TileFlags::IMPASSABLE, 20),
        (0x31, TileFlags::IMPASSABLE, 20),
    ])?;
    let land = LandBlock {
        header: 0,
        cells: [LandCell { id: 3, z: -4 }; LAND_CELLS],
    };
    let at = |id, x, z| StaticTile {
        id,
        x,
        y: 1,
        z,
        hue: 0,
    };
    let statics = [
        at(0x31, 2, 7),
        at(0x10, 1, 0),
        at(0x31, 1, 9),
        at(0x99, 1, 0),
    ];
    let slab = Body::from(Shape {
        form: Form::Slab,
        height: 5,
    });
    let wall = Body::from(Shape {
        form: Form::Solid,
        height: 20,
    });
    let nothing = Body::of_flags(TileFlags::NONE, 0);

    let matter = MatterBlock::of_art(&land, &statics, Some(&ours), &install);
    assert_eq!(matter.ground(9), (-4, Ground::Open));
    assert_eq!(matter.standing(9), [(0, slab), (9, wall), (0, nothing)]);
    assert_eq!(matter.standing(10), [(7, wall)]);
    assert!(matter.standing(8).is_empty() && matter.standing(63).is_empty());
    assert!(matter.hides(10, 7) && matter.hides(10, 26) && !matter.hides(10, 27));

    let theirs = MatterBlock::of_art(&land, &statics, None, &install);
    assert_eq!(theirs.standing(9)[0], (0, wall));
    Ok(())
}
