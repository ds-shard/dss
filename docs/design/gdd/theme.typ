// =============================================================================
// theme.typ — Monografia de Arquivo ("Folio Society / Edward Tufte")
// Papel marfim, tinta ferro-gálica, lápis (Portal Azul), cinábrio (Portal
// Vermelho), latão envelhecido e cinza de miasma. Margens generosas e leitura
// serena em TeX Gyre Pagella + Noto Serif Display + Source Sans Pro.
// =============================================================================

// Superfícies
#let ivory        = rgb("#FAF8F3")
#let wash         = rgb("#F3EFE6")
#let obsidian     = rgb("#15181C")
#let obsidian-mid = rgb("#20252B")

// Tintas
#let ink          = rgb("#1E1B18")
#let ink-soft     = rgb("#524B42")
#let muted        = rgb("#7A7267")

// Fios (hairlines)
#let rule-light   = rgb("#E2DCD0")
#let rule-mid     = rgb("#D6CFC2")
#let rule-strong  = rgb("#B5AA97")

// Paleta simbólica contida (Rafdonia & Dois Portais)
#let lapis        = rgb("#234561")   // Portal Azul · Rafdonia · referências
#let lapis-tint   = rgb("#EBF0F4")
#let cinnabar     = rgb("#7D2B24")   // Portal Vermelho · Permadead · cortes · riscos altos
#let cinnabar-tint = rgb("#F5ECEA")
#let brass        = rgb("#8F6B2E")   // Latão · fios · epígrafes · Pedras Mágicas
#let brass-cover  = rgb("#C4A25E")   // Gravação em ouro pálido sobre linho escuro
#let miasma       = rgb("#5A6064")   // Faixa Cinza de Miasma da Bruxa
#let miasma-tint  = rgb("#ECEEEB")
#let moss         = rgb("#2E5E47")   // Marcador discreto: manter / entregue

// Famílias tipográficas (verificadas localmente via `typst fonts`)
#let font-display = ("Noto Serif Display", "Libertinus Serif")
#let font-body    = ("TeX Gyre Pagella", "Libertinus Serif")
#let font-ui      = ("Source Sans Pro", "Inter")
#let font-mono    = ("Source Code Pro", "Fira Mono")

