---
citekey: tasnim2026semantics
title: "The Semantics of Entity Component System"
authors: ["Anisha Tasnim", "Tian Zhao"]
year: 2026
venue: "ACM SIGAPP Applied Computing Review"
venue_short: "ACM SIGAPP ACR"
doi: "10.1145/3828534.3828535"
url: "https://doi.org/10.1145/3828534.3828535"
pillar: 02-ecsr-and-deep-time
status: triaged
verified: "OpenAlex W7168235613, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# The Semantics of Entity Component System

> The journal version of the archetype ECS formalisation, adding deferred structural mutation and a GPU-resident variant.

## Core mechanism
- Formalises entity creation, system execution, deferred structural mutation and archetype migration (per abstract).
- Extends the model to GPU-resident execution with a reference Tower Defense simulation.
- Reports about 6.4 to 6.8 times the steady-state throughput of the CPU baseline.

## Quantifiable metric / invariant
- Invariant family as in `tasnim2026essence`, plus: deferred mutations applied at the sync point give the same state as applying them in order.
- Observable here: state hash after a tick with deferred vs immediate structural changes.

## Mapping to notatree-uo
- Same authors as `tasnim2026essence`; the new part is deferred mutation, which is how Flecs applies structural changes inside systems.
- The GPU part uses float simulation and is out of scope for B1 integer chemistry and B6 determinism.
- Found as a paper citing `tasnim2026essence` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- A property test in `uo-ecsr` that applies random structural changes deferred and immediately gives the same world snapshot for 10,000 command sequences.

_Card for human review only. RFC promotion is the owner's decision._
