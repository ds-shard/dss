# AGENTS.md — `uo-ecsr`

- **Not-a-Tree Philosophy (RFC-0001)**:
  - Model containment (`ContainedIn`), equipment (`EquippedBy`), facet placement (`InFacet`), faction membership (`MemberOf`), combat hostility (`HostileTo`), alliances (`AlliedWith`), and templates (`flecs::IsA`) as Flecs v4 `(Relationship, Target)` pairs.
  - Never introduce monolithic OOP class hierarchies or mega-enums of entity kinds.
- **Zero I/O**: `uo-ecsr` MUST NEVER depend on `tokio`, `uo-net`, or raw sockets. Every mutation and query must be deterministic and unit-testable in memory.
- **Serial index invariant**: Every networked entity registered with a UO `Serial` MUST stay in sync in the bi-directional `Serial <-> Entity` map, and despawning MUST remove its mapping.
- **Acyclic containment**: Reject moving a container into itself or any of its descendants before mutating `ContainedIn`.
- **Spatial grid choke-point**: `EcsrWorld::sync_grid` is the ONLY writer of the `SpatialGrid`; every mutation of `Position`, `InFacet`, `ContainedIn`, `EquippedBy` or `HeldBy` MUST call it. Range queries go through the grid, never through full ECS scans.
- **Drag-and-drop**: a lifted item carries the exclusive `(HeldBy, mobile)` pair plus `LiftOrigin`. Drops validate before mutating (a refused drop leaves the item held); `rollback_held_item` restores the origin or falls back to the holder's feet, and `despawn` of a holder rolls back first: items are never lost or duplicated.
- **Snapshots**: `snapshot()` exports only instance-owned components (inherited `IsA` values stay on prefabs) in deterministic order; `from_snapshot` MUST round-trip to an identical snapshot (`snapshot_round_trips_losslessly`).
- **Tick pipeline**: phase order `Drain → Dispatch → Timers → Ai → Combat → Decay → Flush → Transmit` is owned by `TickPhase::ALL` and mirrored as a Flecs `DependsOn` chain (`PhaseEntities::register`). Never add a phase elsewhere or reorder by registration. `EcsrWorld::tick` runs, per phase: built-ins (Timers fires the wheel), then the `TickHost` hook, then that phase's Flecs systems (one-phase pipeline).
- **Determinism**: simulation reads time only from the tick counter / `TickClock` singleton (fixed `tick_dt`), never wall clocks; iteration that feeds outputs is ordered (serial, insertion sequence), never `HashMap` order. Equal inputs MUST give equal `snapshot()`s (`same_inputs_give_identical_snapshots`).
- **Flecs systems** (`phase_system`) may only mutate plain value components. Moving, relating, spawning or despawning goes through `EcsrWorld` methods from a `TickHost` so the serial index and grid stay consistent.
- **Timers**: `TimerWheel` payloads are data only (`TimerPayload { kind, arg }`, no closures); firing order is `(due tick, insertion seq)`; `despawn` MUST cancel the entity's timers. Timer state and the tick counter are not part of `WorldSnapshot` (yet).
- **Targeting**: only through `set_target` / `clear_target` / `target_of` on the exclusive `(Targeting, target)` pair; Flecs drops it when the target is deleted.
