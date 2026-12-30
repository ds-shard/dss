//! Land for a shard that has no client data: tile data made up in memory, a test aid for load
//! runs and tests. The island and the Labyrinth's floors are the shard's own and grow from a seed
//! ([`crate::open_rafdonia`]); of a UO install they need only what each tile is, and this stands
//! in for it, so that walls stop steps, paths and sight where no install can be.

use std::io;
use std::sync::Arc;

use uo_data::{ClientData, DataError, RafdoniaTerrain};
use uo_types::Layer;

use crate::boot::{grow, invalid_data};

/// What stacks though it lies among the walls: gold, magic stones and bandages.
const PILES: [u16; 3] = [0x0EED, 0x0F10, 0x0E21];

/// The land that is water.
const WATER: std::ops::RangeInclusive<u16> = 0x00A8..=0x00AB;

/// [`crate::open_rafdonia`] without a UO install: the same land, on tile data made up in memory.
/// A test aid: what a tile weighs, is named or lets through is only roughly right.
///
/// # Errors
/// As [`crate::open_rafdonia`], for the seed.
pub fn stand_in_rafdonia(seed: u64) -> io::Result<(Arc<ClientData>, Arc<RafdoniaTerrain>)> {
    grow(
        tiles(&[], &PILES).map_err(|err| invalid_data(err.to_string()))?,
        seed,
    )
}

/// Tile data where only walls, rubble, furniture and trees stand in the way, floors are walked on
/// and everything past them stacks, as ore does. `worn` lists the graphics that are worn instead, each with its layer,
/// and `piles` those that stack among the walls.
pub(crate) fn tiles(worn: &[(u16, Layer)], piles: &[u16]) -> Result<ClientData, DataError> {
    const IMPASSABLE: u64 = 0x40;
    const WET: u64 = 0x80;
    const SURFACE: u64 = 0x200;
    const STACKABLE: u64 = 0x800;
    const WEARABLE: u64 = 0x40_0000;
    const BRIDGE: u64 = 0x400;
    let mut tiledata = Vec::new();
    for id in 0..0x4000_u16 {
        if id % 32 == 0 {
            tiledata.extend_from_slice(&[0; 4]);
        }
        let water = WATER.contains(&id);
        let flags = if water { IMPASSABLE | WET } else { 0 };
        let mut entry = [0; 30];
        entry[..8].copy_from_slice(&flags.to_le_bytes());
        tiledata.extend_from_slice(&entry);
    }
    for id in 0..0x2000_u16 {
        if id % 32 == 0 {
            tiledata.extend_from_slice(&[0; 4]);
        }
        let layer = worn.iter().find(|&&(graphic, _)| graphic == id);
        let floor = uo_data::rafdonia::is_walked_on(id);
        let step = uo_data::rafdonia::is_step(id);
        let solid = id < 0x1400 && !floor && layer.is_none() && !piles.contains(&id);
        let flags = match layer {
            Some(_) => WEARABLE,
            None if solid => IMPASSABLE,
            None if step == Some(true) => SURFACE | BRIDGE,
            None if floor => SURFACE,
            None => STACKABLE,
        };
        let mut entry = [0; 41];
        entry[..8].copy_from_slice(&flags.to_le_bytes());
        entry[9] = layer.map_or(0, |(_, layer)| layer.to_wire()); // its quality
        let height = if step.is_some() { 5 } else { 0 };
        entry[20] = match solid {
            // What lies on a counter is not in the way of who walks overhead.
            true if uo_data::rafdonia::is_on_a_table(id) => 2,
            true => 20,
            false => height,
        };
        tiledata.extend_from_slice(&entry);
    }
    ClientData::from_memory(&tiledata, Vec::new())
}
