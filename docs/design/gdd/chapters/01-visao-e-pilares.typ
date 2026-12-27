#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Visão Executiva, Pilares e Experiência

#epigraph[
  O servidor não busca emular uma cidade congelada em 1997. Ele projeta um mundo insular
  que respira — onde cada moeda pesa na bolsa, cada portal carrega uma aposta temporal
  e cada morte definitiva entra na memória de um livro que pode ser queimado.
]

== Ficha Rápida

O *dss* é um MMORPG sandbox sistêmico em Rust e Flecs v4 cuja direção de jogo
foi selada pela *RFC-0033* (*Vertical Slice — Ilha de Rafdonia, Labirinto de Dois Portais
e ECRS Pleno*, *Accepted*, 2026-12-18). A experiência combina três forças raras em um
mesmo universo: a compactação dramática do atol de *Rafdonia*, o ciclo de expedições e
*essências* inspirado em *Dungeon and Stone*, e o tato contínuo do *Ultima Online*
clássico — skills por uso, montarias, doma e ofícios manuais — tudo governado por uma
ontologia plana sem árvores de classes.

#grid(
  columns: (1fr, 1fr),
  gutter: 18pt,
  editorial-note("Fantasia Central", [
    Partir de uma ilha murada cercada por um anel cinza de miasma, cruzar um dos dois
    portais para o mesmo andar do Labirinto, voltar carregado de Pedras Mágicas e
    essências — ou ficar para trás na quarta queda e virar página de crônica.
  ], color: lapis),
  editorial-note("Declaração de Diferenciação", [
    Em vez de *quests* estáticas ou um Felucca vasto demais (`29 M` tiles), *dss*
    concentra jogadores, guildas, crises e IAs calibradas em *Rafdonia* (`2400×2400`),
    com química material multiplicativa, isolamento epistêmico e *op-log* forense.
  ], color: brass),
)

#table(
  columns: (3.3cm, 1fr),
  table.header([Dimensão], [Definição]),
  [Gênero], [Sandbox MMORPG sistêmico com expedições de ciclo mensal, progressão horizontal e narrativa emergente],
  [Direção normativa], [`RFC-0033` (Accepted, 2026-12-18) — Rafdonia, Dois Portais, Essências e Bolsa de Segurança (`3` cargas)],
  [Referência tátil], [Ultima Online clássico (skills contínuas por uso, combate pré-AOS, montarias, doma e crafting)],
  [Público-alvo], [Jogadores de sandbox, *roleplay* e alto risco (UO, Dwarf Fortress, Caves of Qud), criadores de shards e pesquisadores de agentes],
  [Escala alvo], [\~100 jogadores simultâneos e \~1.100 móbiles ativos (\~200 mentes com modelos de decisão em paralelo)],
  [Plataforma / Cliente], [*dss-client* (Godot) hoje; cliente Rust + `wgpu` + GPUI no longo prazo; CLI/MCP nativo],
  [Estado em 2026-12-18], [Fundação UO jogável na `main@2168c1f` + Experimento 0001 validado; adaptação para Rafdonia estruturada nas Fases 0–3 da RFC-0033],
)

== Referências de Inspiração

Estas obras orientam sensação, risco e sistemas do *dss*; não são decisões de escopo nem conteúdo a copiar.

#table(
  columns: (4.2cm, 1fr),
  table.header([Obra], [O que dialoga com o *dss*]),
  ..data.inspirations.rows.map(i => (
    [*#i.name*],
    i.role,
  )).flatten(),
)

== Arquétipos de Jogador Atendidos

Para preservar identidade clara (combinando *Bartle* e *Quantic Foundry*), o desenho
privilegia quatro motivações complementares:

