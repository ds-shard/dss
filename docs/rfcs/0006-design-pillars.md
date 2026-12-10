# RFC-0006: Design Pillars — Rhizomatic Simulation, Procedural Worlds & Legible AI

- **Status:** Accepted
- **Owner:** Root workspace (`AGENTS.md`); every crate is checked against these pillars
- **Origin:** Product direction set by the project owner (2026-12-09)

## Context

RFC-0001 settles *how* we model the world (Flecs ECSR, no OOP trees). This RFC records *what the simulation is for*: the long-term pillars every feature, crate and agent PR is measured against. They are deliberately broader than UO wire compatibility. The UO client is one projection of the simulation, not its definition.

## Decision

### A. Engineering pillars

1. **Procedural world foundations.** Terrain is data, not a fixed asset. The data layer (`uo-data`) and its successors MUST support both **streaming generation** (chunks produced on demand at runtime) and **offline map updates** (regenerating or patching map/statics files). Readers already expose blocks behind a store abstraction (`LandStore`, `StaticsStore`); generators plug in at the same seam instead of bypassing it.
2. **Rhizomatic, rootless ECSR.** There is no root object, world tree or god class. Everything (items, mobiles, places, institutions, documents) is an entity linked by relations (RFC-0001). New features are new components or relations, never new subclass hierarchies or global flags.
3. **Agentic development framework.** The repository is built to be developed by agent teams: one owner per crate, fractal `AGENTS.md`, mechanical ratchets and local-equals-CI parity (RFC-0003).
4. **Automated agentic development.** Ardia-style automation: `land` label auto-merge, auditable waivers, and playbooks in `.agents/skills/`. Anything a reviewer checks twice becomes a ratchet in `cargo xtask guards`.
5. **AI, ML and JEV ("Type One Systems") as first-class actors.** Some critical systems (actant behaviour, polities, economy, the Mirror) will be driven by LLMs, ML models and JEV (TypeSafe's [Jev](https://docs.typesafe.ai/introduction), a System One model that answers typed questions with calibrated probability distributions; the swarm uses it first, RFC-0011). Interfaces stay model-agnostic: these systems read an observation digest and emit commands through the same bus as players (pillar B6).

### B. Simulation pillars

1. **Multiplicative chemistry & physics.** Orthogonal material properties (flammable, conductive, brittle, buoyant…) replace scripted puzzles (BotW / Noita / BG3). **Never write item-vs-item branches** (`if A hits B`); every verb applies a physical force, a voxel mutation or a material stimulus, and outcomes emerge from properties.
2. **Flat-ontology polities (Latour / Deleuze).** Humans, animals, documents, hiring platforms and Mirror spirits are equal actants forming fluid assemblages (*agencements*). Ownership, law and labour are mediated by **physical, destroyable, forgeable ECS entities** (a deed, a contract, a seal), never untouchable global flags.
3. **Deliberate non-pausable flow + deep time.** Kinetic real-time stakes without micro-pause spreadsheets. Branching **time rewind is a diegetic verb**, not a tactical pause. Physics is slow, weighty and strongly telegraphed. History is a lossless 1-week+ **Timeline DAG** on an outl.app-style **op-log**.
4. **Quantum Mirror World.** A congruent parallel realm with inverted voxel matter, spiritual macro-actants and cross-realm entanglement (Dishonored 2 / Outer Wilds). **Zero extra art assets**: differentiated by palette LUT swap, Sobel ink tint and phase-shimmer rim shaders.
5. **Tiered agency & legible apophenia.** Hundreds of cheap regular mobiles feed a homeostatic cast of promoted Heroes / Villains / Actants whose causality is always legible. **Every AI decision emits a diegetic signifier and a causal log entry**; black-box ML never overrides readability.
6. **Headless, declarative, CLI/MCP-native.** The simulation has zero GPU/UI coupling, is authored in declarative data files and is playable end to end over JSON-RPC / MCP. Human clients, CLI scripts, LLM players via MCP and ML trainers share **one `GameCommand → ObservationDigest` bus**.

## Consequences (how this constrains today's code)

- Mutations SHOULD be expressible as commands that an op-log can record and replay (B3). `WorldSnapshot` (uo-ecsr) is the checkpoint, and the op-log the deltas between checkpoints.
- Spatial, containment and ownership facts stay relations (`InFacet`, `ContainedIn`, `HeldBy`, …) so they can be forged, destroyed and rewound like any other entity (A2, B2).
- `uo-smoke --json-bot` and any MCP surface are the seed of the B6 bus; the UO wire protocol is one projection of it.
- AI systems (A5, B5) get read-only observation digests and write through commands. They never mutate the world directly, and each command carries a causal record.

## Alternatives rejected

- **Scripted interaction matrices** (item-vs-item tables): combinatorial and unreadable to agents. Rejected by B1.
- **Global flags for law and ownership**: cannot be stolen, forged or rewound. Rejected by B2.
- **Tactical pause**: replaced by diegetic rewind (B3).
