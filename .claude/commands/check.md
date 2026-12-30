# /check — Local Gate

Run guards, formatting and dependency policy, then clippy, tests, docs and smoke for the crates your change affects. The PR's own CI runs no tests; the Merge Queue runs them all, as `--workspace` does here:

```bash
cargo xtask check
```

If you only edited docs or want fast feedback (<1s) on structural ratchets:

```bash
cargo xtask guards
```

Never open or mark a PR ready for `land` while `cargo xtask check` is failing.
