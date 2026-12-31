# RFC-0022: A Performance Pipeline That Compares Two Revisions

- **Status:** Accepted (2026-12-14)
- **Owner:** `uo-bench` (load, sampling, reports), `uo-world` (shard metrics), `uo-ecsr` (census), `uo-server` (metrics file), `xtask` (`perf`), `.github/workflows/perf.yml`
- **Depends on:** RFC-0003 (local === CI), RFC-0008 §1 (tick discipline), RFC-0018 (the 100 players / 1,000 mobiles target)

## Context

Changes such as sharing item and mobile looks through Flecs `(OnInstantiate, Inherit)` (RFC-0021) are made for memory and speed, but nothing measures memory or speed. The gate (`cargo xtask check`) proves behaviour; it says nothing about whether a change made the shard heavier or its ticks slower. RFC-0018's target (about 100 players online, 1,000 mobiles, 200 of them with minds) needs a number to be held against, and a way to see which change moved it.

What is wanted is one repeatable question: *given revisions A and B, what changed in RAM, CPU, tick time and the latency a player feels, under the same synthetic load?* It must run on a laptop and in CI, and stay honest about noise.

## Decision

### 1. Three vantage points, one run

A run boots a real `uo-server` binary as a child process with a scenario, drives it with simulated clients over TCP, and measures from three places at once:

| Vantage | Measures | Works on a revision without this RFC? |
| :--- | :--- | :--- |
| The OS (`/proc/<pid>`) | RSS (at the end, peak in the window, `VmHWM`), CPU of the whole process and of the `uo-world-loop` thread, threads, disk bytes written | Yes |
| The clients (`uo-bench` bots) | Move (`0x02` → `0x22`), ping (`0x73`) and speech (`0xAD` → own `0xAE`) round trips, login time, rejected moves, moves held back by a full queue, disconnects, bytes and packets received by packet id | Yes |
| The shard (`ShardMetrics`) | Tick time histogram, time per tick phase, ticks over budget and skipped, events applied, op-log entries, autosave time, census (serials, grid, creatures, Flecs tables, pair and component ids), who is up (creatures awake and fighting, players fighting and knocked out) | No: those fields are reported as missing |

Measuring from outside first means a baseline older than the pipeline still yields the numbers that matter most, and the shard's own view only adds detail.

### 2. Shard metrics are write-only to the simulation

`ShardState` times each `run_tick` phase with `Instant` and records into fixed-bucket histograms (`uo_world::metrics::Histogram`: exact below 32 µs, then 16 sub-buckets per power of two, about 6 % resolution, cumulative and subtractable). Nothing in the simulation ever reads them, so RFC-0008's "wall time never reaches the simulation" still holds, and a replay is unaffected. Every 20 ticks, and at shutdown, the loop publishes a `ShardMetrics` snapshot on a `watch` channel (`ShardHandle::metrics`). The cost is one `Instant::now()` per phase and one clone per second.

`uo-server` writes the snapshots as JSON lines (`MetricsLine`: the snapshot and the time it was written), one per second, to the file named by the `UO_METRICS_FILE` environment variable. An environment variable rather than a flag, because an older binary ignores it instead of refusing to boot. The same file serves anyone watching a live shard.

Phases are named, not fixed: a new step in `run_tick` (items, minds) gets its own phase name, and the report shows whatever phases a revision has.

### 3. Scenarios are files, load is simulated players

A scenario (`crates/uo-bench/scenarios/*.toml`) holds three tables: `[run]` (warm-up, measured seconds, login timeout), `[load]` (number of bots, how far apart their homes are, how far they wander, how often they move, ping and speak) and `[server]`, which can name a plain `uo-server.toml` beside it (`*.server.toml`) and say whether the shard has a database. Creatures and items therefore come from the same keys a real shard uses, and the file can be run by hand. The bench always adds `--ip`, `--port`, `--flat` and, with a database, `--db-path`, flags every revision has had. The bundled ones:

- `smoke`: 5 bots on an empty world, for a quick check of the pipeline itself;
- `town`: 50 bots and 60 creatures crowded around the spawn point, the worst case for view broadcasts (every move is seen by every bot);
- `items`: the town crowd with 100 ground items of 4 shared types (RFC-0021) in view, so every bot is sent every item on entry; older binaries reject its config;
- `shard`: RFC-0018's target, 100 bots on a 10 × 10 grid 40 tiles apart and 1,000 creatures in 10 herds among them, of which those near a bot are awake;
- `rafdonia-portal`: 100 bots crowded on Rafdonia's plaza (RFC-0033 §2.2, on a flat world) who go down to the Labyrinth's first floor, half through the Blue portal and half through the Red one, and are all thrown back at once when it closes. `labyrinth_hurry` in its server config, a test aid, makes the shard's tick leap over the long stretches of the timetable, so a cycle takes 58 s of the window's 60 s: every run holds one opening of each portal and one expulsion, whatever moment it starts at;
- `floor1-nests`: 100 swordsmen who wait on Rafdonia's plaza until all are in, go down together through the Blue portal and fight in the sixteen nests of the Labyrinth's first floor (RFC-0045 §3), on the cavern as it is dug and on the real timetable. Two test aids of the server make it possible: `stand_in_land` grows the shard's own land on tile data made up in memory, so walls stop steps, paths and sight without client files, and `labyrinth_landing = "nests"` spares the bots the walk from where players arrive. The dead do not rise within a cycle (RFC-0043 §5), so the window opens five seconds after they go and lasts 30 s. First figures: [experiment 0002](../experiments/0002-labyrinth-floor1-awake.md).

