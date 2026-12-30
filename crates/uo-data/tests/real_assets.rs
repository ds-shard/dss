//! Checks against a real client install. Runs only when `UO_DATA_DIR` points at one
//! (e.g. the 7.0.116.0 `Ultima Online Classic` folder); otherwise every test is a no-op.

use std::path::PathBuf;

use std::sync::Arc;

use uo_data::matter::Catalogue;
use uo_data::rafdonia::Zone;
use uo_data::{
    BlockPos, ClientData, DataError, FacetImages, LandBlock, RafdoniaTerrain, StaticTile,
    StepOutcome, TerrainSource, TileDataLayout, encode_land_block, write_map_mul,
    write_statics_mul,
};
use uo_types::{Direction, Facet, Point3D};

fn data_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("UO_DATA_DIR")?);
    dir.is_dir().then_some(dir)
}

#[test]
fn felucca_britain_bank_is_walkable_and_consistent() -> Result<(), DataError> {
    let Some(dir) = data_dir() else {
        eprintln!("UO_DATA_DIR not set; skipping real asset checks");
        return Ok(());
    };
    let data = ClientData::open(&dir, &[Facet::Felucca])?;
    assert_eq!(data.tiledata().layout(), TileDataLayout::Modern64);
    assert_eq!(data.dimensions(Facet::Felucca), Some((7168, 4096)));

    // Britain, outside the West Britain bank: the shard's default spawn.
    let spawn = Point3D::new(1495, 1629, 10);
    let top = data.top_z(Facet::Felucca, spawn.x, spawn.y)?;
    assert!(top.is_some(), "spawn tile must be standable");

    let mut walked = 0;
    for dir in [
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ] {
        if let StepOutcome::Stepped { position, .. } =
            data.resolve_step(Facet::Felucca, spawn, dir)?
        {
            assert!((i32::from(position.z) - i32::from(spawn.z)).abs() <= 16);
            walked += 1;
        }
    }
    assert!(
        walked > 0,
        "at least one cardinal step from the spawn must succeed"
    );
    Ok(())
}

#[test]
fn deep_sea_is_never_walkable() -> Result<(), DataError> {
    let Some(dir) = data_dir() else {
        return Ok(());
    };
    let data = ClientData::open(&dir, &[Facet::Felucca])?;
    // Open ocean west of the Britannia mainland.
    let sea = Point3D::new(100, 1500, -5);
    for dir in [
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ] {
        assert!(data.resolve_step(Facet::Felucca, sea, dir)?.is_blocked());
    }
    Ok(())
}

/// A `width`x`height` window of another source, with block `origin` moved to `(0, 0)`.
#[derive(Debug)]
struct Window<'a> {
    inner: &'a dyn TerrainSource,
    origin: BlockPos,
    size: (u16, u16),
}

impl Window<'_> {
    fn shift(&self, pos: BlockPos) -> BlockPos {
        BlockPos::new(self.origin.x + pos.x, self.origin.y + pos.y)
    }
}

impl TerrainSource for Window<'_> {
    fn dimensions(&self) -> (u16, u16) {
        self.size
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        self.inner.land_block(self.shift(pos))
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        self.inner.static_block(self.shift(pos))
    }
}

#[test]
fn britain_round_trips_byte_for_byte_through_the_writers() -> Result<(), DataError> {
    let Some(dir) = data_dir() else {
        return Ok(());
    };
    let data = ClientData::open(&dir, &[Facet::Felucca])?;
    let felucca = data.terrain(Facet::Felucca)?;
    // 128 x 128 tiles around the West Britain bank, with its buildings and statics.
    let window = Window {
        inner: &felucca,
        origin: BlockPos::of_tile(1432, 1568),
        size: (128, 128),
    };
    let (mut map, mut staidx, mut statics) = (Vec::new(), Vec::new(), Vec::new());
    write_map_mul(&window, &mut map)?;
    let records = write_statics_mul(&window, &mut staidx, &mut statics)?;
    assert!(records > 100, "Britain is full of statics ({records})");

    let tiledata = std::fs::read(dir.join("tiledata.mul")).map_err(|source| DataError::Io {
        path: dir.join("tiledata.mul"),
        source,
    })?;
    let copy = ClientData::from_memory(
        &tiledata,
        vec![FacetImages {
            facet: Facet::Malas,
            width: 128,
            height: 128,
            map: map.clone(),
            staidx,
            statics,
        }],
    )?;
    let (ox, oy) = window.origin.origin();
    for y in 0..128u16 {
        for x in 0..128u16 {
            assert_eq!(
                copy.land(Facet::Malas, x, y)?,
                data.land(Facet::Felucca, ox + x, oy + y)?
            );
            assert_eq!(
                copy.statics(Facet::Malas, x, y)?,
                data.statics(Facet::Felucca, ox + x, oy + y)?
            );
        }
    }
    // Land blocks keep their header, so the written map is the client's bytes verbatim.
    let first = felucca.land_block(window.origin)?;
    assert_eq!(map[..196], encode_land_block(&first));
    Ok(())
}

