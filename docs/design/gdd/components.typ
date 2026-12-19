// =============================================================================
// components.typ — Componentes de monografia & 12 pranchas vetoriais nativas
// 100% Typst 0.15 (zero dependências externas · compila offline · <= 14.6cm).
// =============================================================================

#import "theme.typ": *

// Helper: ponto centralizado em (x, y)
#let dot(x, y, r, ..args) = place(dx: x - r, dy: y - r, circle(radius: r, ..args))

// Epígrafe de capítulo
#let epigraph(body, attr: none) = block(
  width: 88%,
  breakable: false,
  inset: (left: 12pt, right: 0pt, top: 1pt, bottom: 1pt),
  stroke: (left: 1.0pt + brass),
  above: 0.2em,
  below: 1.45em,
  {
    set par(justify: false, leading: 0.68em)
    text(font: font-body, style: "italic", size: 9.8pt, fill: ink-soft, body)
    if attr != none [
      #v(3pt)
      #text(font: font-ui, size: 7.0pt, tracking: 0.1em, fill: muted, upper[— #attr])
    ]
  },
)

// Nota editorial marginal (sem caixa arredondada pesada)
#let editorial-note(rubric, body, color: brass, wash-bg: true) = block(
  width: 100%,
  breakable: false,
  fill: if wash-bg { wash } else { none },
  stroke: (left: 1.5pt + color),
  inset: (left: 14pt, right: 12pt, top: 8.5pt, bottom: 8.5pt),
  above: 1.05em,
  below: 1.2em,
  {
    set par(justify: false, leading: 0.6em)
    text(font: font-ui, size: 6.9pt, weight: "semibold", tracking: 0.14em, fill: color, upper(rubric))
    v(3pt)
    text(font: font-body, size: 9.0pt, fill: ink, body)
  },
)

// Marcadores editoriais discretos (ponto + rótulo — sem pílulas SaaS)
#let status-mark(label) = {
  let s = lower(label)
  let glyph = if s.contains("cortar") {
    text(fill: cinnabar, weight: "bold", size: 8.5pt, [×])
  } else if s.contains("manter") or s.contains("entregue") or s.contains("decidid") {
    box(width: 4.6pt, height: 4.6pt, radius: 50%, fill: moss, baseline: 0.3pt)
  } else if s.contains("adaptar") or s.contains("parcial") or s.contains("progresso") {
    box(width: 4.6pt, height: 4.6pt, radius: 50%, fill: lapis, baseline: 0.3pt)
  } else if s.contains("substituir") or s.contains("andamento") {
    box(width: 4.6pt, height: 4.6pt, radius: 50%, fill: brass, baseline: 0.3pt)
  } else {
    box(width: 4.6pt, height: 4.6pt, radius: 50%, fill: none, stroke: 0.75pt + muted, baseline: 0.3pt)
  }
  let col = if s.contains("cortar") { cinnabar } else if s.contains("manter") or s.contains("entregue") or s.contains("decidid") { moss } else if s.contains("adaptar") or s.contains("parcial") { lapis } else if s.contains("substituir") or s.contains("andamento") { brass } else { ink-soft }
  box(inset: 0pt)[#glyph#h(4pt)#text(font: font-ui, size: 7.45pt, weight: "semibold", fill: col, label)]
}

#let risk-mark(level) = {
  let l = lower(level)
  let col = if l == "alto" { cinnabar } else if l == "médio" { brass } else { moss }
  box(inset: 0pt)[
    #box(width: 4.6pt, height: 4.6pt, radius: 50%, fill: col, baseline: 0.3pt)
    #h(4pt)
    #text(font: font-ui, size: 7.4pt, weight: "semibold", fill: col, level)
  ]
}

// Verbete tipográfico de pilar (sem borda de cartão)
#let pillar-entry(id, name, summary, color: lapis, ref: none) = block(
  width: 100%,
  breakable: false,
  stroke: (top: 0.75pt + color.transparentize(35%)),
  inset: (top: 6pt, bottom: 3pt, x: 0pt),
  {
    set par(justify: false, leading: 0.56em)
    text(font: font-ui, size: 7.2pt, weight: "semibold", tracking: 0.14em, fill: color, id)
    h(6pt)
    text(font: font-body, size: 9.6pt, weight: "bold", fill: ink, name)
    v(3pt)
    text(font: font-body, size: 8.6pt, fill: ink-soft, summary)
    if ref != none {
      v(2.5pt)
      text(font: font-ui, size: 6.9pt, fill: muted, style: "italic")[Ref.: #ref]
    }
  },
)

// Faixa minimalista Tufte de indicadores (apenas fio superior)
#let stat-row(items, color: brass) = block(
  width: 100%,
  breakable: false,
  above: 1.0em,
  below: 1.2em,
  grid(
    columns: items.map(_ => 1fr),
    gutter: 16pt,
    ..items.map(((lbl, val, sub)) => block(
      width: 100%,
      stroke: (top: 0.75pt + color),
      inset: (top: 6pt, bottom: 2pt, x: 0pt),
      {
        set par(justify: false, leading: 0.45em)
        text(font: font-ui, size: 6.4pt, weight: "semibold", tracking: 0.13em, fill: muted, upper(lbl))
        v(4pt)
        text(font: font-display, size: 15.5pt, weight: "regular", fill: ink, val)
        v(3pt)
        text(font: font-body, size: 7.7pt, fill: ink-soft, sub)
      },
    )),
  ),
)

// Moldura Tufte de prancha (apenas fios superior e inferior)
#let figure-plate(num, caption, body) = block(
  width: 100%,
  breakable: false,
  above: 1.25em,
  below: 1.45em,
  {
    line(length: 100%, stroke: 0.45pt + rule-mid)
    pad(y: 13pt, x: 2pt, align(center, {
      set par(justify: false)
      body
    }))
    line(length: 100%, stroke: 0.45pt + rule-mid)
    v(5pt)
    align(center, block(width: 92%)[
      #set par(justify: false, leading: 0.52em)
      #text(font: font-ui, size: 6.9pt, weight: "semibold", tracking: 0.14em, fill: lapis, upper[Prancha #num])
      #h(5pt)
      #text(font: font-body, size: 8.0pt, style: "italic", fill: ink-soft, caption)
    ])
  },
)

