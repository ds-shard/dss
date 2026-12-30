<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-data

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Pure-Rust Ultima Online client data readers (UOP, MUL map, statics, tiledata) plus movement Z and line-of-sight resolvers.

## Files

| File | What it is |
| --- | --- |
| [`atlas.rs`](../../../crates/uo-data/src/atlas.rs) | Pictures of the land: a facet, or part of one, drawn from above as a PNG ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §5). |
| [`blob.rs`](../../../crates/uo-data/src/blob.rs) | Thin positional-I/O layer shared by every reader. |
| [`bytes.rs`](../../../crates/uo-data/src/bytes.rs) | Bounds-checked little-endian decoding of in-memory client data. |
| [`cache.rs`](../../../crates/uo-data/src/cache.rs) | Bounded least-recently-used cache for decoded client data blocks. |
| [`carta/compiled.rs`](../../../crates/uo-data/src/carta/compiled.rs) | A whole carta: the leaves of a facet's chunks, its root, and how it is compiled. |
| [`carta/digest.rs`](../../../crates/uo-data/src/carta/digest.rs) | The name of a piece of content: the SHA-256 of its bytes. |
| [`carta/file.rs`](../../../crates/uo-data/src/carta/file.rs) | A carta as a file. |
| [`carta/leaf.rs`](../../../crates/uo-data/src/carta/leaf.rs) | The leaves of a chunk, and the one way to write each. |
| [`carta/lock.rs`](../../../crates/uo-data/src/carta/lock.rs) | The land the shard grows, held to what it was: every place in `LANDS` compiled, against the recipe and the roots written in `data/carta.lock.toml`. |
| [`carta/mod.rs`](../../../crates/uo-data/src/carta/mod.rs) | The Carta: a map as content with a name, compiled from what a generator grows ([RFC-0068](../../rfcs/0068-the-carta-map-format.md)). |
| [`carta/recipe.rs`](../../../crates/uo-data/src/carta/recipe.rs) | What a carta was made of. |
| [`carta/terrain.rs`](../../../crates/uo-data/src/carta/terrain.rs) | A carta under the game, where a generator or a client's files would be. |
| [`client.rs`](../../../crates/uo-data/src/client.rs) | `ClientData`: the facade that ties tiledata, land and statics together and answers the terrain questions the shard asks (tile contents, walk Z, line of sight). |
| [`dungeon/carving.rs`](../../../crates/uo-data/src/dungeon/carving.rs) | What a floor is carved from: rects at a height or along a ramp, and which of them wins a tile. |
| [`dungeon/corridors.rs`](../../../crates/uo-data/src/dungeon/corridors.rs) | The tunnels of a floor: where each opening leaves its rooms, how it bends and climbs, and the branches the grammar adds. |
| [`dungeon/facet.rs`](../../../crates/uo-data/src/dungeon/facet.rs) | A facet made of dungeons, carved or open: each lies where it was placed, and solid void fills the rest. |
| [`dungeon/heights.rs`](../../../crates/uo-data/src/dungeon/heights.rs) | Floor heights where tunnels meet: no two tiles side by side differ by more than a step. |
| [`dungeon/interiors.rs`](../../../crates/uo-data/src/dungeon/interiors.rs) | What a chamber looks like inside ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §6): a stamp names what the place is, and the chamber's name draws one of the forms such a place takes. The manifest alone says how a chamber looks: its walls, its rooms, its water and what lies about are the same every cycle, so people learn the place. Only the ways to the tunnels, which are new each cycle, are cut anew. |
| [`dungeon/manifest.rs`](../../../crates/uo-data/src/dungeon/manifest.rs) | TOML BIM-lite dungeon manifest schema, strict validation, and canonical deterministic hashing. |
| [`dungeon/mod.rs`](../../../crates/uo-data/src/dungeon/mod.rs) | Declarative BIM-lite dungeon manifests, deterministic synthesis, and clash detection ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md)). |
| [`dungeon/niches.rs`](../../../crates/uo-data/src/dungeon/niches.rs) | What widens a tunnel here and there ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §6): niches in its walls, some with something in them. A niche is floor beside the tunnel's own, at its height, and never in its way; it keeps clear of every other room and tunnel, so it opens no way round. |
| [`dungeon/open.rs`](../../../crates/uo-data/src/dungeon/open.rs) | Open floors ([RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) §2): regions of wild ground side by side under one manifest, with places in them and trails between the places. |
| [`dungeon/reach.rs`](../../../crates/uo-data/src/dungeon/reach.rs) | What a carved floor is checked for: every tile that a walk from the hub reaches, and the sight inside each room. |
| [`dungeon/synth.rs`](../../../crates/uo-data/src/dungeon/synth.rs) | Deterministic BIM-lite dungeon synthesizer and clash detection ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §2). |
| [`edits.rs`](../../../crates/uo-data/src/edits.rs) | Map edits made by hand in GUO's world editor (the World tab of `dss-client`). |
| [`error.rs`](../../../crates/uo-data/src/error.rs) | Errors reported by the client-data readers and terrain resolvers. |
| [`lib.rs`](../../../crates/uo-data/src/lib.rs) | Pure-Rust Ultima Online client data readers (UOP, MUL map, statics, tiledata) plus movement Z and line-of-sight resolvers. |
| [`live.rs`](../../../crates/uo-data/src/live.rs) | A block as a running client keeps it, and the hash it compares it by ([RFC-0009](../../rfcs/0009-terrain-cells-biomes.md) §8). |
| [`los.rs`](../../../crates/uo-data/src/los.rs) | Symmetric 3D line of sight (UOnyx `world_has_line_of_sight`, POL ordering). |
| [`map.rs`](../../../crates/uo-data/src/map.rs) | Land blocks: the `map*.mul` cells that give every tile its texture and height. |
| [`matter/catalogue.rs`](../../../crates/uo-data/src/matter/catalogue.rs) | The shard's catalogue of art: what each is there as (`data/matter/`). |
| [`matter/mod.rs`](../../../crates/uo-data/src/matter/mod.rs) | Matter: what is there on a tile, whatever draws it ([RFC-0068](../../rfcs/0068-the-carta-map-format.md) §2). |
| [`overlay.rs`](../../../crates/uo-data/src/overlay.rs) | Copy-on-write terrain edits that shadow a base `TerrainSource` without mutating it. |
| [`path.rs`](../../../crates/uo-data/src/path.rs) | Path finding: the walk a mobile can take from one tile to another, by the same rules as a single step (`ClientData::resolve_step`). |
| [`physics.rs`](../../../crates/uo-data/src/physics.rs) | Movement physics: the Z a mobile lands on when it steps, and whether it fits there. |
| [`places/building.rs`](../../../crates/uo-data/src/places/building.rs) | Building documents ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §3): a drawing a storey, a letter a tile. |
| [`places/drainage.rs`](../../../crates/uo-data/src/places/drainage.rs) | Deterministic integer D8 surface drainage run offline when generating landscapes ([RFC-0067](../../rfcs/0067-one-language-for-places.md) Emenda 1 §4). |
| [`places/floor.rs`](../../../crates/uo-data/src/places/floor.rs) | Floor documents ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §5): the spaces of a floor of the labyrinth that stay where they are, and the ways between them. |
| [`places/landscape.rs`](../../../crates/uo-data/src/places/landscape.rs) | Landscape documents ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §6): hills, waters, grounds, ways, regions and the buildings put there, each a line some tiles wide or an outline. The coast, the woods and the rocks are the seed's. |
| [`places/materials.rs`](../../../crates/uo-data/src/places/materials.rs) | Single table of building materials (`data/places/materials.toml`, [RFC-0067](../../rfcs/0067-one-language-for-places.md) §4). |
| [`places/meaning.rs`](../../../crates/uo-data/src/places/meaning.rs) | The hash of what a document says, whatever way it is written ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §8). |
| [`places/mod.rs`](../../../crates/uo-data/src/places/mod.rs) | One language for buildings, dungeon floors and landscape, and the one reader of it ([RFC-0067](../../rfcs/0067-one-language-for-places.md)). |
| [`places/project.rs`](../../../crates/uo-data/src/places/project.rs) | Projection of a `data/places/` building document into classic UO statics, door leaves, room graph and stair links ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §7). |
| [`places/spans.rs`](../../../crates/uo-data/src/places/spans.rs) | Static multi-span vertical columns for open dungeons and landscapes (`CompactHeightfield` style, [RFC-0067](../../rfcs/0067-one-language-for-places.md) Emenda 1 §1). |
| [`procgen.rs`](../../../crates/uo-data/src/procgen.rs) | Reference procedural generator: seeded fractal value noise turned into UO land and statics. |
| [`rafdonia/bridges.rs`](../../../crates/uo-data/src/rafdonia/bridges.rs) | Bridge planning: where each deck crosses the water, decided once when the generator is built. |
| [`rafdonia/chart.rs`](../../../crates/uo-data/src/rafdonia/chart.rs) | `data/rafdonia/chart.toml`: the ground plan of the city, traced over the plan of Recife of 1906 ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4), and the grid it is worked out into. |
| [`rafdonia/city/art.rs`](../../../crates/uo-data/src/rafdonia/city/art.rs) | The classic client art the city is built of: walls, roofs, floors and furniture, by what they are for. A wall piece stands on the south or the east edge of its tile, as the art is drawn, so the walls of a room's north and west sides stand on the tiles just outside it. |
| [`rafdonia/city/building.rs`](../../../crates/uo-data/src/rafdonia/city/building.rs) | Buildings: what each kind is for, how its rooms are laid out and what stands in them. |
| [`rafdonia/city/canvas.rs`](../../../crates/uo-data/src/rafdonia/city/canvas.rs) | What a district is drawn on: its ground, its rooms and what stands on every tile. |
| [`rafdonia/city/drawn.rs`](../../../crates/uo-data/src/rafdonia/city/drawn.rs) | Buildings drawn by hand from `data/places/` documents ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §3), a letter a tile: where each room is, each door, each piece of furniture and the stairs. |
| [`rafdonia/city/layout.rs`](../../../crates/uo-data/src/rafdonia/city/layout.rs) | From a district's land to its streets, its blocks and the buildings on them ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4). |
| [`rafdonia/city/manifest.rs`](../../../crates/uo-data/src/rafdonia/city/manifest.rs) | `data/rafdonia/city.toml`: what each district is for and what it is built of ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4). |
| [`rafdonia/city/mod.rs`](../../../crates/uo-data/src/rafdonia/city/mod.rs) | The city inside the walls ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): streets, houses, shops, public buildings, squares and gardens, grown from the island's seed and `data/rafdonia/city.toml` on the ground plan of `data/rafdonia/chart.toml`. |
| [`rafdonia/city/outdoors.rs`](../../../crates/uo-data/src/rafdonia/city/outdoors.rs) | What lies between the buildings: squares, gardens, markets, yards, allotments, graveyards and the furniture of the streets. |
| [`rafdonia/city/parcels.rs`](../../../crates/uo-data/src/rafdonia/city/parcels.rs) | What the streets leave of a district's land: the parcels between them, and the blocks one can build on in each ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4). |
| [`rafdonia/city/people.rs`](../../../crates/uo-data/src/rafdonia/city/people.rs) | Who lives in the city ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): whose each building is, where they sleep and where one has room to stand. |
| [`rafdonia/city/plan.rs`](../../../crates/uo-data/src/rafdonia/city/plan.rs) | The plan of a building ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): its rooms, the walls that bound them and what opens each wall. |
| [`rafdonia/city/upstairs.rs`](../../../crates/uo-data/src/rafdonia/city/upstairs.rs) | The storeys above the ground ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): the stairs that go up to them, how they are divided and what stands there. |
| [`rafdonia/core.rs`](../../../crates/uo-data/src/rafdonia/core.rs) | The walled core: thirteen districts on islands cut by rivers and canals, after the plan of Recife of 1906 (a flat city of rivers, canals and bridges). |
| [`rafdonia/mod.rs`](../../../crates/uo-data/src/rafdonia/mod.rs) | Rafdonia ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1): the island facet, generated block by block. |
| [`rafdonia/palette.rs`](../../../crates/uo-data/src/rafdonia/palette.rs) | Tile ids Rafdonia is painted with: classic client art. The walk-relevant flags in the comments were checked against the 7.0.x `tiledata.mul` (`tests/real_assets.rs` checks them again whenever `UO_DATA_DIR` is set); the unit tests build a tiledata with the same flags. |
| [`rafdonia/wilds.rs`](../../../crates/uo-data/src/rafdonia/wilds.rs) | The hills, rivers, mangroves and roads outside the walls, read from `data/places/rafdonia_island.toml` ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §6). |
| [`statics.rs`](../../../crates/uo-data/src/statics.rs) | Static blocks: the `staidx*.mul` / `statics*.mul` records of the items baked into the map. |
| [`terrain.rs`](../../../crates/uo-data/src/terrain.rs) | The block-granular terrain seam: anything that can produce land and static blocks. |
| [`testdata.rs`](../../../crates/uo-data/src/testdata.rs) | Builders for synthetic client-data images used by the unit tests. |
| [`tiledata.rs`](../../../crates/uo-data/src/tiledata.rs) | `tiledata.mul` reader: flags, heights and names of every land and static tile. |
| [`uop.rs`](../../../crates/uo-data/src/uop.rs) | Reader for UOP (`MYP\0`) archives, the container format of Ultima Online client data. |
| [`writer.rs`](../../../crates/uo-data/src/writer.rs) | Offline writers: serialise any `TerrainSource` (files, a generator, an overlay on top of either) back into the files the client and `crate::ClientData::open` read. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `atlas.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HEAD` | `16` | Highest Z over the ground that `Cut::Rooms` draws: a person's height. |

