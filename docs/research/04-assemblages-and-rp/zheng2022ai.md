---
citekey: zheng2022ai
title: "The AI Economist: Taxation policy design via two-level deep multiagent reinforcement learning"
authors: ["Stephan Zheng", "Alexander Trott", "Sunil Srinivasa", "David C. Parkes", "Richard Socher"]
year: 2022
venue: "Science Advances"
venue_short: "Sci. Adv."
doi: "10.1126/sciadv.abk2607"
url: "https://doi.org/10.1126/sciadv.abk2607"
pillar: 04-assemblages-and-rp
status: triaged
verified: "OpenAlex W4228997196, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# The AI Economist: Taxation policy design via two-level deep multiagent reinforcement learning

> Two-level deep RL: worker agents learn to earn and trade while a planner learns tax schedules, trading off equality and productivity.

## Core mechanism
- Inner loop: many economic agents learn labour, trade and building in a gather-and-build world.
- Outer loop: a planner agent sets tax brackets and learns from the agents' adapted behaviour.
- Objective `equality x productivity`, with equality = 1 - Gini.

## Quantifiable metric / invariant
- Social welfare `swf = eq(x) * prod(x)`, `eq = 1 - N/(N-1) * Gini(x)`.
- Observable here: Gini of `Owes`/wealth across a collective, recomputed on cadence.

## Mapping to notatree-uo
- B2 economies and the `Slow` tier: a polity's tax decision is a model output that must enter as a logged command with a causal record (RFC-0018 §5).
- A black-box planner conflicts with B5 legibility; use it as an offline probe of rules, not as runtime governance.

## Falsifiable experiment idea
- Sweeping a rule-based polity tax over the deterministic 1,137-entity scenario yields a measurable equality x productivity frontier, with every tax change visible as a logged command.

_Card for human review only. RFC promotion is the owner's decision._
