<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-net

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Async Ultima Online TCP network stack decoupled from ECS simulation.

## Files

| File | What it is |
| --- | --- |
| [`lib.rs`](../../../crates/uo-net/src/lib.rs) | Async Ultima Online TCP network stack decoupled from ECS simulation. |
| [`server.rs`](../../../crates/uo-net/src/server.rs) | Tokio async TCP listener and per-session I/O bridge to `uo-world`. |
| [`state.rs`](../../../crates/uo-net/src/state.rs) | Pure, socket-free Ultima Online per-connection protocol state machine. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `state.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_RECV_BUFFER` | `MAX_PACKET_SIZE * 2` | Maximum queued unread bytes per connection before disconnecting (anti-OOM ratchet). |