// -----------------------------------------------------------------------------
// Aplicação global do tema de livro
// -----------------------------------------------------------------------------
#let apply-theme(meta, body) = {
  set document(
    title: meta.title + " — " + meta.doc_kind,
    author: meta.owner,
    keywords: (
      "game design", "GDD", "notatree-uo", "Rafdonia",
      "RFC-0033", "ECSR", "Flecs", "Ultima Online", "IA legível",
    ),
  )

  set text(
    font: font-body,
    size: 9.8pt,
    fill: ink,
    lang: "pt",
    region: "BR",
    hyphenate: true,
    number-type: "lining",
  )

  set par(
    leading: 0.72em,
    spacing: 0.95em,
    justify: true,
  )

  set page(
    paper: "a4",
    fill: ivory,
    margin: (top: 2.7cm, bottom: 2.9cm, left: 2.8cm, right: 2.8cm),
    header-ascent: 0.95cm,
    footer-descent: 1.0cm,
    header: context {
      let loc = here()
      let pg = counter(page).get().first()
      let on-page = query(heading.where(level: 1)).filter(h => h.location().page() == loc.page())
      if pg > 2 and on-page.len() == 0 {
        let before = query(selector(heading.where(level: 1)).before(loc))
        let current-ch = if before.len() > 0 { before.last().body } else { meta.doc_kind }
        grid(
          columns: (auto, 1fr),
          align: (left + bottom, right + bottom),
          text(
            font: font-ui,
            size: 6.8pt,
            weight: "semibold",
            tracking: 0.16em,
            fill: muted,
            upper(meta.title),
          ),
          text(
            font: font-body,
            size: 8.0pt,
            style: "italic",
            fill: muted,
            current-ch,
          ),
        )
        v(3.5pt)
        line(length: 100%, stroke: 0.35pt + rule-mid)
      }
    },
    footer: context {
      let pg = counter(page).get().first()
      if pg > 2 {
        align(center, text(
          font: font-body,
          size: 8.4pt,
          fill: muted,
          [— #h(5pt) #pg #h(5pt) —],
        ))
      }
    },
  )

  // Numeração romana para capítulos (I, II, …) e arábica para subseções (I.1)
  set heading(numbering: (..nums) => {
    let arr = nums.pos()
    if arr.len() == 1 {
      numbering("I", arr.at(0))
    } else if arr.len() == 2 {
      numbering("I", arr.at(0)) + "." + str(arr.at(1))
    } else {
      none
    }
  })

  // Capítulo — abertura serena de livro
  show heading.where(level: 1): it => {
    pagebreak(weak: true)
    v(1.45cm)
    block(width: 100%, breakable: false, below: 1.35em, sticky: true)[
      #set par(justify: false)
      #if it.numbering != none [
        #text(
          font: font-ui,
          size: 7.4pt,
          weight: "semibold",
          tracking: 0.18em,
          fill: cinnabar,
          upper[Capítulo #counter(heading).display("I")],
        )
        #v(6pt)
      ]
      #text(
        font: font-display,
        size: 23.5pt,
        weight: "regular",
        fill: ink,
        hyphenate: false,
        it.body,
      )
      #v(10pt)
      #grid(
        columns: (3.2cm, 1fr),
        gutter: 0pt,
        align: horizon,
        line(length: 100%, stroke: 0.85pt + brass),
        line(length: 100%, stroke: 0.35pt + rule-mid),
      )
    ]
  }

  // Subseção — serifa clássica nítida
  show heading.where(level: 2): it => {
    v(1.65em, weak: true)
    block(breakable: false, below: 0.58em, sticky: true)[
      #set par(justify: false)
      #text(
        font: font-body,
        size: 12.6pt,
        weight: "bold",
        fill: ink,
        hyphenate: false,
      )[#if it.numbering != none [#text(fill: brass, weight: "regular")[#counter(heading).display(it.numbering)]#h(8pt)]#it.body]
    ]
  }

  // Sub-subseção — versaletes rastreadas sem numeração
  show heading.where(level: 3): it => {
    v(1.25em, weak: true)
    block(breakable: false, below: 0.38em, sticky: true)[
      #set par(justify: false)
      #text(
        font: font-ui,
        size: 7.9pt,
        weight: "semibold",
        tracking: 0.12em,
        fill: lapis,
        upper(it.body),
      )
    ]
  }

  // Código inline — sem pílula cinza (prosa de livro)
  show raw.where(block: false): it => text(
    font: font-mono,
    size: 8.3pt,
    fill: rgb("#2B4154"),
    it,
  )

  // Blocos de código — papel tonal com fio esquerdo fino
  show raw.where(block: true): it => block(
    width: 100%,
    breakable: false,
    fill: wash,
    stroke: (left: 1.3pt + lapis),
    inset: (left: 12pt, right: 10pt, top: 8pt, bottom: 8pt),
    above: 1.0em,
    below: 1.15em,
    {
      set par(justify: false, leading: 0.52em)
      text(font: font-mono, size: 7.65pt, fill: ink, it)
    },
  )

  // Listas arejadas e alinhadas à esquerda
  set list(
    marker: text(fill: brass, size: 7pt, [◆]),
    indent: 0.3em,
    body-indent: 0.65em,
    spacing: 0.58em,
  )
  set enum(
    indent: 0.3em,
    body-indent: 0.65em,
    spacing: 0.58em,
  )
  show list: set par(justify: false)
  show enum: set par(justify: false)

  // Tabelas Booktabs — sem listras zebra, sem bordas verticais
  set table(
    stroke: (x, y) => (
      top: if y == 0 { 0.85pt + rule-strong } else { none },
      bottom: if y == 0 { 0.6pt + ink } else { 0.32pt + rule-light },
      left: none,
      right: none,
    ),
    inset: (x: 6pt, y: 5.8pt),
    fill: none,
    align: left + top,
  )
  show table: it => block(
    width: 100%,
    above: 0.9em,
    below: 1.1em,
    {
      set par(justify: false, leading: 0.56em)
      set text(number-width: "tabular")
      it
      v(-0.4pt)
      line(length: 100%, stroke: 0.85pt + rule-strong)
    },
  )
  show table.cell.where(y: 0): set text(
    font: font-ui,
    size: 7.1pt,
    weight: "semibold",
    tracking: 0.08em,
    fill: ink-soft,
  )
  show table.cell.where(y: 0): upper
  show table.cell: set text(
    font: font-body,
    size: 8.45pt,
    fill: ink,
  )

  // Citações editoriais
  show quote.where(block: true): it => block(
    width: 100%,
    breakable: false,
    stroke: (left: 1.3pt + brass),
    fill: wash,
    inset: (left: 15pt, right: 12pt, top: 9pt, bottom: 9pt),
    above: 1.1em,
    below: 1.25em,
    {
      set par(justify: false, leading: 0.64em)
      text(font: font-body, style: "italic", size: 10.0pt, fill: ink-soft, it.body)
    },
  )

  show link: it => text(fill: lapis, it)

  body
}

