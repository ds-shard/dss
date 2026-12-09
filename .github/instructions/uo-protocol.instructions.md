---
applyTo: "crates/uo-{types,crypto,protocol,net}/**"
---

# UO Wire Protocol Review Bar

Verify every byte change against [RFC-0002](../../docs/rfcs/0002-uo-network-protocol-quirks.md):

1. **Single packet length owner**: Packet IDs and version-calibrated lengths belong exclusively in `crates/uo-types/src/packet_table.rs`.
2. **Endianness traps**:
   - UO integers are Big-Endian by default.
   - `0xA8` IPv4 octets are **reversed** (`[d, c, b, a]`); `0x8C` IPv4 octets are **normal** (`[a, b, c, d]`).
   - `0xAE` text is **Big-Endian UTF-16**; `0xC1` cliloc args are **Little-Endian UTF-16**.
3. **Seed & Relay state machine**:
   - Reject raw seed `0x0000_0000`.
   - Accept `0x80` OR `0x91` after a 4-byte raw seed.
   - Never compress before `0x91` completes; always compress `S -> C` after `0x91`.
4. **Movement sequence**: Verify wrap skips `0` (`255 -> 1`).
5. **TCP_NODELAY**: Never remove `set_nodelay(true)` on accepted client sockets.