// Seta fina editorial
#let thin-arrow(len: 14pt, color: rule-strong) = box(width: len, height: 8pt, baseline: 1pt)[
  #place(dy: 4pt, line(start: (0pt, 0pt), end: (len - 3.5pt, 0pt), stroke: 0.65pt + color))
  #place(dx: len - 4pt, dy: 1.8pt, polygon(fill: color, (0pt, 0pt), (4pt, 2.2pt), (0pt, 4.4pt)))
]

// -----------------------------------------------------------------------------
// Emblema da capa: Atol concêntrico de Rafdonia + Astrolábio + Dois Portais
// -----------------------------------------------------------------------------
#let rafdonia-cover-emblem() = box(width: 8.2cm, height: 8.2cm)[
  #let cx = 4.1cm
  #let cy = 4.1cm
  // Anéis concêntricos (Miasma externo, Anel Silvestre, Núcleo Murado, Labirinto)
  #dot(cx, cy, 3.85cm, stroke: 0.35pt + brass-cover.transparentize(68%), fill: none)
  #dot(cx, cy, 3.30cm, stroke: (paint: rgb("#8A9297").transparentize(55%), thickness: 0.55pt, dash: "dashed"), fill: none)
  #dot(cx, cy, 2.45cm, stroke: 0.55pt + brass-cover.transparentize(38%), fill: none)
  #dot(cx, cy, 1.50cm, stroke: 0.65pt + brass-cover.transparentize(20%), fill: none)
  #dot(cx, cy, 0.72cm, stroke: 0.45pt + brass-cover.transparentize(45%), fill: none)

  // Eixos cardeais de astrolábio
  #place(dx: cx - 4.05cm, dy: cy, line(start: (0pt, 0pt), end: (8.1cm, 0pt), stroke: 0.28pt + brass-cover.transparentize(70%)))
  #place(dx: cx, dy: cy - 4.05cm, line(start: (0pt, 0pt), end: (0pt, 8.1cm), stroke: 0.28pt + brass-cover.transparentize(70%)))
  #place(dx: cx - 2.65cm, dy: cy - 2.65cm, line(start: (0pt, 0pt), end: (5.3cm, 5.3cm), stroke: 0.22pt + brass-cover.transparentize(82%)))
  #place(dx: cx - 2.65cm, dy: cy + 2.65cm, line(start: (0pt, 0pt), end: (5.3cm, -5.3cm), stroke: 0.22pt + brass-cover.transparentize(82%)))

  // Conexões rizomáticas (ontologia ECSR)
  #place(dx: cx, dy: cy, line(start: (0cm, 0cm), end: (-1.73cm, -1.73cm), stroke: 0.65pt + rgb("#6490B2").transparentize(20%)))
  #place(dx: cx, dy: cy, line(start: (0cm, 0cm), end: (1.73cm, 1.73cm), stroke: 0.65pt + rgb("#BA5B52").transparentize(20%)))
  #place(dx: cx, dy: cy, line(start: (0cm, 0cm), end: (2.33cm, -0.78cm), stroke: 0.45pt + brass-cover.transparentize(40%)))
  #place(dx: cx, dy: cy, line(start: (0cm, 0cm), end: (-1.05cm, 2.2cm), stroke: 0.45pt + brass-cover.transparentize(45%)))

  // Nós dos Dois Portais (Azul e Vermelho) e Praça Dimensional
  #dot(cx, cy, 4.2pt, fill: brass-cover, stroke: 0.8pt + obsidian)
  #dot(cx - 1.73cm, cy - 1.73cm, 4.0pt, fill: rgb("#5C8DB5"), stroke: 0.7pt + obsidian)
  #dot(cx + 1.73cm, cy + 1.73cm, 4.0pt, fill: rgb("#C25D52"), stroke: 0.7pt + obsidian)
  #dot(cx + 2.33cm, cy - 0.78cm, 2.4pt, fill: brass-cover)
  #dot(cx - 1.05cm, cy + 2.2cm, 2.2pt, fill: rgb("#9AA2A7"))
  #dot(cx, cy - 3.30cm, 1.8pt, fill: brass-cover.transparentize(25%))
  #dot(cx, cy + 3.30cm, 1.8pt, fill: brass-cover.transparentize(25%))
  #dot(cx - 3.30cm, cy, 1.8pt, fill: brass-cover.transparentize(25%))
  #dot(cx + 3.30cm, cy, 1.8pt, fill: brass-cover.transparentize(25%))
]

