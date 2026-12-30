# dss

A modular **Ultima Online** server emulator built in **Rust + Flecs v4 (`flecs_ecs`)** for custom RPG shards, designed around **ECSR ("Not-a-Tree" Entity-Component-System-Relationships)** instead of legacy OOP inheritance hierarchies, played with the project's own client, [`dss-client`](https://github.com/ds-shard/dss-client) (Godot Ultima Online with this shard's features).

## Architecture

```mermaid
flowchart LR
    Client["dss-client (GUO)"] <-->|"TCP 2593 (Seed, Framing, Huffman S->C)"| Net["uo-net (tokio)"]
    Net -->|"NetEvent channel"| World["uo-world (Deterministic Tick)"]
    World -->|"NetCommand channel"| Net
    World <-->|"Flecs v4 E-E Relations & Queries"| ECSR["uo-ecsr (flecs_ecs)"]
    World <-->|"questions, answers"| Mind["uo-mind (tokio)"]
    Net --> Proto["uo-protocol"]
    Net --> Crypto["uo-crypto"]
    Proto --> Types["uo-types"]
    Crypto --> Types
    ECSR --> Types
```

- **`uo-types`** — Primitives (`Serial`, `Point3D`, `Direction`, `ClientVersion`, single-owner packet length table).
- **`uo-crypto`** — Exact UO static Huffman (`S -> C` compression + test decompression) and Login XOR encryption auto-detection.
- **`uo-protocol`** — Safe zero-`unsafe` big-endian/mixed-endian codec for UO login and game packets (verified against `dss-client` & ModernUO).
- **`uo-net`** — Decoupled `tokio` TCP stack (`TCP_NODELAY`), strict `NetState` handshake state machine (`0xEF` vs 4-byte seed, login/game relay, CUO reconnect handling, bounded queues).
- **`uo-ecsr`** — Flecs v4 world using Entity-Entity relationships (`ContainedIn`, `EquippedOn`, `InFacet`, `ControlledBy`, `HostileTo`, `AlliedWith`, `MemberOf`, `IsA` prefabs).
- **`uo-mind`** — Broker that asks decision models what NPCs who think do, off the tick and under hard budgets.
- **`uo-world`** — Deterministic game loop bridging network events to ECSR world mutations and broadcasts.
- **`uo-server`** — Thin binary entrypoint.
- **`uo-smoke`** — Headless TCP client that executes a real end-to-end handshake, Huffman-compressed game login, ping, and movement sequence verification.

## Quickstart

```bash
# Enter reproducible devShell (NixOS / Nix flakes)
nix develop

# Run the gate on what you changed (guards, fmt, dependency policy, clippy, tests, docs, E2E smoke)
cargo xtask check

# Run the shard server (settings: ./uo-server.toml, see uo-server.example.toml; flags override)
cp -n uo-server.example.toml uo-server.toml   # once; set data_dir, or the ground is flat
cargo run -p uo-server

# Re-run the commands logged since the newest checkpoint and check they cause the same facts
# (RFC-0008 invariant 2; read-only, safe beside a running shard)
cargo run -p uo-server -- --replay

# The same over a whole run: from the boot checkpoint (tick 0 of a fresh database), and the
# replayed world must equal the newest save (RFC-0008 invariants 1 and 2)
cargo run -p uo-server -- --replay-from 0

# Rebuild the saved world as it was at the end of tick 1200 and print a summary (read-only)
cargo run -p uo-server -- --at-tick 1200

# Rewind: boot from the world at tick 1200 on a new timeline branch; the old one is kept
cargo run -p uo-server -- --rewind-to 1200
cargo run -p uo-server -- --branches     # list branches (read-only)
cargo run -p uo-server -- --branch 0     # boot on the main timeline again
cargo run -p uo-server -- --branch 0 --rewind-to 900   # fork tick 900 of branch 0
# Every tick of the last 7 days can be rebuilt; older days keep one world each
# (set history_days in uo-server.toml to keep more).
```

