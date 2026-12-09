//! Pure-Rust Ultima Online client data readers (UOP, MUL map, statics, tiledata) plus movement
//! Z and line-of-sight resolvers.
//!
//! `uo-data` answers terrain questions only; it holds no world state and performs no I/O beyond
//! reading client data files. Start from [`ClientData::open`].

mod blob;
mod bytes;
mod cache;
mod client;
mod error;
mod los;
mod map;
mod physics;
mod statics;
#[cfg(test)]
mod testdata;
mod tiledata;
mod uop;

pub use cache::CacheStats;
pub use client::{ClientData, DEFAULT_BLOCK_CACHE_SIZE, FacetImages};
pub use error::DataError;
pub use los::{EYE_HEIGHT, MAX_LOS_RANGE, SightPoint};
pub use map::{LAND_BLOCK_BYTES, LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
pub use physics::{MAX_STEP_HEIGHT, MOBILE_HEIGHT, StepOutcome, land_average_z, land_direction_z};
pub use statics::{
    MAX_STATIC_BLOCK_BYTES, STATIC_BLOCK_EMPTY, STATIC_INDEX_ENTRY_BYTES, STATIC_TILE_BYTES,
    StaticBlockIndex, StaticTile, decode_static_tiles,
};
pub use tiledata::{
    LAND_TILE_COUNT, LandTileInfo, StaticTileInfo, TILE_NAME_BYTES, TILES_PER_GROUP, TileData,
    TileDataLayout, TileFlags,
};
pub use uop::{DEFAULT_CHUNK_CACHE_SIZE, MAX_UOP_BLOCK_BYTES, UopArchive, UopEntry, UopFile};
