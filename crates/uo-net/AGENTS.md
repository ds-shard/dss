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
  - Serve only clients from `MIN_CLIENT_VERSION` (`7.0.18.0`, RFC-0036): refuse an older `0xEF` or `0xBD` (`ClientTooOld`) and a raw 4-byte seed followed by `0x80` (`LegacyLogin`, a `< 6.0.5.0` login). After a raw seed only `0x91` (game login) is accepted.
  - `NetConfig` defaults to `EncryptionPolicy::UnencryptedOnly` (ClassicUO and GUO run unencrypted, RFC-0036).
  - Activate `S -> C` Huffman compression **strictly** upon accepting `0x91`, never earlier.
