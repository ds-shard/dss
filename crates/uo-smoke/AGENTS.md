# AGENTS.md — `uo-smoke`

- **Role**: Headless ClassicUO wire-protocol smoke client executed by `cargo xtask smoke` and `.github/workflows/smoke.yml`.
- **Library**: `WireClient` (`src/client.rs`) is one client connection (framing, Huffman, `0xBD` replies, optional local bind address); the smoke binary and `uo-bench`'s bots share it. Keep it free of smoke-specific checks.
- **Execution modes**:
  - `--self-hosted`: boots an in-process `uo-world` shard on `127.0.0.1:0` and connects over real TCP loopback; then boots a second one with a fresh temporary database and runs the protocol twice, so the first login creates a character and the second picks it.
  - `--addr <ip:port>`: connects to an externally running `uo-server` instance.
- **Wire invariants verified end-to-end (RFC-0002)**:
  - Login phase (`0xEF` + `0x80` -> `0xA8` -> `0xA0` -> `0x8C`) is strictly **uncompressed**.
  - Raw `0xA8` Server List frame MUST encode IPv4 octets in **reversed** order (`[d, c, b, a]`, e.g. `[1, 0, 0, 127]` for `127.0.0.1`).
  - Raw `0x8C` Play Server Relay frame MUST encode IPv4 octets in **normal** network order (`[a, b, c, d]`, e.g. `[127, 0, 0, 1]`).
  - Game phase opens a fresh TCP socket, writes raw 4-byte `auth_id` (BE) + 65-byte `0x91`, and immediately activates `uo_crypto::huffman::HuffmanDecoder` on all subsequent `S -> C` reads.
  - Packet framing consults `uo_types::packet_table::PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO)` — never hardcode packet sizes ad-hoc.
  - Verifies post-`0x91` handshake (`0xB9` 5-byte extended, `0xA9` 7.0.13.0+ Character List), world entry (`0x5D` for the first populated slot, or `0xF8` CreateCharacter when the account has none -> `0x1B`, `0xBF(0x08)`, `0x20`, any `0x2E` worn items, `0x55`, welcome `0xAE`), `0x73` ping echo, `0x02` two moves (turn or step by facing)/bad-seq `0x21` reject + seq-0 recovery `0x22`, and `0xAD` -> `0xAE` Unicode speech echo.
- **Safety**: Inherits workspace lints (`unsafe_code = "forbid"`, no `unwrap()`/`expect()`). Every socket read uses an explicit timeout so hung servers fail fast in CI.
