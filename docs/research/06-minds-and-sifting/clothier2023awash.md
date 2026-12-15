---
citekey: clothier2023awash
title: "Awash: Prospective Story Sifting Intervention for Emergent Narrative"
authors: ["Ben Clothier", "David E. Millard"]
year: 2023
venue: "Interactive Storytelling (ICIDS), Lecture Notes in Computer Science"
venue_short: "ICIDS"
doi: "10.1007/978-3-031-47655-6_12"
url: "https://doi.org/10.1007/978-3-031-47655-6_12"
pillar: 06-minds-and-sifting
status: triaged
verified: "OpenAlex W4388016983, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 from the abstract on the Southampton eprint page and the description in Lyu, Millard and Gibbins (FDG 2025); full text not reachable on 2026-12-15"
---

# Awash: Prospective Story Sifting Intervention for Emergent Narrative

> Find stories while they are still forming and let a drama manager help them finish; the authors report more complete stories without harming the feel of emergent narrative.

## Core mechanism
- An incremental story sifter passes over each event and keeps partial matches of story patterns (prospective sifting, as opposed to retrospective sifting of finished logs).
- Unfinished stories go to a drama manager, which intervenes to make them more likely to complete. Implemented in Awash, a pirate-themed emergent narrative game.
- Three intervention kinds (as described in the FDG 2025 follow-up): generative (breaks the simulation's rules, e.g. inserting or teleporting agents), direct (forces a state change within the rules), indirect (adjusts probabilities).

## Quantifiable metric / invariant
- Per abstract: intervention increases narrative completeness and does not appear to compromise key emergent narrative aesthetics. The numbers are in the full text, which was not read.
- Measurable here: share of partial crisis patterns that reach completion, with and without intervention, and share of player-visible events with no logged cause.

## Mapping to notatree-uo
- Crisis stages (social-world §3) as story patterns: a `Slow` crisis mind or a chronicler could nudge a partial pattern toward its next stage.
- Only indirect intervention, or direct intervention issued as a logged command with a causal record, fits RFC-0018 and B5 legibility. Generative intervention creates effects with no in-world cause and is out.
- Pairs with `kreminski2021winnow` (incremental matching) and `lyu2026narrative` (pattern-guided intervention).

## Falsifiable experiment idea
- Indirect interventions triggered by partial matches raise completed crisis arcs per in-game week in the 1,137-entity scenario without raising the share of events that have no logged cause.

_Card for human review only. RFC promotion is the owner's decision._
