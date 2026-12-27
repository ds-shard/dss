<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-server

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Thin CLI entrypoint for the `dss` Ultima Online shard server.

## Files

| File | What it is |
| --- | --- |
| [`export.rs`](../../../crates/uo-server/src/export.rs) | `--export-maps <dir>`: writes the map files a client needs to walk the land the shard grows (Rafdonia, [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1, and the Labyrinth's two floors, [RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md)), in place of what its own files show there, and the land that map edits change (`--map-edits`). |
| [`main.rs`](../../../crates/uo-server/src/main.rs) | Thin CLI entrypoint for the `dss` Ultima Online shard server. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `main.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DEFAULT_PORT` | `2593` |  |
| `DEFAULT_RAFDONIA_SEED` | `24301` | The island a shard grows when it is told no other. |
| `MIN_HURRY_TICKS` | `40` | Shortest stretch `labyrinth_hurry` may ask for: two seconds. |
