# Roadmap & Maturidade do Shard

> Página gerada por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml); nunca a edite à mão. No manifesto, o estado das fatias ligadas a issues e a contagem de issues vêm do GitHub, por `cargo xtask roadmap sync`. O resto é escrito à mão: títulos, notas, RFCs, quais issues cada fatia liga, e o estado das fatias sem issue ou cujas issues ainda não começaram ([RFC-0056](../../rfcs/0056-documentation-that-writes-itself.md) §8).

**Legenda:** `●` Pronto na `main` · `◐` Em voo · `○` Especificado (RFC) · `◌` Só no papel · `·` Ideia

## Resumo por estágio

| Estágio | Objetivo | ● Pronto | ◐ Em voo | ○ Spec | ◌ Papel | · Ideia | Total | % Pronto | Issues concluídas |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Playtest 1** (PT1) | Vertical slice jogável em Rafdonia + andares 1 e 2 do Labirinto | 30 | 0 | 0 | 0 | 0 | 30 | 100% | — |
| **Playtest 2** (PT2) | Polimento jogável: UX, inventário, BIM na cidade, combate e visão | 1 | 9 | 7 | 0 | 0 | 17 | 5% | 2/24 |
| **Playtest 3** (PT3) | Dados fora do binário (RFC-0055), mundo declarativo e 1ª onda de skills | 0 | 3 | 1 | 0 | 1 | 5 | 0% | 1/20 |
| **Alpha 1** (A1) | Cânone D&S base: 3 pilares, 6 raças, 6 patamares materiais e 4ª queda | 0 | 0 | 0 | 6 | 0 | 6 | 0% | 0/3 |
| **Alpha 2** (A2) | Cânone D&S progressão: essências graus 9–0, magia/tradições e profissões | 0 | 1 | 1 | 3 | 0 | 5 | 0% | 1/7 |
| **Alpha 3** (A3) | Labirinto expandido: andares 3–10 + B1, fendas, peças ocultas e conquistas | 0 | 0 | 2 | 3 | 0 | 5 | 0% | 0/3 |
| **Beta 1** (B1) | Rafdonia viva: 14 distritos, economia graduada, facções, nobreza e política | 0 | 0 | 0 | 2 | 0 | 2 | 0% | 0/3 |
| **Beta 2** (B2) | Mentes e emergência: uo-mind em escala, cronista, fofoca e coletivos | 0 | 1 | 2 | 0 | 0 | 3 | 0% | 0/3 |
| **Beta 3** (B3) | Escala e produção: 100+ jogadores, crash-sim, UOHD/anima-client e hardening | 0 | 1 | 2 | 1 | 1 | 5 | 0% | 0/6 |

**Issues concluídas** conta, uma vez cada, as issues ligadas às fatias do estágio, fora os épicos.

## Matriz Subsistema × Estágio

