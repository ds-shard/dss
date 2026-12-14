---
citekey: zhang2023arbitrarily
title: "Arbitrarily Scalable Environment Generators via Neural Cellular Automata"
authors: ["Yulun Zhang", "Matthew C. Fontaine", "Varun Bhatt", "Stefanos Nikolaidis", "Jiaoyang Li"]
year: 2023
venue: "Advances in Neural Information Processing Systems (NeurIPS)"
venue_short: "NeurIPS"
doi: "10.52202/075280-2499"
url: "https://doi.org/10.52202/075280-2499"
pillar: 01-procedural-worlds
status: experiment-candidate
verified: "OpenAlex W7133203655, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Arbitrarily Scalable Environment Generators via Neural Cellular Automata

> Train NCA generators with quality-diversity on small maps, then grow them to arbitrarily large maps with the same regular patterns.

## Core mechanism
- Optimises NCA environment generators (not environments) with QD algorithms on small grids (per abstract).
- At test time the same local rule generates arbitrarily large environments with consistent patterns.
- Shown on multi-robot warehouses with up to 2,350 robots, and for scaling a single-agent RL policy.

## Quantifiable metric / invariant
- Throughput of agents moving through the generated map; pattern regularity holds as size grows.
- Observable here: mean path cost and congestion of N wandering mobiles on generated chunks of growing size.

## Mapping to notatree-uo
- Directly targets RFC-0006 A1 streaming: train small, stream large. Candidate generator for town and road layouts that `creatures` and minds traverse (RFC-0019).
- Generated layouts enter the world as data blocks, so replay never re-runs the generator.

## Falsifiable experiment idea
- Mobiles wandering a 4x larger NCA-generated district keep the same mean path cost per tile as on the training size, while a fractal-noise district of equal size does not.

_Card for human review only. RFC promotion is the owner's decision._
