#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Telemetria, Evidência e Riscos

#epigraph[
  Opinião abre a discussão; o op-log fecha. Cada ciclo do Labirinto é também um
  experimento que se pode reproduzir tick a tick.
]

Em vez de depender só de testes manuais, o *notatree-uo* adota *playtesting
determinístico por simulação* (no espírito do *Deterministic Simulation Testing* do
FoundationDB) e mede performance de três lados (`RFC-0022`).

== Pipeline de Performance em Três Pontos de Vista (`RFC-0022`)

`cargo xtask perf --base <rev> --head <rev>` sobe dois servidores reais em *release*,
alterna execuções e mede sem contaminar a simulação:

#table(
  columns: (2.8cm, 1fr, 1.15fr),
  table.header([Ponto de vista], [O que mede], [Por que importa ao design]),
  [*SO (`/proc/<pid>`)*], [RSS, CPU total e da thread `uo-world-loop`, threads e bytes em disco.], [Custo de hospedagem previsível para 100 jogadores.],
  [*Clientes (`uo-bench`)*], [Round-trip de movimento (`0x02→0x22`), ping (`0x73`), fala (`0xAD→0xAE`), logins e recusas.], [A *sensação real* de resposta sob multidão — crítica na abertura dos portais.],
  [*Shard (`ShardMetrics`)*], [Histograma de tick, tempo por fase, ticks atrasados, op-log e tabelas Flecs.], [Impede que mecânicas novas quebrem o orçamento de 50 ms.],
)

Cenários: `smoke` (5 bots), `town` (50 bots + 60 criaturas — pior caso de broadcast,
análogo à Praça na abertura do Portal Azul), `items` (100 itens no chão) e `shard`
(100 bots + 1.000 criaturas em 10 rebanhos).

== Telemetria de Design do Vertical Slice

Todas as métricas abaixo são *derivadas do op-log* (nenhum contador novo no tick) e
servem para calibrar as perguntas abertas. Os alvos são hipóteses iniciais.

#table(
  columns: (3.2cm, 1fr, 2.5cm),
  table.header([Métrica], [Pergunta de design], [Alvo inicial]),
  [*Razão Azul : Vermelho*], [O Portal Vermelho é uma aposta atraente ou só um consolo?], [Entre 3 : 1 e 1 : 1],
  [*Quedas por expedição*], [As 3 cargas criam tensão sem frustrar?], [Mediana 1, cauda até 3],
  [*Taxa de Permadead*], [A morte definitiva é rara o bastante para virar história?], [< 5% das expedições],
  [*`ExecuteDowned` por ciclo*], [O PvP sobre caídos virou griefing dominante? (R-09)], [Monitorar tendência],
  [*Emissão ÷ dreno de pedras*], [A economia infla ou estagna? (R-06)], [\~1 após o 1º imposto],
  [*Essências por nível*], [A curva `P(n) = p0·(1 + n/K)` recompensa sem saturar? (OQ-6)], [Calibrar na Fase 1],
  [*Tempo até o 1º portal*], [O FTUE leva o jogador ao Labirinto rápido?], [< 15 min],
)

== Evidência Histórica: Experimento 0001

O Experimento 0001 (`docs/experiments/0001-sociotechnical-assemblages.md`), anterior a
Rafdonia, validou em conjunto relações densas, mentes e cronista, provas físicas,
química material e Mundo Espelho com *zero divergência de replay* em *23 linhas do tempo*.

#table(
  columns: (2.4fr, 0.9fr, 0.75fr, 0.75fr, 1.25fr, 1.3fr, 0.6fr),
  table.header([Linha (fork no tick 1)], [Crédito], [Coesão], [Riqueza], [Marcas], [Espírito], [Livros]),
  ..data.experiment_0001.rows.map(r => (
    [*#r.branch*],
    r.claims,
    r.cohesion,
    r.wealth,
    r.marks,
    r.spirit,
    align(center, r.books),
  )).flatten(),
)

#resilience-bars-diagram()

#stat-row((
  ("Tabelas Flecs", "437", "limite < 600 (DontFragment)"),
  ("Entidades", "1.137", "crise de miasma em escala"),
  ("Elenco Prominent", "3", "homeostase 3–4 preservada"),
  ("Divergência de Replay", "0", "23 linhas auditadas"),
), color: lapis)

#text(size: 7.6pt, style: "italic", fill: muted)[
  As latências do Experimento 0001 foram medidas em build *debug*; não devem ser lidas
  como orçamento de produção.
]

== Métricas de Emergência (Além do Desempenho)

Para saber se o jogo é *interessante* — não apenas rápido — a avaliação apoia-se no
vault de pesquisa (`docs/research/index.md`):

- *Emergência causal:* os agregados de um coletivo predizem seu futuro melhor do que a
  soma das partes?
- *Completude narrativa:* quantos arcos detectados pelo *story sifting* chegam a um
  desfecho legível e raro o bastante para virar livro?
- *Amplitude de sobrevivência:* agentes de teste usam vários sistemas (luta, coleta,
  doma, comércio) ou otimizam um único exploit?

== Registro de Riscos

#table(
  columns: (1.0cm, 3.0cm, 1.5cm, 1fr),
  table.header([ID], [Risco], [Nível], [Mitigação]),
  ..data.risks.rows.map(r => (
    raw(r.id),
    [*#r.risk*],
    risk-mark(r.level),
    r.mitigation,
  )).flatten(),
)
