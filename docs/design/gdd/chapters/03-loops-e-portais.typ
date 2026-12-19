#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Core Loops, Relógio Dual e Dois Portais

#epigraph[
  O tempo não é um pano de fundo estético: é o recurso que separa os pioneiros do
  Portal Azul dos caçadores tardios do Portal Vermelho.
]

== Quatro Escalas Temporais Acopladas

Um sandbox duradouro precisa ligar *feedback imediato* (segundos) a *consequência
histórica* (semanas). Todo o ritmo de *notatree-uo* gira sobre um único relógio
determinístico de *`20 Hz`* (`50 ms` por tick; `1 min = 1.200 ticks`; `1 h = 72.000 ticks`).

#core-loops-diagram()

== Relógio Dual: Rafdonia vs. Labirinto (`RFC-0033 §2.1`)

O tempo corre de maneira assimétrica entre a superfície cívica e as profundezas —
amplificando o senso de urgência dentro do Labirinto sem acelerar artificialmente a vida
política e econômica da ilha:

#table(
  columns: (2.8cm, 3.6cm, 2.8cm, 1fr),
  table.header([Domínio], [Razão real → in-game], [Ticks / dia in-game], [Ciclo macro]),
  [*Rafdonia (Ilha)*], [`2 h reais = 1 dia in-game`], [`144.000`], [1 mês (30 d) = `60 h` (`2,5 d` reais) · 1 ano = `720 h` (*`30 d` reais*)],
  [*Labirinto*], [`18 min reais = 1 dia in-game`], [`21.600`], [Aceleração de *`6,67×`* sobre o tempo da superfície],
)

Essa proporção ancora o calendário fiscal e narrativo: em *30 dias reais* transcorre
*1 ano in-game* em Rafdonia (12 ciclos mensais completos), prazo no qual vence o
*imposto anual* dos residentes.

== Dois Portais Compartilhando a Mesma Instância (`§2.2`)

A assinatura dramática da `RFC-0033` é simples e poderosa: seja $x$ o tick em que o ciclo
começa na Praça Dimensional (`cycle_start_tick = x`). Tanto o *Portal Azul* quanto o
*Portal Vermelho* apontam para a *mesma faceta e instância do 1º andar* (Invariante 1).

#two-portals-clock-diagram()

#table(
  columns: (2.8cm, 1.9cm, 1.6cm, 3.0cm, 1fr),
  table.header([Marco], [Tempo], [Tick], [Evento], [Dinâmica emergente]),
  ..data.portal_schedule.rows.map(r => (
    [*#r.mark*],
    raw(r.rel_time),
    raw(r.rel_tick),
    r.event,
    r.dynamic,
  )).flatten(),
)

=== Regra de Descida e Memória do Portal

Todos os prazos de expulsão são ancorados no início do ciclo, iguais para todos, não
importa quando cada um desceu (`OQ-5`): *2º andar* até `x + 3h00`, *3º andar* até `x + 4h30`,
e *andares 4+* exigem zonas de acampamento seguro para *logout* entre sessões. Cada
travessia grava `CycleEntry { cycle_id, portal: Blue | Red, entered_tick }` — permitindo
ao `Chronicler` e às mentes distinguir pioneiros azuis de retardatários e predadores
vermelhos.

== Primeiros 15 Minutos em Rafdonia (FTUE)

Em vez de janelas longas de tutorial, o próprio espaço concêntrico da ilha guia os
primeiros passos do explorador recém-criado:

#ftue-timeline-diagram()

- *Despertar legível:* o jogador nasce na Praça Dimensional com mochila equipada e arma
  inicial ligada à melhor skill de combate, vendo de imediato a Casa de Câmbio, a Guilda,
  o Templo e os monumentos dos portais.
- *Risco gradual:* o anel silvestre introduz fauna domável, coleta e o primeiro encontro
  com o aviso cinza de *WitchMiasma*, antes da travessia pelo Portal Azul rumo ao 1º andar
  (onde a luz pessoal `0x4E` é restringida a `10 tiles`).

== Op-Log, Timeline DAG e Pedra-Fragmento (`RFC-0008`)

Na maior parte dos MMOs, o passado existe apenas na memória dos participantes. Aqui, o
*op-log* em SQLite WAL é fundamento de jogo:

- *Comandos* respondem *por quê* algo aconteceu (intenção e `CausalRecord` de IAs).
- *Fatos* respondem *o que* mudou no estado do mundo (base de recuperação e replay).
- *Retenção ≥ 7 dias:* toda a semana recente permanece reconstruível tick a tick; após
  esse horizonte, um checkpoint diário conserva a história longa sem explodir o disco.
- *Leitura forense em jogo:* a *Pedra-Fragmento* (`FragmentStone`) consome uma carga para
  consultar uma janela passada do op-log (`InspectFragmentStone`) em modo somente-leitura,
  transformando engenharia de auditoria em verbo narrativo.

#timeline-dag-diagram()

#editorial-note("Rewind como verbo diegético (decisão aberta OQ-11)", [
  A capacidade técnica de bifurcar linhas (`fork_branch_at`, `world_at_tick`,
  `uo-server --rewind-to`) já existe na fundação. Resta definir a *UX dentro do mundo*:
  quais rituais, artefatos ou rupturas do Espelho podem evocar uma dobra temporal, qual o
  seu custo e como os habitantes reconhecem uma linha bifurcada.
], color: lapis)

== Relógio Determinístico vs. Tempo de Parede

Uma fronteira inegociável protege a integridade da simulação: *a simulação nunca lê o
relógio de parede*. O tempo do mundo é exatamente `tick × 50 ms`. Atrasos pontuais sob
carga recuperam até `5 ticks` em rajada e registram qualquer salto como `TimeSkip`
auditável — garantindo que `Permadead`, economia, perícias da Pedra-Fragmento e
experimentos contrafactuais reproduzam sempre a mesma história.
