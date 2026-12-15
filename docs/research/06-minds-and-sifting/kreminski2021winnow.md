---
citekey: kreminski2021winnow
title: "Winnow: A Domain-Specific Language for Incremental Story Sifting"
authors: ["Max Kreminski", "Melanie Dickinson", "Michael Mateas"]
year: 2021
venue: "Proceedings of the AAAI Conference on Artificial Intelligence and Interactive Digital Entertainment"
venue_short: "AIIDE"
doi: "10.1609/aiide.v17i1.18903"
url: "https://doi.org/10.1609/aiide.v17i1.18903"
pillar: 06-minds-and-sifting
status: experiment-candidate
verified: "OpenAlex W4313046759, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Winnow: A Domain-Specific Language for Incremental Story Sifting

> Winnow is a small query language for story sifting that matches patterns incrementally as events arrive, keeping partial matches alive.

## Core mechanism
- Sifting patterns written as sequences of event clauses with variables, constraints and negation windows.
- Compiled to incremental matchers: each new event advances or kills partial matches, no re-query of history.
- Partial matches expose stories in progress, not only completed ones.

## Quantifiable metric / invariant
- Cost per event proportional to live partial matches; completed matches per 1,000 events.
- Observable here: matches per tick over `drain_facts`, and partial-match count as a bounded queue.

## Mapping to notatree-uo
- The `ChroniclerSidecar` (RFC-0018 §7) reads the op-log; Winnow-style patterns are the chronicler's query layer, compiled to incremental state over facts.
- Partial matches are also wake reasons for minds (RFC-0018 §2).

## Falsifiable experiment idea
- A Winnow-style 'betrayal' pattern over the op-log of experiment 0001 finds the same matches incrementally as a full rescan, with partial-match memory bounded per pattern.

_Card for human review only. RFC promotion is the owner's decision._
