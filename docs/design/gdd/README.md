# Game Design Document (Typst) — `notatree-uo`

Documento vivo, editável e versionável em **Typst** (100% offline, zero pacotes externos) que consolida a visão de game design do servidor seguindo práticas modernas de GDD sistêmico (*One-Page Pitch*, pilares + anti-pilares, *MDA*, *Core Loops* multiescala, evidência por simulação, registro de riscos, decisões abertas e matriz de rastreabilidade).

## Estrutura

```text
docs/design/gdd/
├── main.typ                     # Entrada principal (capa, sumário, capítulos)
├── theme.typ                    # Paleta editorial, tipografia, margens, cabeçalhos/rodapés
├── components.typ               # Cartões, badges, callouts e diagramas vetoriais nativos
├── data.toml                    # Dados estruturados (metas, pilares, tiers, paridade, riscos, OQs)
├── chapters/                    # Capítulos modulares em texto puro (ótimos para git diff/PR)
│   ├── 01-visao-e-pilares.typ          # I    Ficha, arquétipos, pilares, tensões, anti-pilares, MDA
│   ├── 02-geografia-e-terreno.typ      # II   Rafdonia, Perímetro Cinza, andares, Fendas, terreno vivo
│   ├── 03-loops-e-portais.typ          # III  Core loops, relógio dual, dois portais, FTUE, op-log
│   ├── 04-combate-e-essencias.typ      # IV   Combate, Downed/Permadead, essências, bestiário, química
│   ├── 05-mundo-social.typ             # V    Ontologia plana, tiers, crises, Mundo Espelho
│   ├── 06-ia-e-ecrs.typ                # VI   IA em 3 camadas, orçamento, Flecs v4 pleno
│   ├── 07-economia-e-justica.typ       # VII  Pedras Mágicas, drenos, lei, FragmentStone
│   ├── 08-cliente-e-ux.typ             # VIII Dual-track, capacidades, sinais diegéticos, MCP
│   ├── 09-vertical-slice-e-roadmap.typ # IX   Fases 0–3, critérios de saída, 15 frentes
│   ├── 10-telemetria-e-riscos.typ      # X    Perf, telemetria de design, Exp. 0001, riscos
│   └── 11-referencia-e-colofao.typ     # XI   Perguntas abertas, glossário, rastreabilidade
└── README.md
```

## Como compilar e editar

```bash
# Gerar PDF (compila offline em < 1s)
typst compile docs/design/gdd/main.typ docs/design/gdd/notatree-uo-gdd.pdf

# Prévia visual por página (PNG)
typst compile --format png --ppi 110 docs/design/gdd/main.typ /tmp/gdd-pages/page-{0p}-of-{t}.png

# Modo live-reload enquanto edita
typst watch docs/design/gdd/main.typ docs/design/gdd/notatree-uo-gdd.pdf
```

> **Snapshot e fluxo `data.toml`-first:** o conteúdo atual está sincronizado com a `RFC-0033` (Accepted) e `main@2168c1f`. Atualize primeiro metas, pilares, frentes, perguntas abertas, riscos e changelog em `data.toml`; edite prosa em `chapters/*.typ`.
> **Dica de versionamento:** versione sempre os arquivos `.typ` e `data.toml`. O PDF gerado (`*.pdf`) pode ser regenerado a qualquer momento a partir da fonte (ou gerado como artefato em CI se desejado).

## Regra editorial (`one-owner-per-fact`)

Este GDD **não substitui** os demais documentos do repositório:

- Regras e invariantes de código → [`AGENTS.md`](../../../AGENTS.md)
- Racional arquitetural e contratos → [`docs/rfcs/`](../../rfcs/README.md)
- Notas curtas de domínio e fila de execução → [`docs/design/social-world.md`](../social-world.md) e [`docs/design/basic-uo-parity.md`](../basic-uo-parity.md)
