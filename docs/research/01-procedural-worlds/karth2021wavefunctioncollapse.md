---
citekey: karth2021wavefunctioncollapse
title: "WaveFunctionCollapse: Content Generation via Constraint Solving and Machine Learning"
authors: ["Isaac Karth", "Adam M. Smith"]
year: 2021
venue: "IEEE Transactions on Games"
venue_short: "IEEE ToG"
doi: "10.1109/tg.2021.3076368"
url: "https://doi.org/10.1109/tg.2021.3076368"
pillar: 01-procedural-worlds
status: triaged
verified: "OpenAlex W3159355785, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# WaveFunctionCollapse: Content Generation via Constraint Solving and Machine Learning

> WFC is constraint propagation over local adjacency patterns learned from an example; the paper formalises it and places it in PCG and ML.

## Core mechanism
- Learns NxN pattern tiles and their legal adjacencies from one example image or map.
- Generates by observe (collapse the lowest-entropy cell) and propagate (arc consistency) until done or contradiction.
- Relates WFC to constraint solving and to ML (sample-based learning of local statistics).

## Quantifiable metric / invariant
- Cell choice uses Shannon entropy `H(c) = -sum_p w_p log w_p` over remaining patterns.
- Observable: contradiction rate per chunk, and pattern histogram distance between output and example.

## Mapping to notatree-uo
- Streaming statics placement on top of `uo-data::procgen` biomes: learn adjacency from existing UO maps (towns, forests) and fill chunks consistently at their borders (RFC-0006 A1, RFC-0009).
- Border consistency across lazily generated blocks is the open problem; seed each block from coordinates like `FractalTerrain` does.

## Falsifiable experiment idea
- A WFC statics filler seeded by block coordinates produces bit-identical blocks in any request order and a contradiction rate below 1% over 10,000 blocks.

_Card for human review only. RFC promotion is the owner's decision._