Connect with [`dss-client`](https://github.com/ds-shard/dss-client), the only client the shard is made for (RFC-0042): `launchers/game/play.sh` in its checkout goes to `127.0.0.1:2593` by default. The shard refuses encrypted clients and those older than 7.0.18 (RFC-0036). Without `--db-path` any username/password enters as a guest. With a database, the first login of a name creates that account with its password (Argon2id hash), later logins must use the same password, and the account's character stays in the world, offline, when it leaves (RFC-0012). To allow only accounts made beforehand, set `auto_create_accounts = false` and create them with the shard stopped:

```bash
echo 'secret' | cargo run -p uo-server -- --db-path world.db --add-account ann
echo 'new-secret' | cargo run -p uo-server -- --db-path world.db --reset-password ann
```

For automated testers (the headless clients in `dss-client`'s `testers/`), a config with a `[test]` table makes a **test shard**: loopback only, a fresh database (a temporary one unless `db_path` names a file that does not exist yet), only the accounts listed under `[[test.accounts]]`, each made at boot with its characters, and the whole op-log kept. See the end of `uo-server.example.toml`.

### Play Rafdonia with a client

Given a client install, for its tile data, the shard grows the island of Rafdonia as facet 0 and the Labyrinth's floors as facets 1 and 2. It never plays the maps of that install:

```bash
cargo build --release -p uo-server && server="$PWD/target/release/uo-server"
UO="/path/to/Ultima Online Classic"   # your client install: only read, never written
mkdir ~/rafdonia && cd ~/rafdonia     # an empty folder, outside the install
"$server" --data-dir "$UO"               # --rafdonia <seed> grows another island
```

Connect as above, with a `dss-client` from 2026-12-24 or later: a new character stands on the Dimensional Plaza. A client's own map files show other land there, so the shard sends it the land around its player as it walks. The client keeps it in a copy of its maps, some 240 MB in a folder of `~/.local/share` whose name ends in `-maps`, which it makes the first time it enters. Its world map goes on showing its old land.

The first floor has new tunnels each cycle; its chambers stay where they are.

With `live_map = false` in the config the shard sends no land, and the first floor keeps one shape. Each client then needs the map files that `--export-maps` writes, and new ones after every update that changes the land, or it walks into walls it does not see:

```bash
"$server" --export-maps maps --data-dir "$UO"   # with the shard's --rafdonia, if any; 200 MB
launchers/game/play.sh --files-override ~/rafdonia/maps/files_override.txt   # in dss-client's checkout
```

### See the land on a map

The shard draws its own atlas: the city from above and with the roofs off, the island and the Labyrinth's floors, and a page with every shop, public building, square and chamber on it, to search and zoom. Beside it, `plantas.json` has the rooms, walls and openings of every building. It needs no client data:

```bash
"$server" --export-atlas atlas       # with the shard's --rafdonia and --map-edits, if any
xdg-open atlas/index.html
```

With `atlas = "atlas"` in the config a running shard keeps that folder itself: it draws it as it opens, and the first floor again each cycle.

### Edit the map by hand

GUO's editor, which comes with `dss-client`, draws on the maps `--export-maps` writes and keeps the edits in a folder of its own, a *world project*. The shard lays that folder over its land with `--map-edits` (or `map_edits` in the config). In `~/rafdonia`, with `$server` and `$UO` as above:

```bash
"$server" --export-maps base --data-dir "$UO"   # the island without edits, for the editor

# in dss-client's checkout: the World tab opens on the island, and saves each edit as you make it
UO_WORLD_PROJECT=~/rafdonia/edits launchers/editor/open_project.sh -- --guo-editor-data-stage ~/rafdonia/base

"$server" --map-edits edits --data-dir "$UO"    # the edited island: clients are sent it
```

The shard reads the project when it starts, so restart it after an edit. The editor needs `base` to stay without edits: that is what it goes back to when one is undone. With `map_edits` in the config, take it out while you write `base`. Edits belong to one seed, since another island has other land under them, and new characters are still born at the height the island has without them. Shard objects (the editor's PlaceItem and PlaceSpawner) are not read.

### Client & Agent One-Liners (after `cargo run -p uo-server ...`)

```bash
# Anima: one-shot login + 3s perception probe
anima-login 127.0.0.1 2593 animatest animatest

# Anima: headless NDJSON brain<->body bridge (observe & quit)
printf '{"cmd":"observe"}\n{"cmd":"quit"}\n' | anima-bridge 127.0.0.1 2593 animatest animatest

# Anima: headless NDJSON bridge + read-only web spectator (http://127.0.0.1:8080/)
ANIMA_MONITOR_PORT=8080 anima-agent 127.0.0.1 2593 animatest animatest

# dss-client: a prompt that drives the running client, from its checkout
# (accounts and client data: docs/dss/client.md there)
cli/dss --headless
```

## Agent-First Engineering Governance

This repository combines **Ardia's macro automation** (single `@AGENTS.md` pointer, `.agents/` skills, smoke-gated PRs, autonomous `land` merge workflow with auditable waivers) with **outl.app's constitutional micro-governance** (fractal per-crate `AGENTS.md`, `docs/rfcs/` rationale, `one-owner-per-fact`, Staff Engineer Copilot review instructions, and mechanical ratchets enforced identically locally and in CI via `cargo xtask check`).

See [AGENTS.md](AGENTS.md) and [docs/rfcs/README.md](docs/rfcs/README.md).
