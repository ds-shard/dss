---
citekey: earle2022illuminating
title: "Illuminating diverse neural cellular automata for level generation"
authors: ["Sam Earle", "Justin Snider", "Matthew C. Fontaine", "Stefanos Nikolaidis", "Julian Togelius"]
year: 2022
venue: "Genetic and Evolutionary Computation Conference (GECCO)"
venue_short: "GECCO"
doi: "10.1145/3512290.3528754"
url: "https://doi.org/10.1145/3512290.3528754"
pillar: 01-procedural-worlds
status: triaged
verified: "OpenAlex W3199753215, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Illuminating diverse neural cellular automata for level generation

> Neural cellular automata trained with MAP-Elites give a whole archive of diverse level generators instead of one.

## Core mechanism
- Generator = neural cellular automaton (NCA) iterating a local update rule from a seed grid.
- Quality-diversity search (MAP-Elites / CMA-ME) optimises NCA weights over behaviour descriptors (e.g. path length, symmetry).
- Output is an archive of generators covering the descriptor space.

## Quantifiable metric / invariant
- QD score `sum over filled cells of quality`, archive coverage `filled / total cells`.
- Observable: coverage of a 2-D descriptor grid (e.g. walkable ratio x settlement count) per batch of chunks.

## Mapping to notatree-uo
- Biome and district generators for `uo-data::procgen`: an archive keyed by descriptors lets the world pick a generator per region instead of one global style.
- Local update rules fit chunked streaming: each NCA step reads only neighbours.

## Falsifiable experiment idea
- An archive of NCA district generators reaches higher coverage of a (walkable ratio x building count) grid than tuning `FractalConfig` by random search at equal evaluations.

_Card for human review only. RFC promotion is the owner's decision._
