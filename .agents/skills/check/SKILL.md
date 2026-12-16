---
name: check
description: Run the local === CI parity gate (cargo xtask check) or fast structural ratchets (cargo xtask guards) before opening or updating a PR.
---

# /check — Local Parity Gate

Run the exact verification suite executed by `.github/workflows/ci.yml` and `.github/workflows/smoke.yml`:

```bash
scripts/agent/run cargo xtask check
```

If you only edited docs or want fast feedback (<1s) on structural ratchets:

```bash
scripts/agent/run cargo xtask guards
```

Never open or mark a PR ready for `land` while `cargo xtask check` is failing.
