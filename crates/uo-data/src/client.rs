//! [`ClientData`]: the facade that ties tiledata, land and statics together and answers the
//! terrain questions the shard asks (tile contents, walk Z, line of sight).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use uo_types::{Direction, Facet, Point3D};

use crate::blob::Blob;
use crate::cache::{CacheStats, LruCache};
use crate::error::DataError;
use crate::map::{LAND_BLOCK_BYTES, LAND_BLOCK_SIDE, LandBlock, LandCell, LandStore};
use crate::physics::{self, StepOutcome, WalkObject};
use crate::statics::{StaticTile, StaticsStore};
use crate::tiledata::TileData;
use crate::uop::{UopArchive, UopFile};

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

/// One loaded facet with its block caches.
#[derive(Debug)]
struct FacetData {
    facet: Facet,
    width: u16,
    height: u16,
    land: LandStore,
    statics: StaticsStore,
    land_cache: Mutex<LruCache<u32, Arc<LandBlock>>>,
    static_cache: Mutex<LruCache<u32, Arc<[StaticTile]>>>,
}

impl FacetData {
    fn new(facet: Facet, width: u16, height: u16, land: LandStore, statics: StaticsStore) -> Self {
        Self {
            facet,
            width,
            height,
            land,
            statics,
            land_cache: Mutex::new(LruCache::with_capacity(DEFAULT_BLOCK_CACHE_SIZE)),
            static_cache: Mutex::new(LruCache::with_capacity(DEFAULT_BLOCK_CACHE_SIZE)),
        }
    }

    fn block_height(&self) -> u32 {
        u32::from(self.height) / LAND_BLOCK_SIDE
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        (0..i32::from(self.width)).contains(&x) && (0..i32::from(self.height)).contains(&y)
    }

    fn check(&self, x: u16, y: u16) -> Result<u32, DataError> {
        if x >= self.width || y >= self.height {
            return Err(DataError::OutOfBounds {
                facet: self.facet,
                x,
                y,
            });
        }
        Ok(LandBlock::block_index(x, y, self.block_height()))
    }

    fn land(&self, x: u16, y: u16) -> Result<LandCell, DataError> {
        let index = self.check(x, y)?;
        let cached = lock(&self.land_cache)?.get(&index).cloned();
        let block = match cached {
            Some(block) => block,
            None => {
                let mut raw = [0u8; LAND_BLOCK_BYTES];
                self.land.read_block(index, &mut raw)?;
                let block = Arc::new(LandBlock::parse(&raw)?);
                lock(&self.land_cache)?.insert(index, Arc::clone(&block));
                block
            }
        };
        block
            .get(LandBlock::cell_index(x, y))
            .ok_or_else(|| DataError::Malformed {
                what: format!("land block {index} has no cell for ({x}, {y})"),
            })
    }

