# RFC-0009: Terrain Cells, Biomes, Marks and Tile Projection

- **Status:** Accepted (2026-12-22)
- **Amended by:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1 (cells are 8×8 on Rafdonia), [RFC-0068](0068-the-carta-map-format.md) §1 and §8 (what walk and sight read; the packet to the client)
- **Owner:** `uo-ecsr` (cell, biome and mark entities), `uo-world` (cadence, projection, streaming), `uo-data` (layers, writers), `uo-protocol` (UltimaLive `0x3F`)
- **Depends on:** RFC-0001 (ECSR), RFC-0004 (projection boundary), RFC-0006 (A1, B1, B2, B3), RFC-0008 (op-log), RFC-0010 (client fork, authoring tools)

## Context

The land itself changes in this shard: seasons and climate move continuously everywhere, biomes grow, shrink, merge and split (desertification, flooding, reforestation), and actors leave deeds on the ground (a burned field, salted soil, a dug trench). Constraints:

1. **Clients draw terrain from local files, in 8×8-tile blocks.** A change is invisible until it is sent.
2. **Live block streaming exists.** ClassicUO implements UltimaLive `0x3F`: the client reports Fletcher-16 CRCs of the 5×5 blocks around the player, and the server pushes the blocks that differ. Upstream maintains it (#1917 chunk-reload fix, `0x10` server map definitions). Navrey, the base of our client soft fork, has the reload fix. Our fork can go beyond it (§8).
3. **Tiles cannot be simulation entities.** Felucca has ≈ 29 M tiles. One entity or `(AtTile, tile)` pair per tile explodes Flecs tables.
4. **Initial state is seeded.** Every cell's starting state is a pure function of the facet seed, as for the `uo-data` generators.

`uo-data` already provides `TerrainSource` (pure, block-granular), the copy-on-write `TerrainOverlay` with dirty blocks, and deterministic MUL / UOP writers.

## Decision

### 1. Layers

> Amended by [RFC-0068](0068-the-carta-map-format.md) §2: walk and line of sight read matter, which a carta holds or `data/matter/` gives for the art, and not the look.

| Layer | What | Lives in | Op-log |
| :--- | :--- | :--- | :--- |
| **Base** | Seeded generator or files | `uo-data` `TerrainSource` | no (seed) |
| **Authored** | Designer edits (CentrED#, RFC-0010) | `uo-data` authored overlay | yes (facts) |
| **Cell** | 8×8- or 16×16-tile patch with material state (§3) | `uo-ecsr` entity | derived; transitions as facts (§6) |
| **Biome** | Actant entity grouping cells | `uo-ecsr` entity | yes (facts) |
| **Mark** | A deed's footprint on the ground (burn, salt, trench) | `uo-ecsr` entity | yes (facts) |
| **Tiles** | What the client draws | `uo-data` projection overlay | no: derived |

The simulation reads and writes cells, biomes and marks. Tiles are a projection (RFC-0004). No rule reads a tile ID to decide an outcome. Walk Z and line of sight read the projected terrain, as today.

### 2. Looks come from projection, simulation detail from cells and marks

Smaller cells do **not** make terrain look more natural. The look is decided per tile by the projection:

- Cell fields are interpolated to every tile (bilinear across the four nearest cells).
- The result is thresholded with deterministic per-tile noise, a pure hash of `(seed, x, y)` as in `procgen.rs`.
- Transition tiles are chosen by neighbourhood (UO's land transition sets, plus custom art authored in UOFiddler, RFC-0010).

The same projection over 8×8 or 16×16 cells produces equally organic borders. What cell size changes is the **simulation resolution**: how small a distinct climatic place can be.

Small, sharp-edged features come from **marks**, not from smaller cells. A deed creates a mark entity with a tile-exact footprint (a mask within one or a few cells), a kind and an intensity. Marks:

- feed their cell's fields (salt lowers fertility, fire dries the soil);
- decay through material rules;
- are composited over the interpolated cells by the projection.

They are sparse, existing only where something happened, so fine detail costs nothing where nothing happened.

### 3. Cell size: 8×8 or 16×16, chosen by benchmark

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1: Rafdonia (2400×2400) has cells of 8×8, 90,000 of them in about 11 MB, which RFC-0033 judges comfortable within the 50 ms tick. The table below was sized on Felucca.

`CELL_TILES` is one constant, a multiple of 8, so cells always align to blocks.

| Cell size | Felucca cells | Cells per tick (every 1 200 ticks = 60 s) | Memory at ~128 B/cell¹ | Blocks per cell change |
| :--- | ---: | ---: | ---: | ---: |
| 8×8 | 458 752 | ~380 | ~59 MB | 1 |
| 16×16 | 114 688 | ~96 | ~15 MB | 4 |
| 32×32 | 28 672 | ~24 | ~4 MB | 16 |

¹ Estimates. Per-cell update cost is unknown until a real rule exists.

- **At a 60 s cadence, per-tick work is small at either size**, so the choice is mostly memory and simulation resolution. Phase 2 benchmarks the real cell rule on a full Felucca. **8×8 is preferred** (finer climate areas, one block per change) if all facets at 8×8 stay under 10% of the 50 ms tick budget and memory is acceptable. Otherwise use 16×16.
- 32×32 is rejected: one change dirties 16 blocks, wider than the client's 5×5 query window.
- Tokuno (1448 tiles) is not a multiple of 16: its last row and column of cells cover one block.

### 4. Cells always update (no dormancy), slowly

Seasons, climate and remote deeds act everywhere, and biomes (actants) must observe and act on unseen land. Climate is slow, so the cell cadence is slow too:

- **Every cell updates every 1 200 ticks (60 s) by default**, whether or not a player is near. The cadence is a config value (`cell_period_ticks`); slower worlds may use several minutes.
- **Updates are staggered:** cell *i* updates on ticks where `tick % period == hash(CellPos_i) % period`, so the work is even across ticks.
- **Fast phenomena are not cell updates.** Fire spreading, a flood front or a spell scorching the ground run as **marks** with their own fast rules (seconds), local to where they happen. They write into cell fields, and the slow cell update integrates the result. The cell cadence is the climate clock, not the action clock.
- Seasons and climate are pure functions of tick and facet seed (a forcing curve), so they need no log entries. Climate *events* (a drought declared by an actant, a ritual) are commands.
- Biome-level checks (merge, split, connectivity) run every 12 000 ticks (10 min), staggered by biome.

### 5. Biomes are actants, not polygons

- A biome is an entity with its own state (climate tolerances, name, history), linked by `(InBiome, biome)` (`Exclusive`). Its extent is whichever cells point to it.
- Transitions are material rules (pillar B1): thresholds on cell fields, authored as data. For example, moisture below a tolerance for N updates moves a cell from Grassland to Desert.
- **Merge:** retarget cells. **Split:** a connectivity check creates a new biome entity for a detached component.

### 6. Op-log volume: continuous fields are derived

Logging every cell step would still write ~1 900 facts/s on Felucca at 16×16 and a 60 s cadence (~7 600/s at 8×8): over a billion rows per week, too much for one week of history (RFC-0008 B3). Therefore:

- **Continuous cell fields are derived state:** a pure function of the previous cell layer, tick, facet seed, marks and logged inputs. They are not logged per step.
- **Discrete changes are facts:** biome transitions, marks created or removed, authored edits, and climate commands. These are what history, rewind UI and causality (B5) need.
- **Cell-layer checkpoints:** every 12 000 ticks (10 min, i.e. every 10 cell steps), the cell layer (~16 B per cell: ≈ 1.8 MB at 16×16, ≈ 7.3 MB at 8×8, before compression) is written with the build id. Re-simulating from a checkpoint is at most 10 steps per cell. Recovery and rewind load the nearest cell checkpoint and re-run the cell rule up to the target tick.
- **Build changes:** if the running build differs from the checkpoint's build, re-simulation would diverge from what players saw. Rewind then snaps to checkpoint granularity, and a clean shutdown always writes a checkpoint. This is the one place where RFC-0008 facts are not the full state, and it is bounded to cell fields.

### 7. Tile projection

- `project_block(base + authored block, nearby cells, marks, biomes, seed) -> (LandBlock, statics)` is pure, receives plain values (no Flecs access), and writes through the projection overlay, which marks blocks dirty.
- It only runs for blocks whose cells or marks changed in their last update.
- Authored tiles carry their own material (a road is `Cobble`), so rules decide whether climate can affect them (grass may overgrow a dirt road, not a paved one).

### 8. Delivery to clients

> Amended by [RFC-0068](0068-the-carta-map-format.md) §7: the client asks by hash for the leaves the shard announced. Not built yet (its step 5); until then `0x3F` below is what runs.

1. **UltimaLive `0x3F` (all ClassicUO-based clients):** block query, CRC compare against cached CRCs of projected blocks (invalidated by the dirty set), push mismatched blocks. Its command `0x01` advertises the sizes of generated facets, and `0xBF 0x4E5D` the land they start from ([RFC-0017](0017-shard-client.md) §3, bit 1).
2. **Client-fork field streaming (extension, RFC-0010):** instead of the projected blocks (≈ 200 B or more each, with statics), send the changed cell's fields (tens of bytes), and let the client fork run the same `project_block`, shipped as a Rust library it loads natively, so both sides compute identical tiles. The server stays authoritative for walk and LOS and still answers `0x3F` CRC checks, so any divergence self-heals.
3. **Item fallback (any client):** vegetation and rocks as world items in AOI.
4. **Offline:** `export_facet` writes base + authored + projection to MUL / UOP for installs and patches.

Clients without (1)–(4) see the base map. Gameplay stays correct because walk and LOS are server-authoritative.

## Invariants

1. Rules read cell, biome and mark state, never projected tile IDs.
2. `project_block` and the cell rule are pure, integer or fixed-point, and bit-deterministic (golden checksum tests).
3. Discrete terrain changes emit op-log facts. Continuous cell fields are re-derivable from the latest cell checkpoint + logged inputs on the same build.
4. `CELL_TILES` is a multiple of 8.
5. `0x3F` and field-streaming replies are untrusted: bounds-checked before use (RFC-0002).

## Alternatives rejected

- **Tile entities or `(AtTile, tile)` pairs:** tens of millions of entities.
- **Dormant cells with catch-up on observation:** breaks neighbour diffusion (a front cannot cross unobserved land) and hides land from biome actants.
- **A fast (5 s) cell cadence:** 12× the work for climate that moves over minutes and days. Fast effects belong to marks.
- **Logging every cell step:** over a billion rows per week even at a 60 s cadence.
- **Biomes as fixed polygons:** they cannot move, merge or be contested (B2).
- **Smaller cells for looks:** the projection already gives per-tile detail; marks give sharp local detail.

## Rollout

1. `0x3F` codec (block query, terrain, statics, map definitions), CRC cache, fuzz tests. Done for whole maps: the codec (`uo-protocol`'s `live_map.rs`), the hash of a block (`uo-data`'s `live.rs`), and the shard that asks and sends (`uo-world`'s `live_map.rs`), which asks again on a map whose land changed (`LiveLand::forget_map`; the Labyrinth's first floor, each cycle). Nothing changes a single block yet: that comes with the marks.
2. Cells, biomes and marks, seeded initial state, staggered 60 s cadence, a first rule (moisture → desert), benchmark at 8×8 and 16×16.
3. `project_block` with interpolation, noise and marks, golden tests. Cell checkpoints.
4. End to end in our client fork via `0x3F`. Then the field-streaming extension.

## Open questions

- Per-cell memory and update cost (measure in Phase 2).
- Whether CrossUO implements `0x3F` (unverified).
- Fixed-point formats per field (8.8 or 16.16) and the forcing curves for seasons.
