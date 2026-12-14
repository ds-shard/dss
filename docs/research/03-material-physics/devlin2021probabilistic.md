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
status: seed
verified: "OpenAlex W3049311037, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "not read: abstract missing in OpenAlex, needs the paper"
---

# Probabilistic Cellular Automata for Granular Media in Video Games

> Probabilistic cellular automata for sand-like granular media in games (title-level only; OpenAlex has no abstract).

## Core mechanism
- Granular media simulated as a cellular automaton with probabilistic transition rules (from title; confirm in pass 1).
- Expected relevance: falling-sand style materials as cheap local rules.

## Quantifiable metric / invariant
- To fill after reading: angle of repose, flow rate, or per-cell update cost.

## Mapping to notatree-uo
- Candidate for B1 terrain materials (sand, ash, `MiasmaResidue` spreading) as local integer rules on `TerrainMark` cells.
- Probabilistic rules must draw from a seeded, order-independent hash (as `uo-data::procgen` does) to keep replay exact.

## Falsifiable experiment idea
- A seeded probabilistic sand rule on terrain marks reaches a stable angle of repose and replays bit-identically from the op-log.

_Card for human review only. RFC promotion is the owner's decision._
