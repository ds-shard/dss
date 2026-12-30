# RFC-0017: The Shard Client: a ClassicUO Soft Fork Now, a Rust Client Next

- **Status:** Proposed
- **Owner:** the shard client (client side); `uo-protocol` and `uo-types` (shared codec and limits); `uo-world` (capability gating)
- **Depends on:** RFC-0002 (wire safety), RFC-0006 (B6), RFC-0009 (terrain), RFC-0010 (UI tiers, capability bitset, patch fetching), RFC-0015 (skills), RFC-0016 (status)
- **Amends:** [RFC-0010](0010-server-driven-ui-and-client-fork.md) §6 (the client fork roadmap, replaced by §7 below)
- **Amended by:** [RFC-0036](0036-clients-served.md) §4 (§1 and invariant 2: CrossUO is no longer a client kept playable), [RFC-0042](0042-the-only-client-is-dss-client.md) (§1, §5 and invariant 2: the only client is `dss-client`), [RFC-0047](0047-headless-client-core-and-dynamapper-renderer.md) (§1 e §7: trilha B em Rust volta a ser direção ativa como core headless compartilhado e base de avaliação de renderer Bevy/UODynamapper)

## Context

RFC-0010 settled that the shard ships its own client soft fork based on Navrey. This RFC says what goes into that client and in which order. The fork takes the best of TazUO, Navrey and five newer community projects, changes only what helps this shard, raises the vanilla limits the shard is going to hit, and puts a modern GUI where it pays off.

