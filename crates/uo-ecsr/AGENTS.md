# AGENTS.md — `uo-ecsr`

- **Not-a-Tree Philosophy (RFC-0001)**:
  - Model containment (`ContainedIn`), equipment (`EquippedBy`), facet placement (`InFacet`), faction membership (`MemberOf`), combat hostility (`HostileTo`), alliances (`AlliedWith`), and templates (`flecs::IsA`) as Flecs v4 `(Relationship, Target)` pairs.
  - Never introduce monolithic OOP class hierarchies or mega-enums of entity kinds.
- **Zero I/O**: `uo-ecsr` MUST NEVER depend on `tokio`, `uo-net`, or raw sockets. Every mutation and query must be deterministic and unit-testable in memory.
- **Serial index invariant**: Every networked entity registered with a UO `Serial` MUST stay in sync in the bi-directional `Serial <-> Entity` map, and despawning MUST remove its mapping.
- **Acyclic containment**: Reject moving a container into itself or any of its descendants before mutating `ContainedIn`.
- **Spatial grid choke-point**: `EcsrWorld::sync_grid` is the ONLY writer of the `SpatialGrid`; every mutation of `Position`, `InFacet`, `ContainedIn`, `EquippedBy` or `HeldBy` MUST call it. Range queries go through the grid, never through full ECS scans.
- **Drag-and-drop**: a lifted item carries the exclusive `(HeldBy, mobile)` pair plus `LiftOrigin`. Drops validate before mutating (a refused drop leaves the item held); `rollback_held_item` restores the origin or falls back to the holder's feet, and `despawn` of a holder rolls back first: items are never lost or duplicated.
- **Ordered collections only**: no `HashMap` / `HashSet` in this crate (or `uo-world`); use `BTreeMap` / `BTreeSet` so iteration order never depends on a hash seed (RFC-0008 invariant 4, enforced by `cargo xtask guards`).
- **Facts (RFC-0008)**: every `&mut self` mutator changes the world only through the fact-emitting primitives (`spawn_entity`, `set_component`, `remove_component`, `relate`, `unrelate_all`, `ensure_faction`, plus the recorded despawn), never through raw Flecs calls. While `set_fact_recording(true)`, each successful mutation emits at least one `Fact`; `apply_fact` replays them with no game rules and records nothing. `tests/fact_replay.rs` checks snapshot + facts == live snapshot.
- **Commands (RFC-0008 phase 3)**: `GameCommand` is plain data (an intent with the acting mobile's `Serial`, never a Flecs id or a session); `uo-ecsr` defines it but never applies or logs it. `CommandRejection` codes (`as_str`) are on-disk format.
- **Snapshots**: `snapshot()` exports only instance-owned components (inherited `IsA` values stay on prefabs) in deterministic order; `from_snapshot` MUST round-trip to an identical snapshot (`snapshot_round_trips_losslessly`).
- **Flecs 4.2 fork**: `flecs_ecs` comes from `wramalho/Flecs-Rust` (pinned `rev` in the root `Cargo.toml`; API notes in its `FORK.md`). World operations execute immediately and only stages queue; `World` is `!Send`, so an `EcsrWorld` is built on the thread that runs it.
