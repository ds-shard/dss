---
citekey: villalobosarias2025minding
title: "Minding Motivation: The Effect of Intrinsic Motivation on Agent Behaviors"
authors: ["Leonardo Villalobos-Arias", "Grant C. Forbes", "Jianxun Wang", "David L. Roberts", "Arnav H. Jhala"]
year: 2025
venue: "Proceedings of the AAAI Conference on Artificial Intelligence and Interactive Digital Entertainment"
venue_short: "AIIDE"
doi: "10.1609/aiide.v21i1.36838"
url: "https://doi.org/10.1609/aiide.v21i1.36838"
pillar: 05-info-theory-and-agency
status: triaged
verified: "OpenAlex W4416014022, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Minding Motivation: The Effect of Intrinsic Motivation on Agent Behaviors

> Intrinsic motivation changes how agents play, not only how fast they learn; reward matching can curb reward hacking.

## Core mechanism
- Compares three intrinsic motivation methods on MiniGrid for their effect on behaviour (per abstract).
- Uses Generalized Reward Matching (GRM), which keeps optimality with any intrinsic reward.
- Finds behaviour shifts and partial mitigation of reward hacking.

## Quantifiable metric / invariant
- Behavioural divergence between agents trained with and without intrinsic reward; task return.

## Mapping to notatree-uo
- Warning for minds that learn: any curiosity bonus can make a mobile 'farm' novelty instead of living its role. Legibility (B5) needs behaviour metrics, not only reward.
- Relevant if ML-tier minds are trained on shard traces.

## Falsifiable experiment idea
- An ML-tier mob trained with a novelty bonus visits more cells but completes fewer role tasks than one trained with reward matching, on the same seeded map.

_Card for human review only. RFC promotion is the owner's decision._
