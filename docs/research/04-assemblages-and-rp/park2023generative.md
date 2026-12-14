---
citekey: park2023generative
title: "Generative Agents: Interactive Simulacra of Human Behavior"
authors: ["Joon Sung Park", "Joseph C. O'Brien", "Carrie Jun Cai", "Meredith Ringel Morris", "Percy Liang", "Michael S. Bernstein"]
year: 2023
venue: "ACM Symposium on User Interface Software and Technology (UIST)"
venue_short: "UIST"
doi: "10.1145/3586183.3606763"
url: "https://doi.org/10.1145/3586183.3606763"
pillar: 04-assemblages-and-rp
status: triaged
verified: "OpenAlex W4387835442, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Generative Agents: Interactive Simulacra of Human Behavior

> LLM agents with a memory stream, reflection and planning produce believable daily life and emergent social events in a small town.

## Core mechanism
- Memory stream of observations; retrieval scored by recency, importance and relevance.
- Reflection writes higher-level memories; planning writes a day plan that is revised on events.
- Emergent behaviour such as spreading an invitation to a party across the town.

## Quantifiable metric / invariant
- Retrieval `score = a*recency + b*importance + c*relevance`, recency decaying exponentially.
- Observable here: tokens per mind per day and the share of plans that cite a logged fact.

## Mapping to notatree-uo
- The architecture maps onto RFC-0018: memory = facts about the mind, digest = retrieval result, plan = `GameCommand`. Every call must be off the tick and budgeted.
- The paper's every-agent-every-step LLM loop is what RFC-0018 rejects; only `Prominent`/`Slow` minds can afford it.

## Falsifiable experiment idea
- A `Prominent` mind whose digest is built by recency-importance-relevance retrieval cites a logged fact in at least 90% of its plans within the daily token cap.

_Card for human review only. RFC promotion is the owner's decision._
