// =============================================================================
// notatree-uo — Documento de Game Design (Monografia Editorial em Typst)
// Alinhado à RFC-0033 (Ilha de Rafdonia & Labirinto de Dois Portais).
//
// Compilação: typst compile docs/design/gdd/main.typ docs/design/gdd/notatree-uo-gdd.pdf
// Live watch: typst watch   docs/design/gdd/main.typ docs/design/gdd/notatree-uo-gdd.pdf
// =============================================================================

#import "theme.typ": *
#import "components.typ": *

#let data = toml("data.toml")

#show: apply-theme.with(data.meta)

// 1. Capa em linho obsidiana
#cover-page(data.meta, rafdonia-cover-emblem())

// 2. Frontispício (falsa folha de rosto)
#half-title-page(data.meta, data.targets)

// 3. Sumário sereno e Guia de Leitura
#pagebreak(weak: true)
#v(1.1cm)
#text(font: font-ui, size: 7.4pt, weight: "semibold", tracking: 0.18em, fill: cinnabar, upper[Navegação])
#v(6pt)
#text(font: font-display, size: 24pt, weight: "regular", fill: ink)[Sumário]
#v(10pt)
#grid(
  columns: (3.2cm, 1fr),
  align: horizon,
  line(length: 100%, stroke: 0.85pt + brass),
  line(length: 100%, stroke: 0.35pt + rule-mid),
)
#v(1.0em)

#{
  set par(justify: false, leading: 0.50em, spacing: 0.30em)
  set text(font: font-body, size: 8.9pt, fill: ink)
  show outline.entry.where(level: 1): it => {
    v(0.55em, weak: true)
    strong(it)
  }
  show outline.entry.where(level: 2): it => {
    text(size: 8.2pt, fill: ink-soft, it)
  }
  outline(title: none, indent: 1.5em, depth: 2)
}

#v(1.2em)
#editorial-note("Como ler esta monografia", [
  O texto adota o padrão de *Living GDD*: abre por visão, pilares e tensões de design;
  descreve a geografia e o ciclo temporal de *Rafdonia e do Labirinto* (`RFC-0033`);
  separa os dados vivos (`data.toml`) da prosa (`chapters/*.typ`) para revisão limpa em Git;
  e preserva a disciplina `one-owner-per-fact`, referenciando sempre as RFCs autoritativas.
  Base atual: #raw(data.meta.snapshot_ref) (#data.meta.date).
], color: lapis)

#table(
  columns: (2.3cm, 1fr, 3.0cm),
  table.header([Capítulos], [Pergunta respondida], [Leitor principal]),
  [I – III], [Qual é a fantasia, como é Rafdonia e como funcionam o relógio dual e os dois portais?], [Todos],
  [IV – V], [Como funcionam desmaio/permadeath, essências, sociedade, crises e o Espelho?], [Design · Narrativa],
  [VI – VII], [Como operam IA em 3 camadas, Flecs v4 pleno, Pedras Mágicas e justiça forense?], [Engenharia · Econ.],
  [VIII – IX], [Como o cliente projeta o mundo e qual o plano do Vertical Slice?], [UX · Produção],
  [X – XI], [Que evidência já existe, quais são os riscos e o que segue em aberto?], [Liderança · QA],
)

// 4. Capítulos (numeração romana I .. XI)
#counter(heading).update(0)

#include "chapters/01-visao-e-pilares.typ"
#include "chapters/02-geografia-e-terreno.typ"
#include "chapters/03-loops-e-portais.typ"
#include "chapters/04-combate-e-essencias.typ"
#include "chapters/05-mundo-social.typ"
#include "chapters/06-ia-e-ecrs.typ"
#include "chapters/07-economia-e-justica.typ"
#include "chapters/08-cliente-e-ux.typ"
#include "chapters/09-vertical-slice-e-roadmap.typ"
#include "chapters/10-telemetria-e-riscos.typ"
#include "chapters/11-referencia-e-colofao.typ"

// 5. Colofão
#colophon-page(data.meta)