// -----------------------------------------------------------------------------
// Prancha I — Topologia da Ilha de Rafdonia & Descida ao Labirinto
// -----------------------------------------------------------------------------
#let rafdonia-atoll-diagram() = figure-plate(
  "I",
  [Topologia compacta de *RFC-0033 §1*: o atol de Rafdonia (`2400×2400`, núcleo murado \~`1200×1200`) concentra núcleo urbano, anel silvestre e o Perímetro Cinza de *WitchMiasma*, com acesso aos andares do Labirinto e às Fendas.],
  grid(
    columns: (7.1cm, 0.9cm, 6.2cm),
    align: horizon,
    // Atol concêntrico à esquerda
    box(width: 7.1cm, height: 6.4cm)[
      #let cx = 3.55cm
      #let cy = 3.2cm
      // Perímetro Cinza (WitchMiasma)
      #dot(cx, cy, 2.95cm, fill: miasma-tint, stroke: (paint: miasma, thickness: 0.75pt, dash: "dashed"))
      // Anel silvestre / humanoide
      #dot(cx, cy, 2.15cm, fill: rgb("#F1EFE7"), stroke: 0.55pt + rule-strong)
      // Núcleo murado (Distritos 1–13)
      #dot(cx, cy, 1.25cm, fill: ivory, stroke: 0.9pt + brass)
      // Praça Dimensional
      #dot(cx, cy, 0.34cm, fill: lapis-tint, stroke: 0.7pt + lapis)
      // Portais Azul e Vermelho na Praça
      #dot(cx - 0.14cm, cy, 2.5pt, fill: lapis)
      #dot(cx + 0.14cm, cy, 2.5pt, fill: cinnabar)

      // Rótulos internos e cardeais
      #place(dx: cx - 1.5cm, dy: cy - 2.66cm, align(center, box(width: 3.0cm)[
        #text(font: font-ui, size: 6.1pt, weight: "semibold", tracking: 0.1em, fill: miasma, upper[Perímetro Cinza · Miasma])
      ]))
      #place(dx: cx - 1.5cm, dy: cy + 2.38cm, align(center, box(width: 3.0cm)[
        #text(font: font-body, size: 6.6pt, style: "italic", fill: miasma)[Bipron / zona de exílio]
      ]))
      #place(dx: cx - 1.5cm, dy: cy - 1.80cm, align(center, box(width: 3.0cm)[
        #text(font: font-ui, size: 5.9pt, weight: "semibold", tracking: 0.08em, fill: ink-soft, upper[Anel Silvestre])
      ]))
      #place(dx: cx - 1.2cm, dy: cy - 0.90cm, align(center, box(width: 2.4cm)[
        #text(font: font-body, size: 6.5pt, weight: "bold", fill: brass)[Distritos 1–13]
      ]))
      #place(dx: cx - 1.2cm, dy: cy + 0.56cm, align(center, box(width: 2.4cm)[
        #text(font: font-body, size: 6.2pt, fill: ink-soft)[Praça Dimensional]
      ]))
      // Marcadores discretos
      #place(dx: cx - 0.15cm, dy: 0.0cm, text(font: font-ui, size: 5.6pt, fill: muted)[N])
      #place(dx: cx - 0.15cm, dy: 6.15cm, text(font: font-ui, size: 5.6pt, fill: muted)[S])
      #place(dx: 0.15cm, dy: cy - 0.15cm, text(font: font-ui, size: 5.6pt, fill: muted)[O])
      #place(dx: 6.8cm, dy: cy - 0.15cm, text(font: font-ui, size: 5.6pt, fill: muted)[L])
    ],
    align(center, thin-arrow(len: 20pt, color: brass)),
    // Coluna das facetas do Labirinto e Fendas
    stack(
      spacing: 7pt,
      block(width: 100%, stroke: (left: 1.4pt + brass), fill: wash, inset: (left: 9pt, y: 6pt, right: 8pt))[
        #text(font: font-ui, size: 6.5pt, weight: "semibold", tracking: 0.12em, fill: brass, upper[Faceta 0 · Rafdonia])
        #v(2pt)
        #text(font: font-body, size: 7.6pt, fill: ink)[Cidades, Câmbio, Guilda, Torre, Templos, Estalagens, fauna domável e *WitchMiasma* (`90.000` células).]
      ],
      block(width: 100%, stroke: (left: 1.4pt + lapis), fill: lapis-tint, inset: (left: 9pt, y: 6pt, right: 8pt))[
        #text(font: font-ui, size: 6.5pt, weight: "semibold", tracking: 0.12em, fill: lapis, upper[Facetas 1..5 · Efêmeras])
        #v(2pt)
        #text(font: font-body, size: 7.6pt, fill: ink)[Dois Portais no 1º andar; expulsão devolve sobreviventes à Praça e reinicia terreno, marcas e cadáveres.]
      ],
      block(width: 100%, stroke: (left: 1.4pt + ink-soft), fill: wash, inset: (left: 9pt, y: 6pt, right: 8pt))[
        #text(font: font-ui, size: 6.5pt, weight: "semibold", tracking: 0.12em, fill: ink-soft, upper[Facetas 6..10 · Contínuas])
        #v(2pt)
        #text(font: font-body, size: 7.6pt, fill: ink)[Tempo persistente: cicatrizes, `TerrainMark`s e estruturas sobrevivem entre ciclos.]
      ],
      block(width: 100%, stroke: (left: 1.4pt + cinnabar), fill: cinnabar-tint, inset: (left: 9pt, y: 6pt, right: 8pt))[
        #text(font: font-ui, size: 6.5pt, weight: "semibold", tracking: 0.12em, fill: cinnabar, upper[Facetas Efêmeras · Fendas])
        #v(2pt)
        #text(font: font-body, size: 7.6pt, fill: ink)[Abertas sob demanda ou por oferenda (ex.: *Cidadela Sangrenta*); fecham ao cair o Guardião.]
      ],
    ),
  ),
)

// -----------------------------------------------------------------------------
// Prancha II — Estratos geológicos do Terreno Vivo (RFC-0009)
// -----------------------------------------------------------------------------
#let terrain-layers-diagram() = {
  let stratum(kind, col, name, detail) = grid(
    columns: (3.35cm, 10.65cm),
    gutter: 10pt,
    align: (right + horizon, left + horizon),
    text(font: font-ui, size: 6.3pt, weight: "semibold", tracking: 0.1em, fill: col, upper(kind)),
    block(
      width: 100%,
      stroke: (left: 1.6pt + col, bottom: 0.35pt + rule-light),
      inset: (left: 9pt, y: 5.5pt, right: 4pt),
      grid(
        columns: (4.1cm, 1fr),
        gutter: 8pt,
        text(font: font-body, size: 8.1pt, weight: "bold", fill: ink, name),
        text(font: font-body, size: 7.7pt, fill: ink-soft, detail),
      ),
    ),
  )
  figure-plate(
    "II",
    [Estratos do terreno vivo (`RFC-0009`): regras leem células, biomas e marcas; o tile enviado ao cliente é projeção pura e descartável.],
    stack(
      spacing: 2pt,
      stratum("Projeção pura", lapis, "6. Tiles (0x3F / cliente)", "Saída de project_block; nunca logada nem consultada por regras."),
      stratum("Op-log (fatos)", cinnabar, "5. Marcas (TerrainMark)", "Rastro esparso por tile: cinzas, sal, trincheira, resíduo de miasma."),
      stratum("Op-log (fatos)", cinnabar, "4. Biomas (InBiome)", "Entidades actantes (ex.: WitchMiasma); merge e split a cada 10 min."),
      stratum("Derivado · ckpt 10m", brass, "3. Células (8×8 / 16×16)", "Campos contínuos em 60 s. Rafdonia 2400²: 90.000 células (~11 MB)."),
      stratum("Op-log (fatos)", cinnabar, "2. Autorado (overlay)", "Edições manuais de designers (CentrED# / UOMapWeaver)."),
      stratum("Terreno base", miasma, "1. Base (TerrainSource)", "Geração procedural semeada ou arquivos MUL/UOP originais."),
    ),
  )
}

