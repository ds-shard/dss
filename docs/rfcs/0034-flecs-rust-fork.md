# RFC-0034: `flecs_ecs` from the Project's Fork of Flecs-Rust

- **Status:** Accepted (2026-12-19; in effect since 2026-12-10, #30)
- **Amends:** [RFC-0001](0001-ecsr-not-a-tree-architecture.md) decision 1 (the bindings are the project's fork, not the official crate)
- **Owner:** the root `Cargo.toml` (the pin), `uo-ecsr` (the only crate that depends on `flecs_ecs`)
- **Depends on:** RFC-0001 (Rust + Flecs v4), RFC-0008 (op-log)

## Context

RFC-0001 chose `flecs_ecs`, "the official Rust bindings over the Flecs v4 C core": crates.io `0.2.2` on Flecs 4.1.2, plus a vendored patch (`patches/flecs_ecs`) for an aarch64 `c_char` bug. Flecs 4.2 changed how deferred work runs: operations on the world execute at once and operations on a stage are queued. Upstream Flecs-Rust had no 4.2 release.

#30 (2026-12-10) moved the workspace to `wramalho/Flecs-Rust`, Flecs v4.2.0 with the native stage model, which unblocked RFC-0008 phase 2, and dropped the vendored patch. #43 (2026-12-11) pinned the fork's `main` at `76d6504`, adding its fixes: `set()` moves the value in before `OnAdd` hooks and observers run, a type with a constructor no longer leaks when moved, the OS API is initialized once, and script parsing and evaluation are serialized across threads. No RFC recorded either change, and RFC-0001 still named the official crate.

## Decision

1. **`flecs_ecs` comes from `wramalho/Flecs-Rust`, pinned by commit** (`rev` on the workspace dependency in the root `Cargo.toml`; `Cargo.lock` records the same commit). No crate pins its own copy.
2. **The fork is permanent.** It is the project's binding, not a stopgap until upstream ships Flecs 4.2: it takes Flecs releases and upstream Flecs-Rust changes into itself (its `FORK.md`: the pristine Flecs C core plus a patch series), and moving back to the crates.io `flecs_ecs` is not planned.
3. **Moving the pin is its own change**, as #43 was: one PR that moves the `rev`, passes `cargo xtask check`, and says what the fork changed between the two commits.
4. **Where the facts live.** The fork's API and patch series are documented in its own `FORK.md`. What `uo-ecsr` relies on (world operations run at once and only stages queue; `World` is `!Send`, so an `EcsrWorld` is built on the thread that runs it) is in `crates/uo-ecsr/AGENTS.md`.

## Consequences

- The binding can be fixed or extended when the shard needs it, without waiting for an upstream release; the pinned commit already carries features upstream lacks (script methods and async script methods called from Rust, script edits and undo).
- The project carries the upkeep: each Flecs release goes through the fork's `scripts/update-flecs.sh` and its `flecs-patches` CI job before the pin can move.
- The fork keeps Flecs's table-lock checks, and aborts on a write to a read-only world, in release builds too, so misusing the binding is a checked error, never undefined behavior. That matters once RFC-0033 §4 moves work into Flecs systems and observers.
- A build fetches the binding from GitHub at the pinned commit, not from crates.io.

## Alternatives rejected

- **Staying on crates.io `flecs_ecs` (Flecs 4.1.2) with vendored patches:** no 4.2 stage model, every fix waits for an upstream release, and the vendored copy drifts.
- **Emulating the 4.1 API on top of 4.2** (the fork's archived `flecs-4.2-emulate-4.1` branch): it hides 4.2's model behind an API the C core no longer matches.
- **Returning to upstream once it ships 4.2:** the fork carries changes upstream does not (the release-build checks, the stage-model API, the script work), and the owner keeps it (2026-12-19).
