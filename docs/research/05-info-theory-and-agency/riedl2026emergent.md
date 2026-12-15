---
citekey: riedl2026emergent
title: "Emergent Coordination in Multi-Agent Language Models"
authors: ["Christoph Riedl"]
year: 2026
venue: "International Conference on Learning Representations (ICLR)"
venue_short: "ICLR"
doi: "10.48550/arxiv.2510.05174"
url: "https://doi.org/10.48550/arxiv.2510.05174"
pillar: 05-info-theory-and-agency
status: triaged
verified: "OpenAlex W4414973927, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Emergent Coordination in Multi-Agent Language Models

> An information-theoretic test of whether a group of LLM agents is an integrated collective, separating real cross-agent synergy from temporal coupling.

## Core mechanism
- Measures dynamical emergence with time-delayed mutual information and localises it (per abstract).
- Separates spurious temporal coupling from cross-agent synergy in a guessing game without communication.
- Personas plus an instruction to model the others produced goal-directed complementarity; results hold across estimators.

## Quantifiable metric / invariant
- Synergy from time-delayed mutual information between agents, above coordination-free baselines (exact estimator to confirm in pass 2).
- Observable here: synergy of a collective's members' actions over ticks against a shuffled-membership baseline.

## Mapping to notatree-uo
- The same test as `rosas2020reconciling`, already applied to LLM agents, which is what `Prominent` minds are (RFC-0018).
- Gives a measure for B2 collectives made of minds: is the guild a macro-actant or a set of individuals?
- Found as a paper citing `rosas2020reconciling` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- LLM-driven guild members whose prompts include the guild's charter show higher cross-agent synergy than the same minds without it, against a shuffled baseline.

_Card for human review only. RFC promotion is the owner's decision._
