# RFC-0003: Hybrid Ardia + outl.app Agent Governance & Autonomous `land`

- **Status:** Accepted
- **Owner:** Root workspace (`AGENTS.md`, `xtask/`, `.github/`)

## Context

We want high-throughput agent-assisted development (multiple parallel AI agents opening PRs) without architectural entropy, duplicated facts, or silently broken UO wire compatibility.

## Decision

Combine two complementary operating models adapted for a small core team:

### Macro Automation (from `ardia-browser/ardia`)
- **Single Root Pointer:** `AGENTS.md` is the canonical rulebook; `CLAUDE.md` contains strictly `@AGENTS.md`. Unified playbooks live in `.agents/skills/`.
- **Autonomous `land` Pipeline:** `.github/workflows/land.yml` listens to check completions and PR label events. When a PR carries the `land` label, does NOT carry `incomplete`, and satisfies `ci` + `smoke` (or explicit auditable waivers `smoke-waived` / `review-waived`), `land.yml` squash-merges it automatically. It lands only a PR whose base is the default branch: a stacked PR whose base already squash-merged would otherwise merge into that dead branch (#115 and #122 were lost so). Retarget it with `gh pr edit <n> --base main` first.
- **Post-Merge Gate:** A merge made by `land.yml` uses `GITHUB_TOKEN`, which raises no `push` event, so the `push` triggers in `ci.yml` / `smoke.yml` never fire for it. After its merges, `land.yml` dispatches `CI` and `Smoke` on the default branch (`workflow_dispatch`). Their `cancel-in-progress` keeps only the newest run, so the tree a burst of landings leaves behind is the one that gets gated.
- **Linked Issues:** the same `GITHUB_TOKEN` merge does not apply a PR's closing keywords (`Closes #N`), so the linked issues of #20, #21 and #23 stayed open. After each merge, `land.yml` reads the PR's `closingIssuesReferences` and closes the still-open ones itself, with a comment naming the PR (`issues: write`).
- **Cut What Does Not Fit:** Omit `vouch:*` / CLA gates and prebuilt Chromium binary manifests (unnecessary for a focused repo).

### Micro Constitution & Ratchets (from `outlmd/outl`)
- **Fractal Context with Local Precedence:** Every crate in `crates/*` has its own concise `AGENTS.md` containing that crate's hard facts.
- **Rules vs. Rationale:** Keep `AGENTS.md` compact (`<= 15.4 KiB` root, `<= 8.8 KiB` per crate) and move rationale to `docs/rfcs/`.
- **Local === CI Parity:** `cargo xtask check` is the single entry point invoked by `/check` locally and by `.github/workflows/ci.yml`.
- **Mechanical Ratchets (`cargo xtask guards`):**
  - `claude-pointer-guard`: `CLAUDE.md` == `@AGENTS.md`.
  - `doc-size-guard`: Enforces byte budgets on all `AGENTS.md` files.
  - `catalog-sync-guard`: Every workspace crate in `crates/*` is listed in root `AGENTS.md` and owns a `crates/<name>/AGENTS.md`.
  - `boundary-guard`: Parses every crate's `Cargo.toml` and rejects forbidden internal dependency edges (e.g., `uo-net -> uo-ecsr`, `uo-ecsr -> tokio`).
- **Staff-Engineer AI Reviewer:** `.github/copilot-instructions.md` + path-scoped `.github/instructions/*.instructions.md` enforce correctness, wire safety, and ECSR invariants while banning style nitpicks already owned by `rustfmt` and `clippy`.
