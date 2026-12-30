<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# xtask

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Mechanical governance ratchets and the local gate of `dss`.

## Files

| File | What it is |
| --- | --- |
| [`bim.rs`](../../../xtask/src/bim.rs) | Structural guard for `data/places/` documents and `materials.toml` ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §9). |
| [`carta.rs`](../../../xtask/src/carta.rs) | `cargo xtask carta`: the shard's land as cartas, and whether it is still what `data/carta.lock.toml` says ([RFC-0068](../../rfcs/0068-the-carta-map-format.md)). The rules are `uo_data::carta`'s; a test of `uo-data` holds every change to the lock. |
| [`code_docs.rs`](../../../xtask/src/code_docs.rs) | `docs/reference/code/`: the code described by itself, written by `cargo xtask docs`, and `code-reference-guard`, which fails when a page no longer says what the code says ([RFC-0056](../../rfcs/0056-documentation-that-writes-itself.md)). |
| [`fuzz.rs`](../../../xtask/src/fuzz.rs) | `cargo xtask fuzz` — runs the libFuzzer targets in `fuzz/` (issue #153). |
| [`main.rs`](../../../xtask/src/main.rs) | Mechanical governance ratchets and the local gate of `dss`. |
| [`perf.rs`](../../../xtask/src/perf.rs) | `cargo xtask perf`: builds `uo-server` at two revisions and compares them under load with `uo-bench` ([RFC-0022](../../rfcs/0022-performance-pipeline.md) §5). |
| [`rfcs.rs`](../../../xtask/src/rfcs.rs) | `rfc-index-guard` (#161): `docs/rfcs/README.md` stays true to the RFC files, numbers are never reused or skipped, and every supersession is marked on both sides. The rules live in that README ("Status, supersession and numbers"); this guard only checks them. |
| [`roadmap.rs`](../../../xtask/src/roadmap.rs) | `docs/reference/roadmap/`: the shard maturity matrix generated from `docs/roadmap.toml`, and `roadmap-guard`, which validates the manifest and fails when the generated pages drift ([RFC-0056](../../rfcs/0056-documentation-that-writes-itself.md)). |
| [`roadmap/sync.rs`](../../../xtask/src/roadmap/sync.rs) | `cargo xtask roadmap sync`: the state of each slice of `docs/roadmap.toml`, from the issues it links ([RFC-0056](../../rfcs/0056-documentation-that-writes-itself.md) §8). |
| [`scope.rs`](../../../xtask/src/scope.rs) | Which crates a change affects: those it touches and every crate that depends on them. |
| [`swarm.rs`](../../../xtask/src/swarm.rs) | Confidence-gated routing for external swarm workers ([RFC-0011](../../rfcs/0011-confidence-gated-swarm-routing.md)). |
| [`tables.rs`](../../../xtask/src/tables.rs) | `cargo xtask tables`: the catalogs of `data/`, written out as Markdown tables to read (`docs/design/catalogs/`), and `catalog-tables-guard`, which fails when a table no longer says what its catalog says. |
| [`wiki.rs`](../../../xtask/src/wiki.rs) | `cargo xtask wiki`: the pages of `docs/` as a site with a menu and a search box, and `wiki-guard`, which fails when a page of it links to a file that is not there ([RFC-0056](../../rfcs/0056-documentation-that-writes-itself.md)). |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `code_docs.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_VALUE` | `80` | Longest value a number is shown with. Past it, it is a table, to be read in its file. |
| `WAIT` | `5 * 20` | How long: 5 s ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md)). |
| `RANGE` | `[ 2, 3, ]` | Least and most. |
| `WIDE` | `Duration::from_secs(30)` |  |

### `fuzz.rs`

| Number | Value |
| --- | --- |
| `DEFAULT_SECONDS` | `60` |

### `main.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ROOT_AGENTS_MAX_BYTES` | `20 * 1024` |  |
| `MAX_SOURCE_LINES` | `2_000` | Most lines a Rust source file under `crates/*/src` or `xtask/src` may hold. A system lives in its own file, so agents working on different systems rarely touch the same one. |

### `perf.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DEFAULT_REPEAT` | `3` |  |
| `UNPLAYED` | `3` | Exit status of `uo-bench run` for a server that did not play the scenario: it refused the config, or too few bots did what the scenario is for. The report it wrote says which. |

### `roadmap/sync.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PROJECT` | `1` | The project whose `Status` says that work started ([RFC-0039](../../rfcs/0039-github-projects-issue-workflow.md)). |
| `MAX_EVIDENCE` | `4` | The most evidence paths written for a slice that became `done`. |

### `swarm.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_ATTEMPTS` | `4` | Most parallel attempts per slice: about five builders fit on one machine ([RFC-0007](../../rfcs/0007-autonomous-agent-swarm.md)). |
| `POOL_STRENGTH` | `4.0` | Prior strength, in pseudo-observations, of a model's global rate over a bucket. |
| `TASK_STRENGTH` | `2.0` | Prior strength of a bucket's rate over one task (slices vary more than buckets do). |
| `MIN_CALIBRATION_PAIRS` | `30` | Calibration needs this many joined (prediction, outcome) pairs before it is trusted. |
| `TIER_STRENGTH` | `8.0` | Default weight, in pseudo-observations, of a `--tiers` distribution once its source is calibrated (uncalibrated sources are capped at `EVIDENCE_CAP` regardless). |
| `EVIDENCE_CAP` | `2.0` | Most pseudo-observations an uncalibrated external decision model may add per worker model. |
| `GATE_COST` | `0.5` | Lead's re-run of the gate on one candidate. |
| `REVIEW_COST` | `4.0` | One review of the chosen candidate (`boundary-reviewer` round plus lead reading). |
| `OWNER_COST` | `100.0` | Handing a slice back to the owner after Claude also failed. |
| `ROUND_COST` | `6.0` | The delay of one more dispatch-and-gate round after every attempt failed. |
