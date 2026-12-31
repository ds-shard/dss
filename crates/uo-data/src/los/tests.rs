//! Tests of the line of sight: its line, how often it reads the map, and that reading it a block
//! at a time answers what reading it tile by tile does.

use uo_types::{Facet, Point3D};

use super::{MAX_LOS_RANGE, SeenBlocks, SightPoint, bresenham_3d};
use crate::client::{ClientData, FacetImages};
use crate::error::DataError;
use crate::map::LandCell;
use crate::terrain::BlockPos;
use crate::testdata::{MapGrid, StaticDef, StaticsGrid, TileDataLayout, tiledata_image};
use crate::{LandBlock, TileFlags};

const HERE: Facet = Facet::Felucca;
/// Another facet, with other land.
const THERE: Facet = Facet::Trammel;
/// One no test loads.
const NOWHERE: Facet = Facet::Ilshenar;

const GRASS: u16 = 3;
/// 20 high.
const WALL: u16 = 1;
/// 8 high.
const FENCE: u16 = 2;
/// Impassable and of no height.
const SLAB: u16 = 3;
/// Hides nothing.
const FLOOR: u16 = 4;

const WIDTH: u16 = 64;
const HEIGHT: u16 = 48;

/// Numbers that look random and are the same on every run.
struct Dice(u32);

impl Dice {
    fn below(&mut self, sides: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.0 >> 16) % sides
    }

    /// A tile, now and then one just past the edges of the map.
    fn tile(&mut self) -> (u16, u16) {
        let mut along = |length: u16| self.below(u32::from(length) + 3) as u16;
        (along(WIDTH), along(HEIGHT))
    }
}

fn images(facet: Facet, map: &MapGrid, statics: &StaticsGrid) -> FacetImages {
    let (staidx, statics) = statics.to_images();
    FacetImages {
        facet,
        width: WIDTH,
        height: HEIGHT,
        map: map.to_image(),
        staidx,
        statics,
    }
}

fn load(facets: Vec<FacetImages>) -> Result<ClientData, DataError> {
    let solid = TileFlags::IMPASSABLE.bits();
    let tiledata = tiledata_image(
        TileDataLayout::Modern,
        |_| (0, 0, "grass"),
        &[
            StaticDef::simple(WALL, solid | TileFlags::WALL.bits(), 20),
            StaticDef::simple(FENCE, solid, 8),
            StaticDef::simple(SLAB, solid, 0),
            StaticDef::simple(FLOOR, TileFlags::SURFACE.bits(), 0),
        ],
        32,
    );
    ClientData::from_memory(&tiledata, facets)
}

/// Flat grass at Z 0 on both facets, and nothing on it.
fn meadow() -> Result<ClientData, DataError> {
    let map = MapGrid::flat(WIDTH.into(), HEIGHT.into(), GRASS, 0);
    let bare = StaticsGrid::new(WIDTH.into(), HEIGHT.into());
    load(vec![images(HERE, &map, &bare), images(THERE, &map, &bare)])
}

/// Hills with walls, fences and slabs strewn over them, other ones on each facet.
fn rough() -> Result<ClientData, DataError> {
    let grown = |facet, seed| {
        let mut dice = Dice(seed);
        let mut map = MapGrid::flat(WIDTH.into(), HEIGHT.into(), GRASS, 0);
        let mut statics = StaticsGrid::new(WIDTH.into(), HEIGHT.into());
        for (x, y) in (0..WIDTH).flat_map(|x| (0..HEIGHT).map(move |y| (x, y))) {
            let (x, y) = (usize::from(x), usize::from(y));
            map.set(x, y, GRASS, dice.below(14) as i8 - 4);
            if dice.below(8) == 0 {
                let id = [WALL, FENCE, SLAB, FLOOR][dice.below(4) as usize];
                statics.add(x, y, id, dice.below(30) as i8 - 5);
            }
        }
        images(facet, &map, &statics)
    };
    load(vec![grown(HERE, 7), grown(THERE, 8)])
}

/// The line of sight as it was before a line kept its block (issue #621): every tile asks for the
/// block it is in. And how many blocks the line goes through, up to where it is stopped.
fn tile_by_tile(
    data: &ClientData,
    facet: Facet,
    a: SightPoint,
    b: SightPoint,
) -> (Result<bool, DataError>, u64) {
    let (a, b) = [a, b]
        .map(|(x, y, z)| (i32::from(x), i32::from(y), z))
        .into();
    if (a.0 - b.0).abs() > MAX_LOS_RANGE || (a.1 - b.1).abs() > MAX_LOS_RANGE {
        return (Ok(false), 0);
    }
    let backwards = a.1 > b.1 || (a.1 == b.1 && a.2 > b.2);
    let (start, end) = if backwards { (b, a) } else { (a, b) };
    let (mut blocks, mut last) = (0, None);
    for (x, y, z) in bresenham_3d(start, end) {
        if (x, y, z) == a || (x, y, z) == b {
            continue;
        }
        let (x, y) = (x as u16, y as u16);
        let blocked = data.sight_blocked_at(facet, x, y, z, &mut None, None);
        if blocked.is_ok() && last.replace(BlockPos::of_tile(x, y)) != Some(BlockPos::of_tile(x, y))
        {
            blocks += 1;
        }
        match blocked {
            Ok(false) => {}
            Ok(true) => return (Ok(false), blocks),
            Err(err) => return (Err(err), blocks),
        }
    }
    (Ok(true), blocks)
}

