# Fuzzing the Wire Layers

How to run, extend and triage the libFuzzer targets in `fuzz/`. Origin: issue #153; formal proofs follow in #154.

## What is fuzzed

| Target | Feeds arbitrary input to | Fails on |
| :--- | :--- | :--- |
| `net_feed_bytes` | `uo_net::NetStateMachine::feed_bytes`, starting fresh, after an `0xEF` seed (any version) or in game, with any encryption policy and any split into TCP reads | panic or hang; Huffman on while not in game; unencrypted decoding that depends on how bytes were split |
| `protocol_client_packets` | `uo_protocol::decode_client_packet` | panic; a decoded packet that does not survive encode → decode |
| `protocol_reader` | random `PacketReader` call sequences | panic; cursor past the end; `position + remaining != len`; a failed read that moved the cursor |
| `crypto_huffman` | `compress` → chunked `decompress`, and `decompress` on garbage | round trip mismatch; output past the limit |

Out of scope: `uo-ecsr`, `uo-world`, `uo-db` (Flecs and SQLite are C), `uo-server`, and the Twofish/MD5 game cipher.

## Running

- `cargo xtask fuzz` — every target, 60 s each. `cargo xtask fuzz protocol_reader --time 600` for one target. `--build-only` compiles them.
- `cargo-fuzz` comes with `nix develop`. The project stays on stable `rustc`: `xtask fuzz` sets `RUSTC_BOOTSTRAP=1` only on the `cargo fuzz` processes it starts, and passes `--sanitizer none` (code without `unsafe` has nothing for AddressSanitizer to find; panics and hangs are caught without it). nixpkgs pins `rustc`, so those unstable flags only move on a flake update. If one breaks, add a pinned-nightly dev shell rather than moving the project to nightly.
- `fuzz/` is its own Cargo workspace (`exclude`d from the root one), so `cargo xtask check` never builds it. An API change in a wire crate can break a target without failing the gate; run `cargo xtask fuzz --build-only` when you change a signature the targets call.
- CI: `.github/workflows/fuzz.yml` runs nightly, on PRs labelled `fuzz`, and on demand. It reports, never gates; crashing inputs are uploaded as the `fuzz-artifacts` artifact.

## When it finds something

1. The input is written to `fuzz/artifacts/<target>/crash-*` (git-ignored). Reproduce with `RUSTC_BOOTSTRAP=1 cargo fuzz run --sanitizer none <target> fuzz/artifacts/<target>/<file>`; shrink with `cargo fuzz tmin`.
2. Fix the bug in its crate and add a regression unit test there that feeds the same bytes, so the gate keeps it fixed without the fuzzer.
3. Answer *why it happened, why nothing caught it, where its siblings are* in the PR (AGENTS.md §5).

## Adding a target

Add the file under `fuzz/fuzz_targets/`, its `[[bin]]` in `fuzz/Cargo.toml`, and its name in `TARGETS` in `xtask/src/fuzz.rs` (a unit test keeps the two lists equal). Check an invariant, not just "no panic", where the code has one.
