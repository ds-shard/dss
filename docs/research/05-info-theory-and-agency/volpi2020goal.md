---
citekey: volpi2020goal
title: "Goal-Directed Empowerment: Combining Intrinsic Motivation and Task-Oriented Behavior"
authors: ["Nicola Catenacci Volpi", "Daniel Polani"]
year: 2020
venue: "IEEE Transactions on Cognitive and Developmental Systems"
venue_short: "IEEE TCDS"
doi: "10.1109/tcds.2020.3042938"
url: "https://doi.org/10.1109/tcds.2020.3042938"
pillar: 05-info-theory-and-agency
status: triaged
verified: "OpenAlex W3112996577, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (title and abstract framing)"
---

# Goal-Directed Empowerment: Combining Intrinsic Motivation and Task-Oriented Behavior

> Combines empowerment (keeping options open) with task reward so an agent pursues goals while staying in high-control states.

## Core mechanism
- Empowerment `E(s) = max_{p(a^n)} I(A^n; S_{t+n} | s_t = s)`, the channel capacity from actions to future states.
- Merges this intrinsic term with task-oriented behaviour in one decision rule (details: confirm in pass 2).

## Quantifiable metric / invariant
- Empowerment in bits per state; trade-off parameter between goal reward and empowerment.

## Mapping to notatree-uo
- Empowerment is computable on a grid with `uo-data` walkability: how many cells a mobile can reach in n steps. A cheap proxy for 'cornered' or 'free'.
- Mind digests could carry local empowerment as a scalar (B5 legible: 'the goblin feels trapped').

## Falsifiable experiment idea
- Mobiles whose flee rule maximises n-step reachable cells survive longer in a seeded siege than mobiles that flee along the straight line away from the threat.

_Card for human review only. RFC promotion is the owner's decision._