### `blob.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_WHOLE_FILE_BYTES` | `64 * 1024 * 1024` | Largest file that is loaded into memory in one piece (`tiledata.mul` is about 3 MiB). |

### `carta/compiled.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SIDE` | `LAND_BLOCK_SIDE as u16` | Tiles across a block. |

### `carta/file.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAGIC` | `*b"DSCARTA\0"` |  |
| `LEAF_LINE` | `40` | Bytes of a leaf's line in the table. |
| `CHUNK_LINE` | `8` | Bytes of a chunk's line. |
| `MAX_LEAF_BYTES` | `4 * 1024 * 1024` | The longest leaf read, compressed or not. The longest the shard grows takes some 20 KiB. |

### `carta/leaf.rs`

| Number | Value |
| --- | --- |
| `MATTER` | `*b"MATR"` |
| `LOOK` | `*b"LOOK"` |

### `carta/mod.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CHUNK_SIDE` | `32` | Tiles across a chunk: four blocks of the client, two cells of the shard's grid ([RFC-0035](../../rfcs/0035-spatial-grid-cells.md)). |
| `CHUNK_BLOCKS` | `CHUNK_SIDE / crate::map::LAND_BLOCK_SIDE as u16` | Blocks across a chunk. |
| `FORMAT` | `2` | The way leaves, roots and files are written. It is part of every recipe: change it with any of them. |

