# RFC-0035: The Spatial Grid's Cells Are 16×16 Tiles

- **Status:** Accepted (2026-12-19; in effect since 2026-12-09, #4)
- **Amends:** [RFC-0005](0005-pol-lessons-for-rhizomatic-ecsr.md) §4.3 (the grid's cells are 16×16 tiles, not POL's 64×64)
- **Owner:** `uo-ecsr` (`spatial.rs`, `CELL_SIZE`)
- **Depends on:** RFC-0005 §4 (the grid), RFC-0033 §1, §2 and §4.2 (dense facets, the portal crowd, observers)

## Context

RFC-0005 §4.3 adopted POL's `64×64` cells (`WGRID_SHIFT = 6`) for the spatial grid. The grid landed the same day in #4 with `16×16` cells (`CELL_SIZE`), taken from the metis `ecsr-spatial` work. No RFC recorded the change, nothing measured one size against the other, and the systems map listed the cell size as open.

These cells are not RFC-0009's terrain cells, which RFC-0033 §1 makes 8×8. The grid is a sparse index of where positioned entities are; a terrain cell is a dense patch of material state.

## Decision

The grid's cells are 16×16 tiles, keyed by `(facet, cx, cy)`.

A range query probes every cell that overlaps its square (one `BTreeMap` lookup each) and tests the distance of every entity in them, so big cells mean few probes and many wasted tests, small cells the reverse. The shard asks for ranges 0 (a single tile, nine callers), 2 (`ANKH_RANGE`), 4 (`FLEE_RANGE`), 8 (`AGGRO_RANGE`), 10 to 14 (pets, guards, minds), 18 (view and speech, on every step) and 24 (`WAKE_RANGE`); RFC-0017's shard client raises the view to 24 to 32. On average over where the center falls:

| Range | 8×8 | **16×16** | 32×32 | 64×64 |
| :--- | :--- | :--- | :--- | :--- |
| 0 | 1 cell, 64 tiles scanned | **1 cell, 256 tiles** | 1 cell, 1 024 tiles | 1 cell, 4 096 tiles |
| 4 | 4.0 cells, 3.2× the square | **2.2 cells, 7.1×** | 1.6 cells, 19.8× | 1.3 cells, 64× |
| 8 | 9.0 cells, 2.0× | **4.0 cells, 3.5×** | 2.2 cells, 8.0× | 1.6 cells, 22× |
| 18 | 30 cells, 1.4× | **10.6 cells, 2.0×** | 4.5 cells, 3.4× | 2.4 cells, 7.3× |
| 24 | 49 cells, 1.3× | **16 cells, 1.7×** | 6.2 cells, 2.7× | 3.1 cells, 5.2× |
| 32 | 81 cells, 1.2× | **25 cells, 1.5×** | 9.0 cells, 2.2× | 4.0 cells, 3.9× |

RFC-0033 aims at compact, dense facets with about 100 players and 1,100 mobiles, a crowd at the Praça Dimensional when a portal opens (§2.2), and about a thousand creatures whose reflexes ask 4- and 8-tile questions. 16×16 is the balance point over those ranges: the view query probes about 11 cells and scans twice its square, no query of 4 tiles or more scans much more than 7× its square, and a single-tile lookup scans one 256-tile cell.

## Consequences

- One grid cell covers exactly 2×2 of RFC-0033's 8×8 terrain cells. Nothing relies on that today.
- The grid is derived: it is never saved, logged or replayed (it is rebuilt from `Position` and `(InFacet, _)`, and `tests/fact_replay.rs` compares it), and every query sorts its result by serial. Changing the size needs no migration, only `CELL_SIZE` and its test (`cells_are_16_tiles_wide`).
- RFC-0033 §4.2 plans to keep the grid in sync through observers instead of today's single choke point (`sync_grid`). That changes how the grid is updated, not its cells.

## Alternatives rejected

- **64×64 (POL, RFC-0005 §4.3):** fewest probes, but a single-tile lookup scans 4,096 tiles, and the 4- and 8-tile reflex queries scan 22 to 64 times their square. It suits POL's sparse world and its one 18-tile view, not RFC-0033's dense facets.
- **8×8:** least scanning, but three times the probes of the view query, which runs on every step, and of the shard client's wider views. It pays off only where most tiles hold an entity.
- **32×32:** in between, with 8 to 20 times the square scanned for the reflex queries.
- **A hierarchical index (quadtree, H3):** RFC-0031 studies those for regions and fine movement; for fixed ranges of 0 to 32 tiles, a flat grid answers in one pass.

## Follow-ups

- Compare 8, 16 and 32 with `cargo xtask perf` once a scenario gathers a crowd on one spot, such as a portal opening.
