## Problem Statement

<!-- One paragraph in plain language: what concrete problem does this PR solve, and why now? -->

## Linked Issue / RFC

- Issue: <!-- Closes #N / Related to #N -->
- RFC: <!-- Link to docs/rfcs/NNNN-*.md if touching protocol invariants, ECSR schema, or architecture -->

## Verification

- [ ] `cargo xtask check` passes locally (guards + fmt + dependency policy, then clippy + tests + rustdoc of the affected crates)
- [ ] `cargo xtask smoke` passes locally (real TCP client handshake + Huffman + movement)
- [ ] Per-crate `AGENTS.md` updated if a hard fact or invariant changed

## Waivers (if any)

<!-- Leave empty unless explicitly applying an auditable waiver label (`smoke-waived`, `review-waived`) with justification -->
