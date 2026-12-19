#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Cliente, UX e Superfície de Agentes

#epigraph[
  O protocolo de 1997 é um ótimo ponto de partida e uma péssima prisão: o servidor
  projeta o mundo; cada cliente mostra o quanto consegue.
]

== Estratégia Dual-Track: Dois Clientes, Um Protocolo

#dual-ui-diagram()

O servidor nunca precisa saber qual trilha de cliente está conectada: lê apenas o
*bitset de capacidades* negociado após o login (`0x91`) via `0xBF` subcomando `0x4E54`
(`RFC-0017 §3`). Clientes clássicos permanecem 100% jogáveis com limites seguros.

#table(
  columns: (1.2cm, 3.0cm, 1fr),
  table.header([Bit], [Capacidade], [O que destrava no Vertical Slice]),
  ..data.capabilities.rows.map(c => (
    align(center, [*#c.bit*]),
    raw(c.name),
    c.meaning,
  )).flatten(),
)

#text(size: 7.6pt, style: "italic", fill: muted)[
  O bit `8` (`fine_move`, movimento sub-tile *uohd*) é apenas sugerido em estudo e não faz
  parte do contrato aceito (OQ-12).
]

== Sinais Diegéticos do Vertical Slice

Todo estado novo da `RFC-0033` precisa ser *legível sem tutorial*. A regra é: primeiro
um sinal no mundo, depois (se houver capacidade) um painel rico. A tabela é uma
*proposta de UX* deste documento, não um contrato da RFC: cada linha vira decisão no
PR que implementar o estado.

#table(
  columns: (2.9cm, 1.35fr, 1.15fr),
  table.header([Estado de jogo], [Projeção no cliente clássico], [Projeção rica (`ui_tree`)]),
  [*Perímetro Cinza*], [Filtro de dessaturação/morte + luz reduzida (`0x4E`) ao cruzar `MIASMA_GREY_THRESHOLD`.], [LUT própria do *notatree-cuo* e medidor de exposição.],
  [*Portais Azul/Vermelho*], [Moongate colorido na Praça; anúncios de arauto e sinos a cada marco do ciclo.], [Cronômetro dos Portais com contagem até a expulsão.],
  [*Downed* (45 s)], [Corpo caído com barra de vida cinza; fala de sistema com segundos restantes.], [Indicador de cargas restantes (3 → 0) na barra de status.],
  [*Permadead*], [Mensagem solene e corpo permanente; personagem some da lista de seleção.], [Página de crônica do personagem no Bestiário da conta.],
  [*Essências*], [Ativas por *target cursor* e efeitos `0x70`/`0xC0` (infraestrutura de magia).], [Folha de Essências / Subatributos e progresso de doma.],
  [*Labirinto sem lei*], [Aviso ao cruzar o portal: "Aqui os guardas não ouvem".], [Ícone de faceta sem vigilância.],
)

== Dois Tiers de Interface (`RFC-0010`)

- *Tier Clássico (compatibilidade universal):* gumps de container, paperdoll, status,
  skills, compra/venda e craft. Custo de entrada mínimo para quem já domina UO.
- *Tier Rico (orientado pelo servidor):* árvore declarativa `ui_tree` para o que gumps não
  comportam: as *três telas prioritárias da Fase 3* — (1) Folha de Essências e
  Subatributos, (2) Cronômetro dos Portais e Leilão de Party, (3) Crônicas e Bestiário —
  além de inspeção de `CausalRecord` e gestão de coletivos e contratos.

== Limites Expandidos em Perspectiva

#table(
  columns: (3.0cm, 2.2cm, 2.5cm, 1fr),
  table.header([Limite], [Vanilla], [Alvo do shard], [Observação]),
  [Skills], [58], [Até 255], [`Essence Taming` e `Harvesting` exigem `skills_ext`.],
  [Alcance de visão], [18 tiles], [24–32 tiles], [Par sempre usa `min(range_a, range_b)`; Labirinto limitado a luz de 10 tiles.],
  [Facetas], [6 tamanhos fixos], [Declarados], [Rafdonia e andares via `0x10` (`map_defs`).],
  [Slots de personagem], [5 (até 7)], [Declarados (>7)], [Relevante com Permadead: novos exploradores na mesma conta.],
  [Nomes], [30 B Latin-1], [Unicode], [Atrás de `unicode_names`.],
)

== Headless, CLI e MCP (Pilar B6)

- *Testes e carga sem janela:* a biblioteca `WireClient` (`uo-smoke` e `uo-bench`)
  reproduz sessões completas — inclusive, na Fase 1, a travessia dos portais.
- *Agentes externos como cidadãos:* o contrato Observation/Action via NDJSON e MCP
  permite que LLMs ou scripts joguem pelos mesmos limites e visibilidade de um humano —
  e morram de verdade na 4ª queda.
