<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# dss-bim-compiler

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

The compiler of building blueprints ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md)).

## Files

| File | What it is |
| --- | --- |
| [`building.rs`](../../../crates/dss-bim-compiler/src/building.rs) | A compiled building: cells, the walls between them and the portals in the walls ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). Whole numbers only: plan lengths in quanta of 250 mm, heights in millimetres, and what passes through a thing per mille. |
| [`catalog.rs`](../../../crates/dss-bim-compiler/src/catalog.rs) | What blueprints share: the leaves of a material profile, what the client can draw and the static art of each material ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §3 and §6, cycle 16). All are files of `blueprints/`. |
| [`check.rs`](../../../crates/dss-bim-compiler/src/check.rs) | The guards that look at one building ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §6): on the whole-tile grid, airtight, walkable, reachable, carried and drawable. The first two of the nine are the compiler's own work, and the last is `crate::suite`'s, since it takes two compilations. |
| [`compile.rs`](../../../crates/dss-bim-compiler/src/compile.rs) | The compiler ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5): the parameters, the cell complex, the portals in its walls, and then every guard that looks at one building. |
| [`expr.rs`](../../../crates/dss-bim-compiler/src/expr.rs) | The language of `[derived]` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §3): whole numbers and fractions, comparisons, and five pure functions. No floating point, so the same text gives the same number everywhere. |
| [`finding.rs`](../../../crates/dss-bim-compiler/src/finding.rs) | What the nine guards of [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §6 find. |
| [`lib.rs`](../../../crates/dss-bim-compiler/src/lib.rs) | The compiler of building blueprints ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md)). |
| [`main.rs`](../../../crates/dss-bim-compiler/src/main.rs) | `dss-bim-compile`: compiles one blueprint into its `.dssbim`, its `.dssmap` and its plan ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5). |
| [`map.rs`](../../../crates/dss-bim-compiler/src/map.rs) | The building as the static map sees it ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5, cycle 16): classic-client floor, wall, roof and stair pieces, the doors that stand as objects, and the room graph that connects them. |
| [`plan.rs`](../../../crates/dss-bim-compiler/src/plan.rs) | The plan of a building as SVG ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5): its cells with their names and sizes, its walls as thick as they are, the way each door opens, and what the guards found. One unit is a millimetre and every number is whole, so the same building gives the same drawing. |
| [`resolve.rs`](../../../crates/dss-bim-compiler/src/resolve.rs) | From parameters to numbers ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5, step 1): the domains of `[params]`, `[derived]` in the order it depends on itself, and the values the rest of a blueprint is made of. |
| [`snapshot.rs`](../../../crates/dss-bim-compiler/src/snapshot.rs) | `.dssbim`: a compiled building in bytes ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5). Little-endian, every list and text with its length first, and the BLAKE3 of all of it at the end. The same building gives the same bytes, so that hash names the building. |
| [`source.rs`](../../../crates/dss-bim-compiler/src/source.rs) | A blueprint as it is written ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §3): the TOML, read and nothing more. What it means is worked out by `crate::compile`. |
| [`suite.rs`](../../../crates/dss-bim-compiler/src/suite.rs) | What `cargo xtask guards` runs over `blueprints/` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §6): every blueprint, for its default parameters and for the edges of what it takes, each compiled twice. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `building.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `QUANTUM_MM` | `250` | A quantum of the plan, in millimetres: a quarter of a tile. |
| `LEVEL_STEP_MM` | `500` | The step of floors and of clear heights, in millimetres. |
| `TILE_MM` | `1_000` | A tile, in millimetres. |
| `TILE_Q` | `4` | A tile, in quanta. |
| `MAX_REACH_Q` | `256` | How far from the origin a building may reach, in quanta: 64 tiles. |

### `check.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `AGENT_DIAMETER_MM` | `600` | How wide who walks through is, and how much room is left on each side. |
| `MARGIN_MM` | `100` |  |
| `CLEAR_WIDTH_MM` | `AGENT_DIAMETER_MM + 2 * MARGIN_MM` | The least one walks through, in millimetres. |
| `CLEAR_HEIGHT_MM` | `2_000` | The least one walks under, in millimetres. |

### `expr.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_DEPTH` | `32` | How deep an expression may nest: far past what anyone writes by hand, and short of the stack. |

### `map.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `Z_MM` | `100` | Millimetres in one UO Z unit. |
| `STAIR_ART_HEIGHT_Z` | `5` | How high the classic stair art stands, in Z units. |
| `STAIR_RISE_Z` | `7` | How far one stair step may climb, in Z units: the art's height plus the walk step. |
| `MAP_MAGIC` | `b"DSSMAP"` | The magic bytes of a `.dssmap` snapshot. |
| `MAP_VERSION` | `1` | The current `.dssmap` format version. |
| `MAP_HASH` | `32` |  |

### `plan.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MARGIN` | `1_000` | Room round the building, in millimetres. |
| `LINE` | `260` | The height of a line of text. |

### `snapshot.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAGIC` | `b"DSSBIM"` |  |
| `VERSION` | `3` | The current version of the format (v2 adds vertical `stairs` links; v3 adds the material profile whose floor art the compiler uses when projecting the building onto the map). |
| `HASH` | `32` |  |

### `source.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SCHEMA_VERSION` | `2` | The highest schema version this compiler reads (v1 single-storey, v2 multi-storey + stairs). |
| `MAX_THINGS` | `512` | How many cells, and how many portals, a blueprint may have. |

### `suite.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_WHOLE` | `5` | Up to how many parameters every combination of least, default and greatest is tried: 3^5 = 243. |
| `SAMPLES` | `64` | How many combinations are drawn past that, on top of each edge by itself. |
