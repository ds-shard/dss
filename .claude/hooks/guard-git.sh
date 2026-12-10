#!/usr/bin/env bash
# PreToolUse(Bash) guard for parallel agents (Ardia `guard-git` pattern).
#
# Blocks (exit 2, reason on stderr) shell commands that corrupt other agents' work:
#   1. Branch/tree-switching commands in the SHARED ROOT checkout while a swarm is
#      active (any linked worktree exists under .claude/worktrees/). Another agent's
#      session is reading that tree; switch branches in your own worktree instead.
#   2. Force pushes and pushes to main (history rewrites are never allowed; after a
#      squash-merged base, merge origin/main into the branch instead of rebasing).
#   3. `git push` piped through head/tail (truncation hides rejection reasons).
#   4. Pattern kills (`pkill -f`, `killall`) that can kill other agents' cargo/tests.
#   5. Bare `git stash` / `git stash pop` (the stash stack is shared by all worktrees).
#
# Opt out for one session: NOTATREE_AGENT_GUARDS=0.
# Table test (run after any change here): bash .claude/hooks/test-guard-git.sh

set -uo pipefail

[ "${NOTATREE_AGENT_GUARDS:-1}" = "0" ] && exit 0

input=$(cat)
cmd=$(printf '%s' "$input" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("tool_input",{}).get("command",""))' 2>/dev/null) || exit 0
cwd=$(printf '%s' "$input" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("cwd") or "")' 2>/dev/null)
[ -z "$cmd" ] && exit 0

block() {
  printf '[guard-git] BLOCKED: %s\n  command: %s\n  see .agents/guides/parallel-agents.md\n' "$1" "$cmd" >&2
  exit 2
}

has() { printf '%s' "$cmd" | grep -Eq -- "$1"; }

# Flags and refspecs are judged only inside each `git push` command itself, up to the
# next `;`, `&`, `|` or newline: in `rm -f x && git push`, the `-f` belongs to rm.
push_cmd='(^|[;&|[:space:]])git([[:space:]]+-[cC][[:space:]]+[^[:space:]]+)*[[:space:]]+push([[:space:]][^;&|]*)?'
if has '(^|[;&|[:space:]])git([[:space:]]+-[cC][[:space:]]+[^[:space:]]+)*[[:space:]]+push([[:space:];&|]|$)'; then
  pushes=$(printf '%s' "$cmd" | grep -oE -- "$push_cmd")
  printf '%s\n' "$pushes" | grep -Eq -- '[[:space:]](-f|--force|--force-with-lease|--force-if-includes)([=[:space:]]|$)|[[:space:]]\+[^[:space:]]+' \
    && block "force push rewrites shared history; merge origin/main into your branch instead"
  printf '%s\n' "$pushes" | grep -Eq -- 'push([[:space:]]+-[^[:space:]]+)*[[:space:]]+[^[:space:]-]+[[:space:]]+(HEAD:)?(refs/heads/)?main([[:space:]]|$)' \
    && block "never push to main; open a PR and label it 'land'"
  has 'push([^|;&]|>&|&>)*\|[[:space:]]*(head|tail)' \
    && block "never truncate git push output; run it bare or tee to a log"
fi

has '(^|[;&|[:space:]])(pkill[[:space:]]+(-[a-zA-Z]*f|--full)|killall[[:space:]])' \
  && block "pattern kills hit other agents' processes; record and kill only your own PIDs"

if has '(^|[;&|[:space:]])git[[:space:]]+stash([[:space:]]*($|[;&|])|[[:space:]]+pop)'; then
  block "the stash stack is shared across worktrees; commit WIP or use 'git stash push -u -m <unique-tag>' + 'git stash apply <sha>'"
fi

cd "${cwd:-${CLAUDE_PROJECT_DIR:-.}}" 2>/dev/null || exit 0
git_dir=$(git rev-parse --git-dir 2>/dev/null) || exit 0
common_dir=$(git rev-parse --git-common-dir 2>/dev/null) || exit 0
[ "$(cd "$git_dir" && pwd)" != "$(cd "$common_dir" && pwd)" ] && exit 0

swarm_active=$(git worktree list --porcelain 2>/dev/null | grep -c '^worktree .*/\.claude/worktrees/')
[ "${swarm_active:-0}" -eq 0 ] && exit 0

if has '(^|[;&|[:space:]])git[[:space:]]+(checkout|switch|restore|reset[[:space:]]+--hard|clean[[:space:]]+-[a-zA-Z]*f|rebase|pull[[:space:]]+--rebase)([[:space:]]|$)'; then
  has 'cd[[:space:]]+[^;&|]*\.claude/worktrees/' && exit 0
  block "a swarm is active (${swarm_active} worktrees); never switch or reset the shared root checkout. Use scripts/agent/wt <name> and work there"
fi

exit 0
