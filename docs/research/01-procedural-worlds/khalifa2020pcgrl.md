---
citekey: khalifa2020pcgrl
title: "PCGRL: Procedural Content Generation via Reinforcement Learning"
authors: ["Ahmed Khalifa", "Philip Bontrager", "Sam Earle", "Julian Togelius"]
year: 2020
venue: "Proceedings of the AAAI Conference on Artificial Intelligence and Interactive Digital Entertainment"
venue_short: "AIIDE"
doi: "10.1609/aiide.v16i1.7416"
url: "https://doi.org/10.1609/aiide.v16i1.7416"
pillar: 01-procedural-worlds
status: triaged
verified: "OpenAlex W3002587897, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract, framing)"
---

# PCGRL: Procedural Content Generation via Reinforcement Learning

> Level design as a Markov decision process: an RL agent edits a tile map until it is playable, then can generate new maps fast.

## Core mechanism
- Frames generation as an MDP: state = current tile map, action = edit one tile, reward = change in a level-quality heuristic.
- Three action representations (narrow: one fixed cursor; turtle: a moving cursor; wide: any tile) trade control for speed.
- Trained generators keep producing varied, valid levels from random starts, with no search at inference.

## Quantifiable metric / invariant
- Reward is the per-step delta of a quality score `Q(map)` (e.g. path length, region count, playability).
- Measurable here: fraction of generated chunks passing walkability/connectivity checks, and diversity (mean pairwise Hamming distance) per seed batch.

## Mapping to notatree-uo
- `uo-data::procgen` (`FractalTerrain`, `TerrainSource`): a PCGRL editor could be an *offline* patcher that repairs or decorates fractal blocks behind the same `TerrainSource` seam (RFC-0006 A1).
- Runtime use must stay deterministic: a trained policy is frozen and seeded, and its output is data, never a per-tick model call (RFC-0018 invariant 2).

## Falsifiable experiment idea
- Repairing 1,000 seeded fractal blocks with a narrow-representation editor raises the share of fully connected walkable regions without changing block determinism across two runs.

_Card for human review only. RFC promotion is the owner's decision._
