# AGENTS.md — `uo-oplog-core`

- **Pure kernel**: no dependencies, no I/O, `#![forbid(unsafe_code)]`. `rusqlite` and `flecs_ecs` stay out, so that Kani never meets C.
- **Command codes are not owned here**: the `KIND_*` constants of `codec.rs` mirror `crates/uo-db/src/oplog/kind.rs`, which is the owner. Change them there first.
- **Not the shard's log format**: no other crate uses this one. The live op-log stores JSON payloads (RFC-0008); the binary frame of `codec.rs` is this crate's own.
- **`dag.rs`** models branches and rewind; **`snapshot.rs`** models a small world (`MiniWorldState`), not `uo_ecsr::WorldSnapshot`. A proof here is about the model.
- **Proofs**: `kani_proofs.rs`, compiled only under `cfg(kani)`; run them with `cargo kani -p uo-oplog-core`. They cover the codec and the currency; the timeline and the snapshot cost Kani more time and memory than it is worth, so exhaustive tests of small cases in `lib.rs` hold them. The proofs are outside `cargo xtask check`; `kani-oplog.yml` runs them on PRs that touch this crate.
