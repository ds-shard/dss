# RFC-0003: Hybrid Ardia + outl.app Agent Governance & Autonomous `land`

- **Status:** Accepted
- **Owner:** Root workspace (`AGENTS.md`, `xtask/`, `.github/`)

## Context

We want high-throughput agent-assisted development (multiple parallel AI agents opening PRs) without architectural entropy, duplicated facts, or silently broken UO wire compatibility.

## Decision

Combine two complementary operating models adapted for a small core team:

### Macro Automation (from `ardia-browser/ardia`)
- **Single Root Pointer:** `AGENTS.md` is the canonical rulebook; `CLAUDE.md` contains strictly `@AGENTS.md`. Unified playbooks live in `.agents/skills/`.
- **Autonomous `land` Pipeline:** `.github/workflows/land.yml` listens to check completions and PR label events. When a PR carries the `land` label, does NOT carry `incomplete` or `hold`, targets the default branch, and satisfies the three canonical gates (`Structural Ratchets (xtask guards)`, `Rust Fmt, Clippy, Tests & Docs`, and `E2E TCP Handshake, Huffman & Movement Smoke` — or the auditable `smoke-waived` label), `land.yml` checks `mergeQueueEntry` and enqueues the PR into GitHub Merge Queue via GraphQL `enqueuePullRequest` instead of calling `pulls.merge` directly.
- **Tiered CI + Merge Queue Batching:** Because GitHub's native Merge Queue enforces a single `required_status_checks` list on both `pull_request` and `merge_group`, `.github/workflows/ci.yml` and `.github/workflows/smoke.yml` keep their canonical job names and branch on `github.event_name`:
  - **Tier 1 (`pull_request`):** `ci.yml` runs `cargo xtask guards` + affected-only `fmt`, `clippy`, `cargo nextest`, and doctests computed from `cargo metadata` (skipping Rust build/tests for docs/meta-only PRs while still reporting `SUCCESS`); `smoke.yml` defers E2E smoke to `merge_group` and reports `SUCCESS`.
  - **Tier 2 (`merge_group`):** GitHub Merge Queue batches PRs on top of the latest `main` and runs full workspace validation (`cargo-deny`, `clippy`, `cargo nextest`, doctests, `rustdoc`) and full `cargo xtask smoke`, using the `mold` fast linker on Linux.
- **Native Merge Effects:** GitHub Merge Queue merges natively (not via `GITHUB_TOKEN` `pulls.merge`), so closing keywords (`Closes #N`) are applied automatically and real `push` events fire on `main` without manual issue-closing or `workflow_dispatch` loops.
- **Stacked PR Retargeting:** `.github/workflows/stack-retarget.yml` listens to `pull_request: [closed]` and, when a PR from this repository merges, automatically retargets any open child PR stacked on its head branch to `main` (preventing lost changes like #115 and #122).
- **Cut What Does Not Fit:** Omit `vouch:*` / CLA gates and prebuilt Chromium binary manifests (unnecessary for a focused repo).

### Micro Constitution & Ratchets (from `outlmd/outl`)
- **Fractal Context with Local Precedence:** Every crate in `crates/*` has its own concise `AGENTS.md` containing that crate's hard facts.
- **Rules vs. Rationale:** Keep `AGENTS.md` compact (`<= 20 KiB` root, `<= 8.8 KiB` per crate) and move rationale to `docs/rfcs/`.
- **Local === CI Parity:** `cargo xtask check` is the single entry point invoked by `/check` locally and by `.github/workflows/ci.yml`.
- **Mechanical Ratchets (`cargo xtask guards`):**
  - `claude-pointer-guard`: `CLAUDE.md` == `@AGENTS.md`.
  - `doc-size-guard`: Enforces byte budgets on all `AGENTS.md` files.
  - `catalog-sync-guard`: Every workspace crate in `crates/*` is listed in root `AGENTS.md` and owns a `crates/<name>/AGENTS.md`.
  - `boundary-guard`: Parses every crate's `Cargo.toml` and rejects forbidden internal dependency edges (e.g., `uo-net -> uo-ecsr`, `uo-ecsr -> tokio`).
- **Staff-Engineer AI Reviewer:** `.github/copilot-instructions.md` + path-scoped `.github/instructions/*.instructions.md` enforce correctness, wire safety, and ECSR invariants while banning style nitpicks already owned by `rustfmt` and `clippy`.
