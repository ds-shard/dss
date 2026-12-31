//! Pure-Rust Ultima Online client data readers (UOP, MUL map, statics, tiledata) plus movement
//! Z and line-of-sight resolvers.
//!
//! `uo-data` answers terrain questions only; it holds no world state. Start from
//! [`ClientData::open`].
//!
//! Terrain is data (RFC-0006 pillar A1): every facet is a [`TerrainSource`] (client files or a
//! generator such as [`FractalTerrain`], streamed block by block through the caches) with a
//! [`TerrainOverlay`] of runtime edits on top, and [`export_facet`] writes any of them back
//! to `map`/`staidx`/`statics` files offline.

pub mod atlas;
mod blob;
mod bytes;
mod cache;
pub mod carta;
mod client;
pub mod dungeon;
mod edits;
mod error;
mod live;
mod los;
mod map;
pub mod matter;
mod overlay;
mod path;
mod physics;
pub mod places;
mod procgen;
pub mod rafdonia;
mod statics;
mod terrain;
#[cfg(test)]
mod testdata;
mod tiledata;
mod uop;
mod writer;

pub use cache::CacheStats;
pub use client::{ClientData, DEFAULT_BLOCK_CACHE_SIZE, FacetImages, FacetTerrain};
pub use edits::MapEdits;
pub use error::DataError;
pub use live::LiveBlock;
pub use los::{EYE_HEIGHT, MAX_LOS_RANGE, SeenBlocks, SightPoint};
pub use map::{LAND_BLOCK_BYTES, LAND_BLOCK_SIDE, LAND_CELLS, LandBlock, LandCell};
pub use overlay::{Layered, TerrainOverlay};
pub use path::DEFAULT_PATH_NODES;
pub use physics::{
    LEAP_CLEARANCE, MAX_STEP_HEIGHT, MOBILE_HEIGHT, StepOutcome, land_average_z, land_direction_z,
};
pub use procgen::{Biome, FractalConfig, FractalTerrain, HEIGHT_RANGE, WATER_Z};
pub use rafdonia::RafdoniaTerrain;
pub use statics::{
    MAX_STATIC_BLOCK_BYTES, STATIC_BLOCK_EMPTY, STATIC_INDEX_ENTRY_BYTES, STATIC_TILE_BYTES,
    StaticBlockIndex, StaticTile, decode_static_tiles,
};
pub use terrain::{BlockPos, TerrainSource};
pub use tiledata::{
    LAND_TILE_COUNT, LandTileInfo, StaticTileInfo, TILE_NAME_BYTES, TILES_PER_GROUP, TileData,
    TileDataLayout, TileFlags,
};
pub use uop::{DEFAULT_CHUNK_CACHE_SIZE, MAX_UOP_BLOCK_BYTES, UopArchive, UopEntry, UopFile};
pub use writer::{
    ExportedFacet, MapFormat, UOP_BLOCKS_PER_CHUNK, UOP_TABLE_CAPACITY, encode_land_block,
    encode_static_tile, export_facet, write_map_mul, write_map_uop, write_statics_mul,
};
