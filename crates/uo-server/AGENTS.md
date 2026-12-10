# AGENTS.md — `uo-server`

- **Thin CLI entrypoint**:
  - `uo-server` MUST remain a thin executable wiring config loading (defaults < TOML file < CLI flags), `tracing-subscriber` logging, `uo-world::spawn_shard`, and graceful Ctrl-C shutdown.
  - Never put protocol codecs, ECS components, or gameplay logic inside `uo-server`; keep those in `uo-protocol`, `uo-ecsr`, and `uo-world`.
- **Config file**: `--config <file>` or `./uo-server.toml` if present (gitignored; template `uo-server.example.toml` at the repo root). Keys `name`, `ip`, `port`, `data_dir`, `db_path`; unknown keys are rejected; relative paths resolve against the file's directory. `--flat` drops `data_dir`.
- **Allowed internal deps**: Strictly `uo-types`, `uo-net`, and `uo-world` (enforced by `boundary-guard`).
