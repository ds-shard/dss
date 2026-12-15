---
citekey: lyu2026narrative
title: "Narrative Intervention for Prospective Story Sifting"
authors: ["Qianwen Lyu", "David E. Millard", "Nicholas M. Gibbins"]
year: 2026
venue: "IEEE Conference on Games (CoG)"
venue_short: "IEEE CoG"
doi: "10.1109/cog67430.2026.11778703"
url: "https://doi.org/10.1109/cog67430.2026.11778703"
pillar: 06-minds-and-sifting
status: triaged
verified: "OpenAlex W7203956600, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Narrative Intervention for Prospective Story Sifting

> Use composable sifting patterns to steer an emergent simulation toward stories, increasing their number while keeping emergence.

## Core mechanism
- An intervention framework guided by predefined composable sifting patterns (per abstract).
- The system influences narrative development instead of only curating after the fact.
- Reports more generated stories with emergence preserved.

## Quantifiable metric / invariant
- Stories generated per run with and without intervention.

## Mapping to notatree-uo
- Same mapping as `clothier2023awash`: crisis and chronicler minds as interventionists, through budgeted, logged commands with causal records (RFC-0018 §5).
- Measure 'emergence preserved' here as unchanged fact distributions outside the intervened pairs.

## Falsifiable experiment idea
- With pattern-guided interventions, the 1,137-entity scenario produces more completed crisis arcs while the fact-kind distribution of non-intervened entities stays within a fixed KL bound.

_Card for human review only. RFC promotion is the owner's decision._
