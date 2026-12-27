# RFC-0002: Ultima Online Wire Protocol Quirks & Network Stack Design

- **Status:** Accepted
- **Amended by:** [RFC-0036](0036-clients-served.md) (facts 2 and 9: clients older than 7.0.18 and encrypted clients are refused)
- **Owners:** `crates/uo-types`, `crates/uo-crypto`, `crates/uo-protocol`, `crates/uo-net`

## Context

Ultima Online's TCP protocol (circa 1997–2026) evolved over nearly three decades of OSI/EA patches, expansion eras, and open-source clients (**ClassicUO**, Orion, Sallos).
Naively assuming a clean length-prefixed protocol causes instant client hangs, disconnects, or silent desyncs.
This RFC pins the exact wire quirks verified directly against **ModernUO**, **ClassicUO**, and **POL Server**.

## Hard Wire Facts & Quirks

1. **TCP_NODELAY is mandatory:**
   - UO sends frequent small movement (`0x02`/`0x22`) and delta packets. Nagle's algorithm introduces visible walking stutter in ClassicUO. Every accepted TCP socket MUST set `nodelay(true)`.
2. **Initial Seed Framing (`0xEF` vs 4-byte raw seed):**
   - Modern clients (`>= 6.0.5.0`, including ClassicUO login) send the 21-byte **`0xEF`** packet: `[0xEF, seed: u32 BE, major: u32 BE, minor: u32 BE, rev: u32 BE, proto: u32 BE]`.
   - Game server reconnections (and legacy `< 6.0.5.0` login clients) send a **raw 4-byte big-endian seed** with NO packet ID header (never `0x0000_0000`).
   - Because a legacy client can send a 4-byte seed followed by `0x80` (Account Login) while a game client sends a 4-byte AuthID seed followed by `0x91` (Game Login), `NetState` after a 4-byte raw seed MUST accept either `0x80` or `0x91` (mirroring ModernUO's `NetState.cs`).

   > Amended by [RFC-0036](0036-clients-served.md) §1: a raw seed followed by `0x80` is a login from a client older than 6.0.5.0 and is refused, as is a `0xEF` or `0xBD` older than 7.0.18.0. Only `0x91` follows a raw seed.

3. **ClassicUO / Orion Relay Reconnection Quirk (`0x8C`):**
   - After `0xA0` (Select Server), the server sends `0x8C` (11 bytes) containing the game server IPv4, port, and 32-bit `auth_id`.
   - Standard clients (including ClassicUO) close the login socket and open a new TCP connection sending `[auth_id: 4 bytes BE]` + `0x91`.
   - Some clients/proxies reuse the same TCP connection without reconnecting. Like ModernUO, `NetState` supports both: clean disconnect or resetting back to `AwaitingSeed` on the same stream.
4. **Asymmetric IPv4 Endianness (`0xA8` vs `0x8C`):**
   - In **`0xA8` (Server List)**, the 4-byte IPv4 field is written in **REVERSED octet order** `[d, c, b, a]` (ModernUO stores `RawAddress` as LE u32 and writes it BE).
   - In **`0x8C` (Play Server Relay)**, the 4-byte IPv4 field is written in **NORMAL network octet order** `[a, b, c, d]` (ClassicUO reads it via `ReadUInt32LE()` into `.NET IPAddress(long)`).
   - Reversing either one breaks ClassicUO relay connections!
5. **Asymmetric Huffman Compression (`S -> C` ONLY, Game Phase ONLY):**
   - Static 257-symbol UO Huffman tree (`0x00..=0xFF` + `0x100` 4-bit terminal code `0x0D`).
   - **Direction:** Server -> Client ONLY. Client -> Server is NEVER Huffman compressed.
   - **Activation boundary:** Login phase (`0xA8`, `0x82`, `0x8C`) is NEVER compressed. ClassicUO calls `EnableCompression()` immediately upon connecting to the game server (right before sending the 4-byte AuthID + `0x91`). Therefore, the very first game-server response (`0xB9`, `0xA9`) MUST be Huffman compressed.
   - **Order with encryption:** `S -> C` compresses FIRST, then encrypts. `C -> S` decrypts raw TCP bytes FIRST, then frames packets.
6. **Packet Length Table & Version Calibration (`PacketsTable`):**
   - UO has no universal framing header: some packet IDs have fixed lengths, others are dynamic (`bytes[1..3]` = `u16 BE` total length including the 3-byte header).
   - Several packet lengths changed across client versions (e.g., `0xB9` is 3 bytes `< 6.0.14.2`, 5 bytes `>= 6.0.14.2`; `0x08` is 14 vs 15 bytes at `6.0.1.7`; `0xF3` is 24 vs 26 bytes at `7.0.9.0`; `0x00` is 104 vs 106 bytes at `7.0.18.0`).
   - Dynamic packet length `< 3` MUST immediately fail framing and disconnect the client (anti-infinite-loop / anti-desync).
7. **Mixed UTF-16 Endianness & Fixed Latin-1 Strings:**
   - `0xAE` (Unicode Speech Send) encodes text as **Big-Endian UTF-16** null-terminated, while `name` is 30-byte fixed Latin-1.
   - `0xC1` (Cliloc Localized Message) encodes `args` as **Little-Endian UTF-16** null-terminated!
   - `0xA9` (Character List) changed city string width from 31 to 32 bytes + coordinates + trailing `i16(-1)` in client `>= 7.0.13.0`.
8. **Movement Sequence Wrap Quirk (`0x02` / `0x22` / `0x21`):**
   - Client starts at sequence `0`, increments on every move, and on overflow wraps `255 -> 1` (**skipping `0`** because `0` signals reset/initial state!).
   - Direction byte masks `0x07` for cardinal/ordinal facing and uses bit `0x80` for running.
9. **Login & Game Encryption Auto-Detection:**
   - ClassicUO defaults to unencrypted (`Encryption = 0`), while unmodified OSI/EA clients encrypt `0x80` with version-derived Login XOR keys (`Key1`, `Key2`) and game traffic with Twofish+MD5.
   - Following ModernUO/POL, our `EncryptionPolicy` (`UnencryptedOnly`, `EncryptedOnly`, `Auto`) auto-detects unencrypted `0x80`/`0x91` vs encrypted `0x80` without breaking ClassicUO.

   > Amended by [RFC-0036](0036-clients-served.md) §2: `NetConfig` defaults to `UnencryptedOnly`. The shard serves ClassicUO and GUO, which run unencrypted, and refuses the official client at its first `0x80`.

10. **Shard extensions ride in `0xBF` (RFC-0017 §3):**
   - Packets beyond the classic protocol are `0xBF` General Information subcommands, not new packet IDs. `0xBF` is dynamic and every server, proxy and assistant already frames it, so an unknown subcommand is skipped instead of breaking the stream. Stock ClassicUO logs `Unhandled 0xBF` and goes on.
   - `0xBF` sub `0x4E54` ("NT", 9 bytes) is the capability handshake in both directions: `[0xBF, len: u16 BE = 9, 0x4E54: u16 BE, bits: u32 BE]`. The shard client sends it once right after `0x91`; the server answers once with the announced bits it uses, after the `0xA9` character list (it may arrive while the password is still being checked). A client that announces nothing gets nothing. Any other payload length is malformed. The IDs live in `crates/uo-types/src/packet_table.rs`.
   - `0xBF` sub `0x4E58` ("NX") and `0x4E59` ("NY") carry the windows the shard draws and what the player does with them; both vary in length. The layout is in RFC-0010 §2.
   - `0xBF` sub `0x4E5A` ("NZ") is a context menu in the shard's own words, server to client. The layout is in RFC-0010 §3.

## Architecture

- `uo-net` runs on `tokio`, owns all sockets, framing buffers, backpressure limits, and Huffman/encryption pipelines.
- `uo-net` emits typed `NetEvent` messages over a bounded `mpsc` channel to `uo-world` and consumes `NetCommand` messages back — completely decoupling I/O from the Flecs ECSR tick loop.
