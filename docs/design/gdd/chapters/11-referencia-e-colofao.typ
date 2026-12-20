#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Decisões Abertas, Glossário e Rastreabilidade

Um GDD honesto registra tanto o que está decidido quanto o que ainda depende do
*owner* ou de experimentos. Perguntas resolvidas não são apagadas: mudam de estado e
apontam para a seção que as resolveu.

== Perguntas de Design Abertas

#{
  show table.cell: set text(size: 7.8pt)
  table(
    columns: (1.0cm, 3.0cm, 1fr, 2.2cm, 1.7cm),
    table.header([ID], [Tópico], [Impacto no jogo], [Dono], [Estado]),
    ..data.open_questions.rows.map(q => (
      raw(q.id),
      [*#q.topic*],
      q.impact,
      text(size: 7.2pt, fill: muted, q.owner),
      status-mark(q.status),
    )).flatten(),
  )
}

== Glossário

#table(
  columns: (3.2cm, 1fr),
  table.header([Termo], [Definição no contexto do *notatree-uo*]),
  ..data.glossary.rows.map(g => (
    [*#g.term*],
    g.def,
  )).flatten(),
)

== Matriz de Rastreabilidade (Uma Fonte por Fato)

Este documento *conecta* decisões sem duplicar invariantes de código. Quando houver
conflito, vence o documento autoritativo da coluna da esquerda.

#table(
  columns: (3.4cm, 1fr, 2.2cm),
  table.header([Documento autoritativo], [O que governa], [Onde aparece]),
  ..data.traceability.rows.map(t => (
    raw(t.doc),
    t.role,
    text(size: 7.6pt, fill: lapis, t.gdd),
  )).flatten(),
)

== Histórico de Revisões

#table(
  columns: (2.3cm, 2.1cm, 2.4cm, 1fr),
  table.header([Versão], [Data], [Ref], [Resumo]),
  ..data.changelog.rows.map(c => (
    [*#c.version*],
    c.date,
    raw(c.ref),
    c.summary,
  )).flatten(),
)

== Como Manter Este GDD Vivo

#editorial-note("Fluxo de edição e versionamento", [
  + *Mude a fonte autoritativa primeiro:* se uma RFC ou `AGENTS.md` muda um comportamento,
    o mesmo PR ajusta o resumo aqui.
  + *Dados em `data.toml`:* metas, pilares, cronograma de portais, bestiário, frentes,
    riscos, perguntas abertas, glossário e changelog ficam fora do layout.
  + *Prosa em `chapters/*.typ`:* um arquivo por capítulo, texto puro e `git diff` legível.
  + *Compile offline:* `typst compile docs/design/gdd/main.typ docs/design/gdd/notatree-uo-gdd.pdf`
    (ou `typst watch`).
  + *Registre a revisão:* nova linha em `[changelog]` e, se uma pergunta for resolvida,
    mude seu estado em `[open_questions]` em vez de apagá-la.
], color: brass)