"Modern GUI" needs a hard constraint stated first. **GPUI** (Zed's GPU UI framework, split out of Zed into its own repository on 2026-12-09; Apache-2.0; macOS, Windows, Linux, experimental web) is a Rust library. ClassicUO, Navrey and TazUO are C# on FNA. GPUI cannot be grafted onto them. Using GPUI therefore means a Rust client, and a Rust client is also what the server's own crates (`uo-protocol`, `uo-types`) make cheap.

### Survey (2026-12-12)

| Project | What it is | License | What we take | How |
| :--- | :--- | :--- | :--- | :--- |
| **ClassicUO** | Reference C# / FNA client | BSD-2 | The base of track A, via Navrey | Code |
| **Navrey** (`johnpwrs/navrey`) | ClassicUO fork with an in-process command engine (`/tmp/cuocmd`, `/tmp/cuolog`), continuously written `/tmp/cuostate.json` and `/tmp/cuoworld.json`, headless mode, door-aware route planning; ClassicUO itself touched in only a handful of places | BSD-2 | The base of track A; the "few isolated directories" discipline; the agent surface | Code |
| **TazUO** (`PlayTazUO/TazUO`) | Diverged ClassicUO fork: grid containers and highlighting, reworked journal, cooldown and buff bars, tooltip overrides, controller support, TTF fonts, Python / Legion scripting, built-in auto loot and vendor helpers, multi-profile launcher | BSD-2 | Grid containers, journal, buff and cooldown bars, TTF fonts, controller support, launcher profiles. Not the scripting or auto loot (§4) | Cherry-picked code |
| **anima-client** (`uotavern/anima-client`) | Rust client: sans-IO headless core (protocol, world state, A*, Observation/Action contract), `.mul`/`.uop` asset reader, NDJSON bridge for external brains, Tauri desktop shell, PixiJS renderer with WebGPU and WebGL2; v0.6, validated against ServUO | MIT or Apache-2.0 | The shape of track B: sans-IO core, asset crate, versioned Observation/Action contract, spectator port. Its asset reader is a candidate dependency | Code or ideas |
| **UOTerm** (`PikkonMG/UOTerm`) | Rust headless client for agents: HTTP API, MCP server (`observe`, `say`, `move_to`), TOML personas and goals, a "populate" mode running many sessions from a manifest, a shared view-rules crate used by an egui window and a WASM web page | AGPL-3.0 | The MCP tool surface, persona files and populate mode as a load-test idea | Code, client crates only (§8) |
| **UOMapWeaver** (`UOCursedSouls/UOMapWeaver`) | .NET 10 / Avalonia map tool: `map*.mul` ⇄ BMP terrain and altitude, procedural statics, map region copy, UOP pack and extract, custom map sizes up to 24000 × 20000 | GPL-3.0, plugin exception | A desktop tool beside CentrED# for making new facets and checking large maps in the client | Used as a separate tool |
| **uo-offline** (`Klein187/uo-offline`) | ModernUO with a PlayerBots system (weighted behaviors, waypoint graph, daily population curve, 500+ bots online) plus stock ClassicUO and Razor, packaged for Linux, Steam Deck and Windows | GPL-3.0 | Evidence that a populated world can run its bots server-side without clients; Linux and Steam Deck packaging as a target | Ideas |
| **UOnyx** (`abnr/UOnyx`) | Private repository: a C server with Lua scripting and a Godot client speaking a reduced packet set | None published | Nothing yet; the reduced-packet idea is worth a conversation with its author | Ask first |
| **GPUI** + `gpui-component` | Rust GPU UI framework; component kit with virtual lists, data tables, docks, Markdown, charts, accessibility | Apache-2.0 | The windowing and UI layer of track B | Dependency |

The protocol and asset details of anima-client, UOTerm and UOMapWeaver were read from their READMEs on 2026-12-12; nothing in them was verified against this shard yet.

## Decision

### 1. Two tracks, one protocol

| | Track A: the ClassicUO fork | Track B: the Rust client |
| :--- | :--- | :--- |
| Language | C# / FNA (ClassicUO via Navrey) | Rust |
| Purpose | A playable shard client soon, with raised limits and the rich UI tier | The long-term client: shares the server's codec, runs headless for agents and tests, GPUI for windows. Scope is the client machinery and the classic assets, not OSI's game systems (§9) |
| Starts | Now | After track A renders the rich UI tier (§6) |
| Ends | When track B reaches gameplay parity for this shard's systems | Never, it becomes the client |

Both tracks speak the same wire protocol and announce the same capability bits (§3). The server never knows which track a session runs, only which bits it announced. Vanilla ClassicUO, TazUO and CrossUO stay playable at the vanilla limits (RFC-0010 invariant 4).

> Amended by [RFC-0036](0036-clients-served.md) §4: vanilla ClassicUO and its forks, such as TazUO, stay playable at the vanilla limits; CrossUO is no longer kept so.

> Amended by [RFC-0042](0042-the-only-client-is-dss-client.md): neither track is the shard's client. It is `dss-client`, which is GUO with the shard's features and takes over from track A; track B stays an idea, and no vanilla client is kept playable.

### 2. Limits the shard raises

Each raised limit is a capability bit. Without the bit, the server clamps to the vanilla value.

| Limit | Vanilla | Shard target | What changes |
| :--- | :--- | :--- | :--- |
| Skills | 58 (`SKILL_COUNT`) | Up to 255 | Skill names, groups and icons come from a shard patch (RFC-0010 §5), not `skills.mul`. `0x3A` already carries a `u16` id. Server: `SKILL_COUNT` becomes a per-session cap |
| Skill and stat values | 100.0 skill, 225 stat cap | Data-driven | Already `u16` on the wire and in the database, and vanilla clients show values above 100.0 (power scrolls) and the cap the server sends in `0x11`. No capability bit |
| View range | 18, `0xC8` clamped by the client (24 in ClassicUO, to verify in the fork) | 24 to 32 | Client clamp and draw distance; server `DEFAULT_AOI_RANGE` becomes per session, and a pair of mobiles uses the smaller of their two ranges (below). Cost is bandwidth and server AOI work, measured before raising |
| Facets and map sizes | 6 facets with built-in sizes | Server-declared facets, sizes and land | UltimaLive's `0x3F` command `0x01` for number and sizes, and `map_defs` (§3) for the land they start from |
| Character slots | 5 (`CHARACTER_SLOTS`); vanilla clients show up to 7 | Server-declared | Up to 7 needs no bit: `0xA9` already carries the count. More than 7 needs the selection screen relaid, behind `slots_ext` |
| Names and labels | 30-byte name fields, Latin-1 in `0x11` and `0x88` | Unicode names | New packets inside the capability family; old packets keep the 30-byte form |
| Graphic, body and hue ids | `u16` on the wire | Unchanged for now | Raising them touches every item and mobile packet; deferred until art needs it (open question) |
| Packet size | 64 KiB | Unchanged | A window too big for one packet goes in several (RFC-0010 §2) |

**Mixed view ranges.** RFC-0014 keeps seeing mutual: the shard never shows A to B without showing B to A. That rule stays. When two sessions have different ranges, the pair uses the smaller one, so a player at 32 and a player at 18 see each other at 18 tiles or less. A wider range then never shows one player something the other cannot see back; the extra tiles show terrain, items and mobiles that are not sessions with a shorter range. The arrival and departure code keeps one range check per pair, now with `min(range_a, range_b)` in place of `DEFAULT_AOI_RANGE`.

### 3. Capabilities

RFC-0010 §2 introduced a capability bitset sent after `0x91`. This RFC names the first bits. The bitset travels as `0xBF` subcommand `0x4E54` in both directions (RFC-0002 item 10).

| Bit | Name | Meaning |
| :--- | :--- | :--- |
| 0 | `ui_tree` | Renders the windows the shard sends in `0xBF` `0x4E58` and answers in `0x4E59` (RFC-0010 §2) |
| 1 | `map_defs` | Makes its copy of the shard's maps from the land the shard names in `0xBF` `0x4E5D`, not from the maps of its install (below) |
| 2 | `patches` | Fetches content-addressed client-data patches |
| 3 | `skills_ext` | Accepts the extended 2-layer skills catalog and progressive-discovery state/deltas via `0xBF 0x4E57` ([RFC-0046](0046-original-skills-catalog.md) Phase C) |
| 4 | `view_ext` | Accepts a view range above 18 |
| 5 | `unicode_names` | Accepts the Unicode name packets |
| 6 | `agent_surface` | Exposes state and commands to a local agent (§5) |
| 7 | `slots_ext` | Accepts more than 7 character slots |
| 8 | `body_scale` | Draws mobiles at the scale the shard sends in `0xBF` `0x4E55` (RFC-0041 §1) |
| 9 | `miasma_grey` | Draws the world without colour while the shard says so in `0xBF` `0x4E56` (below) |
| 10 | `menu_text` | Draws context menus whose entries are words, `0xBF` `0x4E5A` (RFC-0010 §3) |
| 11 | `bim_structures` | Draws the buildings the shard sends in `0xBF` `0x4E5B` (RFC-0065 §5) |
| 12 | `field_of_view` | Darkens what its player does not see, by the `0xBF` `0x4E5C` the shard sends (RFC-0066 §6) |

The server records the announced bits on the session, clamps every limit for missing bits, and logs the set once per login. It answers with the announced bits it uses, so a shard that has not built a feature yet leaves that bit off and the client keeps the vanilla behaviour for it.

**The shard's own maps (bit 1).** UltimaLive's `0x3F` already declares the maps: command `0x01` carries how many there are, which, and their sizes, and `dss-client` takes up to 127 of them, none larger than its own map 0. What it lacks is the land they start from. The client copied the maps of its install, so a new player's copy was Britannia until the shard had sent the land around them, and the world map showed Britannia wherever they had not been. With the bit, the shard sends `0xBF` subcommand `0x4E5D` between commands `0x02` and `0x01` of `0x3F`: 5 bytes and then 4 for each map, `[map, land tile (2, BE), z (1, signed)]`. The client fills each of those maps with that one tile, with no statics, and reads no map of its install. It keeps the copy between sessions, and makes it anew when the tile, the height or the size it is told of is not the one it was made with. The tile is that of the north-western corner of the map: the sea round the island, the rock round a floor. A client without the bit is sent nothing new and works as before.

**The miasma's grey (bit 9).** `0xBF` subcommand `0x4E56` ("NV"), server to client, is 6 bytes: `[0xBF, 0x00, 0x06, 0x4E, 0x56, grey]`. `grey` is `1` while the player stands in the grey of RFC-0033 §1 and `0` out of it; any other value or length is malformed. A session starts out of the grey and is told of each change: a step, a teleport, a shove or a throw, a change of facet, an antidote that starts or runs out. So a player who logs in inside the grey gets a `1`, always after the capability answer, and one who logs in outside gets nothing. What the client was told holds for the whole connection: entering the world again sends only a difference, and the client forgets it only when it announces its bits on a new connection. The end of an antidote is told at the next light check, up to 5 seconds late. The dimming (`0x4F`, `0x4E`) is the same for every client, with or without the bit.

### 4. What the shard client leaves out

Client-side automation (TazUO's auto loot, auto buy and sell, Python and Legion scripts; Razor) is not shipped in either track. On this shard automation belongs to the agents the server already plans for (RFC-0006 B6, RFC-0007), where it is visible, rate-limited and logged. Players who want macros get them from the server-driven UI, not from client scripts the server cannot see. Vanilla clients with Razor still connect; the server does not try to detect them.

### 5. Agents and the headless client

The long-term goal of about 200 AI-driven mobiles is met server-side: they are mobiles in the world, not client sessions, the same way uo-offline runs hundreds of bots inside ModernUO. A client per AI mobile would multiply sockets, AOI work and memory for nothing.

The headless client exists for three other uses:

- **Smoke and load tests.** `uo-smoke` moves onto track B's headless core, and a "populate" mode (the idea from UOTerm) logs in hundreds of scripted sessions to measure the server at the 100-player target.

  > Amended by [RFC-0042](0042-the-only-client-is-dss-client.md): `uo-smoke` and `uo-bench` keep their own `WireClient`; nothing waits for track B.

- **External agents.** A versioned Observation/Action contract (anima-client's idea), over NDJSON and as MCP tools (UOTerm's idea), lets an outside model play a character the way a player does.
- **The agent surface in track A.** Navrey's state and command files, extended with open UIs (RFC-0010 §6 item 3), until track B replaces them.

### 6. Track B architecture

| Crate | Role | Source |
| :--- | :--- | :--- |
| `uo-protocol`, `uo-types` | The server's existing codec and limits, extended to encode client packets and decode server packets | This repository |
| `client-core` | Sans-IO world state, movement prediction, pathing, the Observation/Action contract | New, shaped like anima-core |
| `client-assets` | `.mul` / `.uop` readers and shard patches | anima-assets if it fits, otherwise new |
| `client-render` | Isometric world renderer on `wgpu`: atlases, hues as a palette lookup in the shader, lighting, depth sorting | New |
| `client-ui` | GPUI windows: the rich UI tier, journal, paperdoll, containers, skills, chat; built on `gpui-component` | New |
| `client-headless` | Core plus net, no window; NDJSON bridge and MCP server | New |

GPUI draws quads, paths, text and atlas sprites but does not expose custom shaders. The world view needs them (hue lookups, light maps), so the world is drawn by `client-render` and shown inside a GPUI window. Whether GPUI can show an external `wgpu` texture without a copy is the first spike; if it cannot, the fallback is GPUI for windows over a `wgpu` world pass in the same OS window, and egui stays a second fallback. Every view rule (what a gump shows, how a container sorts) lives in `client-core` so the GPUI client, the headless client and a later web build share it, as UOTerm does with its view crate.

Sharing `uo-protocol` means a packet layout is written once and tested once for both directions, and the wire tests already pinned on the server cover the client.

### 7. Track A changes, in order

This replaces RFC-0010 §6.

1. Map definitions: `0x3F` command `0x01` and `map_defs` (§3). ClassicUO upstream has no `0x10` map definition packet, as this list said before.
2. Capability packet with bits 0 to 7, then the UI tree renderer (layout, bindings, patches, events).
3. Agent surface: open UIs in `/tmp/cuostate.json` and a `ui <instance> <node> <event>` command.
4. Client-data patch fetching, then the skills patch (bit 3).
5. View range, Unicode names and more character slots (bits 4, 5 and 7).
6. TazUO cherry-picks: grid containers, journal, buff and cooldown bars, TTF fonts, controller support, launcher profiles.
7. Terrain field streaming (RFC-0009 §8) and the designer overlay.
8. Linux and Steam Deck builds, following uo-offline's packaging.

### 8. Licenses

The shard is a community hobby project and its owner prefers copyleft (decided 2026-12-12).

- **Client code** (track A's fork and track B's `client-*` crates) is AGPL-3.0-or-later. Code from ClassicUO, Navrey, TazUO (BSD-2), anima-client (MIT or Apache-2.0), UOTerm (AGPL-3.0) and GPL-3.0 projects may be copied or translated into it, keeping each project's notices.
- **Server crates** stay MIT OR Apache-2.0 and take no copyleft code. The client may depend on them (`uo-protocol`, `uo-types`); they never depend on client crates.
- **Unlicensed code** (UOnyx today) is not copied until its author publishes a license.

### 9. Track B scope

Track B ports the client machinery and the classic assets: `.mul` / `.uop` readers, hues, art, gumps art, animations, multis, map and statics, the isometric renderer with depth sorting and lights, movement and pathing, effects, text, sound and music, containers, drag and drop, targeting and the legacy gump renderer. It does not port OSI's game systems (spell tables, abilities, OSI-specific windows, assistant features): this shard's systems reach the client through the server-driven UI tree (RFC-0010).

## Invariants

1. Every raised limit and every non-vanilla packet sits behind a capability bit; without it the server clamps or stays silent.
2. Vanilla ClassicUO, TazUO and CrossUO stay playable at vanilla limits.
   > Amended by [RFC-0036](0036-clients-served.md) §4: vanilla ClassicUO and its forks; CrossUO is no longer kept playable.
   >
   > Amended by [RFC-0042](0042-the-only-client-is-dss-client.md): only `dss-client` is kept playable.
3. Track A changes live in isolated directories, so Navrey and ClassicUO upstream merges stay routine.
4. Neither track ships EA client data. Patches carry only content the shard made.
5. Licenses follow §8: copyleft code goes only into client code, never into server crates, and unlicensed code goes nowhere.
6. The client is untrusted (RFC-0002): capability bits widen what the server sends, never what it accepts without validation.

## Alternatives rejected

- **TazUO as the base.** It no longer merges upstream ClassicUO and its features are spread through the code; cherry-picking a few onto Navrey is cheaper than rebasing a diverged fork.
- **GPUI inside ClassicUO.** Different language and runtime; there is no bridge worth maintaining.
- **A GPUI-only client now.** Months of rendering and UI work before the shard has the systems to show in it. Track A gives players a client while track B grows.
- **anima-client as track B's base.** Its core is the right shape, but its renderer is JavaScript and its protocol code duplicates `uo-protocol`. We take its structure and possibly its asset crate, not the whole client.
- **A Godot client** (as in UOnyx or the Godot ClassicUO port). A second engine and scripting language beside Rust, for no gain over `wgpu` plus GPUI.
- **One client per AI mobile.** See §5.

## Rollout

1. Track A items 1 and 2, with the RFC-0010 rollout's first rich window.
2. Track B spike: GPUI window showing a `wgpu` world texture, and `uo-protocol` encoding client packets.
3. `client-headless` replaces the smoke client's login and walk; populate mode measures 100 sessions.
4. Track A items 3 to 6 as shard systems need them.
5. Track B reaches parity for character creation, movement, mobiles in view, skills and status, then replaces track A for new players.

## Open questions

- Can GPUI show an external `wgpu` texture without a copy, on all three desktop platforms?
- Fork anima-core or build `client-core` on `uo-protocol`? Leaning to the second, borrowing the Observation/Action contract.
- When do graphic and hue ids above `0xFFFF` become necessary, and which packets would carry them?
- Is a browser build worth it (GPUI's web target, or `wgpu` on WebGPU), given anima-client dropped its WASM client?
- Would UOnyx's author share its reduced packet set, and under which license?
