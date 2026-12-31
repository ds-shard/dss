//! [`ClientData`]: the facade that ties tiledata, land and statics together and answers the
//! terrain questions the shard asks (tile contents, walk Z, line of sight).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use uo_types::{Direction, Facet, Point3D};

use crate::blob::Blob;
use crate::cache::{CacheStats, LruCache};
use crate::edits::MapEdits;
use crate::error::DataError;
use crate::los::SeenBlocks;
use crate::map::{LAND_BLOCK_SIDE, LandBlock, LandCell, LandStore};
use crate::matter::{Catalogue, Ground, MatterBlock};
use crate::overlay::{TerrainOverlay, retain_on_tile};
use crate::physics::{self, StepOutcome, WalkObject};
use crate::statics::{StaticTile, StaticsStore};
use crate::terrain::{
    BlockPos, FileTerrain, TerrainSource, block_out_of_range, validate_dimensions,
};
use crate::tiledata::TileData;
use crate::uop::{UopArchive, UopFile};
use crate::writer::{ExportedFacet, MapFormat, export_facet};

/// Decoded land blocks kept per facet (a block is 8×8 tiles; 4096 blocks ≈ 0.8 MiB).
pub const DEFAULT_BLOCK_CACHE_SIZE: usize = 4096;

/// Number of facets a client data set can describe (`Facet::Felucca..=Facet::TerMur`).
const FACET_SLOTS: usize = 6;

/// Raw file images of one facet, for building [`ClientData`] from memory.
#[derive(Debug, Clone)]
pub struct FacetImages {
    /// Facet the images describe.
    pub facet: Facet,
    /// Width in tiles (a multiple of 8).
    pub width: u16,
    /// Height in tiles (a multiple of 8).
    pub height: u16,
    /// `map{N}.mul` image (column-major 196-byte blocks).
    pub map: Vec<u8>,
    /// `staidx{N}.mul` image.
    pub staidx: Vec<u8>,
    /// `statics{N}.mul` image.
    pub statics: Vec<u8>,
}

/// One mounted facet: its base [`TerrainSource`], the overlay of runtime edits on top of it,
/// and the block caches in front of the base.
#[derive(Debug)]
struct FacetData {
    facet: Facet,
    width: u16,
    height: u16,
    base: Arc<dyn TerrainSource>,
    overlay: RwLock<TerrainOverlay>,
    land_cache: Mutex<LruCache<u32, Arc<LandBlock>>>,
    static_cache: Mutex<LruCache<u32, Arc<[StaticTile]>>>,
    /// What the base says its art is there as.
    catalogue: Option<&'static Catalogue>,
    /// The matter of blocks nobody edited.
    matter_cache: Mutex<LruCache<u32, Arc<MatterBlock>>>,
    /// The matter of edited blocks, each with the art it was worked out from.
    edited_cache: Mutex<LruCache<u32, EditedMatter>>,
}

/// The matter of an edited block. It holds while the block still has this land and these statics,
/// the very same and not equal ones.
#[derive(Debug)]
struct EditedMatter {
    land: Arc<LandBlock>,
    statics: Arc<[StaticTile]>,
    matter: Arc<MatterBlock>,
}

impl FacetData {
    fn new(facet: Facet, base: Arc<dyn TerrainSource>) -> Result<Self, DataError> {
        validate_dimensions(base.as_ref())?;
        let (width, height) = base.dimensions();
        let catalogue = base.catalogue()?;
        Ok(Self {
            facet,
            width,
            height,
            base,
            overlay: RwLock::new(TerrainOverlay::new()),
            land_cache: Mutex::new(LruCache::with_capacity(DEFAULT_BLOCK_CACHE_SIZE)),
            static_cache: Mutex::new(LruCache::with_capacity(DEFAULT_BLOCK_CACHE_SIZE)),
            catalogue,
            matter_cache: Mutex::new(LruCache::with_capacity(DEFAULT_BLOCK_CACHE_SIZE)),
            edited_cache: Mutex::new(LruCache::with_capacity(DEFAULT_BLOCK_CACHE_SIZE)),
        })
    }

    fn block_height(&self) -> u32 {
        u32::from(self.height) / LAND_BLOCK_SIDE
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        (0..i32::from(self.width)).contains(&x) && (0..i32::from(self.height)).contains(&y)
    }

    fn check(&self, x: u16, y: u16) -> Result<BlockPos, DataError> {
        if x >= self.width || y >= self.height {
            return Err(DataError::OutOfBounds {
                facet: self.facet,
                x,
                y,
            });
        }
        Ok(BlockPos::of_tile(x, y))
    }

    fn check_block(&self, pos: BlockPos) -> Result<(), DataError> {
        if self.base.contains_block(pos) {
            Ok(())
        } else {
            Err(block_out_of_range(self.base.as_ref(), pos))
        }
    }

