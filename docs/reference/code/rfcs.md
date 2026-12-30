<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# RFCs in the code

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

The files that cite each RFC, which are where to look for how it is built. One that no file cites is about how we work, or is not built. Their status is in the [index](../../rfcs/README.md).

## RFC-0001

[ECSR ("Not-a-Tree") Architecture with Rust + Flecs v4](../../rfcs/0001-ecsr-not-a-tree-architecture.md)

No file cites it.

## RFC-0002

[Ultima Online Wire Protocol Quirks & Network Stack Design](../../rfcs/0002-uo-network-protocol-quirks.md)

- [`crates/uo-crypto/src/game_cipher.rs`](../../../crates/uo-crypto/src/game_cipher.rs)
- [`crates/uo-crypto/src/huffman.rs`](../../../crates/uo-crypto/src/huffman.rs)
- [`crates/uo-net/src/state.rs`](../../../crates/uo-net/src/state.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)

## RFC-0003

[Hybrid Ardia + outl.app Agent Governance & Autonomous `land`](../../rfcs/0003-agent-governance-and-land.md)

- [`xtask/src/main.rs`](../../../xtask/src/main.rs)
- [`xtask/src/scope.rs`](../../../xtask/src/scope.rs)

## RFC-0004

[Gameplay ↔ Wire-Byte Couplings & the ECSR Projection Boundary](../../rfcs/0004-client-gameplay-wire-couplings.md)

- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-types/src/lib.rs`](../../../crates/uo-types/src/lib.rs)

## RFC-0005

[Lessons from POL Server for a Rhizomatic ECSR Shard](../../rfcs/0005-pol-lessons-for-rhizomatic-ecsr.md)

- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)
- [`xtask/src/rfcs.rs`](../../../xtask/src/rfcs.rs)

## RFC-0006

[Design Pillars — Rhizomatic Simulation, Procedural Worlds & Legible AI](../../rfcs/0006-design-pillars.md)

- [`crates/uo-data/src/lib.rs`](../../../crates/uo-data/src/lib.rs)
- [`crates/uo-db/src/mapping/mirror.rs`](../../../crates/uo-db/src/mapping/mirror.rs)
- [`crates/uo-db/src/oplog/documents.rs`](../../../crates/uo-db/src/oplog/documents.rs)
- [`crates/uo-ecsr/src/chemistry.rs`](../../../crates/uo-ecsr/src/chemistry.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-ecsr/src/world/social.rs`](../../../crates/uo-ecsr/src/world/social.rs)
- [`crates/uo-world/src/chemistry.rs`](../../../crates/uo-world/src/chemistry.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/metal_tiers.rs`](../../../crates/uo-world/src/metal_tiers.rs)
- [`crates/uo-world/src/metals.rs`](../../../crates/uo-world/src/metals.rs)
- [`crates/uo-world/src/minds.rs`](../../../crates/uo-world/src/minds.rs)
- [`crates/uo-world/src/weapons.rs`](../../../crates/uo-world/src/weapons.rs)

## RFC-0007

[Autonomous Agent Swarm (Parallel Worktrees, Teams, Land)](../../rfcs/0007-autonomous-agent-swarm.md)

- [`xtask/src/swarm.rs`](../../../xtask/src/swarm.rs)

## RFC-0008

[Op-Log Ledger — Tick-Stamped Commands, Facts and Checkpoints](../../rfcs/0008-op-log-ledger.md)

- [`crates/uo-db/src/branch.rs`](../../../crates/uo-db/src/branch.rs)
- [`crates/uo-db/src/history.rs`](../../../crates/uo-db/src/history.rs)
- [`crates/uo-db/src/lib.rs`](../../../crates/uo-db/src/lib.rs)
- [`crates/uo-db/src/oplog.rs`](../../../crates/uo-db/src/oplog.rs)
- [`crates/uo-db/src/oplog/decode.rs`](../../../crates/uo-db/src/oplog/decode.rs)
- [`crates/uo-db/src/oplog/encode.rs`](../../../crates/uo-db/src/oplog/encode.rs)
- [`crates/uo-db/src/oplog/facts.rs`](../../../crates/uo-db/src/oplog/facts.rs)
- [`crates/uo-db/src/retention.rs`](../../../crates/uo-db/src/retention.rs)
- [`crates/uo-db/src/schema.rs`](../../../crates/uo-db/src/schema.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/world/entities.rs`](../../../crates/uo-ecsr/src/world/entities.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/observers.rs`](../../../crates/uo-ecsr/src/world/observers.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/boot.rs`](../../../crates/uo-world/src/boot.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/command.rs`](../../../crates/uo-world/src/command.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/equivalence.rs`](../../../crates/uo-world/src/equivalence.rs)
- [`crates/uo-world/src/events.rs`](../../../crates/uo-world/src/events.rs)
- [`crates/uo-world/src/food.rs`](../../../crates/uo-world/src/food.rs)
- [`crates/uo-world/src/healing.rs`](../../../crates/uo-world/src/healing.rs)
- [`crates/uo-world/src/history.rs`](../../../crates/uo-world/src/history.rs)
- [`crates/uo-world/src/items.rs`](../../../crates/uo-world/src/items.rs)
- [`crates/uo-world/src/loot.rs`](../../../crates/uo-world/src/loot.rs)
- [`crates/uo-world/src/metrics.rs`](../../../crates/uo-world/src/metrics.rs)
- [`crates/uo-world/src/poison.rs`](../../../crates/uo-world/src/poison.rs)
- [`crates/uo-world/src/regen.rs`](../../../crates/uo-world/src/regen.rs)
- [`crates/uo-world/src/replay.rs`](../../../crates/uo-world/src/replay.rs)
- [`crates/uo-world/src/sky.rs`](../../../crates/uo-world/src/sky.rs)
- [`crates/uo-world/src/stacks.rs`](../../../crates/uo-world/src/stacks.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/taming.rs`](../../../crates/uo-world/src/taming.rs)
- [`crates/uo-world/src/tester_box.rs`](../../../crates/uo-world/src/tester_box.rs)
- [`crates/uo-world/src/tick.rs`](../../../crates/uo-world/src/tick.rs)
- [`crates/uo-world/src/weather.rs`](../../../crates/uo-world/src/weather.rs)
- [`xtask/src/main.rs`](../../../xtask/src/main.rs)

## RFC-0009

[Terrain Cells, Biomes, Marks and Tile Projection](../../rfcs/0009-terrain-cells-biomes.md)

- [`crates/uo-data/src/live.rs`](../../../crates/uo-data/src/live.rs)
- [`crates/uo-ecsr/src/chemistry.rs`](../../../crates/uo-ecsr/src/chemistry.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-protocol/src/live_map.rs`](../../../crates/uo-protocol/src/live_map.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/live_map.rs`](../../../crates/uo-world/src/live_map.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)

## RFC-0010

[Server-Driven UI, Authoring Tools and the Shard Client Fork](../../rfcs/0010-server-driven-ui-and-client-fork.md)

- [`crates/uo-protocol/src/context_menu.rs`](../../../crates/uo-protocol/src/context_menu.rs)
- [`crates/uo-protocol/src/properties.rs`](../../../crates/uo-protocol/src/properties.rs)
- [`crates/uo-protocol/src/ui_tree.rs`](../../../crates/uo-protocol/src/ui_tree.rs)
- [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)
- [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)
- [`crates/uo-world/src/context_menu.rs`](../../../crates/uo-world/src/context_menu.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/tooltips.rs`](../../../crates/uo-world/src/tooltips.rs)
- [`crates/uo-world/src/windows.rs`](../../../crates/uo-world/src/windows.rs)

## RFC-0011

[Confidence-Gated Routing of Flash Worker Swarms](../../rfcs/0011-confidence-gated-swarm-routing.md)

- [`xtask/src/main.rs`](../../../xtask/src/main.rs)
- [`xtask/src/swarm.rs`](../../../xtask/src/swarm.rs)

## RFC-0012

[Accounts with Passwords and Characters That Stay in the World](../../rfcs/0012-accounts-and-characters.md)

- [`crates/uo-ecsr/src/world/characters.rs`](../../../crates/uo-ecsr/src/world/characters.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-world/src/accounts.rs`](../../../crates/uo-world/src/accounts.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/login_guard.rs`](../../../crates/uo-world/src/login_guard.rs)
- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)

## RFC-0013

[Character Creation, Slots and Deletion](../../rfcs/0013-character-creation.md)

- [`crates/uo-world/src/appearance.rs`](../../../crates/uo-world/src/appearance.rs)
- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)

## RFC-0014

[Mobiles in View and What They Wear](../../rfcs/0014-mobiles-in-view.md)

