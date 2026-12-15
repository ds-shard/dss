---
citekey: leibo2021scalable
title: "Scalable Evaluation of Multi-Agent Reinforcement Learning with Melting Pot"
authors: ["Joel Z. Leibo", "Edgar A. Duéñez-Guzmán", "Alexander Sasha Vezhnevets", "John Agapiou", "Peter Sunehag", "Raphaël Koster", "Jayd Matyas", "Charles Beattie", "Igor Mordatch", "Thore Graepel"]
year: 2021
venue: "International Conference on Machine Learning (ICML)"
venue_short: "ICML"
doi: "10.48550/arxiv.2107.06857"
url: "https://doi.org/10.48550/arxiv.2107.06857"
pillar: 04-assemblages-and-rp
status: triaged
verified: "OpenAlex W3172330035, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Scalable Evaluation of Multi-Agent Reinforcement Learning with Melting Pot

> Melting Pot evaluates multi-agent learning by generalisation to new co-players in many social-dilemma substrates.

## Core mechanism
- Substrates (multi-agent games) paired with scenarios: a focal population meets held-out background populations.
- Measures cooperation, competition, deception, reciprocation and stamina in mixed-motive settings.
- Separates training populations from test co-players.

## Quantifiable metric / invariant
- Focal per-capita return in each scenario, normalised against baselines.
- Observable here: focal mobiles' outcomes when the rest of the shard runs a different policy mix.

## Mapping to notatree-uo
- Evaluation design for minds (RFC-0018): test `Notable` and `Prominent` policies against held-out populations of players and mobiles, not only the ones they were tuned with.
- The substrates are not UO; transfer the protocol, not the games.

## Falsifiable experiment idea
- Rules-tier merchants tuned against honest traders keep at least 80% of their per-capita wealth when the background switches to a held-out population that forges deeds.

_Card for human review only. RFC promotion is the owner's decision._
