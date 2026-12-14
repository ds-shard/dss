# RFC-0022: Game Scenarios — Deterministic Testers, Exploring Agents and an Isolated Test Shard

- **Status:** Proposed
- **Owner:** `uo-bot` (new: the headless client library), `uo-scenarios` (new: micromaps, runner, scenarios), `uo-world` (stepped clock), `xtask` (`scenarios` command), CI (`scenarios.yml`)
- **Depends on:** [RFC-0002](0002-uo-network-protocol-quirks.md) (wire safety), [RFC-0003](0003-agent-governance-and-land.md) (local === CI), [RFC-0008](0008-op-log-ledger.md) (ticks, facts, command replay), [RFC-0017](0017-shard-client.md) §5 and §6 (the headless client), [RFC-0019](0019-creatures-that-wander.md) and [RFC-0020](0020-reflexes.md) (creatures), [RFC-0007](0007-autonomous-agent-swarm.md) and [RFC-0011](0011-confidence-gated-swarm-routing.md) (agents)

## Context

The owner wants automated testers of the game itself: tools that log in like a player, through a headless client, and check one system each (a combat tester, a tester for one skill, a tester for whatever the last commits changed), driven both by deterministic scripts and by agents, without touching the players or their map.

What exists on 2026-12-14:

1. **`uo-smoke`** runs one fixed script over real TCP: login, create or pick a character, ping, two moves, a bad sequence, speech. It is a single 925-line `main.rs`, not reusable for a second script.
2. **A second test client** lives inside `uo-world`'s `lib.rs` tests (`GameReader`, `login_player`, `login_as`, `send_move`), with a hand-built 64 × 64 in-memory map (`ClientData::from_memory` with synthetic tiledata). It duplicates most of `uo-smoke`.
3. **An unmerged branch, `feat/uo-smoke-json-bot`** (one commit, 37 behind `main`), adds `uo-smoke --json-bot`: walk, say, ping, wait and observe over line-delimited JSON, with an observation per input line. It is the seed of the agent bridge below.
4. **The simulation is already reproducible.** Every world change is a fact stamped with its tick, every cause is a logged `GameCommand`, and command replay re-runs them byte for byte (RFC-0008 invariant 2). Creature randomness is a hash of serial and tick (RFC-0019 §4).
5. **The pacing is not.** The shard ticks on a tokio interval, so in a test with two clients the order their packets reach the inbox depends on the scheduler. `uo-smoke` already retries 50 times around an "account still in use" race.
6. **`notatree-client` (track B) does not exist yet.** RFC-0017 plans `client-headless` and makes `uo-smoke` its first user (rollout step 3), after the GPUI spike.
7. **`notatree-cuo` has Navrey's `-headless` mode**: the full FNA client with its window hidden, driven by `/tmp/cuocmd`. It needs SDL, the EA client data and one process per character. It is good for an agent playing the real client, not for CI.
8. **No combat and no skill use yet.** Skills stop at phase 1 (RFC-0015); creatures wander and flee (RFC-0019, RFC-0020).

So every feature gets unit tests and sometimes one TCP test, but nothing plays a feature end to end with several clients on a known map and checks the world's history afterwards, and nothing ties a test to the commit that needs it.

## Decision

### 1. Three layers

| Layer | Driven by | Deterministic | Runs | In the merge gate |
| :--- | :--- | :--- | :--- | :--- |
| **Direct scenario** | the runner applies `GameCommand`s to a stepped shard, no sockets | Yes: byte-identical facts | `cargo test -p uo-scenarios` | Yes |
| **Wire scenario** | `uo-bot` sessions over loopback TCP, in lockstep with a stepped shard | Yes: byte-identical facts | `cargo xtask scenarios` | Yes (selected, §6) |
| **Exploration** | agents (LLMs, later Jev) through `uo-bot`'s observation and action contract; Navrey `-headless` for client compatibility | No | On demand and nightly, with budgets | Never. Findings enter only as scenarios (§8) |

A scenario is written once as what players do (log in, walk, say, lock a skill, click a name). The runner plays it on the wire by default, because client-visible bugs live there; a scenario whose steps all map to `GameCommand`s may also run direct, which is faster and needs no protocol.

### 2. `uo-bot`: one headless client library