- [`crates/uo-smoke/src/main.rs`](../../../crates/uo-smoke/src/main.rs)
- [`crates/uo-world/src/movement.rs`](../../../crates/uo-world/src/movement.rs)
- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)
- [`crates/uo-world/src/view.rs`](../../../crates/uo-world/src/view.rs)

## RFC-0015

[Skills — Starting Skills, the Skill Window, Locks and Gains of Skills and Stats](../../rfcs/0015-skills.md)

- [`crates/uo-db/src/mapping.rs`](../../../crates/uo-db/src/mapping.rs)
- [`crates/uo-db/src/oplog.rs`](../../../crates/uo-db/src/oplog.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/skills.rs`](../../../crates/uo-ecsr/src/world/skills.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-types/src/lib.rs`](../../../crates/uo-types/src/lib.rs)
- [`crates/uo-types/src/skill_ids.rs`](../../../crates/uo-types/src/skill_ids.rs)
- [`crates/uo-world/src/appearance.rs`](../../../crates/uo-world/src/appearance.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/gains.rs`](../../../crates/uo-world/src/gains.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/status.rs`](../../../crates/uo-world/src/status.rs)

## RFC-0016

[Names, Paperdolls and Status Bars](../../rfcs/0016-names-paperdolls-status.md)

- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/status.rs`](../../../crates/uo-world/src/status.rs)
- [`crates/uo-world/src/view.rs`](../../../crates/uo-world/src/view.rs)

## RFC-0017

[The Shard Client: a ClassicUO Soft Fork Now, a Rust Client Next](../../rfcs/0017-shard-client.md)

- [`crates/uo-protocol/src/live_map.rs`](../../../crates/uo-protocol/src/live_map.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-protocol/src/shard_ext.rs`](../../../crates/uo-protocol/src/shard_ext.rs)
- [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)
- [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)
- [`crates/uo-world/src/miasma.rs`](../../../crates/uo-world/src/miasma.rs)
- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)

## RFC-0018

[Minds Off the Tick — Tiered AI Actors, Wake-Ups and Dense Relations](../../rfcs/0018-minds-off-the-tick.md)

- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/minds.rs`](../../../crates/uo-ecsr/src/world/minds.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-mind/src/ledger.rs`](../../../crates/uo-mind/src/ledger.rs)
- [`crates/uo-mind/src/lib.rs`](../../../crates/uo-mind/src/lib.rs)
- [`crates/uo-mind/src/provider.rs`](../../../crates/uo-mind/src/provider.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/chronicler.rs`](../../../crates/uo-world/src/chronicler.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/command.rs`](../../../crates/uo-world/src/command.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/metrics.rs`](../../../crates/uo-world/src/metrics.rs)
- [`crates/uo-world/src/minds.rs`](../../../crates/uo-world/src/minds.rs)
- [`crates/uo-world/src/minds/thinkers.rs`](../../../crates/uo-world/src/minds/thinkers.rs)
- [`crates/uo-world/src/minds/utility.rs`](../../../crates/uo-world/src/minds/utility.rs)
- [`crates/uo-world/src/plaza_file.rs`](../../../crates/uo-world/src/plaza_file.rs)
- [`crates/uo-world/src/routines.rs`](../../../crates/uo-world/src/routines.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/tick.rs`](../../../crates/uo-world/src/tick.rs)

## RFC-0019

[Creatures That Spawn and Wander](../../rfcs/0019-creatures-that-wander.md)

- [`crates/uo-db/src/oplog/creature.rs`](../../../crates/uo-db/src/oplog/creature.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/creatures.rs`](../../../crates/uo-ecsr/src/world/creatures.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/creature_file.rs`](../../../crates/uo-world/src/creature_file.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/items.rs`](../../../crates/uo-world/src/items.rs)
- [`crates/uo-world/src/movement.rs`](../../../crates/uo-world/src/movement.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)

## RFC-0020

[Reflexes — Creatures That Notice Players](../../rfcs/0020-reflexes.md)

- [`crates/uo-db/src/mapping.rs`](../../../crates/uo-db/src/mapping.rs)
- [`crates/uo-db/src/oplog/creature.rs`](../../../crates/uo-db/src/oplog/creature.rs)
- [`crates/uo-ecsr/src/command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/creature_file.rs`](../../../crates/uo-world/src/creature_file.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/movement.rs`](../../../crates/uo-world/src/movement.rs)
- [`crates/uo-world/src/noise.rs`](../../../crates/uo-world/src/noise.rs)

## RFC-0021

[Items on the Ground](../../rfcs/0021-items-on-the-ground.md)

- [`crates/uo-db/src/mapping/litter.rs`](../../../crates/uo-db/src/mapping/litter.rs)
- [`crates/uo-db/src/oplog/litter.rs`](../../../crates/uo-db/src/oplog/litter.rs)
- [`crates/uo-ecsr/src/chemistry.rs`](../../../crates/uo-ecsr/src/chemistry.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/litter.rs`](../../../crates/uo-ecsr/src/command/litter.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/components/litter.rs`](../../../crates/uo-ecsr/src/components/litter.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/drag.rs`](../../../crates/uo-ecsr/src/world/drag.rs)
- [`crates/uo-ecsr/src/world/items.rs`](../../../crates/uo-ecsr/src/world/items.rs)
- [`crates/uo-ecsr/src/world/litter.rs`](../../../crates/uo-ecsr/src/world/litter.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/persistence.rs`](../../../crates/uo-ecsr/src/world/persistence.rs)
- [`crates/uo-ecsr/src/world/prefabs.rs`](../../../crates/uo-ecsr/src/world/prefabs.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/drag_drop.rs`](../../../crates/uo-world/src/drag_drop.rs)
- [`crates/uo-world/src/filling.rs`](../../../crates/uo-world/src/filling.rs)
- [`crates/uo-world/src/food.rs`](../../../crates/uo-world/src/food.rs)
- [`crates/uo-world/src/item_file.rs`](../../../crates/uo-world/src/item_file.rs)
- [`crates/uo-world/src/items.rs`](../../../crates/uo-world/src/items.rs)
- [`crates/uo-world/src/litter.rs`](../../../crates/uo-world/src/litter.rs)
- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/tester_box.rs`](../../../crates/uo-world/src/tester_box.rs)
- [`crates/uo-world/src/uses.rs`](../../../crates/uo-world/src/uses.rs)
- [`crates/uo-world/src/view.rs`](../../../crates/uo-world/src/view.rs)

## RFC-0022

[A Performance Pipeline That Compares Two Revisions](../../rfcs/0022-performance-pipeline.md)

- [`crates/uo-bench/src/bot.rs`](../../../crates/uo-bench/src/bot.rs)
- [`crates/uo-bench/src/compare.rs`](../../../crates/uo-bench/src/compare.rs)
- [`crates/uo-bench/src/hunt.rs`](../../../crates/uo-bench/src/hunt.rs)
- [`crates/uo-bench/src/lib.rs`](../../../crates/uo-bench/src/lib.rs)
- [`crates/uo-bench/src/main.rs`](../../../crates/uo-bench/src/main.rs)
- [`crates/uo-bench/src/procstat.rs`](../../../crates/uo-bench/src/procstat.rs)
- [`crates/uo-bench/src/report.rs`](../../../crates/uo-bench/src/report.rs)
- [`crates/uo-bench/src/run.rs`](../../../crates/uo-bench/src/run.rs)
- [`crates/uo-bench/src/scenario.rs`](../../../crates/uo-bench/src/scenario.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-smoke/src/lib.rs`](../../../crates/uo-smoke/src/lib.rs)
- [`crates/uo-world/src/boot.rs`](../../../crates/uo-world/src/boot.rs)
- [`crates/uo-world/src/metrics.rs`](../../../crates/uo-world/src/metrics.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/tick.rs`](../../../crates/uo-world/src/tick.rs)
- [`xtask/src/main.rs`](../../../xtask/src/main.rs)
- [`xtask/src/perf.rs`](../../../xtask/src/perf.rs)

## RFC-0023

[Combat and Death](../../rfcs/0023-combat-and-death.md)

