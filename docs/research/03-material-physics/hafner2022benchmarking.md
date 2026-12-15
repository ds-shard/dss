---
citekey: hafner2022benchmarking
title: "Benchmarking the Spectrum of Agent Capabilities"
authors: ["Danijar Hafner"]
year: 2022
venue: "International Conference on Learning Representations (ICLR)"
venue_short: "ICLR"
doi: "10.48550/arxiv.2109.06780"
url: "https://doi.org/10.48550/arxiv.2109.06780"
pillar: 03-material-physics
status: triaged
verified: "OpenAlex W3201036908, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Benchmarking the Spectrum of Agent Capabilities

> Crafter: an open-world survival benchmark whose score is the geometric mean of 22 achievement success rates, exposing broad capability instead of one return.

## Core mechanism
- Procedurally generated 2-D world with resources, crafting, creatures and a day cycle.
- Agents are scored on unlocking achievements (collect wood, place table, make pickaxe, ...).
- Score `S = exp(mean_i ln(1 + s_i)) - 1` over achievement success rates `s_i` (percent).

## Quantifiable metric / invariant
- The achievement geometric mean rewards breadth: one missing achievement drags the score down.
- Observable here: achievement coverage of headless bots over a shard season.

## Mapping to notatree-uo
- A model for evaluating mobiles and LLM players over the B6 `GameCommand -> ObservationDigest` bus: a fixed list of material and social achievements scored by geometric mean.
- The crafting chains are scripted; B1 forbids item-vs-item recipes, so only the evaluation idea transfers.

## Falsifiable experiment idea
- Headless bots over the MCP bus score a Crafter-style achievement geometric mean, and the score drops when one material property is removed, showing which verbs depend on it.

_Card for human review only. RFC promotion is the owner's decision._
