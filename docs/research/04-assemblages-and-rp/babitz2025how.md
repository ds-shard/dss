---
citekey: babitz2025how
title: "How social norms emerge: The interindividual actor–critic."
authors: ["Danielle Babitz", "Eran Eldar"]
year: 2025
venue: "Psychological Review"
venue_short: "Psychol. Rev."
doi: "10.1037/rev0000585"
url: "https://doi.org/10.1037/rev0000585"
pillar: 04-assemblages-and-rp
status: triaged
verified: "OpenAlex W4414609292, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# How social norms emerge: The interindividual actor–critic.

> Norms emerge when others also critique our actions: an actor-critic learner whose critic signal comes partly from other people reproduces real norm dynamics.

## Core mechanism
- Extends the actor-critic model of learning from feedback to social settings: others critique our actions too (per abstract).
- Simulated groups show prosociality, ingroup bias, stickiness, S-shaped adoption curves, and local conformity with global diversity.

## Quantifiable metric / invariant
- Adoption curve of a behaviour over time (S shape) and its stickiness after the original reason is removed.
- Observable here: share of a guild's members acting by a custom per tick, from the op-log.

## Mapping to notatree-uo
- A cheap learning rule for `Rules`-tier minds (RFC-0018): each member's `Opinion` of an action moves with the reactions of others, so enforcement needs no RL.
- Answers the gap noted on `koster2022spurious`: the effect there needs learning agents.
- Found as a paper citing `koster2022spurious` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- Guild members whose action preferences move with logged approval and sanction from others adopt a custom along an S curve and keep it after the founder leaves, while members without social critique do not.

_Card for human review only. RFC promotion is the owner's decision._