Bots reuse `uo-smoke`'s wire client (now a library, `WireClient`) and follow the real login: `0xEF`/`0x80` → `0xA0` → relay → `0x91` → character create or pick → `0x55`. With a database, each bot's account is created on its first login, so the Argon2 cost of a login is paid as on a real shard. Each bot connects from its own loopback address (`127.x.y.z`, Linux only), so the login guard sees separate hosts and its per-host limits on new accounts hold, and a busy refusal is retried with a back-off, as a real crowd would. Bots then travel to their home (running, 200 ms a step) and wander around it (`wander`) at the scenario's pace. Their choices come from a generator seeded by their index, so two runs make the same moves.

A creature no player is near is asleep and costs next to nothing, so a count of creatures says little about a load. The shard therefore tells once a second how many are awake (a player within their wake range) and how many are fighting, and the report gives the mean and the least of each over the window (`shard.life.*`). A scenario with a `[hunt]` table asks for a fewest number of creatures fighting on average, and for every bot to be on the floor for the whole window; a run without them did not play the scenario, as below.

A scenario with a `[portals]` table asks for a fewest number of crossings through each portal inside the window. A run with fewer, or against a server that refuses the scenario's config because it predates one of its keys, did not play the scenario, and its figures are left out (what each tool does then: `crates/uo-bench/AGENTS.md`).

Bots decode only the packets they act on and count every other one by id, so a server that sends packets the bench does not know (a newer revision) is still measured.

### 4. Only the steady state is measured

Bots log in and travel home first; then the warm-up runs; then the window opens. Client figures are recorded only inside the window, and a round trip is timed only when its request was sent inside it; process figures are read at both ends of it, and RSS once a second inside it for the peak; shard figures are the difference between the last snapshot written at or before the window opens and the last written before it closes (the snapshot written at shutdown is left out). Argon2 logins, creature spawning and the boot checkpoint therefore stay out of the numbers, and rates are per second of the window.

Less load can look faster. A run in which any bot did not get home before the login timeout, or dropped out before the window closed, is marked incomplete (`incomplete` in its report, with the reason); `compare` leaves it out and says so. The scenario's server config may not set `db_path`: the bench decides whether there is a database and gives each run a fresh one, so a benchmark never writes into a real world.

### 5. Comparing two revisions

`cargo xtask perf --base <rev> [--head <rev>] [--scenario <name>]… [--repeat <n>]` builds `uo-server` in release for each revision (a temporary `git worktree` of its own, a shared target directory, the binary cached by commit and by a sum of the compiler version and `RUSTFLAGS`, so a toolchain change rebuilds the base as well), builds `uo-bench` once from the current tree, and runs the scenarios alternating base and head (A B B A …) so drift on the machine hits both sides alike. `--head` defaults to the working tree, uncommitted changes included.

`uo-bench compare` turns the run reports (`*.json`, one per run) into a Markdown table per scenario: median of each side, change in percent, and the range over the repeats. A change is called out only when it exceeds the threshold (5 % by default) *and* the two ranges do not overlap; everything else reads as noise. Each metric knows whether lower or higher is better.

### 6. CI reports, it does not gate

`.github/workflows/perf.yml` runs on pull requests carrying the `perf` label and on demand (`workflow_dispatch` with base and head). It compares the PR's base branch with the PR, writes the report to the job summary, keeps the run reports as an artifact, and keeps one comment on the PR up to date. It is not a `land` gate: shared runners are noisy, and a 6 % swing there is weather. Numbers worth a decision are taken on one quiet machine with more repeats.

## Alternatives rejected

- **Criterion microbenchmarks only:** good for one function, blind to what a player feels, to memory, and to the interaction of view broadcasts, creatures and the op-log under load. They can still be added for hot functions.
- **Running bots and shard in one process:** the bots' own CPU and memory would be counted as the shard's.
- **A metrics HTTP endpoint (Prometheus):** more code and a port to manage for the same numbers; it fits a live-shard dashboard later, fed by the same `ShardMetrics`.
- **Gating merges on performance:** see §6.

## Follow-ups

- Scenarios with minds once RFC-0018 phase 1 lands, and with items carried and dropped by bots.
- A persistence scenario that forces autosaves and history compaction into the window.
- Terrain scenarios on a UO install's own tile data when CI can have it; `floor1-nests` has the real shapes on made-up tiles.
- A live view of `UO_METRICS_FILE` (`uo-bench watch`) or an endpoint for a running shard.
