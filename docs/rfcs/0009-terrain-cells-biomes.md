# RFC-0009: Terrain Cells, Biomes and Tile Projection

- **Status:** Proposed
- **Owner:** `uo-ecsr` (cell and biome entities), `uo-world` (cadence, projection, streaming), `uo-data` (overlay, writers), `uo-protocol` (UltimaLive `0x3F`)
- **Depends on:** RFC-0001 (ECSR), RFC-0004 (projection boundary), RFC-0006 (A1, B1, B2, B3), RFC-0008 (op-log)

## Context

Most systems in this shard change the land itself: desertification, flooding, burning, farming, erosion. Biomes must grow, shrink, merge and split. Three facts constrain the design:

1. **The client draws terrain from local files.** ClassicUO renders land and statics from its own `map*` / `statics*` files, in 8×8-tile blocks. A server change is invisible unless it is sent to the client.
2. **Live block streaming exists.** ClassicUO implements the UltimaLive `0x3F` protocol: the client reports Fletcher-16 CRCs of the 5×5 blocks around the player (`0xFF` block query), and the server pushes the land and statics of each block whose CRC differs. Upstream keeps this working (chunk-reload fix #1917, June 2026; server-sent map definitions, sub-command `0x10`). Navrey already has the reload fix.
3. **Tiles cannot be simulation entities.** Felucca alone has 7168 × 4096 ≈ 29 M tiles. One entity per tile, or a `(AtTile, tile)` pair, would explode Flecs tables and memory.

`uo-data` already gives the seams: `TerrainSource` (pure, block-granular), a copy-on-write `TerrainOverlay` with dirty-block tracking, and deterministic MUL / UOP writers.

## Decision

### 1. Three layers, one direction of truth

| Layer | What it is | Lives in | Logged in op-log |
| :--- | :--- | :--- | :--- |
| **Cell** | A 16×16-tile patch of ground with material state | `uo-ecsr` entity | yes (facts) |
| **Biome** | An actant entity grouping cells | `uo-ecsr` entity | yes (facts) |
| **Tiles** | Land and statics the client draws | `uo-data` `TerrainOverlay` | no: derived from cells |

The simulation reads and writes cells. Tiles are a **projection** of cells (RFC-0004), recomputed whenever a cell changes. Nothing in the simulation reads a tile ID to decide an outcome. Walk Z and line of sight read the projected terrain, as today.

### 2. Cell size: 16×16 tiles (2×2 UO blocks)

| Cell size | Felucca cells | Memory at ~128 B/cell¹ | Blocks dirtied per cell change |
| :--- | ---: | ---: | ---: |
| 8×8 | 458 752 | ~59 MB | 1 |
| **16×16** | **114 688** | **~15 MB** | **4** |
| 32×32 | 28 672 | ~4 MB | 16 |

¹ Order-of-magnitude estimate (entity record plus four or five small components). Measure before Phase 2 ships.

- **16×16 cells quarter the simulation cost of 8×8** (entities, per-tick work, diffusion neighbour reads, facts). The block traffic per change stays bounded: 4 blocks, inside the client's 5×5 query window.
- **Cells align to blocks.** A cell is exactly 2×2 UO blocks, so projection and streaming stay block-granular. Cell size is a single constant (`CELL_TILES`, a multiple of 8). Tokuno (1448 tiles) is not a multiple of 16: its last row and column of cells are clipped to one block.
- **Coarse simulation, fine borders.** Desertification at 16-tile resolution would look like a staircase. The projection therefore interpolates cell values to each tile (bilinear across the four nearest cells) and thresholds them with deterministic noise, a pure hash of `(seed, x, y)` as in `procgen.rs`. The front looks organic, while the simulation stays coarse.

### 3. Cell state

- Components hold material fields as fixed-point integers: moisture, fertility, temperature, vegetation cover, and soil kind. They are fixed-point because projection and replay must be bit-deterministic (same rule as `uo-data` generators).
- Biome membership is `(InBiome, biome)`, **`Exclusive`**: one biome per cell. Biomes are few (tens to hundreds), so the fragmenting pair stays cheap. Facet membership reuses `InFacet`.
- Cell coordinates are a component, `CellPos { facet, cx, cy }`, plus a `BTreeMap<CellPos, Serial>` index in `EcsrWorld`. They are never a relation target.

### 4. Biomes are actants, not polygons

- A biome is an entity with its own state (climate targets, name, history), linked to its cells by `InBiome`. Its extent is whichever cells point to it.
- **Desertification:** a cell's moisture falls below its biome's tolerance, and a transition rule moves it with `InBiome → Desert`. The border moves cell by cell.
- **Merge and split:** biomes merge by retargeting cells. A split is a connectivity check over a biome's cells (run on the slow cadence) that creates a new biome entity for a detached component.
- Transition rules are material rules (pillar B1): thresholds on cell fields, authored as data, never `if grassland then desert` branches.

### 5. Cadence and dormancy

- Cells update on a slow cadence, every 100 ticks (5 s) by default, in a fixed order (by `CellPos`). Biome-level checks run every 1200 ticks (60 s).
- **Dormant cells do not tick.** Each cell stores `last_tick`. A cell outside every player's AOI (plus one cell margin) is skipped. When it becomes observed, it is fast-forwarded with a closed-form or step-bounded catch-up from `last_tick`.
- **Untouched cells cost nothing to store.** A cell's initial state is a pure function of the facet seed. Facts are written only for cells that diverge, so the op-log stays proportional to change, not to map size.

### 6. Tile projection

- `project_block(base_block, cells around it, biomes, seed) -> (LandBlock, statics)` is a pure function in `uo-world`, with no Flecs access: it receives plain values. It writes through `ClientData::set_land_block` / `set_static_block`, so the overlay marks the block dirty.
- Projection runs only for blocks whose cells changed since the last projection. Unchanged blocks keep the base data and have no overlay entry.

### 7. Delivery to clients

1. **Live, preferred:** UltimaLive `0x3F`. On each player block change the server sends a block query, compares the returned CRCs with the CRCs of the projected blocks (cached per block and invalidated by the overlay's dirty set), and pushes the land and statics of mismatched blocks. Server-sent map definitions (`0x10`) advertise facet sizes, which enables generated facets of any size (pillar A1).
2. **Live, any client:** vegetation, rocks and other movable-looking statics can be sent as ordinary world items. This is useful for clients without UltimaLive, but it costs AOI packets, so it is only a fallback.
3. **Offline:** `export_facet` writes MUL / UOP files of base plus overlay, for client patch distribution or fresh installs.

Clients that support neither (1) nor (3) see the base map. This is a degraded mode and must not break gameplay, because walk and LOS are always server-authoritative.

## Invariants

1. Simulation code never reads projected tile IDs to decide outcomes; it reads cell fields.
2. `project_block` is pure and bit-deterministic (golden checksum test, as for `FractalTerrain`).
3. Every cell or biome mutation goes through `EcsrWorld` and emits op-log facts (RFC-0008). Projection output is derived and is never logged.
4. `CELL_TILES` is a multiple of 8; a cell never straddles a block.
5. UltimaLive replies are untrusted input: block indices, map ids and lengths are bounds-checked before use (RFC-0002 wire safety).

## Alternatives rejected

- **Tile entities or `(AtTile, tile)` pairs:** tens of millions of entities or tables. Rejected.
- **8×8 cells:** 4× the simulation cost for a resolution the interpolated projection already provides.
- **32×32 or larger cells:** cheaper, but each change dirties 16 blocks (wider than the 5×5 query window), and gradients such as a river bank are too coarse even with interpolation.
- **Biomes as fixed regions or polygons:** they cannot move, merge or be fought over, which violates pillar B2.
- **Ground changes only through offline patches:** every desertification step would need a client restart. UltimaLive exists and is maintained.

## Rollout

1. `0x3F` codec in `uo-protocol` (block query, terrain, statics, map definitions) with fuzz and round-trip tests, and a CRC cache over `TerrainOverlay`.
2. Cell and biome components, `CellPos` index, generator-derived initial state, and facts.
3. `project_block` with interpolation and noise, plus golden tests.
4. Cadence, dormancy and catch-up, plus a first material rule (moisture → desert transition) end to end, verified in Navrey.

## Open questions

- Exact per-entity memory with the chosen components (measure; the table above is an estimate).
- Whether CrossUO implements `0x3F`. Unverified. If it does not, CrossUO users get the item fallback.
- Catch-up model for long dormancy: closed form per field, or bounded re-simulation of N coarse steps.