// -----------------------------------------------------------------------------
// Prancha III — Core Loops em 4 escalas temporais
// -----------------------------------------------------------------------------
#let core-loops-diagram() = figure-plate(
  "III",
  [Quatro escalas temporais acopladas: o instante tátil alimenta a expedição, que reconfigura Rafdonia e permanece gravada no tempo profundo.],
  stack(
    spacing: 9pt,
    grid(
      columns: (1fr, 14pt, 1fr, 14pt, 1fr, 14pt, 1fr),
      align: top,
      ..((
        ("Micro · 50 ms–10 s", "Agir & Sentir", "Movimento, golpe pré-AOS, som, luz local, estímulo físico e reação em 20 Hz.", brass),
        ("Meso · 10 min–2 h", "Explorar & Voltar", "Expedição Azul ou Vermelha, FirstKill, essências, Downed, carga de Pedras.", lapis),
        ("Macro · 2,5–30 d reais", "Civicidade & Crise", "Meses de 60 h, imposto anual (30 d), crises, alianças e migração de miasma.", cinnabar),
        ("Tempo Profundo", "Lembrar & Bifurcar", "Crônicas, Permadeads, Pedra-Fragmento forense e Timeline DAG (≥ 7 d).", ink),
      )).enumerate().map(((i, (kicker, title, desc, col))) => (
        if i > 0 { (pad(top: 18pt, align(center, thin-arrow(len: 12pt, color: rule-strong))),) } else { () }
      ) + (
        block(width: 100%, stroke: (top: 1.4pt + col), inset: (top: 7pt, bottom: 3pt))[
          #text(font: font-ui, size: 6.2pt, weight: "semibold", tracking: 0.1em, fill: col, upper(kicker))
          #v(3pt)
          #text(font: font-body, size: 8.6pt, weight: "bold", fill: ink, title)
          #v(3pt)
          #text(font: font-body, size: 7.5pt, fill: ink-soft, desc)
        ],
      )).flatten(),
    ),
    block(
      width: 100%,
      stroke: (top: (paint: rule-strong, thickness: 0.5pt, dash: "dashed")),
      inset: (top: 5pt),
      align(center, text(font: font-body, size: 7.5pt, style: "italic", fill: muted)[
        ←  crônicas, leis, impostos, cicatrizes e memória das espécies retroalimentam cada nova expedição  ←
      ]),
    ),
  ),
)

// -----------------------------------------------------------------------------
// Prancha IV — Cronograma de Dois Portais na Mesma Instância (RFC-0033 §2.2)
// -----------------------------------------------------------------------------
#let two-portals-clock-diagram() = {
  let w = 14.2cm
  let x0 = 1.0cm
  let span = 12.2cm   // 0 .. 180 min
  let tx(m) = x0 + (m / 180.0) * span
  let y = 2.05cm

  figure-plate(
    "IV",
    [Cronograma de *uma mesma instância* do 1º andar (`RFC-0033 §2.2`): os portais Azul (`x..x+10 min`) e Vermelho (`x+50..x+60 min`) jamais criam facetas separadas (Invariante 1).],
    box(width: w, height: 3.65cm)[
      // Faixa ativa do 1º andar (x .. x+120)
      #place(dx: tx(0), dy: y - 5pt, rect(width: tx(120) - tx(0), height: 10pt, fill: wash, stroke: 0.35pt + rule-mid))
      // Faixa do 2º andar (x+120 .. x+180)
      #place(dx: tx(120), dy: y - 5pt, rect(width: tx(180) - tx(120), height: 10pt, fill: miasma-tint, stroke: (paint: miasma.transparentize(40%), thickness: 0.35pt, dash: "dashed")))
      // Janela Portal Azul (0..10)
      #place(dx: tx(0), dy: y - 5pt, rect(width: tx(10) - tx(0), height: 10pt, fill: lapis))
      // Janela Portal Vermelho (50..60)
      #place(dx: tx(50), dy: y - 5pt, rect(width: tx(60) - tx(50), height: 10pt, fill: cinnabar))

      // Linha-guia horizontal
      #place(dx: tx(0), dy: y, line(start: (0pt, 0pt), end: (span, 0pt), stroke: 0.7pt + ink))

      // Marcos verticais e pontos
      #place(dx: tx(0), dy: y - 0.9cm, line(start: (0pt, 0pt), end: (0pt, 0.9cm), stroke: 0.5pt + lapis))
      #dot(tx(0), y, 3.2pt, fill: lapis, stroke: 0.6pt + ivory)
      #place(dx: tx(0) - 0.5cm, dy: y - 1.55cm, text(font: font-ui, size: 6.3pt, weight: "semibold", fill: lapis)[AZUL ABRE\ x · 0])

      #place(dx: tx(10), dy: y, line(start: (0pt, 0pt), end: (0pt, 0.55cm), stroke: 0.45pt + lapis))
      #place(dx: tx(10) - 0.3cm, dy: y + 0.62cm, text(font: font-body, size: 6.3pt, fill: ink-soft)[Fecha\ +10 min])

      #place(dx: tx(50), dy: y - 0.9cm, line(start: (0pt, 0pt), end: (0pt, 0.9cm), stroke: 0.5pt + cinnabar))
      #dot(tx(50), y, 3.2pt, fill: cinnabar, stroke: 0.6pt + ivory)
      #place(dx: tx(50) - 0.65cm, dy: y - 1.55cm, text(font: font-ui, size: 6.3pt, weight: "semibold", fill: cinnabar)[VERMELHO ABRE\ x+50 · 60.000])

      #place(dx: tx(60), dy: y, line(start: (0pt, 0pt), end: (0pt, 0.55cm), stroke: 0.45pt + cinnabar))
      #place(dx: tx(60) - 0.2cm, dy: y + 0.62cm, text(font: font-body, size: 6.3pt, fill: ink-soft)[Fecha\ +60 min])

      #place(dx: tx(120), dy: y - 0.9cm, line(start: (0pt, 0pt), end: (0pt, 0.9cm), stroke: 0.6pt + brass))
      #dot(tx(120), y, 3.4pt, fill: brass, stroke: 0.6pt + ivory)
      #place(dx: tx(120) - 0.9cm, dy: y - 1.55cm, text(font: font-ui, size: 6.3pt, weight: "semibold", fill: brass)[EXPULSÃO 1º ANDAR\ x+120 · 144.000])

      #dot(tx(180), y, 2.8pt, fill: miasma, stroke: 0.6pt + ivory)
      #place(dx: tx(180) - 0.85cm, dy: y + 0.62cm, text(font: font-body, size: 6.3pt, fill: miasma)[2º andar\ +180 min])

      // Rótulo central das duas janelas
      #place(dx: tx(60), dy: y - 0.36cm, align(center, box(width: tx(120) - tx(60))[
        #text(font: font-body, size: 6.1pt, style: "italic", fill: ink-soft)[última hora · mesma faceta]
      ]))
      #place(dx: tx(12), dy: y - 0.36cm, align(center, box(width: tx(48) - tx(12))[
        #text(font: font-body, size: 6.1pt, style: "italic", fill: ink-soft)[janela pioneira]
      ]))
      #place(dx: tx(122), dy: y - 0.36cm, align(center, box(width: tx(178) - tx(122))[
        #text(font: font-body, size: 6.1pt, style: "italic", fill: miasma)[quem desceu continua]
      ]))

      // Nota de escala inferior
      #place(dx: x0, dy: 3.12cm, box(width: span, align(center, text(font: font-ui, size: 6.2pt, tracking: 0.08em, fill: muted)[
        1 MIN REAL = 1.200 TICKS (20 HZ)  ·  NO LABIRINTO: 18 MIN REAIS = 1 DIA IN-GAME (6,67×)  ·  LUZ LOCAL: 0x4E = 10 TILES
      ])))
    ],
  )
}

