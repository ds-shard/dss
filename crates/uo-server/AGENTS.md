# AGENTS.md — `uo-server`

- **Thin CLI entrypoint**:
  - `uo-server` MUST remain a thin executable wiring config loading (defaults < TOML file < CLI flags), `tracing-subscriber` logging, `uo-world::spawn_shard`, and graceful Ctrl-C shutdown.
  - `--replay` runs `uo-world::replay_op_log` on the configured `db_path` (same terrain and spawn as the shard) instead of serving, prints the report and exits 0 only when the log is reproduced. The replay logic stays in `uo-world`.
  - `--at-tick <tick>` runs `uo-world::world_at_tick` on the configured `db_path` instead of serving, prints a summary of the rebuilt world and exits 0 when the history reaches that tick. `--branches` lists the timeline branches the same way. The three read-only modes exclude each other. `--branch <id>` and `--rewind-to <tick>` set `ShardConfig::timeline` for a normal boot and are rejected beside a read-only mode.
  - Never put protocol codecs, ECS components, or gameplay logic inside `uo-server`; keep those in `uo-protocol`, `uo-ecsr`, and `uo-world`.
- **Config file**: `--config <file>` or `./uo-server.toml` if present (gitignored; template `uo-server.example.toml` at the repo root). Keys `name`, `ip`, `port`, `data_dir`, `db_path`, plus `[[creatures]]` spawn rules (RFC-0019/0020) and `[[item_types]]`/`[[items]]` ground items (RFC-0021), all checked in `FileConfig::parse`; unknown keys are rejected; relative paths resolve against the file's directory. `--flat` drops `data_dir`.
- **Metrics file (RFC-0022)**: when `UO_METRICS_FILE` is set, `write_metrics` appends each `ShardMetrics` snapshot the shard publishes (every 20 ticks and at shutdown) as a JSON `MetricsLine`; `uo-bench` reads it. An env var, not a flag, so older binaries ignore it.
- **Allowed internal deps**: Strictly `uo-types`, `uo-net`, and `uo-world` (enforced by `boundary-guard`).