- [`crates/uo-db/src/mapping.rs`](../../../crates/uo-db/src/mapping.rs)
- [`crates/uo-db/src/oplog.rs`](../../../crates/uo-db/src/oplog.rs)
- [`crates/uo-db/src/oplog/combat.rs`](../../../crates/uo-db/src/oplog/combat.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/combat.rs`](../../../crates/uo-ecsr/src/command/combat.rs)
- [`crates/uo-ecsr/src/command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/combat.rs`](../../../crates/uo-ecsr/src/world/combat.rs)
- [`crates/uo-ecsr/src/world/items.rs`](../../../crates/uo-ecsr/src/world/items.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-world/src/appearance.rs`](../../../crates/uo-world/src/appearance.rs)
- [`crates/uo-world/src/armor.rs`](../../../crates/uo-world/src/armor.rs)
- [`crates/uo-world/src/bodies.rs`](../../../crates/uo-world/src/bodies.rs)
- [`crates/uo-world/src/boot.rs`](../../../crates/uo-world/src/boot.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/command/combat.rs`](../../../crates/uo-world/src/command/combat.rs)
- [`crates/uo-world/src/command/creature.rs`](../../../crates/uo-world/src/command/creature.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/containers.rs`](../../../crates/uo-world/src/containers.rs)
- [`crates/uo-world/src/creature_file.rs`](../../../crates/uo-world/src/creature_file.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/death.rs`](../../../crates/uo-world/src/death.rs)
- [`crates/uo-world/src/field_of_view.rs`](../../../crates/uo-world/src/field_of_view.rs)
- [`crates/uo-world/src/loot.rs`](../../../crates/uo-world/src/loot.rs)
- [`crates/uo-world/src/packets_out.rs`](../../../crates/uo-world/src/packets_out.rs)
- [`crates/uo-world/src/regen.rs`](../../../crates/uo-world/src/regen.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/threat.rs`](../../../crates/uo-world/src/threat.rs)
- [`crates/uo-world/src/weapons.rs`](../../../crates/uo-world/src/weapons.rs)

## RFC-0024

[A World to Walk](../../rfcs/0024-a-world-to-walk.md)

- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-smoke/src/main.rs`](../../../crates/uo-smoke/src/main.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/miasma.rs`](../../../crates/uo-world/src/miasma.rs)
- [`crates/uo-world/src/sky.rs`](../../../crates/uo-world/src/sky.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/weather.rs`](../../../crates/uo-world/src/weather.rs)

## RFC-0025

[Gold, Stacks, Weight and the Bank](../../rfcs/0025-gold-stacks-weight-bank.md)

- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/world/combat.rs`](../../../crates/uo-ecsr/src/world/combat.rs)
- [`crates/uo-ecsr/src/world/drag.rs`](../../../crates/uo-ecsr/src/world/drag.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-world/src/bank.rs`](../../../crates/uo-world/src/bank.rs)
- [`crates/uo-world/src/containers.rs`](../../../crates/uo-world/src/containers.rs)
- [`crates/uo-world/src/drag_drop.rs`](../../../crates/uo-world/src/drag_drop.rs)
- [`crates/uo-world/src/harvest.rs`](../../../crates/uo-world/src/harvest.rs)
- [`crates/uo-world/src/movement.rs`](../../../crates/uo-world/src/movement.rs)
- [`crates/uo-world/src/physical_verbs.rs`](../../../crates/uo-world/src/physical_verbs.rs)
- [`crates/uo-world/src/stacks.rs`](../../../crates/uo-world/src/stacks.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/weight.rs`](../../../crates/uo-world/src/weight.rs)

## RFC-0026

[People the Shard Plays: Bankers and Vendors](../../rfcs/0026-people-and-vendors.md)

- [`crates/uo-db/src/oplog/creature.rs`](../../../crates/uo-db/src/oplog/creature.rs)
- [`crates/uo-db/src/oplog/economy.rs`](../../../crates/uo-db/src/oplog/economy.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs)
- [`crates/uo-ecsr/src/command/economy.rs`](../../../crates/uo-ecsr/src/command/economy.rs)
- [`crates/uo-ecsr/src/world/economy.rs`](../../../crates/uo-ecsr/src/world/economy.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/command/creature.rs`](../../../crates/uo-world/src/command/creature.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/death.rs`](../../../crates/uo-world/src/death.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/npc_file.rs`](../../../crates/uo-world/src/npc_file.rs)
- [`crates/uo-world/src/npcs.rs`](../../../crates/uo-world/src/npcs.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/vendors.rs`](../../../crates/uo-world/src/vendors.rs)

## RFC-0027

[Notoriety and Guards](../../rfcs/0027-notoriety-and-guards.md)

- [`crates/uo-db/src/mapping.rs`](../../../crates/uo-db/src/mapping.rs)
- [`crates/uo-ecsr/src/command/combat.rs`](../../../crates/uo-ecsr/src/command/combat.rs)
- [`crates/uo-ecsr/src/command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/components/explorers.rs`](../../../crates/uo-ecsr/src/components/explorers.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/combat.rs`](../../../crates/uo-ecsr/src/world/combat.rs)
- [`crates/uo-ecsr/src/world/creatures.rs`](../../../crates/uo-ecsr/src/world/creatures.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/creature_file.rs`](../../../crates/uo-world/src/creature_file.rs)
- [`crates/uo-world/src/death.rs`](../../../crates/uo-world/src/death.rs)
- [`crates/uo-world/src/guards.rs`](../../../crates/uo-world/src/guards.rs)
- [`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)
- [`crates/uo-world/src/npcs.rs`](../../../crates/uo-world/src/npcs.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)
- [`crates/uo-world/src/tooltips.rs`](../../../crates/uo-world/src/tooltips.rs)
- [`crates/uo-world/src/view.rs`](../../../crates/uo-world/src/view.rs)

## RFC-0028

[Gathering and Crafting](../../rfcs/0028-gathering-and-crafting.md)

- [`crates/uo-db/src/oplog/economy.rs`](../../../crates/uo-db/src/oplog/economy.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/economy.rs`](../../../crates/uo-ecsr/src/command/economy.rs)
- [`crates/uo-ecsr/src/world/economy.rs`](../../../crates/uo-ecsr/src/world/economy.rs)
- [`crates/uo-protocol/src/gump_answers.rs`](../../../crates/uo-protocol/src/gump_answers.rs)
- [`crates/uo-world/src/alchemy.rs`](../../../crates/uo-world/src/alchemy.rs)
- [`crates/uo-world/src/blacksmithy.rs`](../../../crates/uo-world/src/blacksmithy.rs)
- [`crates/uo-world/src/crafting.rs`](../../../crates/uo-world/src/crafting.rs)
- [`crates/uo-world/src/harvest.rs`](../../../crates/uo-world/src/harvest.rs)
- [`crates/uo-world/src/lodes.rs`](../../../crates/uo-world/src/lodes.rs)
- [`crates/uo-world/src/smelting.rs`](../../../crates/uo-world/src/smelting.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)
- [`crates/uo-world/src/uses.rs`](../../../crates/uo-world/src/uses.rs)

## RFC-0029

[Poison and Paralysis](../../rfcs/0029-poison-and-paralysis.md)