### `carta/terrain.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CHUNKS_KEPT` | `64` | Chunks kept as they were read. `crate::ClientData` keeps blocks, so this only has to spare reading a chunk again for the next of its sixteen blocks. |

### `client.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DEFAULT_BLOCK_CACHE_SIZE` | `4096` | Decoded land blocks kept per facet (a block is 8×8 tiles; 4096 blocks ≈ 0.8 MiB). |
| `FACET_SLOTS` | `6` | Number of facets a client data set can describe (`Facet::Felucca..=Facet::TerMur`). |

### `dungeon/corridors.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LONG_TUNNEL` | `90` | Tunnels at least this long, from door to door, bend more than once. |
| `STRAY` | `14` | How far a long tunnel strays from the line between its doors, at most. |
| `FALL_DEPTH` | `3` | How many tiles of a collapsed tunnel's length fell in. |

### `dungeon/heights.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BOTTOMLESS` | `i32::MIN / 2` | Lower than any floor, with room to spare for sums. |

### `dungeon/interiors.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LEAST_SIDE` | `48` | Chambers smaller than this on a side stay bare. |
| `CLEARING` | `12` | Clear floor round the middle, where nests, ways down and the Monument stand. |
| `PORTAL_CLEARING` | `4` | Clear floor round a place a portal may stand on. |
| `WAY` | `2` | Half the width of the way from a tunnel to the middle. |
| `LONGEST` | `(3, 2)` | How much longer than the straight walk the one from a tunnel to the middle may be: three times for every two. |
| `CAVE` | `120` | A cave this big is worth a way to it. |
| `STALAGMITES` | `[0x08E0, 0x08E1, 0x08E4, 0x08E5, 0x08E7, 0x08E9, 0x08EA]` |  |
| `MUSHROOMS` | `[ 0x0D0C, 0x0D0D, 0x0D0E, 0x0D0F, 0x0D10, 0x0D11, 0x0D12, 0x0D13, ]` |  |
| `FERNS` | `[0x0C9F, 0x0CA0, 0x0CA2, 0x0CA4]` |  |
| `BONES` | `[0x0ECA, 0x0ECB, 0x0ECC, 0x0ECD, 0x0ECE, 0x0ED2]` |  |
| `WEBS` | `[0x0EE3, 0x0EE4, 0x0EE5, 0x0EE6]` |  |
| `GRAVES` | `[0x0ED4, 0x0ED5, 0x1165, 0x1167, 0x1169, 0x116B]` |  |
| `CAMP` | `[ 0x0E3C, 0x0E3D, 0x0E7E, 0x0FAE, 0x0E77, 0x0F34, 0x0F36, 0x1039, ]` | Crates, barrels, hay and sacks: what goblins carry home. |
| `WORKSHOP` | `[0x0E3E, 0x0E3F, 0x0FAE, 0x0E77, 0x0B22, 0x0B24]` | Crates and barrels, and a lamp to dig by. |
| `BRAZIERS` | `[0x0E31]` |  |
| `STATUES` | `[0x139A, 0x139B, 0x1224, 0x1225]` |  |

