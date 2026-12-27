<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-smoke

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

The headless wire client behind `uo-smoke`, shared with the `uo-bench` load generator ([RFC-0022](../../rfcs/0022-performance-pipeline.md)): real TCP, `S -> C` Huffman after `0x91`, framing by the packet length table.

## Files

| File | What it is |
| --- | --- |
| [`client.rs`](../../../crates/uo-smoke/src/client.rs) | `WireClient`: one client TCP connection to a shard. |
| [`lib.rs`](../../../crates/uo-smoke/src/lib.rs) | The headless wire client behind `uo-smoke`, shared with the `uo-bench` load generator ([RFC-0022](../../rfcs/0022-performance-pipeline.md)): real TCP, `S -> C` Huffman after `0x91`, framing by the packet length table. |
| [`main.rs`](../../../crates/uo-smoke/src/main.rs) | Headless ClassicUO wire-protocol smoke test client (`uo-smoke`). |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `client.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `READ_TIMEOUT` | `Duration::from_secs(5)` | How long a read or write waits by default before failing, so a hung server fails fast. |
| `MAX_DECODED_BUFFER` | `MAX_PACKET_SIZE * 2` | Most decoded bytes buffered before a packet must be complete. |

### `main.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PING_SEQ` | `42` |  |
| `IN_USE_RETRIES` | `50` | How many times, 100 ms apart, the second account run waits for the first to be released. |
