---
citekey: tasnim2026essence
title: "The Essence of Entity Component System"
authors: ["Anisha Tasnim", "Tian Zhao"]
year: 2026
venue: "ACM Symposium on Applied Computing (SAC)"
venue_short: "ACM SAC"
doi: "10.1145/3748522.3779910"
url: "https://doi.org/10.1145/3748522.3779910"
pillar: 02-ecsr-and-deep-time
status: triaged
verified: "OpenAlex W7164045097, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# The Essence of Entity Component System

> A formal model of archetype ECS (entity creation, composition, systems, archetype migration) plus a benchmark showing why archetype layouts win.

## Core mechanism
- Formalises archetype ECS as compositional state transitions and states invariants of archetype organisation (per abstract).
- Covers entity creation, component composition, system execution and archetype migration.
- Benchmarks archetype ECS against alternative designs on a tower-defence simulation.

## Quantifiable metric / invariant
- Invariant family: every entity lives in exactly one archetype whose signature equals its component set.
- Observable here: archetype table count and migrations per tick (already bounded at `< 600` tables in experiment 0001).

## Mapping to notatree-uo
- Flecs is an archetype ECS; the formal model gives a vocabulary to state RFC-0001 and RFC-0018 §6 invariants (fragmenting vs `DontFragment` pairs) as properties.
- Relationship pairs are not covered by the abstract; check whether the model extends to `(Relation, target)`.

## Falsifiable experiment idea
- A property test asserting 'one archetype per entity, signature = component set' over random command sequences in `uo-ecsr` holds for 10,000 sequences, including relation churn.

_Card for human review only. RFC promotion is the owner's decision._
