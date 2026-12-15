---
citekey: ma2026dune
title: "DUNE: Keeping Derived Memories Consistent with Changing Facts"
authors: ["Kexin Ma", "Meng Zhang", "Shenglin Chen", "Changwu Zhang", "Shixuan Liu", "Ruochun Jin"]
year: 2026
venue: "arXiv"
venue_short: "arXiv"
doi: "10.48550/arxiv.2612.03740"
url: "https://doi.org/10.48550/arxiv.2612.03740"
pillar: 06-minds-and-sifting
status: triaged
verified: "OpenAlex W7242470752, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# DUNE: Keeping Derived Memories Consistent with Changing Facts

> When an agent's stored fact changes, conclusions and plans derived from it must change too; treat them as materialised views over a dependency graph.

## Core mechanism
- Defines derived memories by analogy with materialised views and incremental view maintenance (per abstract).
- DUNE maps evidence to nodes and dependencies to edges, then propagates source updates through the graph.
- DRM-bench: 3,200 two-session scenarios over semantic, episodic and procedural memory.

## Quantifiable metric / invariant
- Source update accuracy 84.8% and derived update accuracy 73.6% on DRM-bench (as reported).
- Observable here: share of a mind's plans whose cited facts were superseded before the plan ran.

## Mapping to notatree-uo
- A mind's beliefs, plans and `Opinion`s are derived from logged facts; with each derivation recorded as a dependency, a superseded fact can wake exactly the minds and plans that rest on it (RFC-0018 §2, §5).
- The causal record that RFC-0018 already requires on commands is the dependency edge.
- Found as a paper citing `budiu2023dbsp` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- When a fact a `Notable` mind's plan cites is superseded, dependency-driven invalidation drops the stale plan before it runs in every case in scenario 0001, while time-based expiry misses some.

_Card for human review only. RFC promotion is the owner's decision._
