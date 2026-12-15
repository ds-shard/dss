---
citekey: aotani2026commit
title: "Commit-Window Observation Contracts for Reactive Entity-Component Systems"
authors: ["Tomoyuki Aotani", "Tetsuo Kamina"]
year: 2026
venue: "Proceedings of the ACM on Programming Languages"
venue_short: "PACMPL"
doi: "10.1145/3839467"
url: "https://doi.org/10.1145/3839467"
pillar: 02-ecsr-and-deep-time
status: triaged
verified: "OpenAlex W7170408681, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Commit-Window Observation Contracts for Reactive Entity-Component Systems

> A calculus for what observers of an ECS may see when structural changes are batched per commit window, with schedule independence proved in Rocq.

## Core mechanism
- RxTCoreECS adds a transactional reactive layer to a core ECS model (per abstract).
- Two-tier notifications: an eventful trace of each operation, and a net-effect delta per cell for each commit window.
- Proves observational equivalence, schedule independence under write-disjointness, and correctness of a continuous-query cache; all mechanised in Rocq.

## Quantifiable metric / invariant
- Invariant: observers that are order-insensitive within a window see the same net delta whatever the schedule, when systems write disjoint cells.
- Observable here: per-tick fact deltas from `drain_facts` compared across two system orders in `HeadlessShard`.

## Mapping to notatree-uo
- Flecs defers structural changes and runs observers; this gives a precise contract for what a chronicler or mind may observe within one tick (RFC-0018 §7).
- The net-effect delta per window is the same object DBSP calls a Z-set change, so it links `budiu2023dbsp` to Flecs.
- Found as a paper citing `budiu2023dbsp` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- Running the 1,137-entity scenario with two orders of write-disjoint systems yields identical per-tick net fact deltas, while one pair of overlapping systems shows a measurable difference.

_Card for human review only. RFC promotion is the owner's decision._