- [`crates/uo-db/src/oplog/combat.rs`](../../../crates/uo-db/src/oplog/combat.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/combat.rs`](../../../crates/uo-ecsr/src/command/combat.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/command/combat.rs`](../../../crates/uo-world/src/command/combat.rs)
- [`crates/uo-world/src/creature_file.rs`](../../../crates/uo-world/src/creature_file.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/food.rs`](../../../crates/uo-world/src/food.rs)
- [`crates/uo-world/src/grapple.rs`](../../../crates/uo-world/src/grapple.rs)
- [`crates/uo-world/src/healing.rs`](../../../crates/uo-world/src/healing.rs)
- [`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)
- [`crates/uo-world/src/poison.rs`](../../../crates/uo-world/src/poison.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/uses.rs`](../../../crates/uo-world/src/uses.rs)
- [`crates/uo-world/src/view.rs`](../../../crates/uo-world/src/view.rs)

## RFC-0030

[Secure Trade and Parties](../../rfcs/0030-secure-trade-and-parties.md)

- [`crates/uo-db/src/oplog/economy.rs`](../../../crates/uo-db/src/oplog/economy.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/economy.rs`](../../../crates/uo-ecsr/src/command/economy.rs)
- [`crates/uo-ecsr/src/world/economy.rs`](../../../crates/uo-ecsr/src/world/economy.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-protocol/src/party.rs`](../../../crates/uo-protocol/src/party.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/containers.rs`](../../../crates/uo-world/src/containers.rs)
- [`crates/uo-world/src/party.rs`](../../../crates/uo-world/src/party.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/status.rs`](../../../crates/uo-world/src/status.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)
- [`crates/uo-world/src/trade.rs`](../../../crates/uo-world/src/trade.rs)

## RFC-0031

[Fine Movement, Deterministic Steps and a Pathfinding Stack](../../rfcs/0031-fine-movement-and-pathfinding.md)

No file cites it.

## RFC-0032

[Taming, Pets and Mounts](../../rfcs/0032-taming-pets-and-mounts.md)

- [`crates/uo-db/src/mapping.rs`](../../../crates/uo-db/src/mapping.rs)
- [`crates/uo-db/src/mapping/conditions.rs`](../../../crates/uo-db/src/mapping/conditions.rs)
- [`crates/uo-db/src/oplog/creature.rs`](../../../crates/uo-db/src/oplog/creature.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/creatures.rs`](../../../crates/uo-ecsr/src/world/creatures.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-ecsr/src/world/stables.rs`](../../../crates/uo-ecsr/src/world/stables.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-protocol/src/pet_names.rs`](../../../crates/uo-protocol/src/pet_names.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/death.rs`](../../../crates/uo-world/src/death.rs)
- [`crates/uo-world/src/fauna.rs`](../../../crates/uo-world/src/fauna.rs)
- [`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)
- [`crates/uo-world/src/mounts.rs`](../../../crates/uo-world/src/mounts.rs)
- [`crates/uo-world/src/npcs.rs`](../../../crates/uo-world/src/npcs.rs)
- [`crates/uo-world/src/packs.rs`](../../../crates/uo-world/src/packs.rs)
- [`crates/uo-world/src/pets.rs`](../../../crates/uo-world/src/pets.rs)
- [`crates/uo-world/src/stables.rs`](../../../crates/uo-world/src/stables.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/taming.rs`](../../../crates/uo-world/src/taming.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)

## RFC-0033

[Vertical Slice — Ilha de Rafdonia, Labirinto de Dois Portais e ECRS Pleno](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md)

- [`crates/uo-bench/src/scenario.rs`](../../../crates/uo-bench/src/scenario.rs)
- [`crates/uo-data/src/rafdonia/mod.rs`](../../../crates/uo-data/src/rafdonia/mod.rs)
- [`crates/uo-db/src/history.rs`](../../../crates/uo-db/src/history.rs)
- [`crates/uo-db/src/mapping/conditions.rs`](../../../crates/uo-db/src/mapping/conditions.rs)
- [`crates/uo-db/src/mapping/essences.rs`](../../../crates/uo-db/src/mapping/essences.rs)
- [`crates/uo-db/src/mapping/explorers.rs`](../../../crates/uo-db/src/mapping/explorers.rs)
- [`crates/uo-db/src/mapping/labyrinth.rs`](../../../crates/uo-db/src/mapping/labyrinth.rs)
- [`crates/uo-db/src/mapping/relations.rs`](../../../crates/uo-db/src/mapping/relations.rs)
- [`crates/uo-db/src/oplog/combat.rs`](../../../crates/uo-db/src/oplog/combat.rs)
- [`crates/uo-db/src/oplog/economy.rs`](../../../crates/uo-db/src/oplog/economy.rs)
- [`crates/uo-db/src/oplog/essences.rs`](../../../crates/uo-db/src/oplog/essences.rs)
- [`crates/uo-db/src/oplog/explorers.rs`](../../../crates/uo-db/src/oplog/explorers.rs)
- [`crates/uo-db/src/oplog/kind.rs`](../../../crates/uo-db/src/oplog/kind.rs)
- [`crates/uo-db/src/oplog/labyrinth.rs`](../../../crates/uo-db/src/oplog/labyrinth.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/combat.rs`](../../../crates/uo-ecsr/src/command/combat.rs)
- [`crates/uo-ecsr/src/command/economy.rs`](../../../crates/uo-ecsr/src/command/economy.rs)
- [`crates/uo-ecsr/src/command/labyrinth.rs`](../../../crates/uo-ecsr/src/command/labyrinth.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/components/essences.rs`](../../../crates/uo-ecsr/src/components/essences.rs)
- [`crates/uo-ecsr/src/components/explorers.rs`](../../../crates/uo-ecsr/src/components/explorers.rs)
- [`crates/uo-ecsr/src/components/labyrinth.rs`](../../../crates/uo-ecsr/src/components/labyrinth.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/spatial.rs`](../../../crates/uo-ecsr/src/spatial.rs)
- [`crates/uo-ecsr/src/world/combat.rs`](../../../crates/uo-ecsr/src/world/combat.rs)
- [`crates/uo-ecsr/src/world/creatures.rs`](../../../crates/uo-ecsr/src/world/creatures.rs)
- [`crates/uo-ecsr/src/world/drag.rs`](../../../crates/uo-ecsr/src/world/drag.rs)
- [`crates/uo-ecsr/src/world/entities.rs`](../../../crates/uo-ecsr/src/world/entities.rs)
- [`crates/uo-ecsr/src/world/epitaphs.rs`](../../../crates/uo-ecsr/src/world/epitaphs.rs)
- [`crates/uo-ecsr/src/world/essences.rs`](../../../crates/uo-ecsr/src/world/essences.rs)
- [`crates/uo-ecsr/src/world/explorers.rs`](../../../crates/uo-ecsr/src/world/explorers.rs)
- [`crates/uo-ecsr/src/world/labyrinth.rs`](../../../crates/uo-ecsr/src/world/labyrinth.rs)
- [`crates/uo-ecsr/src/world/litter.rs`](../../../crates/uo-ecsr/src/world/litter.rs)
- [`crates/uo-ecsr/src/world/miasma.rs`](../../../crates/uo-ecsr/src/world/miasma.rs)
- [`crates/uo-ecsr/src/world/mobiles.rs`](../../../crates/uo-ecsr/src/world/mobiles.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/observers.rs`](../../../crates/uo-ecsr/src/world/observers.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-ecsr/src/world/rests.rs`](../../../crates/uo-ecsr/src/world/rests.rs)
- [`crates/uo-ecsr/src/world/structures/index.rs`](../../../crates/uo-ecsr/src/world/structures/index.rs)
- [`crates/uo-ecsr/src/world/systems.rs`](../../../crates/uo-ecsr/src/world/systems.rs)
- [`crates/uo-ecsr/src/world/taxes.rs`](../../../crates/uo-ecsr/src/world/taxes.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-protocol/src/shard_ext.rs`](../../../crates/uo-protocol/src/shard_ext.rs)
- [`crates/uo-server/src/export.rs`](../../../crates/uo-server/src/export.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)
- [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)
- [`crates/uo-world/src/alchemy.rs`](../../../crates/uo-world/src/alchemy.rs)
- [`crates/uo-world/src/bestiary.rs`](../../../crates/uo-world/src/bestiary.rs)
- [`crates/uo-world/src/boot.rs`](../../../crates/uo-world/src/boot.rs)
- [`crates/uo-world/src/catalog.rs`](../../../crates/uo-world/src/catalog.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/command/combat.rs`](../../../crates/uo-world/src/command/combat.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/creature_casts.rs`](../../../crates/uo-world/src/creature_casts.rs)
- [`crates/uo-world/src/essences.rs`](../../../crates/uo-world/src/essences.rs)
- [`crates/uo-world/src/exchange.rs`](../../../crates/uo-world/src/exchange.rs)
- [`crates/uo-world/src/fauna.rs`](../../../crates/uo-world/src/fauna.rs)
- [`crates/uo-world/src/feats.rs`](../../../crates/uo-world/src/feats.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/floor2.rs`](../../../crates/uo-world/src/floor2.rs)
- [`crates/uo-world/src/fragment.rs`](../../../crates/uo-world/src/fragment.rs)
- [`crates/uo-world/src/guards.rs`](../../../crates/uo-world/src/guards.rs)
- [`crates/uo-world/src/guide.rs`](../../../crates/uo-world/src/guide.rs)
- [`crates/uo-world/src/hurry.rs`](../../../crates/uo-world/src/hurry.rs)
- [`crates/uo-world/src/inn_temple.rs`](../../../crates/uo-world/src/inn_temple.rs)
- [`crates/uo-world/src/knockout.rs`](../../../crates/uo-world/src/knockout.rs)
- [`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)
- [`crates/uo-world/src/ledger.rs`](../../../crates/uo-world/src/ledger.rs)
- [`crates/uo-world/src/metal_tiers.rs`](../../../crates/uo-world/src/metal_tiers.rs)
- [`crates/uo-world/src/miasma.rs`](../../../crates/uo-world/src/miasma.rs)
- [`crates/uo-world/src/npcs.rs`](../../../crates/uo-world/src/npcs.rs)
- [`crates/uo-world/src/packs.rs`](../../../crates/uo-world/src/packs.rs)
- [`crates/uo-world/src/plaza.rs`](../../../crates/uo-world/src/plaza.rs)
- [`crates/uo-world/src/poison.rs`](../../../crates/uo-world/src/poison.rs)
- [`crates/uo-world/src/portals.rs`](../../../crates/uo-world/src/portals.rs)
- [`crates/uo-world/src/rift.rs`](../../../crates/uo-world/src/rift.rs)
- [`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)
- [`crates/uo-world/src/sheets.rs`](../../../crates/uo-world/src/sheets.rs)
- [`crates/uo-world/src/sky.rs`](../../../crates/uo-world/src/sky.rs)
- [`crates/uo-world/src/smelting.rs`](../../../crates/uo-world/src/smelting.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/stones.rs`](../../../crates/uo-world/src/stones.rs)
- [`crates/uo-world/src/taming.rs`](../../../crates/uo-world/src/taming.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)
- [`crates/uo-world/src/taxes.rs`](../../../crates/uo-world/src/taxes.rs)
- [`crates/uo-world/src/tick.rs`](../../../crates/uo-world/src/tick.rs)
- [`crates/uo-world/src/townsfolk.rs`](../../../crates/uo-world/src/townsfolk.rs)
- [`crates/uo-world/src/uses.rs`](../../../crates/uo-world/src/uses.rs)
- [`crates/uo-world/src/veins.rs`](../../../crates/uo-world/src/veins.rs)
- [`crates/uo-world/src/weight.rs`](../../../crates/uo-world/src/weight.rs)
- [`xtask/src/tables.rs`](../../../xtask/src/tables.rs)

## RFC-0034

[`flecs_ecs` from the Project's Fork of Flecs-Rust](../../rfcs/0034-flecs-rust-fork.md)

No file cites it.

## RFC-0035

[The Spatial Grid's Cells Are 16×16 Tiles](../../rfcs/0035-spatial-grid-cells.md)

No file cites it.

## RFC-0036

[The Shard Serves ClassicUO and GUO, from Client 7.0.18](../../rfcs/0036-clients-served.md)

- [`crates/uo-net/src/server.rs`](../../../crates/uo-net/src/server.rs)
- [`crates/uo-net/src/state.rs`](../../../crates/uo-net/src/state.rs)
- [`crates/uo-world/src/appearance.rs`](../../../crates/uo-world/src/appearance.rs)
- [`crates/uo-world/src/view.rs`](../../../crates/uo-world/src/view.rs)

## RFC-0037

[The Answer Archive — Keeping Every Model Call and Letting Lesser Minds Reuse It](../../rfcs/0037-answer-archive-and-borrowed-minds.md)

No file cites it.

## RFC-0038

[Knowledge, Gossip, Witnessed Crime and Names You Learn](../../rfcs/0038-knowledge-gossip-and-names.md)

- [`crates/uo-db/src/mapping/relations.rs`](../../../crates/uo-db/src/mapping/relations.rs)
- [`crates/uo-db/src/mapping/tales.rs`](../../../crates/uo-db/src/mapping/tales.rs)
- [`crates/uo-db/src/oplog/tales.rs`](../../../crates/uo-db/src/oplog/tales.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/tales.rs`](../../../crates/uo-ecsr/src/tales.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-ecsr/src/world/social.rs`](../../../crates/uo-ecsr/src/world/social.rs)
- [`crates/uo-ecsr/src/world/tales.rs`](../../../crates/uo-ecsr/src/world/tales.rs)
- [`crates/uo-world/src/context_menu.rs`](../../../crates/uo-world/src/context_menu.rs)
- [`crates/uo-world/src/gossip.rs`](../../../crates/uo-world/src/gossip.rs)
- [`crates/uo-world/src/hearsay.rs`](../../../crates/uo-world/src/hearsay.rs)
- [`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)
- [`crates/uo-world/src/testimony.rs`](../../../crates/uo-world/src/testimony.rs)
- [`crates/uo-world/src/words.rs`](../../../crates/uo-world/src/words.rs)

