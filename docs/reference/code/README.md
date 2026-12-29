<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# The code

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

What each part of the server is for, in its own words. The rules of each crate are in its `AGENTS.md`, and what depends on what is decided in the root [`AGENTS.md`](../../../AGENTS.md) §2.

- [vocabulary.md](vocabulary.md): what a player may ask, what may change the world and what the world is made of
- [rfcs.md](rfcs.md): which files carry out each RFC

## Crates

| Crate | What it is | Depends on |
| --- | --- | --- |
| [**dss-bim-compiler**](dss-bim-compiler.md) | The compiler of building blueprints ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md)). |  |
| [**uo-bench**](uo-bench.md) | Load generator and comparison for the performance pipeline ([RFC-0022](../../rfcs/0022-performance-pipeline.md)). | [uo-data](uo-data.md), [uo-ecsr](uo-ecsr.md), [uo-protocol](uo-protocol.md), [uo-smoke](uo-smoke.md), [uo-types](uo-types.md), [uo-world](uo-world.md) |
| [**uo-crypto**](uo-crypto.md) | Ultima Online wire compression (static Huffman) and stream encryption. | [uo-types](uo-types.md) |
| [**uo-data**](uo-data.md) | Pure-Rust Ultima Online client data readers (UOP, MUL map, statics, tiledata) plus movement Z and line-of-sight resolvers. | [uo-types](uo-types.md) |
| [**uo-db**](uo-db.md) | Relational-graph persistence (SQLite WAL) for `dss`. | [uo-ecsr](uo-ecsr.md), [uo-types](uo-types.md) |
| [**uo-ecsr**](uo-ecsr.md) | Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`). | [uo-types](uo-types.md) |
| [**uo-mind**](uo-mind.md) | The broker that asks decision models what the shard's minds do, beside the shard and never in it ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §4). | [uo-ecsr](uo-ecsr.md), [uo-types](uo-types.md) |
| [**uo-net**](uo-net.md) | Async Ultima Online TCP network stack decoupled from ECS simulation. | [uo-crypto](uo-crypto.md), [uo-protocol](uo-protocol.md), [uo-types](uo-types.md) |
| [**uo-oplog-core**](uo-oplog-core.md) | Pure, zero-FFI, zero-`unsafe` op-log kernel for `ds-shard/dss`. |  |
| [**uo-protocol**](uo-protocol.md) | Safe, bounds-checked Ultima Online binary packet codec. | [uo-types](uo-types.md) |
| [**uo-server**](uo-server.md) | Thin CLI entrypoint for the `dss` Ultima Online shard server. | [uo-net](uo-net.md), [uo-types](uo-types.md), [uo-world](uo-world.md) |
| [**uo-smoke**](uo-smoke.md) | The headless wire client behind `uo-smoke`, shared with the `uo-bench` load generator ([RFC-0022](../../rfcs/0022-performance-pipeline.md)): real TCP, `S -> C` Huffman after `0x91`, framing by the packet length table. | [uo-crypto](uo-crypto.md), [uo-net](uo-net.md), [uo-protocol](uo-protocol.md), [uo-types](uo-types.md), [uo-world](uo-world.md) |
| [**uo-types**](uo-types.md) | Zero-dependency Ultima Online domain primitives and single-owner packet length table. |  |
| [**uo-world**](uo-world.md) | Deterministic Ultima Online shard loop bridging `uo-net` events/commands and `uo-ecsr`. | [uo-data](uo-data.md), [uo-db](uo-db.md), [uo-ecsr](uo-ecsr.md), [uo-mind](uo-mind.md), [uo-net](uo-net.md), [uo-protocol](uo-protocol.md), [uo-types](uo-types.md) |
| [**xtask**](xtask.md) | Mechanical governance ratchets and local-CI parity runner for `dss`. |  |
