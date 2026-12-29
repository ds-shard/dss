<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-oplog-core

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Pure, zero-FFI, zero-`unsafe` op-log kernel for `ds-shard/dss`.

## Files

| File | What it is |
| --- | --- |
| [`codec.rs`](../../../crates/uo-oplog-core/src/codec.rs) | Canonical, zero-allocation binary envelope codec for critical op-log commands. |
| [`dag.rs`](../../../crates/uo-oplog-core/src/dag.rs) | Pure Timeline DAG supporting `--replay`, `--at-tick`, `--rewind-to`, and branching. |
| [`kani_proofs.rs`](../../../crates/uo-oplog-core/src/kani_proofs.rs) | Kani bounded model-checking proofs for `uo-oplog-core`. |
| [`lib.rs`](../../../crates/uo-oplog-core/src/lib.rs) | Pure, zero-FFI, zero-`unsafe` op-log kernel for `ds-shard/dss`. |
| [`snapshot.rs`](../../../crates/uo-oplog-core/src/snapshot.rs) | Deterministic snapshot + delta equivalence kernel for op-log replay verification. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `codec.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FRAME_VERSION` | `1` | Magic version byte for canonical op-log binary frames. |
| `HEADER_LEN` | `12` | Fixed header size: version(1) + kind(2) + tick(8) + payload\_len(1) = 12 bytes. |
| `CHECKSUM_LEN` | `4` | Trailing FNV-1a checksum length in bytes. |
| `MAX_PAYLOAD_LEN` | `32` | Maximum payload bytes for a single canonical core command frame. |
| `KIND_MOVE` | `102` |  |
| `KIND_TRANSFER_CURRENCY` | `250` |  |
| `KIND_SET_WALL_PORTAL` | `381` |  |
| `KIND_STRIKE_WALL` | `382` |  |
| `KIND_APPLY_ATMOSPHERE_HAZARD` | `388` |  |

### `snapshot.rs`

| Number | Value |
| --- | --- |
| `MINI_ACTORS` | `4` |
| `MINI_WALLS` | `4` |