## RFC-0039

[Unified GitHub Projects v2 Workflow Across Server and Client](../../rfcs/0039-github-projects-issue-workflow.md)

No file cites it.

## RFC-0040

[Mapas Declarativos, Síntese Determinística e Regeneração Procedural (pt-BR)](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md)

- [`crates/uo-data/src/atlas.rs`](../../../crates/uo-data/src/atlas.rs)
- [`crates/uo-data/src/dungeon/interiors.rs`](../../../crates/uo-data/src/dungeon/interiors.rs)
- [`crates/uo-data/src/dungeon/manifest.rs`](../../../crates/uo-data/src/dungeon/manifest.rs)
- [`crates/uo-data/src/dungeon/mod.rs`](../../../crates/uo-data/src/dungeon/mod.rs)
- [`crates/uo-data/src/dungeon/niches.rs`](../../../crates/uo-data/src/dungeon/niches.rs)
- [`crates/uo-data/src/dungeon/synth.rs`](../../../crates/uo-data/src/dungeon/synth.rs)
- [`crates/uo-data/src/rafdonia/chart.rs`](../../../crates/uo-data/src/rafdonia/chart.rs)
- [`crates/uo-data/src/rafdonia/city/layout.rs`](../../../crates/uo-data/src/rafdonia/city/layout.rs)
- [`crates/uo-data/src/rafdonia/city/manifest.rs`](../../../crates/uo-data/src/rafdonia/city/manifest.rs)
- [`crates/uo-data/src/rafdonia/city/mod.rs`](../../../crates/uo-data/src/rafdonia/city/mod.rs)
- [`crates/uo-data/src/rafdonia/city/parcels.rs`](../../../crates/uo-data/src/rafdonia/city/parcels.rs)
- [`crates/uo-data/src/rafdonia/city/people.rs`](../../../crates/uo-data/src/rafdonia/city/people.rs)
- [`crates/uo-data/src/rafdonia/city/plan.rs`](../../../crates/uo-data/src/rafdonia/city/plan.rs)
- [`crates/uo-data/src/rafdonia/city/upstairs.rs`](../../../crates/uo-data/src/rafdonia/city/upstairs.rs)
- [`crates/uo-db/src/mapping/body_scale.rs`](../../../crates/uo-db/src/mapping/body_scale.rs)
- [`crates/uo-db/src/oplog/body_scale.rs`](../../../crates/uo-db/src/oplog/body_scale.rs)
- [`crates/uo-db/src/shut_doors.rs`](../../../crates/uo-db/src/shut_doors.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/labyrinth.rs`](../../../crates/uo-ecsr/src/command/labyrinth.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/components/floor_plan.rs`](../../../crates/uo-ecsr/src/components/floor_plan.rs)
- [`crates/uo-ecsr/src/components/labyrinth.rs`](../../../crates/uo-ecsr/src/components/labyrinth.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/barriers.rs`](../../../crates/uo-ecsr/src/world/barriers.rs)
- [`crates/uo-ecsr/src/world/body_scale.rs`](../../../crates/uo-ecsr/src/world/body_scale.rs)
- [`crates/uo-ecsr/src/world/doors.rs`](../../../crates/uo-ecsr/src/world/doors.rs)
- [`crates/uo-ecsr/src/world/floor_plan.rs`](../../../crates/uo-ecsr/src/world/floor_plan.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-types/src/body_size.rs`](../../../crates/uo-types/src/body_size.rs)
- [`crates/uo-world/src/atlas.rs`](../../../crates/uo-world/src/atlas.rs)
- [`crates/uo-world/src/bearings.rs`](../../../crates/uo-world/src/bearings.rs)
- [`crates/uo-world/src/breaches.rs`](../../../crates/uo-world/src/breaches.rs)
- [`crates/uo-world/src/catalog.rs`](../../../crates/uo-world/src/catalog.rs)
- [`crates/uo-world/src/cavern.rs`](../../../crates/uo-world/src/cavern.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/doors.rs`](../../../crates/uo-world/src/doors.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)
- [`crates/uo-world/src/miasma.rs`](../../../crates/uo-world/src/miasma.rs)
- [`crates/uo-world/src/portals.rs`](../../../crates/uo-world/src/portals.rs)
- [`crates/uo-world/src/rafdonia_structures.rs`](../../../crates/uo-world/src/rafdonia_structures.rs)
- [`crates/uo-world/src/rubble.rs`](../../../crates/uo-world/src/rubble.rs)
- [`crates/uo-world/src/townsfolk.rs`](../../../crates/uo-world/src/townsfolk.rs)

## RFC-0041

[Escala Corporal, Sentidos Autoritativos e Verbos Físicos Universais (pt-BR)](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md)

- [`crates/uo-data/src/dungeon/manifest.rs`](../../../crates/uo-data/src/dungeon/manifest.rs)
- [`crates/uo-data/src/dungeon/reach.rs`](../../../crates/uo-data/src/dungeon/reach.rs)
- [`crates/uo-data/src/dungeon/synth.rs`](../../../crates/uo-data/src/dungeon/synth.rs)
- [`crates/uo-db/src/mapping/body_scale.rs`](../../../crates/uo-db/src/mapping/body_scale.rs)
- [`crates/uo-db/src/oplog/body_scale.rs`](../../../crates/uo-db/src/oplog/body_scale.rs)
- [`crates/uo-db/src/oplog/physical_verbs.rs`](../../../crates/uo-db/src/oplog/physical_verbs.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/physical.rs`](../../../crates/uo-ecsr/src/command/physical.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/body_scale.rs`](../../../crates/uo-ecsr/src/world/body_scale.rs)
- [`crates/uo-ecsr/src/world/floor_plan.rs`](../../../crates/uo-ecsr/src/world/floor_plan.rs)
- [`crates/uo-ecsr/src/world/grapple.rs`](../../../crates/uo-ecsr/src/world/grapple.rs)
- [`crates/uo-ecsr/src/world/labyrinth.rs`](../../../crates/uo-ecsr/src/world/labyrinth.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/physical_verbs.rs`](../../../crates/uo-ecsr/src/world/physical_verbs.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-protocol/src/shard_ext.rs`](../../../crates/uo-protocol/src/shard_ext.rs)
- [`crates/uo-types/src/body_size.rs`](../../../crates/uo-types/src/body_size.rs)
- [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)
- [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)
- [`crates/uo-world/src/appearance.rs`](../../../crates/uo-world/src/appearance.rs)
- [`crates/uo-world/src/body_scale.rs`](../../../crates/uo-world/src/body_scale.rs)
- [`crates/uo-world/src/catalog.rs`](../../../crates/uo-world/src/catalog.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/context_menu.rs`](../../../crates/uo-world/src/context_menu.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/grapple.rs`](../../../crates/uo-world/src/grapple.rs)
- [`crates/uo-world/src/movement.rs`](../../../crates/uo-world/src/movement.rs)
- [`crates/uo-world/src/noise.rs`](../../../crates/uo-world/src/noise.rs)
- [`crates/uo-world/src/pets.rs`](../../../crates/uo-world/src/pets.rs)
- [`crates/uo-world/src/physical_verbs.rs`](../../../crates/uo-world/src/physical_verbs.rs)
- [`crates/uo-world/src/senses.rs`](../../../crates/uo-world/src/senses.rs)
- [`crates/uo-world/src/structures.rs`](../../../crates/uo-world/src/structures.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)

## RFC-0042

[The Only Client Is dss-client](../../rfcs/0042-the-only-client-is-dss-client.md)

No file cites it.

## RFC-0043

[Ferreiro, Templo, Trocas, Quedas e a Saída da Cidadela](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md)

- [`crates/uo-db/src/oplog/combat.rs`](../../../crates/uo-db/src/oplog/combat.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/combat.rs`](../../../crates/uo-ecsr/src/command/combat.rs)
- [`crates/uo-ecsr/src/command/economy.rs`](../../../crates/uo-ecsr/src/command/economy.rs)
- [`crates/uo-ecsr/src/command/labyrinth.rs`](../../../crates/uo-ecsr/src/command/labyrinth.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/components/explorers.rs`](../../../crates/uo-ecsr/src/components/explorers.rs)
- [`crates/uo-ecsr/src/components/labyrinth.rs`](../../../crates/uo-ecsr/src/components/labyrinth.rs)
- [`crates/uo-ecsr/src/world/combat.rs`](../../../crates/uo-ecsr/src/world/combat.rs)
- [`crates/uo-ecsr/src/world/explorers.rs`](../../../crates/uo-ecsr/src/world/explorers.rs)
- [`crates/uo-ecsr/src/world/labyrinth.rs`](../../../crates/uo-ecsr/src/world/labyrinth.rs)
- [`crates/uo-ecsr/src/world/repairs.rs`](../../../crates/uo-ecsr/src/world/repairs.rs)
- [`crates/uo-world/src/bodies.rs`](../../../crates/uo-world/src/bodies.rs)
- [`crates/uo-world/src/chemistry.rs`](../../../crates/uo-world/src/chemistry.rs)
- [`crates/uo-world/src/command.rs`](../../../crates/uo-world/src/command.rs)
- [`crates/uo-world/src/command/combat.rs`](../../../crates/uo-world/src/command/combat.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/context_menu.rs`](../../../crates/uo-world/src/context_menu.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/floor2.rs`](../../../crates/uo-world/src/floor2.rs)
- [`crates/uo-world/src/healing.rs`](../../../crates/uo-world/src/healing.rs)
- [`crates/uo-world/src/inn_temple.rs`](../../../crates/uo-world/src/inn_temple.rs)
- [`crates/uo-world/src/knockout.rs`](../../../crates/uo-world/src/knockout.rs)
- [`crates/uo-world/src/npcs.rs`](../../../crates/uo-world/src/npcs.rs)
- [`crates/uo-world/src/packs.rs`](../../../crates/uo-world/src/packs.rs)
- [`crates/uo-world/src/pets.rs`](../../../crates/uo-world/src/pets.rs)
- [`crates/uo-world/src/poison.rs`](../../../crates/uo-world/src/poison.rs)
- [`crates/uo-world/src/portals.rs`](../../../crates/uo-world/src/portals.rs)
- [`crates/uo-world/src/repairs.rs`](../../../crates/uo-world/src/repairs.rs)
- [`crates/uo-world/src/requests.rs`](../../../crates/uo-world/src/requests.rs)
- [`crates/uo-world/src/rift.rs`](../../../crates/uo-world/src/rift.rs)
- [`crates/uo-world/src/speech.rs`](../../../crates/uo-world/src/speech.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)
- [`crates/uo-world/src/trade.rs`](../../../crates/uo-world/src/trade.rs)

## RFC-0044

[O Minério dos Patamares, em Veios e em Corpos do Labirinto](../../rfcs/0044-tier-ore-in-veins-and-bodies.md)

- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/world/combat.rs`](../../../crates/uo-ecsr/src/world/combat.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-world/src/alloys.rs`](../../../crates/uo-world/src/alloys.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/lodes.rs`](../../../crates/uo-world/src/lodes.rs)
- [`crates/uo-world/src/metals.rs`](../../../crates/uo-world/src/metals.rs)
- [`crates/uo-world/src/targeting.rs`](../../../crates/uo-world/src/targeting.rs)
- [`crates/uo-world/src/uses.rs`](../../../crates/uo-world/src/uses.rs)
- [`crates/uo-world/src/veins.rs`](../../../crates/uo-world/src/veins.rs)
- [`xtask/src/tables.rs`](../../../xtask/src/tables.rs)