    fn overlay(&self) -> Result<RwLockReadGuard<'_, TerrainOverlay>, DataError> {
        self.overlay.read().map_err(|_| DataError::CachePoisoned)
    }

    fn overlay_mut(&self) -> Result<RwLockWriteGuard<'_, TerrainOverlay>, DataError> {
        self.overlay.write().map_err(|_| DataError::CachePoisoned)
    }

    /// Base land block through the cache. The cache lock is never held while the base runs.
    fn base_land(&self, pos: BlockPos) -> Result<Arc<LandBlock>, DataError> {
        let index = pos.index(self.block_height());
        let cached = lock(&self.land_cache)?.get(&index).cloned();
        if let Some(block) = cached {
            return Ok(block);
        }
        let block = Arc::new(self.base.land_block(pos)?);
        lock(&self.land_cache)?.insert(index, Arc::clone(&block));
        Ok(block)
    }

    /// Base statics through the cache.
    fn base_statics(&self, pos: BlockPos) -> Result<Arc<[StaticTile]>, DataError> {
        let index = pos.index(self.block_height());
        let cached = lock(&self.static_cache)?.get(&index).cloned();
        if let Some(block) = cached {
            return Ok(block);
        }
        let block: Arc<[StaticTile]> = self.base.static_block(pos)?.into();
        lock(&self.static_cache)?.insert(index, Arc::clone(&block));
        Ok(block)
    }

    /// Land block as the game sees it: the overlay's patch, else the cached base.
    fn land_block(&self, pos: BlockPos) -> Result<Arc<LandBlock>, DataError> {
        let patched = self.overlay()?.land_arc(pos);
        match patched {
            Some(block) => Ok(block),
            None => self.base_land(pos),
        }
    }

    /// Statics block as the game sees it.
    fn static_block(&self, pos: BlockPos) -> Result<Arc<[StaticTile]>, DataError> {
        let patched = self.overlay()?.statics_arc(pos);
        match patched {
            Some(block) => Ok(block),
            None => self.base_statics(pos),
        }
    }

    /// Matter of the block at `pos` as the game sees it. Art the base's catalogue does not know
    /// is there as `tiledata` says.
    fn matter(&self, pos: BlockPos, tiledata: &TileData) -> Result<Arc<MatterBlock>, DataError> {
        let index = pos.index(self.block_height());
        let (land, statics) = {
            let overlay = self.overlay()?;
            (overlay.land_arc(pos), overlay.statics_arc(pos))
        };
        let worked_out = |land: &LandBlock, statics: &[StaticTile]| {
            let matter = MatterBlock::of_art(land, statics, self.catalogue, tiledata);
            Arc::new(matter)
        };
        if land.is_none() && statics.is_none() {
            let cached = lock(&self.matter_cache)?.get(&index).cloned();
            if let Some(matter) = cached {
                return Ok(matter);
            }
            let matter = match self.base.matter_block(pos)? {
                Some(matter) => Arc::new(matter),
                None => worked_out(&*self.base_land(pos)?, &self.base_statics(pos)?),
            };
            lock(&self.matter_cache)?.insert(index, Arc::clone(&matter));
            return Ok(matter);
        }
        let land = land.map_or_else(|| self.base_land(pos), Ok)?;
        let statics = statics.map_or_else(|| self.base_statics(pos), Ok)?;
        if let Some(known) = lock(&self.edited_cache)?.get(&index)
            && Arc::ptr_eq(&known.land, &land)
            && Arc::ptr_eq(&known.statics, &statics)
        {
            return Ok(Arc::clone(&known.matter));
        }
        let matter = worked_out(&land, &statics);
        let known = EditedMatter {
            land,
            statics,
            matter: Arc::clone(&matter),
        };
        lock(&self.edited_cache)?.insert(index, known);
        Ok(matter)
    }

    fn land(&self, x: u16, y: u16) -> Result<LandCell, DataError> {
        let pos = self.check(x, y)?;
        self.land_block(pos)?
            .get(LandBlock::cell_index(x, y))
            .ok_or_else(|| DataError::Malformed {
                what: format!(
                    "land block ({}, {}) has no cell for ({x}, {y})",
                    pos.x, pos.y
                ),
            })
    }

    /// Edits the statics of block `pos`. The base block is fetched before the overlay is
    /// locked, so no I/O or generation runs under the overlay lock.
    fn edit_statics<R>(
        &self,
        pos: BlockPos,
        edit: impl FnOnce(Vec<StaticTile>) -> (Vec<StaticTile>, R),
    ) -> Result<R, DataError> {
        let base = self.base_statics(pos)?;
        let mut overlay = self.overlay_mut()?;
        let current = overlay.statics_mut(pos, || Ok(base.to_vec()))?;
        let (tiles, result) = edit(current);
        overlay.set_static_block(pos, tiles)?;
        Ok(result)
    }

    fn statics(&self, x: u16, y: u16) -> Result<Vec<StaticTile>, DataError> {
        let block = self.static_block(self.check(x, y)?)?;
        let (lx, ly) = ((x % 8) as u8, (y % 8) as u8);
        Ok(block
            .iter()
            .filter(|tile| tile.x == lx && tile.y == ly)
            .copied()
            .collect())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, DataError> {
    mutex.lock().map_err(|_| DataError::CachePoisoned)
}

/// Ultima Online client data for the facets a shard serves.
///
/// Readers are lazy: land and static blocks are decoded on first use and kept in a bounded
/// per-facet LRU cache, so opening the full 7.0.116.0 data set is cheap.
///
/// A clone shares every facet with the original, runtime edits included.
#[derive(Debug, Clone)]
pub struct ClientData {
    tiledata: Arc<TileData>,
    facets: [Option<Arc<FacetData>>; FACET_SLOTS],
    /// The world project laid over the facets ([`Self::mount_edits`]).
    edits: Arc<MapEdits>,
}

impl ClientData {
    /// Opens `tiledata.mul` and the map/statics files of `facets` in a client directory.
    ///
    /// For each facet `map{N}LegacyMUL.uop` is preferred over `map{N}.mul`. Felucca and
    /// Trammel fall back to the pre-ML 6144-tile width when the file is too short for 7168.
    ///
    /// # Errors
    /// A required file is missing, unreadable or malformed.
    pub fn open(dir: &Path, facets: &[Facet]) -> Result<Self, DataError> {
        let tiledata = TileData::parse(&Blob::open(&require(dir, "tiledata.mul")?)?.read_all()?)?;
        let mut slots: [Option<Arc<FacetData>>; FACET_SLOTS] = Default::default();
        for &facet in facets {
            slots[usize::from(facet.id())] = Some(Arc::new(open_facet(dir, facet)?));
        }
        Ok(Self {
            tiledata: Arc::new(tiledata),
            facets: slots,
            edits: Arc::default(),
        })
    }

    /// Builds client data from in-memory images (tests and tools).
    ///
    /// # Errors
    /// An image is malformed or too short for its declared size.
    pub fn from_memory(tiledata: &[u8], facets: Vec<FacetImages>) -> Result<Self, DataError> {
        let tiledata = TileData::parse(tiledata)?;
        let mut slots: [Option<Arc<FacetData>>; FACET_SLOTS] = Default::default();
        for images in facets {
            let blocks = block_count(images.width, images.height);
            let land = LandStore::mul(Blob::memory(images.map), blocks)?;
            let statics = StaticsStore::open(
                Blob::memory(images.staidx),
                Blob::memory(images.statics),
                blocks,
            )?;
            let base = FileTerrain::new(images.width, images.height, land, statics);
            let facet = FacetData::new(images.facet, Arc::new(base))?;
            slots[usize::from(images.facet.id())] = Some(Arc::new(facet));
        }
        Ok(Self {
            tiledata: Arc::new(tiledata),
            facets: slots,
            edits: Arc::default(),
        })
    }

    /// The parsed `tiledata.mul`.
    #[must_use]
    pub fn tiledata(&self) -> &TileData {
        &self.tiledata
    }

    /// `(width, height)` in tiles of a loaded facet.
    #[must_use]
    pub fn dimensions(&self, facet: Facet) -> Option<(u16, u16)> {
        self.facets[usize::from(facet.id())]
            .as_ref()
            .map(|f| (f.width, f.height))
    }

    /// Land block cache counters of a loaded facet.
    ///
    /// # Errors
    /// The facet is not loaded, or the cache lock was poisoned.
    pub fn land_cache_stats(&self, facet: Facet) -> Result<CacheStats, DataError> {
        Ok(lock(&self.facet(facet)?.land_cache)?.stats())
    }

    /// How often the matter of a block of `facet` was asked for, edited or not.
    #[cfg(test)]
    pub(crate) fn matter_lookups(&self, facet: Facet) -> Result<u64, DataError> {
        let data = self.facet(facet)?;
        let plain = lock(&data.matter_cache)?.stats();
        let edited = lock(&data.edited_cache)?.stats();
        // Whatever the caches of unedited and of edited blocks were asked, they were asked for one
        // block each time.
        Ok(plain.hits + plain.misses + edited.hits + edited.misses)
    }

    fn facet(&self, facet: Facet) -> Result<&FacetData, DataError> {
        self.facets[usize::from(facet.id())]
            .as_deref()
            .ok_or(DataError::UnsupportedFacet { facet })
    }

    /// Land cell (tile id and Z) at `(x, y)`.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or malformed data.
    pub fn land(&self, facet: Facet, x: u16, y: u16) -> Result<LandCell, DataError> {
        self.facet(facet)?.land(x, y)
    }

    /// Statics standing on tile `(x, y)`, in file order.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or malformed data.
    pub fn statics(&self, facet: Facet, x: u16, y: u16) -> Result<Vec<StaticTile>, DataError> {
        self.facet(facet)?.statics(x, y)
    }

    /// Mounts `source` as the base terrain of `facet` (streaming generation), replacing any
    /// files or source mounted there before together with their overlay and caches. Blocks
    /// are produced on first use and kept in the facet's block caches; walk, LOS and tile
    /// queries see them like file data.
    ///
    /// # Errors
    /// The source reports dimensions that are zero or not multiples of 8.
    pub fn mount(&mut self, facet: Facet, source: Arc<dyn TerrainSource>) -> Result<(), DataError> {
        self.facets[usize::from(facet.id())] = Some(Arc::new(FacetData::new(facet, source)?));
        Ok(())
    }

    /// The same data with `source` as the land of `facet`, under the world project laid over it
    /// before ([`Self::mount_edits`]). The other facets are shared, and `self` keeps its own
    /// land: whoever holds it sees no change.
    ///
    /// # Errors
    /// As [`Self::mount`] and [`Self::mount_edits`].
    pub fn with_land(
        &self,
        facet: Facet,
        source: Arc<dyn TerrainSource>,
    ) -> Result<Self, DataError> {
        let mut new = self.clone();
        let edited = Arc::new(self.edits.over(facet, source)?);
        new.mount(facet, edited)?;
        Ok(new)
    }

    /// Whether anything on `facet` was edited since it was loaded.
    ///
    /// # Errors
    /// Unknown facet, or the overlay lock was poisoned.
    pub fn is_edited(&self, facet: Facet) -> Result<bool, DataError> {
        Ok(!self.facet(facet)?.overlay()?.is_empty())
    }

    /// The same data with `facet` as it was loaded, whatever was edited since, and with edits of
    /// its own from here on. The other facets are shared.
    ///
    /// # Errors
    /// Unknown facet.
    pub fn with_unedited(&self, facet: Facet) -> Result<Self, DataError> {
        let base = Arc::clone(&self.facet(facet)?.base);
        let mut new = self.clone();
        new.mount(facet, base)?;
        Ok(new)
    }

    /// Lays a world project over the facets it edits: from here on its blocks are the base that
    /// runtime edits patch and [`Self::revert_block`] goes back to. Call it before the first
    /// runtime edit: those of an edited facet are dropped.
    ///
    /// # Errors
    /// It edits a facet that is not loaded, or a block outside its facet. Nothing changes then.
    pub fn mount_edits(&mut self, edits: &MapEdits) -> Result<(), DataError> {
        let edited: Vec<_> = edits
            .facets()
            .map(|(facet, _)| {
                let base = Arc::clone(&self.facet(facet)?.base);
                Ok((facet, edits.over(facet, base)?))
            })
            .collect::<Result<_, DataError>>()?;
        for (facet, terrain) in edited {
            self.mount(facet, Arc::new(terrain))?;
        }
        self.edits = Arc::new(edits.clone());
        Ok(())
    }

    /// `facet` as a [`TerrainSource`]: its base seen through its overlay and caches. Hand it to
    /// [`crate::export_facet`] to write the facet, edits included, back to client files.
    ///
    /// # Errors
    /// The facet is not loaded.
    pub fn terrain(&self, facet: Facet) -> Result<FacetTerrain<'_>, DataError> {
        Ok(FacetTerrain {
            data: self.facet(facet)?,
        })
    }

    /// Writes `facet` as the shard sees it, edits included, into `dir` as the files the client
    /// takes in place of its own: [`crate::export_facet`] in [`MapFormat::Mul`].
    ///
    /// # Errors
    /// The facet is not loaded, or a file cannot be created or written.
    pub fn export_client_files(
        &self,
        facet: Facet,
        dir: &Path,
    ) -> Result<ExportedFacet, DataError> {
        export_facet(&self.terrain(facet)?, dir, facet.id(), MapFormat::Mul)
    }

    /// Sets the land cell of tile `(x, y)` in the facet's overlay (the base is never mutated).
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or unreadable base data.
    pub fn set_land(&self, facet: Facet, x: u16, y: u16, cell: LandCell) -> Result<(), DataError> {
        let data = self.facet(facet)?;
        let pos = data.check(x, y)?;
        let base = data.base_land(pos)?;
        let mut overlay = data.overlay_mut()?;
        overlay.land_mut(pos, || Ok(*base))?.cells[LandBlock::cell_index(x, y)] = cell;
        Ok(())
    }

    /// Appends a static on tile `(x, y)` in the facet's overlay.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or unreadable base data.
    pub fn add_static(
        &self,
        facet: Facet,
        x: u16,
        y: u16,
        id: u16,
        z: i8,
        hue: u16,
    ) -> Result<(), DataError> {
        let data = self.facet(facet)?;
        let tile = StaticTile {
            id,
            x: (x % 8) as u8,
            y: (y % 8) as u8,
            z,
            hue,
        };
        data.edit_statics(data.check(x, y)?, |mut tiles| {
            tiles.push(tile);
            (tiles, ())
        })
    }

    /// Removes the statics on tile `(x, y)` for which `remove` returns `true`, in the facet's
    /// overlay; returns how many were removed.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or unreadable base data.
    pub fn remove_statics(
        &self,
        facet: Facet,
        x: u16,
        y: u16,
        remove: impl FnMut(&StaticTile) -> bool,
    ) -> Result<usize, DataError> {
        let data = self.facet(facet)?;
        data.edit_statics(data.check(x, y)?, |tiles| {
            retain_on_tile(tiles, x, y, remove)
        })
    }

    /// Replaces the whole land block at `pos` in the facet's overlay.
    ///
    /// # Errors
    /// Unknown facet or a block outside it.
    pub fn set_land_block(
        &self,
        facet: Facet,
        pos: BlockPos,
        block: LandBlock,
    ) -> Result<(), DataError> {
        let data = self.facet(facet)?;
        data.check_block(pos)?;
        data.overlay_mut()?.set_land_block(pos, block);
        Ok(())
    }

    /// Replaces every static of the block at `pos` in the facet's overlay.
    ///
    /// # Errors
    /// Unknown facet, a block outside it, or a tile with local coordinates outside `0..8`.
    pub fn set_static_block(
        &self,
        facet: Facet,
        pos: BlockPos,
        tiles: Vec<StaticTile>,
    ) -> Result<(), DataError> {
        let data = self.facet(facet)?;
        data.check_block(pos)?;
        data.overlay_mut()?.set_static_block(pos, tiles)
    }

    /// Drops the overlay patches of block `pos`; returns whether there were any.
    ///
    /// # Errors
    /// Unknown facet, or the overlay lock was poisoned.
    pub fn revert_block(&self, facet: Facet, pos: BlockPos) -> Result<bool, DataError> {
        Ok(self.facet(facet)?.overlay_mut()?.revert(pos))
    }

    /// Blocks edited since the last [`ClientData::take_dirty_blocks`], column-major.
    ///
    /// # Errors
    /// Unknown facet, or the overlay lock was poisoned.
    pub fn dirty_blocks(&self, facet: Facet) -> Result<Vec<BlockPos>, DataError> {
        Ok(self.facet(facet)?.overlay()?.dirty_blocks())
    }

    /// Returns and clears the facet's dirty blocks (for resending them to clients).
    ///
    /// # Errors
    /// Unknown facet, or the overlay lock was poisoned.
    pub fn take_dirty_blocks(&self, facet: Facet) -> Result<Vec<BlockPos>, DataError> {
        Ok(self.facet(facet)?.overlay_mut()?.take_dirty())
    }

    /// Movement description of one tile: its land first, then every thing on it.
    fn walk_objects(&self, data: &FacetData, x: u16, y: u16) -> Result<Vec<WalkObject>, DataError> {
        let pos = data.check(x, y)?;
        let matter = data.matter(pos, &self.tiledata)?;
        let cell = LandBlock::cell_index(x, y);
        let (z, ground) = matter.ground(cell);
        let corner = |cx: i32, cy: i32| -> Result<i32, DataError> {
            if !data.contains(cx, cy) {
                return Ok(z);
            }
            let (cx, cy) = (cx as u16, cy as u16);
            let (at, cell) = (BlockPos::of_tile(cx, cy), LandBlock::cell_index(cx, cy));
            Ok(if at == pos {
                matter.ground(cell).0
            } else {
                data.matter(at, &self.tiledata)?.ground(cell).0
            })
        };
        let (xi, yi) = (i32::from(x), i32::from(y));
        let corners = [
            z,
            corner(xi + 1, yi)?,
            corner(xi + 1, yi + 1)?,
            corner(xi, yi + 1)?,
        ];
        let mut objects = vec![if ground == Ground::Void {
            WalkObject::void()
        } else {
            WalkObject::land(corners, ground == Ground::Open)
        }];
        objects.extend(matter.walk_objects(cell));
        Ok(objects)
    }

    fn try_direction(
        &self,
        data: &FacetData,
        from: Point3D,
        direction: Direction,
    ) -> Result<Option<Point3D>, DataError> {
        let (dx, dy) = direction.delta();
        let tx = i32::from(from.x) + i32::from(dx);
        let ty = i32::from(from.y) + i32::from(dy);
        if !data.contains(tx, ty) {
            return Ok(None);
        }
        let (tx, ty) = (tx as u16, ty as u16);
        let current = self.walk_objects(data, from.x, from.y)?;
        let target = self.walk_objects(data, tx, ty)?;
        Ok(
            physics::calculate_new_z(&current, &target, i32::from(from.z), direction)
                .map(|z| Point3D::new(tx, ty, z as i8)),
        )
    }

    /// Resolves one walk step from `from` towards `direction` (UOnyx `uo_data_resolve_step`).
    ///
    /// Cardinal steps either land or are blocked. A diagonal step lands only when both
    /// orthogonal neighbours are open too (no cutting corners); when exactly one side is open
    /// the mobile slides that way instead, and [`StepOutcome::Stepped`] reports the new
    /// direction.
    ///
    /// # Errors
    /// Unknown facet or malformed data. Leaving the map is a [`StepOutcome::Blocked`].
    pub fn resolve_step(
        &self,
        facet: Facet,
        from: Point3D,
        direction: Direction,
    ) -> Result<StepOutcome, DataError> {
        let data = self.facet(facet)?;
        if !data.contains(i32::from(from.x), i32::from(from.y)) {
            return Ok(StepOutcome::Blocked);
        }
        let stepped = |position, direction| StepOutcome::Stepped {
            position,
            direction,
        };
        let direct = self.try_direction(data, from, direction)?;
        if (direction as u8) & 1 == 0 {
            return Ok(direct.map_or(StepOutcome::Blocked, |p| stepped(p, direction)));
        }
        let clockwise = Direction::from_wire((direction as u8 + 1) & 7).0;
        let counter = Direction::from_wire((direction as u8 + 7) & 7).0;
        let cw = self.try_direction(data, from, clockwise)?;
        let ccw = self.try_direction(data, from, counter)?;
        Ok(match (direct, cw, ccw) {
            (Some(p), Some(_), Some(_)) => stepped(p, direction),
            (_, Some(p), _) => stepped(p, clockwise),
            (_, None, Some(p)) => stepped(p, counter),
            (_, None, None) => StepOutcome::Blocked,
        })
    }

    /// Where a mobile at `from` lands when it leaps to tile `(x, y)`: the surface that
    /// [`Self::walk_height`] finds there, or `None` when there is none or something on the way
    /// stands too high to leap over ([`crate::LEAP_CLEARANCE`]). Water and holes on the way stop
    /// nobody. A leap cuts no corner: where the way goes diagonally, the tiles on both sides must
    /// be as low.
    ///
    /// # Errors
    /// Unknown facet or malformed data. A tile off the map is no landing.
    pub fn resolve_leap(
        &self,
        facet: Facet,
        from: Point3D,
        x: u16,
        y: u16,
    ) -> Result<Option<Point3D>, DataError> {
        let data = self.facet(facet)?;
        let on_map = |x: u16, y: u16| data.contains(i32::from(x), i32::from(y));
        if !on_map(from.x, from.y) || !on_map(x, y) {
            return Ok(None);
        }
        for (tx, ty) in from.way_to(Point3D::new(x, y, from.z)) {
            let objects = self.walk_objects(data, tx, ty)?;
            if (tx, ty) != (x, y) && !physics::leap_clears(&objects, i32::from(from.z)) {
                return Ok(None);
            }
        }
        let landing = self.walk_height(facet, x, y, from.z)?;
        Ok(landing.map(|z| Point3D::new(x, y, z)))
    }

    /// Where each of the eight steps from `from` lands, in the order of [`Direction::ALL`], or
    /// `None` when [`Self::resolve_step`] would block it or slide it along a wall.
    ///
    /// # Errors
    /// `facet` is not loaded, or malformed data.
    pub fn steps_from(
        &self,
        facet: Facet,
        from: Point3D,
    ) -> Result<[Option<Point3D>; 8], DataError> {
        self.walker(facet)?.steps(from)
    }

    /// A [`Walker`] for `facet`: the single-step rules, keeping every tile it reads.
    ///
    /// # Errors
    /// Unknown facet.
    pub(crate) fn walker(&self, facet: Facet) -> Result<Walker<'_>, DataError> {
        Ok(Walker {
            client: self,
            data: self.facet(facet)?,
            tiles: BTreeMap::new(),
        })
    }

    /// Highest surface with headroom on tile `(x, y)`, or `None` when nothing is standable.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or malformed data.
    pub fn top_z(&self, facet: Facet, x: u16, y: u16) -> Result<Option<i8>, DataError> {
        let data = self.facet(facet)?;
        let objects = self.walk_objects(data, x, y)?;
        Ok(physics::top_z(&objects).map(|z| z as i8))
    }

    /// Where someone or something put on tile `(x, y)` from around `z` comes to rest: on the
    /// surface within a step of `z`, so that a thing set down indoors stays under the roof, or on
    /// the highest where there is none. `None` when nothing is standable.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or malformed data.
    pub fn rest_z(&self, facet: Facet, x: u16, y: u16, z: i8) -> Result<Option<i8>, DataError> {
        let data = self.facet(facet)?;
        let objects = self.walk_objects(data, x, y)?;
        let near = physics::walk_height(&objects, i32::from(z));
        Ok(near.or_else(|| physics::top_z(&objects)).map(|z| z as i8))
    }

    /// Surface a mobile at `z` lands on at tile `(x, y)`: the highest within one step of `z`
    /// with headroom, or `None`.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or malformed data.
    pub fn walk_height(
        &self,
        facet: Facet,
        x: u16,
        y: u16,
        z: i8,
    ) -> Result<Option<i8>, DataError> {
        let data = self.facet(facet)?;
        let objects = self.walk_objects(data, x, y)?;
        Ok(physics::walk_height(&objects, i32::from(z)).map(|z| z as i8))
    }

    /// Whether the sight point `(x, y, z)` is blocked by land above it or by a thing there that
    /// hides what is behind it at that height. The block it reads stays in `kept`, for the next
    /// point of the same line on the same `facet`, and in `seen`, if given, for other lines: nobody
    /// else keeps it, or an edit would go unseen.
    pub(crate) fn sight_blocked_at(
        &self,
        facet: Facet,
        x: u16,
        y: u16,
        z: i32,
        kept: &mut Option<(BlockPos, Arc<MatterBlock>)>,
        seen: Option<&mut SeenBlocks>,
    ) -> Result<bool, DataError> {
        let data = self.facet(facet)?;
        let pos = data.check(x, y)?;
        let (_, matter) = match kept {
            Some(it) if it.0 == pos => it,
            _ => {
                let read = || data.matter(pos, &self.tiledata);
                let block = match seen {
                    Some(seen) => seen.block(facet, pos, read)?,
                    None => read()?,
                };
                kept.insert((pos, block))
            }
        };
        let cell = LandBlock::cell_index(x, y);
        Ok(z < matter.ground(cell).0 || matter.hides(cell, z))
    }

    /// Whether a thing that stands on tile `(x, y)` hides what is behind it at height `z`. The
    /// land is not asked.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or malformed data.
    pub fn is_hidden_at(&self, facet: Facet, x: u16, y: u16, z: i32) -> Result<bool, DataError> {
        let data = self.facet(facet)?;
        let matter = data.matter(data.check(x, y)?, &self.tiledata)?;
        Ok(matter.hides(LandBlock::cell_index(x, y), z))
    }
}

