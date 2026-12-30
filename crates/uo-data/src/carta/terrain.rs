//! A carta under the game, where a generator or a client's files would be.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::compiled::Block;
use super::{CHUNK_BLOCKS, Carta, malformed};
use crate::cache::LruCache;
use crate::error::DataError;
use crate::map::LandBlock;
use crate::matter::{Catalogue, MatterBlock};
use crate::statics::StaticTile;
use crate::terrain::{BlockPos, TerrainSource, block_out_of_range};

/// Chunks kept as they were read. [`crate::ClientData`] keeps blocks, so this only has to spare
/// reading a chunk again for the next of its sixteen blocks.
const CHUNKS_KEPT: usize = 64;

type Blocks = Arc<BTreeMap<BlockPos, Block>>;

/// A [`Carta`] as a [`TerrainSource`]. Its matter is its own: neither the shard's catalogue of
/// art nor a client's `tiledata.mul` has a say in how it is walked.
#[derive(Debug)]
pub struct CartaTerrain {
    carta: Arc<Carta>,
    chunks: Mutex<LruCache<BlockPos, Blocks>>,
}

impl CartaTerrain {
    /// The land of `carta`.
    #[must_use]
    pub fn new(carta: Arc<Carta>) -> Self {
        Self {
            carta,
            chunks: Mutex::new(LruCache::with_capacity(CHUNKS_KEPT)),
        }
    }

    fn block<R>(&self, pos: BlockPos, of: impl Fn(&Block) -> R) -> Result<R, DataError> {
        if !self.contains_block(pos) {
            return Err(block_out_of_range(self, pos));
        }
        let chunk = BlockPos::new(pos.x / CHUNK_BLOCKS, pos.y / CHUNK_BLOCKS);
        let kept = || self.chunks.lock().map_err(|_| DataError::CachePoisoned);
        let known = kept()?.get(&chunk).cloned();
        let blocks = if let Some(blocks) = known {
            blocks
        } else {
            let (x, y) = pos.origin();
            let blocks = Arc::new(self.carta.blocks(x, y)?);
            kept()?.insert(chunk, Arc::clone(&blocks));
            blocks
        };
        let block = blocks.get(&pos).map(of);
        block.ok_or_else(|| malformed(format!("no block {pos:?} in its chunk")))
    }
}

impl TerrainSource for CartaTerrain {
    fn dimensions(&self) -> (u16, u16) {
        self.carta.dimensions()
    }

    /// For what is built or edited on this land later, which is art.
    fn catalogue(&self) -> Result<Option<&'static Catalogue>, DataError> {
        Catalogue::embedded().map(Some)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        self.block(pos, |block| block.land)
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        self.block(pos, |block| block.statics.clone())
    }

    fn matter_block(&self, pos: BlockPos) -> Result<Option<MatterBlock>, DataError> {
        self.block(pos, |block| Some(block.matter.clone()))
    }
}
