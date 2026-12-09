# AGENTS.md — `uo-data`

- **Terrain data, no simulation**: reads, generates, patches and writes UO terrain and answers terrain questions (tile contents, walk Z, line of sight). Holds no world state. Synchronous. MUST NOT depend on `tokio`, `flecs_ecs`, `uo-ecsr`, `uo-net` or `uo-world` (only `uo-types`; enforced by `boundary-guard`).
- **Entry point**: `ClientData::open(dir, facets)`; tests use `ClientData::from_memory` with `testdata.rs` builders that write the real byte layouts.
- **Column-major blocks**: 8×8 blocks indexed `(x / 8) * (height / 8) + (y / 8)` (`BlockPos::index`; `BlockPos` orders `x` first = file order); cells inside a block are `(y % 8) * 8 + (x % 8)`. Never row-major (the `bevy-shard` bug).
- **Map block = 196 bytes**: 4-byte header + 64 × `(u16 id, i8 z)`. Never read 192. `LandBlock::header` is preserved verbatim on write.
- **UOP before MUL**: `map{N}LegacyMUL.uop` wins over `map{N}.mul`; chunk `i` is `build/map{n}legacymul/{i:08}.dat`, located by `hash_little2`, stored or zlib.
- **Tiledata layout from file size**: 32-bit flags (pre-7.0.9.0) vs 64-bit; ambiguous or unknown sizes are errors, never guesses.
- **Walk rules (UOnyx parity, `physics.rs`)**: step height 2, mobile height 16, land Z from 4 corners `[NW, NE, SE, SW]`, bridges/stairs count half height, impassable zero-height statics count 16. Diagonals land only when both orthogonal neighbours are open, else slide to the open side (`StepOutcome::Stepped { direction }`). Integer halving truncates like the C original.
- **LOS rules (`los.rs`)**: symmetric 3D Bresenham (start = smaller `y`, then `z`), endpoints never block, ≤ 20 tiles per axis, mobiles look from `z + 16`, blockers per `TileFlags::blocks_sight` plus land above the ray.
- **Caching**: base land/static blocks live in bounded per-facet LRU caches; cache and overlay locks are never held during I/O or generation (fetch the base block first, then lock).
- **Real data**: `tests/real_assets.rs` runs only when `UO_DATA_DIR` is set; it MUST NEVER write there.

## Procedural terrain (RFC-0006 pillar A1)

- **One seam (`terrain.rs`)**: every facet is an `Arc<dyn TerrainSource>` (block-granular `land_block` / `static_block` by `BlockPos`, plus `dimensions`). Files are `FileTerrain`; generators implement the same trait and are mounted with `ClientData::mount(facet, source)`. Never bypass the seam or special-case generated facets in `ClientData`; walk/LOS/tile queries MUST NOT know where a block came from.
- **Sources are pure**: the same `BlockPos` always yields the same block, in any request order (caches may evict and refetch). Statics carry block-local `x`/`y` in `0..8`. Dimensions are non-zero multiples of 8.
- **Generators are bit-deterministic across platforms**: integer / fixed-point math only (no `f32`/`f64`, no `rand`, no `HashMap` iteration order, no time or thread input). Randomness is a pure hash of `(seed, salt, x, y)` (`procgen.rs`, SplitMix64). `golden_checksum_pins_cross_platform_output` pins `FractalTerrain`; change it only on a deliberate generator change.
- **Overlay = copy-on-write edits (`overlay.rs`)**: runtime edits go to a `TerrainOverlay` that shadows the base (first edit copies the base block); the base source is never mutated. Every edit and `revert` marks its block dirty; `take_dirty` drains the set. `ClientData` keeps one overlay per facet (`set_land`, `add_static`, `remove_statics`, `set_*_block`, `revert_block`, `take_dirty_blocks`) checked before the cache; `mount` resets it.
- **Offline writers (`writer.rs`)**: `write_map_mul`, `write_statics_mul`, `write_map_uop` and `export_facet` serialise any `TerrainSource` (`ClientData::terrain(facet)` = base + overlay) column-major and byte-deterministically. Empty static blocks are `lookup = 0xFFFFFFFF, length = 0, extra = 0`. UOP output: 512-byte `MYP\0` v5 header, stored chunks of 4096 blocks (`0xC4000` bytes), tables of ≤ 1000 entries each followed by its chunks, `hash_little2` names, Adler-32 per entry.
- **Exports MUST match `Facet::dimensions`** to be readable by `ClientData::open` and ClassicUO (both size a facet by its id).
- **Tests write only under `std::env::temp_dir()`** and clean up; prefer in-memory `Vec<u8>` writers + `from_memory`.