/// The client walks by its `tiledata.mul` and the shard by its catalogue: they must agree.
#[test]
fn the_catalogue_says_of_art_what_the_client_says() -> Result<(), DataError> {
    let Some(dir) = data_dir() else {
        return Ok(());
    };
    let data = ClientData::open(&dir, &[])?;
    let differs = Catalogue::embedded()?.differs_from(data.tiledata());
    assert!(differs.is_empty(), "{}", differs.join("\n"));
    Ok(())
}

#[test]
fn rafdonia_is_walkable_with_the_real_tiledata() -> Result<(), DataError> {
    let Some(dir) = data_dir() else {
        return Ok(());
    };
    // The real tile flags (not the unit tests' copy of them): water stops a walker, decks
    // carry one over it, the wall stands, and the gates open onto the wild ring.
    let (width, height) = Facet::Felucca.dimensions();
    let terrain = RafdoniaTerrain::new(0x5EED, width, height)?;
    let mut data = ClientData::open(&dir, &[])?;
    data.mount(Facet::Felucca, Arc::new(terrain.clone()))?;
    let plaza = terrain.plaza();
    assert_eq!(data.top_z(Facet::Felucca, plaza.x, plaza.y)?, Some(0));
    let mut walked = 0;
    for bridge in terrain.bridges() {
        let from = match bridge.from {
            Some(id) => terrain.districts()[usize::from(id - 1)].center,
            None => continue,
        };
        let to = terrain.districts()[usize::from(bridge.to - 1)].center;
        let (from, to) = (Point3D::new(from.0, from.1, 0), Point3D::new(to.0, to.1, 0));
        let path = data.find_path(Facet::Felucca, from, to, 80_000)?;
        assert!(path.is_some(), "{bridge:?}");
        walked += 1;
    }
    assert!(walked >= 12);
    // From the street, through the door and round the counter to whoever serves.
    for building in terrain.buildings() {
        let Some((x, y)) = building.post else {
            continue;
        };
        let door = Point3D::new(building.door.0, building.door.1, 0);
        let path = data.find_path(Facet::Felucca, door, Point3D::new(x, y, 0), 4_000)?;
        assert!(path.is_some(), "{building:?}");
    }
    // Every deck tile, over water and through the wall alike, has a floor.
    for bridge in terrain.bridges() {
        for y in bridge.north..=bridge.south {
            for x in bridge.west..=bridge.east {
                let top = data.top_z(Facet::Felucca, x, y)?;
                assert!(top.is_some(), "deck ({x}, {y}) of {bridge:?}");
            }
        }
    }
    // Out through each gate (north, east, south, west): from the district it lands in to
    // the wild two tiles past its outer end.
    let gates: Vec<_> = terrain
        .bridges()
        .iter()
        .filter(|b| b.from.is_none())
        .collect();
    assert_eq!(gates.len(), 4);
    for (index, gate) in gates.into_iter().enumerate() {
        let (mx, my) = ((gate.west + gate.east) / 2, (gate.north + gate.south) / 2);
        let (x, y) = match index {
            0 => (mx, gate.north - 2),
            1 => (gate.east + 2, my),
            2 => (mx, gate.south + 2),
            _ => (gate.west - 2, my),
        };
        assert_eq!(terrain.zone(x, y), Zone::Wild, "{gate:?}");
        let z = data.top_z(Facet::Felucca, x, y)?.unwrap_or(0);
        let (cx, cy) = terrain.districts()[usize::from(gate.to - 1)].center;
        let path = data.find_path(
            Facet::Felucca,
            Point3D::new(cx, cy, 0),
            Point3D::new(x, y, z),
            40_000,
        )?;
        assert!(path.is_some(), "out through {gate:?}");
    }
    // Water and wall tiles offer nothing to stand on.
    let y = plaza.y;
    let mut blocked = 0;
    for x in 0..width {
        if matches!(terrain.zone(x, y), Zone::Sea | Zone::Canal | Zone::Wall) {
            assert_eq!(data.top_z(Facet::Felucca, x, y)?, None, "({x}, {y})");
            blocked += 1;
        }
    }
    assert!(blocked > 100);
    Ok(())
}
