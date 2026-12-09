# AGENTS.md — `uo-ecsr`

- **Not-a-Tree Philosophy (RFC-0001)**:
  - Model containment (`ContainedIn`), equipment (`EquippedBy`), facet placement (`InFacet`), faction membership (`MemberOf`), combat hostility (`HostileTo`), alliances (`AlliedWith`), and templates (`flecs::IsA`) as Flecs v4 `(Relationship, Target)` pairs.
  - Never introduce monolithic OOP class hierarchies or mega-enums of entity kinds.
- **Zero I/O**: `uo-ecsr` MUST NEVER depend on `tokio`, `uo-net`, or raw sockets. Every mutation and query must be deterministic and unit-testable in memory.
- **Serial index invariant**: Every networked entity registered with a UO `Serial` MUST stay in sync in the bi-directional `Serial <-> Entity` map, and despawning MUST remove its mapping.
- **Acyclic containment**: Reject moving a container into itself or any of its descendants before mutating `ContainedIn`.