### `dungeon/manifest.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_PERMILLE` | `1000` | Maximum legal value for any permille density/ratio/transmission field (`1000` = 100%). |
| `MAX_NARROW_WIDTH` | `2` | Maximum legal width for a narrow passage (`NarrowPassage`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md)/[RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md)). |
| `MAX_BASE_LIGHT` | `30` | Maximum UO ambient light level (`0` = bright daylight, `30` = pitch dark). |
| `DEFAULT_ACOUSTICS_PERMILLE` | `500` | Default space acoustic damping/resonance ratio (`500` = 50%). |
| `DEFAULT_SOUND_TRANSMISSION_PERMILLE` | `500` | Default opening sound transmission ratio (`500` = 50%). |
| `HASH_SCHEMA_VERSION` | `1` | Canonical hash schema version tag for domain separation. |
| `FNV_OFFSET_BASIS` | `0xcbf2_9ce4_8422_2325` | FNV-1a 64-bit offset basis. |
| `FNV_PRIME` | `0x0000_0100_0000_01b3` | FNV-1a 64-bit prime. |

### `dungeon/niches.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LEAST_LENGTH` | `24` | Tunnels shorter than this have none. |
| `FROM_THE_END` | `8` | Niches keep this far from the ends of their stretch of tunnel. |
| `APART` | `3` | Clear rock between a niche and anything else. |

### `dungeon/open.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `OPEN_FLOOR_VERSION` | `1` | The version of what `OpenFloor` grows. Raise it whenever a manifest and a seed come to give another floor ([RFC-0068](../../rfcs/0068-the-carta-map-format.md) §1). |
| `ROCK` | `[0x00DC, 0x00DD, 0x00DE, 0x00DF]` | The face of a cliff (land, `IMPASSABLE`; what mountains are made of, so it is mined). |
| `GRAVES` | `[0x1165, 0x1166, 0x1167, 0x1168]` | Gravestones (static, `IMPASSABLE`). |
| `CACTI` | `[0x0D25, 0x0D26, 0x0D27, 0x0D28]` | Cacti (static, `IMPASSABLE`). |
| `CLIFF_Z` | `20` | Least Z of a cliff: nobody steps onto one, whatever its tiles' flags. |
| `CLIFF_CLEARANCE` | `2` | Tiles of ground between a cliff and any place or trail: a tile next to a cliff slopes up to it. |
| `RIM` | `12` | The rim of the floor is cliff, at least this wide and at most `RIM_SPREAD` wider. |
| `RIM_SPREAD` | `12` |  |
| `EDGE` | `RIM + RIM_SPREAD + CLIFF_CLEARANCE` | How near the edge of the floor a place or a trail may come: past the rim. |
| `STRETCH` | `96` | About how long a stretch of a trail runs before it bends, in tiles. |
| `SWAY` | `28` | How far to the side of the straight line a bend may lie, in tiles. |
| `BORDER_SWAY` | `42` | How far the border between two regions may lie from where the manifest puts it. |
| `RUIN_SECTOR` | `48` | Side of the squares that hold a ruin each, at most, and how many of a hundred do. |
| `RUIN_PERCENT` | `30` |  |
| `RUIN_STANDING` | `60` | Percentage of a ruin's outline still standing. |
| `CELL` | `64` | Tiles per side of a cell of the index of places and trails. |

