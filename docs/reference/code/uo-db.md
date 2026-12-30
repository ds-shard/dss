<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-db

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Relational-graph persistence (SQLite WAL) for `dss`.

## Files

| File | What it is |
| --- | --- |
| [`accounts.rs`](../../../crates/uo-db/src/accounts.rs) | Login accounts, stored independently of the saved world. |
| [`branch.rs`](../../../crates/uo-db/src/branch.rs) | Timeline branches ([RFC-0008](../../rfcs/0008-op-log-ledger.md) phase 4b): rewinding the shard forks the history instead of erasing it. |
| [`error.rs`](../../../crates/uo-db/src/error.rs) | The error type returned by every fallible operation in `uo-db`. |
| [`history.rs`](../../../crates/uo-db/src/history.rs) | The kept history of the world ([RFC-0008](../../rfcs/0008-op-log-ledger.md) phase 4): a copy of the world each checkpoint saved, and the world rebuilt at any tick from the copy before it and the facts logged since. |
| [`lib.rs`](../../../crates/uo-db/src/lib.rs) | Relational-graph persistence (SQLite WAL) for `dss`. |
| [`mapping.rs`](../../../crates/uo-db/src/mapping.rs) | JSON mapping for persisted components. |
| [`mapping/body_scale.rs`](../../../crates/uo-db/src/mapping/body_scale.rs) | Component JSON for `BodyScale`, `NarrowPassage` and the parts of a floor plan ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md)). |
| [`mapping/conditions.rs`](../../../crates/uo-db/src/mapping/conditions.rs) | Component JSON for the state a mobile is in for a while: hunger, poison, the antidote that keeps the miasma off it ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7) and the name a master took from it ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §6). |
| [`mapping/essences.rs`](../../../crates/uo-db/src/mapping/essences.rs) | Component JSON of essences and stones ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3). |
| [`mapping/explorers.rs`](../../../crates/uo-db/src/mapping/explorers.rs) | Component JSON of explorers ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3, §6): progression, `Downed`, `Permadead`, the execution cooldown and a rest at an inn. |
| [`mapping/labyrinth.rs`](../../../crates/uo-db/src/mapping/labyrinth.rs) | Component JSON of the Labyrinth ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2–3): its cycles, portals, floor rules and each explorer's entry. |
| [`mapping/litter.rs`](../../../crates/uo-db/src/mapping/litter.rs) | Component JSON of what players leave on the ground ([RFC-0021](../../rfcs/0021-items-on-the-ground.md) §6). |
| [`mapping/mirror.rs`](../../../crates/uo-db/src/mapping/mirror.rs) | Component JSON of a Mirror World spirit ([RFC-0006](../../rfcs/0006-design-pillars.md) B4). |
| [`mapping/relations.rs`](../../../crates/uo-db/src/mapping/relations.rs) | Relation payloads (`relations.payload_json` and op-log relation facts): the JSON of the data a non-fragmenting pair carries. |
| [`mapping/rule_keys.rs`](../../../crates/uo-db/src/mapping/rule_keys.rs) | Component JSON for what the shard's rules know an entity by ([RFC-0053](../../rfcs/0053-a-name-is-only-text.md)). |
| [`mapping/structures.rs`](../../../crates/uo-db/src/mapping/structures.rs) | Component JSON for buildings of rooms and their parts ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). The op-log writes a plan with the same shapes. |
| [`mapping/tales.rs`](../../../crates/uo-db/src/mapping/tales.rs) | JSON of what people say ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7): the `Tale` component and the payload of `Holds`. |
| [`oplog.rs`](../../../crates/uo-db/src/oplog.rs) | The op-log ([RFC-0008](../../rfcs/0008-op-log-ledger.md)): tick-stamped commands and facts, and the checkpoints behind them. |
| [`oplog/body_scale.rs`](../../../crates/uo-db/src/oplog/body_scale.rs) | Op-log JSON of body scale commands, of what stops bodies and of floor plans ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md); codes `350..=359`, `PerformAction` apart). |
| [`oplog/combat.rs`](../../../crates/uo-db/src/oplog/combat.rs) | Op-log JSON of the commands of fighting ([RFC-0023](../../rfcs/0023-combat-and-death.md), [RFC-0029](../../rfcs/0029-poison-and-paralysis.md), [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6): war mode, blows, poison, knockouts, executions and murders. |
| [`oplog/consumption.rs`](../../../crates/uo-db/src/oplog/consumption.rs) | Op-log JSON of what a mobile uses up, eats and drinks (codes `180`, `182` and `186`). |
| [`oplog/creature.rs`](../../../crates/uo-db/src/oplog/creature.rs) | Op-log JSON of the commands on creatures and townspeople ([RFC-0019](../../rfcs/0019-creatures-that-wander.md), [RFC-0026](../../rfcs/0026-people-and-vendors.md)) and on pets, mounts and stables ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| [`oplog/decode.rs`](../../../crates/uo-db/src/oplog/decode.rs) | Rebuilds a command record from its op-log row ([RFC-0008](../../rfcs/0008-op-log-ledger.md) phase 3): one arm per command, the counterpart of `encode.rs`. |
| [`oplog/documents.rs`](../../../crates/uo-db/src/oplog/documents.rs) | Op-log JSON of the document commands ([RFC-0006](../../rfcs/0006-design-pillars.md) B2; codes `133..=138`). |
| [`oplog/economy.rs`](../../../crates/uo-db/src/oplog/economy.rs) | Op-log JSON of the commands of the economy: vendors ([RFC-0026](../../rfcs/0026-people-and-vendors.md)), gathering and crafts ([RFC-0028](../../rfcs/0028-gathering-and-crafting.md)), trade between players ([RFC-0030](../../rfcs/0030-secure-trade-and-parties.md)), taxes and repairs ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md)). |
| [`oplog/encode.rs`](../../../crates/uo-db/src/oplog/encode.rs) | The op-log JSON of every command record ([RFC-0008](../../rfcs/0008-op-log-ledger.md) phase 3): one arm per command. |
| [`oplog/essences.rs`](../../../crates/uo-db/src/oplog/essences.rs) | Op-log JSON of essence and stone commands ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3, §9; essences and magic stones `320..=329`, the fragment stone `330..=331`). |
| [`oplog/explorers.rs`](../../../crates/uo-db/src/oplog/explorers.rs) | Op-log JSON of explorer commands ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.2, §6; codes `300..=309`). |
| [`oplog/facts.rs`](../../../crates/uo-db/src/oplog/facts.rs) | Op-log JSON of world facts ([RFC-0008](../../rfcs/0008-op-log-ledger.md)): spawns, components, relations and factions. |
| [`oplog/kind.rs`](../../../crates/uo-db/src/oplog/kind.rs) | `ops.kind` codes of commands: on-disk format, never renumbered. |
| [`oplog/labyrinth.rs`](../../../crates/uo-db/src/oplog/labyrinth.rs) | Op-log JSON of Labyrinth and rift commands ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1–3; codes `310..=319`). |
| [`oplog/litter.rs`](../../../crates/uo-db/src/oplog/litter.rs) | Op-log JSON of the commands on what players leave on the ground (codes `400..=409`, [RFC-0021](../../rfcs/0021-items-on-the-ground.md) §6). |
| [`oplog/mirror.rs`](../../../crates/uo-db/src/oplog/mirror.rs) | Op-log JSON of the mirror commands: spirits of two facets and entanglement (codes `160..=164`). |
| [`oplog/physical_verbs.rs`](../../../crates/uo-db/src/oplog/physical_verbs.rs) | Op-log JSON of universal physical verb commands ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §3; code `351`). |
| [`oplog/read.rs`](../../../crates/uo-db/src/oplog/read.rs) | Reads rows of the `ops` table back as commands and facts, in log order. |
| [`oplog/rule_keys.rs`](../../../crates/uo-db/src/oplog/rule_keys.rs) | Op-log JSON of what the shard's rules know an entity by ([RFC-0053](../../rfcs/0053-a-name-is-only-text.md); codes `370..=379`). |
| [`oplog/sql.rs`](../../../crates/uo-db/src/oplog/sql.rs) | SQLite integer columns that hold unsigned counters. |
| [`oplog/structures.rs`](../../../crates/uo-db/src/oplog/structures.rs) | Op-log JSON of the commands on buildings of rooms ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4; codes `380..=389`). |
| [`oplog/tales.rs`](../../../crates/uo-db/src/oplog/tales.rs) | Op-log JSON of what people say ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7; codes `360..=369`). |
| [`retention.rs`](../../../crates/uo-db/src/retention.rs) | History retention ([RFC-0008](../../rfcs/0008-op-log-ledger.md) phase 4c): how long the whole history is kept, and what is left of it after that. |
| [`schema.rs`](../../../crates/uo-db/src/schema.rs) | Versioned schema migrations. |
| [`shut_doors.rs`](../../../crates/uo-db/src/shut_doors.rs) | The doors of a kept world, packed ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). The city has thousands, and nearly all stand shut and whole at any time: written out like any item they would be most of every copy that `crate::history` keeps, one every few minutes for a week. |
| [`world.rs`](../../../crates/uo-db/src/world.rs) | Saving and loading the world snapshot. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `branch.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CYCLES_PER_BRANCH` | `1 << 40` | Cycles a branch can number before its keys in `cycle_places` would run into the next one's. |

### `lib.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BUSY_TIMEOUT_MS` | `5_000` | How long a connection waits for a competing connection before failing with `DbError::Sqlite`. |

### `oplog.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FIRST_COMMAND_KIND` | `100` | `ops.kind` codes below this hold facts; codes from it hold commands. |
