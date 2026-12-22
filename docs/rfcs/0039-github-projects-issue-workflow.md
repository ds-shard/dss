# RFC-0039: Unified GitHub Projects v2 Workflow Across Server and Client

- **Status:** Accepted (2026-12-21)
- **Owner:** `.github/workflows/project-sync.yml`, `scripts/agent/board` (server) and `scripts/board` (client)
- **Depends on:** RFC-0003 (governance and `land`), RFC-0007 (autonomous agent swarm)

## Context

`ds-shard/dss` (server, formerly `notatree-uo`) and `ds-shard/dss-client` (Godot client, formerly `notatree-guo`) are developed in parallel by humans, local agents (Claude Code, Antigravity `agy`, DeepSeek workers) and cloud agents. Work tracking had drifted into bare issues without priority or area, standalone PRs with no board visibility, and manual Markdown tracker issues (such as #177) that quickly went stale.

The repositories moved to the `ds-shard` GitHub organization as public repositories so the team can manage everything in one native GitHub workspace with unlimited Actions minutes and fine-grained tokens.

## Decision

1. **One org-level GitHub Project v2 (`ds-shard`, project #1)** links both `ds-shard/dss` and `ds-shard/dss-client`.
2. **Linear-style schema:**
   - `Status`: `Triage` → `Backlog` → `Ready` → `In Progress` → `In Review` → `Done` (plus `Blocked`).
   - `Priority`: `P0 Urgent`, `P1 High`, `P2 Medium`, `P3 Low`.
   - `Area`: `server-core`, `ecsr-sim`, `client-guo`, `agents-ci`, `docs-rfc`.
   - `Kind`: `Feature`, `Bug`, `Perf`, `Test`, `Chore`, `RFC`, `Slice`.
   - `RFC` (text, e.g. `RFC-0033`, `RFC-0005`) and `Cycle` (14-day iterations).
3. **Hybrid label + Actions + CLI control plane:**
   - Shared labels (`agent-ready`, `blocked`, `P0`–`P3`, `area:*`) bridge repository operations and the board. Cloud agents that lack the `project` OAuth scope still drive board transitions via normal issue labels, assignees, and PRs.
   - `.github/workflows/project-sync.yml` runs in both repos using the org-level Fine-Grained PAT secret `PROJECT_TOKEN` (`Organization Projects: read/write`, repo `Metadata/Issues/Pull requests: read`). Because both repos are public, the workflow never checks out untrusted code and skips cleanly when `PROJECT_TOKEN` is absent (fork PRs).
   - `land.yml` dispatches `project-sync.yml` best-effort after squash-merging (because `GITHUB_TOKEN` merges do not trigger downstream workflows). A failure to dispatch `project-sync.yml` warns but never fails the post-land `ci.yml`/`smoke.yml` gate.
   - `scripts/agent/board` (in `dss`) and `scripts/board` (in `dss-client`) give local agents and humans a single CLI (`status`, `ready`, `claim`, `move`, `set`, `new`, `sync`) with a label-based fallback if the `project` scope is missing.
4. **Session visibility:** `.agents/hooks/session-context.sh` injects a compact, time-bounded snapshot of the board alongside active worktrees and open PRs.

## Consequences

- Every open issue and standalone PR in both repos appears on one board, grouped by status, priority, area, RFC, or 2-week cycle.
- Manual tracker issues are no longer required for status reporting; use GitHub sub-issues and Project #1 views instead.
- Human setup stays minimal: rotating the org secret `PROJECT_TOKEN` before expiration and maintaining saved board Views and Built-in Workflows (`Item closed → Done`, `Pull request merged → Done`) in the GitHub UI (not yet exposed by the Projects v2 API).
- In `ds-shard/dss-client`, `project-sync.yml`, `scripts/board`, and `.github/ISSUE_TEMPLATE/agent_task.yml` are new files that add zero entries to `docs/UPSTREAM_TOUCHES.md`.

## Alternatives rejected

- **External tracker (Linear):** splits issues, PRs, CI, and agent permissions across two systems and adds sync drift.
- **Per-repository projects:** hides cross-repo dependencies between `dss` and `dss-client` (for example, `dss-client#16` waiting on `uo-server` flags).
- **CLI-only sync without `project-sync.yml`:** fails for cloud agents and web UI edits that never run `scripts/agent/board`.
- **Classic PAT on a personal account:** unnecessarily broad permissions compared to an org-scoped Fine-Grained PAT.