### `dungeon/reach.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `RECT_INDEX_CELL` | `64` | Tiles per side of a `RectIndex` cell. |

### `dungeon/synth.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SYNTH_SCHEMA_VERSION` | `6` | Schema version tag folded into `SynthesizedDungeon::derivation_hash`. |
| `ECHO_HASH_SCHEMA_VERSION` | `1` | Canonical hash schema version tag for `CycleEchoSummary::echo_hash`. |
| `SPLITMIX_INC` | `0x9E37_79B9_7F4A_7C15` | SplitMix64 increment constant (golden ratio). |

### `edits.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FORMAT` | `1` | The only version of the project and block files there is. |
| `MAX_STATICS` | `1024` | The most statics of a block the client reads (`MapLoader.cs`); the ones after them would stop people on the shard and show nowhere. |

### `live.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LAND_HEADER_BYTES` | `4` | Bytes of a land block's header, which clients neither hash nor are sent. |
| `LAND_CELL_BYTES` | `LAND_BLOCK_BYTES - LAND_HEADER_BYTES` | Bytes of a block's 64 land cells. |
| `STATICS_READ` | `1024` | Statics of a block a client reads; it leaves out any after them. |

### `los.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `EYE_HEIGHT` | `16` | Height of a mobile's eyes above the Z it stands on. |
| `MAX_LOS_RANGE` | `40` | Largest X or Y distance at which line of sight is ever granted (provisory 2x vision range). |

### `map.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LAND_BLOCK_BYTES` | `196` | Size of one land block: a 4-byte header followed by 64 three-byte cells. |
| `LAND_BLOCK_SIDE` | `8` | Edge of a land block, in tiles. |
| `LAND_CELLS` | `64` | Number of cells in a land block. |

### `matter/catalogue.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LINE` | `95` | How wide a line of ids may be. |

### `matter/mod.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SIDE` | `crate::map::LAND_BLOCK_SIDE as u8` | Tiles across a block. |

### `path.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DEFAULT_PATH_NODES` | `1024` | A node budget for one search: enough to walk round a house. A search costs about 3 µs per expanded node in a release build (measured on open ground with walls), so this budget is about 3 ms, all of it spent when the goal cannot be reached. Searches for many mobiles belong off the tick or under a per-tick budget. |

### `physics.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_STEP_HEIGHT` | `2` | Largest height a single step may climb. |
| `MOBILE_HEIGHT` | `16` | Vertical room a mobile needs above the surface it stands on. |
| `LEAP_CLEARANCE` | `10` | How high above its feet a leaping mobile draws them up: what ends below that is leapt over. |
| `WALK_BLOCK` | `Body::BLOCK` | The object occupies space a mobile cannot share. |
| `WALK_SURFACE` | `Body::SURFACE` | The object can be stood on at full height. |
| `WALK_BRIDGE` | `Body::BRIDGE` | The object can be stood on at half its height (stairs, raised floors). |

### `places/drainage.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `D8_OFFSETS` | `[ (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), ]` | Eight neighbor offsets `(dx, dy)` in clockwise order starting north (N, NE, E, SE, S, SW, W, NW). |
| `D8_WEIGHTS` | `[10, 7, 10, 7, 10, 7, 10, 7]` | Integer slope weight per direction: `10` for cardinals, `7` for diagonals (approx. `10 / sqrt(2)`). |

### `places/landscape.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WIDEST` | `80` | The widest a line may be. |
| `HIGHEST` | `60` | The highest a hill may be. |

### `places/mod.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FORMAT` | `1` | The format of the documents this reader knows. |

### `places/project.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STAIR_RISE` | `(STOREY as i32) / 4` | Elevation rise per stair step (`STOREY / 4 = 5` Z). |
| `STAIR_STEPS` | `4` | Number of steps per flight. |
| `SIGN_STATIC_ID` | `0x0B95` | Classic wooden wall sign static id emitted for `S` tiles. |
| `MAX_MAP_Z` | `127` | Maximum Z coordinate a classic UO map can hold. |

### `procgen.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HEIGHT_RANGE` | `1024` | Height units produced by `FractalTerrain::height` lie in `0..HEIGHT_RANGE`. |
| `WATER_Z` | `-5` | Z of every water cell (the sea level of the Britannia maps). |

### `rafdonia/bridges.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `GATE_DECK` | `5` | Lanes of a gate deck. |
| `MAX_SHIFT` | `24` | How far a deck may move from its place on the chart. |
| `MAX_SPAN` | `170` | Longest stretch of water (and wall) one deck spans: the rivers are wide. |
| `GATE_APRON` | `3` | Tiles of wild ground a gate deck reaches out over before the wall. |

### `rafdonia/chart.rs`

| Number | Value |
| --- | --- |
| `DISTRICT_BITS` | `0x0F` |
| `WARD_SHIFT` | `4` |