// -----------------------------------------------------------------------------
// Página 1 — Capa em linho obsidiana com moldura fina e emblema geométrico
// -----------------------------------------------------------------------------
#let cover-page(meta, emblem) = page(
  paper: "a4",
  margin: 0pt,
  fill: obsidian,
  header: none,
  footer: none,
)[
  // Moldura dupla fina de encadernação
  #place(
    top + left,
    dx: 1.3cm,
    dy: 1.3cm,
    rect(
      width: 210mm - 2.6cm,
      height: 297mm - 2.6cm,
      stroke: 0.55pt + brass-cover.transparentize(45%),
      fill: none,
    ),
  )
  #place(
    top + left,
    dx: 1.48cm,
    dy: 1.48cm,
    rect(
      width: 210mm - 2.96cm,
      height: 297mm - 2.96cm,
      stroke: 0.25pt + brass-cover.transparentize(72%),
      fill: none,
    ),
  )

  #block(
    width: 100%,
    height: 100%,
    inset: (left: 2.6cm, right: 2.6cm, top: 3.1cm, bottom: 2.7cm),
  )[
    #set par(justify: false)
    #align(center)[
      #text(
        font: font-ui,
        size: 7.8pt,
        weight: "semibold",
        tracking: 0.26em,
        fill: brass-cover,
        upper[#meta.doc_kind #h(8pt) · #h(8pt) Edição Viva],
      )

      #v(2.1cm)
      #emblem
      #v(2.0cm)

      #text(
        font: font-display,
        size: 42pt,
        weight: "regular",
        tracking: 0.03em,
        fill: rgb("#F5F0E6"),
        meta.title,
      )

      #v(0.55cm)
      #line(length: 3.2cm, stroke: 0.75pt + brass-cover)
      #v(0.55cm)

      #block(width: 86%)[
        #text(
          font: font-body,
          size: 13.5pt,
          style: "italic",
          fill: rgb("#D8D1C4"),
          meta.subtitle,
        )
      ]

      #v(1fr)

      #line(length: 2.0cm, stroke: 0.35pt + brass-cover.transparentize(55%))
      #v(0.45cm)
      #text(
        font: font-ui,
        size: 7.4pt,
        weight: "semibold",
        tracking: 0.20em,
        fill: rgb("#B8B0A0"),
        upper[Versão #meta.version #h(8pt) · #h(8pt) RFC-0033 #h(8pt) · #h(8pt) #meta.date_display],
      )
    ]
  ]
]

