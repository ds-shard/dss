---
citekey: heins2022pymdp
title: "pymdp: A Python library for active inference in discrete state spaces"
authors: ["Conor Heins", "Beren Millidge", "Daphne Demekas", "Brennan Klein", "Karl J. Friston", "Iain D. Couzin", "Alexander Tschantz"]
year: 2022
venue: "Journal of Open Source Software"
venue_short: "JOSS"
doi: "10.21105/joss.04098"
url: "https://doi.org/10.21105/joss.04098"
pillar: 05-info-theory-and-agency
status: triaged
verified: "OpenAlex W4221159596, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# pymdp: A Python library for active inference in discrete state spaces

> A reference implementation of discrete active inference: generative models as matrices, actions chosen by expected free energy.

## Core mechanism
- Generative model `A` (likelihood), `B` (transitions), `C` (preferences), `D` (initial beliefs) for POMDPs.
- Inference by fixed-point belief updates; policies scored by expected free energy and sampled by softmax.
- Small enough to run many agents.

## Quantifiable metric / invariant
- `G(π) = Σ_τ [ risk: KL(q(o_τ|π) || p(o_τ|C)) + ambiguity: E_q[H(p(o|s))] ]`.
- Observable here: mean G per mind per wake and the share of actions taken for information (ambiguity term).

## Mapping to notatree-uo
- A candidate `Rules`-tier provider for RFC-0018: cheap, inspectable and deterministic given a seed; preferences `C` are legible goals (B5).
- Runs in the broker (`uo-mind`), never on the tick; the chosen action enters as a logged command.

## Falsifiable experiment idea
- An active-inference guard with a 3-state hidden model finds a hidden thief in fewer wakes than a random-patrol rules mind, at equal budget.

_Card for human review only. RFC promotion is the owner's decision._
