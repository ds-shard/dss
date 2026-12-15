---
citekey: kreminski2022select
title: "Select the Unexpected: A Statistical Heuristic for Story Sifting"
authors: ["Max Kreminski", "Melanie Dickinson", "Noah Wardrip-Fruin", "Michael Mateas"]
year: 2022
venue: "Interactive Storytelling (ICIDS), Lecture Notes in Computer Science"
venue_short: "ICIDS"
doi: "10.1007/978-3-031-22298-6_18"
url: "https://doi.org/10.1007/978-3-031-22298-6_18"
pillar: 06-minds-and-sifting
status: triaged
verified: "OpenAlex W4312604219, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done (title, framing)"
---

# Select the Unexpected: A Statistical Heuristic for Story Sifting

> Rank sifted story matches by how statistically unexpected they are, so rare event combinations surface first.

## Core mechanism
- Takes the many matches of a sifting pattern and orders them by unexpectedness relative to the event distribution (estimator: confirm in pass 2).
- Turns 'interesting' into a measurable rarity score.

## Quantifiable metric / invariant
- Surprisal-style score, e.g. `-log p(match)` under background frequencies of its events.

## Mapping to notatree-uo
- Chronicler budgets (RFC-0018 §1): only the top-k unexpected matches per window get an LLM chronicle entry.
- Pairs with `aubret2023information` (surprise) and `kreminski2021winnow` (matching).

## Falsifiable experiment idea
- Spending the chronicler's daily LLM budget on the top-k most unexpected matches gives chronicles that readers rate higher than spending it on the first k matches.

_Card for human review only. RFC promotion is the owner's decision._