## RFC-0045

[Tamanho dos Andares 1 e 2, Ninhos da Caverna e Saída do Labirinto (pt-BR)](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md)

- [`crates/uo-data/src/dungeon/interiors.rs`](../../../crates/uo-data/src/dungeon/interiors.rs)
- [`crates/uo-data/src/dungeon/open.rs`](../../../crates/uo-data/src/dungeon/open.rs)
- [`crates/uo-ecsr/src/command/labyrinth.rs`](../../../crates/uo-ecsr/src/command/labyrinth.rs)
- [`crates/uo-ecsr/src/components/labyrinth.rs`](../../../crates/uo-ecsr/src/components/labyrinth.rs)
- [`crates/uo-ecsr/src/world/labyrinth.rs`](../../../crates/uo-ecsr/src/world/labyrinth.rs)
- [`crates/uo-server/src/export.rs`](../../../crates/uo-server/src/export.rs)
- [`crates/uo-world/src/catalog.rs`](../../../crates/uo-world/src/catalog.rs)
- [`crates/uo-world/src/cavern.rs`](../../../crates/uo-world/src/cavern.rs)
- [`crates/uo-world/src/floor2.rs`](../../../crates/uo-world/src/floor2.rs)
- [`crates/uo-world/src/portals.rs`](../../../crates/uo-world/src/portals.rs)
- [`crates/uo-world/src/tooltips.rs`](../../../crates/uo-world/src/tooltips.rs)
- [`crates/uo-world/src/wilds.rs`](../../../crates/uo-world/src/wilds.rs)

## RFC-0046

[Catálogo Próprio de Skills em 2 Camadas (262 Skills, GURPS + D&S + UO + KCDII + DCC + Abiotic Factor)](../../rfcs/0046-original-skills-catalog.md)

