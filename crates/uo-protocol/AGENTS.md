# AGENTS.md — `uo-protocol`

- **Pure codec only**: `uo-protocol` MUST NEVER perform I/O or depend on `tokio`, `uo-net`, or `flecs_ecs`.
- **Verified wire quirks (RFC-0002)**:
  - Default integer byte order is **Big-Endian**.
  - `0xA8` (Server List) writes IPv4 octets **reversed** `[d, c, b, a]`.
  - `0x8C` (Play Server Relay) writes IPv4 octets in **normal** network order `[a, b, c, d]`.
  - `0xB9` is 3 bytes (`u16`) before `6.0.14.2` and 5 bytes (`u32`) at/after `6.0.14.2`.
  - `0xA9` city strings are 32 bytes + coordinates + trailing `i16(-1)` for clients `>= 7.0.13.0` (31 bytes legacy).
  - Character creation (RFC-0013) arrives as `0xF8` (106 bytes, four skills) or `0x00` (104 bytes, three skills); both decode to `ClientPacket::CreateCharacter`, picked by packet id, so a cut-off `0xF8` fails as truncated. `0x86` always lists five slots.
  - `0xAE` text is **Big-Endian UTF-16** null-terminated; `0xAD` with `(speech_type & 0xC0) != 0` carries 12-bit packed keyword IDs followed by **UTF-8** null-terminated text instead of UTF-16!
  - `0xDD` (Compressed Gump) compresses its inner layout/text sections with zlib (independent of the outer `S -> C` Huffman stream).
- **Testing invariant**: Every packet variant needs round-trip tests and truncated/malformed error tests.
