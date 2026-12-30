# Itens, Crafting & Economia

> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml).

<a id="items-containers"></a>

## Itens, Containers & Equipamento

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Itens no chão, stacks, peso, containers, arrastar/soltar e tooltips | [0021](../../rfcs/0021-items-on-the-ground.md) (Accepted), [0025](../../rfcs/0025-gold-stacks-weight-bank.md) (Accepted) | [`crates/uo-world/src/items.rs`](../../../crates/uo-world/src/items.rs)<br>[`crates/uo-world/src/containers.rs`](../../../crates/uo-world/src/containers.rs)<br>[`crates/uo-world/src/drag_drop.rs`](../../../crates/uo-world/src/drag_drop.rs)<br>[`crates/uo-world/src/weight.rs`](../../../crates/uo-world/src/weight.rs)<br>[`crates/uo-world/src/tooltips.rs`](../../../crates/uo-world/src/tooltips.rs) |
| **PT2** | ◐ Em voo | 'Pegar tudo' em corpo/container e troca automática ao equipar sobre outro item | [0021](../../rfcs/0021-items-on-the-ground.md) (Accepted) | [#477](https://github.com/ds-shard/dss/issues/477)<br>[#524](https://github.com/ds-shard/dss/issues/524) |
| **A1** | ◌ Papel | Itens Numerados, talismãs, bolsas espaciais e ressonância de conjuntos | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0062](../../rfcs/0062-six-material-tiers-numbers-items-and-resonance.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#603](https://github.com/ds-shard/dss/issues/603) |

<a id="materials-chemistry"></a>

## Materiais, Química & Estímulos

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Propriedades materiais, estados, estímulos químicos e ligas iniciais | [0006](../../rfcs/0006-design-pillars.md) (Accepted), [0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md) (Accepted) | [`crates/uo-ecsr/src/chemistry.rs`](../../../crates/uo-ecsr/src/chemistry.rs)<br>[`crates/uo-world/src/chemistry.rs`](../../../crates/uo-world/src/chemistry.rs)<br>[`crates/uo-world/src/metal_tiers.rs`](../../../crates/uo-world/src/metal_tiers.rs)<br>[`crates/uo-world/src/alloys.rs`](../../../crates/uo-world/src/alloys.rs) |
| **A1** | ◌ Papel | 6 patamares materiais completos (cânone D&S) e ItemLevel | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0062](../../rfcs/0062-six-material-tiers-numbers-items-and-resonance.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#603](https://github.com/ds-shard/dss/issues/603) |

<a id="gathering"></a>

## Coleta & Recursos do Labirinto

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Coleta, veios de minério por tier, fundição e recursos em corpos | [0028](../../rfcs/0028-gathering-and-crafting.md) (Accepted), [0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md) (Accepted) | [`crates/uo-world/src/harvest.rs`](../../../crates/uo-world/src/harvest.rs)<br>[`crates/uo-world/src/veins.rs`](../../../crates/uo-world/src/veins.rs)<br>[`crates/uo-world/src/lodes.rs`](../../../crates/uo-world/src/lodes.rs)<br>[`crates/uo-world/src/smelting.rs`](../../../crates/uo-world/src/smelting.rs) |
| **PT3** | · Ideia | Catálogos declarativos de coleta e regeneração de recursos por andar | [0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md) (Accepted), [0055](../../rfcs/0055-world-data-out-of-the-binary.md) (Accepted) | [#617](https://github.com/ds-shard/dss/issues/617) |

<a id="crafting-professions"></a>

## Crafting, Reparos & Profissões

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Ferraria, alquimia, reparos no ferreiro e receitas iniciais | [0028](../../rfcs/0028-gathering-and-crafting.md) (Accepted), [0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) (Accepted) | [`crates/uo-world/src/crafting.rs`](../../../crates/uo-world/src/crafting.rs)<br>[`crates/uo-world/src/blacksmithy.rs`](../../../crates/uo-world/src/blacksmithy.rs)<br>[`crates/uo-world/src/alchemy.rs`](../../../crates/uo-world/src/alchemy.rs)<br>[`crates/uo-world/src/repairs.rs`](../../../crates/uo-world/src/repairs.rs) |
| **PT2** | ○ Spec | Janelas de crafting com listas, abas e busca | [0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) (Accepted), [0028](../../rfcs/0028-gathering-and-crafting.md) (Accepted) | [#479](https://github.com/ds-shard/dss/issues/479) |
| **A2** | ◌ Papel | Profissões de criação e especialização econômica | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0061](../../rfcs/0061-magic-traditions-professions-and-ability-layer.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#602](https://github.com/ds-shard/dss/issues/602) |

<a id="economy-trade"></a>

## Economia, Moeda, Banco & Trocas

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Pedras Mágicas/ouro, banco, vendedores, troca segura, câmbio e impostos | [0025](../../rfcs/0025-gold-stacks-weight-bank.md) (Accepted), [0026](../../rfcs/0026-people-and-vendors.md) (Accepted), [0030](../../rfcs/0030-secure-trade-and-parties.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [`crates/uo-world/src/bank.rs`](../../../crates/uo-world/src/bank.rs)<br>[`crates/uo-world/src/vendors.rs`](../../../crates/uo-world/src/vendors.rs)<br>[`crates/uo-world/src/trade.rs`](../../../crates/uo-world/src/trade.rs)<br>[`crates/uo-world/src/exchange.rs`](../../../crates/uo-world/src/exchange.rs)<br>[`crates/uo-world/src/taxes.rs`](../../../crates/uo-world/src/taxes.rs) |
| **PT2** | ○ Spec | Leilão de saque do grupo com janela ui_tree e contagem regressiva | [0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) (Accepted), [0030](../../rfcs/0030-secure-trade-and-parties.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [#468](https://github.com/ds-shard/dss/issues/468) |
| **B1** | ◌ Papel | Economia de pedras graduadas nos 14 distritos de Rafdonia | [0057](../../rfcs/0057-dungeon-and-stone-canon-roadmap.md) (Suggested), [0064](../../rfcs/0064-raphdonia-districts-economy-and-polities.md) (Suggested) | [#598](https://github.com/ds-shard/dss/issues/598)<br>[#605](https://github.com/ds-shard/dss/issues/605) |

<a id="mounts-taming"></a>

## Doma, Pets, Montarias & Estábulos

Crates donas: `uo-ecsr`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Doma, pets, montarias, estábulos e carga básica | [0032](../../rfcs/0032-taming-pets-and-mounts.md) (Accepted) | [`crates/uo-world/src/taming.rs`](../../../crates/uo-world/src/taming.rs)<br>[`crates/uo-world/src/pets.rs`](../../../crates/uo-world/src/pets.rs)<br>[`crates/uo-world/src/mounts.rs`](../../../crates/uo-world/src/mounts.rs)<br>[`crates/uo-world/src/stables.rs`](../../../crates/uo-world/src/stables.rs) |
| **A1** | ◌ Papel | Contrato de Fera Espiritual separado da doma comum (Homens-Fera) | [0060](../../rfcs/0060-six-races-and-divergent-growth-systems.md) (Suggested) | [#601](https://github.com/ds-shard/dss/issues/601) |

