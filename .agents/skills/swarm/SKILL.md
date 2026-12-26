---
name: swarm
description: Playbook for driving a goal to merged PRs with many parallel agents in dss — decompose along the crate DAG into issues, fan out crate-worker subagents (or an agent team) in isolated worktrees, review, land, and run doc-keeper. Use when the user asks for a swarm, team, parallel agents, autonomous or "keep going until done" development.
---

# Swarm: Goal → Issues → Parallel PRs → Landed

Rules: `.agents/guides/parallel-agents.md`. Rationale: `docs/rfcs/0007-autonomous-agent-swarm.md`.

## 1. Decompose (the lead does this, without spawning anything)
1. Restate the goal as a measurable target, for example "smoke bot walks 50 tiles and speaks", or `cargo xtask check` green with feature X.
2. Map the target onto the crate DAG (`AGENTS.md` §2). One slice is one crate (or one tightly coupled pair) and becomes one issue. Shared contracts (`uo-types`, `packet_table.rs`, `uo-protocol` types) form **wave 0**, and their dependants form later waves.
3. Check `scripts/agent/board status` (and `gh pr list`) first, and skip anything already in flight. Create missing issues with `scripts/agent/board new --repo dss --title "<crate>: <outcome>" --priority P1 --area <area> --status Ready` (with acceptance criteria and expected files) instead of manual tracker issues.
4. Leave issues labelled `audit` to the `audit-dispatcher`, which starts them by date (`audit` skill).
5. Two slices that would edit the same file belong in the same wave only if one agent owns that file.

## 2. Fan out
Pick the mechanism that fits:
- **Subagents** (the default, cheapest): send all calls in **one message** so they run in parallel. Give each one the issue number, the crate, its acceptance criteria and its base branch (stacked waves pass `--base`).
  - Antigravity (`agy`): `invoke_subagent(TypeName="crate-worker", Workspace="share", ...)` (follow up with `send_message`).
  - Claude Code: `Agent(subagent_type: crate-worker)` (follow up with `SendMessage`).
- **Parallel team / board** (peers that must negotiate, such as a protocol change touching `uo-protocol`, `uo-net` and `uo-smoke` together):
  - Antigravity (`agy`): `/swarm` (`swarm` tool with `workspace="share"`) or `/teamwork`.
  - Claude Code: ask Claude to "create an agent team" (`CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1` is set in `.claude/settings.json`).
- **Deterministic workflow** (resumable fan-out across many slices):
  - Antigravity (`agy`): `run_workflow` (see the `run-workflow` skill).
  - Claude Code: say "use a workflow" or include `ultracode`, pipelining implement → `boundary-reviewer` → fix per slice.
- **DeepSeek worker** (cheapest, for slices with a written acceptance test): `scripts/agent/wt <branch>`, write the task file, then run `scripts/agent/deepseek <worktree> <task-file>` in the background (`run_command(WaitMsBeforeAsync=500)` in `agy`, `run_in_background` in Claude Code), one per slice. The lead then re-runs the gate, reviews, pushes and lands (`.agents/guides/parallel-agents.md`, "External workers").
- **Which worker, how many attempts:** ask `cargo xtask swarm route <branch> --record` and record every attempt's outcome with `swarm record` ("Routing by confidence" in the guide).

Keep about **5 concurrent builders** per machine. Every worktree compiles Flecs and the workspace, so more agents than that thrash the CPU and disk.

## 3. Review & land (per PR, as each worker reports)
1. Run a `boundary-reviewer` on the PR, plus a `wire-verifier` if any packet changed. Send blockers back to the same worker (`send_message` / `SendMessage`), not to a new agent.
2. When the PR is approved and green, run `scripts/agent/land <pr>`. Then run `scripts/agent/land --watch <pr>` in the background (`run_command(WaitMsBeforeAsync=500)` / `run_in_background`).
3. Exit code 3 means it needs you: fix it in the worker's worktree (`git merge origin/main` on a conflict) and watch again.
4. After a wave merges, start the next wave from a fresh `origin/main`.

## 4. Close the loop
- Run `doc-keeper` once per wave over the merged PRs.
- Every failure the swarm hit (a guard false-positive, a lock collision, a misleading doc) becomes a fix to a hook, script or guide in a follow-up PR.
- Report to the user: the target's status (link `https://github.com/orgs/ds-shard/projects/1` and summarize `scripts/agent/board status`), the merged PRs, open PRs with their blockers, and new follow-up issues.
- For unattended runs, use `/goal` (Antigravity) or `/loop` (Claude Code) until the target is met. Pause only on a decision that belongs to the user.
