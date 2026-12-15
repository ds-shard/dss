---
citekey: deo2024shepherd
title: "Shepherd: An Incremental Story Sifting-Based Drama Manager"
authors: ["Sage Deo", "Jonathan Chung", "Joshua McCoy"]
year: 2024
venue: "Proceedings of the AAAI Conference on Artificial Intelligence and Interactive Digital Entertainment"
venue_short: "AIIDE"
doi: "10.1609/aiide.v20i1.31887"
url: "https://doi.org/10.1609/aiide.v20i1.31887"
pillar: 06-minds-and-sifting
status: triaged
verified: "OpenAlex W4404445418, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Shepherd: An Incremental Story Sifting-Based Drama Manager

> A drama manager that uses incremental story sifting to nudge fully autonomous characters toward narratively interesting choices, with no human in the loop.

## Core mechanism
- Incremental sifting finds partial stories that could become interesting if followed up (per abstract).
- The drama manager guides autonomous characters toward the choices that complete them.

## Quantifiable metric / invariant
- Completed stories per run with and without the manager (abstract gives no formula; confirm in pass 2).

## Mapping to notatree-uo
- Partial matches from a Winnow-style sifter become nudges for minds: a crisis or chronicler mind issues budgeted, logged commands (RFC-0018 §5).
- Same design space as `clothier2023awash` and `lyu2026narrative`.
- Found as a paper citing `kreminski2021winnow` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- With a Shepherd-style nudge on partial 'betrayal' matches, scenario 0001 completes more betrayal arcs per day, each nudge visible as a logged command with a causal record.

_Card for human review only. RFC promotion is the owner's decision._
