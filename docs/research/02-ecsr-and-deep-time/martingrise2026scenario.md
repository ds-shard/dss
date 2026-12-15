---
citekey: martingrise2026scenario
title: "Scenario-Dependent Energy Efficiency of ECS Dedicated Game Servers"
authors: ["Samuel Martin-Grisé", "Valère Plantevin", "Yannick Francillette"]
year: 2026
venue: "IEEE Gaming, Entertainment, and Media Conference (GEM)"
venue_short: "IEEE GEM"
doi: "10.1109/gem72276.2026.11746981"
url: "https://doi.org/10.1109/gem72276.2026.11746981"
pillar: 02-ecsr-and-deep-time
status: triaged
verified: "OpenAlex W7225078471, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Scenario-Dependent Energy Efficiency of ECS Dedicated Game Servers

> Three ECS game servers (Unity DOTS, Unreal MASS, a Rust/Bevy server) differ in energy cost by scenario size, so the server engine can be chosen per scenario.

## Core mechanism
- Same cooperative survivor-shooter workload on three ECS server stacks; server CPU utilisation used as a power proxy (per abstract).
- Bevy was most efficient at small scale, DOTS matched it near a threshold and won at larger scale, MASS struggled.
- Differences attributed to physics and sleeping behaviour of idle entities.

## Quantifiable metric / invariant
- CPU utilisation per server tick as a function of entity count.
- Observable here: CPU time per tick of `uo-server` under the bench pipeline (RFC-0022) as entity count grows.

## Mapping to notatree-uo
- notatree-uo is a dedicated Rust ECS game server speaking a fixed client protocol, the case the paper argues for: pick the server engine for the scenario.
- Sleeping idle entities matches the `Inert` mind tier and AOI queries; the paper suggests where the cost goes.
- Found as a paper citing `tasnim2026essence` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- In the bench pipeline, letting entities outside any AOI sleep lowers CPU time per tick at 10x the 0001 entity count, and does not change the replayed op-log.

_Card for human review only. RFC promotion is the owner's decision._
