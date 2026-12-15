---
citekey: gentle2025collaborative
title: "Collaborative Text Editing with Eg-walker: Better, Faster, Smaller"
authors: ["Joseph Gentle", "Martin Kleppmann"]
year: 2025
venue: "European Conference on Computer Systems (EuroSys)"
venue_short: "EuroSys"
doi: "10.1145/3689031.3696076"
url: "https://doi.org/10.1145/3689031.3696076"
pillar: 02-ecsr-and-deep-time
status: triaged
verified: "OpenAlex W4403754230, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Collaborative Text Editing with Eg-walker: Better, Faster, Smaller

> Eg-walker stores an event graph of edits and builds CRDT state only transiently when merging concurrent branches, so the log stays small and loads fast.

## Core mechanism
- Persistent data is the event graph (operations with parents), not a CRDT structure.
- To merge, it replays events from the common ancestor with a temporary CRDT, then discards it.
- Linear history needs no CRDT at all; cost appears only where branches are concurrent.

## Quantifiable metric / invariant
- Merge cost bounded by events since the critical version (last point all replicas share).
- Observable here: replay time and memory of `fork_branch_at` merges as a function of events since the fork.

## Mapping to notatree-uo
- RFC-0006 B3 Timeline DAG: branching rewind is a diegetic verb. Eg-walker is a concrete design for merging branches of an op-log DAG back together.
- Only text sequences are studied; mapping to ECS relations needs a per-relation merge rule.

## Falsifiable experiment idea
- Merging two `fork_branch_at` branches by replaying only events after their common tick reproduces the state of a full replay while touching only post-fork rows.

_Card for human review only. RFC promotion is the owner's decision._
