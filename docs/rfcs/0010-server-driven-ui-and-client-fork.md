# RFC-0010: Server-Driven UI (Gumps, Property Lists) and the Navrey Client Fork

- **Status:** Proposed
- **Owner:** `uo-protocol` (codecs), `uo-ecsr` (UI entities), `uo-world` (layout, responses); Navrey fork (client side)
- **Depends on:** RFC-0004 (projection boundary), RFC-0006 (B2, B5, B6), RFC-0008 (op-log), RFC-0009 (terrain streaming)

## Context

Most systems in this shard are not OSI-like: limb injuries, body temperature, material quality, polities, contracts. The OSI paperdoll, status bar and skill window cannot show them. UO gives the server two generic surfaces that every client renders:

- **Gumps** (`0xB0`, and `0xDD` compressed): a layout string plus a text table. The client replies with `0xB1` (button, checked switches, text entries).
- **Object property lists** (`0xD6`, revision hash `0xDC`): the rich tooltip of any item or mobile.

Today `uo-protocol` can encode `0xDD`, but it cannot decode `0xB1`, and it has no `0xD6` / `0xDC`.

### Client survey (2026-12-09)

| Client | Relevant for this shard | Server-driven? |
| :--- | :--- | :--- |
| **ClassicUO** (upstream) | UltimaLive `0x3F` live map streaming, actively maintained (#1917 chunk-reload fix; `0x10` server map definitions); standard gumps and OPL | yes |
| **Navrey** (our fork, from ClassicUO, 2026-09) | In-process command engine (`/tmp/cuocmd`, `/tmp/cuostate.json`, `/tmp/cuoworld.json`) for agents; has the #1917 fix; lacks `0x10` map definitions | yes |
| **TazUO** (ClassicUO fork, diverged) | Grid containers (search, bands), XML gumps with live `{hp}`-style bindings, modern nine-slice gumps, Python / Legion scripting, `0xEC` KR equip packet | **no**: its XML and modern gumps are local files and client scripts; the server cannot send them |
| **CrossUO** (C++, independent) | Web / WASM client, HTTP-streamed client data (per-shard VFS installs), art replacer, `--packet-dump`; `0x3F` support unverified | partly: data streaming is server-hosted |

Conclusion: the standard gump and OPL packets are the only UI path every client shares. Richer UI (live-bound values, modern widgets) exists only as client-local features in TazUO, so it needs our fork to become server-driven.

## Decision

### 1. Gumps are entities

- An open gump is an entity with `(ShownTo, player)` (`Exclusive`), a `GumpKind` (which layout function) and `(Displays, subject)` pairs to the entities it shows.
- Its layout is a **pure function** `layout(kind, observed component values) -> GumpLayout`, built with a typed Rust builder in `uo-protocol` (never hand-concatenated layout strings).
- **Re-render on change:** when a displayed component changes, the gump is re-sent with the same gump id; the client replaces it. Re-sends are rate-limited per gump (at most one per 10 ticks) and only happen if the layout bytes changed.
- **Responses are commands.** `0xB1` is decoded in `uo-protocol` (bounds-checked: switch count, text entry count and lengths) and enters the tick inbox (RFC-0008). It is validated against the open gump entity: the button must exist in the last layout sent, and the gump must be `ShownTo` that player. Then it is applied and logged with its cause, so every UI action is a replayable, legible command (B5).
- Closing (`0xB1` button 0, or server close `0xBF` sub `0x04`) despawns the gump entity.

### 2. Property lists for everything inspectable

- `0xD6` is the default way to show non-OSI state on hover (injury, temperature, quality, ownership deeds). Each list is a projection of components, with a revision hash in `0xDC` so clients refetch only on change.

### 3. Navrey enhancements (client fork, in priority order)

1. **Track upstream UltimaLive:** merge the `0x10` server map definitions so generated facets of any size load without client flags (needed by RFC-0009).
2. **Server-driven live bindings (extension, opt-in):** a new `0xBF` sub-command that declares a gump control as bound to `(serial, property id)`, so the client updates that value in place when the server sends a compact value update. This replaces full re-sends for fast-changing values (temperature, stamina), on the model of TazUO's `updates="true"` XML text, but server-sent. It is negotiated: the server uses it only after the client announces support, and otherwise falls back to full re-sends.
3. **Grid containers from TazUO**, client-only quality of life with no protocol change. Port only if players ask for it.
4. **Agent surface:** expose open gumps (id, buttons, text) in `/tmp/cuostate.json` and a `gump <id> <button>` command, so agents and `uo-smoke` can drive the same UI players see (pillar B6).

Extensions must never be required: vanilla ClassicUO, TazUO and CrossUO must stay playable through standard gumps and OPL.

## Invariants

1. Every gump and OPL is a projection of components. No gameplay state lives only in a gump.
2. `0xB1` replies are untrusted: decoded with bounds checks, validated against the open gump entity, and applied only inside a tick.
3. Custom packets are opt-in per session after a capability announcement, and every custom packet ID or sub-command is registered in `crates/uo-types/src/packet_table.rs`.
4. Layouts are built with the typed builder, never by string concatenation of user-controlled text (escaping happens in one place).

## Alternatives rejected

- **TazUO XML gumps as the UI path:** local files only, with no server channel, and one client only.
- **A separate web UI beside the game:** splits the player's attention and duplicates state, and contradicts one bus (B6). It stays possible later as one more projection, for spectators or admins.
- **Flecs 4.2 UI addons:** they render in Flecs' own renderer, not in UO clients. The server is headless (B6).

## Rollout

1. `0xB1` decoder, typed gump layout builder, `0xD6` / `0xDC` codecs (with fuzz tests).
2. Gump entities, the layout-function registry, the response command path, and a first non-OSI gump (body temperature) end to end in Navrey.
3. Navrey: `0x10` map definitions merge, then the gump agent surface.
4. Live-binding extension (design note first, then client and server behind a capability flag).

## Open questions

- Layout functions: Rust only, or data-authored templates (RON / Flecs Script) compiled to the builder?
- Is the `0xBF` sub-command range for extensions safe from collisions with known server emulators? Pick from an unused range and document it in RFC-0002.