// -----------------------------------------------------------------------------
// Prancha V — Primeiros 15 Minutos em Rafdonia (FTUE)
// -----------------------------------------------------------------------------
#let ftue-timeline-diagram() = figure-plate(
  "V",
  [Primeiros 15 minutos planejados para o vertical slice: o próprio traçado de Rafdonia ensina sobrevivência, economia e risco sem tutorial intrusivo.],
  grid(
    columns: (1fr, 14pt, 1fr, 14pt, 1fr, 14pt, 1fr),
    align: top,
    ..((
      ("0–2 min", "Praça & Ofícios", "Spawn na Praça Dimensional com arma inicial e mochila; Câmbio, Guilda e Templo visíveis.", brass),
      ("2–6 min", "Anel Silvestre", "Fauna domável, coleta básica, skills contínuas e primeiro aviso do Perímetro Cinza.", miasma),
      ("6–11 min", "Portal Azul", "Travessia ao 1º andar: luz 0x4E = 10 tiles, 1º combate, FirstKill e drop de MagicStone.", lapis),
      ("11–15 min", "Retorno ou Risco", "Absorver essência, socorrer um Downed ou ouvir o aviso de abertura do Portal Vermelho.", cinnabar),
    )).enumerate().map(((i, (win, title, desc, col))) => (
      if i > 0 { (pad(top: 16pt, align(center, thin-arrow(len: 12pt, color: rule-strong))),) } else { () }
    ) + (
      block(width: 100%, stroke: (top: 1.3pt + col), inset: (top: 6pt, bottom: 2pt))[
        #text(font: font-ui, size: 6.3pt, weight: "semibold", tracking: 0.1em, fill: col, upper(win))
        #v(2.5pt)
        #text(font: font-body, size: 8.5pt, weight: "bold", fill: ink, title)
        #v(2.5pt)
        #text(font: font-body, size: 7.45pt, fill: ink-soft, desc)
      ],
    )).flatten(),
  ),
)

// -----------------------------------------------------------------------------
// Prancha VI — Op-Log, Timeline DAG & Pedra-Fragmento (RFC-0008 + RFC-0033)
// -----------------------------------------------------------------------------
#let timeline-dag-diagram() = figure-plate(
  "VI",
  [Timeline DAG sobre SQLite WAL: comandos guardam causalidade, fatos guardam estado; a *Pedra-Fragmento* (`FragmentStone`) lê uma janela passada em modo somente-leitura sem mutar a linha viva.],
  box(width: 14.4cm, height: 3.5cm)[
    #let y0 = 1.75cm
    // Tronco principal
    #place(dx: 0.7cm, dy: y0, line(start: (0pt, 0pt), end: (13.0cm, 0pt), stroke: 1.0pt + ink))
    // Fork A
    #place(dx: 5.0cm, dy: y0, line(start: (0pt, 0pt), end: (2.0cm, -0.95cm), stroke: 0.85pt + cinnabar))
    #place(dx: 7.0cm, dy: y0 - 0.95cm, line(start: (0pt, 0pt), end: (6.3cm, 0pt), stroke: 0.85pt + cinnabar))
    // Fork B
    #place(dx: 5.0cm, dy: y0, line(start: (0pt, 0pt), end: (2.0cm, 0.95cm), stroke: 0.85pt + lapis))
    #place(dx: 7.0cm, dy: y0 + 0.95cm, line(start: (0pt, 0pt), end: (6.3cm, 0pt), stroke: 0.85pt + lapis))
    // Janela de leitura da Pedra-Fragmento (tracejada sob o tronco)
    #place(dx: 1.6cm, dy: y0 - 0.25cm, rect(width: 2.6cm, height: 0.5cm, stroke: (paint: brass, thickness: 0.55pt, dash: "dashed"), fill: wash.transparentize(35%)))
    #place(dx: 1.1cm, dy: y0 - 0.72cm, text(font: font-ui, size: 5.9pt, weight: "semibold", tracking: 0.08em, fill: brass)[FRAGMENTSTONE · LOOKBACK])

    #dot(0.7cm, y0, 3.6pt, fill: brass, stroke: 0.7pt + ink)
    #place(dx: 0.1cm, dy: y0 + 0.3cm, text(font: font-body, size: 6.4pt, fill: muted)[*t = 0*\ Checkpoint])

    #dot(5.0cm, y0, 3.8pt, fill: ink, stroke: 0.7pt + ivory)
    #place(dx: 4.1cm, dy: y0 + 0.32cm, text(font: font-body, size: 6.4pt, fill: ink)[*fork_at(t)*])

    #dot(11.3cm, y0, 3.0pt, fill: ink)
    #place(dx: 10.3cm, dy: y0 - 0.48cm, text(font: font-body, size: 6.3pt, fill: ink-soft)[Branch 0 (viva)])
    #place(dx: 12.1cm, dy: y0 + 0.26cm, text(font: font-body, size: 6.2pt, fill: muted)[retenção ≥ 7 d])

    #dot(7.0cm, y0 - 0.95cm, 2.8pt, fill: cinnabar)
    #dot(13.3cm, y0 - 0.95cm, 2.8pt, fill: cinnabar)
    #place(dx: 7.3cm, dy: y0 - 1.38cm, text(font: font-body, size: 6.4pt, fill: cinnabar)[*Branch A:* contrafactual exposto · ruptura no Espelho])

    #dot(7.0cm, y0 + 0.95cm, 2.8pt, fill: lapis)
    #dot(13.3cm, y0 + 0.95cm, 2.8pt, fill: lapis)
    #place(dx: 7.3cm, dy: y0 + 1.12cm, text(font: font-body, size: 6.4pt, fill: lapis)[*Branch B:* contrafactual blindado · ativos preservados])
  ],
)

