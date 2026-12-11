# AGENTS.md — `uo-db`

- **Persistence only**: `uo-db` maps a `uo_ecsr` world snapshot to SQLite tables and back. It MUST NOT contain gameplay rules and MUST NOT depend on `tokio` or `flecs_ecs`.
- **Allowed internal deps**: Strictly `uo-types` and `uo-ecsr` (enforced by `boundary-guard`).
- **Single writer**: one `WorldDb` per shard thread; never shared across threads.
- **Tests**: write ONLY inside `std::env::temp_dir()` (or use the in-memory database).
- **Contract**: `uo_ecsr::EcsrWorld::snapshot()` → `WorldDb::save_world` → `load_world` → `EcsrWorld::from_snapshot` MUST round-trip to an identical snapshot (`tests/ecsr_round_trip.rs`). Bump `SNAPSHOT_FORMAT_VERSION` and add a migration together, never one without the other.
- **Op-log (RFC-0008)**: `ops` is append-only (triggers abort `UPDATE`/`DELETE`); never edit or delete facts outside a dedicated compaction migration. Fact payloads reuse the component JSON in `mapping.rs`; `OpKind` (facts, codes below 100) and `CommandKind` (commands, codes from 100) are on-disk format, never renumber. `append_tick` writes a command row before the facts it caused, which store its id in `cause`; `facts_after` and recovery read facts only (`kind < 100`); `ops_after` / `load_replay` read both, in id order, through the same row decoder (`read_ops`). `open_read_only` is for sidecar readers: it never creates, migrates or writes. Every world save writes a `checkpoints` row in the same transaction.
