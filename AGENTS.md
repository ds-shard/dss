# AGENTS.md — Constitution of `dss`

This file is the **single root source of truth** for human contributors and AI agents (Claude Code, Codex, Antigravity, Copilot).
`CLAUDE.md` MUST remain a single-line pointer (`@AGENTS.md`).
Per-crate `crates/<crate>/AGENTS.md` files carry local hard facts and take **precedence** over generic Rust conventions inside that crate.

> **Rules live in `AGENTS.md`. Rationale lives in `docs/rfcs/`. World design lives in `docs/design/`.**
> Never duplicate a fact across two files (`one-owner-per-fact`).

---

## 1. Settled Decisions (Do Not Re-Litigate in PRs)

| Area | Settled Decision | Reference |
| :--- | :--- | :--- |
| Language & ECS | Rust (Edition 2024) + `flecs_ecs` (Flecs v4 C core) from the project's own Flecs-Rust fork, pinned by commit | [RFC-0001](docs/rfcs/0001-ecsr-not-a-tree-architecture.md), [RFC-0034](docs/rfcs/0034-flecs-rust-fork.md) |
| Domain Philosophy | **ECSR ("Not-a-Tree")**: Entity-Entity relationships (`ContainedIn`, `EquippedBy`, `InFacet`, `ControlledBy`, `HostileTo`, `IsA` prefabs) instead of OOP class inheritance | [RFC-0001](docs/rfcs/0001-ecsr-not-a-tree-architecture.md) |
| Target Client | `dss-client` (GUO with the shard's features) and no other; unencrypted, from client 7.0.18 | [RFC-0042](docs/rfcs/0042-the-only-client-is-dss-client.md), [RFC-0036](docs/rfcs/0036-clients-served.md) |
| Network Runtime | `tokio` async TCP with `TCP_NODELAY = true`, channel-bridged to deterministic ECSR tick loop | [RFC-0002](docs/rfcs/0002-uo-network-protocol-quirks.md) |
| Automation & Merge | `cargo xtask check` tests what a change affects, the Merge Queue everything; autonomous merge via `land` label + auditable waivers | [RFC-0003](docs/rfcs/0003-agent-governance-and-land.md) |
| Design Pillars | Procedural worlds (streaming + offline), rootless ECSR, AI/ML/JEV actors behind one `GameCommand → ObservationDigest` bus, material physics (no item-vs-item branches), flat-ontology actants, op-log deep time, legible AI causality | [RFC-0006](docs/rfcs/0006-design-pillars.md) |
| Parallel Agents | One issue → branch → worktree → PR; guarded shared root; specialist subagents; agent teams for cross-crate work; `land` + watch | [RFC-0007](docs/rfcs/0007-autonomous-agent-swarm.md) |
| Performance | Changes are compared under synthetic load (bots + creatures) from three sides: `/proc`, write-only shard metrics, and client round trips; CI reports, never gates | [RFC-0022](docs/rfcs/0022-performance-pipeline.md) |
| Work Tracking | Unified org-level GitHub Project `ds-shard` (#1) covering `ds-shard/dss` and `ds-shard/dss-client`; Linear-style statuses bridged by labels, `project-sync.yml`, and `scripts/agent/board` | [RFC-0039](docs/rfcs/0039-github-projects-issue-workflow.md) |

---

## 2. Workspace Crate Catalog (Single Owner)

Every crate listed here MUST have its own `crates/<name>/AGENTS.md`.
`cargo xtask check` enforces this catalog and the strict dependency boundaries below.

| Crate | Responsibility | Allowed Internal Deps |
| :--- | :--- | :--- |
| `uo-types` | Zero-dep UO primitives (`Serial`, `Point3D`, `Direction`, `ClientVersion`, single packet length table) | *(none)* |
| `uo-crypto` | UO wire Huffman (`S -> C` compress & test decompress), Login XOR encryption, Twofish+MD5 game stream cipher | `uo-types` |
| `uo-data` | Read-only client data (UOP/MUL maps, statics, tiledata) with walk Z (slopes, stairs, headroom, diagonal corners) and 3D LOS | `uo-types` |
| `uo-db` | Relational-graph SQLite (WAL) persistence: versioned migrations, accounts, lossless `WorldSnapshot` save/reload | `uo-types`, `uo-ecsr` |
| `uo-protocol` | Safe big-endian/mixed-endian `PacketReader`/`PacketWriter` and typed UO login & game packets | `uo-types` |
| `uo-net` | Async TCP listener, `NetState` protocol state machine, seed detection, framing, backpressure, Huffman hook | `uo-types`, `uo-crypto`, `uo-protocol` |
| `uo-ecsr` | Flecs v4 world, components, Entity-Entity relationships, `Serial <-> Entity` index, movement & AOI queries | `uo-types` |
| `uo-mind` | Tokio broker beside the shard: asks decision models which of a mind's options to take, under hard budgets and deadlines (RFC-0018 §4) | `uo-types`, `uo-ecsr` |
| `uo-world` | Deterministic shard loop bridging `NetEvent` <-> ECSR world <-> `NetCommand` (auth, login, terrain-resolved movement, speech, persistence) | `uo-types`, `uo-protocol`, `uo-net`, `uo-ecsr`, `uo-mind`, `uo-data`, `uo-db` |
| `uo-server` | Thin CLI binary wiring config, tracing, `uo-net`, and `uo-world` | `uo-types`, `uo-net`, `uo-world` |
| `uo-smoke` | Headless wire-protocol smoke client used in local checks and `smoke.yml`; its `WireClient` library is shared with `uo-bench` | `uo-types`, `uo-crypto`, `uo-protocol`, `uo-net`, `uo-world` |
| `uo-bench` | Load bots, `/proc` sampling and run/compare reports for the performance pipeline (`cargo xtask perf`, `perf.yml`) | `uo-types`, `uo-protocol`, `uo-smoke`, `uo-world`, `uo-ecsr`, `uo-data` |

---

## 3. Non-Negotiable Invariants

1. **Strict Layer Isolation (`boundary-guard`)**:
   - `uo-net` MUST NEVER depend on `uo-ecsr` or `uo-world`.
   - `uo-ecsr` MUST NEVER depend on `uo-net`, `tokio`, or sockets.
   - `uo-mind` MUST NEVER depend on `flecs_ecs` or `uo-world`; the tick never waits on it.
   - `uo-protocol` MUST NEVER perform I/O or depend on `tokio` / `flecs_ecs`.
   - `uo-data` MUST NEVER depend on `tokio`, `flecs_ecs`, or any crate above `uo-types`.
   - `uo-db` MUST NEVER depend on `tokio` or `flecs_ecs` directly; it persists `uo_ecsr::WorldSnapshot`, never live Flecs state.
2. **One Owner for Packet Lengths**:
   - All UO packet IDs and fixed/dynamic lengths live in `crates/uo-types/src/packet_table.rs`. Never hardcode packet lengths ad-hoc in `uo-net`.
3. **UO Wire Safety (`unsafe_code = "forbid"`)**:
   - Zero `unsafe` in protocol parsing or networking.
   - Dynamic packet lengths MUST reject `< 3` and `> MAX_PACKET_SIZE` (65,535 bytes) before allocating or advancing.
4. **UO Huffman Directionality**:
   - Huffman compression is **Server -> Client ONLY**, activated **exclusively** after Game Server Login (`0x91`). Never compress Login-phase packets; never decompress `C -> S`.
5. **No OOP Trees in `uo-ecsr`**:
   - Model containment, equipment, faction membership, combat hostility, and prefab templates as Flecs `(Relationship, Target)` pairs — never via monolithic `enum ItemKind` or deep trait-object hierarchies.
6. **Reuse-First**:
   - Check `crates/uo-types` and `crates/uo-protocol` before introducing any helper, serializer, or coordinate math.
7. **Parity Gate**:
   - Every change MUST pass `cargo xtask check` locally before opening or updating a PR.
   - Tests MUST NEVER write outside `std::env::temp_dir()`.

---

## 4. Local Commands & Workflow

- Toolchain: run everything inside `nix develop` (outside it, builds fail with `linker cc not found`).
- Gate: `cargo xtask check` — runs, in order: guards → `cargo fmt --all -- --check` → `cargo deny check bans licenses sources` (`deny.toml`; known vulnerabilities: `cargo deny check advisories`, daily in `advisories.yml`) → clippy (`--all-targets -- -D warnings`), tests and `cargo doc --no-deps` of the crates changed since `origin/main` and of those that depend on them → smoke, if they reach it. Re-run only the failing step while iterating.
- The same on every crate, as the Merge Queue runs it: `cargo xtask check --workspace`. Without the TCP smoke: `--skip-smoke`
- Guards only (a few seconds): `cargo xtask guards` — `CLAUDE.md` is exactly `@AGENTS.md`; doc budgets (root `AGENTS.md` ≤ 20 KiB, crate `AGENTS.md` ≤ 8.8 KiB); every §2 crate is a workspace member with its own `AGENTS.md`; §2 dependency boundaries; no `HashMap`/`HashSet` in `uo-ecsr`/`uo-world` (RFC-0008); no Rust source file past 2,000 lines (older ones have ceilings that only go down); `docs/rfcs/` keeps its own rules (one file and one index row per number, none skipped, statuses as in the index, supersessions named on both sides; `docs/rfcs/README.md`); `docs/design/catalogs/` and `docs/reference/code/` hold what `cargo xtask docs` writes from `data/` and from the source; every link in the pages of the wiki leads to a file; the agent git-guard hook self-tests, `.gitignore` hygiene, the `rustc` at hand being the one `rust-toolchain.toml` names (CI installs that one; `flake.lock` gives everyone else theirs), the audit register and its history (`scripts/agent/audit check`), and agent config validation (`.agents/hooks.json`, `.claude/settings.json`, `.agents/agents/`). A new crate needs its §2 row, its `AGENTS.md` and its workspace entry in the same change.
- One crate / one test: `cargo test -p <crate>` / `cargo test -p <crate> <test_name_substring>`
- End-to-end wire smoke test: `cargo xtask smoke`
- Compare two revisions under load (RFC-0022): `cargo xtask perf --base <rev> [--head <rev>] [--scenario smoke|town|items|shard|rafdonia-portal|floor1-nests|rafdonia-city|minds-load|persistence-compaction] [--repeat n]` — builds both, alternates runs and writes a Markdown table to `target/perf/runs/<time>/report.md`. On a PR, the `perf` label runs it in CI.
- Tests marked `#[ignore]` because they are slow: `cargo test --workspace --release -- --ignored`. `nightly.yml` runs them every night, and on PRs that touch the generators of `uo-data`, what `uo-db` logs and saves (`uo-world`'s `crash_simulation.rs`: ten thousand seeded crashes, RFC-0049) or the whole game (`whole_game.rs`: creation to permanent death and a new explorer, by packets); it reports, never gates.
- Fuzz the wire layers (issue #153): `cargo xtask fuzz [target]... [--time <secs>] [--build-only]` — libFuzzer targets in `fuzz/` (its own workspace, never built by `check`); `fuzz.yml` runs nightly and on PRs labelled `fuzz`. Guide: `.agents/guides/fuzzing.md`.
- After changing code or `data/`: `cargo xtask docs` (RFC-0056), and commit the pages it writes to `docs/design/catalogs/` and `docs/reference/` (never edited or merged by hand: on a conflict take either side and run it again). Guards hold the catalogs and the code to them, a test of `uo-world` the game's pages. Every source file opens with a `//!` that says what it is for, since its page is made of it.
- After changing what a generator of `uo-data` grows, or a document it reads: `cargo xtask carta lock` (RFC-0068), and commit `data/carta.lock.toml` (never edited or merged by hand). It refuses land that changed under the same recipe: raise the generator's version first. `carta check` only compares; `carta write <dir>` and `carta diff <a> <b>` show which chunks changed.
- Art for a generator to use: `data/matter/` says what form each has and how high it stands (RFC-0068 §2). `UO_DATA_DIR=<install> cargo xtask matter add <family> <ids>` takes more from an install; `matter check` compares.
- The wiki: `cargo xtask wiki` lays `docs/reference/`, the catalogs and the RFCs out as a site with a menu and a search box in `target/wiki/book/` (needs `mdbook`). `wiki.yml` publishes it only while GitHub Pages is on, which is the owner's to turn on.
- Run shard server locally: `cargo run -p uo-server -- --bind 127.0.0.1:2593`
- Playbooks for agents live in `.agents/skills/` (`.claude/skills` symlinks here); shared hooks live in `.agents/hooks/` (`.claude/hooks` symlinks here; wired via `.agents/hooks.json` for Antigravity and `.claude/settings.json` for Claude Code); engineering guides live in `.agents/guides/`.
- Toolchain wrapper (uses `nix develop` when cargo is off PATH): `scripts/agent/run <cmd>`
- Cross-repo project board (RFC-0039): `scripts/agent/board status|ready|claim|move|set|new|sync|ui` (`ds-shard` Project #1; `ui` serves the local web board; falls back to labels when `project` scope is absent)

## 5. Parallel Agents (Swarm)

Read `.agents/guides/parallel-agents.md` before running more than one agent. Drive a goal with the `swarm` skill.

- **One issue → one branch → one worktree → one PR**: `scripts/agent/wt <type>/<crate>-<topic>`. Never switch branches in the shared root checkout (`guard-git.sh` blocks it while worktrees exist).
- **Stage only your own hunks.** No force-push, no push to `main`, no bare `git stash`, no pattern kills.
- **Specialists** (`.agents/agents/` for Antigravity `agy`, `.claude/agents/` for Claude Code): `crate-worker` (implements, own worktree), `boundary-reviewer` (invariants), `wire-verifier` (packets vs `dss-client`/ModernUO), `doc-keeper` (one-owner-per-fact), `auditor` and `audit-dispatcher` (below).
- **Audit** ([RFC-0054](docs/rfcs/0054-audit-control-system.md), `audit` skill): `docs/audit/` holds each recommendation with its expected and latest start, and the monthly plan (PAINT). The `auditor` plans, monitors and decides; the `audit-dispatcher` starts what is due with `scripts/agent/audit dispatch`. A cycle never picks an issue labelled `audit` on its own.
- **External worker**: DeepSeek via `scripts/agent/deepseek` for well-specified slices; it never pushes, the lead gates, reviews and lands (guide: "External workers").
- **Routing**: `cargo xtask swarm route <branch> --record` picks flash/pro/Claude and the attempt count from calibrated confidence; `swarm record` logs every outcome. Confidence never skips a gate or review ([RFC-0011](docs/rfcs/0011-confidence-gated-swarm-routing.md)).
- **Land**: `scripts/agent/land <pr>` only when truly done (`--stack <last pr>` for PRs stacked on each other); `scripts/agent/land --watch <pr>` in the background. Never poll the API in a loop.
- **Reviews shrink PRs**: ≤ 5 rounds, stop and split past ~3× the first reviewed diff; every bug fix answers *why it happened, why nothing caught it, where its siblings are*.
- **The system heals itself**: a failure the swarm hits is fixed at its root (code, guard, hook, guide) in the same PR — never retried away.
