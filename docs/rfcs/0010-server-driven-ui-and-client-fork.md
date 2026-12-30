# RFC-0010: Server-Driven UI, Authoring Tools and the Shard Client Fork

- **Status:** Accepted (2026-12-22)
- **Owner:** `uo-protocol` (codecs), `uo-ecsr` (UI entities), `uo-world` (UI trees, responses, authoring commands); the shard client fork (client side)
- **Depends on:** RFC-0002 (wire safety), RFC-0004 (projection boundary), RFC-0006 (B2, B5, B6), RFC-0008 (op-log), RFC-0009 (terrain)
- **Amended by:** [RFC-0017](0017-shard-client.md) §7 (replaces §6, the client fork roadmap) and §2 to §6 (what goes into the shard client, raised limits, capability bits, the Rust client track), [RFC-0036](0036-clients-served.md) §4 (§1 and invariant 4: CrossUO is no longer a client kept playable), [RFC-0042](0042-the-only-client-is-dss-client.md) (§1 and invariant 4: no compatibility floor for other clients)

## Context

Most systems here are not OSI-like (limb injuries, body temperature, material quality, polities, contracts), and we are not bound by the old client's ways: the shard ships its own **client soft fork**, based on **Navrey** (`johnpwrs/navrey`, a third-party agent-friendly ClassicUO fork). We control the fork, not Navrey upstream. Legacy surfaces stay as a compatibility floor, not as the design target.

The fork is kept a *soft* fork: shard features live in isolated additions (new packet handlers, new UI renderer, patch fetcher) so Navrey and ClassicUO upstream changes keep merging cleanly. Changes that are useful to everyone (for example fixes to the `0x3F` live map) are offered upstream rather than kept in the fork.

### Client survey (2026-12-09)

