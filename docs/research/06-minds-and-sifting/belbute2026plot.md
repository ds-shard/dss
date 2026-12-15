---
citekey: belbute2026plot
title: "The Plot Thickens as the Data Shrinks: Insights Into Compression-Based Story Sifting"
authors: ["Miguel Belbute", "Carlos Martinho"]
year: 2026
venue: "IEEE Conference on Games (CoG)"
venue_short: "IEEE CoG"
doi: "10.1109/cog67430.2026.11778630"
url: "https://doi.org/10.1109/cog67430.2026.11778630"
pillar: 06-minds-and-sifting
status: triaged
verified: "OpenAlex W7234300564, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# The Plot Thickens as the Data Shrinks: Insights Into Compression-Based Story Sifting

> Find salient events without hand-written patterns by clustering log entries with Normalized Compression Distance, then narrate the survivors with an LLM.

## Core mechanism
- Normalized Compression Distance with off-the-shelf compressors, then hierarchical clustering to pick distinctive gameplay events (per abstract).
- LLM narrative generation from the filtered log; applied to RimWorld gameplay logs.
- Studies how the filtering threshold trades narrative salience against context.

## Quantifiable metric / invariant
- `NCD(x, y) = (C(xy) - min(C(x), C(y))) / max(C(x), C(y))` with compressor C.
- Observable here: share of op-log facts kept at a threshold, and reviewer ratings of the narrated result.

## Mapping to notatree-uo
- A pattern-free complement to Winnow: the chronicler can rank op-log windows by NCD before spending LLM budget (RFC-0018 §1), like `kreminski2022select` but domain-agnostic.
- Deterministic and cheap: a compressor over serialised facts needs no model call, so it can run on replay.
- Found as a paper citing `kreminski2022select` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- NCD-filtered windows of the scenario 0001 op-log contain more of the hand-labelled story events than random windows of the same size.

_Card for human review only. RFC promotion is the owner's decision._
