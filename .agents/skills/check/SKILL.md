---
name: check
description: Run the local gate (cargo xtask check) or fast structural ratchets (cargo xtask guards) before opening or updating a PR.
---

# /check — Local Gate

Run guards, formatting and dependency policy, then clippy, tests, docs and smoke for the crates your change affects. The PR's own CI runs no tests; the Merge Queue runs them all, as `--workspace` does here:

```bash
scripts/agent/run cargo xtask check
```

If you only edited docs or want fast feedback (<1s) on structural ratchets:

```bash
scripts/agent/run cargo xtask guards
```

Never open or mark a PR ready for `land` while `cargo xtask check` is failing.