    fn statics(&self, x: u16, y: u16) -> Result<Vec<StaticTile>, DataError> {
        let index = self.check(x, y)?;
        let cached = lock(&self.static_cache)?.get(&index).cloned();
        let block = match cached {
            Some(block) => block,
            None => {
                let block = self.statics.read_block(index)?;
                lock(&self.static_cache)?.insert(index, Arc::clone(&block));
                block
            }
        };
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
#[derive(Debug)]
pub struct ClientData {
    tiledata: TileData,
    facets: [Option<FacetData>; FACET_SLOTS],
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
        let mut slots: [Option<FacetData>; FACET_SLOTS] = Default::default();
        for &facet in facets {
            slots[usize::from(facet.id())] = Some(open_facet(dir, facet)?);
        }
        Ok(Self {
            tiledata,
            facets: slots,
        })
    }

    /// Builds client data from in-memory images (tests and tools).
    ///
    /// # Errors
    /// An image is malformed or too short for its declared size.
    pub fn from_memory(tiledata: &[u8], facets: Vec<FacetImages>) -> Result<Self, DataError> {
        let tiledata = TileData::parse(tiledata)?;
        let mut slots: [Option<FacetData>; FACET_SLOTS] = Default::default();
        for images in facets {
            let blocks = block_count(images.width, images.height);
            let land = LandStore::mul(Blob::memory(images.map), blocks)?;
            let statics = StaticsStore::open(
                Blob::memory(images.staidx),
                Blob::memory(images.statics),
                blocks,
            )?;
            slots[usize::from(images.facet.id())] = Some(FacetData::new(
                images.facet,
                images.width,
                images.height,
                land,
                statics,
            ));
        }
        Ok(Self {
            tiledata,
            facets: slots,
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

    fn facet(&self, facet: Facet) -> Result<&FacetData, DataError> {
        self.facets[usize::from(facet.id())]
            .as_ref()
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

    /// Movement description of one tile: its land first, then every static on it.
    fn walk_objects(&self, data: &FacetData, x: u16, y: u16) -> Result<Vec<WalkObject>, DataError> {
        let land = data.land(x, y)?;
        let corner = |cx: i32, cy: i32| -> Result<i32, DataError> {
            if data.contains(cx, cy) {
                Ok(i32::from(data.land(cx as u16, cy as u16)?.z))
            } else {
                Ok(i32::from(land.z))
            }
        };
        let (xi, yi) = (i32::from(x), i32::from(y));
        let corners = [
            i32::from(land.z),
            corner(xi + 1, yi)?,
            corner(xi + 1, yi + 1)?,
            corner(xi, yi + 1)?,
        ];
        let land_walkable = self.tiledata.land(land.id).is_none_or(|info| {
            !info
                .flags
                .intersects(crate::TileFlags::IMPASSABLE | crate::TileFlags::WET)
        });
        let mut objects = vec![WalkObject::land(corners, land_walkable)];
        for tile in data.statics(x, y)? {
            let (height, flags) = self
                .tiledata
                .static_tile(tile.id)
                .map_or((0, crate::TileFlags::NONE), |info| {
                    (i32::from(info.height), info.flags)
                });
            objects.push(WalkObject::static_tile(i32::from(tile.z), height, flags));
        }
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

    /// Highest surface with headroom on tile `(x, y)`, or `None` when nothing is standable.
    ///
    /// # Errors
    /// Unknown facet, out-of-bounds coordinate, or malformed data.
    pub fn top_z(&self, facet: Facet, x: u16, y: u16) -> Result<Option<i8>, DataError> {
        let data = self.facet(facet)?;
        let objects = self.walk_objects(data, x, y)?;
        Ok(physics::top_z(&objects).map(|z| z as i8))
    }

    /// Surface a mobile at `z` lands on at tile `(x, y)` (within one step of `z`, with
    /// headroom), or `None`.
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

    /// Whether the sight point `(x, y, z)` is blocked by land above it or by a sight-blocking
    /// static whose height spans `z`.
    pub(crate) fn sight_blocked_at(
        &self,
        facet: Facet,
        x: u16,
        y: u16,
        z: i32,
    ) -> Result<bool, DataError> {
        let data = self.facet(facet)?;
        if z < i32::from(data.land(x, y)?.z) {
            return Ok(true);
        }
        for tile in data.statics(x, y)? {
            let Some(info) = self.tiledata.static_tile(tile.id) else {
                continue;
            };
            if !info.flags.blocks_sight() {
                continue;
            }
            let (mut base, mut height) = (i32::from(tile.z), i32::from(info.height));
            if height == 0 {
                base -= 1;
                height = 1;
            }
            if (base..base + height).contains(&z) {
                return Ok(true);
            }
        }
        Ok(false)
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
    Ok(FacetData::new(facet, width, height, land, statics))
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
        let map = MapGrid::flat(32, 32, GRASS, 0);
        let mut statics = StaticsGrid::new(32, 32);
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
        // Beyond 20 tiles there is never sight.
        assert!(!d.mobiles_see(Facet::Felucca, a, Point3D::new(26, 5, 0))?);
        Ok(())
    }
}
