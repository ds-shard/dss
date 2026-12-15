# AGENTS.md — `uo-server`

- **Thin CLI entrypoint**:
  - `uo-server` MUST remain a thin executable wiring config loading (defaults < TOML file < CLI flags), `tracing-subscriber` logging, `uo-world::spawn_shard`, and graceful Ctrl-C shutdown.
  - `--replay` runs `uo-world::replay_op_log` on the configured `db_path` (same terrain and spawn as the shard) instead of serving, prints the report and exits 0 only when the log is reproduced. `--replay-from <tick>` runs `uo-world::replay_op_log_from` the same way (from the checkpoint at or before the tick, plus the replayed-world-equals-newest-save check). The replay logic stays in `uo-world`.
  - `--at-tick <tick>` runs `uo-world::world_at_tick` on the configured `db_path` instead of serving, prints a summary of the rebuilt world and exits 0 when the history reaches that tick. `--branches` lists the timeline branches the same way. The four read-only modes exclude each other. `--branch <id>` and `--rewind-to <tick>` set `ShardConfig::timeline` for a normal boot and are rejected beside a read-only mode.
  - Never put protocol codecs, ECS components, or gameplay logic inside `uo-server`; keep those in `uo-protocol`, `uo-ecsr`, and `uo-world`.
- **Config file**: `--config <file>` or `./uo-server.toml` if present (gitignored; template `uo-server.example.toml` at the repo root). Keys `name`, `ip`, `port`, `data_dir`, `db_path`, plus `[[creatures]]` spawn rules (RFC-0019/0020) and `[[item_types]]`/`[[items]]` ground items (RFC-0021), all checked in `FileConfig::parse`; unknown keys are rejected; relative paths resolve against the file's directory. `--flat` drops `data_dir`.
- **Allowed internal deps**: Strictly `uo-types`, `uo-net`, and `uo-world` (enforced by `boundary-guard`).
