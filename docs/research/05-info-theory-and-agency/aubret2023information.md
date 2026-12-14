---
citekey: aubret2023information
title: "An Information-Theoretic Perspective on Intrinsic Motivation in Reinforcement Learning: A Survey"
authors: ["Arthur Aubret", "Laëtitia Matignon", "Salima Hassas"]
year: 2023
venue: "Entropy"
venue_short: "Entropy"
doi: "10.3390/e25020327"
url: "https://doi.org/10.3390/e25020327"
pillar: 05-info-theory-and-agency
status: triaged
verified: "OpenAlex W4319966548, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# An Information-Theoretic Perspective on Intrinsic Motivation in Reinforcement Learning: A Survey

> A survey that organises intrinsic motivation in RL by information-theoretic quantities: surprise, novelty and skill learning.

## Core mechanism
- Taxonomy: surprise (prediction error, information gain), novelty (count and density based), skills (mutual information between skills and states, empowerment).
- Relates each family to a formal quantity and to its failure modes.

## Quantifiable metric / invariant
- Information gain `I(θ; o | history)`, novelty `-log p(s)`, skill MI `I(Z; S)`.

## Mapping to notatree-uo
- Map for choosing wake triggers and promotion triggers (RFC-0018 §2, social-world §2): surprise of a fact relative to a mind's expectation is a principled 'extraordinary event'.
- Reference card for pillar 05; cite it, do not build from it.

## Falsifiable experiment idea
- Promoting `Common` minds when the surprisal `-log p(fact)` of a fact concerning them exceeds a threshold yields promotions that a human panel rates as more story-worthy than random promotions.

_Card for human review only. RFC promotion is the owner's decision._
