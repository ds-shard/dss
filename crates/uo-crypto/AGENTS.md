# AGENTS.md — `uo-crypto`

- **Exact wire tables**: `src/huffman.rs` MUST stay bit-for-bit identical to ModernUO's `NetworkCompression.cs` (encoder) and ClassicUO's `Huffman.cs` (decoder).
- **Directionality invariant**:
  - Huffman compression is **Server -> Client ONLY** and active **ONLY** after `0x91` Game Server Login.
  - Login XOR encryption (`src/login_cipher.rs`) is **Client -> Server ONLY** (`server_encrypt` is a no-op during Login phase).
- **Order with encryption**: On `S -> C`, compress FIRST, then encrypt. On `C -> S`, decrypt raw bytes FIRST, then frame.
- **No I/O**: `uo-crypto` MUST NOT depend on `tokio` or `flecs_ecs`.
- **Game cipher (`src/game_cipher.rs`)**: Twofish-128 keyed by the game seed repeated 4× with **big-endian** key/block words (byte-swapped around the `twofish` crate); `C -> S` XORs a 256-byte table refreshed in place every 256 bytes; `S -> C` XORs the MD5 of the **first** table, never recomputed. Any change MUST keep `reference_engine_matches_official_twofish_vectors` and the ModernUO-engine cross-check green.
