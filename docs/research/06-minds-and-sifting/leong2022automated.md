---
citekey: leong2022automated
title: "Automated Story Sifting Using Story Arcs"
authors: ["Wilkins Leong", "Julie Porteous", "John Thangarajah"]
year: 2022
venue: "International Conference on Autonomous Agents and Multiagent Systems (AAMAS)"
venue_short: "AAMAS"
doi: "10.65109/ogzn4548"
url: "https://doi.org/10.65109/ogzn4548"
pillar: 06-minds-and-sifting
status: experiment-candidate
verified: "OpenAlex W7124315042, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Automated Story Sifting Using Story Arcs

> Sift stories by shape: track pairwise relationship scores over time and find arcs that match a sketched query arc with dynamic time warping.

## Core mechanism
- Builds Dynamic Character Networks of changing relationship scores from simulation event traces (per abstract).
- Each pair's fortunes over time form a story arc.
- Query by drawing an arc; matches ranked by DTW similarity (tool: Arc Sift).

## Quantifiable metric / invariant
- `DTW(arc_query, arc_pair)` distance; precision of returned events in a user study.

## Mapping to notatree-uo
- `Opinion(i16)` pairs are already `DontFragment` relations with weights (RFC-0018 §6); their history in the op-log is exactly a dynamic character network.
- A chronicler can sift 'rise and fall' or 'enemies to allies' arcs without hand-written patterns.

## Falsifiable experiment idea
- A DTW query for 'enemies to allies' over `Opinion` history in the 1,137-entity scenario returns pairs whose logged facts a reviewer confirms as that arc in at least 8 of the top 10.

_Card for human review only. RFC promotion is the owner's decision._
