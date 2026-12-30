<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-types

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Zero-dependency Ultima Online domain primitives and single-owner packet length table.

## Files

| File | What it is |
| --- | --- |
| [`body_size.rs`](../../../crates/uo-types/src/body_size.rs) | Body sizes ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1): a percentage, and the category it falls in. |
| [`capabilities.rs`](../../../crates/uo-types/src/capabilities.rs) | Shard client capability bits ([RFC-0017](../../rfcs/0017-shard-client.md) §3, [RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §2). |
| [`lib.rs`](../../../crates/uo-types/src/lib.rs) | Zero-dependency Ultima Online domain primitives and single-owner packet length table. |
| [`packet_table.rs`](../../../crates/uo-types/src/packet_table.rs) | Single-owner Ultima Online packet length table calibrated by `ClientVersion`. |
| [`skill_ids.rs`](../../../crates/uo-types/src/skill_ids.rs) | Catalog ids of the skills the shard's code uses today ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| [`tile_rect.rs`](../../../crates/uo-types/src/tile_rect.rs) | A rectangle of tiles. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `body_size.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BODY_SCALE_MIN` | `50` | Minimum allowed mobile body scale percentage. |
| `BODY_SCALE_DEFAULT` | `100` | Default (vanilla) mobile body scale percentage. |
| `BODY_SCALE_MAX` | `250` | Maximum allowed mobile body scale percentage. |
| `BODY_SCALE_GIANT_THRESHOLD` | `135` | Mobiles strictly above this scale percentage are giants (longer reach, stopped by narrow passages). |
| `BODY_SCALE_TINY_THRESHOLD` | `75` | Mobiles strictly below this scale percentage are tiny. |

### `lib.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_PACKET_SIZE` | `0xFFFF` | Maximum legal Ultima Online packet size on the wire (16-bit length field). |
| `SKILL_COUNT` | `58` | Number of legacy skills exposed over the classic `0x3A` wire packet: `0` (Alchemy) to `57` (Throwing), the skill list of clients from Stygian Abyss on. Internal skill storage is a sparse `u16` map governed by `data/skills.toml` ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `SKILL_CAP` | `1000` | Highest base value a skill reaches without a power scroll, in tenths (`100.0`). |
| `SKILL_DECAY_FLOOR` | `700` | Provisional mastery floor (in tenths, `70.0`) above which unused skills gently decay ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `SKILL_TOTAL_CAP` | `7000` | Legacy [RFC-0015](../../rfcs/0015-skills.md) sum cap of a character's base skills, in tenths (`700.0`). Abolished for new gains by [RFC-0046](../../rfcs/0046-original-skills-catalog.md); retained for legacy compatibility and tests. |
| `STAT_CAP` | `225` | Highest sum of a character's three stats (`225`, the classic cap). A stat stops rising once the sum reaches it, unless another stat set to fall makes room ([RFC-0015](../../rfcs/0015-skills.md) phase 2). |
| `STAT_MAX` | `100` | Highest value one stat reaches by use (`100`, before Lord Blackthorn's Revenge). |
| `STAT_FLOOR` | `10` | A stat never falls to or below this value to make room for another. |

### `packet_table.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CREATE_CHARACTER_LENGTH` | `0x68` | Client `0x00` Create Character before `7.0.18.0` (three skill slots). |
| `CREATE_CHARACTER_EXTENDED_LENGTH` | `0x6A` | Client `0x00` / `0xF8` Create Character from `7.0.18.0` (four skill slots). |
| `DROP_REQUEST_LENGTH` | `0x0E` | Client `0x08` Drop Request before `6.0.1.7` (no grid index byte). |
| `DROP_REQUEST_GRID_LENGTH` | `0x0F` | Client `0x08` Drop Request from `6.0.1.7` (grid index byte before the container serial). |
| `ADD_ITEM_TO_CONTAINER_LENGTH` | `0x14` | Server `0x25` Add Item To Container before `6.0.1.7` (no grid index byte). |
| `ADD_ITEM_TO_CONTAINER_GRID_LENGTH` | `0x15` | Server `0x25` Add Item To Container from `6.0.1.7` (grid index byte). |
| `OPEN_CONTAINER_LENGTH` | `0x07` | Server `0x24` Open Container before `7.0.9.0`. |
| `OPEN_CONTAINER_HIGH_SEAS_LENGTH` | `0x09` | Server `0x24` Open Container from `7.0.9.0` (trailing `0x007D`). |
| `WORLD_ITEM_STYGIAN_ABYSS_LENGTH` | `0x18` | Server `0xF3` World Item for `7.0.0.0` up to (excluding) `7.0.9.0`. |
| `WORLD_ITEM_HIGH_SEAS_LENGTH` | `0x1A` | Server `0xF3` World Item from `7.0.9.0` (two trailing zero bytes). |
| `CAPABILITIES_SUBCOMMAND` | `0x4E54` | `0xBF` General Information subcommand that carries the capability handshake in both directions (`0x4E54`, "NT"). Its payload is the bitset as a big-endian `u32`. |
| `CAPABILITIES_PAYLOAD_LENGTH` | `4` | Payload length of the capability subcommand, in bytes (the `u32` bitset). |
| `BODY_SCALE_SUBCOMMAND` | `0x4E55` | `0xBF` General Information subcommand that carries a per-mobile body scale update from server to client (`0x4E55`, "NU"; [RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1). `0x4E54` is already the capability handshake subcommand; `0x4E55` carries the `u32` BE serial followed by the `u16` BE scale percentage. |
| `BODY_SCALE_PAYLOAD_LENGTH` | `6` | Payload length of the body scale subcommand, in bytes (`Serial` 4B BE + `scale_pct` 2B BE). |
| `MIASMA_GREY_SUBCOMMAND` | `0x4E56` | `0xBF` General Information subcommand that tells a client whether its player stands in the miasma's grey, server to client (`0x4E56`, "NV"; [RFC-0017](../../rfcs/0017-shard-client.md) §3, [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1). |
| `MIASMA_GREY_PAYLOAD_LENGTH` | `1` | Payload length of the miasma subcommand, in bytes (`1` in the grey, `0` out of it). |
| `SKILLS_EXT_SUBCOMMAND` | `0x4E57` | `0xBF` General Information subcommand carrying the extended 2-layer skills catalog, progressive-discovery state snapshots/deltas, lock changes, and skill-use requests (`0x4E57`, "NW"; [RFC-0046](../../rfcs/0046-original-skills-catalog.md) Phase C, gated behind `crate::Capabilities::SKILLS_EXT`). |
| `SKILLS_EXT_MAX_CHUNK_BYTES` | `32_768` | Maximum serialized byte size of one `0xBF 0x4E57` catalog chunk packet. |
| `SKILLS_EXT_MAX_DOMAINS` | `64` | Maximum domains allowed in one `0xBF 0x4E57` catalog chunk. |
| `SKILLS_EXT_MAX_SKILLS_PER_CHUNK` | `512` | Maximum skill definitions allowed in one `0xBF 0x4E57` catalog chunk. |
| `SKILLS_EXT_MAX_DEFAULTS_PER_SKILL` | `16` | Maximum GURPS default entries allowed per skill in `0xBF 0x4E57`. |
| `SKILLS_EXT_MAX_STATE_ENTRIES` | `1024` | Maximum entries allowed in one `0xBF 0x4E57` list of skill states or of usable skills. |
| `SKILLS_EXT_MAX_TEXT_BYTES` | `256` | Maximum UTF-8 byte length allowed for any slug, name, engine, or role field in `0xBF 0x4E57`. |
| `UI_UPDATE_SUBCOMMAND` | `0x4E58` | `0xBF` General Information subcommand by which the shard opens, changes and closes windows on a client (`0x4E58`, "NX"; [RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §2). Its length varies. |
| `UI_EVENT_SUBCOMMAND` | `0x4E59` | `0xBF` General Information subcommand by which a client tells what its player did with such a window (`0x4E59`, "NY"; [RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §2). Its length varies. |
| `TEXT_MENU_SUBCOMMAND` | `0x4E5A` | `0xBF` General Information subcommand that lists what may be done with something in the shard's own words, server to client (`0x4E5A`, "NZ"; [RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §3, gated behind `crate::Capabilities::MENU_TEXT`). Its length varies. |
| `BIM_STRUCTURES_SUBCOMMAND` | `0x4E5B` | `0xBF` General Information subcommand carrying parametric BIM-lite structure snapshots and live deltas, server to client (`0x4E5B`; [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5, gated behind `crate::Capabilities::BIM_STRUCTURES`). Its length varies. |
| `FIELD_OF_VIEW_SUBCOMMAND` | `0x4E5C` | `0xBF` General Information subcommand that tells a client how its player sees, server to client (`0x4E5C`; [RFC-0066](../../rfcs/0066-field-of-view.md) §6, gated behind `crate::Capabilities::FIELD_OF_VIEW`). |
| `FIELD_OF_VIEW_PAYLOAD_LENGTH` | `3` | Payload length of the field of view subcommand, in bytes (cone 2B BE + near 1B). |
| `FIELD_OF_VIEW_MAX_CONE` | `360` | The widest cone `0xBF 0x4E5C` may carry, in degrees: all around. |
| `MAP_BASE_SUBCOMMAND` | `0x4E5D` | `0xBF` General Information subcommand that names the land each map of the shard is before the shard sends any of it, server to client (`0x4E5D`; [RFC-0017](../../rfcs/0017-shard-client.md) §3, gated behind `crate::Capabilities::MAP_DEFS`). Its length varies. |
| `MAP_BASE_ENTRY_LENGTH` | `4` | Bytes of one map in `0xBF 0x4E5D` (map 1B + land tile 2B BE + z 1B). |
| `BIM_MAX_CELLS` | `256` | Maximum cells allowed in one `0xBF 0x4E5B` structure snapshot. |
| `BIM_MAX_WALLS` | `512` | Maximum walls allowed in one `0xBF 0x4E5B` structure snapshot. |
| `BIM_MAX_PORTALS` | `512` | Maximum portals allowed in one `0xBF 0x4E5B` structure snapshot. |
| `BIM_MAX_REMOVED_BREACHES` | `64` | Maximum removed breach serials allowed in one `0xBF 0x4E5B` wall-repaired delta. |

### `skill_ids.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CATALOG_LEN` | `262` | How many skills `data/skills.toml` holds: ids run from `0` to one less. `uo-ecsr` refuses any other id; a `uo-world` test keeps this equal to the catalog's length, so adding a skill there means raising it here. |
| `LEGACY_BASE` | `0xFF00` | Where op-log records of the 58-skill era land: an old record's zero-based id `n` is read back as `LEGACY_BASE + n`. Such an id names no catalog skill, and the world takes a gain or a lock for it as changing nothing, so an old log replays to characters whose skills start at zero, as saved snapshots of that era load (the owner's choice, 2026-12-24). |
| `ESPADAS_1M` | `0` |  |
| `ESPADAS_2M` | `1` | `espadas_2m`, Espadas de Duas Mãos (was Swordsmanship). |
| `ADAGAS` | `3` | `adagas_laminas_curtas`, Adagas & Lâminas Curtas: daggers, krysses and knives (was Fencing or Swordsmanship). |
| `MACHADOS_1M` | `4` | `machados_1m`, Machados 1M (was Swordsmanship, or Mace Fighting for the war axe). |
| `MACHADOS_PESADOS` | `5` | `machados_pesados`, Machados Pesados: two-handed axes (was Swordsmanship). |
| `MACAS` | `6` | `macas`, Maças: maces and clubs (was Mace Fighting). |
| `MARTELOS` | `7` | `martelos_guerra`, Martelos de Guerra: war hammers, mauls and hammer picks (was Mace Fighting). |
| `LANCAS` | `8` | `lancas`, Lanças: spears and forks (was Fencing). |
| `ALABARDAS` | `9` | `alabardas_hastes`, Alabardas & Hastes: polearms (was Swordsmanship). |
| `CAJADOS` | `10` | `cajados_combate`, Cajados de Combate: staves (was Mace Fighting). |
| `BRIGA` | `15` | `briga`, Briga: bare hands (was Wrestling). |
| `TATICA_COMBATE` | `26` | `tatica_combate`, Tática de Combate (was Tactics). |
| `ARREMESSO_TATIL` | `36` | `arremesso_tatil`, Arremesso Tátil de Frascos & Cargas (was Throwing). |
| `FURTIVIDADE_SOMBRAS` | `62` | `furtividade_sombras`, Furtividade nas Sombras (was Hiding). |
| `MEDITACAO_FLUXO` | `113` | `meditacao_fluxo`, Meditação & Fluxo Arcano (was Meditation). |
| `BESTIARIO_FERAS` | `149` | `bestiario_feras`, Bestiário: Feras (was Animal Lore, beside Veterinary). |
| `MINERACAO_COMUM` | `154` | `mineracao_comum`, Mineração Comum (was Mining). |
| `CORTE_MADEIRA` | `157` | `corte_madeira`, Corte de Madeira (was Lumberjacking). |
| `FUNDICAO_ACO` | `159` | `fundicao_aco`, Fundição de Aço: smelting (was Mining, at the forge). |
| `FORJA_LAMINAS` | `163` | `forja_laminas`, Forja de Lâminas: the smith's craft (was Blacksmithy). |
| `CARPINTARIA` | `169` | `carpintaria`, Carpintaria (was Carpentry). |
| `ALQUIMIA_AGUA_MAGICA` | `180` | `alquimia_agua_magica`, Alquimia de Água Mágica (was Alchemy). |
| `PRIMEIROS_SOCORROS` | `196` | `primeiros_socorros`, Primeiros Socorros: bandages on people (was Healing). |
| `DIAGNOSTICO_MEDICO` | `197` | `diagnostico_medico`, Diagnóstico Médico (was Anatomy, beside Healing). |
| `DOMA_MONTARIAS` | `202` | `doma_montarias`, Doma de Montarias (was Animal Taming). |
| `VETERINARIA` | `211` | `veterinaria`, Veterinária: bandages on animals (was Veterinary). |
