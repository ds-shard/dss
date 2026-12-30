# Parallel Agents: Worktrees, PRs, Landing, and Review

Rules for running many agents on one machine at once. Rationale: [RFC-0007](../../docs/rfcs/0007-autonomous-agent-swarm.md).

## Isolation

- **One issue → one branch → one worktree → one PR.** Create it with `scripts/agent/wt <type>/<crate>-<topic>` (or use Antigravity `invoke_subagent(..., Workspace="share")` / Claude Code `crate-worker` `isolation: worktree`). Worktrees live under `.agents/worktrees/` (legacy `.claude/worktrees/` and `.gemini/` are also recognized; all git-ignored).
- **The shared root checkout is read-only while a swarm runs.** `.agents/hooks/guard-git.sh` (wired in `.agents/hooks.json` for `agy` and `.claude/settings.json` for Claude Code) blocks `checkout`, `switch`, `restore`, `reset --hard`, `clean -f`, `rebase` and `pull --rebase` there whenever any linked worktree exists under `.agents/worktrees/`, `.claude/worktrees/`, or `.gemini/` (one whose directory is gone does not count). It judges the repository the command runs in (following `cd`, `git -C` and variables set once in the command, failing closed when unsure), so other repositories are not affected. Undo your own edits by editing.
- **Each worktree builds into its own `./target`** through `scripts/agent/run` (it wraps `nix develop`). Never point two agents at one `CARGO_TARGET_DIR`, because they would serialize on its lock.
- **Record and kill only your own PIDs.** Pattern kills (`pkill -f`, `killall`) are blocked.
- **Bound every wait.** Background long jobs (`run_command` with `WaitMsBeforeAsync=500` in `agy`, or `run_in_background` in Claude Code). Never write `until …; do sleep; done` without a deadline.

## Git

- **Stage only your own hunks**, then check `git diff --cached --stat` before committing.
- **Never rewrite shared history.** No force-push, and no pushing to `main`. When a stacked base squash-merges, run `gh pr edit <n> --base main` first, then `git merge origin/main`.
- **Never pipe `git push` through `head` or `tail`**, because that hides the rejection reason.
- **The stash stack is shared by every worktree.** Commit WIP instead. If you must stash, use `git stash push -u -m <unique-tag>` + `git stash apply <sha>`.
- `.git/config.lock` collisions are normal under load, so `scripts/agent/wt` creates branches with `--no-track`. Set the upstream later with `git push -u`.

## Claiming work

