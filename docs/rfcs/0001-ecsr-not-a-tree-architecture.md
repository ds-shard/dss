# RFC-0001: ECSR ("Not-a-Tree") Architecture with Rust + Flecs v4

- **Status:** Accepted
- **Amended by:** [RFC-0034](0034-flecs-rust-fork.md) (decision 1: `flecs_ecs` comes from the project's fork of Flecs-Rust, on Flecs 4.2)
- **Owner:** `crates/uo-ecsr`

## Context

Traditional Ultima Online server emulators (RunUO, ServUO, ModernUO) model world entities using deep OOP class hierarchies (`Entity -> Item -> BaseWeapon -> BaseSword -> Katana`).
While familiar, deep inheritance trees fight custom RPG design: cross-cutting mechanics (cursed wearable containers, sentient weapons with factions, temporary status effects targeting specific body parts, dynamic guild/deity alliances) force awkward mixins, virtual dispatch cascades, and fragile serialization.

Pure Rust ECS engines (`hecs`, `bevy_ecs`) excel at flat component iteration, but lack first-class relational graph semantics (transitive/acyclic/symmetric/exclusive entity-entity pairs, wildcard queries, and `IsA` prefab inheritance backed by an archetype graph).

## Decision

1. **Use Rust + `flecs_ecs` (official Rust bindings over the Flecs v4 C core).**
   - `flecs_ecs` delivers 100% of Flecs v4's Entity-Component-System-Relationship (ECSR) engine while keeping our UO binary network parser and shard orchestration inside safe Rust (`#![forbid(unsafe_code)]` across workspace crates).
   - > Amended by [RFC-0034](0034-flecs-rust-fork.md): the bindings are no longer the official crate but the project's own fork of Flecs-Rust (`wramalho/Flecs-Rust`, Flecs 4.2.0), pinned by commit and kept for good.
2. **Model world topology as an Entity-Entity Relationship Graph ("Not-a-Tree"):**
   - Spatial placement: `(InFacet, FacetEntity)` (`Exclusive`) + `Position { x, y, z }`.
   - Containment: `(ContainedIn, ContainerEntity)` (`Exclusive`, `Acyclic`).
   - Equipment: `(EquippedBy, MobileEntity)` + `EquipSlot(Layer)` (or pair `(EquippedSlot, LayerEntity)`).
   - Ownership & Session binding: `(ControlledBy, SessionEntity)`.
   - Social & Combat graphs: `(HostileTo, OtherEntity)` (`Symmetric`), `(AlliedWith, OtherEntity)` (`Symmetric`), `(MemberOf, FactionEntity)`.
   - Archetype templates / Prefabs: `(flecs::IsA, PrefabEntity)`. Flecs v4 copies a prefab's components into each instance unless the component has the `(OnInstantiate, Inherit)` trait; look components (`Name`, `Body`, `Hue`, `Weight`) have it, so an NPC or item shares them with its prefab and owns only what it sets for itself, while `Stats` and other per-mobile state are copied (RFC-0021).
3. **Bi-directional `Serial <-> flecs::Entity` index:**
   - UO clients identify every mobile (`0x0000_0001..=0x3FFF_FFFF`) and item (`0x4000_0000..=0x7FFF_FFFF`) by a 32-bit big-endian `Serial`.
   - `EcsrWorld` keeps a `BTreeMap<Serial, Entity>` and each entity carries its `Serial`, so the map goes both ways, iterates in a fixed order (RFC-0008 invariant 4), and network packets and the op-log never expose raw Flecs 64-bit entity IDs.
4. **Strict I/O Isolation:**
   - `uo-ecsr` MUST NEVER import `tokio`, sockets, or `uo-net`. All world ticks are deterministic and unit-testable without a network stack.

## Rejected Alternatives

- **C++23 + Flecs native:** Zero FFI layer over Flecs, but sacrifices memory safety in untrusted UO binary framing and weakens mechanical agent-governance tooling compared to Cargo workspaces (`clippy`, `rustdoc -D warnings`, `xtask`).
- **Pure Rust `bevy_ecs`:** Lacks full Flecs relational query algebra (`Symmetric`, `Acyclic`, `IsA` prefabs, Flecs Explorer/REST) needed for a relationship-first RPG shard.