### `rafdonia/city/art.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `GRANITE_EDGE` | `[222, 220, 221, 223]` |  |
| `WEATHERED_EDGE` | `[489, 488, 490, 491]` |  |
| `TAN_EDGE` | `[271, 270, 272, 273]` |  |
| `WHITE_EDGE` | `[698, 697, 699, 700]` |  |
| `BRICK_EDGE` | `[105, 107, 106, 108]` |  |
| `ROOF_STEP` | `3` | Z a roof rises by from one tile to the next. |
| `FLOOR_PAVERS` | `[1305, 1306, 1307, 1308]` | Floors, four variants each. |
| `FLOOR_SANDSTONE` | `[1317, 1318, 1319, 1320]` |  |
| `FLOOR_BRICK` | `[1250, 1250, 1250, 1250]` |  |
| `FLOOR_BLUE` | `[1262, 1263, 1264, 1265]` |  |
| `FLOOR_RED` | `[1272, 1273, 1274, 1275]` |  |
| `FLOOR_DARK_WOOD` | `[1199, 1200, 1203, 1204]` |  |
| `FLOOR_LIGHT_WOOD` | `[1228, 1230, 1233, 1235]` |  |
| `STAIR_BLOCK` | `0x0738` | A block of wooden stairs, and the four steps that go on it, by the way they go up: north, west, south and east. Each is 5 high. |
| `STAIRS` | `[0x0739, 0x073A, 0x073B, 0x073C]` |  |
| `FLOOR_ABOVE` | `1305` |  |
| `COUNTER_EW` | `0x0B3E` | A counter that runs east to west, and one that runs north to south. 6 high. |
| `COUNTER_NS` | `0x0B3D` |  |
| `COUNTER_Z` | `6` |  |
| `TABLES` | `[0x0B34, 0x0B36]` | Tables, stools to go round them, and chairs that look north, east, south and west. |
| `STOOLS` | `[0x0A2A, 0x0A2B]` |  |
| `ALTAR` | `0x1216` |  |
| `BREADS` | `[0x103B, 0x103C, 0x0993]` | What lies on a baker's, a tavern's, a tailor's and a grocer's counter. |
| `MUGS` | `[0x09EE, 0x099B, 0x09C7]` |  |
| `CLOTHS` | `[0x0F95, 0x0F97, 0x0F99, 0x0F9B]` |  |
| `GROCERIES` | `[0x0993, 0x103B, 0x09CC, 0x0C7B]` |  |
| `BOTTLES` | `[0x0F0B, 0x0F0C, 0x0F07, 0x0F09]` |  |
| `LAMP_POSTS` | `[0x0B20, 0x0B22, 0x0B24]` |  |
| `STATUES` | `[ 0x139A, 0x139B, 0x139C, 0x139D, 0x1224, 0x1225, 0x1226, 0x1227, ]` |  |
| `HEDGE` | `0x0C8F` |  |
| `FLOWERS` | `[0x0C83, 0x0C85, 0x0C86, 0x0C88, 0x0CC1]` |  |
| `FERNS` | `[0x0C9F, 0x0CA0, 0x0CA1, 0x0CA2, 0x0CA3, 0x0CA4]` |  |
| `LILY` | `0x0D09` |  |
| `RUSHES` | `[0x0CB7, 0x0CB8]` | Cattails. |
| `CYPRESS` | `&[0x0CFE]` |  |
| `FRUIT_TREES` | `[ &[0x0D94, 0x0D95], &[0x0D98, 0x0D99], &[0x0D9C, 0x0D9D], &[0x0DA4, 0x0DA5], ]` |  |
| `WOODEN_FENCE` | `[0x0863, 0x0864, 0x0865]` | A fence along a north or south side, along an east or west one, and its corner. |
| `IRON_FENCE` | `[0x0821, 0x0822, 0x0823]` |  |
| `GRAVESTONES` | `[0x0ED4, 0x0ED5, 0x1165, 0x1167, 0x1169, 0x116B]` |  |
| `ANCHOR` | `0x14F7` |  |
| `NETS` | `[0x0DC8, 0x0DC9, 0x0DCA]` |  |
| `FOUNTAINS` | `[0x1731, 0x19C3]` | The sixteen pieces of a fountain in stone and in sandstone, from the first id, and where each goes from the fountain's middle. |

### `rafdonia/city/building.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HALL` | `1` | The room one walks into. |
| `WING` | `15` | The room in the wing; those at the back come after `HALL` and before it. |

### `rafdonia/city/canvas.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STOREY` | `20` | Z a storey rises by. |
| `OUTDOORS` | `0` | No room: outdoors. |
| `ROOMS` | `16` | Rooms a building may have. |
| `OWN` | `1` |  |
| `SOLID` | `1 << 1` |  |
| `KEPT` | `1 << 2` |  |
| `OPEN_SOUTH` | `1 << 3` |  |
| `OPEN_EAST` | `1 << 4` |  |
| `GABLE` | `1 << 5` | A gable stands over this wall: a door here would open under it. |

### `rafdonia/city/layout.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `RING` | `6` | Width of the street round the square. |
| `ESPLANADE` | `4` | Open ground round a fort. |
| `SETBACK` | `3` | Rows of garden before a house set back from the street. |

### `rafdonia/city/mod.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BLOCK` | `8` | Block side of the core. |
| `STOREY` | `canvas::STOREY as i8` | Z from the floor of a storey to that of the next. |

