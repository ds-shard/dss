---
citekey: rosas2020reconciling
title: "Reconciling emergences: An information-theoretic approach to identify causal emergence in multivariate data"
authors: ["Fernando E. Rosas", "Pedro A. M. Mediano", "Henrik Jeldtoft Jensen", "Anil K. Seth", "Adam B. Barrett", "Robin L. Carhart-Harris", "Daniel Bor"]
year: 2020
venue: "PLoS Computational Biology"
venue_short: "PLoS Comput. Biol."
doi: "10.1371/journal.pcbi.1008289"
url: "https://doi.org/10.1371/journal.pcbi.1008289"
pillar: 05-info-theory-and-agency
status: experiment-candidate
verified: "OpenAlex W3016754084, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Reconciling emergences: An information-theoretic approach to identify causal emergence in multivariate data

> A practical, data-driven test for causal emergence: a macro variable is emergent when it predicts its own future better than the parts do.

## Core mechanism
- Uses integrated information decomposition to define emergence as synergistic information about the future.
- Gives sufficient criteria computable from time series of micro variables X and a candidate macro V.
- Applies to flocking, Game of Life and brain data.

## Quantifiable metric / invariant
- `Ψ_{t,t'}(V) = I(V_t; V_{t'}) - Σ_j I(X^j_t; V_{t'})`; `Ψ > 0` is sufficient for causal emergence.
- Observable here: Ψ of a collective's `cohesion` over member `Opinion` series across ticks.

## Mapping to notatree-uo
- Tests whether collectives (B2, `Collective` aggregates) are real macro-actants or just sums: positive Ψ means the guild predicts itself better than its members do.
- Also a legibility signal (B5): an emergent collective is a candidate for promotion to a mind.

## Falsifiable experiment idea
- In the miasma scenario, guild cohesion shows Ψ > 0 over member opinions with a seeded binning estimator, while a random grouping of the same mobiles does not.

_Card for human review only. RFC promotion is the owner's decision._
