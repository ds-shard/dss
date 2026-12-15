---
citekey: devlin2021probabilistic
title: "Probabilistic Cellular Automata for Granular Media in Video Games"
authors: ["Jonathan Devlin", "Micah D. Schuster"]
year: 2021
venue: "The Computer Games Journal"
venue_short: "Comput. Games J."
doi: "10.1007/s40869-020-00122-4"
url: "https://doi.org/10.1007/s40869-020-00122-4"
pillar: 03-material-physics
status: experiment-candidate
verified: "OpenAlex W3049311037, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done, full text via the arXiv preprint 2008.06341 (2026-12-15)"
---

# Probabilistic Cellular Automata for Granular Media in Video Games

> Falling sand as a 2x2 block cellular automaton where only the toppling of stacked grains is random with probability p; p above 0.5 looks granular, p at or below 0.5 looks like a viscous fluid.

## Core mechanism
- 2-D lattice, one byte per cell (occupied or empty), updated in 2x2 Margolus blocks. The authors add a second block shift so the pattern repeats every 4 iterations, which stops grains from toppling only one way and sticking to left-hand slopes.
- Most block transitions are fixed. Only the two where grains are stacked vertically fire with probability p, a single knob standing in for friction and irregular grain shape (the other transitions could also be made random; not tested).
- Shown on a side-view hourglass: with p = 1 one slope fills before the other; with p < 1 the pile is thinner, taller and settles more slowly.

## Quantifiable metric / invariant
- Single parameter p: p > 0.5 judged granular, p <= 0.5 "more like a viscous fluid". Judged by eye on 10,000 averaged runs of a 61x61 grid; no angle of repose or flow rate is measured.
- Cost per iteration on an i7-6700K: 3.08 ms at 640x480, 21.51 ms at 1920x1080, 85.88 ms at 3840x2160 (visualisation included, which the authors say dominated).
- Measurable here: steady-state angle of repose and settling time as functions of p, and ticks per settled pile.

## Mapping to notatree-uo
- B1 terrain materials (sand, ash, `MiasmaResidue`) as a local integer rule on `TerrainMark` cells, with p as a material property instead of a per-material branch.
- The random draw must come from a seeded, order-independent hash of (cell, tick), as `uo-data::procgen` does, so the 2x2 block update replays bit-identically from the op-log.
- Only active cells need updating; the authors propose skipping static regions for large grids, which fits sparse terrain marks.

## Falsifiable experiment idea
- A seeded Margolus sand rule on terrain marks gives a steady-state angle of repose that rises with p and replays bit-identically from the op-log over 1,000 seeds.

_Card for human review only. RFC promotion is the owner's decision._