// -----------------------------------------------------------------------------
// Prancha VII — Bolsa de Segurança (Downed/Permadead) & Espectro de Essências
// -----------------------------------------------------------------------------
#let essence-permadeath-diagram() = figure-plate(
  "VII",
  [Acima: ciclo de vida da *Bolsa de Segurança* (`knockout_charges: 3 → 0`, substituindo o Ankh). Abaixo: as 7 cores de *Essência* (`RFC-0033 §3`) e a escala de graus `9 → 1`.],
  stack(
    spacing: 14pt,
    // Faixa superior: 3 cargas -> Permadead
    grid(
      columns: (1fr, 14pt, 1fr, 14pt, 1fr, 14pt, 1.15fr),
      align: horizon,
      ..((
        ("3 → 2", "1ª Queda", "Downed · 45 s\n(900 ticks)", lapis),
        ("2 → 1", "2ª Queda", "Downed · 45 s\n(saque / 5 s exec.)", brass),
        ("1 → 0", "3ª Queda", "Última reserva\n(voltar à cidade)", brass),
        ("0 → FIM", "4ª Queda", "Permadead\n(crônica histórica)", cinnabar),
      )).enumerate().map(((i, (chg, lbl, sub, col))) => (
        if i > 0 { (align(center, thin-arrow(len: 12pt, color: col)),) } else { () }
      ) + (
        block(width: 100%, stroke: (top: 1.5pt + col, bottom: 0.35pt + rule-light), inset: (top: 5pt, bottom: 5pt), align(center)[
          #text(font: font-ui, size: 6.3pt, weight: "semibold", tracking: 0.1em, fill: col, chg)
          #v(2pt)
          #text(font: font-body, size: 8.2pt, weight: "bold", fill: ink, lbl)
          #v(1.5pt)
          #text(font: font-body, size: 6.8pt, fill: ink-soft, sub)
        ]),
      )).flatten(),
    ),
    align(center, text(font: font-body, size: 7.3pt, style: "italic", fill: moss)[
      Recuperação apenas em Rafdonia: Estalagem (1 carga / 2 h reais) ou Templo imediato (taxa em Pedras Mágicas).
    ]),
    line(length: 84%, stroke: 0.35pt + rule-mid),
    // Faixa inferior: 7 cores de Essência
    stack(
      spacing: 5pt,
      align(center, text(font: font-ui, size: 6.4pt, weight: "semibold", tracking: 0.14em, fill: muted, upper[Espectro das 7 Cores de Essência · Graus 9 (comum) → 1 (ápice)])),
      grid(
        columns: (1fr, 1fr, 1fr, 1fr, 1fr, 1fr, 1.15fr),
        gutter: 6pt,
        ..((
          ("Branca", rgb("#ECE9E0"), rgb("#9D9587"), "Comum"),
          ("Amarela", rgb("#D4AF5A"), brass, "Comum"),
          ("Vermelha", rgb("#A84A42"), cinnabar, "Comum"),
          ("Verde", rgb("#4F7A61"), moss, "Comum"),
          ("Preta", rgb("#2C2926"), ink, "Comum"),
          ("Azul", rgb("#3D6280"), lapis, "Comum"),
          ("Arco-Íris", brass, lapis, "Guardião · 4 ativas"),
        )).map(((name, fl, st, note)) => align(center)[
          #box(width: 9pt, height: 9pt, radius: 1pt, fill: fl, stroke: 0.7pt + st, baseline: 1pt)
          #v(3pt)
          #text(font: font-body, size: 7.4pt, weight: "bold", fill: ink, name)
          #v(1pt)
          #text(font: font-ui, size: 5.9pt, fill: muted, note)
        ])),
      ),
    ),
)

// -----------------------------------------------------------------------------
// Prancha VIII — Ciclo de Vida de uma Crise (social-world.md §3)
// -----------------------------------------------------------------------------
#let crisis-lifecycle-diagram() = figure-plate(
  "VIII",
  [Ciclo de vida das entidades `Crisis`: o tier de atenção escala automaticamente de `Slow` (plano geral) a `Prominent` (tática ativa) e se converte em memória pelo `Chronicler`.],
  grid(
    columns: (1fr, 12pt, 1fr, 12pt, 1fr, 12pt, 1fr, 12pt, 1fr),
    align: top,
    ..((
      ("I. Semente", "Slow", "Rumores e sinais fracos nas bordas.", miasma),
      ("II. Escalada", "Prominent", "Território cresce; mentes acordam.", brass),
      ("III. Auge", "Prominent", "Conflito aberto; dano ao solo e coesão.", cinnabar),
      ("IV. Resolução", "Notable", "Contenção, luta ou diplomacia.", lapis),
      ("V. Rescaldo", "Chronicler", "Ruínas, cicatrizes e livros no mundo.", ink),
    )).enumerate().map(((i, (title, tier, desc, col))) => (
      if i > 0 { (pad(top: 15pt, align(center, thin-arrow(len: 10pt, color: rule-strong))),) } else { () }
    ) + (
      block(width: 100%, stroke: (top: 1.3pt + col), inset: (top: 6pt, bottom: 2pt))[
        #text(font: font-body, size: 8.1pt, weight: "bold", fill: ink, title)
        #v(2pt)
        #text(font: font-ui, size: 6.1pt, weight: "semibold", tracking: 0.1em, fill: col, upper(tier))
        #v(3pt)
        #text(font: font-body, size: 7.25pt, fill: ink-soft, desc)
      ],
    )).flatten(),
  ),
)

