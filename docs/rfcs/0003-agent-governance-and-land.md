# RFC-0003: Hybrid Ardia + outl.app Agent Governance & Autonomous `land`

- **Status:** Accepted
- **Owner:** Root workspace (`AGENTS.md`, `xtask/`, `.github/`)

## Context

We want high-throughput agent-assisted development (multiple parallel AI agents opening PRs) without architectural entropy, duplicated facts, or silently broken UO wire compatibility.

## Decision

Combine two complementary operating models adapted for a small core team:

### Macro Automation (from `ardia-browser/ardia`)
- **Single Root Pointer:** `AGENTS.md` is the canonical rulebook; `CLAUDE.md` contains strictly `@AGENTS.md`. Unified playbooks live in `.agents/skills/`.
- **Autonomous `land` Pipeline:** `.github/workflows/land.yml` listens to check completions and PR label events. When a PR carries the `land` label, carries neither `incomplete` nor `hold`, and its guards, check and smoke are green, `land.yml` puts it in GitHub's Merge Queue (`enqueuePullRequest`); it never merges by itself. It enqueues only a PR whose base is the default branch: a stacked PR whose base already squash-merged would otherwise merge into that dead branch (#115 and #122 were lost so). Retarget it with `gh pr edit <n> --base main` first.
- **Merge Queue, Two Tiers:** on `pull_request`, `ci.yml` checks only the affected crates (Tier 1) and `smoke.yml` reports green without running. The queue then builds batches of 1–5 PRs on top of the latest `main`, runs the full gate and the smoke on `merge_group` (Tier 2), and squash-merges what passed. So a PR need not hold the tip of `main` to land, which replaces the older rule that came from #136 (merged on stale checks, broke `main`). `smoke-waived` only lets a PR into the queue: the ruleset `Protect main` still asks for the smoke of the `merge_group`. `review-waived` is planned with the review gate of audit recommendation 2026-12-15-R5; `land.yml` does not read it yet.
- **After the Merge:** the queue does the merge, so `land.yml` no longer dispatches `CI`, `Smoke`, `project-sync.yml` and `wiki.yml`, nor closes linked issues; it relies on the `push` event and on the PR's closing keywords (`Closes #N`). Both were missing when `land.yml` merged with `GITHUB_TOKEN` (the issues of #20, #21 and #23 stayed open).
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
