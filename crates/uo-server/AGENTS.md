# AGENTS.md — `uo-server`

- **Thin CLI entrypoint**:
  - `uo-server` MUST remain a thin executable wiring CLI argument parsing (`--bind <addr>`), `tracing-subscriber` logging, `uo-world::spawn_shard`, and graceful Ctrl-C shutdown.
  - Never put protocol codecs, ECS components, or gameplay logic inside `uo-server`; keep those in `uo-protocol`, `uo-ecsr`, and `uo-world`.
- **Allowed internal deps**: Strictly `uo-types`, `uo-net`, and `uo-world` (enforced by `boundary-guard`).