- Extracted from `uo-smoke` and the `uo-world` test client, so the shard has one test client instead of two.
- **Sans-IO core:** a session state machine (login phases, seed, Huffman after `0x91`, framing through `PacketLengthTable`, RFC-0002), a `Perception` updated from decoded server packets (self, mobiles and items in view, skills, status, journal) and `Action`s encoded as client packets. A thin tokio driver does the I/O.
- **Dependencies:** `uo-types`, `uo-crypto`, `uo-protocol` only, so it can talk to any shard. `uo-protocol` learns to encode client packets and decode server packets, which RFC-0017 §6 needs anyway.
- **License:** MIT OR Apache-2.0 like the other server crates; it takes no copyleft code (RFC-0017 §8), so ideas from UOTerm are reimplemented, not copied.
- **Future:** its core is the seed of track B's `client-core` and `client-headless`. When track B starts, it depends on `uo-bot` or absorbs it; either way scenarios keep their API. Its observation and action types follow RFC-0017 §5's contract, so agents and scenarios see the same thing.
- `uo-smoke` becomes the `smoke` scenario on top of it; `cargo xtask smoke` keeps its name and its CI job.

### 3. The test shard is isolated by construction

Tests never touch players because they never run on the live shard:

- **Its own shard.** An in-process `spawn_shard`, bound to `127.0.0.1:0`.
- **Its own database,** in a fresh private directory under `std::env::temp_dir()` (as `uo-smoke` does today), or none. The runner refuses a `db_path` outside the temp dir and any non-loopback address.
- **A micromap.** A `Micromap` builder turns an ASCII grid into an in-memory `ClientData`: `.` grass, `#` wall, `~` water, `/` slope, `^` stairs, a height row, and letters as named marks (`A` a spawn point, `R` a rabbit's home). Synthetic tiledata carries a dozen tile ids with known flags. Typical size 32 × 32 to 128 × 128. It needs no EA data, so it runs in GitHub CI. It generalizes the 64 × 64 map in `uo-world`'s tests, which then uses it too.
- **Real terrain, opt in.** A scenario tagged `real-assets` runs on the real map at given coordinates when `UO_DATA_DIR` is set and is skipped otherwise, like `uo-data/tests/real_assets.rs`. It still gets a temp database.
- **Shadow shard, later.** To reproduce a bug a player reported, the runner copies the live database (read-only, as a sidecar reader, RFC-0008 §4) into the temp dir and boots the copy on a forked branch at the reported tick (RFC-0008 phase 4b). The live file is never opened for writing.

### 4. A stepped clock keeps bots and shard in lockstep

- `ShardConfig::clock: Clock` is `Wall` (today's tokio interval, the default) or `Stepped`. With `Stepped` the loop never ticks by itself. `ShardHandle::step(n)` runs `n` ticks and returns when they are flushed; `ShardHandle::inbox_seq()` reports the last inbox sequence number (RFC-0008 §2). Autosave runs only when a scenario steps it.
- The runner plays each scenario step as: bots write their packets, the runner waits until `inbox_seq` has advanced by the packets that reach the inbox, then steps, then bots read everything that arrived. The inbox order is then the order the script wrote, and the fact stream is identical on every run and machine. Races like "account still in use" become ordinary steps; retry loops go away.
- `Clock::Stepped` exists only in the library API. `uo-server` and `uo-server.toml` cannot select it.

### 5. What a scenario looks like

Rust, in `uo-scenarios`, one module per area. A sketch, not the final API:

```rust
scenario! {
    name: "reflexes/timid-rabbit-flees",
    covers: [rfc(20), rfc(19)],
    watch: ["crates/uo-world/src/creatures.rs"],
    run: |s| {
        let map = s.micromap(OPEN_FIELD);
        s.creature("rabbit").body(0xCD).temper(Timid).home(map.mark('R')).range(8);
        let ana = s.player("ana").at(map.mark('A'));
        ana.walk_to(map.mark('R').offset(3, 0));
        s.step_until(200, |w| w.distance("rabbit", &ana) >= 6)?;
        s.expect_fact(Move { actor: "rabbit", running: true, .. })?;
        ana.sees("rabbit")?; // a 0x77 reached the client
        Ok(())
    },
}
```

Every run, direct or wire, also checks the op-log it produced: command replay gives the same facts (RFC-0008 invariant 2) and the final world equals the one rebuilt from facts alone (invariant 1). A scenario may keep a golden transcript of its facts, with names in place of serials, under `crates/uo-scenarios/golden/`; `--bless` rewrites it and the change shows in the PR diff.

### 6. Linking testers to commits

- **Tags.** Every scenario names the RFCs it covers and the paths it watches, plus `core` for the few that always run (login, move, speech).
- **Selection.** `cargo xtask scenarios --since <base>` runs `core`, the scenarios whose RFCs appear in commit subjects of `base..HEAD` (the "(RFC-0020)" convention already in use), and the ones whose watched paths changed in `git diff --name-only base`. `--all` runs everything; `--tag` and `--name` pick by hand.
- **CI.** Pull requests run the selected set in `scenarios.yml`, a required check beside `smoke.yml`; `main` and a nightly job run all. `cargo xtask check` runs the same selection against `origin/main`, so local === CI (RFC-0003).
- **Coverage.** A test in `uo-scenarios` reads the RFC index and fails when an Accepted gameplay RFC has no scenario covering it. RFCs about tooling and governance are listed as exempt in that test.
- **Rule for new work** (to enter `AGENTS.md` when §6 lands): a PR that adds a `GameCommand` kind, a packet or a gameplay RFC adds or updates its scenarios in the same PR.

### 7. First catalogue of testers

| Area | Source | Scenarios |
| :--- | :--- | :--- |
| Accounts and characters | RFC-0012, RFC-0013 | create, pick, delete; wrong password refused; account in use; five slots full |
| Movement and terrain | #9, #49 (A*) | slopes and stairs on a micromap; a wall blocks; bad sequence rejected and recovered; running pace |
| Mobiles in view | RFC-0014 | two players see each other at 18 tiles and lose each other at 19; worn items in `0x78` |
| Skills | RFC-0015 | starting skills from creation; `0x3A` values; a lock survives a relog |
| Names, paperdolls, status | RFC-0016 | single click shows the name; double click opens the paperdoll; status bar values |
| Creatures | RFC-0019 | a rule keeps its count; respawn after `SPAWN_PERIOD`; no step without a player in `WAKE_RANGE` |
| Reflexes | RFC-0020 | a timid creature runs at least `FLEE_DISTANCE` at running pace; a cornered one stays; a calm one ignores players |
| Op-log | RFC-0008 | every scenario (replay check, §5); rewind a scenario's database to a middle tick and compare |
| Ground items | RFC-0021 (PR #52) | lift, drop, seen by others, kept across restart, once it lands |
| Combat | future RFC | war mode, swings, damage, death, a creature rule respawning: written with the combat RFC, not before |
| Skill use and gain | RFC-0015 phase 2 | one tester per skill system, written with it |

### 8. Agents

- **Exploring agents.** An LLM plays a character through `uo-bot`'s contract, as NDJSON (growing out of `feat/uo-smoke-json-bot`) and later as MCP tools (RFC-0017 §5), on a test shard with a micromap or real assets. It gets a charter, for example "try to break ground items: drop on stairs, in water, while running, two players on one item". It runs on the wall clock, or stepped with an automatic step, and every session's op-log is kept, so any finding replays.
- **What they produce.** A finding report (what happened, at which tick, which actors, where the op-log is). Never a fix. The lead or a `crate-worker` turns a finding into a deterministic scenario that fails, then fixes the code. Only the scenario enters the gate.
- **Scenario writer.** A specialist agent (`.claude/agents/scenario-writer.md`) reads a PR's diff and its RFC and drafts the scenarios §6 and §7 call for. Its PRs go through the same gate, review and routing as any other (RFC-0007, RFC-0011).
- **Budgets.** Exploration runs on demand or nightly with token and wall-time caps, never in the merge gate, never against the live shard.
- **Client compatibility.** A short Navrey script (login, walk, say) runs `notatree-cuo -headless` against a test shard to show the real client still plays. It needs EA data and SDL, so it runs on the owner's machine or a self-hosted runner, not in GitHub CI. Track B's headless client replaces it later.

### 9. Where this meets the performance pipeline

The performance pipeline (RAM, CPU, latency of the shard) is a separate piece of work. Both share `uo-bot` and the test shard of §3. A load profile is some scenarios times many bots on the wall clock; the performance work owns that mode (RFC-0017's "populate"), the metrics and their thresholds. This RFC owns correctness and measures nothing. Load runs use `Clock::Wall`, since a stepped clock would hide the latency they measure.

### 10. Working procedures

These move into `.agents/guides/scenarios.md` when the runner lands.

1. **A new feature.** Its RFC lists its scenarios in its Invariants or Rollout. The implementing PR adds them, tagged with the RFC and the paths it changes; `cargo xtask scenarios --since origin/main` passes before the PR opens.
2. **A scenario fails in a PR.** Read its fact diff against the golden or the expectation. A changed golden is blessed only when the RFC says the behaviour changed, and the PR updates the RFC in the same change.
3. **A flaky scenario** is a bug in the runner or the shard, never a retry. Find what reached the inbox out of order, fix it at the root (RFC-0007, "the system heals itself").
4. **An agent finding.** Reproduce it by replaying the kept op-log, write the smallest scenario that fails, then fix. Link the finding report in the PR.
5. **A player's bug report.** Boot a shadow shard at the reported tick (§3), reproduce, then the same as an agent finding.

## Invariants

1. Scenario and exploration runs write only under `std::env::temp_dir()` and bind only loopback addresses (`AGENTS.md` invariant 7, extended to sockets).
2. `Clock::Stepped` is reachable only through the library API, never from `uo-server` or its config.
3. A scenario in the gate produces the same fact stream on every run; the nightly job runs each scenario twice and compares.
4. Every scenario run ends with RFC-0008 invariants 1 and 2 checked on its own op-log.
5. Agents are never in the merge gate; their findings enter only as scenarios.
6. `uo-bot` depends only on `uo-types`, `uo-crypto` and `uo-protocol`, and contains no copyleft code.

## Alternatives rejected

- **A test region or facet inside the live shard.** It would share the tick loop, serials, op-log and view range with players; one bad test could reach them.
- **Navrey `-headless` as the test client.** C# outside cargo, SDL and EA data, one character per process, fixed files in `/tmp`. Kept only for client compatibility (§8).
- **Waiting for track B.** It starts after the GPUI spike; testers are needed now, and `uo-bot` becomes part of track B rather than competing with it.
- **Declarative scenario files (YAML or TOML) first.** Agents write them easily, but every new action needs parser and runner work, and Rust checks scenarios at compile time. A declarative layer may come later if agent-written scenarios need one.
- **Sleeps and retries for timing.** They hide the races the stepped clock removes.
- **LLM agents in the gate.** Not reproducible and not free.

## Rollout

Each task is one issue, one branch, one PR (RFC-0007).

| # | Task | Crates |
| :--- | :--- | :--- |
| 1 | `uo-bot`: extract the session, framing and perception from `uo-smoke` and the `uo-world` test client; both move onto it | `uo-bot`, `uo-smoke`, `uo-world` (tests), `uo-protocol` |
| 2 | `Micromap` builder with synthetic tiledata; the `uo-world` test map uses it | `uo-scenarios` (or a `uo-data` test feature, open question) |
| 3 | `Clock::Stepped`, `ShardHandle::step` and `inbox_seq` | `uo-world` |
| 4 | `uo-scenarios` runner: direct and wire transports, replay check, goldens, `cargo xtask scenarios` | `uo-scenarios`, `xtask` |
| 5 | `smoke` as the first scenario; `core` tag | `uo-scenarios`, `uo-smoke` |
| 6 | Scenarios for RFC-0012 to RFC-0016 | `uo-scenarios` |
| 7 | Scenarios for RFC-0019, RFC-0020 and the A* | `uo-scenarios` |
| 8 | Selection by `--since`, `scenarios.yml`, `xtask check` runs the selection | `xtask`, CI |
| 9 | Coverage test and the `AGENTS.md` rule | `uo-scenarios`, `AGENTS.md` |
| 10 | Observation and action contract on `uo-bot`, NDJSON bridge (from `feat/uo-smoke-json-bot`), then MCP | `uo-bot` |
| 11 | `scenario-writer` agent, exploration charters and the finding report format | `.claude/agents`, `.agents/guides` |
| 12 | Navrey compatibility script against a test shard | `notatree-cuo` |
| 13 | Shadow shard from a database copy on a forked branch | `uo-scenarios`, `uo-world` |

Tasks 1 to 3 are independent and can run in parallel; 4 needs all three; 5 to 9 follow 4; 10 to 13 follow 8.

## Open questions

- **Waiting for the inbox.** Counting the packets that reach the inbox needs each bot action to say whether it does (a ping does not). Is a per-session "received" counter on the shard simpler?
- **Where the micromap lives:** in `uo-scenarios`, or behind a test feature of `uo-data` so `uo-data`'s own tests use it too?
- **Goldens:** names in place of serials read better; are serials stable enough under the stepped clock to keep them as they are?
- **Real-assets scenarios in CI:** a self-hosted runner with the owner's client data, or only local runs?
- **Exploration models and budget:** which models, how many tokens a night, and where the finding reports go (issues, or a file in the repository)?
