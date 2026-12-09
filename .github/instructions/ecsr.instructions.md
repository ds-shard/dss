---
applyTo: "crates/uo-{ecsr,world}/**"
---

# ECSR / Flecs Review Bar

Verify against [RFC-0001](../../docs/rfcs/0001-ecsr-not-a-tree-architecture.md):

1. **Relationships over trees**: Containment, equipment, facet placement, combat hostility, alliances, and prefabs MUST be expressed with Flecs `(Rel, Target)` pairs.
2. **Serial index integrity**: Creating or despawning any networked entity MUST keep the bi-directional `Serial <-> flecs::Entity` map consistent (no dangling serials).
3. **Zero I/O in `uo-ecsr`**: `uo-ecsr` must stay deterministic and free of `tokio` or socket handles.
4. **Acyclic containment**: Moving a container into itself or one of its descendants must be rejected before mutating `ContainedIn`.