/// A mounted facet as a [`TerrainSource`]: overlay first, then the cached base. Returned by
/// [`ClientData::terrain`].
#[derive(Debug, Clone, Copy)]
pub struct FacetTerrain<'a> {
    data: &'a FacetData,
}

impl TerrainSource for FacetTerrain<'_> {
    fn dimensions(&self) -> (u16, u16) {
        (self.data.width, self.data.height)
    }

    fn catalogue(&self) -> Result<Option<&'static Catalogue>, DataError> {
        Ok(self.data.catalogue)
    }

    fn land_block(&self, pos: BlockPos) -> Result<LandBlock, DataError> {
        self.data.check_block(pos)?;
        Ok(*self.data.land_block(pos)?)
    }

    fn static_block(&self, pos: BlockPos) -> Result<Vec<StaticTile>, DataError> {
        self.data.check_block(pos)?;
        Ok(self.data.static_block(pos)?.to_vec())
    }
}

fn block_count(width: u16, height: u16) -> u32 {
    (u32::from(width) / LAND_BLOCK_SIDE) * (u32::from(height) / LAND_BLOCK_SIDE)
}

fn require(dir: &Path, name: &str) -> Result<PathBuf, DataError> {
    find_file(dir, name).ok_or_else(|| DataError::Io {
        path: dir.join(name),
        source: std::io::Error::new(std::io::ErrorKind::NotFound, "client data file not found"),
    })
}

