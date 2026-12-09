# AGENTS.md — `uo-db`

- **Persistence only**: `uo-db` maps a `uo_ecsr` world snapshot to SQLite tables and back. It MUST NOT contain gameplay rules and MUST NOT depend on `tokio` or `flecs_ecs`.
- **Allowed internal deps**: Strictly `uo-types` and `uo-ecsr` (enforced by `boundary-guard`).
- **Single writer**: one `WorldDb` per shard thread; never shared across threads.
- **Tests**: write ONLY inside `std::env::temp_dir()` (or use the in-memory database).
- **Contract**: `uo_ecsr::EcsrWorld::snapshot()` → `WorldDb::save_world` → `load_world` → `EcsrWorld::from_snapshot` MUST round-trip to an identical snapshot (`tests/ecsr_round_trip.rs`). Bump `SNAPSHOT_FORMAT_VERSION` and add a migration together, never one without the other.