#grid(
  columns: (1fr, 1fr),
  gutter: 16pt,
  pillar-entry("I", "Explorador de Fronteiras", [
    Busca a primeira morte de cada espécie (`FirstKill`), testa combinações materiais
    contra o miasma, investiga o Mundo Espelho e mapeia andares antes da expulsão.
  ], color: lapis),
  pillar-entry("II", "Artífice & Roleplayer", [
    Atua em coletivos mistos (jogadores e NPCs sob as mesmas regras), doma bestas de
    carga, forja patamares de metal, escreve contratos, audita selos e paga impostos.
  ], color: brass),
  pillar-entry("III", "Aventureiro de Alto Risco", [
    Calcula o risco entre entrar no Portal Azul ou apostar no Vermelho tardio; gerencia
    as três cargas de desmaio (`Downed`), saques, emboscadas e duelos de party.
  ], color: cinnabar),
  pillar-entry("IV", "Arquiteto de Agentes", [
    Autora dados declarativos, acompanha cadeias causais em sidecar WAL somente-leitura
    e conecta agentes externos pelo mesmo barramento CLI/MCP dos humanos.
  ], color: miasma),
)

== Pilares de Design

Em uma monografia viva, pilares não são ornamentos: funcionam como *filtros de decisão*.
Quando uma proposta futura conflitar com qualquer pilar da `RFC-0006`, o pilar prevalece.

=== Pilares de Simulação (o que o jogador sente)

#grid(
  columns: (1fr, 1fr),
  gutter: 16pt,
  ..data.pillars_simulation.items.map(p => pillar-entry(p.id, p.name, p.summary, color: lapis, ref: p.ref)),
)

=== Pilares de Engenharia (o que torna o mundo sustentável)

#stack(
  spacing: 10pt,
  grid(
    columns: (1fr, 1fr, 1fr),
    gutter: 14pt,
    ..data.pillars_engineering.items.slice(0, 3).map(p => pillar-entry(p.id, p.name, p.summary, color: brass)),
  ),
  grid(
    columns: (1fr, 1fr),
    gutter: 14pt,
    ..data.pillars_engineering.items.slice(3, 5).map(p => pillar-entry(p.id, p.name, p.summary, color: brass)),
  ),
)

== Tensões de Design e Arbitragem

Projetos ambiciosos convivem com tensões produtivas entre objetivos legítimos. A tabela
abaixo explicita como o servidor resolve cada choque sem perder coerência:

#table(
  columns: (1.05fr, 1.6fr),
  table.header([Tensão], [Critério de arbitragem]),
  ..data.design_tensions.items.map(t => (
    [*#t.tension*],
    t.arbitration,
  )).flatten(),
)

== Anti-Pilares (cortes deliberados)

Definir com serenidade o que fica de fora protege o ritmo de desenvolvimento e a pureza
da fantasia de Rafdonia:

#table(
  columns: (1fr, 1.45fr),
  table.header([Recusamos], [Adotamos em seu lugar]),
  ..data.anti_pillars.items.map(a => (
    [#text(fill: cinnabar, weight: "bold", [×])#h(5pt)#a.no],
    a.instead,
  )).flatten(),
)

== Mapa MDA (Mecânica → Dinâmica → Estética)

Seguindo o modelo *MDA* (Hunicke, LeBlanc e Zubek), cada estrutura técnica se justifica
pela dinâmica social e pela resposta emocional (*estética*) que desperta no jogador:

#table(
  columns: (1.2fr, 1.35fr, 0.9fr),
  table.header([Mecânica], [Dinâmica emergente], [Estética]),
  ..data.mda.rows.map(r => (
    [*#r.mechanic*],
    r.dynamic,
    text(fill: lapis, style: "italic", r.aesthetic),
  )).flatten(),
)

#editorial-note("Regra de ouro em revisões de design", [
  Toda mecânica nova deve responder com concisão a três perguntas: *(1)* qual estética MDA
  ela fortalece? *(2)* qual pilar (A1–B6) e qual seção da `RFC-0033` a sustentam? *(3)* ela
  reutiliza entidades, relações e propriedades materiais existentes em vez de criar uma
  hierarquia de classes ou flag global?
], color: brass)
