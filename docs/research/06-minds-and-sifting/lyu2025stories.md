---
citekey: lyu2025stories
title: "Stories from the Bottom Up: Emergent Narratives with Composable Story Sifting Patterns"
authors: ["Qianwen Lyu", "David E. Millard", "Nicholas M. Gibbins"]
year: 2025
venue: "International Conference on the Foundations of Digital Games (FDG)"
venue_short: "FDG"
doi: "10.1145/3723498.3723809"
url: "https://doi.org/10.1145/3723498.3723809"
pillar: 06-minds-and-sifting
status: triaged
verified: "OpenAlex W4410237378, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Stories from the Bottom Up: Emergent Narratives with Composable Story Sifting Patterns

> Composable sifting patterns: higher-level stories are built from lower-level matched events, with an incremental sifter that curates compound events.

## Core mechanism
- An event-based rules system where patterns are building blocks; matched patterns emit compound events that other patterns consume (per abstract).
- Demonstrated on an alien-invasion simulation with an incremental sifter.
- Stability and complexity tests: sifter cost as agent count and map size grow.

## Quantifiable metric / invariant
- Sifter cost per tick against agent count and map size; stability of match counts across runs.
- Observable here: compound facts per tick and sifter time per tick in `ChroniclerSidecar`.

## Mapping to notatree-uo
- Compound events fit the op-log directly: a matched pattern writes a new fact that later patterns read, so the chronicler builds stories in layers (RFC-0018 §7).
- The prior work that `lyu2026narrative` builds on.
- Found as a paper citing `kreminski2021winnow` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- Two-level patterns (theft, then theft-and-revenge built from it) find the same revenge stories in scenario 0001 as a flat pattern, with sifter time per tick growing linearly in entity count.

_Card for human review only. RFC promotion is the owner's decision._
