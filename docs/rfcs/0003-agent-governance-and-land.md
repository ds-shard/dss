# RFC-0003: Hybrid Ardia + outl.app Agent Governance & Autonomous `land`

- **Status:** Accepted
- **Owner:** Root workspace (`AGENTS.md`, `xtask/`, `.github/`)

## Context

We want high-throughput agent-assisted development (multiple parallel AI agents opening PRs) without architectural entropy, duplicated facts, or silently broken UO wire compatibility.

## Decision

Combine two complementary operating models adapted for a small core team:

### Macro Automation (from `ardia-browser/ardia`)
- **Single Root Pointer:** `AGENTS.md` is the canonical rulebook; `CLAUDE.md` contains strictly `@AGENTS.md`. Unified playbooks live in `.agents/skills/`.
- **Autonomous `land` Pipeline:** `.github/workflows/land.yml` listens to check completions and PR label events. When a PR carries the `land` label, carries neither `incomplete` nor `hold`, and its guards, check and smoke are green, `land.yml` puts it in GitHub's Merge Queue (`enqueuePullRequest`); it never merges by itself. It enqueues only a PR whose base is the default branch: a stacked PR whose base already squash-merged would otherwise merge into that dead branch (#115 and #122 were lost so). `stack-retarget.yml` (below) moves it to `main`.
- **Merge Queue, Two Tiers:** on `pull_request`, `ci.yml` runs the guards, `fmt` and the clippy of the affected crates, but no tests (Tier 1), and `smoke.yml` reports green without running. The queue then builds batches of 1–5 PRs on top of the latest `main`, runs the full gate and the smoke on `merge_group` (Tier 2), and squash-merges what passed. So a PR need not hold the tip of `main` to land, which replaces the older rule that came from #136 (merged on stale checks, broke `main`). `smoke-waived` only lets a PR into the queue: the ruleset `Protect main` still asks for the smoke of the `merge_group`. `review-waived` is planned with the review gate of audit recommendation 2026-12-15-R5; `land.yml` does not read it yet.
- **Where the Tests Run:** twice: in the author's `cargo xtask check`, on the crates the change affects, and in the queue, on the whole workspace merged with the latest `main`. Until 2026-12-30 Tier 1 ran them too, and the local gate ran them all. On the day the queue arrived a PR took about 17 minutes from push to `main` (Tier 1 a median of 8.9, the queue 7 to 9) against about 9 before, for the same tests run three times. The cost is that what the author's gate did not see fails in the queue, not on the PR. A PR the queue drops for its checks therefore loses `land`, with a comment: its own checks are green, so `land.yml` would queue it for ever.
- **After the Merge:** the queue does the merge, so `land.yml` no longer dispatches `CI`, `Smoke`, `project-sync.yml` and `wiki.yml`, nor closes linked issues; it relies on the `push` event and on the PR's closing keywords (`Closes #N`). Both were missing when `land.yml` merged with `GITHUB_TOKEN` (the issues of #20, #21 and #23 stayed open). The queue alone does not bring them back: events caused by `GITHUB_TOKEN` start no workflows, so a PR it enqueues gets no `merge_group` run and is dropped at the check timeout (#552). `land.yml` therefore enqueues with the secret `MERGE_QUEUE_TOKEN`, a person's token, and without it only warns.
- **Stacked PR Retargeting:** when a PR from this repository merges, `.github/workflows/stack-retarget.yml` moves the open PRs stacked on its branch to `main`. It does so with `GITHUB_TOKEN`, so the change of base starts neither CI nor `land.yml`: the PR is looked at again on its next push or label, or when any CI or smoke run ends. If the workflow could not do it, run `gh pr edit <n> --base main`.
- **A Stack Lands as One:** the queue squashes, so a PR that merges replaces the commits its children stand on, and each child then needs a merge, a gate and a queue run of its own. Eight PRs landed one by one on 2026-12-29 took four hours. `scripts/agent/land --stack <last pr>` retargets the last PR to `main` in place of them all, at most 4 at a time, and carries over the issues they close; when it merges, `stack-retarget.yml` closes every open PR whose last commit it holds. The price is one commit on `main` for the whole stack.
- **A Wave Lands as One Train (`--train`):** GitHub Merge Queue runs a full `merge_group` CI and Smoke cycle for every individual PR enqueued; when 4–5 independent PRs enter together, it fans out 28–35 jobs against the org's 20-runner Free cap. `scripts/agent/land --train [--dry-run] [--max N] [pr ...]` merges 2–5 independent Tier-1-green PRs targeting `main` onto one temporary `train/batch-*` branch in a detached worktree (skipping conflicting PRs without touching them), opens one train PR carrying all `Closes #N` keywords, strips `land` from member PRs while the train runs, and labels only the train PR `land` so Tier 2 runs once for the whole batch. On merge, `stack-retarget.yml` closes every bundled PR whose head commit the train holds; on failure, `scripts/agent/land --train-abort <train_pr>` closes the train PR and restores `land` on open member PRs.
- **Cut What Does Not Fit:** Omit `vouch:*` / CLA gates and prebuilt Chromium binary manifests (unnecessary for a focused repo).

### Micro Constitution & Ratchets (from `outlmd/outl`)
- **Fractal Context with Local Precedence:** Every crate in `crates/*` has its own concise `AGENTS.md` containing that crate's hard facts.
- **Rules vs. Rationale:** Keep `AGENTS.md` compact (`<= 20 KiB` root, `<= 8.8 KiB` per crate) and move rationale to `docs/rfcs/`.
- **One Rule for What Is Affected:** `xtask/src/scope.rs` says which crates a change affects (those it touches and all that depend on them; every crate for `Cargo.lock` and the like), for `cargo xtask check` locally and for Tier 1 of `.github/workflows/ci.yml`. `cargo xtask check --workspace` runs what the queue runs.
- **Mechanical Ratchets (`cargo xtask guards`):**
  - `claude-pointer-guard`: `CLAUDE.md` == `@AGENTS.md`.
  - `doc-size-guard`: Enforces byte budgets on all `AGENTS.md` files.
  - `catalog-sync-guard`: Every workspace crate in `crates/*` is listed in root `AGENTS.md` and owns a `crates/<name>/AGENTS.md`.
  - `boundary-guard`: Parses every crate's `Cargo.toml` and rejects forbidden internal dependency edges (e.g., `uo-net -> uo-ecsr`, `uo-ecsr -> tokio`).
- **Staff-Engineer AI Reviewer:** `.github/copilot-instructions.md` + path-scoped `.github/instructions/*.instructions.md` enforce correctness, wire safety, and ECSR invariants while banning style nitpicks already owned by `rustfmt` and `clippy`.