// -----------------------------------------------------------------------------
// Prancha IX — Arquitetura em 3 Camadas + Barramento Único (RFC-0033 §4–§5)
// -----------------------------------------------------------------------------
#let three-layers-mind-diagram() = figure-plate(
  "IX",
  [Separação entre execução síncrona (Camada 0, 20 Hz, `0 ms` de I/O) e deliberação assíncrona (Camadas 1–2): toda mutação atravessa `PendingCommands` e o op-log determinístico.],
  grid(
    columns: (1.2fr, 16pt, 1.35fr, 16pt, 1.15fr),
    align: horizon,
    stack(
      spacing: 7pt,
      block(width: 100%, stroke: (left: 1.6pt + cinnabar), fill: cinnabar-tint, inset: (left: 8pt, y: 5.5pt, right: 6pt))[
        #text(font: font-ui, size: 6.1pt, weight: "semibold", tracking: 0.1em, fill: cinnabar, upper[Camada 0 · Síncrona 20 Hz])
        #v(2pt)
        #text(font: font-body, size: 7.3pt, fill: ink)[Reflexos & combate (`0 ms` I/O): `Aggressive`, `Defensive`, `Flee`, `Ambush`.]
      ],
      block(width: 100%, stroke: (left: 1.6pt + lapis), fill: lapis-tint, inset: (left: 8pt, y: 5.5pt, right: 6pt))[
        #text(font: font-ui, size: 6.1pt, weight: "semibold", tracking: 0.1em, fill: lapis, upper[Camada 1 · Assíncrona])
        #v(2pt)
        #text(font: font-body, size: 7.3pt, fill: ink)[`uo-mind` · Jev / ML: tática, alianças, preços, traições (`based_on_tick`).]
      ],
      block(width: 100%, stroke: (left: 1.6pt + brass), fill: wash, inset: (left: 8pt, y: 5.5pt, right: 6pt))[
        #text(font: font-ui, size: 6.1pt, weight: "semibold", tracking: 0.1em, fill: brass, upper[Camada 2 · Macro & WAL])
        #v(2pt)
        #text(font: font-body, size: 7.3pt, fill: ink)[LLM: Coroa, Guilda, Torre, Miasma e `Chronicler` (promoção e demoção).]
      ],
    ),
    align(center, thin-arrow(len: 14pt, color: brass)),
    block(width: 100%, fill: obsidian-mid, stroke: 0.7pt + brass-cover, inset: 9pt)[
      #align(center)[
        #text(font: font-ui, size: 6.3pt, weight: "semibold", tracking: 0.14em, fill: brass-cover, upper[Flecs v4 Pleno · 20 Hz])
        #v(5pt)
        #text(font: font-mono, size: 6.6pt, fill: rgb("#EAE4D7"))[CachedQueries →\ world.progress(dt)]
        #v(4pt)
        #line(length: 70%, stroke: 0.35pt + brass-cover.transparentize(55%))
        #v(4pt)
        #text(font: font-mono, size: 6.6pt, fill: rgb("#C5D6E4"))[PendingCommands (Serial)\ → apply_command]
        #v(4pt)
        #line(length: 70%, stroke: 0.35pt + brass-cover.transparentize(55%))
        #v(4pt)
        #text(font: font-body, size: 6.6pt, style: "italic", fill: rgb("#CFC7B8"))[Op-log SQLite WAL\ GameCommand + CausalRecord]
      ]
    ],
    align(center, thin-arrow(len: 14pt, color: lapis)),
    stack(
      spacing: 7pt,
      block(width: 100%, stroke: (right: 1.4pt + lapis), inset: (right: 8pt, y: 4.5pt), align(right)[
        #text(font: font-body, size: 7.4pt, weight: "bold", fill: ink)[Projeção UO]
        #v(1pt)
        #text(font: font-body, size: 6.8pt, fill: ink-soft)[Pacotes · `0x3F` · filtro cinza]
      ]),
      block(width: 100%, stroke: (right: 1.4pt + brass), inset: (right: 8pt, y: 4.5pt), align(right)[
        #text(font: font-body, size: 7.4pt, weight: "bold", fill: ink)[ObservationDigest]
        #v(1pt)
        #text(font: font-body, size: 6.8pt, fill: ink-soft)[Somente leitura · `Serial`]
      ]),
      block(width: 100%, stroke: (right: 1.4pt + miasma), inset: (right: 8pt, y: 4.5pt), align(right)[
        #text(font: font-body, size: 7.4pt, weight: "bold", fill: ink)[WAL Sidecar]
        #v(1pt)
        #text(font: font-body, size: 6.8pt, fill: ink-soft)[Cronistas · `FragmentStone`]
      ]),
      block(width: 100%, stroke: (right: 1.4pt + moss), inset: (right: 8pt, y: 4.5pt), align(right)[
        #text(font: font-body, size: 7.4pt, weight: "bold", fill: ink)[ShardMetrics]
        #v(1pt)
        #text(font: font-body, size: 6.8pt, fill: ink-soft)[`uo-bench` (RFC-0022)]
      ]),
    ),
  ),
)

// -----------------------------------------------------------------------------
// Prancha X — Fluxo Econômico de Pedras Mágicas (RFC-0033 §3, §7)
// -----------------------------------------------------------------------------
#let economy-flow-diagram() = figure-plate(
  "X",
  [Economia lastreada em *Pedras Mágicas* (`MagicStone`): fontes de risco no Labirinto convertem-se em liquidez em Rafdonia e sofrem drenos institucionais, físicos e rituais.],
  grid(
    columns: (1fr, 16pt, 1.15fr, 16pt, 1fr),
    align: top,
    block(width: 100%, stroke: (top: 1.4pt + moss), inset: (top: 7pt))[
      #text(font: font-ui, size: 6.5pt, weight: "semibold", tracking: 0.12em, fill: moss, upper[Fontes (Faucets)])
      #v(4pt)
      #text(font: font-body, size: 7.7pt, fill: ink-soft)[
        • Drops de `MagicStone` (graus 9–7)\
        • Partes e `EssenceDrop`\
        • Coleta na ilha (minério, lenha, ervas)\
        • Contratos e crédito (`Owes`)
      ]
    ],
    pad(top: 18pt, align(center, thin-arrow(len: 14pt, color: rule-strong))),
    block(width: 100%, stroke: (top: 1.4pt + brass), inset: (top: 7pt))[
      #text(font: font-ui, size: 6.5pt, weight: "semibold", tracking: 0.12em, fill: brass, upper[Circulação & Custódia])
      #v(4pt)
      #text(font: font-body, size: 7.7pt, fill: ink-soft)[
        • Casa de Câmbio (peso na mochila)\
        • Leilão e divisão de essências (party)\
        • Cofres `iron_lockbox` e banco\
        • Selos, escrituras e escrutínio
      ]
    ],
    pad(top: 18pt, align(center, thin-arrow(len: 14pt, color: rule-strong))),
    block(width: 100%, stroke: (top: 1.4pt + cinnabar), inset: (top: 7pt))[
      #text(font: font-ui, size: 6.5pt, weight: "semibold", tracking: 0.12em, fill: cinnabar, upper[Drenos (Sinks)])
      #v(4pt)
      #text(font: font-body, size: 7.7pt, fill: ink-soft)[
        • Templo (cargas e remoção de essência)\
        • Imposto anual (30 d reais)\
        • Corrosão no Perímetro Cinza\
        • Perda no reset dos andares 1–5
      ]
    ],
  ),
)

