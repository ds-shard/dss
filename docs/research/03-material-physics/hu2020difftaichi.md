---
citekey: hu2020difftaichi
title: "DiffTaichi: Differentiable Programming for Physical Simulation"
authors: ["Yuanming Hu", "Luke Anderson", "Tzu-Mao Li", "Qi Long Sun", "Nathan Carr", "Jonathan Ragan-Kelley", "Frédo Durand"]
year: 2020
venue: "International Conference on Learning Representations (ICLR)"
venue_short: "ICLR"
doi: "10.48550/arxiv.1910.00935"
url: "https://doi.org/10.48550/arxiv.1910.00935"
pillar: 03-material-physics
status: rejected
verified: "OpenAlex W2978940263, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# DiffTaichi: Differentiable Programming for Physical Simulation

> A differentiable physical simulation language: write the simulator once and get gradients through thousands of time steps.

## Core mechanism
- Source-to-source automatic differentiation for Taichi kernels, with a light tape for whole-program gradients.
- Supports MPM, mass-spring and rigid simulations; gradients drive controller and parameter optimisation.

## Quantifiable metric / invariant
- Loss over final state `L(x_T)` with `dL/dθ` through T steps; speed vs hand-written CUDA.

## Mapping to notatree-uo
- Rejected as runtime: RFC-0006 B1 wants integer, order-independent material rules (`uo-ecsr::chemistry` has zero floating point); a float GPU continuum solver breaks determinism and the B6 headless, zero-GPU rule.
- Only salvage: offline fitting of `MaterialProps` constants against a reference scene, committed as data.

## Falsifiable experiment idea
- Not planned. If revisited: offline-fitted `MaterialProps` reproduce a reference burn-spread curve within 5% while the runtime stays integer-only.

_Card for human review only. RFC promotion is the owner's decision._