/// Finds `name` in `dir`, ignoring ASCII case (installs mix `Map0.mul` and `map0.mul`).
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.is_file() {
        return Some(exact);
    }
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let matches = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name));
        (matches && entry.path().is_file()).then(|| entry.path())
    })
}

fn open_facet(dir: &Path, facet: Facet) -> Result<FacetData, DataError> {
    let n = facet.id();
    let (width, height) = facet.dimensions();
    let legacy_width = matches!(facet, Facet::Felucca | Facet::Trammel).then_some(6144);
    let statics_index = Blob::open(&require(dir, &format!("staidx{n}.mul"))?)?;
    let statics_data = Blob::open(&require(dir, &format!("statics{n}.mul"))?)?;

    let (land, width) = if let Some(path) = find_file(dir, &format!("map{n}LegacyMUL.uop")) {
        let archive = Arc::new(UopArchive::open(&path)?);
        let logical = format!("map{n}.mul");
        let mut chunks = 0;
        while archive.contains(&format!("build/map{n}legacymul/{chunks:08}.dat")) {
            chunks += 1;
        }
        let file = Arc::new(UopFile::legacy_mul(archive, &logical, chunks)?);
        pick_width(width, height, legacy_width, |blocks| {
            LandStore::uop(Arc::clone(&file), blocks)
        })?
    } else {
        let blob = Blob::open(&require(dir, &format!("map{n}.mul"))?)?;
        pick_width(width, height, legacy_width, |blocks| {
            LandStore::mul(blob.clone(), blocks)
        })?
    };
    let statics = StaticsStore::open(statics_index, statics_data, block_count(width, height))?;
    FacetData::new(
        facet,
        Arc::new(FileTerrain::new(width, height, land, statics)),
    )
}