### `rafdonia/city/parcels.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PROMENADE` | `4` | Width of the open band along the water. |
| `STREETS` | `[4, 4, 3, 3]` | Streets that cut a parcel, by how late they are cut. |
| `LEAST_BLOCK` | `9` | Least side of a block. |
| `HALVINGS` | `3` | How many times a part is halved at most, to see whether shorter blocks cover more of it. |
| `WORTH_HALVING` | `112` | Percentage more that two halves have to cover than the whole does. |
| `PASSAGE` | `3` | Tiles between two blocks of the same part. |

### `rafdonia/city/people.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STANDS` | `12` | Most tiles to stand on that a room or a square lists. |

### `rafdonia/city/upstairs.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STEPS` | `4` | Steps from a storey to the next. |
| `RISE` | `STOREY / STEPS` | Z a step rises by. |

### `rafdonia/core.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SIDE` | `1200` | Side of the walled core, in tiles. |
| `WALL_THICKNESS` | `2` | Thickness of the city wall on the outer edge of the core. |
| `MOAT_WIDTH` | `12` | Width of the moat inside the wall. |
| `INNER` | `WALL_THICKNESS + MOAT_WIDTH` | Districts start this far inside the core edge. |

### `rafdonia/mod.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `RAFDONIA_VERSION` | `2` | The version of what `RafdoniaTerrain` grows. Raise it whenever its documents and a seed come to give another island ([RFC-0068](../../rfcs/0068-the-carta-map-format.md) §1). |
| `ISLAND_SIDE` | `2400` | Side of the island's square, in tiles. A facet must be at least this big on both axes. |
| `CORE_SIDE` | `core::SIDE as u16` | Side of the walled core, in tiles. |
| `DISTRICT_COUNT` | `13` | Number of districts in the core, numbered `1..=DISTRICT_COUNT`. |
| `PLAZA_DISTRICT` | `1` | The district that holds the Dimensional Plaza. |
| `MIASMA_GREY_THRESHOLD` | `128` | Miasma at and above which a cell is grey: the ground is grey there and the shard dims and greys the view of whoever stands in it. |
| `BOULDERS` | `palette::BOULDERS` | Graphics of the boulders on the wild ring's rocky ground, where ore is mined. |
| `CENTER` | `ISLAND_SIDE as i32 / 2` | Island-local tile of the island's centre. |
| `CORE_MIN` | `CENTER - core::SIDE / 2` | Island-local tile of the core's north-west corner. |
| `SHORE_RADIUS` | `1100` | Mean radius of the coastline. |
| `COAST_WARP` | `96` | Largest displacement of the coastline by its warp noise. |
| `BEACH_WIDTH` | `8` | Width of the beach inside the coastline. |
| `MIASMA_BAND` | `150` | The miasma starts rising this far inside the coastline... |
| `MIASMA_RAMP` | `64` | ...and reaches its full strength over this many tiles. |
| `BIPRON` | `(800, 2240)` | Centre of Bipron, island-local, on the south coast where the wild ring is widest: the miasma swells inland around it. |
| `BIPRON_RADIUS` | `330` | Reach of Bipron's miasma from its centre. |
| `RELIEF_Z` | `8` | Highest Z of the rolls of the open plain. |
| `RELIEF_SHARE` | `3` | Of the height of a hill, the share its rolls add at most: one in this many. |
| `RELIEF_RAMP` | `64` | Hills flatten to Z 0 over this many tiles towards the wall and the beach. |
| `PLAZA_HALF` | `24` | Half side of the Dimensional Plaza around the seed of district 1. |
| `RUIN_SECTOR` | `64` | Ruins are placed one per square of this many tiles at most. |
| `RUIN_PERCENT` | `22` | Percentage of sectors that hold a ruin. |
| `RUIN_STANDING` | `70` | Percentage of a ruin's outline still standing. |
| `MANGROVE_PERMILLE` | `[110, 100]` | Trees, and rushes besides, per thousand tiles of mangrove. |
| `PALM_PERMILLE` | `14` | Palms per thousand tiles of sand. |
| `REEF_PERMILLE` | `450` | Rocks per thousand tiles of reef. |
| `GATE_CLEARANCE` | `12` | Tiles round a gate's deck where nothing stands. |
| `TREE_PERMILLE` | `100` | Trees per thousand forest tiles. |
| `BOULDER_PERMILLE` | `60` | Boulders per thousand rocky tiles. |
| `HERB_PERMILLE` | `15` | Herbs per thousand meadow tiles. |

