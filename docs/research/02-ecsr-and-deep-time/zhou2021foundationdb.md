---
citekey: zhou2021foundationdb
title: "FoundationDB: A Distributed Unbundled Transactional Key Value Store"
authors: ["Jingyu Zhou", "Meng Ran Xu", "Alexander Shraer", "Bala Namasivayam", "Alex Miller", "Evan Tschannen", "Steve Atherton", "Andrew J. Beamon", "Rusty Sears", "John Leach", "Dave Rosenthal", "Xin Dong", "Will Wilson", "Ben Collins", "David Scherer", "Alec Grieser", "Young Liu", "Alvin Moore", "Bhaskar Muppana", "Xiaoge Su", "Vishesh Yadav"]
year: 2021
venue: "ACM SIGMOD International Conference on Management of Data (SIGMOD)"
venue_short: "SIGMOD"
doi: "10.1145/3448016.3457559"
url: "https://doi.org/10.1145/3448016.3457559"
pillar: 02-ecsr-and-deep-time
status: experiment-candidate
verified: "OpenAlex W3176927685, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# FoundationDB: A Distributed Unbundled Transactional Key Value Store

> FoundationDB's correctness rests on deterministic simulation testing: the whole cluster runs in one thread with simulated network, disk and clocks, so any failure replays from a seed.

## Core mechanism
- Unbundled architecture: transaction system, log servers and storage servers scale and recover independently.
- Deterministic simulation framework runs the real code against simulated I/O and injected faults; a seed reproduces a run exactly.
- Fast recovery relies on the log being the source of truth.

## Quantifiable metric / invariant
- Invariant: `same seed + same build => same trace`; bugs found per simulated hour as a health metric.
- Observable here: `replay_op_log` divergence count under randomized fault schedules (dropped commands, crash between op and checkpoint).

## Mapping to notatree-uo
- `uo-world::HeadlessShard` + `replay_op_log` + `world_at_tick` already form a deterministic simulator (RFC-0008). The missing piece is fault injection: seeded crashes, reordered inbox, torn SQLite writes.
- Fits RFC-0006 B3 (op-log deep time) and the AGENTS rule that time comes from an injected clock.

## Falsifiable experiment idea
- A seeded fault-injection harness over `HeadlessShard` that crashes between op append and checkpoint finds zero `Divergence` in 10,000 seeds, and any failing seed reproduces bit-identically.

_Card for human review only. RFC promotion is the owner's decision._
