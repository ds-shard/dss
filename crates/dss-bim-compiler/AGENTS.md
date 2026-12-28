# AGENTS.md — `dss-bim-compiler`

**Responsibility**: turns a building blueprint (TOML, `blueprints/buildings/`) into a compiled building: cells, the walls between them, the portals in the walls. Why: [RFC-0065](../../docs/rfcs/0065-parametric-bim-lite-buildings.md).

**Allowed Internal Deps**: *(none)*. Never `tokio`, never `flecs_ecs`.

## Hard Facts

1. **Hermetic.** No clock, no environment, no `f32`/`f64`, no `HashMap`. A decimal of a blueprint is read from its text into thousandths. Same blueprint, parameters and seed: same bytes, whatever the order of its tables (`suite::check` compiles each twice).
2. **Two quanta.** Plan: `QUANTUM_MM` (250 mm, a quarter of a tile). Floors and clear heights: steps of `LEVEL_STEP_MM` (500 mm). Both live in `building.rs` and nowhere else.
3. **A wall is never written, only a cell.** Walls are the edges of cells: one wall for each run of edges between the same two cells. A portal names the two cells it joins and an axis, never a coordinate.
4. **Wrong is a `Finding`, unreadable is a `SourceError`.** What does not parse stops at once. What parses and is no good building gives findings, each with the guard, the place and the reason, in order; the plan is still drawn.
5. **`.dssbim` ends in the BLAKE3 of all before it**, and that hash names the building. A change of layout raises `VERSION` in `snapshot.rs`. `decode` trusts nothing, not even a snapshot whose hash is right. `.dssmap` (`map::encode`/`decode`) does the same for the projected statics, doors and room graph.
6. **Keys** are the first 8 bytes of BLAKE3 over blueprint id, seed and canonical path (`cell/<id>`, `wall/<level>/<ends>`, `portal/<id>`), each with its length first.
7. **Whole-tile static grid.** `bim::tile_grid` refuses cells, walls and portals off the `TILE_Q` grid; every door, archway and window is a whole number of tiles wide and starts on a tile edge (`p0` + `offset_q`). `map::project` paints the same plan into classic statics, door leaves and the room graph from the material table (`[materials]`, `[floors]`, `[stairs]`) in `blueprints/projection.toml`; it never reads a clock or a float.

## Working on a blueprint

```sh
cargo run -p dss-bim-compiler -- blueprints/buildings/<id>.toml --emit-map /tmp/<id>.dssmap --emit-svg blueprints/buildings/<id>.svg
cargo xtask guards
```

The SVG beside a blueprint is committed, so that a review shows the plan; the guard refuses one that is not its own. An assembly the client has no art for goes into `blueprints/projection.toml` only with that art.