fn pick_width(
    width: u16,
    height: u16,
    fallback: Option<u16>,
    open: impl Fn(u32) -> Result<LandStore, DataError>,
) -> Result<(LandStore, u16), DataError> {
    match open(block_count(width, height)) {
        Ok(store) => Ok((store, width)),
        Err(err) => match fallback {
            Some(w) => open(block_count(w, height))
                .map(|s| (s, w))
                .map_err(|_| err),
            None => Err(err),
        },
    }
}

/// The walk rules of one facet with the tiles already read kept, for searches that ask
/// about the same tiles many times ([`ClientData::find_path`]). Gives the same answers as
/// [`ClientData::resolve_step`] for steps that land as asked.
pub(crate) struct Walker<'a> {
    client: &'a ClientData,
    data: &'a FacetData,
    tiles: BTreeMap<(u16, u16), Vec<WalkObject>>,
}

impl Walker<'_> {
    /// Whether `(x, y)` is on the facet.
    pub(crate) fn contains(&self, x: u16, y: u16) -> bool {
        self.data.contains(i32::from(x), i32::from(y))
    }

    /// Where each of the eight steps from `from` lands, in wire order of `Direction`, or
    /// `None` when that step is blocked or would slide along a wall instead (a diagonal
    /// lands as asked only when both cardinal steps beside it land too).
    ///
    /// # Errors
    /// Malformed data.
    pub(crate) fn steps(&mut self, from: Point3D) -> Result<[Option<Point3D>; 8], DataError> {
        let mut landed = [None; 8];
        if !self.data.contains(i32::from(from.x), i32::from(from.y)) {
            return Ok(landed);
        }
        for i in (0..8).step_by(2) {
            landed[i] = self.try_direction(from, Direction::from_wire(i as u8).0)?;
        }
        for i in (1..8).step_by(2) {
            if landed[i - 1].is_some() && landed[(i + 1) & 7].is_some() {
                landed[i] = self.try_direction(from, Direction::from_wire(i as u8).0)?;
            }
        }
        Ok(landed)
    }

    fn try_direction(
        &mut self,
        from: Point3D,
        direction: Direction,
    ) -> Result<Option<Point3D>, DataError> {
        let (dx, dy) = direction.delta();
        let tx = i32::from(from.x) + i32::from(dx);
        let ty = i32::from(from.y) + i32::from(dy);
        if !self.data.contains(tx, ty) {
            return Ok(None);
        }
        let (tx, ty) = (tx as u16, ty as u16);
        self.load(from.x, from.y)?;
        self.load(tx, ty)?;
        let (Some(current), Some(target)) =
            (self.tiles.get(&(from.x, from.y)), self.tiles.get(&(tx, ty)))
        else {
            return Ok(None);
        };
        Ok(
            physics::calculate_new_z(current, target, i32::from(from.z), direction)
                .map(|z| Point3D::new(tx, ty, z as i8)),
        )
    }

    fn load(&mut self, x: u16, y: u16) -> Result<(), DataError> {
        if !self.tiles.contains_key(&(x, y)) {
            let objects = self.client.walk_objects(self.data, x, y)?;
            self.tiles.insert((x, y), objects);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TileFlags;
    use crate::testdata::{MapGrid, StaticDef, StaticsGrid, TileDataLayout, tiledata_image};

    const GRASS: u16 = 3;
    const WATER: u16 = 0xA8;
    const WALL: u16 = 1;
    const FLOOR: u16 = 2;
    const STAIR: u16 = 3;
    const ROOF: u16 = 4;

    fn data(map: &MapGrid, statics: &StaticsGrid) -> ClientData {
        let td = tiledata_image(
            TileDataLayout::Modern,
            |id| {
                if id == WATER {
                    (TileFlags::WET.bits(), 0, "water")
                } else if id == 0xE4 {
                    (TileFlags::IMPASSABLE.bits(), 0, "rock")
                } else {
                    (0, 0, "grass")
                }
            },
            &[
                StaticDef::simple(WALL, (TileFlags::IMPASSABLE | TileFlags::WALL).bits(), 20),
                StaticDef::simple(FLOOR, TileFlags::SURFACE.bits(), 0),
                StaticDef::simple(STAIR, (TileFlags::SURFACE | TileFlags::BRIDGE).bits(), 10),
                StaticDef::simple(
                    ROOF,
                    TileFlags::ROOF.bits() | TileFlags::IMPASSABLE.bits(),
                    0,
                ),
                StaticDef::simple(5, TileFlags::IMPASSABLE.bits(), 8), // a fence
            ],
            32,
        );
        let (staidx, statics) = statics.to_images();
        let images = FacetImages {
            facet: Facet::Felucca,
            width: map.width as u16,
            height: map.height as u16,
            map: map.to_image(),
            staidx,
            statics,
        };
        match ClientData::from_memory(&td, vec![images]) {
            Ok(data) => data,
            Err(err) => panic!("fixture must load: {err}"),
        }
    }

    fn step(d: &ClientData, from: Point3D, dir: Direction) -> StepOutcome {
        match d.resolve_step(Facet::Felucca, from, dir) {
            Ok(outcome) => outcome,
            Err(err) => panic!("step must resolve: {err}"),
        }
    }

    /// Its flags say nothing, as in a real `tiledata.mul`.
    #[test]
    fn void_is_no_ground_and_stops_nobody() -> Result<(), DataError> {
        for void in [0x0002, 0x01AE, 0x01B5, 0x01DB] {
            let mut map = MapGrid::flat(16, 16, GRASS, 0);
            for x in 5..=7 {
                map.set(x, 5, void, 0);
            }
            let mut statics = StaticsGrid::new(16, 16);
            statics.add(6, 5, FLOOR, -1); // a plank just under the void's height
            let d = data(&map, &statics);
            let (facet, from) = (Facet::Felucca, Point3D::new(4, 5, 0));
            assert_eq!(d.top_z(facet, 5, 5)?, None, "{void:#x}");
            assert_eq!(d.walk_height(facet, 5, 5, 0)?, None, "{void:#x}");
            assert!(step(&d, from, Direction::East).is_blocked(), "{void:#x}");
            assert_eq!(d.top_z(facet, 6, 5)?, Some(-1), "the plank holds");
            let onto = step(&d, Point3D::new(6, 4, 0), Direction::South);
            assert_eq!(onto.position(), Some(Point3D::new(6, 5, -1)));
        }
        Ok(())
    }

    #[test]
    fn column_major_lookup_reads_the_right_cells() -> Result<(), DataError> {
        let mut map = MapGrid::flat(16, 24, GRASS, 0);
        map.set(9, 17, GRASS, 33);
        let mut statics = StaticsGrid::new(16, 24);
        statics.add(9, 17, FLOOR, 40);
        let d = data(&map, &statics);
        assert_eq!(d.land(Facet::Felucca, 9, 17)?.z, 33);
        assert_eq!(d.land(Facet::Felucca, 17 % 16, 9)?.z, 0);
        assert_eq!(d.statics(Facet::Felucca, 9, 17)?.len(), 1);
        assert!(d.statics(Facet::Felucca, 9, 16)?.is_empty());
        assert!(matches!(
            d.land(Facet::Felucca, 16, 0),
            Err(DataError::OutOfBounds { .. })
        ));
        assert!(matches!(
            d.land(Facet::Trammel, 0, 0),
            Err(DataError::UnsupportedFacet { .. })
        ));
        // Second read is served from the block cache.
        d.land(Facet::Felucca, 9, 17)?;
        assert!(d.land_cache_stats(Facet::Felucca)?.hits >= 1);
        Ok(())
    }

    #[test]
    fn flat_steps_and_slopes() {
        let mut map = MapGrid::flat(16, 16, GRASS, 0);
        // A gentle ramp east of (4,4): each column one unit higher.
        for y in 0..16 {
            for x in 5..10 {
                map.set(x, y, GRASS, (x as i8 - 4) * 2);
            }
        }
        let d = data(&map, &StaticsGrid::new(16, 16));
        let start = Point3D::new(2, 2, 0);
        assert_eq!(
            step(&d, start, Direction::East).position(),
            Some(Point3D::new(3, 2, 0))
        );
        // Climb the ramp one tile at a time.
        let mut at = Point3D::new(4, 4, 0);
        for _ in 0..4 {
            let next = step(&d, at, Direction::East).position();
            let Some(next) = next else {
                panic!("ramp step from {at:?} must succeed");
            };
            assert!(next.z >= at.z && next.z - at.z <= 4, "{at:?} -> {next:?}");
            at = next;
        }
    }

    #[test]
    fn water_walls_and_cliffs_block() {
        let mut map = MapGrid::flat(16, 16, GRASS, 0);
        map.set(5, 4, WATER, 0);
        // A cliff: every row south of y = 4 is 30 units up.
        for y in 5..16 {
            for x in 0..16 {
                map.set(x, y, GRASS, 30);
            }
        }
        let mut statics = StaticsGrid::new(16, 16);
        statics.add(3, 4, WALL, 0);
        let d = data(&map, &statics);
        let at = Point3D::new(4, 4, 0);
        assert!(step(&d, at, Direction::East).is_blocked(), "water");
        assert!(step(&d, at, Direction::West).is_blocked(), "wall");
        assert!(step(&d, at, Direction::South).is_blocked(), "cliff");
        assert!(step(&d, at, Direction::North).is_stepped());
        // Leaving the map is a block, not an error.
        assert!(step(&d, Point3D::new(0, 0, 0), Direction::North).is_blocked());
    }

    #[test]
    fn stairs_are_climbed_from_their_base_and_need_headroom() -> Result<(), DataError> {
        let map = MapGrid::flat(16, 16, GRASS, 0);
        let mut statics = StaticsGrid::new(16, 16);
        statics.add(5, 4, STAIR, 0); // bridge: walk Z = 0 + 10/2 = 5
        statics.add(6, 4, FLOOR, 5);
        statics.add(4, 6, FLOOR, 0);
        statics.add(4, 6, ROOF, 10); // impassable, height 0 -> 16: no headroom at Z 0
        let d = data(&map, &statics);
        let up = step(&d, Point3D::new(4, 4, 0), Direction::East).position();
        assert_eq!(up, Some(Point3D::new(5, 4, 5)));
        let along = step(&d, Point3D::new(5, 4, 5), Direction::East).position();
        assert_eq!(along, Some(Point3D::new(6, 4, 5)));
        assert!(step(&d, Point3D::new(4, 5, 0), Direction::South).is_blocked());
        assert_eq!(d.top_z(Facet::Felucca, 6, 4)?, Some(5));
        assert_eq!(d.walk_height(Facet::Felucca, 5, 4, 4)?, Some(5));
        Ok(())
    }

    /// Of the surfaces within one step, the highest with headroom counts: a platform leaves none
    /// to the ground under it (Ilshenar's moongates stand on such ones).
    #[test]
    fn a_platform_one_step_above_the_ground_is_what_holds_a_mobile() -> Result<(), DataError> {
        let map = MapGrid::flat(16, 16, GRASS, 0);
        let mut statics = StaticsGrid::new(16, 16);
        statics.add(5, 4, FLOOR, 2);
        statics.add(6, 4, FLOOR, 2);
        statics.add(6, 4, ROOF, 12); // no headroom on the platform either
        let d = data(&map, &statics);
        for z in [0, 2, 4] {
            assert_eq!(d.walk_height(Facet::Felucca, 5, 4, z)?, Some(2), "from {z}");
        }
        assert_eq!(d.walk_height(Facet::Felucca, 5, 4, 5)?, None, "too high");
        assert_eq!(d.walk_height(Facet::Felucca, 6, 4, 2)?, None, "a roof");
        Ok(())
    }

    #[test]
    fn a_leap_crosses_water_and_low_walls_but_no_high_ones() -> Result<(), DataError> {
        const FENCE: u16 = 5;
        const ROCK: u16 = 0xE4;
        let mut map = MapGrid::flat(16, 16, GRASS, 0);
        map.set(5, 4, WATER, 0);
        map.set(7, 4, WATER, 0);
        for (x, y) in [(9, 10), (10, 10), (9, 11), (10, 11)] {
            map.set(x, y, ROCK, 30);
        }
        let mut statics = StaticsGrid::new(16, 16);
        statics.add(4, 5, FENCE, 0); // 8 high: over it
        statics.add(3, 4, WALL, 0); // 20 high: into it
        statics.add(4, 2, FLOOR, 2); // a platform one step up
        statics.add(4, 6, FLOOR, 3); // and one too high to land on, with no room under it
        statics.add(6, 5, WALL, 0);
        let d = data(&map, &statics);
        let from = Point3D::new(4, 4, 0);
        let lands = |x, y| d.resolve_leap(Facet::Felucca, from, x, y);
        assert_eq!(lands(6, 4)?, Some(Point3D::new(6, 4, 0)), "over water");
        assert_eq!(lands(4, 2)?, Some(Point3D::new(4, 2, 2)), "onto a step");
        assert_eq!(lands(4, 7)?, Some(Point3D::new(4, 7, 0)), "over a fence");
        assert_eq!(lands(4, 6)?, None, "too high");
        assert_eq!(lands(2, 4)?, None, "through a wall");
        assert_eq!(lands(7, 4)?, None, "into the water");
        assert_eq!(lands(16, 4)?, None, "off the map");
        // Rock: four tiles of high land, whose top is out of sight, then a floor to land on.
        assert_eq!(
            d.resolve_leap(Facet::Felucca, Point3D::new(9, 9, 0), 9, 12)?,
            None,
            "through high land"
        );
        // (5, 5) is open, but (6, 5) is walled: round its corner, no.
        let past = Point3D::new(5, 5, 0);
        assert_eq!(
            d.resolve_leap(Facet::Felucca, past, 7, 7)?,
            None,
            "a corner"
        );
        assert_eq!(
            d.resolve_leap(Facet::Felucca, past, 5, 7)?,
            Some(Point3D::new(5, 7, 0))
        );
        Ok(())
    }

    #[test]
    fn diagonals_never_cut_corners_and_slide_along_the_open_side() {
        let map = MapGrid::flat(16, 16, GRASS, 0);
        let mut statics = StaticsGrid::new(16, 16);
        // Moving Down (+1,+1) from (4,4): East neighbour (5,4) walled, South (4,5) open.
        statics.add(5, 4, WALL, 0);
        let d = data(&map, &statics);
        match step(&d, Point3D::new(4, 4, 0), Direction::Down) {
            StepOutcome::Stepped {
                position,
                direction,
            } => {
                assert_eq!(direction, Direction::South);
                assert_eq!(position, Point3D::new(4, 5, 0));
            }
            StepOutcome::Blocked => panic!("must slide south"),
        }
        // Both sides open: the diagonal is taken as requested.
        match step(&d, Point3D::new(8, 8, 0), Direction::Down) {
            StepOutcome::Stepped {
                direction,
                position,
            } => {
                assert_eq!(direction, Direction::Down);
                assert_eq!(position, Point3D::new(9, 9, 0));
            }
            StepOutcome::Blocked => panic!("open diagonal"),
        }
    }

    #[test]
    fn line_of_sight_is_symmetric_and_blocked_by_walls() -> Result<(), DataError> {
        let map = MapGrid::flat(64, 64, GRASS, 0);
        let mut statics = StaticsGrid::new(64, 64);
        statics.add(10, 5, WALL, 0);
        let d = data(&map, &statics);
        let a = Point3D::new(5, 5, 0);
        let b = Point3D::new(15, 5, 0);
        let c = Point3D::new(5, 15, 0);
        assert!(!d.mobiles_see(Facet::Felucca, a, b)?);
        assert!(!d.mobiles_see(Facet::Felucca, b, a)?);
        assert!(d.mobiles_see(Facet::Felucca, a, c)?);
        assert!(d.mobiles_see(Facet::Felucca, c, a)?);
        // Over the wall (height 20) from high enough.
        assert!(d.line_of_sight(Facet::Felucca, (5, 5, 40), (15, 5, 40))?);
        // Beyond 40 tiles there is never sight.
        assert!(!d.mobiles_see(Facet::Felucca, a, Point3D::new(46, 5, 0))?);
        Ok(())
    }

    /// Client data whose Felucca is streamed from a [`FractalTerrain`]; tiledata marks the
    /// generator's water wet and its trees and boulders impassable.
    fn generated(seed: u64) -> Result<(ClientData, crate::FractalTerrain), DataError> {
        let terrain = crate::FractalTerrain::new(seed, 256, 256)?;
        let config = terrain.config().clone();
        let blockers: Vec<StaticDef> = config
            .tree_ids
            .iter()
            .chain(&config.boulder_ids)
            .map(|&id| StaticDef::simple(id, TileFlags::IMPASSABLE.bits(), 20))
            .chain([StaticDef::simple(WALL, TileFlags::IMPASSABLE.bits(), 20)])
            .collect();
        let water = config.water_ids;
        let td = tiledata_image(
            TileDataLayout::Modern,
            move |id| {
                if water.contains(&id) {
                    ((TileFlags::WET | TileFlags::IMPASSABLE).bits(), 0, "water")
                } else {
                    (0, 0, "land")
                }
            },
            &blockers,
            0x1380,
        );
        let mut data = ClientData::from_memory(&td, Vec::new())?;
        data.mount(Facet::Felucca, Arc::new(terrain.clone()))?;
        Ok((data, terrain))
    }

    #[test]
    fn mobiles_walk_and_see_on_streamed_generated_terrain() -> Result<(), DataError> {
        let (d, terrain) = generated(0xA1)?;
        assert_eq!(d.dimensions(Facet::Felucca), Some((256, 256)));
        let water = terrain.config().water_ids;
        let is_water = |x: u16, y: u16| -> Result<bool, DataError> {
            Ok(water.contains(&d.land(Facet::Felucca, x, y)?.id))
        };

        // Water never lets a mobile in, from any shore.
        let mut shores = 0;
        for y in 1..255u16 {
            for x in 1..255u16 {
                if is_water(x, y)? || !is_water(x + 1, y)? {
                    continue;
                }
                let Some(z) = d.top_z(Facet::Felucca, x, y)? else {
                    continue;
                };
                shores += 1;
                let from = Point3D::new(x, y, z);
                assert!(step(&d, from, Direction::East).is_blocked(), "{from:?}");
            }
        }
        assert!(shores > 0, "the generated map has coastline");

        // A long deterministic wander over dry land: most steps succeed, none lands in water,
        // and every landing Z is the surface `walk_height` reports there.
        let start = (0..256u16)
            .flat_map(|y| (0..256u16).map(move |x| (x, y)))
            .find(|&(x, y)| {
                terrain.biome(terrain.height(u32::from(x), u32::from(y))) == crate::Biome::Grass
                    && d.statics(Facet::Felucca, x, y).is_ok_and(|s| s.is_empty())
            });
        let Some((x, y)) = start else {
            panic!("generated map has open grass");
        };
        let Some(z) = d.top_z(Facet::Felucca, x, y)? else {
            panic!("grass is standable");
        };
        let mut at = Point3D::new(x, y, z);
        let (mut stepped, mut lcg) = (0, 12345u32);
        for _ in 0..400 {
            lcg = lcg.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let direction = Direction::from_wire(((lcg >> 16) & 7) as u8).0;
            if let StepOutcome::Stepped { position, .. } = step(&d, at, direction) {
                assert!(!is_water(position.x, position.y)?, "{position:?}");
                assert_eq!(
                    d.walk_height(Facet::Felucca, position.x, position.y, position.z)?,
                    Some(position.z)
                );
                assert!(d.mobiles_see(Facet::Felucca, at, position)?);
                at = position;
                stepped += 1;
            }
        }
        assert!(stepped > 200, "only {stepped} of 400 steps succeeded");
        // Generated blocks are cached like file blocks.
        assert!(d.land_cache_stats(Facet::Felucca)?.hits > 0);
        Ok(())
    }

    #[test]
    fn overlay_edits_shadow_the_mounted_source_and_track_dirty_blocks() -> Result<(), DataError> {
        let (d, terrain) = generated(0xA1)?;
        // On land the shard grows it is the catalogue that says what art is, not the tiledata.
        const STONE_WALL: u16 = 0x0080;
        let base = terrain.land_cell(40, 41);
        let pos = BlockPos::of_tile(40, 41);

        // Flatten a 3x3 square and wall its east side.
        for y in 40..43 {
            for x in 40..43 {
                d.set_land(Facet::Felucca, x, y, LandCell { id: 3, z: 10 })?;
            }
        }
        let at = Point3D::new(41, 41, 10);
        assert!(step(&d, at, Direction::West).is_stepped());
        d.add_static(Facet::Felucca, 42, 41, STONE_WALL, 10, 0)?;
        assert!(step(&d, at, Direction::East).is_blocked());
        assert_eq!(d.dirty_blocks(Facet::Felucca)?, vec![pos]);
        assert_eq!(d.take_dirty_blocks(Facet::Felucca)?, vec![pos]);
        assert!(d.dirty_blocks(Facet::Felucca)?.is_empty());

        assert_eq!(
            d.remove_statics(Facet::Felucca, 42, 41, |t| t.id == STONE_WALL)?,
            1
        );
        assert!(step(&d, at, Direction::East).is_stepped());
        // The mounted source never changes; reverting shows it again.
        assert_eq!(terrain.land_cell(40, 41), base);
        assert!(d.revert_block(Facet::Felucca, pos)?);
        assert_eq!(d.land(Facet::Felucca, 40, 41)?, base);
        assert_eq!(d.dirty_blocks(Facet::Felucca)?, vec![pos]);

        // Whole-block replacement, with bounds checks.
        let mut flat = terrain.land_block(BlockPos::new(0, 0))?;
        flat.cells = [LandCell { id: 3, z: 0 }; 64];
        d.set_land_block(Facet::Felucca, BlockPos::new(0, 0), flat)?;
        assert_eq!(d.land(Facet::Felucca, 7, 7)?, LandCell { id: 3, z: 0 });
        d.set_static_block(Facet::Felucca, BlockPos::new(0, 0), Vec::new())?;
        assert!(d.statics(Facet::Felucca, 7, 7)?.is_empty());
        assert!(
            d.set_land_block(Facet::Felucca, BlockPos::new(32, 0), flat)
                .is_err()
        );
        assert!(matches!(
            d.set_land(Facet::Felucca, 256, 0, LandCell::ZERO),
            Err(DataError::OutOfBounds { .. })
        ));
        assert!(d.set_land(Facet::Trammel, 0, 0, LandCell::ZERO).is_err());
        Ok(())
    }
}
