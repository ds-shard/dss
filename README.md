# notatree-uo

A modular **Ultima Online** server emulator built in **Rust + Flecs v4 (`flecs_ecs`)** for custom RPG shards, designed around **ECSR ("Not-a-Tree" Entity-Component-System-Relationships)** instead of legacy OOP inheritance hierarchies, targeting **ClassicUO** and wire-compatible clients.

## Architecture

```mermaid
flowchart LR
    Client["ClassicUO / UO Client"] <-->|"TCP 2593 (Seed, Framing, Huffman S->C)"| Net["uo-net (tokio)"]
    Net -->|"NetEvent channel"| World["uo-world (Deterministic Tick)"]
    World -->|"NetCommand channel"| Net
    World <-->|"Flecs v4 E-E Relations & Queries"| ECSR["uo-ecsr (flecs_ecs)"]
    Net --> Proto["uo-protocol"]
    Net --> Crypto["uo-crypto"]
    Proto --> Types["uo-types"]
    Crypto --> Types
    ECSR --> Types
```

- **`uo-types`** — Primitives (`Serial`, `Point3D`, `Direction`, `ClientVersion`, single-owner packet length table).
- **`uo-crypto`** — Exact UO static Huffman (`S -> C` compression + test decompression) and Login XOR encryption auto-detection.
- **`uo-protocol`** — Safe zero-`unsafe` big-endian/mixed-endian codec for UO login and game packets (verified against ClassicUO & ModernUO).
- **`uo-net`** — Decoupled `tokio` TCP stack (`TCP_NODELAY`), strict `NetState` handshake state machine (`0xEF` vs 4-byte seed, login/game relay, CUO reconnect handling, bounded queues).
- **`uo-ecsr`** — Flecs v4 world using Entity-Entity relationships (`ContainedIn`, `EquippedOn`, `InFacet`, `ControlledBy`, `HostileTo`, `AlliedWith`, `MemberOf`, `IsA` prefabs).
- **`uo-world`** — Deterministic game loop bridging network events to ECSR world mutations and broadcasts.
- **`uo-server`** — Thin binary entrypoint.
- **`uo-smoke`** — Headless ClassicUO-compatible TCP client that executes a real end-to-end handshake, Huffman-compressed game login, ping, and movement sequence verification.

## Quickstart

```bash
# Enter reproducible devShell (NixOS / Nix flakes)
nix develop

# Run full mechanical check suite (guards, fmt, clippy, tests, docs, E2E smoke)
cargo xtask check

# Run the shard server on default UO port 2593
cargo run -p uo-server -- --bind 127.0.0.1:2593
```

Connect **ClassicUO** with `ip: 127.0.0.1`, `port: 2593`, `encryption: 0` (unencrypted), any username/password (dev auto-account mode).

## Agent-First Engineering Governance

This repository combines **Ardia's macro automation** (single `@AGENTS.md` pointer, `.agents/` skills, smoke-gated PRs, autonomous `land` merge workflow with auditable waivers) with **outl.app's constitutional micro-governance** (fractal per-crate `AGENTS.md`, `docs/rfcs/` rationale, `one-owner-per-fact`, Staff Engineer Copilot review instructions, and mechanical ratchets enforced identically locally and in CI via `cargo xtask check`).

See [AGENTS.md](AGENTS.md) and [docs/rfcs/README.md](docs/rfcs/README.md).
