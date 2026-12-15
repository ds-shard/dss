---
citekey: todd2023level
title: "Level Generation Through Large Language Models"
authors: ["Graham Todd", "Sam Earle", "Muhammad Umair Nasir", "Michael Cerny Green", "Julian Togelius"]
year: 2023
venue: "International Conference on the Foundations of Digital Games (FDG)"
venue_short: "FDG"
doi: "10.1145/3582437.3587211"
url: "https://doi.org/10.1145/3582437.3587211"
pillar: 01-procedural-worlds
status: triaged
verified: "OpenAlex W4363651325, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Level Generation Through Large Language Models

> Fine-tuned language models can emit playable Sokoban levels; novelty and playability rise with data and prompting control.

## Core mechanism
- Treats a level as text and fine-tunes LLMs to generate it, optionally conditioned on prompts describing properties.
- Evaluates playability with a solver and novelty against the training set.
- Studies how dataset size and controllability trade against diversity.

## Quantifiable metric / invariant
- Playability rate = solvable / generated; novelty = share of outputs whose edit distance to every training level exceeds a threshold.
- Observable here: share of LLM-proposed room layouts that pass walk-Z and LOS checks in `uo-data`.

## Mapping to notatree-uo
- Possible authoring aid for dungeons and interiors, generated offline and committed as data. RFC-0018 forbids a model on the tick, so no runtime LLM terrain.
- Reject as a runtime generator; keep as an offline content tool behind a validator.

## Falsifiable experiment idea
- Offline LLM-authored interiors validated by `uo-data` walkability reach at least 80% playability with no runtime model call in the replayed op-log.

_Card for human review only. RFC promotion is the owner's decision._