/// What became of the lines [`compare`] looked along.
#[derive(Debug, Default)]
struct Tally {
    open: u32,
    blocked: u32,
    off_the_map: u32,
}

/// Looks along the line from `a` to `b`, both ways, and holds it to [`tile_by_tile`]: the same
/// answer, or the same error, with one look at the map for each block it goes through.
fn compare(
    data: &ClientData,
    facet: Facet,
    (a, b): (SightPoint, SightPoint),
    tally: &mut Tally,
) -> Result<(), DataError> {
    for (a, b) in [(a, b), (b, a)] {
        let (expected, blocks) = tile_by_tile(data, facet, a, b);
        let before = data.matter_lookups(facet)?;
        let seen = data.line_of_sight(facet, a, b);
        let lookups = data.matter_lookups(facet)? - before;
        assert_eq!(
            format!("{seen:?}"),
            format!("{expected:?}"),
            "{facet:?} {a:?} {b:?}"
        );
        assert_eq!(lookups, blocks, "{facet:?} {a:?} {b:?}");
        match seen {
            Ok(true) => tally.open += 1,
            Ok(false) => tally.blocked += 1,
            Err(_) => tally.off_the_map += 1,
        }
    }
    Ok(())
}

#[test]
fn bresenham_includes_both_endpoints_and_is_contiguous() {
    for end in [(7, 3, -5), (-4, 9, 2), (1, 1, 30), (0, 0, 0)] {
        let points = bresenham_3d((0, 0, 0), end);
        assert_eq!(points.first(), Some(&(0, 0, 0)));
        assert_eq!(points.last(), Some(&end));
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            assert!((a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1 && (a.2 - b.2).abs() <= 1);
        }
    }
}

#[test]
fn a_line_reads_each_block_once() -> Result<(), DataError> {
    let data = meadow()?;
    for (to, blocks) in [
        ((40, 0), 5),
        ((0, 40), 5),
        // Through the corners, from block to block.
        ((40, 40), 5),
        ((7, 7), 1),
        // Nothing lies between two neighbours.
        ((1, 1), 0),
    ] {
        let before = data.matter_lookups(HERE)?;
        assert!(data.line_of_sight(HERE, (0, 0, 16), (to.0, to.1, 16))?);
        assert_eq!(data.matter_lookups(HERE)? - before, blocks, "{to:?}");
    }
    Ok(())
}

#[test]
fn a_block_at_a_time_sees_what_tile_by_tile_does() -> Result<(), DataError> {
    let data = rough()?;
    let mut dice = Dice(621);
    for facet in [HERE, THERE] {
        // Anywhere, past the edges and out of range included.
        let mut tally = Tally::default();
        for _ in 0..20_000 {
            let [a, b] = [(); 2].map(|()| {
                let (x, y) = dice.tile();
                (x, y, dice.below(40) as i32 - 8)
            });
            compare(&data, facet, (a, b), &mut tally)?;
        }
        let all_kinds = tally.open.min(tally.blocked).min(tally.off_the_map);
        assert!(all_kinds > 500, "{facet:?} {tally:?}");

        // Every line between the tiles round a corner of four blocks.
        let mut tally = Tally::default();
        let near = |at: u16| (at - 4)..(at + 4);
        let round = || near(16).flat_map(|x| near(24).map(move |y| (x, y)));
        for (from, to) in round().flat_map(|from| round().map(move |to| (from, to))) {
            for (rise, z) in [(0, 6), (0, 16), (9, 12)] {
                let line = ((from.0, from.1, z), (to.0, to.1, z + rise));
                compare(&data, facet, line, &mut tally)?;
            }
        }
        assert!(tally.open.min(tally.blocked) > 2_000, "{facet:?} {tally:?}");
        assert_eq!(tally.off_the_map, 0);
    }
    Ok(())
}

/// No straight line comes back to a block it left, but whoever keeps one may go anywhere with it.
#[test]
fn the_block_kept_is_the_one_asked_for() -> Result<(), DataError> {
    let data = rough()?;
    let mut dice = Dice(9);
    let mut kept = None;
    for _ in 0..20_000 {
        // Round a corner of four blocks, back and forth.
        let (x, y) = (12 + dice.below(8) as u16, 20 + dice.below(8) as u16);
        let z = dice.below(40) as i32 - 8;
        assert_eq!(
            data.sight_blocked_at(HERE, x, y, z, &mut kept, None)?,
            data.sight_blocked_at(HERE, x, y, z, &mut None, None)?,
            "({x}, {y}, {z})"
        );
    }
    Ok(())
}