// -----------------------------------------------------------------------------
// Página 2 — Frontispício / Falsa folha de rosto
// -----------------------------------------------------------------------------
#let half-title-page(meta, targets) = page(
  paper: "a4",
  margin: (top: 3.4cm, bottom: 3.0cm, left: 3.2cm, right: 3.2cm),
  fill: ivory,
  header: none,
  footer: none,
)[
  #set par(justify: false)
  #v(1.2cm)
  #align(center)[
    #text(
      font: font-display,
      size: 20pt,
      weight: "regular",
      tracking: 0.04em,
      fill: ink,
      meta.title,
    )
    #v(0.45cm)
    #line(length: 2.4cm, stroke: 0.6pt + brass)
    #v(0.45cm)
    #text(
      font: font-ui,
      size: 7.6pt,
      weight: "semibold",
      tracking: 0.16em,
      fill: muted,
      upper(meta.doc_kind),
    )
    #v(2.6cm)
    #block(width: 84%)[
      #set par(leading: 0.78em)
      #text(
        font: font-body,
        size: 11.2pt,
        style: "italic",
        fill: ink-soft,
      )[“Um mundo não é uma árvore de classes — é uma rede viva de pessoas, pedras, contratos, cicatrizes e tempos que se bifurcam.”]
    ]
    #v(0.45cm)
    #text(
      font: font-ui,
      size: 7.2pt,
      tracking: 0.14em,
      fill: muted,
      upper[Monografia Sistêmica · Arquitetura ECSR],
    )
  ]

  #v(1fr)

  #line(length: 100%, stroke: 0.7pt + rule-strong)
  #v(0.45cm)
  #grid(
    columns: (1fr, 1fr),
    gutter: 18pt,
    [
      #text(font: font-ui, size: 6.7pt, tracking: 0.14em, fill: brass, upper[*Edição & Referência*])
      #v(4pt)
      #text(font: font-body, size: 8.6pt, fill: ink)[
        Versão #meta.version · #meta.date\
        Base normativa: RFC-0033 (Accepted)\
        Fundação técnica: `main@2168c1f`\
        Fonte editável: `docs/design/gdd/`
      ]
    ],
    [
      #text(font: font-ui, size: 6.7pt, tracking: 0.14em, fill: brass, upper[*Dimensões Alvo do Shard*])
      #v(4pt)
      #text(font: font-body, size: 8.6pt, fill: ink)[
        Escala: #targets.players_online jogadores · #targets.mobiles_world móbiles\
        Mentes ativas: #targets.thinking_minds (Jev · ML · LLM)\
        Relógio fixo: #targets.tick_rate_hz (tick de #targets.tick_budget_ms)\
        Atol de Rafdonia: #targets.rafdonia_size (#targets.rafdonia_cells células)
      ]
    ],
  )
  #v(0.55cm)
  #line(length: 100%, stroke: 0.35pt + rule-mid)
  #v(0.35cm)
  #text(font: font-body, size: 8.0pt, style: "italic", fill: muted)[
    Regra editorial (#text(style: "normal", `one-owner-per-fact`)): invariantes de código residem em
    #text(style: "normal", `AGENTS.md`); racional de engenharia reside em
    #text(style: "normal", `docs/rfcs/`); esta monografia sintetiza a visão holística de game design,
    mantida em texto puro Typst e versionada no Git.
  ]
  #v(0.35cm)
  #line(length: 100%, stroke: 0.7pt + rule-strong)
]

// -----------------------------------------------------------------------------
// Página final — Colofão de arquivo
// -----------------------------------------------------------------------------
#let colophon-page(meta) = page(
  paper: "a4",
  margin: (top: 3.6cm, bottom: 3.2cm, left: 3.6cm, right: 3.6cm),
  fill: ivory,
  header: none,
  footer: none,
)[
  #set par(justify: false)
  #v(1fr)
  #align(center)[
    #line(length: 2.0cm, stroke: 0.6pt + brass)
    #v(0.7cm)
    #text(
      font: font-ui,
      size: 7.4pt,
      weight: "semibold",
      tracking: 0.22em,
      fill: cinnabar,
      upper[Colofão],
    )
    #v(0.7cm)
    #block(width: 82%)[
      #set par(leading: 0.8em)
      #text(font: font-body, size: 9.4pt, fill: ink-soft)[
        Esta edição viva do documento de game design de *#meta.title* foi composta
        inteiramente em *Typst 0.15*, sem pacotes externos, para compilação
        reprodutível e revisão linha a linha em Git.
      ]
    ]
    #v(0.9cm)
    #block(width: 82%)[
      #set par(leading: 0.76em)
      #text(font: font-body, size: 8.6pt, style: "italic", fill: muted)[
        Títulos em *Noto Serif Display* · Corpo em *TeX Gyre Pagella* (9,8 pt, entrelinha 0,72 em)\
        Metadados e tabelas em *Source Sans Pro* · Identificadores em *Source Code Pro*\
        Doze pranchas vetoriais nativas · Papel digital marfim (`#FAF8F3`)
      ]
    ]
    #v(0.9cm)
    #line(length: 1.2cm, stroke: 0.4pt + rule-strong)
    #v(0.45cm)
    #text(font: font-ui, size: 7.0pt, tracking: 0.16em, fill: muted, upper[
      #meta.version · #meta.date · docs/design/gdd/
    ])
    #v(0.7cm)
    #line(length: 2.0cm, stroke: 0.6pt + brass)
  ]
  #v(1fr)
]
