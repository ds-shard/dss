# AGENTS.md — `uo-protocol`

- **Pure codec only**: `uo-protocol` MUST NEVER perform I/O or depend on `tokio`, `uo-net`, or `flecs_ecs`.
- **Verified wire quirks (RFC-0002)**:
  - Default integer byte order is **Big-Endian**.
  - `0xA8` (Server List) writes IPv4 octets **reversed** `[d, c, b, a]`.
  - `0x8C` (Play Server Relay) writes IPv4 octets in **normal** network order `[a, b, c, d]`.
  - `0xB9` is 3 bytes (`u16`) before `6.0.14.2` and 5 bytes (`u32`) at/after `6.0.14.2`.
  - `0xA9` city strings are 32 bytes + coordinates + trailing `i16(-1)` for clients `>= 7.0.13.0` (31 bytes legacy).
  - Character creation (RFC-0013) arrives as `0xF8` (106 bytes, four skills) or `0x00` (104 bytes, three skills); both decode to `ClientPacket::CreateCharacter`. `0xF8` always has four skills; `0x00` has three at 104 bytes and four in the 106-byte form the length table frames from `7.0.18.0`. Never send the 104-byte `0x00` on a connection from `7.0.18.0` on. `0x86` always lists five slots.
  - `0x78` (Mobile Incoming, RFC-0014) ends its item list with a `0` serial. From `7.0.33.1` every item carries a hue; before, only an item whose graphic has bit `0x8000` set does, so `MobileItem::graphic` must stay below `0x8000` and the encoder errs otherwise. Decoding needs the receiving client's version.
  - `0x3A` (RFC-0015): the S→C full list (type `0x02`) writes skill ids **plus one** and ends with a `0` id; the single update (type `0xDF`) and the C→S lock change write them zero-based. `0x34` is 10 bytes: `0xEDEDEDED`, type (`4` status, `5` skills), serial.
  - Stat locks (RFC-0015 §5): C→S `0xBF` sub `0x1A` is stat byte, lock byte; S→C `0xBF` sub `0x19` type `2` is serial, a `0` byte, then `Str << 4 | Dex << 2 | Int`.
  - RFC-0016: `0x06` bit `0x80000000` is the paperdoll button, decoded to `paperdoll: true` with the bit cleared from the serial. `0x88` is 66 bytes (60-byte Latin-1 text, flags `0x01` war mode, `0x02` can lift). `0x11` is written as status version `0` (43 bytes) or `5` (91 bytes) and decoded only in those two.
  - World Item: `0x1A` (dynamic, before `7.0.0.0`) always flags and writes the amount (serial bit `0x80000000`); `x` bit `0x8000` flags a direction byte, `y` bits `0x8000`/`0x4000` flag hue and flags; graphics from `0x4000` are multis there, so the encoder errs. `0xF3` (from `7.0.0.0`) writes the amount twice and is 24 bytes, or 26 from `7.0.9.0`. `WorldItemLayout::for_version` picks the layout.
  - `0xAE` text is **Big-Endian UTF-16** null-terminated; `0xAD` with `(speech_type & 0xC0) != 0` carries 12-bit packed keyword IDs followed by **UTF-8** null-terminated text instead of UTF-16!
  - `0xDD` (Compressed Gump) compresses its inner layout/text sections with zlib (independent of the outer `S -> C` Huffman stream).
  - `0x6C` (target cursor) is 19 bytes both ways. The C→S z is the low byte of a `u16`. A cancel is flags `3`, or serial `0` with x and y `0xFFFF` (ClassicUO echoes its cursor type as flags); a client answers a server cancel with its own.
  - `0xBF` sub `0x4E54` (RFC-0017 §3) decodes to `ClientPacket::Capabilities` / `ServerPacket::CapabilitiesAccepted`: a `u32` BE bitset, exactly 4 payload bytes. Other `0xBF` subcommands stay `GeneralInfo`.
- **Testing invariant**: Every packet variant needs round-trip tests and truncated/malformed error tests.
