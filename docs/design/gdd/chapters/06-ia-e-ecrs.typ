#import "../theme.typ": *
#import "../components.typ": *

= IA em Camadas e Uso Pleno do Flecs v4

#epigraph[
  O tick de 50 ms é sagrado: o combate jamais espera uma rede neural, e o replay
  jamais pede permissão a um modelo de linguagem.
]

== Comportamento em Três Camadas (`RFC-0033 §5`)

A `RFC-0033` elimina qualquer sobreposição entre reflexos instantâneos e pensamento lento,
organizando todos os atores do mundo em três camadas bem delineadas sobre o barramento
único *`GameCommand → ObservationDigest`*:

#three-layers-mind-diagram()

- *Camada 0 — Reflexos e Combate (síncrona, `20 Hz`, `0 ms` de I/O):* permanece em
  `uo-world/src/combat.rs` e `creatures.rs`. Executa golpes, perseguição, recuo, skills
  defensivas e reação imediata a dano segundo a postura atual (`CombatStance`:
  `Aggressive`, `Defensive`, `Flee`, `Ambush`).
- *Camada 1 — Deliberação Tática e Social (assíncrona, `uo-mind` / Jev / ML):* um *worker*
  Tokio separado lê `ObservationDigest`s em canal limitado, respeita os tetos por tier da
  `RFC-0018` com degradação graciosa (`LLM → Jev → Rules`) e devolve
  `GameCommand::MindAct { based_on_tick, ... }` à `inbox`. Altera intenções, alianças,
  posturas, preços ou traições — nunca trava o tick.
- *Camada 2 — Macro-Estratégia e Crônicas (assíncrona, LLM / WAL sidecar):* mentes `Slow`
  (Coroa de Rafdonia, Guilda, Torre, Bioma de Miasma) e `Chronicler` acompanham o op-log
  em modo somente-leitura e propõem proclamações, impostos, estágios de crise, livros
  físicos e — conforme `RFC-0033 §5` — promoções, demoções e novas instituições.

== Despertar, Orçamento e Apofenia Legível (`RFC-0018`)

No snapshot `main` catalogado em `docs/systems-map.md`, o barramento já possui `51` tipos
de `GameCommand` e `10` tipos de `Fact` (estendidos pelos comandos da `RFC-0033`). Para
sustentar \~200 mentes ativas sem custo explosivo nem latência:

- *Despertar por eventos (nunca polling):* um `MindScheduler` puro lê os fatos do tick e
  coalesce sinais repetidos em uma única entrada limitada (no Experimento 0001: coalescência
  de `65,05×`, de `22.899` sinais para `352` despertares).
- *Validação temporal (`based_on_tick`):* respostas obsoletas (alvo morto ou fora de
  alcance) viram `StaleMindCommand`, registradas como recusa auditável.
- *`CausalRecord` obrigatório (B5):* todo comando de IA grava provedor, *release* fixada
  do modelo, pergunta, hash do digest e resumo ou distribuição calibrada. Nenhuma decisão
  nasce invisível: há sempre um signo no mundo e uma entrada rastreável no op-log.

#stat-row((
  ("Orçamento Jev Ilustrativo", "US$ 0,05/dia", "580 chamadas · ~1,2M tokens entrada"),
  ("Coalescência (Exp. 0001)", "65,05×", "22.899 sinais → 352 wakes"),
  ("Fila de Pico (Exp. 0001)", "99 / 1.104", "limitada ao nº de mentes"),
  ("Registros Inválidos", "0", "auditoria WAL ChroniclerSidecar"),
), color: lapis)

#text(size: 7.9pt, style: "italic", fill: muted)[
  Orçamento ilustrativo (`RFC-0018`): 20 mentes `Prominent` (×20 Jev/dia) + 180 `Notable`
  (×1 Jev/dia) com digest de \~2.000 tokens (preço Jev de US\$ 0,042/M entrada em
  2026-12-10; saída gratuita). Replans de LLM e crônicas representam o custo principal e
  recebem tetos próprios por janela.
]

== Cronistas e *Story Sifting*

O `Chronicler` jamais onera a thread de simulação: lê o op-log via sidecar SQLite WAL e
seleciona arcos emergentes dignos de virar livros, rumores e proclamações (`RecordChronicle`),
apoiando-se nas referências do vault de pesquisa do repositório (*Winnow*, agrupamento por
*NCD*, curvas relacionais *DTW* e visões derivadas estilo *Dune*).

== Uso Pleno do Flecs v4 sem Quebrar Determinismo (`RFC-0033 §4`)

A auditoria técnica incorporada à `RFC-0033` corrige dois débitos estruturais: o
subaproveitamento do runtime Flecs v4 e o crescimento de monólitos (`god-files`).

1. *Queries cacheadas (`CachedQueries`):* inicializadas uma única vez em `EcsrWorld::new()`
   para os caminhos quentes (`fighters`, `active_chemistry`, `terrain_marks`,
   `downed_mobiles`, `open_portals`, `collectives`, `minds`). Fica proibido criar
   `.query::<...>().build()` dentro de funções chamadas a cada tick.
2. *Observers apenas para índices efêmeros:* `OnSet` / `OnRemove` em `Position` e
   `(InFacet, Wildcard)` atualizam automaticamente o `SpatialGrid` e enfileiram wake-ups
   no `MindScheduler`. Observers *nunca* aplicam mutações de gameplay nem emitem fatos.
3. *Padrão Planner-in-ECS (`PendingCommands`):* sistemas em fases explícitas
   (`PreUpdate`, `OnUpdate`) varrem tabelas em cache (regeneração, decaimento, acordar de
   `Downed`, abertura/fechamento de `PortalGate`, expulsão de `FloorRule`, química) e
   gravam `GameCommand`s no singleton `PendingCommands`. Após `world.progress(dt_secs)`,
   `uo-world` drena a fila ordenada por `Serial` e aplica cada intenção via
   `apply_command` — unindo localidade de cache do Flecs e *replay* exato (`--replay-from 0`).
4. *Fatiamento dos monólitos (pré-requisito da Fase 0):*
   `uo-world/src/lib.rs` (`8.183` linhas) divide-se em `tick.rs`, `session.rs`,
   `packets_in.rs`, `packets_out.rs`, `labyrinth.rs` e `permadeath.rs`;
   `uo-ecsr/src/world.rs` (`5.920` linhas) divide-se em `queries.rs`, `spatial_ops.rs`,
   `social_ops.rs`, `combat_ops.rs`, `labyrinth_ops.rs` e `persistence.rs`.