### `rafdonia/palette.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WATER` | `[0x00A8, 0x00A9, 0x00AA, 0x00AB]` | Sea, canals, rivers and the moat (land, `IMPASSABLE \| WET`). |
| `SAND` | `[0x0016, 0x0017, 0x0018, 0x0019]` | The beach (land). |
| `GRASS` | `[0x0003, 0x0004, 0x0005, 0x0006]` | Meadows of the wild ring (land). |
| `FOREST` | `[0x00C4, 0x00C5, 0x00C6, 0x00C7]` | Forest floor of the wild ring (land). |
| `DIRT` | `[0x0071, 0x0072, 0x0073, 0x0074]` | Rocky ground of the wild ring, where boulders are mined (land). |
| `ASH` | `[0x0245, 0x0246, 0x0247, 0x0248]` | The grey ground of the miasma perimeter (land, the "cave" floor). |
| `COBBLES` | `[0x03E9, 0x03EA, 0x03EB, 0x03EC]` | City streets inside the walls (land). |
| `FLAGSTONE` | `[0x0201, 0x0202, 0x0203, 0x0204]` | The Dimensional Plaza (land). |
| `WALL` | `[0x0080, 0x0081, 0x0082]` | The city wall (static, `IMPASSABLE \| WALL`, height 22). One piece for every side until an art pass picks oriented pieces; walking does not care. |
| `DECK` | `[0x04A9, 0x04AA, 0x04AB, 0x04AC]` | Bridge decks (static, `SURFACE`, height 0). |
| `TREES` | `[0x0CCA, 0x0CCB, 0x0CCC, 0x0CCD]` | Trees of the forests (static, `IMPASSABLE`, height 20). |
| `BOULDERS` | `[0x1363, 0x1364, 0x1365, 0x1366]` | Boulders of the rocky ground (static, `IMPASSABLE`, height 2..3). |
| `HERBS` | `[0x18DF, 0x18E9, 0x18E1, 0x18E5]` | Herbs of the meadows: mandrake, ginseng, garlic, nightshade (static, no flags). |
| `RUINS` | `[0x0277, 0x0278, 0x0279, 0x027A]` | Ruined walls in the wild ring (static, `IMPASSABLE \| WALL`, height 3..5). |
| `PALMS` | `[0x0C95, 0x0C95, 0x0C96, 0x0C95]` | Palms of the sands (static, `IMPASSABLE`, height 20). |
| `RUSHES` | `[0x0CB7, 0x0CB8, 0x0CB7, 0x0CB8]` | What grows between the trees of the mangroves (static, no flags). |

### `rafdonia/wilds.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SIDE` | `ISLAND_SIDE as i32` |  |
| `STEP` | `8` | Tiles between two points the height of the land is worked out at. |
| `POINTS` | `SIDE / STEP + 1` | Points on a side. |
| `VALLEY` | `48` | The land comes down to a river's bank over this many tiles. |
| `FREE` | `64` | `Lie::ease` where the land may be as high as it likes. |

### `statics.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STATIC_INDEX_ENTRY_BYTES` | `12` | Size of one `staidx{N}.mul` entry. |
| `STATIC_TILE_BYTES` | `7` | Size of one `statics{N}.mul` record. |
| `MAX_STATIC_BLOCK_BYTES` | `1024 * 1024` | Largest static block the reader decodes; the largest block of the 7.0.116.0 data is about 7 KiB, so anything above this is corrupt. |
| `STATIC_BLOCK_EMPTY` | `u32::MAX` | `lookup` value of a block that holds no static. |

### `tiledata.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LAND_TILE_COUNT` | `0x4000` | Number of land tiles every `tiledata.mul` defines. |
| `TILES_PER_GROUP` | `32` | Tile records stored in each group; every group starts with a 4-byte header. |
| `TILE_NAME_BYTES` | `20` | Bytes reserved for each tile name. |
| `LAND_GROUPS` | `LAND_TILE_COUNT / TILES_PER_GROUP` |  |
| `GROUP_HEADER_BYTES` | `4` |  |
| `LEGACY_LAND_RECORD` | `4 + 2 + TILE_NAME_BYTES` | Land record before 7.0.9.0: 32-bit flags, texture id, name. |
| `MODERN_LAND_RECORD` | `8 + 2 + TILE_NAME_BYTES` | Land record since 7.0.9.0: 64-bit flags, texture id, name. |
| `LEGACY_STATIC_RECORD` | `4 + 13 + TILE_NAME_BYTES` | Static record before 7.0.9.0: 32-bit flags followed by 13 attribute bytes and the name. |
| `MODERN_STATIC_RECORD` | `8 + 13 + TILE_NAME_BYTES` | Static record since 7.0.9.0: 64-bit flags followed by 13 attribute bytes and the name. |
| `AMBIGUOUS_LENGTHS` | `428_032 + 146 * 1_188` | The only file length that fits both layouts (146 legacy or 82 modern static groups). |

### `uop.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_UOP_BLOCK_BYTES` | `64 * 1024 * 1024` | Largest block, stored or inflated, that the reader materialises. It bounds the memory a corrupt length field can make the reader allocate. |
| `DEFAULT_CHUNK_CACHE_SIZE` | `8` | Default number of inflated chunks kept per archive. |
| `HEADER_BYTES` | `32` |  |
| `TABLE_BLOCK_HEADER_BYTES` | `12` |  |
| `TABLE_ENTRY_BYTES` | `34` |  |
| `MAGIC` | `*b"MYP\0"` |  |
| `FLAG_STORED` | `0` | Table flag of a payload stored verbatim. |
| `FLAG_ZLIB` | `1` | Table flag of a zlib-deflated payload. |

### `writer.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `UOP_BLOCKS_PER_CHUNK` | `4096` | Land blocks per `map{N}LegacyMUL.uop` chunk (`0xC4000` bytes), as in the client's files. |
| `UOP_TABLE_CAPACITY` | `1000` | Entries per UOP block table written by `write_map_uop`. |
| `UOP_VERSION` | `5` |  |
| `UOP_SIGNATURE` | `0xFD23_EC43` |  |
| `UOP_FIRST_TABLE` | `0x200` | Offset of the first block table: the header is padded to 512 bytes like the client's files. |
| `UOP_TABLE_HEADER_BYTES` | `12` |  |
| `UOP_TABLE_ENTRY_BYTES` | `34` |  |