- **Issues first.** Every PR closes an issue (`Closes #N`). Pick from `scripts/agent/board ready` (Project #1, [RFC-0039](../../docs/rfcs/0039-github-projects-issue-workflow.md)), check the assignee and linked PRs, then claim with `scripts/agent/board claim <n>` (assigns `@me` and moves the card to `In Progress`). Cloud agents without the `project` scope use `gh issue list --label agent-ready` and `gh issue edit <n> --add-assignee @me`; `project-sync.yml` mirrors labels (`agent-ready`, `blocked`, `P0`–`P3`, `area:*`) and PR state onto the board.
- **Audit recommendations are not picked, they are started.** The execution team opens, claims and hands out each one by its dates (`audit` skill, [RFC-0054](../../docs/rfcs/0054-audit-control-system.md)). A cycle never takes an issue labelled `audit` on its own.
- **Split along the crate catalog.** The dependency DAG in `AGENTS.md` §2 is the seam. A change to a shared contract (`uo-types`, `packet_table.rs`, a `uo-protocol` type) lands first, in its own PR. Dependants stack on it (`scripts/agent/wt feat/b --base feat/a`) or wait for it.
- **Never edit another agent's worktree or branch.** The SessionStart hook lists the active worktrees and open PRs.

## One system, one file

Two agents working on two systems should not touch the same lines, so their PRs land in any order without a merge.

- **A system owns its file.** In `uo-world` that file holds the system's rules and its shard side in an `impl ShardState` block (`party.rs`, `combat.rs`, `session.rs`). The system's state lives in one field of its own type on `ShardState` (`parties: party::Parties`), never in loose fields. Its tests go in `src/tests/<system>.rs`; helpers every system uses go in `src/tests/mod.rs`.
- **Shared lists are the only shared lines.** A new system adds one `mod` line in `lib.rs`, one field in `state.rs`, one arm in `packets_in.rs` and one `run_*` call in `tick.rs`'s `run_tick`. Across crates it also adds a `GameCommand` variant (`uo-ecsr`) and its op-log code (`uo-db`), with its pinned cases in `uo-db`'s `src/tests/oplog/commands/<domain>.rs`.
- **Insert, never append.** Put a new line in a shared list where it sorts (by name, or by packet id in a `match` on packets), not at the end. Two PRs that both append at the end conflict even when they share nothing else.
- **Never merge a generated page by hand.** `docs/reference/` and `docs/design/catalogs/` are written by `cargo xtask docs` (RFC-0056): on a conflict take either side, run it again and commit.
- **Size guard.** `cargo xtask guards` refuses any Rust file past 2,000 lines. Files that were already bigger have a ceiling that only goes down (`SOURCE_SIZE_CEILINGS` in `xtask/src/main.rs`). Split one by system and lower its ceiling in the same PR.

## Landing

1. Get `scripts/agent/run cargo xtask check` green in your worktree. It tests the crates your change affects; the PR's CI runs no tests, so a failure you skip shows up in the queue, which takes `land` off.
2. Push, open the PR, and run a `boundary-reviewer` round (`.agents/agents/` in `agy`, `.claude/agents/` in Claude Code). Add a `wire-verifier` round when packets changed.
3. Run `scripts/agent/land <pr>` only when it is truly done: green, threads resolved, no owner decision pending. `land.yml` puts it in the Merge Queue once guards, check and smoke pass, and the queue runs every test on top of the latest `main` before it squash-merges ([RFC-0003](../../docs/rfcs/0003-agent-governance-and-land.md)).
4. Run `scripts/agent/land --watch <pr>` in the background (`run_command` with `WaitMsBeforeAsync=500` in `agy`, or `run_in_background` in Claude Code; exit 0 merged, 3 needs you, 4 closed, 124 deadline). Never poll the API in a tight loop: every agent shares the owner's 5,000 calls an hour.
- **A stack lands by its last PR.** Keep the PRs apart for review, get the last branch through the gate, then run `scripts/agent/land --stack <last pr>`: it holds the commits of the others, so there is one gate and one trip through the queue, not one of each per PR. At most 4 PRs at a time, since they become one commit to revert or bisect. The others close by themselves when it merges. PRs that do not need each other are not a stack: branch each from `main`, and the queue tests them side by side.
- Labels: `land` opts in; `incomplete` and `hold` block; `smoke-waived` needs a one-line reason in the PR body.

## External workers (DeepSeek)

A cheap worker for well-specified, gate-checkable tasks: it costs far less than a Claude builder, so the limit is orchestration, not budget. The code it reads is sent to DeepSeek's API; the owner approved this for this repository.

- **Dispatch:** create the worktree (`scripts/agent/wt <branch>`), write the task to a file (issue text, files to touch, acceptance criteria), then run `scripts/agent/deepseek <worktree> <task-file>` in the background. The log goes to `.agents/worktrees/<branch>.deepseek.log` (alongside the worktree).
- **Follow-ups** (review findings, a red gate) are a second call on the same worktree: it continues the same OpenCode session (`ses_deepseek_<branch>`).
- **The worker cannot leave its worktree.** Its rules (`.agents/workers/deepseek/opencode.jsonc`, read from the root checkout, so a worker cannot loosen them) deny every shell command except `scripts/agent/run cargo …` and local git (`status`, `diff`, `log`, `show`, `add <paths>`, `commit`), deny reads outside the worktree, web access, subagents and every MCP server, and deny edits to `.git`, `.github`, `.claude`, `scripts/agent`, `xtask` and the worker config.
- **The lead owns the result.** The worker commits locally and never pushes. The lead re-runs `scripts/agent/run cargo xtask check` itself (never trusts the report), runs `boundary-reviewer` (plus `wire-verifier` for packets), then pushes, opens the PR and lands it.
- **Good tasks:** one crate, a written acceptance test, clear files. **Not for:** design, RFCs, cross-crate contracts, wire-protocol decisions, or anything needing secrets.
- `DEEPSEEK_MODEL` picks the model (default `deepseek/deepseek-flash`, DeepSeek v4.1 Flash; `deepseek/deepseek-v4-pro` only when `swarm route` picks the pro tier), `DEEPSEEK_TIMEOUT` the deadline (default `60m`).

### Routing by confidence (RFC-0011)

- **Before dispatch:** `scripts/agent/run cargo xtask swarm route <branch> --record` prints the model (flash, pro or Claude) and the number of parallel attempts with the lowest expected cost, and records the prediction. Follow it unless you write down why not.
- **Parallel attempts** run on `<branch>`, `<branch>-try2` … `<branch>-tryN`, one worktree each. Keep the smallest green diff that stays inside the task's files, open the PR from it, and remove the rest with `scripts/agent/wt --rm`.
- **After every attempt:** `scripts/agent/run cargo xtask swarm record <attempt-branch> flash|pro|claude pass|fail [note]`. Use *pass* only when its commits land without code you wrote (follow-ups through the same worker are fine). Red gate, discarded, rewritten or escalated counts as *fail*. Don't record green attempts you didn't keep.
- **A failed route is re-routed, not retried:** run `swarm route` again. The task's own failures raise the next rung.
- **External decision models** contribute through `--source <name> --evidence <model>=<successes>:<failures>` or `--tiers flash=p,pro=p,claude=p,none=p`. They count for little until `swarm calibrate` shows them beating the ledger alone ([RFC-0011](../../docs/rfcs/0011-confidence-gated-swarm-routing.md) §4).
- **Jev:** `swarm route <branch> --record $(scripts/agent/jev <task-file>)` asks Jev for the tier distribution (needs `TYPESAFE_API_KEY`; the task file is sent to TypeSafe, so keep secrets out). The script pins one release and says how to try another.
- **Confidence never removes a step.** The gate, your re-run of it, the review rounds and push-by-lead apply to every route.

## Review loop

- A review fixes regressions in the intended change and nothing else. Hardening for other paths goes to follow-up issues.
- A PR gets at most **5 rounds**. Stop early once it is approved or only nits remain. Anything still open after round 5 goes to the owner.
- If the diff grows past about **3×** its first reviewed size, stop and split it.
- **Every bug gets three questions** in its PR: why it happened, why no test, check or review caught it, and where its siblings are. Fix a sibling in the same PR only when it shares the code path; file the rest as issues.

## The system heals itself

When something goes wrong (a flaky test, a build collision, a misleading doc, a review catch), fix the root cause in the code, the guard, the hook, or this guide in the same PR. Never retry a flake to get past it; drive time from an injected clock instead.
