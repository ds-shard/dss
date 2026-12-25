#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Vertical Slice, Escopo e Roadmap

#epigraph[
  Um vertical slice não é uma demo bonita: é a menor fatia que prova, com jogadores
  reais, que o loop inteiro se sustenta — da Praça ao Labirinto e de volta.
]

== Fases de Execução (`RFC-0033 §8`)

#table(
  columns: (2.5cm, 1.6cm, 1fr),
  table.header([Fase], [Duração], [Entregas]),
  [*0 — Higiene e Flecs pleno*], [2 sem.], [Fatiar `uo-world/src/lib.rs` e `uo-ecsr/src/world.rs`; `CachedQueries`, observers do `SpatialGrid` e `PendingCommands` em `world.progress()`; sem regressão em `cargo xtask perf`.],
  [*1 — Rafdonia + 1º Andar*], [3–4 sem.], [Ilha `2400×2400` (núcleo murado \~`1200×1200`) com borda de miasma; ciclo de dois portais (Azul `x..x+10`, Vermelho `x+50..x+60`, expulsão `x+120`); 4 espécies + Deathfiend; `FirstKill`, `EssenceDrop`, `AbsorbedEssence`; `Downed` (3 cargas) + `Permadead`; skills contínuas, Casa de Câmbio, Ferreiro e Estalagem.],
  [*2 — Ecologia, Fendas, Forense*], [3–4 sem.], [Doma, montarias e crafting de patamares; 1ª Fenda (Cidadela Sangrenta) com Essência de Guardião; Pedra-Fragmento lendo o op-log; imposto anual via `Owes` + `ClaimRecord`.],
  [*3 — `uo-mind` e UI rica*], [contínuo], [Extrair `run_minds` para o worker Tokio `uo-mind`; três telas `ui_tree` (Essências, Portais/Leilão, Crônicas/Bestiário).],
)

== Critérios de Saída do Vertical Slice (Fase 1)

Seguindo a prática de *exit criteria* jogáveis, a Fase 1 só termina quando cada item
abaixo for verificável por teste automatizado, replay ou sessão real:

#table(
  columns: (0.7cm, 1fr, 2.7cm),
  table.header([\#], [Critério observável], [Como verificar]),
  [1], [Um personagem novo nasce na Praça Dimensional, compra suprimentos e entra pelo Portal Azul em menos de 15 minutos.], [Sessão FTUE + `WireClient`],
  [2], [Portais Azul e Vermelho projetam para a *mesma* instância do 1º andar e respeitam a expulsão em `x+120 min`.], [Teste de invariante 1],
  [3], [Primeira morte de cada espécie concede XP uma única vez por explorador (`FirstKill`).], [Teste `uo-ecsr`],
  [4], [Uma essência cai, é absorvida, ocupa vaga e sua ativa consome `SoulPower`.], [Teste `uo-world`],
  [5], [A 4ª queda aplica `Permadead`; o mesmo resultado se repete em `--replay-from 0`.], [Replay (invariante 4)],
  [6], [Pedras voltam a Rafdonia, são trocadas na Casa de Câmbio e gastas no Templo.], [Teste de ponta a ponta],
  [7], [Tick p99 dentro de 50 ms no cenário `shard` (100 bots + 1.000 criaturas).], [`cargo xtask perf`],
)

== Reclassificação das 15 Frentes (`RFC-0033 §7`)

A ordem puramente OSI de `docs/design/basic-uo-parity.md` cede lugar à ordem de valor
do Vertical Slice. A coluna de estado reflete a `main` no snapshot deste documento.

#{
  set table(inset: (x: 4.5pt, y: 2.4pt))
  show table.cell: set text(size: 7.4pt)
  table(
    columns: (0.6cm, 2.9cm, 1.75cm, 1.05cm, 2.3cm, 1fr),
    table.header([\#], [Frente], [Decisão], [Prio.], [Estado na `main`], [Papel no Vertical Slice]),
    ..data.parity_reclassified.rows.map(f => (
      align(center, [*#f.n*]),
      [*#f.name*],
      status-mark(f.decision),
      align(center, f.prio),
      text(fill: ink-soft, f.main_status),
      f.role,
    )).flatten(),
  )
}

== Fora do Escopo (Cortes Intencionais)

- *Felucca inteira* (29 M tiles) e as demais facetas OSI: substituídas por Rafdonia e
  pelos andares do Labirinto.
- *Os 8 círculos de magia OSI* e a *ressurreição em Ankh*: substituídos por Ativas de
  Essência e pela Bolsa de Segurança.
- Casas e barcos clássicos, guildas legadas, propriedades de item *Age of Shadows*,
  *special moves* e murais de recados — tudo o que apenas emula um sistema OSI já coberto
  pela ontologia ECSR ou pela UI rica. Tooltips e menus de contexto existem, com as
  palavras do próprio shard (RFC-0010 §3).

== Horizontes Além do Slice

- *Andares 2–5:* andares abertos (2º/5º) com montarias, zonas de acampamento seguro e
  regra de descida ancorada no ciclo (OQ-5).
- *Andares 6+:* tempo contínuo; marcas, cicatrizes e estruturas persistem entre ciclos e
  viram território disputado por coletivos.
- *Sociedade viva:* promoção/demoção de entidades e emergência de instituições (OQ-8);
  crises de miasma em escala real.
- *Tempo profundo:* rewind e bifurcação como verbos diegéticos; Mundo Espelho jogável.
- *Cliente Rust:* *notatree-client* (`wgpu` + GPUI) reusando `uo-protocol`, com MCP headless.
