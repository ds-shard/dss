# RFC-0007: Autonomous Agent Swarm (Parallel Worktrees, Teams, Land)

- **Status:** Accepted
- **Owner:** Root workspace (`.claude/`, `.agents/`, `scripts/agent/`)
- **Extends:** [RFC-0003](0003-agent-governance-and-land.md)

## Context

RFC-0003 gave us one gate (`cargo xtask check`) and an autonomous `land` label. Running several agents at once on one machine exposed failure modes that a single agent never meets:

- An agent switched the **shared root checkout** to another branch while sibling agents were reading it.
- Concurrent `git` writes collided on `.git/config.lock`, which left a worktree half-made (its branch created, the directory missing).
- Every agent shares one GitHub token (5,000 calls an hour), so polling loops starve everyone.
- Review rounds grow PRs. Ardia's Dec 2026 audit found 20 of 27 large PRs had grown 3–35× through review.

## Decision

Adopt the operating model of `ardia-browser/ardia` (intensive autonomous parallel development) and the agent tooling of `outlmd/outl` (specialized subagents, hooks as mechanical ratchets), adapted to a Nix-built Rust workspace:

| Concern | Mechanism | Origin |
| :--- | :--- | :--- |
| Isolation | One worktree per agent (`scripts/agent/wt`, subagent `isolation: worktree`), per-worktree `target/` | Ardia `worktree-setup`, per-agent `CARGO_TARGET_DIR` |
| Shared-tree safety | `PreToolUse` `guard-git.sh`: no branch switching in root while a swarm is active; no force-push, bare stash, or pattern kill | Ardia `guard-git`, `guard-kill` (on by default here; `NOTATREE_AGENT_GUARDS=0` opts out) |
| Context drift | `SessionStart` `session-context.sh`: invariants, active worktrees, open PRs | outl `session-context.sh` |
| "Done" means done | `Stop` / `SubagentStop` / `TaskCompleted` `stop-gate.sh`: `cargo fmt` + `cargo xtask guards` | outl `Stop` sweeps |
| Specialists | `crate-worker`, `boundary-reviewer`, `wire-verifier`, `doc-keeper` | outl `.claude/agents/` (`paper-verifier`, `doc-keeper`, …) |
| Orchestration | `.agents/skills/swarm` playbook; subagents by default, agent teams for cross-crate negotiation, workflows for resumable fan-out | Ardia "move fast & work in parallel" |
| Landing | `scripts/agent/land` + `--watch` exit codes; `hold` label | Ardia `scripts/agent/land` |
| Review discipline | 5-round cap, 3× growth stop, three questions per bug | Ardia `git-and-prs.md` |
| Self-healing | Every swarm failure becomes a guard, hook or guide fix | Ardia "the system heals itself" |

`.claude/skills` is a symlink to `.agents/skills`, so every harness reads one copy of each playbook (Ardia's anti-scatter rule).

### External workers (2026-12-10)

Claude builders are the scarce resource. A DeepSeek worker (OpenCode + DeepSeek API, `scripts/agent/deepseek`) costs a small fraction of one, so the owner can fan out as many slices as one orchestrator can review. The trade-off is trust, so the position is shaped around it:

- **Least privilege by configuration, not by prompt.** The OpenCode rules allow only cargo through the toolchain wrapper and local git, inside the worktree, with no MCP servers (the global config carries servers running with the owner's credentials). A probe confirmed that `ls`, `curl`, `git push` (also wrapped in `scripts/agent/run`) and reads outside the worktree are refused. This matters because a local Qwen worker was seen bypassing a refused edit through the shell.
- **The lead is the only one who publishes.** The worker commits locally; the lead re-runs the gate, reviews, pushes and lands. A worker report is a claim, not evidence.
- **Data leaves the machine.** Code read by the worker is sent to DeepSeek's API. Accepted by the owner for this repository; never for tasks that need secrets.

Its first real task (a one-line `AGENTS.md` fix) found that `scripts/agent/run` skipped `nix develop` whenever a system cargo was on `PATH`, so builds failed with `linker cc not found` for every agent and hook. Fixed in the same change: the wrapper now runs directly only inside the dev shell.

## Consequences

- Hooks call `scripts/agent/run`, which uses `nix develop` when cargo is not on `PATH`. The first hook in a cold shell pays the cost of evaluating the dev shell.
- About 5 concurrent builders per machine is the practical limit, because each worktree compiles Flecs.
- Agent teams are experimental in Claude Code. The swarm playbook falls back to subagents when teams are off.

## Deliberately not adopted

- Ardia's merge-by-hand: RFC-0003 keeps the auto-squash `land.yml`.
- Ardia's "no code comments" rule: rustdoc is part of our gate.
- Build-slot locking (`scripts/agent/locked`): revisit if more than 5 builders become common.
