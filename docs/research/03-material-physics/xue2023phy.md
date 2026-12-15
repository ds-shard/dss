---
citekey: xue2023phy
title: "Phy-Q as a measure for physical reasoning intelligence"
authors: ["Cheng Qi Xue", "Vimukthini Pinto", "Chathura Gamage", "Ekaterina Nikonova", "Peng Zhang", "Jochen Renz"]
year: 2023
venue: "Nature Machine Intelligence"
venue_short: "Nat. Mach. Intell."
doi: "10.1038/s42256-022-00583-4"
url: "https://doi.org/10.1038/s42256-022-00583-4"
pillar: 03-material-physics
status: triaged
verified: "OpenAlex W4317952805, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Phy-Q as a measure for physical reasoning intelligence

> Phy-Q measures physical reasoning as generalisation across 15 physical scenarios in a physics game, comparable between agents and humans.

## Core mechanism
- A testbed of physics-puzzle tasks grouped into physical scenarios (rolling, falling, sliding, bouncing, and more).
- Agents are scored on tasks they were not trained on, inside the same scenario.
- The Phy-Q score aggregates performance across scenarios to compare agents with humans.

## Quantifiable metric / invariant
- Per-scenario pass rate and an aggregated physical-reasoning quotient.
- Observable here: share of material-chemistry puzzles a rules mind solves on unseen combinations of `MaterialProps`.

## Mapping to notatree-uo
- Gives a method to test B1 'multiplicative chemistry': if outcomes emerge from properties, minds that learned on some materials should generalise to new ones.
- Benchmark for `Notable`-tier rules or Jev decisions that use fire, water or conductance.

## Falsifiable experiment idea
- A rules mind tuned on oak and parchment puts out a fire on an unseen material prefab as often as on seen ones, measured over 500 seeded fires.

_Card for human review only. RFC promotion is the owner's decision._
