# AGENTS.md — `uo-net`

- **Strict isolation**: `uo-net` MUST NEVER depend on `uo-ecsr`, `uo-world`, or `flecs_ecs`. Communicate exclusively via `NetEvent` and `NetCommand` channels.
- **Socket invariants**:
  - Always set `TCP_NODELAY = true` on accepted sockets (ClassicUO movement smoothness).
  - Enforce an unseeded idle timeout (default 5s) matching ModernUO's `ConnectingSocketIdleLimit`.
  - Cap per-connection receive buffer (`MAX_RECV_BUFFER`) and outbound channel capacity (backpressure).
- **Framing & Handshake invariants (RFC-0002)**:
  - Consult `uo_types::packet_table::PacketLengthTable` (never hardcode packet lengths ad-hoc).
  - Reject raw seed `0x0000_0000`.
  - Reject dynamic packet length `< 3` immediately.
  - After a 4-byte raw seed, accept either `0x80` (legacy login) or `0x91` (game login).
  - Activate `S -> C` Huffman compression **strictly** upon accepting `0x91`, never earlier.
