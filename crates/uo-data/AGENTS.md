# AGENTS.md — `uo-data`

- **Pure readers, no simulation**: reads UO client data and answers terrain questions (tile contents, walk Z, line of sight). Holds no world state. MUST NOT depend on `tokio`, `flecs_ecs`, `uo-ecsr`, `uo-net` or `uo-world` (only `uo-types`; enforced by `boundary-guard`).
- **Entry point**: `ClientData::open(dir, facets)`; tests use `ClientData::from_memory` with `testdata.rs` builders that write the real byte layouts.
- **Column-major blocks**: 8×8 blocks indexed `(x / 8) * (height / 8) + (y / 8)`; cells inside a block are `(y % 8) * 8 + (x % 8)`. Never row-major (the `bevy-shard` bug).
- **Map block = 196 bytes**: 4-byte header + 64 × `(u16 id, i8 z)`. Never read 192.
- **UOP before MUL**: `map{N}LegacyMUL.uop` wins over `map{N}.mul`; chunk `i` is `build/map{n}legacymul/{i:08}.dat`, located by `hash_little2`, stored or zlib.
- **Tiledata layout from file size**: 32-bit flags (pre-7.0.9.0) vs 64-bit; ambiguous or unknown sizes are errors, never guesses.
- **Walk rules (UOnyx parity, `physics.rs`)**: step height 2, mobile height 16, land Z from 4 corners `[NW, NE, SE, SW]`, bridges/stairs count half height, impassable zero-height statics count 16. Diagonals land only when both orthogonal neighbours are open, else slide to the open side (`StepOutcome::Stepped { direction }`). Integer halving truncates like the C original.
- **LOS rules (`los.rs`)**: symmetric 3D Bresenham (start = smaller `y`, then `z`), endpoints never block, ≤ 20 tiles per axis, mobiles look from `z + 16`, blockers per `TileFlags::blocks_sight` plus land above the ray.
- **Caching**: land/static blocks live in bounded per-facet LRU caches; cache mutexes are never held during I/O.
- **Real data**: `tests/real_assets.rs` runs only when `UO_DATA_DIR` is set; it MUST NEVER write there.
