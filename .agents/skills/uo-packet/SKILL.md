---
name: uo-packet
description: Playbook for implementing or modifying a Ultima Online wire packet safely in notatree-uo.
---

# Adding or Modifying a UO Packet

1. **Verify the exact wire layout** against `dss-client`, the only client (RFC-0042; `PacketHandlers.cs` / `OutgoingPackets.cs` in its `godot/GUO/src/Network/`), then ModernUO (`Projects/Server/Network/Packets/`), or POL before writing any bytes.
2. **Update the single-owner packet table first**:
   - Edit `crates/uo-types/src/packet_table.rs` if adding a new packet ID or version-dependent length override (`ClientVersion`).
3. **Implement the typed codec in `crates/uo-protocol`**:
   - Use `PacketReader` and `PacketWriter` (never raw slice indexing without bounds checks).
   - Explicitly document any UO quirk in a doc comment (e.g., reversed IPv4 octets in `0xA8` vs normal order in `0x8C`, Big-Endian UTF-16 in `0xAE` vs Little-Endian UTF-16 in `0xC1`, 3 vs 5 bytes for `0xB9` at `6.0.14.2`).
4. **Add round-trip + malformed/truncated tests** in `crates/uo-protocol`.
5. **Wire routing in `uo-net` / `uo-world`**:
   - `uo-net` handles framing, state gating, and transport only.
   - `uo-world` translates decoded packets into `uo-ecsr` mutations.
6. **Run `cargo xtask check`** to verify guards, clippy, unit tests, rustdoc, and the TCP E2E smoke test.