| Client | Relevant for this shard | Server-driven? |
| :--- | :--- | :--- |
| **ClassicUO** (upstream) | UltimaLive `0x3F` live map streaming and map sizes, maintained (#1917); standard gumps and OPL | yes |
| **Navrey** (`johnpwrs/navrey`, from ClassicUO, 2026-09) | In-process command engine for agents; has #1917. Base of our soft fork | yes, and extensible in our fork |
| **TazUO** (ClassicUO fork, diverged) | Grid containers, XML gumps with live bindings (`updates="true"`), modern nine-slice windows, Python / Legion scripting, `0xEC` | no: XML and modern gumps are local files and client scripts |
| **CrossUO** (C++, independent) | Web / WASM client, HTTP-streamed client data per shard, art replacer, `--packet-dump`; `0x3F` unverified | partly: data streaming |

### Authoring tools

- **CentrED#** (kaczy93, MIT, maintained in 2026): collaborative map editor. Its own TCP protocol (little-endian; block requests, draw land, insert / delete / move / elevate / hue static, large-scale operations, block subscriptions, undo by packet inversion).
- **UOFiddler:** art, gump art, tiledata, hues, multis and animations in client files.

## Decision

### 1. Two UI tiers

| Tier | Clients | Surface |
| :--- | :--- | :--- |
| **Rich (primary)** | Shard client fork | A declarative UI tree protocol (§2) |
| **Compatibility floor** | ClassicUO, TazUO, CrossUO | Standard gumps (`0xB0` / `0xDD`, replies `0xB1`) and OPL (`0xD6` / `0xDC`), generated from the same UI tree |

> Amended by [RFC-0036](0036-clients-served.md) §4: the compatibility floor is vanilla ClassicUO and its forks, such as TazUO. CrossUO may still connect, but nothing is kept working for it.

> Amended by [RFC-0042](0042-the-only-client-is-dss-client.md): there is no floor for other clients. A window is built for what `dss-client` can draw: classic gumps until it draws the UI tree, then the tree alone, and gameplay may need it.

Every UI is authored once, as a UI tree. A lowering step turns the tree into a legacy gump for clients without the rich tier. Unsupported widgets degrade to text, and lost interactivity is acceptable. Gameplay must never require the rich tier.

### 2. The UI tree protocol (client fork)

- **Model:** a tree of typed nodes (panel, stack and grid layout with anchors, text, image or gump art, nine-slice, progress bar, button, text input, list, item slot, map view), each with a stable node id.
- **Bindings:** a node property can be bound to `(serial, property)`. The server sends compact **value updates** for bound properties, and **tree patches** (insert, remove or replace node by id) for structure. A temperature tick is a few bytes, never a re-sent window.
- **Events:** clicks, inputs and drags come back as `(ui instance, node id, event, payload)`. They enter the tick inbox as commands, are validated against the open UI entity (node exists, UI is `ShownTo` that player), and are logged (RFC-0008, B5).
- **Wire:** one new packet family, negotiated. The client fork announces a capability bitset after `0x91`, and the server never sends rich-tier packets to a client that did not announce them. IDs are registered in `crates/uo-types/src/packet_table.rs` and documented in RFC-0002. Payloads use one compact binary encoding with length limits on every list and string.
- **Server model:** an open UI is an entity with `(ShownTo, player)` and `(Displays, subject)`. Its tree is a pure function of displayed components. The server diffs the new tree against the last one sent and emits patches.
- **Authoring:** UI trees come from data files (RON first; Flecs Script templates are an option once the `flecs_ecs` 4.2 upgrade lands), hot-reloaded in dev. The client fork shows a **designer overlay** in dev builds: node outlines, ids and bindings, plus live reload, so a window is designed against the running shard.

> Amended 2026-12-25 (#407): the first wire version, below, is what a client is written from. It has six kinds of widget, no `(serial, property)` bindings, no separate value updates, and two events, neither with a payload. Where the bullets above, §3, or a rollout list here or in RFC-0017 §7 promise more, that comes with the first window that needs it.
>
> Also amended 2026-12-25 (#407): an open window is not an entity. It is kept with the session, like the containers a client has open (`crates/uo-world/src/windows.rs`), as the tree its client was last sent: what it shows follows from the world alone (invariant 1), and which ones are open ends with the connection, so there is nothing of it to save or replay. An event is checked against that tree. What it does to the world it does through a command, which is logged; the event itself is not. Pages are built in Rust until there are enough of them for data files to pay off.

#### The wire, first version

In `crates/uo-protocol/src/ui_tree.rs`. It may still change until `dss-client` announces `ui_tree`. After that, a new kind of widget, change or event takes a capability bit of its own, because each end refuses what it does not know.

Everything rides in `0xBF`, numbers big-endian. A *text* is its length in bytes (`u16`) and that many bytes of UTF-8. A *widget* is its number (`u16`), its kind (`u8`) and what the kind holds:

| Kind | Widget | Holds |
| :--- | :--- | :--- |
| 1 | column | count `u16`, then that many widgets |
| 2 | row | count `u16`, then that many widgets |
| 3 | text | a text |
| 4 | bar | value `u32`, max `u32` (not 0, no less than the value) |
| 5 | countdown | seconds left `u32`; the client counts down by itself |
| 6 | button | a text |

**`0x4E58` ("NX"), server to client:** op `u8`, window `u32`, then by op:

| Op | Meaning | Holds |
| :--- | :--- | :--- |
| 1 | opens a window, in place of an open one with that number | title (a text), then the outermost widget |
| 2 | changes it | count `u16` (at least 1), then that many changes, applied in order |
| 3 | closes it | nothing |

A change is a `u8` and: `1` replace, a widget that takes the place of the one with its number; `2` insert, parent `u16`, how many come before it `u16`, a widget; `3` remove, number `u16`.

**`0x4E59` ("NY"), client to server:** op `u8`, window `u32`, then: `1` closed, nothing; `2` pressed, the button's number `u16`.

**What a change does.**

- A widget that is replaced or removed takes all it holds with it, and their numbers are free again at once: what takes its place may use them, as a row put in another order does.
- The shard sends only changes that fit the window as the changes before them left it: every number they name is in it, `insert` names a row or column that holds at least as many widgets as are to come before the new one, and the outermost widget is never removed.
- A value that changes is a `replace` of the one widget that shows it. It costs the bytes a value update would, so the client needs no table of bindings.
- A client that gets a change that does not fit, or a packet about a window that it cannot read, closes that window and answers `closed`, so both ends forget it. A change or a close for a window it does not have it ignores: it said `closed` already, and a second one could reach the shard after that window opened again.

**What a client answers.**

- `closed` when the player closes a window; not after op 3, nor when another takes its place. The shard answers a `closed` for a window it has with op 3: it may have opened that window again while the player's word was on its way, and then both ends are left with none.
- `pressed` leaves the window as it is: what follows is the shard's to say.
- The shard ignores an event about a window or a button that is not there: it may have gone while the event was on its way.
- Windows end with the connection.
- A countdown runs by the client's own clock. The shard sends it again when that clock would be a second off, as after a stall in which the shard skipped ticks.

**Limits.** 512 widgets in a window, 8 deep with the outermost, 512 bytes a text, 256 changes a packet, and the 65,535 bytes of any packet: a window too big for one goes as an `open` and the rest as inserts. A number is not 0 and comes once in a window. The shard keeps the window that results from a change to these. The codec, on either end, sees only one packet: it refuses an outermost or inserted widget that breaks them by itself, and any packet with bytes left over.

### 3. Property lists

`0xD6` / `0xDC` remain the hover surface for every client, generated from components. The client fork may render them through the rich tier (bound tooltip nodes).

> Amended 2026-12-25: the first tooltips are built (`crates/uo-world/src/tooltips.rs`, codec in `crates/uo-protocol/src/properties.rs`). They go out as `0xD6` alone, with no `0xDC` before it, and the client's classic tooltip draws them.

- **What it says is what the player's character could tell.** The lines are written from the world for whoever reads them and kept nowhere: the name as RFC-0041 §2 lets it be made out (a shape is "a shape" and nothing else), crimes only for those who know of them (RFC-0027), what a container holds only for who carries it or has it open, and of a monster only what the bestiary holds (RFC-0045 §1). An essence tells its colour to anyone, and its grade and cost to who knows whose it is. Names that are learned (RFC-0038 §4) will hold here too, since the name comes from the same `name_to`.
- **It says what to do with a thing.** What using an item does, the word an NPC listens for, whether the player could tame an animal: nobody should have to know these beforehand.
- **`0x20` in the flags of `0xA9`** turns tooltips on in the client, which from then on asks for one instead of clicking for a name (`0x09`).
- **Client to server, `0xD6`:** the serials it asks about, up to 64. The client asks again on every frame until it is answered, so the shard answers each one: what the player does not see gets a tooltip with no lines, the same whether it is there or not. The wares of a buy gump (RFC-0026 §4) have tooltips too.
- **Server to client, `0xD6`:** `u16` 1, serial, `u16` 0, revision `u32`, then for each line a cliloc number `u32`, its length in bytes `u16` and that many bytes of UTF-16 little-endian, then `u32` 0. The first line is the name. The number is always 1042971 (`~1_NOTHING~`), whose text is its argument, so the shard's own words need no client file.
- **The revision** is a hash of the lines. The shard keeps, for each client, the last 32 things it asked about with the revision it was sent, looks at them once a second, and sends again what changed: a wound, a stack that shrank, a sword that wore. It forgets what the player no longer sees, as the client does.

#### Context menus

What a player can do with what it points at (`crates/uo-world/src/context_menu.rs`, codec in `crates/uo-protocol/src/context_menu.rs`). It is there so that nothing depends on knowing a word or on guessing what a double click does.

- **A menu gives no new power.** What a player also asks aloud is a request of the one it points at, and whether it is answered is decided as for the word (RFC-0052); nobody around hears it, and it costs no breath. Every other entry goes to the system that already does the thing for a double click, a drag or a target, with its refusals, its commands and its messages.
- **A menu is worked out twice**, when it is asked for and when an entry is picked, and nothing of it is kept. A pick of what is no longer on offer, or is grey, does nothing.
- **Grey** is what only waits for the player to come nearer, get off a mount or free a layer. What its character could not tell is not on the menu: a shape in the dark offers what any shape does. Nor is a crime: an innocent cannot be attacked from a menu, only in war mode. It lists only what this player could do, so an animal beyond its skill has no "Tame".
- **`0x08` in the flags of `0xA9`** turns menus on in the client.
- **Client to server:** `0xBF` `0x13` asks for a menu (serial); `0xBF` `0x15` picks an entry (serial, index `u16`).
- **Server to client, classic:** `0xBF` `0x14`: `u16` 2, serial, count `u8`, then for each entry a cliloc number `u32`, its index `u16` and flags `u16` (`1` is grey). The client draws the text it has under that number and shows an error for one it has not, so this form carries only the entries a classic menu has a text for.
- **Server to client, in words:** `0xBF` `0x4E5A` ("NZ"), to a client that announced `menu_text` (bit 10, RFC-0017 §3), in place of the classic form: serial, count `u8`, then for each entry its index `u16`, flags `u16` as above, its length in bytes `u16`, never 0, and that many bytes of UTF-8. It carries every entry. Both forms number the entries alike, and both are answered with `0x15`.
- **The index is the act's own** and stays with it, whatever else is on the menu: a client may bind a key to one. New acts take the next number.
- **Hints**, in the form in words only, in the flags `u16` of an entry; a client may do without them. `2`: what one key does with the thing, on one entry of a menu at most. `4`: whoever it is done to may take it as an attack. `8`: it looks closely at the thing. The high byte is how near the player must stand in tiles, plus one, and `0` when that is not what matters, or when a grey entry waits for something else than that: with a grey one that has it, the client may walk its character there and then pick.
- **One key never spends, hurts or breaks a law.** The entry with flag `2` is the first that can be done, if need be after a walk, and uses nothing up, costs nothing and undoes nothing (`Act::is_harmless`): it asks the price and leaves paying to a choice. It does not lift from an innocent's corpse. It does enter a portal, as the step onto it does. The one blow it strikes is at a creature that fights the player or attacks on sight, and that the player makes out.
- **The words are Portuguese** (#438). `...` at the end says that a target is asked for next.
- With nothing on offer the shard sends no classic menu, and an empty one in words: `dss-client` asks about what its player comes near before any click, and has to tell what is only scenery.

### 4. Map authoring with CentrED#

- `uo-server` gains an optional **CentrED#-compatible authoring listener** (separate port, off by default, admin accounts only). It serves blocks of base + authored + projection, and turns CentrED# edits into **authored-layer commands**: logged, attributable, undoable through the op-log (RFC-0009 §1).
- Designers paint the world **while it runs**, with the same tool they already know. Players see the result through `0x3F` (RFC-0009 §8).
- It lives in a new crate, not in `uo-net`, with its own codec and the same wire-safety rules (bounds checks, length caps, no `unsafe`). The crate catalog and boundary guard are updated when it is added.
- Large-scale operations are applied in bounded chunks per tick, so painting a region never stalls the shard.

### 5. Art pipeline with UOFiddler

- New art (biome transition tiles, mark overlays, UI art) is authored in UOFiddler into client files.
- **The client fork fetches client-data patches from the shard** (HTTP, content-addressed by hash, verified before use), on the model of CrossUO's streamed installs. New art then needs no manual install. Other clients get the same files as a downloadable patch.

### 6. Client fork roadmap (priority order)

Superseded by RFC-0017 §7, which keeps these items and adds raised limits and TazUO cherry-picks. Kept here for history.

1. Start the shard's maps from its own land instead of the install's (needed by RFC-0009; the wire is in RFC-0017 §3).
2. Capability announcement packet, then the UI tree renderer (layout, bindings, patches, events).
3. Agent surface: open UIs (nodes, bindings, values) in `/tmp/cuostate.json` and a `ui <instance> <node> <event>` command, so agents and `uo-smoke` drive the same UI players see (B6).
4. Client-data patch fetching (§5).
5. Terrain field streaming with the shared `project_block` library (RFC-0009 §8).
6. Designer overlay (§2).
7. Grid containers from TazUO, if players ask for them.

## Invariants

1. Every UI, gump and OPL is a projection of components. No gameplay state lives only in a UI.
2. UI events, `0xB1` replies and authoring edits are untrusted: bounds-checked, validated against server state, applied only inside a tick, and logged.
   > Amended 2026-12-25 (#407): what is logged of a UI event is the command it becomes, if it becomes one (§2).
3. Rich-tier and authoring packets are sent only after a capability announcement (rich tier) or an admin login (authoring). Every ID is registered in `packet_table.rs`.
4. Every UI also lowers to a legacy gump. Vanilla ClassicUO, TazUO and CrossUO stay playable.
   > Amended by [RFC-0036](0036-clients-served.md) §4: vanilla ClassicUO and its forks, such as TazUO, stay playable; CrossUO is no longer kept so.
   >
   > Amended by [RFC-0042](0042-the-only-client-is-dss-client.md): a UI needs no legacy gump once `dss-client` draws the UI tree, and only `dss-client` is kept playable.
5. Legacy layout strings are produced only by the lowering step, never by concatenating user-controlled text (escaping happens in one place).

## Alternatives rejected

- **Legacy gumps as the design target:** fixed layouts, full re-sends, no bindings. This is the floor, not the ceiling.
- **TazUO XML gumps:** local files only, with no server channel, and one client only.
- **A separate web UI beside the game:** splits attention and duplicates state. It may come later as one more projection, for spectators or admins.
- **Flecs 4.2 UI addons on the server:** they render in Flecs' own renderer. The server is headless (B6). Flecs Script may still author UI trees as data.
- **A custom map editor from scratch:** CentrED# is maintained, MIT-licensed and known to designers. Speaking its protocol costs one codec.

## Rollout

1. `0xB1` decoder, UI tree model and legacy lowering, ~~`0xD6` / `0xDC`~~ (§3), and a first non-OSI window (body temperature) on vanilla clients.
2. Capability packet and the client fork's UI tree renderer with bindings. The same window, rich tier.
3. CentrED# authoring listener (read-only first: block serving; then edits as commands).
4. Client-data patch fetching, then terrain field streaming.

## Open questions

- UI data format: RON, or Flecs Script templates after the 4.2 upgrade?
- Which CentrED# protocol version to target (CentrED vs CentrED+ fields), and how its accounts map onto shard admin accounts.
- ~~Packet ID range for the rich tier: a dedicated unused ID, or `0xBF` sub-commands.~~ Settled 2026-12-16: `0xBF` subcommands, starting with the capability handshake at `0x4E54` (RFC-0002 item 10).
