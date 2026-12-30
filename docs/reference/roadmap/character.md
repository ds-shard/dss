# Personagem & Progressão

> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml).

<a id="attributes-pillars"></a>

## Atributos & Subatributos

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Stats clássicos (STR/DEX/INT), vitals, status bar e ganhos por uso | [0015](../../rfcs/0015-skills.md) (Accepted), [0016](../../rfcs/0016-names-paperdolls-status.md) (Accepted) | [`crates/uo-world/src/status.rs`](../../../crates/uo-world/src/status.rs)<br>[`crates/uo-world/src/gains.rs`](../../../crates/uo-world/src/gains.rs) |
| **A1** | ◌ Papel | Três pilares (Physical/Mental/Supernatural), subatributos com coeficientes e valores negativos | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0058](../../rfcs/0058-three-pillar-stats-substats-and-countdown.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#599](https://github.com/ds-shard/dss/issues/599) |

<a id="races-growth"></a>

## Raças & Crescimento Divergente

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Base de personagem e silhuetas/tamanhos corporais | [0013](../../rfcs/0013-character-creation.md) (Accepted), [0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) (Accepted) | [`crates/uo-world/src/body_scale.rs`](../../../crates/uo-world/src/body_scale.rs)<br>[`crates/uo-types/src/body_size.rs`](../../../crates/uo-types/src/body_size.rs) |
| **A1** | ◌ Papel | 6 raças de Rafdonia com sistemas próprios (Aura, Marcas, Feras, Floração, Bênção, Dragão) | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0060](../../rfcs/0060-six-races-and-divergent-growth-systems.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#601](https://github.com/ds-shard/dss/issues/601) |

<a id="essences-grades"></a>

## Essências & Grau de Explorador

Crates donas: `uo-ecsr`, `uo-world`, `uo-db`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Absorção, extração no Templo e persistência básica de essências | [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted), [0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) (Accepted) | [`crates/uo-world/src/essences.rs`](../../../crates/uo-world/src/essences.rs)<br>[`crates/uo-ecsr/src/world/essences.rs`](../../../crates/uo-ecsr/src/world/essences.rs)<br>[`crates/uo-db/src/mapping/essences.rs`](../../../crates/uo-db/src/mapping/essences.rs) |
| **A2** | ◌ Papel | Sistema pleno de essências (graus 9–0, cores, guardiões, senhores, síntese e grau de explorador) | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0059](../../rfcs/0059-essence-system-grades-colors-and-synthesis.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#600](https://github.com/ds-shard/dss/issues/600) |

<a id="skills-catalog"></a>

## Catálogo de Skills (262)

Crates donas: `uo-types`, `uo-protocol`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Janela de skills, locks, ganhos e catálogo declarativo de 262 skills em data/skills.toml | [0015](../../rfcs/0015-skills.md) (Accepted), [0046](../../rfcs/0046-original-skills-catalog.md) (Accepted) | [`data/skills.toml`](../../../data/skills.toml)<br>[`crates/uo-world/src/skills_catalog.rs`](../../../crates/uo-world/src/skills_catalog.rs)<br>[`crates/uo-world/src/skills_ext.rs`](../../../crates/uo-world/src/skills_ext.rs) |
| **PT3** | ○ Spec | Primeira onda de skills não-legado (antidotos_miasma e adjacentes) | [0046](../../rfcs/0046-original-skills-catalog.md) (Accepted) | [#466](https://github.com/ds-shard/dss/issues/466) |

<a id="magic-abilities"></a>

## Magia, Tradições & Ativas

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Ativas de essência e conjuração de criaturas sobre a base de habilidades | [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [`crates/uo-world/src/creature_casts.rs`](../../../crates/uo-world/src/creature_casts.rs)<br>[`crates/uo-world/src/feats.rs`](../../../crates/uo-world/src/feats.rs) |
| **A2** | ◌ Papel | Feitiços como perícias, tradições mágicas e magia de distorção | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0061](../../rfcs/0061-magic-traditions-professions-and-ability-layer.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#602](https://github.com/ds-shard/dss/issues/602) |