- [`crates/uo-db/src/mapping.rs`](../../../crates/uo-db/src/mapping.rs)
- [`crates/uo-db/src/oplog.rs`](../../../crates/uo-db/src/oplog.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/world/physical_verbs.rs`](../../../crates/uo-ecsr/src/world/physical_verbs.rs)
- [`crates/uo-ecsr/src/world/skills.rs`](../../../crates/uo-ecsr/src/world/skills.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-protocol/src/skills_ext.rs`](../../../crates/uo-protocol/src/skills_ext.rs)
- [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)
- [`crates/uo-types/src/lib.rs`](../../../crates/uo-types/src/lib.rs)
- [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)
- [`crates/uo-types/src/skill_ids.rs`](../../../crates/uo-types/src/skill_ids.rs)
- [`crates/uo-world/src/alchemy.rs`](../../../crates/uo-world/src/alchemy.rs)
- [`crates/uo-world/src/appearance.rs`](../../../crates/uo-world/src/appearance.rs)
- [`crates/uo-world/src/blacksmithy.rs`](../../../crates/uo-world/src/blacksmithy.rs)
- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/command.rs`](../../../crates/uo-world/src/command.rs)
- [`crates/uo-world/src/command/creature.rs`](../../../crates/uo-world/src/command/creature.rs)
- [`crates/uo-world/src/crafting.rs`](../../../crates/uo-world/src/crafting.rs)
- [`crates/uo-world/src/creature_file.rs`](../../../crates/uo-world/src/creature_file.rs)
- [`crates/uo-world/src/gains.rs`](../../../crates/uo-world/src/gains.rs)
- [`crates/uo-world/src/harvest.rs`](../../../crates/uo-world/src/harvest.rs)
- [`crates/uo-world/src/healing.rs`](../../../crates/uo-world/src/healing.rs)
- [`crates/uo-world/src/hiding.rs`](../../../crates/uo-world/src/hiding.rs)
- [`crates/uo-world/src/regen.rs`](../../../crates/uo-world/src/regen.rs)
- [`crates/uo-world/src/skills_catalog.rs`](../../../crates/uo-world/src/skills_catalog.rs)
- [`crates/uo-world/src/skills_ext.rs`](../../../crates/uo-world/src/skills_ext.rs)
- [`crates/uo-world/src/smelting.rs`](../../../crates/uo-world/src/smelting.rs)
- [`crates/uo-world/src/status.rs`](../../../crates/uo-world/src/status.rs)
- [`crates/uo-world/src/taming.rs`](../../../crates/uo-world/src/taming.rs)
- [`crates/uo-world/src/weapons.rs`](../../../crates/uo-world/src/weapons.rs)
- [`xtask/src/tables.rs`](../../../xtask/src/tables.rs)

## RFC-0047

[Core Headless em Rust (`anima-client`) e Integração de `UODynamapper` sem Descarte do `dss-client`](../../rfcs/0047-headless-client-core-and-dynamapper-renderer.md)

No file cites it.

## RFC-0048

[O Cronista Acha Histórias: Padrões Incrementais sobre o Op-Log (pt-BR)](../../rfcs/0048-story-sifting-for-the-chronicler.md)

No file cites it.

## RFC-0049

[Quedas Simuladas com Semente para o Op-Log (pt-BR)](../../rfcs/0049-seeded-crash-simulation.md)

No file cites it.

## RFC-0050

[Medir se um Coletivo Age como Um (pt-BR)](../../rfcs/0050-measuring-collective-emergence.md)

No file cites it.

## RFC-0051

[Ameaça e Como as Criaturas Lutam (pt-BR)](../../rfcs/0051-threat-and-how-creatures-fight.md)

- [`crates/uo-world/src/combat.rs`](../../../crates/uo-world/src/combat.rs)
- [`crates/uo-world/src/fight_numbers.rs`](../../../crates/uo-world/src/fight_numbers.rs)
- [`crates/uo-world/src/footwork.rs`](../../../crates/uo-world/src/footwork.rs)
- [`crates/uo-world/src/pets.rs`](../../../crates/uo-world/src/pets.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/threat.rs`](../../../crates/uo-world/src/threat.rs)

## RFC-0052

[Um Pedido, Uma Regra: Fala, Menu e Janela (pt-BR)](../../rfcs/0052-one-request-one-rule.md)

- [`crates/uo-world/src/context_menu.rs`](../../../crates/uo-world/src/context_menu.rs)
- [`crates/uo-world/src/requests.rs`](../../../crates/uo-world/src/requests.rs)

## RFC-0053

[A Name Is Only Text](../../rfcs/0053-a-name-is-only-text.md)

- [`crates/uo-db/src/mapping/rule_keys.rs`](../../../crates/uo-db/src/mapping/rule_keys.rs)
- [`crates/uo-db/src/oplog/rule_keys.rs`](../../../crates/uo-db/src/oplog/rule_keys.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs)
- [`crates/uo-ecsr/src/components.rs`](../../../crates/uo-ecsr/src/components.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/social.rs`](../../../crates/uo-ecsr/src/world/social.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/catalog.rs`](../../../crates/uo-world/src/catalog.rs)
- [`crates/uo-world/src/creature_file.rs`](../../../crates/uo-world/src/creature_file.rs)
- [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)
- [`crates/uo-world/src/food.rs`](../../../crates/uo-world/src/food.rs)
- [`crates/uo-world/src/gossip.rs`](../../../crates/uo-world/src/gossip.rs)
- [`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)
- [`crates/uo-world/src/minds/thinkers.rs`](../../../crates/uo-world/src/minds/thinkers.rs)
- [`crates/uo-world/src/npc_file.rs`](../../../crates/uo-world/src/npc_file.rs)
- [`crates/uo-world/src/npcs.rs`](../../../crates/uo-world/src/npcs.rs)
- [`crates/uo-world/src/recipes.rs`](../../../crates/uo-world/src/recipes.rs)
- [`crates/uo-world/src/routines.rs`](../../../crates/uo-world/src/routines.rs)
- [`crates/uo-world/src/rule_keys.rs`](../../../crates/uo-world/src/rule_keys.rs)
- [`crates/uo-world/src/taxes.rs`](../../../crates/uo-world/src/taxes.rs)

## RFC-0054

[O Controle da Auditoria: Prazos, PAINT Mensal e Quem Começa (pt-BR)](../../rfcs/0054-audit-control-system.md)

- [`xtask/src/main.rs`](../../../xtask/src/main.rs)

## RFC-0055

[Os Dados do Mundo Fora do Binário (pt-BR)](../../rfcs/0055-world-data-out-of-the-binary.md)

- [`crates/uo-db/src/schema.rs`](../../../crates/uo-db/src/schema.rs)
- [`crates/uo-world/src/boot.rs`](../../../crates/uo-world/src/boot.rs)
- [`crates/uo-world/src/catalog.rs`](../../../crates/uo-world/src/catalog.rs)
- [`crates/uo-world/src/command.rs`](../../../crates/uo-world/src/command.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/content.rs`](../../../crates/uo-world/src/content.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/items.rs`](../../../crates/uo-world/src/items.rs)
- [`crates/uo-world/src/metals.rs`](../../../crates/uo-world/src/metals.rs)
- [`crates/uo-world/src/plans.rs`](../../../crates/uo-world/src/plans.rs)
- [`crates/uo-world/src/plaza_file.rs`](../../../crates/uo-world/src/plaza_file.rs)
- [`crates/uo-world/src/portals.rs`](../../../crates/uo-world/src/portals.rs)
- [`crates/uo-world/src/recipes.rs`](../../../crates/uo-world/src/recipes.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/threat.rs`](../../../crates/uo-world/src/threat.rs)
- [`xtask/src/tables.rs`](../../../xtask/src/tables.rs)

## RFC-0056

[A Documentação que se Escreve: Código e Jogo (pt-BR)](../../rfcs/0056-documentation-that-writes-itself.md)

- [`crates/uo-world/src/reference/mod.rs`](../../../crates/uo-world/src/reference/mod.rs)
- [`xtask/src/code_docs.rs`](../../../xtask/src/code_docs.rs)
- [`xtask/src/main.rs`](../../../xtask/src/main.rs)
- [`xtask/src/roadmap.rs`](../../../xtask/src/roadmap.rs)
- [`xtask/src/wiki.rs`](../../../xtask/src/wiki.rs)

## RFC-0057

[Linha de RFCs Dungeon and Stone (Arquivo Deokhu): Arquitetura, Convergências e Mapa de Impacto (pt-BR)](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md)

No file cites it.

## RFC-0058

[Atributos em Três Pilares, Subatributos com Coeficientes, Valores Negativos e Contagem Regressiva na Quarta Queda (pt-BR)](../../rfcs/0058-three-pillar-stats-substats-and-countdown.md)

No file cites it.

## RFC-0059

[Sistema Pleno de Essências: Graus 9–0, Cores, Guardiões, Senhores de Andar, Síntese e Grau de Explorador (pt-BR)](../../rfcs/0059-essence-system-grades-colors-and-synthesis.md)

No file cites it.

