---
citekey: sharma2026verifying
title: "Verifying Distributed Systems with Self-Checking Workloads"
authors: ["Upamanyu Sharma", "Joseph Tassarotti", "M. Frans Kaashoek", "Nickolai Zeldovich"]
year: 2026
venue: "arXiv"
venue_short: "arXiv"
doi: "10.48550/arxiv.2612.15270"
url: "https://doi.org/10.48550/arxiv.2612.15270"
pillar: 02-ecsr-and-deep-time
status: triaged
verified: "OpenAlex W7250225204, 2026-12-15 (title, authors, year, venue, DOI)"
reading: "pass 1 done (abstract)"
---

# Verifying Distributed Systems with Self-Checking Workloads

> Write an executable workload that asserts end-to-end properties instead of a formal spec; proving it never fails covers every interleaving and failure.

## Core mechanism
- Self-checking workloads drive client operations and assert properties such as linearizability (per abstract).
- The Holt framework lets AI agents build machine-checked safety proofs for Go systems from such workloads.
- Applied to nine systems, including etcd's Raft library.

## Quantifiable metric / invariant
- Property: the workload's assertions hold on every interleaving and failure; in testing, zero failing seeds.
- Observable here: assertion failures per 10,000 seeds of a scenario run under `HeadlessShard`.

## Mapping to notatree-uo
- A headless scenario that asserts its own invariants (no item in two containers, replay equals live) is a self-checking workload for the shard (RFC-0006 B3, B6).
- The proof part targets Go; what carries over is writing the invariant as an executable workload, in the FoundationDB simulation style.
- Found as a paper citing `zhou2021foundationdb` (OpenAlex forward citations, 2026-12-15).

## Falsifiable experiment idea
- A self-checking version of scenario 0001 that asserts container and replay invariants after every tick finds no failure in 10,000 seeds with fault injection, and catches a planted double-containment bug.

_Card for human review only. RFC promotion is the owner's decision._
