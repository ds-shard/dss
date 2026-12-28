<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-protocol

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Safe, bounds-checked Ultima Online binary packet codec.

## Files

| File | What it is |
| --- | --- |
| [`bim_structures.rs`](../../../crates/uo-protocol/src/bim_structures.rs) | Parametric BIM-lite building snapshots and deltas over `0xBF 0x4E5B` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §5). |
| [`codec.rs`](../../../crates/uo-protocol/src/codec.rs) | Safe big-endian / mixed-endian binary reader and writer for UO packets. |
| [`context_menu.rs`](../../../crates/uo-protocol/src/context_menu.rs) | Context menus ([RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §3): the client asks what may be done with what its player points at, the server lists it, and the client says what was picked. All of it rides in `0xBF`. |
| [`effects.rs`](../../../crates/uo-protocol/src/effects.rs) | Visual effect wire packets: `0x70` (28 bytes) and `0xC0` (36 bytes, hued/render mode). |
| [`gump_answers.rs`](../../../crates/uo-protocol/src/gump_answers.rs) | `0xB1` (dynamic): what a player answered a gump with ([RFC-0028](../../rfcs/0028-gathering-and-crafting.md)): the button, the switches that are on and the texts it typed. |
| [`lib.rs`](../../../crates/uo-protocol/src/lib.rs) | Safe, bounds-checked Ultima Online binary packet codec. |
| [`live_map.rs`](../../../crates/uo-protocol/src/live_map.rs) | New land for a running client: UltimaLive's `0x3F` and `0x40` ([RFC-0009](../../rfcs/0009-terrain-cells-biomes.md) §8). |
| [`packets.rs`](../../../crates/uo-protocol/src/packets.rs) | Typed Ultima Online wire packets covering Login, Game Handshake, Movement, Speech, and Gumps. |
| [`party.rs`](../../../crates/uo-protocol/src/party.rs) | What a player and the server say about a party: `0xBF` sub `0x06`, both ways ([RFC-0030](../../rfcs/0030-secure-trade-and-parties.md) §3). |
| [`pet_names.rs`](../../../crates/uo-protocol/src/pet_names.rs) | `0x75` (35 bytes): the player types a new name on the health bar of a pet ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §6). |
| [`properties.rs`](../../../crates/uo-protocol/src/properties.rs) | `0xD6`, tooltips ([RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §3): the client asks for those of what its player points at, and the server answers each with its lines, the name first. |
| [`shard_ext.rs`](../../../crates/uo-protocol/src/shard_ext.rs) | Shard-extension `0xBF` subcommands ([RFC-0017](../../rfcs/0017-shard-client.md) §3, [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1, [RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1, [RFC-0066](../../rfcs/0066-field-of-view.md) §6). |
| [`skills_ext.rs`](../../../crates/uo-protocol/src/skills_ext.rs) | Extended 2-layer skills wire protocol (`0xBF` subcommand `0x4E57`, "NW"; [RFC-0046](../../rfcs/0046-original-skills-catalog.md) Phase C). |
| [`text_commands.rs`](../../../crates/uo-protocol/src/text_commands.rs) | What the client asks for with a `0x12` text command. |
| [`ui_tree.rs`](../../../crates/uo-protocol/src/ui_tree.rs) | Windows the shard draws on the client ([RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §2): a tree of widgets, what changes in it, and what the player does with it. All of it rides in `0xBF`, for sessions that negotiated `Capabilities::UI_TREE`. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `bim_structures.rs`

| Number | Value |
| --- | --- |
| `KIND_SNAPSHOT` | `0x01` |
| `KIND_PORTAL_STATE` | `0x02` |
| `KIND_WALL_BREACH` | `0x03` |
| `KIND_WALL_REPAIRED` | `0x04` |
| `KIND_STRUCTURE_REMOVED` | `0x05` |
| `KIND_CELL_ATMOSPHERE` | `0x06` |
| `KIND_STAIRS_SYNC` | `0x07` |

### `context_menu.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ASK_SUBCOMMAND` | `0x0013` | `0xBF` sub `0x13`, from the client: the menu of a serial, please. |
| `MENU_SUBCOMMAND` | `0x0014` | `0xBF` sub `0x14`, from the server: a menu, each entry the number of a text. |
| `PICK_SUBCOMMAND` | `0x0015` | `0xBF` sub `0x15`, from the client: the entry picked. |
| `WHOLE_NUMBERS` | `2` | The form of `0x14` whose text numbers are whole; the older one counts them from 3,000,000. |
| `GREY` | `0x01` | The flag of an entry that shows and cannot be picked, in both forms. |
| `FIRST` | `0x02` | The flags of a `Hint`, in the form in words only. |
| `HOSTILE` | `0x04` |  |
| `LOOK` | `0x08` |  |

### `live_map.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LIVE_LAND_BYTES` | `192` | Bytes of the land of a block, without its header: 64 cells of a little-endian tile id and a z. |
| `LIVE_STATIC_BYTES` | `7` | Bytes of one static of a block, as in `statics{N}.mul`. |
| `LIVE_HASHES` | `25` | Hashes in an answer: the 5×5 blocks around the one asked for. |
| `LIVE_SHARD_NAME_MAX` | `27` | Longest shard name `LiveMap::Shard` carries; the byte after it ends the string. |
| `HEADER` | `15` | Bytes before the payload of any `0x3F`. |
| `COMMAND_STATICS` | `0x00` |  |
| `COMMAND_MAPS` | `0x01` |  |
| `COMMAND_SHARD` | `0x02` |  |
| `COMMAND_HASHES` | `0xFF` |  |
| `MAP_BYTES` | `9` | Bytes of one map in `LiveMap::Maps`. |

### `packets.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STAT_LOCK_SUBCOMMAND` | `0x001A` | `0xBF` subcommand a client sends when a stat's lock arrow changes (`0x1A`): a stat byte and a lock byte. |
| `EXTENDED_STATS_SUBCOMMAND` | `0x0019` | `0xBF` subcommand of the extended stats a server sends (`0x19`); its type byte says which. |
| `STAT_LOCKS_TYPE` | `2` | Type of `EXTENDED_STATS_SUBCOMMAND` that carries the stat locks (`2`). |
| `TARGET_OBJECT` | `0` | `0x6C` cursor type of a target that asks for an object (`0x00`). |
| `TARGET_GROUND` | `1` | `0x6C` cursor type of a target that also takes a spot on the ground (`0x01`). |
| `TARGET_CANCEL_FLAGS` | `3` | `0x6C` flags byte of a cancelled target (Escape in the client). |
| `HEALTHBAR_POISON` | `1` | `0x17` bar color: green, poisoned. Its value is the poison level plus one, `0` for none. |
| `HEALTHBAR_YELLOW` | `2` | `0x17` bar color: yellow, invulnerable. Its value is `1` or `0`. |
| `TRADE_OPEN` | `0` | `0x6F` action of the window that opens a trade (ModernUO `DisplaySecureTrade`). |
| `TRADE_CLOSE` | `1` | `0x6F` action that closes a trade window, and that a client sends to cancel. |
| `TRADE_CHECK` | `2` | `0x6F` action that updates the accept boxes, and that a client sends to tick its own. |
| `TRADE_GOLD` | `3` | `0x6F` action a client sends with the gold it offers from its bank. |
| `TRADE_OPEN_LEN` | `47` | Length of the `0x6F` that opens a trade window. |
| `TRADE_UPDATE_LEN` | `17` | Length of a `0x6F` that closes or updates a trade window. |
| `TRADE_NAME_WIDTH` | `30` | Width of the partner's name in the `0x6F` that opens a trade window. |
| `STATUS_COMPACT` | `0x00` | `0x11` status version with no details: name and hits only (another mobile's bar). |
| `STATUS_WITH_DETAILS` | `0x05` | `0x11` status version the shard writes for the player's own bar. |
| `STATUS_NAME_WIDTH` | `30` | Width of the name in `0x11`. |
| `PAPERDOLL_TEXT_WIDTH` | `60` | Width of the text in `0x88`. |
| `PAPERDOLL_REQUEST_BIT` | `0x8000_0000` | `0x06` serial bit that asks for the player's own paperdoll. |
| `PAPERDOLL_WAR_MODE` | `0x01` | `0x88` flag: the mobile is in war mode. |
| `PAPERDOLL_CAN_LIFT` | `0x02` | `0x88` flag: the viewer may take items off the paperdoll. |
| `SKILL_LIST_WITH_CAPS` | `0x02` | `0x3A` type of the full skill list with caps (ModernUO `SkillUpdate`). |
| `SKILL_UPDATE_WITH_CAP` | `0xDF` | `0x3A` type of one skill's update with its cap (ModernUO `SkillChange`). |
| `STATUS_REQUEST_PATTERN` | `0xEDED_EDED` | The pattern every `0x34` starts with. |
| `MOBILE_ITEM_HUE_FLAG` | `0x8000` | Bit `0x8000` of an item graphic in `0x78`: on clients before `7.0.33.1` it says a hue follows. |
| `WORLD_ITEM_AMOUNT_FLAG` | `0x8000_0000` | `0x1A`: serial bit that says an amount follows the graphic. |
| `WORLD_ITEM_GRAPHIC_INC_FLAG` | `0x8000` | `0x1A`: graphic bit that says a graphic increment byte follows. |
| `WORLD_ITEM_MULTI_GRAPHIC` | `0x4000` | `0x1A`: the lowest graphic ClassicUO treats as a multi. |
| `WORLD_ITEM_DIRECTION_FLAG` | `0x8000` | `0x1A`: `x` bit that says a direction byte follows; also the bound on `x` in both layouts. |
| `WORLD_ITEM_HUE_FLAG` | `0x8000` | `0x1A`: `y` bit that says a hue follows. |
| `WORLD_ITEM_FLAGS_FLAG` | `0x4000` | `0x1A`: `y` bit that says a flags byte follows; with the hue bit, the bound on `y`. |
| `WORLD_ITEM_TYPE_ITEM` | `0x00` | `0xF3`: the data type of an item (`0x02` is a multi). |
| `MAX_WARE_NAME` | `254` | Longest ware name a `0x74` carries: its length byte also counts the closing NUL. |
| `OPEN_CONTAINER_HIGH_SEAS_TRAILER` | `0x007D` | `0x24`: what clients `>= 7.0.9.0` read after the gump id (ModernUO writes `0x7D`). |

### `party.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PARTY_SUBCOMMAND` | `0x0006` | `0xBF` subcommand of everything about parties (`0x06`), both ways. |
| `PARTY_ADD` | `0x01` | Party command: add a member (from a client), or the member list (from the server). |
| `PARTY_REMOVE` | `0x02` | Party command: remove a member, both ways. |
| `PARTY_TELL` | `0x03` | Party command: a private message to one member, both ways. |
| `PARTY_SAY` | `0x04` | Party command: a message to the whole party, both ways. |
| `PARTY_CAN_LOOT` | `0x06` | Party command from a client: whether members may loot its corpse. |
| `PARTY_INVITE` | `0x07` | Party command from the server: an invitation from a leader. |
| `PARTY_ACCEPT` | `0x08` | Party command from a client: accepts a leader's invitation. |
| `PARTY_DECLINE` | `0x09` | Party command from a client: declines a leader's invitation. |

### `pet_names.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `NAME_WIDTH` | `30` | Bytes of the name in a `0x75`. |

### `properties.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ANY_TEXT` | `1_042_971` | The client's text `~1_NOTHING~`. |
| `PROPERTIES_MAX_ASKED` | `64` | Most tooltips one `0xD6` asks for. `dss-client` asks for 15 and leaves the rest to its next. |

### `skills_ext.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WIRE_SKILL_STATE_BYTES` | `11` | Fixed byte length of one encoded `WireSkillState` record. |
| `FACTOR_BPS_MAX` | `10_000` | Fixed-point denominator for GURPS default factors (`100%`). |
| `NO_PARENT_SENTINEL` | `u16::MAX` | Sentinel encoding `parent_id: None` on the wire. |
| `C2S_REQUEST_CATALOG` | `0x01` | Client -> Server opcodes under `0xBF 0x4E57`. |
| `C2S_REQUEST_STATE` | `0x02` |  |
| `C2S_SET_LOCK` | `0x03` |  |
| `C2S_USE_SKILL` | `0x04` |  |
| `S2C_CATALOG_UP_TO_DATE` | `0x00` | Server -> Client opcodes under `0xBF 0x4E57`. |
| `S2C_CATALOG_CHUNK` | `0x01` |  |
| `S2C_STATE_SNAPSHOT` | `0x02` |  |
| `S2C_STATE_DELTA` | `0x03` |  |
| `S2C_USABLE` | `0x04` |  |
| `MIN_DOMAIN_BYTES` | `6` |  |
| `MIN_SKILL_BYTES` | `16` |  |
| `MIN_DEFAULT_BYTES` | `4` |  |

### `text_commands.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `TEXT_COMMAND_USE_SKILL` | `0x24` | `0x12` command type of a skill used from the skill window or a macro: the text is the zero-based skill id, a space and `0` (`"21 0"` for Hiding). |
| `TEXT_COMMAND_OPEN_DOOR` | `0x58` | `0x12` command type of the client's own "open door", from a macro or as it walks into one: the door is the one before the player. |

### `ui_tree.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `UI_MAX_NODES` | `512` | Most widgets a window may have, and so any part put into one. |
| `UI_MAX_DEPTH` | `8` | Most widgets one inside the other, the outermost included. |
| `UI_MAX_TEXT` | `512` | Longest text of a widget or a title, in bytes of UTF-8. |
| `UI_MAX_CHANGES` | `256` | Most changes to a window in one packet. |
| `OPEN` | `1` | Server op: a window opens, or another takes the place of the one with its number. |
| `CHANGE` | `2` | Server op: parts of an open window change. |
| `CLOSE` | `3` | Server op: a window closes. |
| `REPLACE` | `1` | Change: a widget, with all it holds, takes the place of the one with its number. |
| `INSERT` | `2` | Change: a widget goes into a row or a column. |
| `REMOVE` | `3` | Change: a widget goes, with all it holds. |
| `CLOSED` | `1` | Client op: the player closed the window. |
| `PRESSED` | `2` | Client op: the player pressed a button. |
| `COLUMN` | `1` |  |
| `ROW` | `2` |  |
| `TEXT` | `3` |  |
| `BAR` | `4` |  |
| `COUNTDOWN` | `5` |  |
| `BUTTON` | `6` |  |
