<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-bench

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Load generator and comparison for the performance pipeline ([RFC-0022](../../rfcs/0022-performance-pipeline.md)).

## Files

| File | What it is |
| --- | --- |
| [`bim_scale.rs`](../../../crates/uo-bench/src/bim_scale.rs) | Scale benchmark for BIM-lite buildings ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) Cycle 7 / Rafdonia decision). |
| [`bot.rs`](../../../crates/uo-bench/src/bot.rs) | One simulated player ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §3): logs in, walks to its home, then wanders, pings and talks while timing every answer the shard gives it. |
| [`compare.rs`](../../../crates/uo-bench/src/compare.rs) | Compares the runs of two revisions ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §5) and writes the Markdown report. |
| [`hunt.rs`](../../../crates/uo-bench/src/hunt.rs) | What a hunting bot knows of the creatures around it ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §3), read from the packets a client draws them by: it goes for the nearest and stays on it until it falls or gets away. |
| [`lib.rs`](../../../crates/uo-bench/src/lib.rs) | Load generator and comparison for the performance pipeline ([RFC-0022](../../rfcs/0022-performance-pipeline.md)). |
| [`main.rs`](../../../crates/uo-bench/src/main.rs) | `uo-bench`: runs a load scenario against a `uo-server` binary, or compares runs ([RFC-0022](../../rfcs/0022-performance-pipeline.md)). |
| [`procstat.rs`](../../../crates/uo-bench/src/procstat.rs) | Reads the server process's resource use from Linux `/proc` ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §1). |
| [`report.rs`](../../../crates/uo-bench/src/report.rs) | A run's results ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §4): one JSON file of flat, named metrics per run. |
| [`run.rs`](../../../crates/uo-bench/src/run.rs) | One run ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §3–§4): start a `uo-server` binary, bring the bots to steady state, measure a window from three sides, stop everything and write the report. |
| [`scenario.rs`](../../../crates/uo-bench/src/scenario.rs) | Scenario files ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §3): what load to put on a shard, and for how long. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `bim_scale.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BUDGET_RSS_DELTA_MIB` | `256` | [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) Option 2 (full Rafdonia migration) budget thresholds. |
| `BUDGET_DB_SIZE_MIB` | `64` |  |
| `BUDGET_IDLE_TICK_P99_US` | `500` |  |
| `BUDGET_ACTIVE_TICK_P99_US` | `5_000` |  |

### `bot.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_PENDING_MOVES` | `4` | Most moves a bot leaves unanswered before it waits instead of sending another, as a client's fast-walk queue does. |
| `TRAVEL_INTERVAL_MS` | `200` | Milliseconds between moves while a bot travels to its home, before measuring starts. It runs there, and this is as fast as the shard lets anyone run on foot. |
| `LOGIN_RETRY_LIMIT` | `50` | How long a bot keeps retrying a refused login before giving up. |
| `ASIDE` | `3` | Moves a hunting bot makes some other way after a refused step, to get round a wall. |
| `IDLE_READ_TIMEOUT` | `Duration::from_secs(600)` | Longest silence from the shard a bot accepts once in the world. |
| `MAP_CHANGE_HEAD` | `[0xBF, 0x00, 0x06, 0x00, 0x08]` | The first bytes of a map change: `0xBF`, its length (6) and subcommand 8. |
| `SIGHTS` | `[0x1D, 0x77, 0x78]` | The packets that show a hunting bot the creatures around it; no other bot decodes them. |

### `hunt.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SIGHT` | `uo_world::DEFAULT_AOI_RANGE` | How far off a creature may be for a bot to go for it, in tiles: what a client is shown. |
| `ASK_AGAIN` | `Duration::from_secs(3)` | How often a bot asks again for the fight it is in: a knockout ends it on the shard's side. |
| `REFUSALS` | `5` | Steps refused in a row after which a bot stands still for `BREATHER`: it is walled in, or lies knocked out, and a client does not run on the spot either. |
| `BREATHER` | `Duration::from_secs(1)` |  |

### `main.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `UNPLAYED` | `3` | Exit status of a run whose report says the server did not play the scenario (`RunReport::unplayed`); `cargo xtask perf` forgives it on the base side only. |

### `report.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `REPORT_SCHEMA` | `1` | Version of the report format; bumped when a metric changes meaning. |

### `scenario.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_BOTS` | `60_000` | Most bots one bench drives; each gets its own loopback address ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §3). |
