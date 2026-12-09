# AGENTS.md — `uo-types`

- **Zero dependencies**: `uo-types` MUST remain free of external runtime dependencies (`tokio`, `flecs_ecs`, `bytes`) and internal crates.
- **Single owner of packet lengths**: `src/packet_table.rs` is the sole authority for UO fixed vs. dynamic packet sizes and `ClientVersion` calibrations.
- **Serial invariants**:
  - `0x0000_0000` is invalid/null.
  - `0x0000_0001..=0x3FFF_FFFF` are Mobiles.
  - `0x4000_0000..=0x7FFF_FFFF` are Items.
  - `0xFFFF_FFFF` is `Serial::MINUS_ONE` (system/broadcast).
- **Direction bitmask**: Low 3 bits (`0x07`) encode facing (`0..=7`); bit `0x80` encodes running.