| Subsistema | PT1 | PT2 | PT3 | A1 | A2 | A3 | B1 | B2 | B3 |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| [**Núcleo, Rede & Cliente**](core.md) | | | | | | | | | |
| [Rede & Protocolo UO](core.md#network-protocol) | ● | ○2 | — | — | — | — | — | — | ○ |
| [Contas, Personagens & Sessões](core.md#accounts-sessions) | ● | ◐ | ◐ | — | — | — | — | — | · |
| [Cliente (dss-client) & UI do Servidor](core.md#client-ui) | ● | ◐2 | — | — | — | — | — | — | ○ |
| [**Mundo, Espaço & Edificações**](world.md) | | | | | | | | | |
| [Dados Declarativos do Mundo](world.md#world-data) | ● | — | ◐ | — | — | ○ | — | — | — |
| [Terreno, Biomas, Luz & Clima](world.md#terrain-climate) | ● | ◐ | — | — | — | ○ | — | — | — |
| [Edificações BIM-Lite & Lugares](world.md#buildings-bim) | ● | ◐ | — | — | ◐ | — | — | — | — |
| [Movimento, Física & Pathfinding](world.md#movement-pathfinding) | ● | — | — | — | — | — | — | — | ◌ |
| [Sentidos, Silhuetas & Campo de Visão](world.md#senses-fov) | ● | ◐2 | — | — | — | — | — | — | — |
| [**Corpo, Combate & Sobrevivência**](combat.md) | | | | | | | | | |
| [Combate Tátil & Verbos Físicos](combat.md#combat-tactile) | ● | ○ | — | — | — | — | — | — | — |
| [Morte, Quedas, Resgate & Templo](combat.md#death-falls) | ● | ◐ | — | ◌ | — | — | — | — | — |
| [Veneno, Condições, Cura & Sobrevivência](combat.md#status-effects) | ● | ○ | — | — | ○ | — | — | — | — |
| [**Personagem & Progressão**](character.md) | | | | | | | | | |
| [Atributos & Subatributos](character.md#attributes-pillars) | ● | — | — | ◌ | — | — | — | — | — |
| [Raças & Crescimento Divergente](character.md#races-growth) | ● | — | — | ◌ | — | — | — | — | — |
| [Essências & Grau de Explorador](character.md#essences-grades) | ● | — | — | — | ◌ | — | — | — | — |
| [Catálogo de Skills (262)](character.md#skills-catalog) | ● | — | ○ | — | — | — | — | — | — |
| [Magia, Tradições & Ativas](character.md#magic-abilities) | ● | — | — | — | ◌ | — | — | — | — |
| [**Itens, Crafting & Economia**](economy.md) | | | | | | | | | |
| [Itens, Containers & Equipamento](economy.md#items-containers) | ● | ◐ | — | ◌ | — | — | — | — | — |
| [Materiais, Química & Estímulos](economy.md#materials-chemistry) | ● | — | — | ◌ | — | — | — | — | — |
| [Coleta & Recursos do Labirinto](economy.md#gathering) | ● | — | · | — | — | — | — | — | — |
| [Crafting, Reparos & Profissões](economy.md#crafting-professions) | ● | ○ | — | — | ◌ | — | — | — | — |
| [Economia, Moeda, Banco & Trocas](economy.md#economy-trade) | ● | ○ | — | — | — | — | ◌ | — | — |
| [Doma, Pets, Montarias & Estábulos](economy.md#mounts-taming) | ● | — | — | ◌ | — | — | — | — | — |
| [**Labirinto, Mentes & Mundo Social**](labyrinth-social.md) | | | | | | | | | |
| [Criaturas, Spawns & Reflexos](labyrinth-social.md#creatures-spawns) | ● | — | — | — | — | ◌ | — | — | — |
| [Labirinto, Andares & Portais](labyrinth-social.md#labyrinth-floors) | ● | — | — | — | — | ◌ | — | — | — |
| [Fendas, Peças Ocultas & Conquistas](labyrinth-social.md#cracks-secrets) | ● | — | — | — | — | ◌ | — | — | — |
| [Mentes (AI), Broker & Cronista](labyrinth-social.md#minds-ai) | ● | — | — | — | — | — | — | ◐ ○ | — |
| [Social, Grupos, Fofoca & Política](labyrinth-social.md#social-polities) | ● | — | — | — | — | — | ◌ | ○ | — |
| [Notoriedade, Lei & Guardas](labyrinth-social.md#law-notoriety) | ● | ○ | — | — | — | — | — | — | — |
| [**Persistência, Qualidade & Operação**](ops.md) | | | | | | | | | |
| [Persistência, Op-Log & Replay](ops.md#persistence-oplog) | ● | — | — | — | — | — | — | — | ◐ |
| [Observabilidade, Perf, Docs & Governança](ops.md#observability-perf) | ● | ● | ◐ | — | — | — | — | — | — |

## Páginas por grupo

- [Núcleo, Rede & Cliente](core.md) (3 subsistemas)
- [Mundo, Espaço & Edificações](world.md) (5 subsistemas)
- [Corpo, Combate & Sobrevivência](combat.md) (3 subsistemas)
- [Personagem & Progressão](character.md) (5 subsistemas)
- [Itens, Crafting & Economia](economy.md) (6 subsistemas)
- [Labirinto, Mentes & Mundo Social](labyrinth-social.md) (6 subsistemas)
- [Persistência, Qualidade & Operação](ops.md) (2 subsistemas)

## RFCs não mapeadas

- [RFC-0068](../../rfcs/0068-the-carta-map-format.md) — A Carta: um Formato de Mapa que Guarda Relações, Não Imagens (pt-BR) (*Proposed*)
