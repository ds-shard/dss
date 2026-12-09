# Parallel Agents: Worktrees, PRs, Landing, and Review

Rules for running many agents on one machine at once. Rationale: [RFC-0007](../../docs/rfcs/0007-autonomous-agent-swarm.md).

## Isolation

- **One issue → one branch → one worktree → one PR.** Create it with `scripts/agent/wt <type>/<crate>-<topic>` (or let a `crate-worker` subagent's `isolation: worktree` do it). Worktrees live under `.claude/worktrees/` (git-ignored).
- **The shared root checkout is read-only while a swarm runs.** `.claude/hooks/guard-git.sh` blocks `checkout`, `switch`, `restore`, `reset --hard`, `clean -f`, `rebase` and `pull --rebase` there whenever any worktree under `.claude/worktrees/` exists. Undo your own edits by editing.
- **Each worktree builds into its own `./target`** through `scripts/agent/run` (it wraps `nix develop`). Never point two agents at one `CARGO_TARGET_DIR`, because they would serialize on its lock.
- **Record and kill only your own PIDs.** Pattern kills (`pkill -f`, `killall`) are blocked.
- **Bound every wait.** Background long jobs with `run_in_background`. Never write `until …; do sleep; done` without a deadline.

## Git

- **Stage only your own hunks**, then check `git diff --cached --stat` before committing.
- **Never rewrite shared history.** No force-push, and no pushing to `main`. When a stacked base squash-merges, run `gh pr edit <n> --base main` first, then `git merge origin/main`.
- **Never pipe `git push` through `head` or `tail`**, because that hides the rejection reason.
- **The stash stack is shared by every worktree.** Commit WIP instead. If you must stash, use `git stash push -u -m <unique-tag>` + `git stash apply <sha>`.
- `.git/config.lock` collisions are normal under load, so `scripts/agent/wt` creates branches with `--no-track`. Set the upstream later with `git push -u`.

## Claiming work

- **Issues first.** Every PR closes an issue (`Closes #N`). Before starting, check the assignee and linked PRs, then claim the issue with `gh issue edit <n> --add-assignee @me`.
- **Split along the crate catalog.** The dependency DAG in `AGENTS.md` §2 is the seam. A change to a shared contract (`uo-types`, `packet_table.rs`, a `uo-protocol` type) lands first, in its own PR. Dependants stack on it (`scripts/agent/wt feat/b --base feat/a`) or wait for it.
- **Never edit another agent's worktree or branch.** The SessionStart hook lists the active worktrees and open PRs.

## Landing

1. Get `scripts/agent/run cargo xtask check` green in your worktree (the local gate matches `ci.yml`).
2. Push, open the PR, and run a `boundary-reviewer` round. Add a `wire-verifier` round when packets changed.
3. Run `scripts/agent/land <pr>` only when it is truly done: green, threads resolved, no owner decision pending. `land.yml` squash-merges it once guards, check and smoke pass.
4. Run `scripts/agent/land --watch <pr>` with `run_in_background` (exit 0 merged, 3 needs you, 4 closed, 124 deadline). Never poll the API in a tight loop: every agent shares the owner's 5,000 calls an hour.
- Labels: `land` opts in; `incomplete` and `hold` block; `smoke-waived` needs a one-line reason in the PR body.

## Review loop

- A review fixes regressions in the intended change and nothing else. Hardening for other paths goes to follow-up issues.
- A PR gets at most **5 rounds**. Stop early once it is approved or only nits remain. Anything still open after round 5 goes to the owner.
- If the diff grows past about **3×** its first reviewed size, stop and split it.
- **Every bug gets three questions** in its PR: why it happened, why no test, check or review caught it, and where its siblings are. Fix a sibling in the same PR only when it shares the code path; file the rest as issues.

## The system heals itself

When something goes wrong (a flaky test, a build collision, a misleading doc, a review catch), fix the root cause in the code, the guard, the hook, or this guide in the same PR. Never retry a flake to get past it; drive time from an injected clock instead.
