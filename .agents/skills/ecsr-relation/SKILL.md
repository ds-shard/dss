---
name: ecsr-relation
description: Playbook for designing RPG game mechanics with Flecs v4 Entity-Entity relationships in uo-ecsr.
---

# Designing an ECSR Mechanic (Not-a-Tree)

1. **Reject OOP inheritance trees**:
   - Do not create monolithic enums or deep structs representing `Item -> Weapon -> Sword -> MagicSword`.
   - Compose behavior via orthogonal components + Flecs `(Relationship, Target)` pairs.
2. **Choose relationship properties explicitly**:
   - **Hierarchy / containment**: `ContainedIn` (or `flecs::ChildOf`) — acyclic, exclusive container parent.
   - **Exclusive slot / zone**: `InFacet` (`Exclusive`), `EquippedOn` with slot target.
   - **Symmetric social/combat graph**: `HostileTo`, `AlliedWith` (`Symmetric`).
   - **Prefab inheritance**: `flecs::IsA` so concrete items/NPCs inherit base stats/art from archetype prefabs and override only delta components.
   - **Lifecycle**: Define `OnDelete` / `OnDeleteTarget` policy so deleting a mobile or container never leaves dangling graph edges or leaked UO `Serial` mappings.
3. **Keep `uo-ecsr` I/O-free**:
   - Never import `tokio`, `uo-net`, or sockets. Emit domain events or return snapshots for `uo-world` to serialize.
4. **Write deterministic unit tests** in `crates/uo-ecsr` verifying relational queries, prefab overrides, and cleanup on entity deletion.
5. **Run `cargo xtask check`**.
