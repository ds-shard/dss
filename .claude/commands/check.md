# /check — Local Parity Gate

Run the exact verification suite executed by `.github/workflows/ci.yml` and `.github/workflows/smoke.yml`:

```bash
cargo xtask check
```

If you only edited docs or want fast feedback (<1s) on structural ratchets:

```bash
cargo xtask guards
```

Never open or mark a PR ready for `land` while `cargo xtask check` is failing.
