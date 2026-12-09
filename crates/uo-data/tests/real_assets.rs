//! Checks against a real client install. Runs only when `UO_DATA_DIR` points at one
//! (e.g. the 7.0.116.0 `Ultima Online Classic` folder); otherwise every test is a no-op.

use std::path::PathBuf;

use uo_data::{ClientData, DataError, StepOutcome, TileDataLayout};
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