#[test]
fn a_facet_that_is_not_there_is_asked_only_for_what_lies_between() -> Result<(), DataError> {
    let data = meadow()?;
    assert!(data.line_of_sight(NOWHERE, (5, 5, 16), (6, 5, 16))?);
    assert!(data.line_of_sight(NOWHERE, (5, 5, 16), (9, 5, 16)).is_err());
    Ok(())
}

#[test]
fn a_wall_hides_from_its_foot_to_its_top_and_the_ground_below_itself() -> Result<(), DataError> {
    let data = meadow()?;
    data.add_static(HERE, 12, 5, WALL, 10, 0)?;
    data.add_static(HERE, 12, 7, SLAB, 10, 0)?;
    data.set_land(HERE, 12, 9, LandCell { id: GRASS, z: 10 })?;
    let mut tally = Tally::default();
    for (y, z, open) in [
        (5, 9, true),
        (5, 10, false),
        (5, 29, false),
        (5, 30, true),
        (7, 8, true),
        (7, 9, false),
        (7, 10, true),
        (9, 9, false),
        (9, 10, true),
    ] {
        let line = ((4, y, z), (20, y, z));
        assert_eq!(data.line_of_sight(HERE, line.0, line.1)?, open, "{y} {z}");
        compare(&data, HERE, line, &mut tally)?;
    }
    Ok(())
}

/// Each line sees the map as it is when it is asked: nothing is kept from one to the next.
#[test]
fn a_line_sees_what_was_just_built_and_torn_down() -> Result<(), DataError> {
    let data = meadow()?;
    let (a, b) = (Point3D::new(4, 5, 0), Point3D::new(20, 5, 0));
    let block = BlockPos::of_tile(12, 5);
    let mut tally = Tally::default();
    let mut sees = |open: bool, what: &str| -> Result<(), DataError> {
        assert_eq!(data.mobiles_see(HERE, a, b)?, open, "{what}");
        assert!(data.mobiles_see(THERE, a, b)?, "{what}: on the other facet");
        let eyes = |at: Point3D| (at.x, at.y, i32::from(at.z) + super::EYE_HEIGHT);
        compare(&data, HERE, (eyes(a), eyes(b)), &mut tally)
    };
    sees(true, "a meadow")?;
    data.add_static(HERE, 12, 5, WALL, 0, 0)?;
    sees(false, "a wall goes up")?;
    data.remove_statics(HERE, 12, 5, |tile| tile.id == WALL)?;
    sees(true, "it is taken down")?;
    data.set_land(HERE, 13, 5, LandCell { id: GRASS, z: 30 })?;
    sees(false, "a hill rises")?;
    let flat = LandBlock {
        header: 0,
        cells: [LandCell { id: GRASS, z: 0 }; 64],
    };
    data.set_land_block(HERE, block, flat)?;
    sees(true, "the land is laid anew")?;
    let wall = crate::StaticTile {
        id: WALL,
        x: 4,
        y: 5,
        z: 0,
        hue: 0,
    };
    data.set_static_block(HERE, block, vec![wall])?;
    sees(false, "so are the things on it")?;
    assert!(data.revert_block(HERE, block)?);
    sees(true, "all as it was")?;

    // The same land without its edits, for whoever asks for it.
    data.add_static(HERE, 12, 5, WALL, 0, 0)?;
    sees(false, "the wall once more")?;
    assert!(data.with_unedited(HERE)?.mobiles_see(HERE, a, b)?);
    sees(false, "and it still stands")
}

/// Many lines that share the blocks they read see what each sees by itself, and read each block
/// once, whichever facet it is on.
#[test]
fn lines_that_share_their_blocks_see_the_same() -> Result<(), DataError> {
    let data = rough()?;
    let mut dice = Dice(621);
    let mut seen = SeenBlocks::default();
    let (mut open, mut blocked) = (0, 0);
    for facet in [HERE, THERE, HERE] {
        for _ in 0..2_000 {
            let [a, b] = [(); 2].map(|()| {
                let (x, y) = dice.tile();
                Point3D::new(x, y, dice.below(20) as i8 - 4)
            });
            let alone = data.mobiles_see(facet, a, b);
            let among = data.mobiles_see_among(&mut seen, facet, a, b);
            assert_eq!(format!("{among:?}"), format!("{alone:?}"), "{a:?} {b:?}");
            match alone {
                Ok(true) => open += 1,
                Ok(false) => blocked += 1,
                Err(_) => {}
            }
        }
    }
    assert!(open.min(blocked) > 500, "{open} open, {blocked} blocked");

    let mut seen = SeenBlocks::default();
    let before = data.matter_lookups(HERE)?;
    for y in 0..HEIGHT {
        let (from, to) = (Point3D::new(1, 20, 5), Point3D::new(30, y, 5));
        data.mobiles_see_among(&mut seen, HERE, from, to)?;
    }
    let blocks = u64::from(32 / 8 * HEIGHT / 8);
    assert!(data.matter_lookups(HERE)? - before <= blocks);
    Ok(())
}
