---
citekey: budiu2023dbsp
title: "DBSP: Automatic Incremental View Maintenance for Rich Query Languages"
authors: ["Mihai Budiu", "Tej Chajed", "Frank McSherry", "Leonid Ryzhyk", "Val Tannen"]
year: 2023
venue: "Proceedings of the VLDB Endowment"
venue_short: "VLDB"
doi: "10.14778/3587136.3587137"
url: "https://doi.org/10.14778/3587136.3587137"
pillar: 02-ecsr-and-deep-time
status: experiment-candidate
verified: "OpenAlex W4375928209, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# DBSP: Automatic Incremental View Maintenance for Rich Query Languages

> DBSP turns any query over streams of changes into an incremental one with a small algebra: integrate, differentiate, delay.

## Core mechanism
- Streams of Z-sets (multisets with integer weights, negatives = deletions) as the data model.
- Operators `I` (integrate), `D` (differentiate), `z^-1` (delay); incremental version of query Q is `Q^Δ = D ∘ Q ∘ I`.
- Linear operators are their own incremental form; joins and recursion get mechanical incremental rules.

## Quantifiable metric / invariant
- Correctness invariant: `I(Q^Δ(Δs)) = Q(I(Δs))` for every prefix of the change stream.
- Cost observable: work per tick proportional to |Δ| (changed pairs), not to |graph|.

## Mapping to notatree-uo
- `EcsrWorld::recompute_collective_aggregates` recomputes cohesion, wealth and threat from the `Opinion`/`Owes`/`HostileTo` graph. The op-log already yields per-tick deltas (`drain_facts`), which are Z-set deltas.
- Serves RFC-0018 §6 (aggregates on cadence) and B2 collectives without full scans.

## Falsifiable experiment idea
- Maintaining collective cohesion as a Z-set view over relation facts gives identical aggregates to full recompute on every tick of the 1,137-entity scenario, at cost proportional to changed pairs.

_Card for human review only. RFC promotion is the owner's decision._