// -----------------------------------------------------------------------------
// Prancha XI — Estratégia Dual-Track de Cliente & UI Rica (RFC-0010 / 0017 / 0024)
// -----------------------------------------------------------------------------
#let dual-ui-diagram() = figure-plate(
  "XI",
  [Dois clientes, um protocolo: capacidades em `0xBF` `0x4E54` preservam clientes clássicos e habilitam `ui_tree` com as 3 telas prioritárias da Fase 3.],
  stack(
    spacing: 10pt,
    grid(
      columns: (1fr, 16pt, 1fr, 16pt, 1fr),
      align: top,
      block(width: 100%, stroke: (top: 1.2pt + miasma), inset: (top: 6pt))[
        #text(font: font-ui, size: 6.3pt, weight: "semibold", tracking: 0.1em, fill: miasma, upper[Legado · Vanilla])
        #v(2.5pt)
        #text(font: font-body, size: 8.1pt, weight: "bold", fill: ink)[ClassicUO / TazUO / CrossUO]
        #v(2pt)
        #text(font: font-body, size: 7.4pt, fill: ink-soft)[Gumps clássicos, 58 skills, visão 18 tiles, Latin-1. Sempre suportado.]
      ],
      pad(top: 14pt, align(center, text(fill: muted, [·]))),
      block(width: 100%, stroke: (top: 1.2pt + brass), inset: (top: 6pt))[
        #text(font: font-ui, size: 6.3pt, weight: "semibold", tracking: 0.1em, fill: brass, upper[Trilha A · Agora])
        #v(2.5pt)
        #text(font: font-body, size: 8.1pt, weight: "bold", fill: ink)[notatree-cuo (C\# / FNA)]
        #v(2pt)
        #text(font: font-body, size: 7.4pt, fill: ink-soft)[Soft fork via Navrey: `ui_tree`, LUT do miasma, `0x10`, superfície de agente.]
      ],
      pad(top: 14pt, align(center, thin-arrow(len: 14pt, color: lapis))),
      block(width: 100%, stroke: (top: 1.2pt + lapis), inset: (top: 6pt))[
        #text(font: font-ui, size: 6.3pt, weight: "semibold", tracking: 0.1em, fill: lapis, upper[Trilha B · Futuro])
        #v(2.5pt)
        #text(font: font-body, size: 8.1pt, weight: "bold", fill: ink)[notatree-client (Rust)]
        #v(2pt)
        #text(font: font-body, size: 7.4pt, fill: ink-soft)[Reúsa `uo-protocol`; `client-core` sans-IO, `wgpu`, GPUI e MCP headless.]
      ],
    ),
    block(
      width: 100%,
      fill: wash,
      stroke: (left: 1.2pt + lapis),
      inset: (left: 10pt, right: 8pt, y: 5.5pt),
      text(font: font-body, size: 7.5pt, fill: ink-soft)[
        *3 telas prioritárias em `ui_tree` (RFC-0033 Fase 3):*#h(6pt)
        (1) Folha de Essências / Subatributos#h(6pt)·#h(6pt)
        (2) Cronômetro dos Portais / Leilão de Party#h(6pt)·#h(6pt)
        (3) Crônicas / Bestiário
      ],
    ),
  ),
)

// -----------------------------------------------------------------------------
// Prancha XII — Barras Tufte de Resiliência (Experimento 0001 — Cenário 1)
// -----------------------------------------------------------------------------
#let resilience-bars-diagram() = {
  let spark(val, max-val, lbl, col) = {
    let pct = if max-val > 0 { calc.min(100, calc.max(0, (val / max-val) * 100)) } else { 0 }
    grid(
      columns: (1fr, 1.6cm),
      gutter: 6pt,
      align: (left + horizon, right + horizon),
      box(width: 100%, height: 5.5pt, fill: rule-light)[
        #if pct > 0 {
          rect(width: pct * 1%, height: 100%, fill: col)
        }
      ],
      text(font: font-ui, size: 6.8pt, fill: ink-soft, number-width: "tabular", lbl),
    )
  }
  let grp(title, max-val, base, a, b) = block(
    width: 100%,
    stroke: (top: 0.6pt + rule-strong),
    inset: (top: 5pt, bottom: 2pt),
    stack(
      spacing: 3.5pt,
      text(font: font-ui, size: 6.9pt, weight: "semibold", fill: ink, title),
      v(1pt),
      spark(base.at(0), max-val, base.at(1), brass),
      spark(a.at(0), max-val, a.at(1), cinnabar),
      spark(b.at(0), max-val, b.at(1), lapis),
    ),
  )
  figure-plate(
    "XII",
    [Experimento 0001 (prova histórica pré-Rafdonia): blindagem física (`iron_lockbox`) preserva ativos e evita ruptura no espírito `Malas`.],
    stack(
      spacing: 9pt,
      grid(
        columns: (1fr, 1fr),
        gutter: 18pt,
        grp("Crédito exequível (gp)", 1800, (1800, "1.800"), (0, "0"), (1800, "1.800")),
        grp("Coesão da guilda", 650, (607, "607"), (401, "401"), (533, "533")),
        grp("Riqueza da guilda (gp)", 800, (800, "800"), (0, "0"), (800, "800")),
        grp("Ressonância Malas (risco)", 1000, (0, "0 · Latent"), (950, "950 · Rupt."), (0, "0 · Latent")),
      ),
      align(center)[
        #box(width: 6pt, height: 6pt, fill: brass, baseline: 0.5pt)#h(4pt)#text(font: font-ui, size: 6.8pt, fill: muted)[Baseline (tick 1)]
        #h(16pt)
        #box(width: 6pt, height: 6pt, fill: cinnabar, baseline: 0.5pt)#h(4pt)#text(font: font-ui, size: 6.8pt, fill: muted)[A: Exposto + Thermal 500]
        #h(16pt)
        #box(width: 6pt, height: 6pt, fill: lapis, baseline: 0.5pt)#h(4pt)#text(font: font-ui, size: 6.8pt, fill: muted)[B: Iron Lockbox + Thermal 500]
      ],
    ),
  )
}
