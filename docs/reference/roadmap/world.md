# Mundo, Espaço & Edificações

> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml).

<a id="world-data"></a>

## Dados Declarativos do Mundo

Crates donas: `uo-data`, `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Leitura UOP/MUL, catálogo inicial de Rafdonia e andares 1–2 em TOML | [0001](../../rfcs/0001-ecsr-not-a-tree-architecture.md) (Accepted), [0006](../../rfcs/0006-design-pillars.md) (Accepted), [0034](../../rfcs/0034-flecs-rust-fork.md) (Accepted), [0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) (Accepted) | [`crates/uo-data/src/uop.rs`](../../../crates/uo-data/src/uop.rs)<br>[`data/rafdonia/chart.toml`](../../../data/rafdonia/chart.toml)<br>[`data/labyrinth/floors_1_2.toml`](../../../data/labyrinth/floors_1_2.toml) |
| **PT3** | ◐ Em voo | Tirar dados do mundo do binário (arquivos TOML/data/places) *(Base de data/places/ entregue; faltam passos 1a–7 da RFC-0055 (#556–#567) e retirada de chart.toml/city.toml (#570))* | [0055](../../rfcs/0055-world-data-out-of-the-binary.md) (Accepted), [0067](../../rfcs/0067-one-language-for-places.md) (Accepted) | [`crates/uo-data/src/places/mod.rs`](../../../crates/uo-data/src/places/mod.rs)<br>[`data/places/rafdonia_island.toml`](../../../data/places/rafdonia_island.toml)<br>[#556](https://github.com/ds-shard/dss/issues/556)<br>[#557](https://github.com/ds-shard/dss/issues/557)<br>[#558](https://github.com/ds-shard/dss/issues/558)<br>[#559](https://github.com/ds-shard/dss/issues/559)<br>[#560](https://github.com/ds-shard/dss/issues/560)<br>[#561](https://github.com/ds-shard/dss/issues/561)<br>[#562](https://github.com/ds-shard/dss/issues/562)<br>[#563](https://github.com/ds-shard/dss/issues/563)<br>[#564](https://github.com/ds-shard/dss/issues/564)<br>[#565](https://github.com/ds-shard/dss/issues/565)<br>[#566](https://github.com/ds-shard/dss/issues/566)<br>[#567](https://github.com/ds-shard/dss/issues/567)<br>[#570](https://github.com/ds-shard/dss/issues/570) |
| **A3** | ○ Spec | Facets além do índice 5 (mapas dinâmicos no dss-client) | [0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) (Accepted), [0042](../../rfcs/0042-the-only-client-is-dss-client.md) (Accepted) | [#319](https://github.com/ds-shard/dss/issues/319) |

<a id="terrain-climate"></a>

## Terreno, Biomas, Luz & Clima

Crates donas: `uo-data`, `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Células espaciais, biomas, marcas no terreno, céu e clima | [0009](../../rfcs/0009-terrain-cells-biomes.md) (Accepted), [0024](../../rfcs/0024-a-world-to-walk.md) (Accepted), [0035](../../rfcs/0035-spatial-grid-cells.md) (Accepted) | [`crates/uo-ecsr/src/spatial.rs`](../../../crates/uo-ecsr/src/spatial.rs)<br>[`crates/uo-world/src/sky.rs`](../../../crates/uo-world/src/sky.rs)<br>[`crates/uo-world/src/weather.rs`](../../../crates/uo-world/src/weather.rs) |
| **PT2** | ● Pronto | Relógio e luz próprios do Labirinto | [0024](../../rfcs/0024-a-world-to-walk.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [`crates/uo-world/src/sky.rs`](../../../crates/uo-world/src/sky.rs)<br>[`crates/uo-world/src/senses.rs`](../../../crates/uo-world/src/senses.rs) |
| **A3** | ○ Spec | Regeneração orgânica contínua em Rafdonia e andares 6+ (WitchMiasma, clareiras, ecologia) | [0009](../../rfcs/0009-terrain-cells-biomes.md) (Accepted), [0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) (Accepted) | [#205](https://github.com/ds-shard/dss/issues/205) |

<a id="buildings-bim"></a>

## Edificações BIM-Lite & Lugares

Crates donas: `uo-data`, `uo-protocol`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Compilador BIM-Lite (blueprints TOML → .dssbim, SVG e 8 guards) | [0065](../../rfcs/0065-parametric-bim-lite-buildings.md) (Accepted) | [`crates/uo-data/src/places/project.rs`](../../../crates/uo-data/src/places/project.rs)<br>[`data/places/blacksmith.toml`](../../../data/places/blacksmith.toml)<br>[`crates/uo-protocol/src/bim_structures.rs`](../../../crates/uo-protocol/src/bim_structures.rs) |
| **PT2** | ◐ Em voo | Linguagem unificada para prédios, andares e paisagem + portas e arcos inteiros | [0065](../../rfcs/0065-parametric-bim-lite-buildings.md) (Accepted), [0067](../../rfcs/0067-one-language-for-places.md) (Accepted) | [`crates/uo-world/src/structures.rs`](../../../crates/uo-world/src/structures.rs)<br>[`crates/uo-world/src/doors.rs`](../../../crates/uo-world/src/doors.rs)<br>[#523](https://github.com/ds-shard/dss/issues/523) |
| **A2** | ◐ Em voo | Colapso estrutural top-down, dano de explosão e edificações de cidade via data/places *(Ciclos 16–23 consolidados em #540/#542/#543; faltam acordar prédio por fogo em shard vivo (#568), bomba arremessável (#569), retirar chart/city.toml (#570) e benchmark de 20 fogos em metis (#571))* | [0067](../../rfcs/0067-one-language-for-places.md) (Accepted) | [#568](https://github.com/ds-shard/dss/issues/568)<br>[#569](https://github.com/ds-shard/dss/issues/569)<br>[#570](https://github.com/ds-shard/dss/issues/570)<br>[#571](https://github.com/ds-shard/dss/issues/571) |

<a id="movement-pathfinding"></a>

## Movimento, Física & Pathfinding

Crates donas: `uo-data`, `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Física de caminhada (rampas, escadas, headroom, diagonais), passos e A* básico | [0024](../../rfcs/0024-a-world-to-walk.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [`crates/uo-data/src/physics.rs`](../../../crates/uo-data/src/physics.rs)<br>[`crates/uo-data/src/path.rs`](../../../crates/uo-data/src/path.rs)<br>[`crates/uo-world/src/movement.rs`](../../../crates/uo-world/src/movement.rs) |
| **B3** | ◌ Papel | Movimento fino sub-tile, passos determinísticos e pilha de pathfinding (UOHD) | [0031](../../rfcs/0031-fine-movement-and-pathfinding.md) (Suggested) | [#489](https://github.com/ds-shard/dss/issues/489) |

<a id="senses-fov"></a>

## Sentidos, Silhuetas & Campo de Visão

Crates donas: `uo-data`, `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | LOS 3D, ruído, rastros/silhuetas básicas e projeção de visão | [0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) (Accepted) | [`crates/uo-data/src/los.rs`](../../../crates/uo-data/src/los.rs)<br>[`crates/uo-world/src/senses.rs`](../../../crates/uo-world/src/senses.rs)<br>[`crates/uo-world/src/noise.rs`](../../../crates/uo-world/src/noise.rs)<br>[`crates/uo-world/src/view.rs`](../../../crates/uo-world/src/view.rs) |
| **PT2** | ◐ Em voo | Sentidos autoritativos (R_max vs R_sharp), NoiseImpulse e debuffs sensoriais | [0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) (Accepted) | [#208](https://github.com/ds-shard/dss/issues/208)<br>[#430](https://github.com/ds-shard/dss/issues/430) |
| **PT2** | ◐ Em voo | Campo de visão direcional (só se vê para onde se olha) *(Servidor e cliente entregues; faltam medição entre paredes (#572) e perfil p99 em cidade (#621), visão de criaturas/mentes (#573), memória explorada (#575) e modificadores (#574))* | [0066](../../rfcs/0066-field-of-view.md) (Accepted) | [`crates/uo-world/src/field_of_view.rs`](../../../crates/uo-world/src/field_of_view.rs)<br>[#572](https://github.com/ds-shard/dss/issues/572)<br>[#573](https://github.com/ds-shard/dss/issues/573)<br>[#574](https://github.com/ds-shard/dss/issues/574)<br>[#575](https://github.com/ds-shard/dss/issues/575)<br>[#621](https://github.com/ds-shard/dss/issues/621) |

