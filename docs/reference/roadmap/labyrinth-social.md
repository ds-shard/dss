# Labirinto, Mentes & Mundo Social

> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml).

<a id="creatures-spawns"></a>

## Criaturas, Spawns & Reflexos

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Bestiário, spawns em ninhos, fauna, perambulação, reflexos e saque | [0019](../../rfcs/0019-creatures-that-wander.md) (Accepted), [0020](../../rfcs/0020-reflexes.md) (Accepted), [0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) (Accepted), [0051](../../rfcs/0051-threat-and-how-creatures-fight.md) (Proposed) | [`crates/uo-world/src/creatures.rs`](../../../crates/uo-world/src/creatures.rs)<br>[`crates/uo-world/src/bestiary.rs`](../../../crates/uo-world/src/bestiary.rs)<br>[`crates/uo-world/src/fauna.rs`](../../../crates/uo-world/src/fauna.rs)<br>[`crates/uo-world/src/loot.rs`](../../../crates/uo-world/src/loot.rs) |
| **A3** | ◌ Papel | Categorias canônicas de monstros (boss, riftBoss, elite, layerLord, deity) | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0063](../../rfcs/0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#604](https://github.com/ds-shard/dss/issues/604) |

<a id="labyrinth-floors"></a>

## Labirinto, Andares & Portais

Crates donas: `uo-data`, `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Andares 1 e 2 declarativos, portais Azul/Vermelho, ninhos e saída da cidadela | [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted), [0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) (Accepted), [0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) (Accepted), [0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) (Accepted) | [`crates/uo-world/src/floor1.rs`](../../../crates/uo-world/src/floor1.rs)<br>[`crates/uo-world/src/floor2.rs`](../../../crates/uo-world/src/floor2.rs)<br>[`crates/uo-world/src/portals.rs`](../../../crates/uo-world/src/portals.rs)<br>[`data/places/crystal_cavern.toml`](../../../data/places/crystal_cavern.toml)<br>[`data/places/open_lands.toml`](../../../data/places/open_lands.toml) |
| **A3** | ◌ Papel | Labirinto em 10 andares (+ B1) e efeitos de campo | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0063](../../rfcs/0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#604](https://github.com/ds-shard/dss/issues/604) |

<a id="cracks-secrets"></a>

## Fendas, Peças Ocultas & Conquistas

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Base de fenda/rift e brechas iniciais no ciclo do Labirinto | [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted), [0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) (Accepted) | [`crates/uo-world/src/rift.rs`](../../../crates/uo-world/src/rift.rs)<br>[`crates/uo-world/src/breaches.rs`](../../../crates/uo-world/src/breaches.rs) |
| **A3** | ◌ Papel | 25 fendas, 31 peças ocultas/gatilhos e 63 conquistas permanentes | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0063](../../rfcs/0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#604](https://github.com/ds-shard/dss/issues/604) |

<a id="minds-ai"></a>

## Mentes (AI), Broker & Cronista

Crates donas: `uo-mind`, `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Broker assíncrono em uo-mind fora do tick, tiers e rotinas de cidadãos | [0018](../../rfcs/0018-minds-off-the-tick.md) (Accepted) | [`crates/uo-mind/src/broker.rs`](../../../crates/uo-mind/src/broker.rs)<br>[`crates/uo-mind/src/provider.rs`](../../../crates/uo-mind/src/provider.rs)<br>[`crates/uo-world/src/minds.rs`](../../../crates/uo-world/src/minds.rs)<br>[`crates/uo-world/src/townsfolk.rs`](../../../crates/uo-world/src/townsfolk.rs) |
| **B2** | ○ Spec | Promoção/demoção de tiers em escala e arquivo de respostas (borrowed minds) | [0018](../../rfcs/0018-minds-off-the-tick.md) (Accepted), [0037](../../rfcs/0037-answer-archive-and-borrowed-minds.md) (Proposed) | [#212](https://github.com/ds-shard/dss/issues/212) |
| **B2** | ◐ Em voo | Story sifting incremental para o Cronista (--stories) | [0048](../../rfcs/0048-story-sifting-for-the-chronicler.md) (Proposed) | [`crates/uo-world/src/chronicler.rs`](../../../crates/uo-world/src/chronicler.rs)<br>[#465](https://github.com/ds-shard/dss/issues/465) |

<a id="social-polities"></a>

## Social, Grupos, Fofoca & Política

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Parties, fala unicode, conhecimento, fofoca e relatos iniciais | [0030](../../rfcs/0030-secure-trade-and-parties.md) (Accepted) | [`crates/uo-world/src/party.rs`](../../../crates/uo-world/src/party.rs)<br>[`crates/uo-world/src/speech.rs`](../../../crates/uo-world/src/speech.rs)<br>[`crates/uo-world/src/gossip.rs`](../../../crates/uo-world/src/gossip.rs)<br>[`crates/uo-world/src/hearsay.rs`](../../../crates/uo-world/src/hearsay.rs) |
| **B1** | ◌ Papel | 14 distritos de Rafdonia, nobreza, facções e consequências de relatos | [0038](../../rfcs/0038-knowledge-gossip-and-names.md) (Proposed), [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0064](../../rfcs/0064-raphdonia-districts-economy-and-polities.md) (Suggested) | [#423](https://github.com/ds-shard/dss/issues/423)<br>[#427](https://github.com/ds-shard/dss/issues/427) |
| **B2** | ○ Spec | Medida de emergência coletiva (laços, esforço e --emergence) | [0050](../../rfcs/0050-measuring-collective-emergence.md) (Proposed) | [#463](https://github.com/ds-shard/dss/issues/463)<br>[#243](https://github.com/ds-shard/dss/issues/243) |

<a id="law-notoriety"></a>

## Notoriedade, Lei & Guardas

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Notoriedade, guardas em Rafdonia, testemunhos e base legal | [0027](../../rfcs/0027-notoriety-and-guards.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [`crates/uo-world/src/guards.rs`](../../../crates/uo-world/src/guards.rs)<br>[`crates/uo-world/src/law.rs`](../../../crates/uo-world/src/law.rs)<br>[`crates/uo-world/src/testimony.rs`](../../../crates/uo-world/src/testimony.rs) |
| **PT2** | ○ Spec | Follow-ups de evidência de crime testemunhado e ajustes de revisão | [0027](../../rfcs/0027-notoriety-and-guards.md) (Accepted), [0038](../../rfcs/0038-knowledge-gossip-and-names.md) (Proposed) | [#261](https://github.com/ds-shard/dss/issues/261)<br>[#403](https://github.com/ds-shard/dss/issues/403) |

