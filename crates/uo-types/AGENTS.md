# AGENTS.md — `uo-types`

- **Zero dependencies**: `uo-types` MUST remain free of external runtime dependencies (`tokio`, `flecs_ecs`, `bytes`) and internal crates.
- **Single owner of packet lengths**: `src/packet_table.rs` is the sole authority for UO fixed vs. dynamic packet sizes and `ClientVersion` calibrations.
- **Serial invariants**:
  - `0x0000_0000` is invalid/null.
  - `0x0000_0001..=0x3FFF_FFFF` are Mobiles.
  - `0x4000_0000..=0x7FFF_FFFF` are Items.
  - `0xFFFF_FFFF` is `Serial::MINUS_ONE` (system/broadcast).
- **Body sizes (RFC-0041 §1)**: `body_size.rs` owns the scale bounds and `SizeCategory` (categories, melee reach, narrow passages).
- **Areas**: `TileRect` is the one rectangle of tiles, edges included (`contains`, `touches`, `without`).
- **Direction bitmask**: Low 3 bits (`0x07`) encode facing (`0..=7`); bit `0x80` encodes running.
- **Dual-layout packets**: version-split fixed lengths (`0x00`/`0xF8`, `0x08`, `0x24`, `0x25`, `0xF3`) and shard `0xBF` extension subcommands (`0x4E54`..=`0x4E5A`, RFC-0010/0017/0041/0046) are named constants in `packet_table.rs`; codecs pick a layout by version and take byte counts/limits from there.
- **`MobileFlags` bit `0x04`**: Poisoned before Stygian Abyss (`7.0.0.0`), Flying from SA on (poison then rides `0x17`). Always go through the version-aware accessors.
- **Skill ids (RFC-0046)**: skills are `u16` catalog ids of `data/skills.toml`; code names them only through `skill_ids` constants (a `uo-world` test checks them against the catalog). `skill_ids::legacy(n)` (`0xFF00 + n`) marks a 58-skill-era op-log id, which names no skill (saved skills were zeroed). `from_legacy`/`to_legacy` serve only the OSI creation screen, `0x3A` and `0x12` until RFC-0046 Phase C.
