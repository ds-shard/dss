# Persistência, Qualidade & Operação

> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml).

<a id="persistence-oplog"></a>

## Persistência, Op-Log & Replay

Crates donas: `uo-db`, `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | SQLite WAL, snapshot sem perdas, op-log com ticks, checkpoints e replay | [0008](../../rfcs/0008-op-log-ledger.md) (Accepted) | [`crates/uo-db/src/oplog.rs`](../../../crates/uo-db/src/oplog.rs)<br>[`crates/uo-db/src/world.rs`](../../../crates/uo-db/src/world.rs)<br>[`crates/uo-world/src/replay.rs`](../../../crates/uo-world/src/replay.rs)<br>[`crates/uo-world/src/history.rs`](../../../crates/uo-world/src/history.rs) |
| **B3** | ◐ Em voo | Quedas simuladas com semente (crash-sim) para o op-log e check noturno | [0049](../../rfcs/0049-seeded-crash-simulation.md) (Proposed) | [#464](https://github.com/ds-shard/dss/issues/464) |

<a id="observability-perf"></a>

## Observabilidade, Perf, Docs & Governança

Crates donas: `uo-bench`, `uo-server`, `xtask`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Pipeline de perf (RFC-0022), governança CI/land, swarm, auditoria e docs/wiki automáticas | [0003](../../rfcs/0003-agent-governance-and-land.md) (Accepted), [0005](../../rfcs/0005-pol-lessons-for-rhizomatic-ecsr.md) (Proposed), [0007](../../rfcs/0007-autonomous-agent-swarm.md) (Accepted), [0011](../../rfcs/0011-confidence-gated-swarm-routing.md) (Proposed), [0022](../../rfcs/0022-performance-pipeline.md) (Accepted), [0039](../../rfcs/0039-github-projects-issue-workflow.md) (Accepted), [0054](../../rfcs/0054-audit-control-system.md) (Proposed), [0056](../../rfcs/0056-documentation-that-writes-itself.md) (Proposed) | [`crates/uo-bench/src/compare.rs`](../../../crates/uo-bench/src/compare.rs)<br>[`xtask/src/perf.rs`](../../../xtask/src/perf.rs)<br>[`xtask/src/swarm.rs`](../../../xtask/src/swarm.rs)<br>[`xtask/src/code_docs.rs`](../../../xtask/src/code_docs.rs)<br>[`xtask/src/wiki.rs`](../../../xtask/src/wiki.rs)<br>[`scripts/agent/board`](../../../scripts/agent/board)<br>[`scripts/agent/audit`](../../../scripts/agent/audit) |
| **PT2** | ● Pronto | Cenários de benchmark para uo-mind e persistência/compactação | [0022](../../rfcs/0022-performance-pipeline.md) (Accepted) | [`crates/uo-bench/scenarios/persistence-compaction.server.toml`](../../../crates/uo-bench/scenarios/persistence-compaction.server.toml)<br>[`crates/uo-bench/scenarios/minds-load.toml`](../../../crates/uo-bench/scenarios/minds-load.toml)<br>[`crates/uo-bench/scenarios/persistence-compaction.toml`](../../../crates/uo-bench/scenarios/persistence-compaction.toml)<br>[`crates/uo-bench/scenarios/minds-load.server.toml`](../../../crates/uo-bench/scenarios/minds-load.server.toml)<br>[#469](https://github.com/ds-shard/dss/issues/469)<br>[#244](https://github.com/ds-shard/dss/issues/244) |
| **PT3** | ◐ Em voo | Governança de licenças (AGPL-3.0), review-waived e revisão de RFCs Proposed | [0003](../../rfcs/0003-agent-governance-and-land.md) (Accepted), [0005](../../rfcs/0005-pol-lessons-for-rhizomatic-ecsr.md) (Proposed), [0011](../../rfcs/0011-confidence-gated-swarm-routing.md) (Proposed) | [#84](https://github.com/ds-shard/dss/issues/84)<br>[#85](https://github.com/ds-shard/dss/issues/85)<br>[#88](https://github.com/ds-shard/dss/issues/88)<br>[#28](https://github.com/ds-shard/dss/issues/28)<br>[#29](https://github.com/ds-shard/dss/issues/29) |