## RFC-0060

[As Seis Raças de Rafdonia e Seus Sistemas Próprios de Fortalecimento (pt-BR)](../../rfcs/0060-six-races-and-divergent-growth-systems.md)

No file cites it.

## RFC-0061

[Feitiços como Perícias, Tradições Mágicas, Profissões e Magia de Distorção (pt-BR)](../../rfcs/0061-magic-traditions-professions-and-ability-layer.md)

No file cites it.

## RFC-0062

[Seis Patamares Materiais, Itens Numerados, Talismãs, Bolsas Espaciais e Ressonância de Conjuntos (pt-BR)](../../rfcs/0062-six-material-tiers-numbers-items-and-resonance.md)

No file cites it.

## RFC-0063

[Labirinto em Dez Andares (+ B1), Fendas, Efeitos de Campo, Peças Ocultas e Conquistas (pt-BR)](../../rfcs/0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)

No file cites it.

## RFC-0064

[Rafdonia: Os 14 Distritos, Economia de Pedras Graduadas, Nobreza e Facções (pt-BR)](../../rfcs/0064-raphdonia-districts-economy-and-polities.md)

No file cites it.

## RFC-0065

[Edificações Paramétricas BIM-Lite (`dss-bim`) (pt-BR)](../../rfcs/0065-parametric-bim-lite-buildings.md)

- [`crates/uo-bench/src/bim_scale.rs`](../../../crates/uo-bench/src/bim_scale.rs)
- [`crates/uo-db/src/mapping/structures.rs`](../../../crates/uo-db/src/mapping/structures.rs)
- [`crates/uo-db/src/oplog/structures.rs`](../../../crates/uo-db/src/oplog/structures.rs)
- [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs)
- [`crates/uo-ecsr/src/command/structure.rs`](../../../crates/uo-ecsr/src/command/structure.rs)
- [`crates/uo-ecsr/src/components/structures.rs`](../../../crates/uo-ecsr/src/components/structures.rs)
- [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs)
- [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs)
- [`crates/uo-ecsr/src/world/atmosphere.rs`](../../../crates/uo-ecsr/src/world/atmosphere.rs)
- [`crates/uo-ecsr/src/world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs)
- [`crates/uo-ecsr/src/world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs)
- [`crates/uo-ecsr/src/world/structures.rs`](../../../crates/uo-ecsr/src/world/structures.rs)
- [`crates/uo-ecsr/src/world/structures/index.rs`](../../../crates/uo-ecsr/src/world/structures/index.rs)
- [`crates/uo-ecsr/src/world/systems.rs`](../../../crates/uo-ecsr/src/world/systems.rs)
- [`crates/uo-protocol/src/bim_structures.rs`](../../../crates/uo-protocol/src/bim_structures.rs)
- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)
- [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/field_of_view.rs`](../../../crates/uo-world/src/field_of_view.rs)
- [`crates/uo-world/src/headless.rs`](../../../crates/uo-world/src/headless.rs)
- [`crates/uo-world/src/rafdonia_structures.rs`](../../../crates/uo-world/src/rafdonia_structures.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/structures.rs`](../../../crates/uo-world/src/structures.rs)

## RFC-0066

[Campo de Visão: Só se Vê para Onde se Olha (pt-BR)](../../rfcs/0066-field-of-view.md)

- [`crates/uo-protocol/src/packets.rs`](../../../crates/uo-protocol/src/packets.rs)
- [`crates/uo-protocol/src/shard_ext.rs`](../../../crates/uo-protocol/src/shard_ext.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)
- [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/field_of_view.rs`](../../../crates/uo-world/src/field_of_view.rs)

## RFC-0067

[Uma Linguagem para Prédios, Andares e Paisagem (pt-BR)](../../rfcs/0067-one-language-for-places.md)

- [`crates/uo-data/src/dungeon/manifest.rs`](../../../crates/uo-data/src/dungeon/manifest.rs)
- [`crates/uo-data/src/places/building.rs`](../../../crates/uo-data/src/places/building.rs)
- [`crates/uo-data/src/places/drainage.rs`](../../../crates/uo-data/src/places/drainage.rs)
- [`crates/uo-data/src/places/floor.rs`](../../../crates/uo-data/src/places/floor.rs)
- [`crates/uo-data/src/places/landscape.rs`](../../../crates/uo-data/src/places/landscape.rs)
- [`crates/uo-data/src/places/materials.rs`](../../../crates/uo-data/src/places/materials.rs)
- [`crates/uo-data/src/places/meaning.rs`](../../../crates/uo-data/src/places/meaning.rs)
- [`crates/uo-data/src/places/mod.rs`](../../../crates/uo-data/src/places/mod.rs)
- [`crates/uo-data/src/places/project.rs`](../../../crates/uo-data/src/places/project.rs)
- [`crates/uo-data/src/places/spans.rs`](../../../crates/uo-data/src/places/spans.rs)
- [`crates/uo-data/src/rafdonia/city/drawn.rs`](../../../crates/uo-data/src/rafdonia/city/drawn.rs)
- [`crates/uo-data/src/rafdonia/city/manifest.rs`](../../../crates/uo-data/src/rafdonia/city/manifest.rs)
- [`crates/uo-data/src/rafdonia/wilds.rs`](../../../crates/uo-data/src/rafdonia/wilds.rs)
- [`crates/uo-db/src/schema.rs`](../../../crates/uo-db/src/schema.rs)
- [`crates/uo-ecsr/src/chemistry.rs`](../../../crates/uo-ecsr/src/chemistry.rs)
- [`crates/uo-ecsr/src/chemistry/burns.rs`](../../../crates/uo-ecsr/src/chemistry/burns.rs)
- [`crates/uo-ecsr/src/command/combat.rs`](../../../crates/uo-ecsr/src/command/combat.rs)
- [`crates/uo-ecsr/src/components/structures.rs`](../../../crates/uo-ecsr/src/components/structures.rs)
- [`crates/uo-ecsr/src/spatial_query.rs`](../../../crates/uo-ecsr/src/spatial_query.rs)
- [`crates/uo-ecsr/src/world/atmosphere.rs`](../../../crates/uo-ecsr/src/world/atmosphere.rs)
- [`crates/uo-ecsr/src/world/systems.rs`](../../../crates/uo-ecsr/src/world/systems.rs)
- [`crates/uo-server/src/main.rs`](../../../crates/uo-server/src/main.rs)
- [`crates/uo-world/src/blast.rs`](../../../crates/uo-world/src/blast.rs)
- [`crates/uo-world/src/catalog.rs`](../../../crates/uo-world/src/catalog.rs)
- [`crates/uo-world/src/city_fire.rs`](../../../crates/uo-world/src/city_fire.rs)
- [`crates/uo-world/src/collapse.rs`](../../../crates/uo-world/src/collapse.rs)
- [`crates/uo-world/src/command/combat.rs`](../../../crates/uo-world/src/command/combat.rs)
- [`crates/uo-world/src/config.rs`](../../../crates/uo-world/src/config.rs)
- [`crates/uo-world/src/death.rs`](../../../crates/uo-world/src/death.rs)
- [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)
- [`crates/uo-world/src/headless.rs`](../../../crates/uo-world/src/headless.rs)
- [`crates/uo-world/src/plans.rs`](../../../crates/uo-world/src/plans.rs)
- [`crates/uo-world/src/state.rs`](../../../crates/uo-world/src/state.rs)
- [`crates/uo-world/src/structures.rs`](../../../crates/uo-world/src/structures.rs)
- [`crates/uo-world/src/wake_sleep.rs`](../../../crates/uo-world/src/wake_sleep.rs)
- [`xtask/src/bim.rs`](../../../xtask/src/bim.rs)

## RFC-0068

[A Carta: um Formato de Mapa que Guarda Relações, Não Imagens (pt-BR)](../../rfcs/0068-the-carta-map-format.md)

- [`crates/uo-data/src/carta/lock.rs`](../../../crates/uo-data/src/carta/lock.rs)
- [`crates/uo-data/src/carta/mod.rs`](../../../crates/uo-data/src/carta/mod.rs)
- [`crates/uo-data/src/dungeon/open.rs`](../../../crates/uo-data/src/dungeon/open.rs)
- [`crates/uo-data/src/matter/catalogue.rs`](../../../crates/uo-data/src/matter/catalogue.rs)
- [`crates/uo-data/src/matter/mod.rs`](../../../crates/uo-data/src/matter/mod.rs)
- [`xtask/src/carta.rs`](../../../xtask/src/carta.rs)
- [`xtask/src/main.rs`](../../../xtask/src/main.rs)
- [`xtask/src/matter.rs`](../../../xtask/src/matter.rs)
