# Architecture RFCs — `notatree-uo`

> **Rules live in `AGENTS.md`. Rationale lives here.**
> World design (what the game is: protagonism, crises, collectives) lives in [`docs/design/`](../design/README.md).

RFCs record *why* a non-obvious design decision was made, what alternatives were rejected, and what invariants must hold.
If a PR alters behavior pinned by an RFC, the PR MUST update the RFC in the same commit/PR.

## Index

| RFC | Title | Status |
| :--- | :--- | :--- |
| [0001](0001-ecsr-not-a-tree-architecture.md) | ECSR ("Not-a-Tree") Architecture with Rust + Flecs v4 | Accepted |
| [0002](0002-uo-network-protocol-quirks.md) | Ultima Online Wire Protocol Quirks & Network Stack Design | Accepted |
| [0003](0003-agent-governance-and-land.md) | Hybrid Ardia + outl.app Agent Governance & Autonomous `land` | Accepted |
| [0004](0004-client-gameplay-wire-couplings.md) | Gameplay ↔ Wire-Byte Couplings & the ECSR Projection Boundary | Accepted |
| [0005](0005-pol-lessons-for-rhizomatic-ecsr.md) | Lessons from POL Server for a Rhizomatic ECSR Shard | Proposed |
| [0006](0006-design-pillars.md) | Design Pillars: Rhizomatic Simulation, Procedural Worlds & Legible AI | Accepted |
| [0007](0007-autonomous-agent-swarm.md) | Autonomous Agent Swarm (Parallel Worktrees, Teams, Land) | Accepted |
| [0008](0008-op-log-ledger.md) | Op-Log Ledger: Tick-Stamped Commands, Facts and Checkpoints | Accepted |
| [0009](0009-terrain-cells-biomes.md) | Terrain Cells, Biomes, Marks and Tile Projection | Proposed |
| [0010](0010-server-driven-ui-and-client-fork.md) | Server-Driven UI, Authoring Tools and the Shard Client Fork | Proposed |
| [0011](0011-confidence-gated-swarm-routing.md) | Confidence-Gated Routing of Flash Worker Swarms | Proposed |
| [0012](0012-accounts-and-characters.md) | Accounts with Passwords and Characters That Stay in the World | Accepted |
| [0013](0013-character-creation.md) | Character Creation, Slots and Deletion | Accepted |
| [0014](0014-mobiles-in-view.md) | Mobiles in View and What They Wear | Accepted |
| [0015](0015-skills.md) | Skills: Starting Skills, the Skill Window, Locks and Gains of Skills and Stats | Accepted |
| [0016](0016-names-paperdolls-status.md) | Names, Paperdolls and Status Bars | Accepted |
| [0017](0017-shard-client.md) | The Shard Client: a ClassicUO Soft Fork Now, a Rust Client Next | Proposed |
| [0018](0018-minds-off-the-tick.md) | Minds Off the Tick: Tiered AI Actors, Wake-Ups and Dense Relations | Proposed |
| [0019](0019-creatures-that-wander.md) | Creatures That Spawn and Wander | Accepted |
| [0020](0020-reflexes.md) | Reflexes: Creatures That Notice Players | Accepted |
| [0021](0021-items-on-the-ground.md) | Items on the Ground | Accepted |
| [0022](0022-performance-pipeline.md) | A Performance Pipeline That Compares Two Revisions | Accepted |
| [0023](0023-combat-and-death.md) | Combat and Death | Proposed |
| [0024](0024-fine-movement-and-pathfinding.md) | Fine Movement, Deterministic Steps and a Pathfinding Stack | Suggested (not accepted) |
| [0024](0024-a-world-to-walk.md) | A World to Walk: Regions, Light, Weather, Doors and Travel | Proposed |
| [0025](0025-gold-stacks-weight-bank.md) | Gold, Stacks, Weight and the Bank | Proposed |
| [0027](0027-notoriety-and-guards.md) | Notoriety and Guards | Proposed |
| [0029](0029-poison-and-paralysis.md) | Poison and Paralysis | Proposed |
| [0032](0032-taming-pets-and-mounts.md) | Taming, Pets and Mounts | Proposed |
| [0033](0033-rafdonia-labyrinth-vertical-slice.md) | Vertical Slice: Rafdonia Island, the Two-Portal Labyrinth and Full ECSR (pt-BR) | Accepted |
| [0026](0026-people-and-vendors.md) | People the Shard Plays: Bankers and Vendors | Proposed |
| [0028](0028-gathering-and-crafting.md) | Gathering and Crafting | Proposed |
| [0030](0030-secure-trade-and-parties.md) | Secure Trade and Parties | Proposed |
